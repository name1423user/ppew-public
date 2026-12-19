use super::*;
use ppew_pdfcore::load::Limit;

const TODAY: Day = Day {
    year: 2026,
    month: 12,
    day: 14,
};

fn typed(d: &mut CertDialog, s: &str) {
    if let Some(i) = d.input_mut() {
        i.replace(None, s);
    }
}

fn picked() -> CertDialog {
    let mut d = CertDialog::new();
    d.select(PathBuf::from("a/me.P12"));
    d
}

#[test]
fn sign_cert_ui_select_checks_extension() {
    let mut d = CertDialog::new();
    d.select(PathBuf::from("a/me.pem"));
    assert_eq!((d.phase(), d.notice()), (Phase::Pick, Some(BAD_EXT_TEXT)));
    assert!(d.path().is_none());
    d.select(PathBuf::from("a/me.pfx"));
    assert_eq!((d.phase(), d.notice()), (Phase::Input, None));
    assert_eq!(d.shown().as_deref(), Some("me.pfx"));
}

#[test]
fn sign_cert_ui_blocked_without_cert_or_password() {
    let mut d = CertDialog::new();
    assert!(matches!(d.submit(), Submit::Blocked));
    let mut d = picked();
    assert!(matches!(d.submit(), Submit::Blocked));
    assert_eq!(d.notice(), Some(EMPTY_TEXT));
    assert_eq!(d.phase(), Phase::Input);
}

#[test]
fn sign_cert_ui_keychain_default_off_and_only_when_chosen() {
    let mut d = picked();
    assert!(!d.keychain());
    typed(&mut d, "pw");
    let Submit::Attempt {
        password,
        keychain,
        path,
    } = d.submit()
    else {
        panic!("attempt");
    };
    assert_eq!(
        (password.as_str(), keychain, path),
        ("pw", false, PathBuf::from("a/me.P12"))
    );
    d.finish(Ok(()));
    assert!(!d.should_save_to_keychain());

    let mut d = picked();
    d.set_keychain(true);
    typed(&mut d, "pw");
    assert!(matches!(d.submit(), Submit::Attempt { keychain: true, .. }));
    assert!(!d.should_save_to_keychain(), "成功の前は保存しない");
    d.finish(Ok(()));
    assert!(d.should_save_to_keychain());
}

#[test]
fn sign_cert_ui_password_cleared_and_masked_in_debug() {
    let mut d = picked();
    typed(&mut d, "secret-pass");
    assert_eq!(d.masked().chars().count(), 11);
    assert!(!format!("{d:?}").contains("secret"));
    let _ = d.submit();
    assert_eq!(d.input().text(), "");
    assert_eq!(d.masked(), "");
    assert!(d.input_mut().is_none(), "確認中は打てない");
    let mut d = picked();
    typed(&mut d, "secret-pass");
    d.cancel();
    assert_eq!((d.input().text(), d.phase()), ("", Phase::Cancelled));
}

#[test]
fn sign_cert_ui_errors_return_to_input_without_detail() {
    for (e, text) in [
        (SignError::Certificate, UNREADABLE_TEXT),
        (SignError::UnsupportedKey, UNSUPPORTED_TEXT),
        (SignError::TooLarge(Limit::Input), TOO_BIG_TEXT),
        (SignError::Invalid, FAILED_TEXT),
    ] {
        let mut d = picked();
        typed(&mut d, "x");
        let _ = d.submit();
        d.finish(Err(e));
        assert_eq!((d.phase(), d.notice()), (Phase::Input, Some(text)));
        assert!(!d.should_save_to_keychain());
    }
    // 確認中でなければ古い結果は無視
    let mut d = picked();
    d.finish(Ok(()));
    assert_eq!(d.phase(), Phase::Input);
}

#[test]
fn sign_cert_ui_expired_blocks_and_label() {
    let mut d = picked();
    let s = CertSummary {
        subject: "山田".into(),
        not_after: Day {
            year: 2026,
            month: 12,
            day: 13,
        },
    };
    d.set_summary(s, TODAY);
    assert_eq!(d.notice(), Some(EXPIRED_TEXT));
    typed(&mut d, "pw");
    assert!(matches!(d.submit(), Submit::Blocked));

    let mut d = picked();
    let s = CertSummary {
        subject: "山田".into(),
        not_after: TODAY,
    };
    assert!(!s.expired(TODAY), "当日は有効");
    d.set_summary(s, TODAY);
    assert_eq!(d.notice(), None);
    assert_eq!(d.shown().as_deref(), Some("山田（2026-12-14 まで）"));
}

#[test]
fn sign_cert_ui_recent_paths() {
    let mut r = RecentCerts::default();
    for i in 0..7 {
        r.add(PathBuf::from(format!("{i}.p12")));
    }
    r.add(PathBuf::from("4.p12"));
    let names: Vec<_> = r
        .paths()
        .iter()
        .map(|p| p.to_str().unwrap().to_string())
        .collect();
    assert_eq!(names, ["4.p12", "6.p12", "5.p12", "3.p12", "2.p12"]);
    assert_eq!(RecentCerts::from_saved(r.paths().to_vec()), r);
}

#[test]
fn sign_cert_ui_encrypted_pdf_text() {
    let e = SignError::Open(ppew_pdfcore::load::OpenError::Password);
    assert_eq!(error_text(&e), ENCRYPTED_TEXT);
}

use super::*;
use ppew_pdfcore::load::OpenError;

fn typed(d: &mut PasswordDialog, s: &str) {
    if let Some(i) = d.input_mut() {
        i.replace(None, s);
    }
}

fn attempt(d: &mut PasswordDialog) -> String {
    match d.submit() {
        Submit::Attempt(p) => (*p).clone(),
        Submit::Empty => String::new(),
    }
}

#[test]
fn password_dialog_empty_stays_with_notice() {
    let mut d = PasswordDialog::new();
    assert!(matches!(d.submit(), Submit::Empty));
    assert_eq!(d.phase(), Phase::Input);
    assert_eq!(d.notice(), Some("パスワードを入力してください"));
}

#[test]
fn password_dialog_attempt_clears_field_and_checks() {
    let mut d = PasswordDialog::new();
    typed(&mut d, "ひみつ123");
    assert_eq!(d.masked(), "●●●●●●");
    assert_eq!(attempt(&mut d), "ひみつ123");
    assert_eq!(d.phase(), Phase::Checking);
    assert_eq!(d.input().text(), "");
    assert!(d.input_mut().is_none(), "確認中は打てない");
    d.finish(Ok(()));
    assert_eq!(d.phase(), Phase::Done);
}

#[test]
fn password_dialog_wrong_then_retype() {
    let mut d = PasswordDialog::new();
    typed(&mut d, "x");
    attempt(&mut d);
    d.finish(Err(PasswordError::Wrong));
    assert_eq!(d.phase(), Phase::Wrong);
    assert_eq!(d.notice(), Some("パスワードが違います"));
    assert_eq!(d.attempts(), 1);
    assert_eq!(d.input().text(), "", "違ったら欄は空");
    typed(&mut d, "y");
    assert_eq!(d.phase(), Phase::Input);
    attempt(&mut d);
    d.finish(Err(PasswordError::Wrong));
    assert_eq!(d.attempts(), 2);
}

#[test]
fn password_dialog_cancel_wipes() {
    let mut d = PasswordDialog::new();
    typed(&mut d, "abc");
    d.cancel();
    assert_eq!(d.phase(), Phase::Cancelled);
    assert_eq!(d.input().text(), "");
    assert!(d.input_mut().is_none());
}

#[test]
fn password_dialog_other_failures_and_stale_results() {
    let mut d = PasswordDialog::new();
    d.finish(Err(PasswordError::Wrong)); // 確認中でないので無視
    assert_eq!(d.phase(), Phase::Input);
    typed(&mut d, "a");
    attempt(&mut d);
    d.finish(Err(PasswordError::Open(OpenError::Invalid)));
    assert_eq!(d.phase(), Phase::Failed);
    assert_eq!(d.notice(), Some("このファイルは開けません"));
}

#[test]
fn password_dialog_mask_is_capped() {
    let mut d = PasswordDialog::new();
    typed(&mut d, &"a".repeat(MASK_MAX + 10));
    assert_eq!(d.masked().chars().count(), MASK_MAX);
    typed(&mut d, "");
    assert!(!d.masked().contains('a'));
}

#[test]
fn password_dialog_never_shows_the_password() {
    let mut d = PasswordDialog::new();
    typed(&mut d, "sekret-pw");
    let shown = format!("{d:?} {} {:?} {}", d.masked(), d.notice(), d.prompt());
    assert!(!shown.contains("sekret"));
    d.cancel();
}

#[test]
fn password_dialog_lock_notice_only_for_encrypted() {
    assert_eq!(lock_notice(&crate::sign_ui::tests::tiny_pdf()), None);
    assert_eq!(lock_notice(b"not a pdf"), None);
}

#[test]
fn password_dialog_ime_mask_keeps_utf16_length() {
    assert_eq!(mask_for_ime("ab𠮷"), "●●●●");
    assert_eq!(mask_for_ime(""), "");
}

#[test]
fn password_dialog_cursor_split() {
    let mut i = LineInput::new("abc".to_string());
    assert_eq!(masked_split(&i), ("●●●".into(), String::new()));
    i.move_left();
    assert_eq!(split_at_cursor(&i), ("ab", "c"));
    assert_eq!(masked_split(&i), ("●●".into(), "●".into()));
    i.home();
    assert_eq!(masked_split(&i), (String::new(), "●●●".into()));
    let long = LineInput::new("a".repeat(MASK_MAX + 3));
    assert_eq!(masked_split(&long).0.chars().count(), MASK_MAX);
    assert!(masked_split(&long).1.is_empty());
}

/// 暗号化の宣言だけの偽物（対応していない暗号方式の代わり）。
fn fake_encrypted() -> Vec<u8> {
    let plain = crate::sign_ui::tests::tiny_pdf();
    let marker = b"/Root 1 0 R";
    let at = plain
        .windows(marker.len())
        .position(|w| w == marker)
        .unwrap()
        + marker.len();
    let mut enc = plain;
    enc.splice(at..at, *b" /Encrypt << /Filter /Standard >>");
    enc
}

#[test]
fn password_dialog_lock_notice_with_refuses_unsupported_and_allows_plain() {
    // 暗号化していなければ、パスワードを持っていても帯は出ない。
    assert_eq!(
        lock_notice_with(&crate::sign_ui::tests::tiny_pdf(), "pw"),
        None
    );
    // 読めない暗号方式は今どおり断る（文言は暗号化の案内）。
    assert_eq!(
        lock_notice_with(&fake_encrypted(), "pw"),
        Some(ENCRYPTED_TEXT)
    );
}

#[test]
fn password_dialog_saved_password_attempt() {
    // 打ち始めていたら、保存した方は使わない。
    let mut d = PasswordDialog::new();
    typed(&mut d, "a");
    assert!(!d.start_saved() && !d.is_saved_attempt());

    let mut d = PasswordDialog::new();
    assert!(!d.remember(), "初めは保存しない");
    d.toggle_remember();
    assert!(d.remember() && d.start_saved() && d.is_saved_attempt());
    assert_eq!(d.phase(), Phase::Checking);
    d.finish(Err(PasswordError::Wrong));
    assert_eq!(d.notice(), Some(SAVED_WRONG_TEXT));
    assert_eq!(d.attempts(), 0);
    // 次に打つ分は、ふつうの入力。
    typed(&mut d, "y");
    attempt(&mut d);
    assert!(!d.is_saved_attempt());
}

#[test]
fn password_dialog_keychain_url_is_absolute() {
    let url = super::keychain::keychain_url(std::path::Path::new("a.pdf"));
    assert!(url.starts_with("ppew-pdf:"));
    assert!(std::path::Path::new(&url["ppew-pdf:".len()..]).is_absolute());
}

#[test]
fn password_dialog_copy_blocked_only_when_the_pdf_forbids_it() {
    let restricted = |p: i32| {
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [] /Count 0 >>".to_owned(),
            format!(
                "<< /Filter /Standard /V 1 /R 2 /P {p} /O <{z}> /U <{z}> >>",
                z = "00".repeat(32)
            ),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offs = vec![];
        for (i, o) in objs.iter().enumerate() {
            offs.push(out.len());
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
        }
        let xref = out.len();
        out.extend(b"xref\n0 4\n0000000000 65535 f \n");
        for o in offs {
            out.extend(format!("{o:010} 00000 n \n").bytes());
        }
        out.extend(
            format!(
                "trailer\n<< /Size 4 /Root 1 0 R /Encrypt 3 0 R /ID [<00> <00>] >>\n\
                 startxref\n{xref}\n%%EOF\n"
            )
            .bytes(),
        );
        out
    };
    // -17 は bit 5（コピー）だけ落ちている。
    assert!(copy_blocked(&restricted(-17), None));
    for data in [restricted(-17), restricted(-1), b"not a pdf".to_vec()] {
        let (lock, copy) = lock_and_copy(&data, None);
        assert_eq!(
            (lock, copy),
            (lock_notice(&data), copy_blocked(&data, None))
        );
    }
    assert!(!copy_blocked(&restricted(-1), None));
    assert!(!copy_blocked(&crate::sign_ui::tests::tiny_pdf(), None));
}

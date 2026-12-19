use super::*;
use ppew_pdfcore::load::{OpenError, Permissions};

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
    let mut d = PasswordDialog::new(Purpose::Open);
    assert!(matches!(d.submit(), Submit::Empty));
    assert_eq!(d.phase(), Phase::Input);
    assert_eq!(d.notice(), Some("パスワードを入力してください"));
}

#[test]
fn password_dialog_attempt_clears_field_and_checks() {
    let mut d = PasswordDialog::new(Purpose::Open);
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
    let mut d = PasswordDialog::new(Purpose::Open);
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
    let mut d = PasswordDialog::new(Purpose::Open);
    typed(&mut d, "abc");
    d.cancel();
    assert_eq!(d.phase(), Phase::Cancelled);
    assert_eq!(d.input().text(), "");
    assert!(d.input_mut().is_none());
}

#[test]
fn password_dialog_other_failures_and_stale_results() {
    let mut d = PasswordDialog::new(Purpose::Open);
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
    let mut d = PasswordDialog::new(Purpose::Open);
    typed(&mut d, &"a".repeat(MASK_MAX + 10));
    assert_eq!(d.masked().chars().count(), MASK_MAX);
    typed(&mut d, "");
    assert!(!d.masked().contains('a'));
}

#[test]
fn password_dialog_never_shows_the_password() {
    let mut d = PasswordDialog::new(Purpose::Owner);
    typed(&mut d, "sekret-pw");
    let shown = format!("{d:?} {} {:?} {}", d.masked(), d.notice(), d.prompt());
    assert!(!shown.contains("sekret"));
    assert!(d.prompt().contains("権限のパスワードを入力してください"));
    d.cancel();
}

#[test]
fn password_dialog_owner_gate() {
    let a = |owner, needs| Access {
        permissions: Permissions::ALL,
        owner,
        needs_owner_password: needs,
    };
    assert!(needs_owner_prompt(&a(false, true)));
    assert!(!needs_owner_prompt(&a(true, false)));
    assert_eq!(owner_result(Ok(a(true, false))), Ok(()));
    assert_eq!(
        owner_result(Ok(a(false, true))),
        Err(PasswordError::Wrong),
        "利用者パスワードでは編集できない"
    );
    assert_eq!(
        owner_result(Err(PasswordError::Required)),
        Err(PasswordError::Required)
    );
}

#[test]
fn password_dialog_ime_mask_keeps_utf16_length() {
    assert_eq!(mask_for_ime("ab𠮷"), "●●●●");
    assert_eq!(mask_for_ime(""), "");
}

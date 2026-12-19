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

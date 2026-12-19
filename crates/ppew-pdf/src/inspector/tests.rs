use ppew_pdfcore::form::{ChoiceOption, FieldInfo};

use super::*;

fn field() -> FieldInfo {
    FieldInfo {
        name: "f1".into(),
        kind: FieldKind::Choice,
        combo: true,
        value: String::new(),
        default_value: String::new(),
        options: vec![
            ChoiceOption {
                export: "a".into(),
                label: "甲".into(),
            },
            ChoiceOption {
                export: "b".into(),
                label: "乙".into(),
            },
        ],
        read_only: true,
        required: true,
        max_len: None,
        multiline: false,
        calculated: false,
        validated: false,
        formatted: false,
        keystroke: false,
        widgets: vec![],
    }
}

#[test]
fn actions_per_kind() {
    assert!(actions(Kind::Annotation).contains(&Action::Color));
    assert!(actions(Kind::Annotation).contains(&Action::Delete));
    assert_eq!(
        actions(Kind::Page),
        &[Action::Undo, Action::Redo, Action::Save]
    );
    for k in [Kind::Field, Kind::Signature, Kind::TextBlock] {
        assert!(actions(k).is_empty());
    }
}

#[test]
fn page_rows_empty_state() {
    let r = page_rows(2, (595.4, 842.0), 450);
    assert_eq!(r[0], Row::Item("ページ", "3".into()));
    assert_eq!(r[1], Row::Item("サイズ", "595 × 842 pt".into()));
    assert_eq!(r[2], Row::Item("回転", "90°".into()));
    assert!(!EMPTY_HINT.is_empty());
}

#[test]
fn field_rows_show_flags_and_options() {
    let r = field_rows(&field(), "甲");
    assert!(r.contains(&Row::Item("欄名", "f1".into())));
    assert!(r.contains(&Row::Item("種類", "選択".into())));
    assert!(r.contains(&Row::Item("値", "甲".into())));
    assert!(r.contains(&Row::Item("必須", "はい".into())));
    assert!(r.contains(&Row::Item("読み取り専用", "はい".into())));
    assert!(r.contains(&Row::Item("選択肢", "甲、乙".into())));
    assert!(!r.iter().any(|x| matches!(x, Row::Note(_))));
}

#[test]
fn field_rows_warn_calculated_and_validated() {
    let mut f = field();
    f.options.clear();
    f.calculated = true;
    f.validated = true;
    let r = field_rows(&f, "");
    assert_eq!(r.iter().filter(|x| matches!(x, Row::Note(_))).count(), 2);
    assert!(!r.iter().any(|x| matches!(x, Row::Item("選択肢", _))));
}

#[test]
fn text_format_rows_format() {
    let r = text_format_rows("Helvetica", 12.0, 0xFF8000);
    assert_eq!(r[1], Row::Item("サイズ", "12.0 pt".into()));
    assert_eq!(r[2], Row::Item("色", "#FF8000".into()));
}

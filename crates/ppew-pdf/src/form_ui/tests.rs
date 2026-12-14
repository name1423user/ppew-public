use ppew_pdfcore::form::{ChoiceOption, Widget};

use super::*;

fn field(name: &str, kind: FieldKind, page: usize, rect: [f32; 4]) -> FieldInfo {
    FieldInfo {
        name: name.into(),
        kind,
        combo: true,
        value: String::new(),
        default_value: String::new(),
        options: vec![],
        read_only: false,
        required: false,
        calculated: false,
        validated: false,
        formatted: false,
        keystroke: false,
        widgets: vec![Widget {
            page: Some(page),
            rect: Some(rect),
        }],
    }
}

fn state(fields: Vec<FieldInfo>) -> FormState {
    FormState::new(FormInfo {
        fields,
        ..FormInfo::default()
    })
}

const EDIT: Mode = Mode::Edit;

#[test]
fn form_ui_tab_order_reads_page_top_to_bottom_left_to_right() {
    let f = vec![
        field("c", FieldKind::Text, 1, [0.0, 700.0, 50.0, 720.0]),
        field("b", FieldKind::Text, 0, [200.0, 500.0, 250.0, 520.0]),
        field("a2", FieldKind::Text, 0, [100.0, 700.0, 150.0, 720.0]),
        field("a1", FieldKind::Text, 0, [10.0, 700.0, 50.0, 720.0]),
        field("btn", FieldKind::Button, 0, [0.0, 900.0, 5.0, 905.0]),
    ];
    let names: Vec<_> = tab_order(&f).iter().map(|&i| f[i].name.as_str()).collect();
    assert_eq!(names, ["a1", "a2", "b", "c"]);
}

#[test]
fn form_ui_step_wraps_both_ways() {
    let o = [4, 2, 7];
    assert_eq!(step(&o, None, false), Some(4));
    assert_eq!(step(&o, None, true), Some(7));
    assert_eq!(step(&o, Some(7), false), Some(4));
    assert_eq!(step(&o, Some(4), true), Some(7));
    assert_eq!(step(&o, Some(2), false), Some(7));
    assert_eq!(step(&[], Some(2), false), None);
}

#[test]
fn form_ui_text_max_len_boundary() {
    assert_eq!(check_text("あいう", Some(3)), Ok(()));
    assert_eq!(check_text("あいうえ", Some(3)), Err(Reject::TooLong));
    assert_eq!(check_text("", Some(0)), Ok(()));
    assert_eq!(check_text("x", Some(0)), Err(Reject::TooLong));
    let max = "a".repeat(ppew_pdfcore::form::MAX_VALUE_BYTES);
    assert_eq!(check_text(&max, None), Ok(()));
    assert_eq!(check_text(&format!("{max}a"), None), Err(Reject::TooLong));
}

#[test]
fn form_ui_check_toggles_and_returns_to_original() {
    let mut s = state(vec![field("c", FieldKind::Check, 0, [0.0; 4])]);
    assert_eq!(s.toggle_check(0, EDIT), Ok(()));
    assert_eq!(s.value(0), "Yes");
    assert!(s.is_dirty());
    assert_eq!(s.toggle_check(0, EDIT), Ok(()));
    assert_eq!(s.value(0), "Off");
    // 元が空なので Off は「変更」ではなく、値の入力は 1 つ残る（Off と空は別の値）。
    assert_eq!(toggled_check("Yes"), "Off");
    assert_eq!(toggled_check(""), "Yes");
}

#[test]
fn form_ui_radio_is_exclusive_per_group() {
    let mut s = state(vec![field("r", FieldKind::Radio, 0, [0.0; 4])]);
    s.pick_radio(0, "a", EDIT).unwrap();
    s.pick_radio(0, "b", EDIT).unwrap();
    assert_eq!(s.value(0), "b");
    assert_eq!(s.pending(), [("r".to_string(), "b".to_string())]);
}

#[test]
fn form_ui_choice_rejects_unknown_value() {
    let mut f = field("p", FieldKind::Choice, 0, [0.0; 4]);
    f.options = vec![ChoiceOption {
        export: "x".into(),
        label: "X".into(),
    }];
    let mut s = state(vec![f]);
    assert_eq!(s.pick_choice(0, "y", EDIT), Err(Reject::NotInOptions));
    assert_eq!(s.value(0), "");
    assert_eq!(s.pick_choice(0, "x", EDIT), Ok(()));
    assert_eq!(s.value(0), "x");
}

#[test]
fn form_ui_rejects_read_only_reader_button_and_wrong_kind() {
    let mut ro = field("ro", FieldKind::Text, 0, [0.0; 4]);
    ro.read_only = true;
    let mut s = state(vec![
        ro,
        field("t", FieldKind::Text, 0, [0.0; 4]),
        field("b", FieldKind::Button, 0, [0.0; 4]),
    ]);
    assert_eq!(s.set_text(0, EDIT, "x"), Err(Reject::ReadOnly));
    assert_eq!(s.set_text(1, Mode::Reader, "x"), Err(Reject::Reader));
    assert_eq!(s.set_text(2, EDIT, "x"), Err(Reject::WrongKind));
    assert_eq!(s.toggle_check(1, EDIT), Err(Reject::WrongKind));
    assert!(!s.is_dirty());
    assert_eq!(s.set_text(1, EDIT, "x"), Ok(()));
    // 元の値に戻すと変更ではなくなる。
    assert_eq!(s.set_text(1, EDIT, ""), Ok(()));
    assert!(!s.is_dirty());
}

#[test]
fn form_ui_banners() {
    let mut s = state(vec![]);
    assert_eq!(s.banner(), None);
    s.info.has_calculation = true;
    assert_eq!(s.banner().map(|b| b.text), Some(BANNER_JS));
    s.close_banner();
    assert_eq!(s.banner(), None);
    let mut v = state(vec![]);
    v.info.has_validation = true;
    assert_eq!(v.banner().map(|b| b.closable), Some(true));
    // XFA は閉じられず、記入できない。
    let mut x = state(vec![field("t", FieldKind::Text, 0, [0.0; 4])]);
    x.info.xfa = true;
    x.close_banner();
    assert_eq!(
        x.banner().map(|b| (b.text, b.closable)),
        Some((BANNER_XFA, false))
    );
    assert_eq!(x.set_text(0, EDIT, "a"), Err(Reject::Unsupported));
    assert!(x.order().is_empty());
}

#[test]
fn form_ui_tab_moves_active_and_closes_choice() {
    let mut s = state(vec![
        field("a", FieldKind::Text, 0, [0.0, 100.0, 10.0, 110.0]),
        field("b", FieldKind::Text, 0, [0.0, 50.0, 10.0, 60.0]),
    ]);
    s.open_choice = Some(1);
    assert_eq!(s.tab(false), Some(0));
    assert_eq!(s.open_choice, None);
    assert_eq!(s.tab(false), Some(1));
    assert_eq!(s.tab(true), Some(0));
}

#[test]
fn form_ui_multiline_by_height() {
    assert!(!is_multiline([0.0, 0.0, 100.0, 28.0]));
    assert!(is_multiline([0.0, 0.0, 100.0, 28.5]));
}

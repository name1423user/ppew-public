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
        max_len: None,
        multiline: false,
        font_size: 0.0,
        calculated: false,
        validated: false,
        formatted: false,
        keystroke: false,
        widgets: vec![Widget {
            page: Some(page),
            rect: Some(rect),
            on: None,
            rotation: 0,
            has_appearance: false,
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
fn form_ui_tab_next_leaves_at_the_ends_instead_of_wrapping() {
    let o = [4, 2, 7];
    assert_eq!(tab_next(&o, None, false), TabStep::To(4));
    assert_eq!(tab_next(&o, None, true), TabStep::Leave);
    assert_eq!(tab_next(&o, Some(4), false), TabStep::To(2));
    assert_eq!(tab_next(&o, Some(2), true), TabStep::To(4));
    assert_eq!(tab_next(&o, Some(7), false), TabStep::Leave);
    assert_eq!(tab_next(&o, Some(4), true), TabStep::Leave);
    // 列に無い欄（ボタンなど）は選び無しと同じ。
    assert_eq!(tab_next(&o, Some(9), false), TabStep::To(4));
    assert_eq!(tab_next(&[], None, false), TabStep::Leave);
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
    // 端を出ると選びが外れる。
    assert_eq!(s.tab(true), None);
    assert_eq!(s.active, None);
}

#[test]
fn form_ui_saving_blocks_fill() {
    let mut s = state(vec![field("a", FieldKind::Text, 0, [0.0; 4])]);
    assert_eq!(s.set_text(0, Mode::Saving, "x"), Err(Reject::Saving));
    assert!(!s.is_dirty());
}

#[test]
fn form_ui_text_uses_field_max_len() {
    let mut f = field("t", FieldKind::Text, 0, [0.0; 4]);
    f.max_len = Some(2);
    let mut s = state(vec![f]);
    assert_eq!(s.set_text(0, EDIT, "ab"), Ok(()));
    assert_eq!(s.set_text(0, EDIT, "abc"), Err(Reject::TooLong));
    assert_eq!(s.value(0), "ab");
}

#[test]
fn form_ui_radio_picks_by_widget_on_name() {
    let mut f = field("r", FieldKind::Radio, 0, [0.0; 4]);
    f.widgets[0].on = Some("a".into());
    f.widgets.push(Widget {
        page: Some(0),
        rect: Some([0.0; 4]),
        on: Some("b".into()),
        rotation: 0,
        has_appearance: false,
    });
    let mut s = state(vec![f]);
    assert_eq!(s.pick_radio_widget(0, 1, EDIT), Ok(()));
    assert_eq!(s.value(0), "b");
    assert_eq!(s.pick_radio_widget(0, 0, EDIT), Ok(()));
    assert_eq!(s.value(0), "a");
    assert_eq!(s.pick_radio_widget(0, 2, EDIT), Err(Reject::WrongKind));
    assert_eq!(s.pick_radio_widget(0, 0, Mode::Reader), Err(Reject::Reader));
}

#[test]
fn form_ui_first_tab_without_selection_goes_to_first_field() {
    let mut s = state(vec![
        field("b", FieldKind::Text, 0, [0.0, 50.0, 10.0, 60.0]),
        field("a", FieldKind::Text, 0, [0.0, 100.0, 10.0, 110.0]),
    ]);
    assert_eq!(s.active, None);
    assert_eq!(s.tab(false), Some(1));
    s.active = None;
    // 選びが無いときの Shift+Tab は欄に入らず、窓の標準の焦点移動に渡す。
    assert_eq!(s.tab(true), None);
}

#[test]
fn form_ui_arrows_step_radio_and_choice() {
    let mut radio = field("r", FieldKind::Radio, 0, [0.0; 4]);
    radio.widgets = ["a", "b"]
        .map(|on| Widget {
            page: Some(0),
            rect: Some([0.0; 4]),
            on: Some(on.into()),
            rotation: 0,
            has_appearance: false,
        })
        .to_vec();
    let mut choice = field("c", FieldKind::Choice, 0, [0.0; 4]);
    choice.options = ["x", "y", "z"]
        .map(|v| ChoiceOption {
            export: v.into(),
            label: v.into(),
        })
        .to_vec();
    let mut s = state(vec![
        radio,
        choice,
        field("t", FieldKind::Text, 0, [0.0; 4]),
    ]);
    assert!(s.step_value(0, true, EDIT));
    assert_eq!(s.value(0), "a");
    assert!(s.step_value(0, false, EDIT));
    assert_eq!(s.value(0), "b");
    assert!(s.step_value(1, false, EDIT));
    assert_eq!(s.value(1), "z");
    assert!(s.step_value(1, true, EDIT));
    assert_eq!(s.value(1), "x");
    assert!(!s.step_value(2, true, EDIT));
    assert!(!s.step_value(1, true, Mode::Reader));
    assert_eq!(s.value(1), "x");
}

/// 画面側の流れ: 記入 → 履歴に入れる → 元に戻す・やり直す → 値と保存の内容が追従する。
fn flush(
    s: &mut FormState,
    m: &mut ppew_pdfcore::model::Model,
    h: &mut ppew_pdfcore::edit::History,
) {
    for (i, v) in std::mem::take(&mut s.queued) {
        h.apply(
            m,
            ppew_pdfcore::edit::Op::SetFieldValue { index: i, value: v },
        )
        .unwrap();
    }
    s.sync_from(&m.fields);
}

#[test]
fn form_ui_undo_redo_follow_the_history() {
    let mut s = state(vec![field("t", FieldKind::Text, 0, [0.0; 4])]);
    let mut m = ppew_pdfcore::model::Model::empty();
    m.fields = s.model_fields();
    let mut h = ppew_pdfcore::edit::History::new();
    for t in ["a", "b", "c"] {
        s.set_text(0, EDIT, t).unwrap();
        flush(&mut s, &mut m, &mut h);
    }
    assert_eq!(s.pending(), vec![("t".into(), "c".into())]);
    h.undo(&mut m).unwrap();
    s.sync_from(&m.fields);
    assert_eq!(s.value(0), "b");
    h.undo(&mut m).unwrap();
    h.undo(&mut m).unwrap();
    s.sync_from(&m.fields);
    assert_eq!(s.value(0), "");
    assert!(s.pending().is_empty());
    h.redo(&mut m).unwrap();
    s.sync_from(&m.fields);
    assert_eq!(s.pending(), vec![("t".into(), "a".into())]);
}

#[test]
fn form_ui_undo_after_save_writes_the_old_value() {
    let mut s = state(vec![field("t", FieldKind::Text, 0, [0.0; 4])]);
    let mut m = ppew_pdfcore::model::Model::empty();
    m.fields = s.model_fields();
    let mut h = ppew_pdfcore::edit::History::new();
    s.set_text(0, EDIT, "x").unwrap();
    flush(&mut s, &mut m, &mut h);
    s.saved = s.values.clone();
    assert!(!s.is_dirty());
    h.undo(&mut m).unwrap();
    s.sync_from(&m.fields);
    // 保存は開いた時点の内容に書き足すので、値を渡さずに書き直せば元の空に戻る。
    assert!(s.pending().is_empty() && s.is_dirty());
}

#[test]
fn form_ui_clear_undoes_and_redoes_in_one_step() {
    use crate::annotate_ui::AnnotState;
    let mut ro = field("ro", FieldKind::Text, 0, [0.0; 4]);
    ro.read_only = true;
    ro.value = "固定".into();
    let mut text = field("t", FieldKind::Text, 0, [0.0; 4]);
    text.value = "元".into();
    let mut s = state(vec![ro, text, field("c", FieldKind::Check, 0, [0.0; 4])]);
    let mut a = AnnotState::default();
    a.model.fields = s.model_fields();
    let flush = |s: &mut FormState, a: &mut AnnotState| {
        a.set_fields(EDIT, std::mem::take(&mut s.queued));
        s.sync_from(&a.model.fields);
    };
    s.toggle_check(2, EDIT).unwrap();
    flush(&mut s, &mut a);
    assert_eq!(s.progress(), (2, 2));
    assert_eq!(s.clear(Mode::Reader), Err(Reject::Reader));
    s.clear(EDIT).unwrap();
    flush(&mut s, &mut a);
    assert_eq!(s.progress(), (0, 2));
    assert_eq!(s.value(0), "固定");
    assert_eq!(s.clear(EDIT), Err(Reject::NothingToClear));
    let step = |s: &mut FormState, a: &mut AnnotState, redo: bool| {
        if redo {
            a.redo(EDIT);
        } else {
            a.undo(EDIT);
        }
        s.sync_from(&a.model.fields);
    };
    step(&mut s, &mut a, false);
    assert_eq!((s.value(1), s.value(2)), ("元", "Yes"));
    step(&mut s, &mut a, true);
    assert_eq!((s.value(1), s.value(2)), ("", "Off"));
    step(&mut s, &mut a, false);
    // 消去の前の手（チェック）は別の1手。
    step(&mut s, &mut a, false);
    assert_eq!((s.value(1), s.value(2)), ("元", ""));
}

#[test]
fn form_ui_font_size_is_pending_until_saved() {
    let mut f = field("t", FieldKind::Text, 0, [0.0, 0.0, 100.0, 20.0]);
    f.value = "a".into();
    let mut s = state(vec![f, field("c", FieldKind::Check, 0, [0.0; 4])]);
    assert_eq!(s.text_size(0), Some(12.0));
    assert_eq!(s.text_size(1), None);
    assert_eq!(s.nudge_size(1, EDIT, 1.0), Err(Reject::WrongKind));
    assert_eq!(s.nudge_size(0, Mode::Reader, 1.0), Err(Reject::Reader));
    s.nudge_size(0, EDIT, 2.0).unwrap();
    assert!(s.is_dirty());
    assert_eq!(s.pending(), vec![("t".into(), "a".into())]);
    s.saved_sizes = s.sizes.clone();
    assert!(!s.is_dirty());
    assert_eq!(s.pending(), vec![("t".into(), "a".into())]);
    assert_eq!(s.text_size(0), Some(14.0));
    s.nudge_size(0, EDIT, 1000.0).unwrap();
    assert_eq!(s.text_size(0), Some(MAX_SIZE));
}

#[test]
fn form_ui_clear_takes_more_fields_than_the_history_holds() {
    use crate::annotate_ui::AnnotState;
    let fields = (0..ppew_pdfcore::edit::MAX_HISTORY + 1)
        .map(|i| {
            let mut f = field(&format!("f{i}"), FieldKind::Text, 0, [0.0; 4]);
            f.value = "x".into();
            f
        })
        .collect();
    let mut s = state(fields);
    let mut a = AnnotState::default();
    a.model.fields = s.model_fields();
    s.clear(EDIT).unwrap();
    a.set_fields(EDIT, std::mem::take(&mut s.queued));
    s.sync_from(&a.model.fields);
    assert_eq!(s.progress().0, 0);
    a.undo(EDIT);
    s.sync_from(&a.model.fields);
    assert_eq!(s.progress().0, ppew_pdfcore::edit::MAX_HISTORY + 1);
}

#[test]
fn form_ui_a_glyph_the_font_lacks_is_accepted_with_a_note() {
    let opt = |e: &str| ChoiceOption {
        export: e.into(),
        label: e.into(),
    };
    let mut list = field("l", FieldKind::Choice, 0, [0.0; 4]);
    list.combo = false;
    list.options = vec![opt("a"), opt("\u{1F600}")];
    let mut combo = list.clone();
    combo.combo = true;
    let mut s = state(vec![field("t", FieldKind::Text, 0, [0.0; 4]), list, combo]);
    // 異体字（葛 + U+E0100）も絵文字も値はそのまま持ち、見た目の置き換えを知らせる。
    assert_eq!(s.set_text(0, EDIT, "\u{845B}\u{E0100}\u{1F600}"), Ok(()));
    assert_eq!(s.value(0), "\u{845B}\u{E0100}\u{1F600}");
    assert!(s.glyph_note(0).is_some());
    // 選択欄は値を保存し、見た目の置き換えを知らせる。一覧の欄は全部の選択肢を描く。
    assert_eq!(s.pick_choice(1, "a", EDIT), Ok(()));
    assert!(s.glyph_note(1).is_some());
    assert_eq!(s.pick_choice(2, "a", EDIT), Ok(()));
    assert!(s.glyph_note(2).is_none());
    assert_eq!(s.pick_choice(2, "\u{1F600}", EDIT), Ok(()));
    assert!(s.glyph_note(2).is_some());
    assert_eq!(s.set_text(0, EDIT, "あ\nい"), Ok(()));
}

#[test]
fn form_ui_multiline_value_shows_every_line_and_is_not_marked_changed() {
    let mut f = field("m", FieldKind::Text, 0, [0.0; 4]);
    f.multiline = true;
    f.value = "one\rtwo\r\nthree".into();
    let mut s = state(vec![f]);
    assert_eq!(s.shown(0), "one\ntwo\nthree");
    // 欄に入って何も打たずに出ても、書き換えた扱いにしない。
    let t = s.shown(0);
    assert_eq!(s.set_text(0, EDIT, &t), Ok(()));
    assert!(s.values.is_empty());
    assert_eq!(s.set_text(0, EDIT, "one"), Ok(()));
    assert_eq!(s.shown(0), "one");
}

#[test]
fn form_ui_rotated_unchanged_field_keeps_the_page_appearance() {
    let mut f = field("t", FieldKind::Text, 0, [0.0; 4]);
    f.value = "v".into();
    f.widgets[0].rotation = 90;
    f.widgets[0].has_appearance = true;
    let mut s = state(vec![f]);
    assert!(s.keeps_appearance(0, 0, 0, true));
    // 回転したページで欄も同じだけ回っていれば、画面では横書き。
    assert!(!s.keeps_appearance(0, 0, 90, true));
    s.info.fields[0].widgets[0].has_appearance = false;
    assert!(!s.keeps_appearance(0, 0, 0, true));
    s.info.fields[0].widgets[0].has_appearance = true;
    assert_eq!(s.set_text(0, EDIT, "w"), Ok(()));
    assert!(!s.keeps_appearance(0, 0, 0, true));
}

#[test]
fn form_ui_an_over_limit_value_can_be_left_unchanged() {
    let mut f = field("t", FieldKind::Text, 0, [0.0; 4]);
    f.max_len = Some(2);
    f.value = "abc".into();
    let mut s = state(vec![f]);
    assert_eq!(s.set_text(0, EDIT, "abc"), Ok(()));
    assert_eq!(s.set_text(0, EDIT, "abcd"), Err(Reject::TooLong));
}

#[test]
fn form_ui_read_only_value_is_not_drawn_twice() {
    let mut f = field("ro", FieldKind::Text, 0, [0.0; 4]);
    f.read_only = true;
    f.value = "12,800 yen".into();
    f.widgets[0].has_appearance = true;
    let mut s = state(vec![f]);
    assert!(s.keeps_appearance(0, 0, 0, false));
    // 見た目の無い欄は、値を重ねて出す。
    s.info.fields[0].widgets[0].has_appearance = false;
    assert!(!s.keeps_appearance(0, 0, 0, false));
}

#[test]
fn form_ui_says_when_a_field_is_too_big_to_read() {
    let mut s = state(vec![field("a", FieldKind::Text, 0, [0.0; 4])]);
    assert!(s.banner().is_none());
    s.info.too_big = 1;
    assert_eq!(s.banner().map(|b| b.text), Some(BANNER_BIG_FIELD));
}

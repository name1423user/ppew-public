//! 本物の窓の道（クリック・キー・焦点・メニュー）を流すテスト。土台は ppew-ui の testkit（D-160）。
//! `recent::app_dir` はテストでは `None` なので、使う人のフォルダには書かない。

use gpui::{point, px};

use crate::format_panel::Field;
use crate::grid::{HDR_H, HDR_W, ROW_H};
use crate::sheet_view::Book;
use crate::testkit::Win;
use crate::ui_layout::{FORMULA_H, TITLE_H, TOOLBAR_H};
use crate::{NEW_ARG, Phase, SheetsApp};

fn open() -> Win<SheetsApp> {
    Win::open(1280.0, 800.0, |window, cx| {
        SheetsApp::new(Some(NEW_ARG.into()), window, cx)
    })
}

fn book<R>(w: &Win<SheetsApp>, f: impl FnOnce(&Book) -> R) -> R {
    w.read(|v| match &v.phase {
        Phase::Ready(b) => f(b),
        _ => panic!("表が開いていない"),
    })
}

fn with_book(w: &mut Win<SheetsApp>, f: impl FnOnce(&mut Book)) {
    w.update(|v, _, cx| {
        if let Phase::Ready(b) = &mut v.phase {
            f(b);
        }
        cx.notify();
    });
}

/// 道具バーの右端（右の欄のボタン）が、グラフの道具を足した状態でも幅 1280 に収まる。
#[test]
fn toolbar_fits_1280_also_with_chart_tools() {
    let mut w = open();
    let right = |w: &mut Win<SheetsApp>| w.find("tb-side").unwrap().right();
    assert!(right(&mut w) <= px(1280.0), "{:?}", right(&mut w));
    with_book(&mut w, |b| {
        for (i, v) in ["a", "b", "1", "2"].into_iter().enumerate() {
            b.state.sel = (i / 2, i % 2);
            b.begin_edit(Some(v));
            b.commit_edit();
        }
        b.sel.start_drag((0, 0));
        b.state.sel = (1, 1);
        assert!(
            b.add_chart(crate::chart_edit::NewKind::Bar),
            "{:?}",
            b.notice
        );
    });
    assert!(w.shown("tb-chart-delete"), "グラフを作ると道具が出る");
    assert!(right(&mut w) <= px(1280.0), "{:?}", right(&mut w));
}

/// メニューを開いたまま別の所（下の帯・道具バー）のボタンを押すと、1回で効く。
#[test]
fn a_button_works_once_while_a_menu_is_open() {
    let mut w = open();
    w.press("tb-data");
    assert!(w.read(|v| v.menu.is_some()));
    w.press("sheet-add");
    assert!(w.read(|v| v.menu.is_none()));
    assert_eq!(book(&w, |b| b.tabs().count()), 2);
    w.press("tb-data");
    w.press("tb-side");
    assert!(w.read(|v| v.menu.is_none() && v.panel.is_open()));
}

/// 描いた表の位置とクリックの換算がそろっている（編集・閲覧）。
#[test]
fn a_click_selects_the_cell_under_it() {
    let mut w = open();
    let at = |top: f32| point(px(HDR_W + 64.0 + 5.0), px(top + HDR_H + ROW_H * 2.0 + 3.0));
    w.press_at(at(TITLE_H + TOOLBAR_H + FORMULA_H));
    assert_eq!(book(&w, |b| b.state.sel), (2, 1));
    with_book(&mut w, |b| b.state.sel = (0, 0));
    w.press("mode-read");
    assert!(book(&w, |b| b.reader));
    w.press_at(at(TITLE_H + crate::ui_layout::READER_BAR_H + FORMULA_H));
    assert_eq!(book(&w, |b| b.state.sel), (2, 1));
}

/// 右の欄は始め閉じていて、検索で開く。欄に打っている間の ⌘V・⌘Z は表に効かない。
#[test]
fn find_opens_the_panel_and_fields_keep_paste_and_undo() {
    let mut w = open();
    assert!(!w.read(|v| v.panel.is_open()));
    w.keys("secondary-f");
    assert!(w.read(|v| v.panel.is_open()));
    with_book(&mut w, |b| {
        b.close_find();
        b.begin_edit(Some("1"));
        b.commit_edit();
        b.open_field(Field::FontName);
    });
    let before = book(&w, |b| b.edits);
    w.keys("secondary-v secondary-z");
    assert_eq!(book(&w, |b| b.edits), before);
}

/// 知らせは表の下の端に重ねるので、表の位置は変わらず、A1 と列の見出しを押せる。
#[test]
fn a_notice_does_not_move_the_grid_or_cover_the_headers() {
    let mut w = open();
    let top = TITLE_H + TOOLBAR_H + FORMULA_H;
    with_book(&mut w, |b| {
        b.state.sel = (3, 3);
        b.notice = Some("知らせ".into());
    });
    assert!(w.find("notices").unwrap().top() > px(top + HDR_H + ROW_H));
    w.press_at(point(px(HDR_W + 5.0), px(top + HDR_H + 3.0)));
    assert_eq!(book(&w, |b| b.state.sel), (0, 0));
    w.press_at(point(px(HDR_W + 64.0 + 5.0), px(top + 3.0)));
    assert_eq!(
        book(&w, |b| b.sel.whole),
        Some(crate::ui_layout::Whole::Cols)
    );
    w.press("notice-close");
    assert!(book(&w, |b| b.notice.is_none()));
}

/// 起動画面は題名の帯の下に出て、そこから新しい表を作れる。
#[test]
fn start_screen_creates_a_new_book() {
    let mut w = Win::open(1280.0, 800.0, |window, cx| SheetsApp::new(None, window, cx));
    assert!(w.find("new").unwrap().top() > px(TITLE_H));
    w.press("new");
    assert!(w.read(|v| matches!(v.phase, Phase::Ready(_))));
}

/// ⌘K の窓から機能を実行できる。
#[test]
fn a_command_runs_from_the_palette() {
    let mut w = open();
    w.keys("secondary-k");
    assert!(book(&w, |b| b.palette.is_some()));
    with_book(&mut w, |b| {
        if let Some(p) = &mut b.palette {
            p.input = ppew_ui::line_input::LineInput::new("太字");
            p.refresh();
        }
    });
    w.keys("enter");
    assert!(book(&w, |b| b.palette.is_none()));
    assert!(book(&w, |b| b.inspect().is_some_and(|i| {
        i.pressed(&crate::format_panel::FormatCmd::Toggle(
            crate::format_panel::Flag::Bold,
        ))
    })));
}

/// 書いていない新しい表は、閉じる前に聞く。「やめる」で閉じずに戻る。
#[test]
fn closing_an_unsaved_book_asks_first() {
    let mut w = open();
    with_book(&mut w, |b| {
        b.begin_edit(Some("1"));
    });
    let closed =
        w.update(|v, window, cx| v.request_close(crate::save_view::Intent::Window, window, cx));
    assert!(!closed);
    w.settle();
    w.press("close-cancel");
    assert!(w.read(|v| v.closing.is_none() && v.close_ask.is_none()));
    w.update(|v, window, cx| v.request_close(crate::save_view::Intent::Window, window, cx));
    w.settle();
    // Return は主なボタン（別名で保存）。問いは消え、閉じる途中のまま保存先を待つ。
    w.keys("enter");
    // キーでのクリックは離したときに効く。
    let up = gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
    };
    w.cx.simulate_event(up);
    w.settle();
    assert!(w.read(|v| v.closing.is_some() && v.close_ask.is_none()));
}

/// 拡大・縮小しても、描いた位置を押すとそのセルが選ばれる。列の境目のドラッグは倍率に合う幅になる。
#[test]
fn zoom_keeps_clicks_and_column_drags_on_the_drawn_cells() {
    let mut w = open();
    let top = TITLE_H + TOOLBAR_H + FORMULA_H;
    // セル B3 の中心（100% の座標）。
    let (x, y) = (HDR_W + 64.0 * 1.5, HDR_H + ROW_H * 2.5);
    for (keys, z) in [
        ("secondary-0", 1.0),
        ("secondary-= secondary-= secondary-=", 1.5),
        ("secondary-0 secondary-- secondary-- secondary--", 0.5),
    ] {
        w.keys(keys);
        assert_eq!(w.read(|v| v.zoom), z);
        with_book(&mut w, |b| b.state.sel = (0, 0));
        w.press_at(point(px(x * z), px(top + y * z)));
        assert_eq!(book(&w, |b| b.state.sel), (2, 1), "{z}");
    }
    // 50% で A 列の右の境目を画面で 16px 引くと、表では 32px 広がる。
    let border = point(px((HDR_W + 64.0) * 0.5), px(top + HDR_H * 0.25));
    w.drag(border, border + point(px(16.0), px(0.0)));
    assert_eq!(book(&w, |b| b.src().col_axis().size(0)), 96.0);
    w.press("zoom-reset");
    assert_eq!(w.read(|v| v.zoom), 1.0);
}

/// グラフを画面で引いた距離は、倍率で割った距離だけ表の上を動く。
#[test]
fn zoom_scales_chart_moves() {
    let mut w = open();
    let top = TITLE_H + TOOLBAR_H + FORMULA_H;
    with_book(&mut w, |b| {
        for (i, v) in ["a", "b", "1", "2"].into_iter().enumerate() {
            b.state.sel = (i / 2, i % 2);
            b.begin_edit(Some(v));
            b.commit_edit();
        }
        b.sel.start_drag((0, 0));
        b.state.sel = (1, 1);
        assert!(
            b.add_chart(crate::chart_edit::NewKind::Bar),
            "{:?}",
            b.notice
        );
    });
    w.keys("secondary-0 secondary-- secondary-- secondary--");
    let rect = |w: &Win<SheetsApp>| book(w, |b| b.chart_outline((2000.0, 1500.0)).unwrap().0);
    let before = rect(&w);
    let from = point(
        px((before.x + before.w / 2.0) * 0.5),
        px(top + (before.y + before.h / 2.0) * 0.5),
    );
    w.drag(from, from + point(px(64.0), px(20.0)));
    let after = rect(&w);
    assert_eq!((after.x - before.x, after.y - before.y), (128.0, 40.0));
}

/// CSV の読み込みの画面で区切りを選んで開くと、その区切りで分かれ、保存もその区切りのまま。
#[test]
fn a_chosen_csv_delimiter_splits_and_is_kept_on_save() {
    // EUC-JP の「東京;1,5」（UTF-8 でも Shift_JIS でも読めないので、読み込みの画面が出る）。
    let body = b"\xc5\xec\xb5\xfe;1,5\r\n";
    let path = std::env::temp_dir().join(format!("ppew-delim-{}.csv", std::process::id()));
    std::fs::write(&path, body).unwrap();
    let file = path.clone();
    let mut w = Win::open(1280.0, 800.0, move |window, cx| {
        SheetsApp::new(Some(file.clone().into()), window, cx)
    });
    w.settle();
    w.press("csv-delim-semicolon");
    w.press("csv-open");
    w.settle();
    let cells = book(&w, |b| (b.src().value(0, 0), b.src().value(0, 1)));
    assert_eq!(cells, ("東京".to_string(), "1,5".to_string()));
    let saved = book(&w, |b| {
        crate::csv_open::save_bytes(b.doc.as_ref().unwrap()).unwrap()
    });
    assert_eq!(saved, body);
    let _ = std::fs::remove_file(path);
}

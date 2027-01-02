//! 本物の窓の道（クリック・キー・焦点・メニュー）を流すテスト。土台は ppew-ui の testkit（D-160）。
//! `recent::app_dir` はテストでは `None` なので、使う人のフォルダには書かない。

use gpui::{point, px};

use crate::format_panel::{Field, Mixed};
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

/// 保存してある .xlsx の空の本（グラフは新しい表には足せないので、グラフのテストはこちら）。
fn open_saved() -> Win<SheetsApp> {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("ppew-win-{n}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("book.xlsx");
    let wb = ppew_sml::new_workbook().unwrap();
    std::fs::write(&path, ppew_sml::save_xlsx_new(&wb).unwrap()).unwrap();
    open_file(&dir, path)
}

fn open_file(dir: &std::path::Path, path: std::path::PathBuf) -> Win<SheetsApp> {
    let backups = dir.join("backups");
    let mut w = Win::open(1280.0, 800.0, move |window, cx| {
        let mut v = SheetsApp::new(None, window, cx);
        v.backups = Some(backups);
        v.open(path, window, cx);
        v
    });
    w.settle();
    w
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

/// 1枚目にまとめて入れる（行・列は 1 始まり）。
fn fill(b: &mut Book, cells: Vec<(i32, i32, String)>) {
    let edit = ppew_sml::Edit::SetInputs { sheet: 0, cells };
    let a = b.doc.as_mut().unwrap().apply(edit).unwrap();
    b.changed(&a.warnings);
}

/// 使っている最後の行・列の先へも動け、番地の欄は表の先へも移れる（166）。
#[gpui::test]
fn last_row_and_col_are_not_walls() {
    let mut w = open();
    with_book(&mut w, |b| {
        let cells = (1..=300)
            .map(|r| (r, 1, r.to_string()))
            .chain((1..=100).map(|c| (1, c, c.to_string())))
            .collect();
        fill(b, cells);
    });
    w.keys("secondary-end down down home");
    w.typ("777");
    w.keys("enter");
    assert_eq!(input(&w, 300, 1), "300");
    assert_eq!(input(&w, 302, 1), "777");
    w.keys("secondary-end right right");
    assert!(book(&w, |b| b.state.sel.1) >= 101);
    w.press("name-box");
    w.typ("ZZ5000");
    w.keys("enter");
    assert_eq!(book(&w, |b| b.state.sel), (4999, 701));
    w.typ("9");
    w.keys("enter down");
    assert_eq!(input(&w, 5000, 702), "9");
    assert_eq!(book(&w, |b| b.state.sel), (5001, 701));
}

/// 最後のマス（XFD1048576）に字があるシートの全選択・合計・コピー・Delete がすぐ終わる（183）。
#[gpui::test]
fn select_all_on_a_huge_used_range_stays_quick() {
    let mut w = open();
    with_book(&mut w, |b| {
        fill(b, vec![(1, 1, "1".into()), (1_048_576, 16_384, "2".into())]);
    });
    let at = std::time::Instant::now();
    w.keys("secondary-a");
    let sum = book(&w, |b| {
        let rect = b.sel.rect(b.state.sel);
        crate::ui_layout::summarize(b.src(), &rect).sum
    });
    assert_eq!(sum, 3.0);
    w.keys("secondary-c");
    assert!(book(&w, |b| b
        .notice
        .as_deref()
        .is_some_and(|n| n.contains("広すぎ"))));
    w.keys("delete");
    assert_eq!(
        (input(&w, 1, 1), input(&w, 1_048_576, 16_384)),
        (String::new(), String::new())
    );
    assert!(
        at.elapsed() < std::time::Duration::from_secs(20),
        "{:?}",
        at.elapsed()
    );
}

/// グラフを選んだ ⌘C は有効セルを写さず知らせる（169: 数字のマスへ貼っても消えない）。
#[gpui::test]
fn copying_a_selected_chart_keeps_the_clipboard() {
    let mut w = open_saved();
    with_book(&mut w, |b| {
        fill(
            b,
            vec![
                (1, 1, "a".into()),
                (2, 1, "c".into()),
                (1, 2, "b".into()),
                (2, 2, "2".into()),
                (4, 4, "9".into()),
            ],
        );
        b.sel.start_drag((0, 0));
        b.state.sel = (1, 1);
        assert!(b.add_chart(crate::chart_edit::NewKind::Bar));
        b.sel.collapse();
        b.state.sel = (9, 9);
    });
    w.keys("secondary-c");
    assert!(book(&w, |b| b
        .notice
        .as_deref()
        .is_some_and(|n| n.contains("グラフ"))));
    w.keys("escape");
    with_book(&mut w, |b| b.state.sel = (3, 3));
    w.keys("secondary-v");
    assert_eq!(input(&w, 4, 4), "9");
}

/// コピーの後に「＋」でシートを足して貼れる（186）。
#[gpui::test]
fn paste_after_adding_a_sheet() {
    let mut w = open();
    with_book(&mut w, |b| {
        fill(b, vec![(1, 1, "5".into()), (4, 4, "9".into())])
    });
    w.keys("secondary-c");
    w.press("sheet-add");
    w.keys("secondary-v");
    assert_eq!(
        book(&w, |b| (b.active, b.src().value(0, 0))),
        (1, "5".to_string())
    );
}

/// 右の欄の「閉じる」をキーボードで押しても、次のキーは表へ届く（187）。
#[gpui::test]
fn closing_a_panel_with_the_keyboard_returns_to_the_grid() {
    let mut closed = false;
    for tabs in 0..20 {
        let mut w = open();
        w.keys("secondary-k");
        w.typ("条件付き書式");
        w.keys("enter");
        assert!(book(&w, |b| b.cond.open));
        w.keys("f6 f6 f6");
        for _ in 0..tabs {
            w.keys("tab");
        }
        w.keys("enter");
        // キーで押したボタンは、キーを離したときに効く。
        w.update(|_, window, cx| {
            window.defer(cx, |window, cx| {
                let keystroke = gpui::Keystroke::parse("enter").unwrap();
                let up = gpui::InputEvent::to_platform_input(gpui::KeyUpEvent { keystroke });
                window.dispatch_event(up, cx);
            });
        });
        w.settle();
        if !book(&w, |b| b.cond.open) {
            closed = true;
            w.typ("7");
            w.keys("enter");
            assert_eq!(input(&w, 1, 1), "7", "Tab {tabs} 回");
            break;
        }
    }
    assert!(closed, "閉じるボタンに届かない");
}

/// 別の窓（新しい表）へ貼っても、値は丸めず、式・書式・罫線・文字の数字が残る（174）。
#[gpui::test]
fn paste_into_another_window_keeps_values_formulas_and_formats() {
    use ppew_sml::{BorderChange, BorderTarget, Edit, FormatChange, LineStyle};
    let mut a = open();
    let mut board = None;
    with_book(&mut a, |b| {
        fill(
            b,
            vec![
                (1, 1, "1.23456789".into()),
                (1, 2, "=A1*2".into()),
                (2, 1, "'001".into()),
                (2, 2, "0.5".into()),
            ],
        );
        let format = |range, change| Edit::SetFormat {
            sheet: 0,
            range,
            change,
        };
        for edit in [
            format(
                (1, 1, 1, 2),
                FormatChange {
                    num_fmt: Some("0.0".into()),
                    bold: Some(true),
                    fill: Some(Some(0xffff00)),
                    ..Default::default()
                },
            ),
            format(
                (1, 1, 2, 2),
                FormatChange {
                    border: Some(BorderChange {
                        target: BorderTarget::All,
                        line: Some((LineStyle::Thin, 0)),
                    }),
                    ..Default::default()
                },
            ),
        ] {
            let done = b.doc.as_mut().unwrap().apply(edit).unwrap();
            b.changed(&done.warnings);
        }
        b.sel.start_drag((0, 0));
        b.sel.set_end((1, 1));
        board = b.copy(false);
    });
    let mut other = open();
    with_book(&mut other, |b| {
        b.state.sel = (2, 2);
        assert!(
            b.paste(board.clone(), ppew_sml::PasteKind::All),
            "{:?}",
            b.notice
        );
    });
    assert_eq!(input(&other, 3, 3), "1.23456789");
    assert_eq!(input(&other, 3, 4), "=C3*2");
    book(&other, |b| {
        let wb = &b.doc.as_ref().unwrap().wb;
        assert_eq!(wb.cell_text(0, 3, 3), "1.2");
        assert_eq!(wb.cell_text(0, 4, 3), "001");
        let f = wb.cell_style(0, 2, 3);
        assert_eq!(
            (f.bold, f.fill, f.num_fmt.as_str()),
            (true, Some(0xffff00), "0.0")
        );
        let g = wb.cell_style(0, 3, 3);
        assert!(g.top.is_some() && g.left.is_some() && !g.bold);
        assert!(b.notice.is_none(), "{:?}", b.notice);
    });
}

/// 道具バーの大きさと数式バーの番地は打てる欄で、打った字はセルに入らない。
#[test]
fn size_and_address_boxes_take_typing() {
    let mut w = open();
    type_in_a1(&mut w, "x");
    w.keys("up");
    w.press("tb-size");
    w.typ("20");
    w.keys("enter");
    assert_eq!(book(&w, |b| b.inspect().unwrap().size), Mixed::Same(20.0));
    assert_eq!(shown(&w, 0), "x");
    // おかしい大きさは断って欄は開いたまま、Esc で元の値へ戻る。
    for bad in ["0", "abc", "99999999999"] {
        w.press("tb-size");
        w.typ(bad);
        w.keys("enter");
        assert!(
            book(&w, |b| b.field.is_some() && b.notice.is_some()),
            "{bad}"
        );
        w.keys("escape");
        assert_eq!(book(&w, |b| b.inspect().unwrap().size), Mixed::Same(20.0));
    }
    w.press("name-box");
    w.typ("a5");
    w.keys("enter");
    assert_eq!(
        book(&w, |b| (b.state.sel, b.field.is_none())),
        ((4, 0), true)
    );
    // 閉じた後のキーは表へ。
    w.keys("right");
    assert_eq!(book(&w, |b| b.state.sel), (4, 1));
    w.press("name-box");
    w.typ("C3:A1");
    w.keys("enter");
    let range = |b: &Book| b.sel.rect(b.state.sel);
    assert_eq!(
        book(&w, range),
        crate::ui_layout::Rect {
            r0: 0,
            c0: 0,
            r1: 2,
            c1: 2
        }
    );
    for bad in ["zzz", "A0", "A9999999", "Sheet1!A1"] {
        w.press("name-box");
        w.typ(bad);
        w.keys("enter");
        assert!(
            book(&w, |b| b.field.is_some() && b.notice.is_some()),
            "{bad}"
        );
        assert_eq!(book(&w, |b| b.state.sel), (0, 0), "{bad}");
        w.keys("escape");
    }
    assert_eq!(shown(&w, 0), "x");
}

/// 道具バーの右端（右の欄のボタン）が、グラフの道具を足した状態でも幅 1280 に収まる。
#[test]
fn toolbar_fits_1280_also_with_chart_tools() {
    let mut w = open_saved();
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
    // グラフの層は表の左上から始まる（ずれると画面の外に描いて何も見えない）。
    let top = w.find("chart-layer").unwrap().top();
    assert_eq!(top, px(TITLE_H + TOOLBAR_H + FORMULA_H));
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
            b.palette_refresh();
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

/// 右の欄を下へ送ったまま▼を押すと、欄が上へ戻って条件の欄が見える（50）。
#[gpui::test]
fn filter_button_scrolls_the_panel_back_to_the_condition() {
    let mut w = open();
    with_book(&mut w, |b| {
        let cells = (1..=30)
            .flat_map(|r| (1..=2).map(move |c| (r, c, format!("v{r}{c}"))))
            .collect();
        fill(b, cells);
        assert!(b.toggle_filter());
    });
    let press = |w: &mut Win<SheetsApp>, col: usize| {
        // 見出しの行（1行目）の右下の▼。
        let x = HDR_W + 64.0 * (col + 1) as f32 - 5.0;
        let y = TITLE_H + TOOLBAR_H + FORMULA_H + HDR_H + ROW_H - 5.0;
        w.press_at(point(px(x), px(y)));
    };
    press(&mut w, 0);
    assert!(book(&w, |b| b.filter.is_some()));
    w.update(|v, _, cx| {
        v.panel_scroll.set_offset(point(px(0.), px(-200.)));
        cx.notify();
    });
    assert!(w.read(|v| v.panel_scroll.offset().y) < px(0.));
    press(&mut w, 1);
    assert_eq!(book(&w, |b| b.filter.as_ref().map(|f| f.col)), Some(2));
    assert_eq!(w.read(|v| v.panel_scroll.offset().y), px(0.));
}

/// グラフを画面で引いた距離は、倍率で割った距離だけ表の上を動く。
#[test]
fn zoom_scales_chart_moves() {
    let mut w = open_saved();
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

/// UX-08・AC-036: 開く→調べる→選ぶ→直す→元に戻す→直す→保存して開き直す。
#[test]
fn clean_data_scans_picks_applies_undoes_and_saves() {
    use ppew_sml::Value;
    let dir = std::env::temp_dir().join(format!("ppew-clean-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("clean.xlsx");
    let mut wb = ppew_sml::new_workbook().unwrap();
    for (row, text) in ["1冊", "12/1/2027", " a  b ", "x", "x"]
        .into_iter()
        .enumerate()
    {
        wb.set_input(0, row as i32 + 1, 1, &format!("'{text}"))
            .unwrap();
    }
    std::fs::write(&path, ppew_sml::save_xlsx_new(&wb).unwrap()).unwrap();

    let p = path.clone();
    let mut w = Win::open(1280.0, 800.0, |window, cx| {
        SheetsApp::new(Some(p.into()), window, cx)
    });
    let value = |w: &Win<SheetsApp>, row| book(w, |b| b.doc.as_ref().unwrap().wb.value(0, row, 1));
    let text = |s: &str| Value::Text(s.into());

    w.press("tb-data");
    w.press("data-5");
    // 調べるだけでは変えない。日付は聞き、同じ行は初め未選択。
    let selected = |w: &Win<SheetsApp>| book(w, |b| b.clean.as_ref().unwrap().selected());
    assert_eq!(selected(&w), 2);
    assert_eq!(value(&w, 1), text("1冊"));
    assert_eq!(book(&w, |b| b.plan((900.0, 600.0)).ref_boxes.len()), 4);

    w.press("clean-date-3");
    w.press("clean-kind-3");
    assert_eq!(selected(&w), 4);
    w.press("clean-apply");
    assert_eq!(value(&w, 1), Value::Number(1.0));
    // 2027-01-12
    assert_eq!(value(&w, 2), Value::Number(46399.0));
    assert_eq!(value(&w, 3), text("a b"));
    assert_eq!(value(&w, 5), Value::Empty);
    assert_eq!(book(&w, |b| b.clean.as_ref().unwrap().fixed), Some(4));

    w.keys("secondary-z");
    assert_eq!(value(&w, 1), text("1冊"));
    assert_eq!(value(&w, 5), text("x"));
    assert!(book(&w, |b| b.clean_stale()));
    w.press("clean-rescan");
    assert_eq!(selected(&w), 2);

    w.press("clean-apply");
    // テストには控えの置き場が無く上書きできないので、別名で保存して開き直す。
    let copy = dir.join("copy.xlsx");
    w.update(|v, window, cx| v.run_command(crate::command_palette::Command::SaveAs, window, cx));
    let to = copy.clone();
    w.cx.simulate_new_path_selection(|_| Some(to));
    w.settle();
    let saved = ppew_sml::open_bytes(&std::fs::read(&copy).unwrap()).unwrap();
    assert_eq!(saved.value(0, 1, 1), Value::Number(1.0));
    assert_eq!(saved.value(0, 2, 1), text("12/1/2027"));
    assert_eq!(saved.value(0, 3, 1), text("a b"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 候補が無ければそう言う。
#[test]
fn clean_data_says_when_there_is_nothing_to_fix() {
    let mut w = open();
    with_book(&mut w, Book::open_clean);
    w.press("tb-side");
    assert!(w.shown("clean-empty"));
    w.press("clean-close");
    assert!(book(&w, |b| b.clean.is_none()));
}

/// UX-07・AC-037〜039: 開く→もとへ進む→さらに進む→戻る→Esc と ✕ で閉じる。表はもとだけ明るい。
#[test]
fn explain_walks_to_the_sources_back_and_closes() {
    let mut w = open();
    with_book(&mut w, |b| {
        for (at, v) in [
            ((0, 0), "10"),
            ((1, 0), "20"),
            ((2, 0), "=SUM(A1:A2)"),
            ((0, 1), "=A3*2"),
        ] {
            b.state.sel = at;
            b.begin_edit(Some(v));
            b.commit_edit();
        }
        b.state.sel = (0, 1);
        b.sel.collapse();
    });
    let at = |w: &Win<SheetsApp>| book(w, |b| b.explain.as_ref().map(|p| p.at));
    let edits = book(&w, |b| b.edits);

    w.press("tb-data");
    w.press("data-6");
    assert_eq!(at(&w), Some((0, 0, 1)));
    assert!(w.shown("explain-sentence"));
    // B1 のもとは A3 だけ: A3 と B1 は明るいまま、A1 は暗くなる。
    let bg = |w: &Win<SheetsApp>, cell| {
        book(w, |b| {
            let p = b.plan((900.0, 600.0));
            p.cells.iter().find(|c| c.at == cell).map(|c| c.bg)
        })
    };
    assert_eq!(bg(&w, (2, 0)), Some(crate::theme::CELL_BG));
    assert_ne!(bg(&w, (0, 0)), Some(crate::theme::CELL_BG));

    w.press("explain-src-0");
    assert_eq!(at(&w), Some((0, 2, 0)));
    assert_eq!(book(&w, |b| b.state.sel), (2, 0));
    assert_eq!(bg(&w, (0, 0)), Some(crate::theme::CELL_BG));
    // SUM の範囲の2つ目のセル（打ち込んだ数）へ。
    w.press("explain-src-1");
    assert_eq!(at(&w), Some((0, 1, 0)));
    let view = book(&w, |b| b.explain.as_ref().unwrap().view.clone());
    assert_eq!((view.formula, view.value.as_str()), (None, "20"));
    assert_eq!(view.used_by.len(), 1, "A3 が使っている");

    w.press("explain-back");
    assert_eq!(at(&w), Some((0, 2, 0)));
    w.press("explain-back");
    assert_eq!(at(&w), Some((0, 0, 1)));
    assert_eq!(book(&w, |b| b.state.sel), (0, 1));
    assert!(!w.shown("explain-back"));
    assert_eq!(book(&w, |b| b.edits), edits, "調べるだけで本は変えない");

    w.keys("escape");
    assert_eq!(at(&w), None);
    assert_eq!(bg(&w, (0, 0)), Some(crate::theme::CELL_BG));
    with_book(&mut w, Book::open_explain);
    w.press("explain-close");
    assert_eq!(at(&w), None);
}

/// 右クリックのメニューから開き、別のシートで使っている所へ進んで戻る。
#[test]
fn explain_opens_from_a_right_click_and_crosses_sheets() {
    let mut w = open_saved();
    with_book(&mut w, |b| {
        b.begin_edit(Some("5"));
        b.commit_edit();
    });
    w.press("sheet-add");
    with_book(&mut w, |b| {
        b.state.sel = (0, 0);
        b.begin_edit(Some("=Sheet1!A1+1"));
        b.commit_edit();
        b.switch(0);
        b.state.sel = (3, 3);
    });
    let top = TITLE_H + TOOLBAR_H + FORMULA_H;
    let a1 = point(px(HDR_W + 5.0), px(top + HDR_H + 3.0));
    right_click(&mut w, a1);
    assert_eq!(book(&w, |b| b.state.sel), (0, 0));
    w.press("cell-0");
    let at = |w: &Win<SheetsApp>| book(w, |b| b.explain.as_ref().map(|p| p.at));
    assert_eq!(at(&w), Some((0, 0, 0)));
    w.press("explain-use-0");
    assert_eq!((at(&w), book(&w, |b| b.active)), (Some((1, 0, 0)), 1));
    w.press("explain-back");
    assert_eq!((at(&w), book(&w, |b| b.active)), (Some((0, 0, 0)), 0));

    // グラフが使っていれば、押すとそのグラフが選ばれる（欄はそのまま）。
    with_book(&mut w, |b| {
        b.explain = None;
        for (i, v) in ["a", "b", "1", "2"].into_iter().enumerate() {
            b.state.sel = (i / 2, i % 2);
            b.begin_edit(Some(v));
            b.commit_edit();
        }
        b.sel.start_drag((0, 0));
        b.state.sel = (1, 1);
        assert!(b.add_chart(crate::chart_edit::NewKind::Bar));
        b.chart_sel = None;
        b.sel.collapse();
        b.state.sel = (1, 1);
        b.open_explain();
    });
    w.press("explain-chart-0");
    assert!(book(&w, |b| b.chart_sel.is_some() && b.explain.is_some()));
}

/// 試し書き: つまみ・ボタン・入力欄で試し、案を残し、表に入れて1回で戻す。試している間は本が変わらない。
#[test]
fn whatif_tries_keeps_plans_and_applies_in_one_undo() {
    let mut w = open();
    with_book(&mut w, |b| {
        // A1「冊数」B1=10、C1=B1*500
        for (c, v) in ["冊数", "10", "=B1*500"].into_iter().enumerate() {
            b.state.sel = (0, c);
            b.begin_edit(Some(v));
            b.commit_edit();
        }
        b.sel.collapse();
        b.state.sel = (0, 1);
    });
    let edits = book(&w, |b| b.edits);
    w.press("tb-data");
    w.press("data-7");
    assert!(w.shown("field-whatif-0"), "欄が開く");
    let cell = |w: &Win<SheetsApp>, c: usize| book(w, |b| b.src().input(0, c));
    let knob = |w: &Win<SheetsApp>| book(w, |b| b.whatif.as_ref().unwrap().knobs[0].value);
    let row = |w: &Win<SheetsApp>| book(w, |b| b.whatif.as_ref().unwrap().rows[0].clone());
    assert_eq!(row(&w).name, "冊数（C1）");
    assert!(!w.shown("whatif-apply"), "変えるまで押せる物を出さない");

    w.press("whatif-plus-0");
    assert_eq!(knob(&w), 11.0);
    assert_eq!((row(&w).now, row(&w).tried), ("5000".into(), "5500".into()));
    assert_eq!(row(&w).diff.as_deref(), Some("+500"));
    w.press("whatif-keep");

    // つまみの右端まで引くと 20。
    let track = w.find("whatif-slider-0").unwrap();
    w.drag(
        track.center(),
        point(track.right() + px(40.0), track.center().y),
    );
    assert_eq!(knob(&w), 20.0);
    w.keys("secondary-a");
    w.press("field-whatif-0");
    with_book(&mut w, |b| {
        let f = b.field.as_mut().unwrap();
        f.input = ppew_ui::line_input::LineInput::new("３０");
    });
    w.keys("enter");
    assert_eq!(knob(&w), 30.0);
    assert_eq!(row(&w).plans, [(1, "5500".into())]);
    // ここまで表は変わらない。
    assert_eq!((cell(&w, 1), book(&w, |b| b.edits)), ("10".into(), edits));

    w.press("whatif-apply");
    assert_eq!(cell(&w, 1), "30");
    assert_eq!(book(&w, |b| b.src().value(0, 2)), "15000");
    assert_eq!(knob(&w), 30.0);
    assert!(!w.shown("whatif-apply"));
    with_book(&mut w, |b| b.undo_redo(false, (800.0, 600.0)));
    assert_eq!(cell(&w, 1), "10");
    assert_eq!(knob(&w), 10.0);

    w.press("whatif-use-1");
    assert_eq!(knob(&w), 11.0);
    w.press("whatif-drop-1");
    assert!(book(&w, |b| b.plans.is_empty()));
    w.keys("escape");
    assert!(book(&w, |b| b.whatif.is_none()));
}

/// 試し書き: 数の無い選択は空の状態、閲覧モードでは開かない・出さない、✕ で閉じる。
#[test]
fn whatif_empty_reader_and_close() {
    let mut w = open();
    with_book(&mut w, Book::open_whatif);
    w.press("tb-side");
    assert!(w.shown("whatif-empty"));
    w.press("whatif-close");
    assert!(book(&w, |b| b.whatif.is_none()));
    with_book(&mut w, |b| {
        b.begin_edit(Some("5"));
        b.commit_edit();
        b.state.sel = (0, 0);
        b.open_whatif();
        b.reader = true;
    });
    assert!(!book(&w, |b| b.whatif_visible()));
    assert!(!w.shown("field-whatif-0"));
    with_book(&mut w, |b| {
        b.whatif = None;
        b.open_whatif();
    });
    assert!(book(&w, |b| b.whatif.is_none()));
}

fn input(w: &Win<SheetsApp>, row: i32, col: i32) -> String {
    book(w, |b| {
        b.doc
            .as_ref()
            .map(|d| d.wb.cell_input(0, row, col))
            .unwrap_or_default()
    })
}

/// 控えのフォルダを一時の場所にして、A1=1・B1=2 の本を開く。(窓, フォルダ, 本の場所)。
fn open_with_backups(name: &str) -> (Win<SheetsApp>, std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("ppew-versions-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("book.xlsx");
    let mut wb = ppew_sml::new_workbook().unwrap();
    for (col, text) in [(1, "1"), (2, "2")] {
        wb.apply(ppew_sml::Edit::SetInput {
            sheet: 0,
            row: 1,
            col,
            text: text.into(),
        })
        .unwrap();
    }
    std::fs::write(&path, ppew_sml::save_xlsx_new(&wb).unwrap()).unwrap();
    let w = open_file(&dir, path.clone());
    (w, dir, path)
}

/// 版を選ぶ → 1セル戻す → 元に戻す → 全部戻す（確認）。控えのファイルは変わらない。
#[test]
fn versions_restore_one_cell_undo_then_all() {
    let (mut w, dir, path) = open_with_backups("restore");
    let backups = dir.join("backups");
    let list = || ppew_ui::files::versions_of(&backups, &path).unwrap();
    assert_eq!(list().len(), 1);
    let first = list()[0].0.clone();
    let first_bytes = std::fs::read(&first).unwrap();
    with_book(&mut w, |b| {
        for (col, v) in [(0, "10"), (1, "20")] {
            b.state.sel = (0, col);
            b.begin_edit(Some(v));
            b.commit_edit();
        }
        b.state.sel = (0, 0);
    });

    w.update(|v, window, cx| v.run_command(crate::command_palette::Command::Versions, window, cx));
    w.settle();
    let diffs = |w: &Win<SheetsApp>| w.read(|v| v.versions.as_ref().map(|v| v.diff.cells.len()));
    assert_eq!(diffs(&w), Some(2));
    w.press("restore-cells");
    assert_eq!(
        (input(&w, 1, 1), input(&w, 1, 2)),
        ("1".into(), "20".into())
    );
    assert_eq!(diffs(&w), Some(1));
    w.keys("secondary-z");
    assert_eq!(input(&w, 1, 1), "10");
    assert_eq!(diffs(&w), Some(2));

    w.press("restore-all");
    w.press("restore-cancel");
    assert_eq!((input(&w, 1, 2), list().len()), ("20".into(), 1));
    w.press("restore-all");
    w.press("restore-ok");
    w.settle();
    assert!(w.read(|v| v.versions.is_none()));
    assert_eq!((input(&w, 1, 1), input(&w, 1, 2)), ("1".into(), "2".into()));
    // 戻す前のいまの内容が控えに残り、前の控えは元のまま。
    assert_eq!(list().len(), 2);
    assert_eq!(std::fs::read(&first).unwrap(), first_bytes);
    let kept = ppew_sml::open_bytes(&std::fs::read(&list()[1].0).unwrap()).unwrap();
    assert_eq!(kept.cell_input(0, 1, 2), "20");
    w.keys("secondary-s");
    w.settle();
    let saved = ppew_sml::open_bytes(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved.cell_input(0, 1, 2), "2");
    std::fs::remove_dir_all(dir).unwrap();
}

/// 壊れた控えはエラーを出すだけ。控えが無ければ説明を出す。Esc で表に戻る。
#[test]
fn versions_broken_and_empty() {
    let (mut w, dir, path) = open_with_backups("broken");
    let backups = dir.join("backups");
    let file = ppew_ui::files::versions_of(&backups, &path).unwrap()[0]
        .0
        .clone();
    std::fs::write(&file, b"PK\x03\x04broken").unwrap();
    let open = |w: &mut Win<SheetsApp>| {
        w.update(|v, window, cx| v.open_versions(window, cx));
        w.settle();
    };
    open(&mut w);
    assert!(w.read(|v| v.versions.as_ref().is_some_and(|v| {
        v.shown.is_none()
            && v.message
                .as_ref()
                .is_some_and(|m| m.starts_with(crate::versions_ui::BROKEN))
    })));
    assert!(!w.shown("restore-all"));
    w.keys("escape");
    assert!(w.read(|v| v.versions.is_none()));
    std::fs::remove_file(&file).unwrap();
    open(&mut w);
    assert!(w.read(|v| v.versions.as_ref().is_some_and(|v| v.items.is_empty())));
    w.press("versions-close");
    assert!(w.read(|v| v.versions.is_none()));
    std::fs::remove_dir_all(dir).unwrap();
}

/// 「写しとして開く」: 選んだ場所へ控えを写して版の画面を閉じる。控えと本は変えない。
#[test]
fn versions_open_as_copy() {
    let (mut w, dir, path) = open_with_backups("copy");
    let backup = ppew_ui::files::versions_of(&dir.join("backups"), &path).unwrap()[0]
        .0
        .clone();
    let before = std::fs::read(&backup).unwrap();
    w.update(|v, window, cx| v.open_versions(window, cx));
    w.settle();
    let to = dir.join("copy.xlsx");
    let chosen = to.clone();
    w.press("open-copy");
    w.cx.simulate_new_path_selection(move |_| Some(chosen));
    w.settle();
    assert!(w.read(|v| v.versions.is_none()));
    assert_eq!(std::fs::read(&to).unwrap(), before);
    assert_eq!(std::fs::read(&backup).unwrap(), before);
    std::fs::remove_dir_all(dir).unwrap();
}

/// UX-03（D-167）: 保存してある表のセルは、場所と表示どおりの文字を持ってコピーできる。
#[test]
fn a_saved_cell_can_be_copied_as_a_link() {
    let path = std::env::temp_dir().join(format!("ppew-sheets-link-{}.csv", std::process::id()));
    std::fs::write(&path, "a,b\nc,1234\n").unwrap();
    let file = path.clone();
    let mut w = Win::open(1280.0, 800.0, move |window, cx| {
        SheetsApp::new(Some(file.into()), window, cx)
    });
    w.settle();
    with_book(&mut w, |b| b.state.sel = (1, 1));
    let copied = book(&w, |b| b.copy_link()).unwrap();
    assert_eq!(
        (copied.cell.as_str(), copied.value.as_str()),
        ("B2", "1234")
    );
    with_book(&mut w, |b| {
        b.begin_edit(Some("9"));
    });
    assert!(
        book(&w, |b| b.copy_link()).is_err(),
        "打っている間は使えない"
    );
    std::fs::remove_file(&path).unwrap();
}

/// 保存先の選択画面が出せないとき、黙って保存したように見せない。
#[test]
fn a_failed_file_dialog_is_shown_on_screen() {
    let mut w = open();
    w.update(|v, _, cx| v.dialog_failed("理由", cx));
    assert!(book(&w, |b| {
        b.notice.as_ref().is_some_and(|n| n.contains("理由"))
    }));
}

fn right_click(w: &mut Win<SheetsApp>, at: gpui::Point<gpui::Pixels>) {
    let (button, modifiers) = (gpui::MouseButton::Right, gpui::Modifiers::default());
    w.cx.simulate_mouse_down(at, button, modifiers);
    w.cx.simulate_mouse_up(at, button, modifiers);
    w.settle();
}

/// セルの右クリック: コピー・貼り付け・消去が効く。閲覧モードでは消去できない。
#[test]
fn right_click_on_a_cell_copies_pastes_and_clears() {
    let mut w = open();
    with_book(&mut w, |b| {
        b.begin_edit(Some("5"));
        b.commit_edit();
        b.state.sel = (0, 0);
    });
    let top = TITLE_H + TOOLBAR_H + FORMULA_H;
    let cell = |row: f32| point(px(HDR_W + 5.0), px(top + HDR_H + ROW_H * row + 3.0));
    right_click(&mut w, cell(0.0));
    w.press("ctx-1"); // コピー
    right_click(&mut w, cell(2.0));
    w.press("ctx-2"); // 貼り付け
    assert_eq!(input(&w, 3, 1), "5");
    right_click(&mut w, cell(2.0));
    w.press("cell-clear");
    assert_eq!(input(&w, 3, 1), "");
    assert_eq!(input(&w, 1, 1), "5");

    w.press("mode-read");
    let reader_top = TITLE_H + crate::ui_layout::READER_BAR_H + FORMULA_H;
    right_click(&mut w, point(px(HDR_W + 5.0), px(reader_top + HDR_H + 3.0)));
    assert!(w.read(|v| v.menu.is_some()));
    assert!(!w.shown("cell-clear") && !w.shown("ctx-0") && w.shown("ctx-1"));
}

/// シートタブの右クリック: そのシートに切り替えて、移動・削除・名前の変更ができる。
#[test]
fn right_click_on_a_sheet_tab() {
    let mut w = open();
    w.press("sheet-add");
    let names =
        |w: &Win<SheetsApp>| book(w, |b| b.tabs().map(|t| t.1.to_string()).collect::<Vec<_>>());
    let before = names(&w);
    let first = w.find("sheet-0").unwrap().center();
    right_click(&mut w, first);
    assert_eq!(book(&w, |b| b.active), 0);
    w.press("ctx-5"); // 右へ移動
    assert_eq!(names(&w), [before[1].clone(), before[0].clone()]);
    let first = w.find("sheet-0").unwrap().center();
    right_click(&mut w, first);
    w.press("ctx-3"); // 削除
    assert_eq!(names(&w), [before[0].clone()]);
    let first = w.find("sheet-0").unwrap().center();
    right_click(&mut w, first);
    w.press("ctx-2"); // 複製
    let copy = format!("{} (2)", before[0]);
    assert_eq!(names(&w), [before[0].clone(), copy]);
    w.keys("secondary-z");
    assert_eq!(names(&w), [before[0].clone()]);
    let first = w.find("sheet-0").unwrap().center();
    right_click(&mut w, first);
    w.press("ctx-0"); // 名前の変更
    assert_eq!(book(&w, |b| b.renaming_tab()), Some(0));
    w.keys("escape");
    w.press("mode-read");
    let first = w.find("sheet-0").unwrap().center();
    right_click(&mut w, first);
    assert!(w.read(|v| v.menu.is_none()));
}

/// グラフの右クリック: グラフを選んでメニューを出し、削除できる（ドラッグは始めない）。
#[test]
fn right_click_on_a_chart_deletes_it() {
    let mut w = open_saved();
    with_book(&mut w, |b| {
        for (i, v) in ["a", "b", "1", "2"].into_iter().enumerate() {
            b.state.sel = (i / 2, i % 2);
            b.begin_edit(Some(v));
            b.commit_edit();
        }
        b.sel.start_drag((0, 0));
        b.state.sel = (1, 1);
        assert!(b.add_chart(crate::chart_edit::NewKind::Bar));
        b.chart_sel = None;
    });
    let r = book(&w, |b| {
        let anchor = &b.charts.views[0].anchor;
        let p = crate::chart_render::place(anchor, b.src(), &b.state, b.panes(), (800.0, 500.0));
        p.unwrap().rect
    });
    let top = TITLE_H + TOOLBAR_H + FORMULA_H;
    let at = point(px(r.x + r.w / 2.0), px(top + r.y + r.h / 2.0));
    right_click(&mut w, at);
    assert!(book(&w, |b| b.chart_index() == Some(0) && !b.chart_dragging()));
    // 対応する種類: 6 項目 + 種類 5 + 削除。
    w.press("ctx-11");
    assert!(book(&w, |b| b.chart_index().is_none()));
    assert!(!w.shown("tb-chart-delete"));
}

/// 別のファイル（開き先）を作る。
fn other_file(dir: &std::path::Path) -> std::path::PathBuf {
    let other = dir.join("other.xlsx");
    let wb = ppew_sml::new_workbook().unwrap();
    std::fs::write(&other, ppew_sml::save_xlsx_new(&wb).unwrap()).unwrap();
    other
}

/// 閉じる・終了・開き直しを頼むと問いが出て、「やめる」で本も編集も残る。
fn assert_leaving_asks(w: &mut Win<SheetsApp>, other: std::path::PathBuf) {
    use crate::save_view::Intent;
    let edits = book(w, |b| b.edits);
    for intent in [
        Intent::Window,
        Intent::Quit,
        Intent::Open {
            path: other,
            opts: Default::default(),
            reload: false,
        },
    ] {
        let closed = w.update(|v, window, cx| v.request_close(intent.clone(), window, cx));
        assert!(!closed, "{intent:?}");
        w.settle();
        assert!(w.read(|v| v.close_ask.is_some()), "{intent:?}");
        w.press("close-cancel");
        assert!(w.read(|v| v.closing.is_none()), "{intent:?}");
        assert_eq!(book(w, |b| b.edits), edits);
    }
}

fn type_in_a1(w: &mut Win<SheetsApp>, text: &str) {
    with_book(w, |b| {
        b.state.sel = (0, 0);
        b.begin_edit(Some(text));
        b.commit_edit();
    });
}

/// 書けなくなったら帯が出て残り（閉じるボタンは無い）、閉じる・終了・開き直しで聞く。書けたら消える。
#[test]
fn unsaved_bar_stays_while_saving_fails_and_leaving_asks() {
    let (mut w, dir, path) = open_with_backups("unsaved-io");
    assert!(!w.shown("unsaved-bar"));
    let point_at = |w: &mut Win<SheetsApp>, to: std::path::PathBuf| {
        with_book(w, |b| {
            let f = b.file.as_mut().unwrap();
            f.watcher.saved(crate::autosave::Stamp::read(&to));
            f.path = to;
        });
    };
    point_at(&mut w, dir.join("gone").join("book.xlsx"));
    type_in_a1(&mut w, "7");
    w.keys("secondary-s");
    w.settle();
    assert!(w.shown("unsaved-bar"));
    assert!(book(&w, |b| {
        let why = b.file.as_ref().unwrap().autosave.not_saved().unwrap();
        why.starts_with(crate::autosave::MSG_FAILED)
    }));
    // ほかの知らせが出ても、閉じても、帯は残る。
    with_book(&mut w, |b| b.notice = Some("別の知らせ".into()));
    w.press("notice-close");
    assert!(w.shown("unsaved-bar") && w.shown("unsaved-undo") && w.shown("unsaved-retry"));
    assert_leaving_asks(&mut w, other_file(&dir));
    point_at(&mut w, path.clone());
    w.press("unsaved-retry");
    w.settle();
    assert!(!w.shown("unsaved-bar"));
    let saved = ppew_sml::open_bytes(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved.cell_input(0, 1, 1), "7");
    let closed =
        w.update(|v, window, cx| v.request_close(crate::save_view::Intent::Window, window, cx));
    assert!(closed);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 中身のせいで保存できない（判定をすり抜けた）本も、帯と確認が出て、元に戻すと保存できて消える。
#[test]
fn unsaved_bar_for_content_that_cannot_be_saved_clears_after_undo() {
    let (mut w, dir, _) = open_with_backups("unsaved-content");
    with_book(&mut w, |b| {
        let doc = b.doc.as_mut().unwrap();
        doc.wb.set_save_target(ppew_sml::SaveTarget::Any);
    });
    // 行の挿入とグラフの追加はまだ一緒に保存できない。
    with_book(&mut w, |b| {
        b.sel.whole = Some(crate::ui_layout::Whole::Rows);
        assert!(b.run_structure(&crate::structure::StructCmd::InsertRows));
        let at = |row, col| ppew_sml::CellAnchor {
            row,
            col,
            ..Default::default()
        };
        let add = ppew_sml::Edit::AddChart {
            sheet: 0,
            anchor: ppew_sml::ChartAnchor::TwoCell {
                from: at(8, 2),
                to: at(20, 8),
            },
            spec: ppew_sml::ChartSpec {
                kind: ppew_core::model::ChartKind::Pie,
                title: None,
                legend: true,
                gridlines: false,
                x_title: None,
                y_title: None,
                colors: Vec::new(),
                data: Some((0, (1, 1, 2, 2))),
            },
        };
        b.doc.as_mut().unwrap().apply(add).unwrap();
    });
    let drafts = use_drafts(&mut w, &dir);
    w.keys("secondary-s");
    wait_draft(&mut w);
    assert!(w.shown("unsaved-bar"));
    assert_eq!(
        crate::drafts::list(Some(&drafts)).len(),
        0,
        "書いている窓の控え"
    );
    assert!(
        book(&w, |b| b
            .draft
            .as_ref()
            .is_some_and(|d| d.0.path().exists())),
        "元の形で書けない中身も控えには残る"
    );
    assert!(
        !w.shown("unsaved-retry"),
        "同じ内容では何度やっても失敗する"
    );
    assert_leaving_asks(&mut w, other_file(&dir));
    w.press("unsaved-undo");
    w.keys("secondary-s");
    w.settle();
    assert!(!w.shown("unsaved-bar"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// 新しい表の初めての保存が失敗したら帯が残り、閉じるときに聞く。
#[test]
fn unsaved_bar_for_a_new_book_that_failed_to_save() {
    let mut w = open();
    type_in_a1(&mut w, "1");
    w.update(|v, window, cx| v.run_command(crate::command_palette::Command::SaveAs, window, cx));
    let to = std::env::temp_dir()
        .join(format!("ppew-no-such-{}", std::process::id()))
        .join("a.xlsx");
    w.cx.simulate_new_path_selection(|_| Some(to));
    w.settle();
    assert!(w.shown("unsaved-bar"));
    let closed =
        w.update(|v, window, cx| v.request_close(crate::save_view::Intent::Quit, window, cx));
    assert!(!closed);
    w.settle();
    assert!(w.read(|v| v.close_ask.is_some()));
}

/// CSV に残らない変更（シートの追加）は、値が書けていても帯を出し、離れる前に聞く。
#[test]
fn unsaved_bar_for_changes_that_csv_cannot_keep() {
    let dir = std::env::temp_dir().join(format!("ppew-csv-drop-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.csv");
    std::fs::write(&path, "1,2\r\n").unwrap();
    let mut w = open_file(&dir, path);
    w.press("sheet-add");
    w.keys("secondary-s");
    w.settle();
    assert!(w.shown("unsaved-bar"));
    assert_leaving_asks(&mut w, other_file(&dir));
    w.keys("secondary-z");
    assert!(!w.shown("unsaved-bar"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// 印刷の設定: 道具バーの右の欄に出て 1280 幅に収まり、押した設定が本と PDF の設定に入って元に戻せる。
#[test]
fn print_panel_sets_and_undoes() {
    let mut w = open_saved();
    w.update(|v, window, cx| {
        v.run_command(crate::command_palette::Command::PrintSettings, window, cx);
    });
    w.settle();
    assert!(w.shown("print-panel"));
    for id in ["print-paper-4", "print-scale-3", "print-run-1"] {
        assert!(w.find(id).unwrap().right() <= px(1280.0), "{id}");
    }
    w.press("print-paper-1");
    w.press("print-orient-1");
    with_book(&mut w, |b| {
        b.state.sel = (2, 1);
    });
    w.press("print-area-0");
    let info = book(&w, |b| b.print_info());
    assert_eq!(
        (info.paper, info.landscape, info.print_area),
        (Some(8), true, Some((2, 1, 2, 1)))
    );
    with_book(&mut w, Book::sync_prints);
    assert!(book(&w, |b| b.prints[0].landscape));
    with_book(&mut w, |b| b.undo_redo(false, (800.0, 600.0)));
    assert_eq!(book(&w, |b| b.print_info().print_area), None);
    w.keys("escape");
    assert!(!w.shown("print-panel"));
}

/// UX-02: データのメニューから開き、項目を押すとそのセルへ移り、直すと一覧から消える。
#[test]
fn preflight_lists_jumps_and_closes() {
    let mut w = open();
    with_book(&mut w, |b| {
        b.state.sel = (4, 2);
        b.begin_edit(Some("=1/0"));
        b.commit_edit();
        b.state.sel = (0, 0);
        b.sel.collapse();
    });
    w.press("tb-data");
    w.press("data-10");
    let count = |w: &Win<SheetsApp>| book(w, |b| b.preflight.as_ref().map(Vec::len));
    assert_eq!(count(&w), Some(1));
    w.press("preflight-item-0");
    assert_eq!(book(&w, |b| b.state.sel), (4, 2));
    with_book(&mut w, |b| {
        b.begin_edit(Some("1"));
        b.commit_edit();
    });
    assert_eq!(count(&w), Some(0));
    w.press("preflight-close");
    assert_eq!(count(&w), None);
}

#[gpui::test]
fn selection_is_not_hidden_behind_the_bottom_bar() {
    let dir = std::env::temp_dir().join(format!("ppew-covered-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.csv");
    std::fs::write(&path, "1\r\n".repeat(200)).unwrap();
    let mut w = open_file(&dir, path);
    assert!(w.shown("notices"), "CSV の注意の帯が出る");
    w.keys("secondary-down");
    let (bottom, height) = w.update(|v, window, _| {
        let l = v.layout(window);
        let crate::Phase::Ready(b) = &v.phase else {
            panic!("開けていない");
        };
        let bottom = crate::HDR_H + 200.0 * crate::ROW_H - b.state.scroll.1;
        assert!(l.covered >= 36.0, "帯の高さを測れていない");
        (bottom, l.grid_size.1 - l.covered)
    });
    assert!(height > 0.0 && bottom <= height + 0.5, "{bottom} {height}");
}

#[gpui::test]
fn sum_key_starts_a_sum_of_the_numbers_above() {
    let mut w = open();
    type_in_a1(&mut w, "1");
    w.keys("down 2 enter");
    w.keys("alt-=");
    w.keys("enter");
    let total = w.update(|v, _, _| {
        let crate::Phase::Ready(b) = &v.phase else {
            panic!("開けていない");
        };
        b.src().value(2, 0)
    });
    assert_eq!(total, "3");
}

/// 控えのフォルダを一時の場所にした新しい表。(窓, フォルダ)。
fn open_new_with_drafts(name: &str) -> (Win<SheetsApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("ppew-drafts-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut w = open();
    let d = dir.clone();
    w.update(move |v, _, _| v.drafts_dir = Some(d));
    (w, dir)
}

/// A1 に打ち、手が止まるまで待つ。
fn type_and_wait(w: &mut Win<SheetsApp>, text: &str) {
    type_in_a1(w, text);
    w.settle();
    w.cx.executor().advance_clock(crate::autosave::DELAY);
    w.settle();
}

fn drafts_in(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    crate::drafts::list(Some(dir))
        .into_iter()
        .map(|(p, _)| p)
        .collect()
}

/// 書いていた窓（落ちたのと同じく握りを離す）の控えを、起動画面の道で開き直す。
fn crash_and_reopen(mut w: Win<SheetsApp>, dir: &std::path::Path) -> Win<SheetsApp> {
    assert!(
        drafts_in(dir).is_empty(),
        "書いている窓の控えは戻せない扱い"
    );
    let d = dir.to_path_buf();
    w.update(move |v, window, cx| {
        v.draft_task = None;
        v.phase = Phase::Start { error: None };
        let found = drafts_in(&d);
        assert_eq!(found.len(), 1);
        let p = found[0].clone();
        v.drafts_dir = Some(d);
        v.open(p, window, cx);
    });
    w.settle();
    w
}

#[test]
fn draft_is_restored_after_a_crash_and_the_draft_stays_intact() {
    let (mut w, dir) = open_new_with_drafts("restore");
    type_and_wait(&mut w, "42");
    let mut w = crash_and_reopen(w, &dir);
    assert_eq!(input(&w, 1, 1), "42");
    assert!(book(&w, |b| b.file.is_none() && b.unsaved_new()));
    let path = book(&w, |b| {
        b.draft.as_ref().map(|(d, _)| d.path().to_path_buf())
    })
    .unwrap();
    let before = std::fs::read(&path).unwrap();
    w.cx.executor().advance_clock(crate::autosave::DELAY);
    w.settle();
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "開いただけでは書き直さない"
    );
    type_and_wait(&mut w, "43");
    let wb = ppew_sml::open_bytes(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(wb.cell_input(0, 1, 1), "43", "同じ控えに書き続ける");
    // 戻した表も保存でき、保存したら控えは消える。
    w.keys("secondary-s");
    let to = dir.join("restored.xlsx");
    w.cx.simulate_new_path_selection(|_| Some(to.clone()));
    w.settle();
    let wb = ppew_sml::open_bytes(&std::fs::read(&to).unwrap()).unwrap();
    assert_eq!(wb.cell_input(0, 1, 1), "43");
    assert!(!path.exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn draft_is_removed_when_saved_or_discarded() {
    let (mut w, dir) = open_new_with_drafts("save");
    type_and_wait(&mut w, "1");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "控えと .lock");
    w.keys("secondary-s");
    let to = dir.join("saved").join("a.xlsx");
    std::fs::create_dir_all(dir.join("saved")).unwrap();
    w.cx.simulate_new_path_selection(|_| Some(to.clone()));
    w.settle();
    assert!(to.exists());
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        1,
        "saved だけ残る"
    );

    let (mut w, dir2) = open_new_with_drafts("discard");
    type_and_wait(&mut w, "1");
    w.update(|v, window, cx| v.request_close(crate::save_view::Intent::Window, window, cx));
    w.settle();
    // 押すと窓が閉じるので、`press`（後で窓を描き直す）は使わない。
    let at = w.find("close-discard").unwrap().center();
    w.cx.simulate_click(at, gpui::Modifiers::default());
    assert_eq!(std::fs::read_dir(&dir2).unwrap().count(), 0);
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_dir_all(dir2).unwrap();
}

/// 手が止まる前に終了しても、控えに残る。
#[test]
fn draft_is_written_when_the_app_quits() {
    let (mut w, dir) = open_new_with_drafts("quit");
    type_in_a1(&mut w, "7");
    w.update(|v, _, _| v.flush_on_quit());
    let path = book(&w, |b| {
        b.draft.as_ref().map(|(d, _)| d.path().to_path_buf())
    })
    .unwrap();
    let wb = ppew_sml::open_bytes(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(wb.cell_input(0, 1, 1), "7");
    std::fs::remove_dir_all(dir).unwrap();
}

/// 控えのフォルダを足して、`dir` の下に書く。
fn use_drafts(w: &mut Win<SheetsApp>, dir: &std::path::Path) -> std::path::PathBuf {
    let drafts = dir.join("drafts");
    let d = drafts.clone();
    w.update(move |v, _, _| v.drafts_dir = Some(d));
    drafts
}

fn wait_draft(w: &mut Win<SheetsApp>) {
    w.settle();
    w.cx.executor().advance_clock(crate::autosave::DELAY);
    w.settle();
}

fn draft_cell(w: &Win<SheetsApp>, row: i32, col: i32) -> String {
    let path = book(w, |b| b.draft.as_ref().map(|(d, _)| d.path().to_path_buf())).unwrap();
    let wb = ppew_sml::open_bytes(&std::fs::read(path).unwrap()).unwrap();
    wb.cell_input(0, row, col)
}

/// 書けない場所: 控えに残り、本体に書けたら消える。
#[test]
fn draft_of_a_book_that_cannot_be_written_is_removed_once_saved() {
    let (mut w, dir, path) = open_with_backups("draft-io");
    let drafts = use_drafts(&mut w, &dir);
    let point_at = |w: &mut Win<SheetsApp>, to: std::path::PathBuf| {
        with_book(w, |b| {
            let f = b.file.as_mut().unwrap();
            f.watcher.saved(crate::autosave::Stamp::read(&to));
            f.path = to;
        });
    };
    point_at(&mut w, dir.join("gone").join("book.xlsx"));
    type_in_a1(&mut w, "7");
    w.keys("secondary-s");
    wait_draft(&mut w);
    assert_eq!(draft_cell(&w, 1, 1), "7");
    point_at(&mut w, path);
    w.press("unsaved-retry");
    w.settle();
    assert_eq!(std::fs::read_dir(drafts).unwrap().count(), 0);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 外で変更されて選択待ち: 控えに自分の編集が残り、外の版は書き換えない。戻すと名前の無い表。
#[test]
fn draft_keeps_my_edits_while_an_external_change_waits() {
    let (mut w, dir, path) = open_with_backups("draft-external");
    let drafts = use_drafts(&mut w, &dir);
    std::fs::write(&path, b"changed outside").unwrap();
    w.cx.executor().advance_clock(crate::autosave::POLL);
    w.settle();
    type_in_a1(&mut w, "9");
    wait_draft(&mut w);
    assert_eq!(draft_cell(&w, 1, 1), "9");
    assert_eq!(std::fs::read(&path).unwrap(), b"changed outside");
    let w = crash_and_reopen(w, &drafts);
    assert_eq!(input(&w, 1, 1), "9");
    assert!(book(&w, |b| b.file.is_none() && b.unsaved_new()));
    assert_eq!(std::fs::read(&path).unwrap(), b"changed outside");
    std::fs::remove_dir_all(dir).unwrap();
}

/// CSV に残らない数式は控えに残る。「保存せずに閉じる」で消える。
#[test]
fn draft_keeps_formulas_of_a_csv_until_discarded() {
    let dir = std::env::temp_dir().join(format!("ppew-draft-csv-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.csv");
    std::fs::write(&path, "1,2\r\n").unwrap();
    let mut w = open_file(&dir, path);
    let drafts = use_drafts(&mut w, &dir);
    type_in_a1(&mut w, "=2+3");
    wait_draft(&mut w);
    w.cx.executor().advance_clock(crate::autosave::DELAY);
    w.settle();
    assert_eq!(draft_cell(&w, 1, 1), "=2+3");
    w.update(|v, window, cx| v.request_close(crate::save_view::Intent::Window, window, cx));
    w.settle();
    let at = w.find("close-discard").unwrap().center();
    w.cx.simulate_click(at, gpui::Modifiers::default());
    assert_eq!(std::fs::read_dir(drafts).unwrap().count(), 0);
    std::fs::remove_dir_all(dir).unwrap();
}

/// .xls は上書きしない: 控えに残り、元のファイルはそのまま。「別名で保存」で .xlsx にしたら消える。
#[test]
fn draft_of_an_xls_stays_until_saved_as_xlsx() {
    let dir = std::env::temp_dir().join(format!("ppew-draft-xls-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.xls");
    let original = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini.xls"
    ))
    .unwrap();
    std::fs::write(&path, &original).unwrap();
    let mut w = open_file(&dir, path.clone());
    let drafts = use_drafts(&mut w, &dir);
    type_in_a1(&mut w, "5");
    wait_draft(&mut w);
    assert_eq!(draft_cell(&w, 1, 1), "5");
    w.update(|v, window, cx| v.run_command(crate::command_palette::Command::SaveAs, window, cx));
    let to = dir.join("b.xlsx");
    w.cx.simulate_new_path_selection(|_| Some(to.clone()));
    w.settle();
    assert!(to.exists());
    assert_eq!(std::fs::read_dir(drafts).unwrap().count(), 0);
    assert_eq!(std::fs::read(path).unwrap(), original);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 控えを作れないまま別名で保存しても、自動保存は黙って止まらない（書いた先の控えを取り直す）。
#[test]
fn autosave_resumes_after_save_as_when_the_backup_had_failed() {
    let (w, dir, path) = open_with_backups("save-as-backup");
    drop(w);
    // 控えのフォルダの場所にファイルを置いて、控えを作れなくする。
    std::fs::remove_dir_all(dir.join("backups")).unwrap();
    std::fs::write(dir.join("backups"), b"x").unwrap();
    let mut w = open_file(&dir, path);
    std::fs::remove_file(dir.join("backups")).unwrap();
    let to = dir.join("copy.xlsx");
    w.update(|v, window, cx| v.run_command(crate::command_palette::Command::SaveAs, window, cx));
    let chosen = to.clone();
    w.cx.simulate_new_path_selection(move |_| Some(chosen));
    w.settle();
    type_in_a1(&mut w, "43");
    w.settle();
    // 自動保存の時刻は実時計なので、予約の条件を見てから ⌘S で書く。
    let due = book(&w, |b| {
        let later = std::time::Instant::now() + crate::autosave::DELAY;
        b.file.as_ref().is_some_and(|f| f.autosave.due(later))
    });
    assert!(due, "自動保存が止まっている");
    w.keys("secondary-s");
    w.settle();
    let wb = ppew_sml::open_bytes(&std::fs::read(&to).unwrap()).unwrap();
    assert_eq!(wb.cell_input(0, 1, 1), "43");
    std::fs::remove_dir_all(dir).unwrap();
}

/// 読み取り専用のファイルは ⌘S でも上書きしない（開いた後に印が付いても）。
#[test]
fn save_key_refuses_a_read_only_file() {
    let (mut w, dir, path) = open_with_backups("locked");
    let mut perm = std::fs::metadata(&path).unwrap().permissions();
    perm.set_readonly(true);
    std::fs::set_permissions(&path, perm).unwrap();
    let state = || {
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        (std::fs::read(&path).unwrap(), modified)
    };
    let before = state();
    type_in_a1(&mut w, "43");
    w.keys("secondary-s");
    w.settle();
    assert!(before == state());
    let why = book(&w, |b| {
        let f = b.file.as_ref().unwrap();
        f.autosave.not_saved().map(str::to_string)
    });
    assert_eq!(why.as_deref(), Some(crate::autosave::MSG_READONLY));
    std::fs::remove_dir_all(dir).unwrap();
}

/// 別名保存は拡張子を後ろに足し、選んだ名前と違う書き先が既にあれば上書きしない。
#[test]
fn save_as_never_overwrites_a_file_that_was_not_chosen() {
    let (mut w, dir, _) = open_with_backups("save-as-name");
    for name in ["a.xlsx", "報告2026.xlsx", "b.xlsx"] {
        std::fs::write(dir.join(name), b"keep").unwrap();
    }
    for name in ["a.xls", "報告2026.12", "b"] {
        w.update(|v, window, cx| {
            v.run_command(crate::command_palette::Command::SaveAs, window, cx)
        });
        let to = dir.join(name);
        w.cx.simulate_new_path_selection(move |_| Some(to));
        w.settle();
    }
    for name in ["a.xlsx", "報告2026.xlsx", "b.xlsx"] {
        assert_eq!(std::fs::read(dir.join(name)).unwrap(), b"keep", "{name}");
    }
    assert!(dir.join("a.xls.xlsx").exists());
    assert!(dir.join("報告2026.12.xlsx").exists());
    let notice = book(&w, |b| b.notice.clone().unwrap_or_default());
    assert!(notice.contains("b.xlsx"), "{notice}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// 拡張子を足した先に別のファイルがあれば、上書きしない（選択画面の上書き確認を通っていない）。
#[test]
fn pdf_export_and_version_copy_do_not_overwrite_a_renamed_target() {
    let (mut w, dir, _) = open_with_backups("renamed");
    let pdf = dir.join("out.pdf");
    let xlsx = dir.join("copy.xlsx");
    std::fs::write(&pdf, b"someone else").unwrap();
    std::fs::write(&xlsx, b"someone else").unwrap();
    with_book(&mut w, |b| {
        b.begin_edit(Some("1"));
        b.commit_edit();
    });
    w.update(|v, window, cx| v.run_command(crate::command_palette::Command::ExportPdf, window, cx));
    let typed = pdf.with_extension("");
    w.cx.simulate_new_path_selection(move |_| Some(typed));
    w.settle();
    assert_eq!(std::fs::read(&pdf).unwrap(), b"someone else");
    w.update(|v, window, cx| v.open_versions(window, cx));
    w.settle();
    w.press("open-copy");
    let typed = xlsx.with_extension("");
    w.cx.simulate_new_path_selection(move |_| Some(typed));
    w.settle();
    assert_eq!(std::fs::read(&xlsx).unwrap(), b"someone else");
    std::fs::remove_dir_all(dir).unwrap();
}

/// CSV に残らない変更（追加したシート）があるときは、全部戻すを断る（控えの CSV には値しか残らない）。
#[test]
fn versions_restore_all_refuses_when_csv_cannot_keep_changes() {
    let dir = std::env::temp_dir().join(format!("ppew-csv-restore-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.csv");
    std::fs::write(&path, "1,2\r\n").unwrap();
    let mut w = open_file(&dir, path);
    w.press("sheet-add");
    w.settle();
    w.update(|v, window, cx| v.open_versions(window, cx));
    w.settle();
    w.press("restore-all");
    w.press("restore-ok");
    w.settle();
    assert_eq!(book(&w, |b| b.sheets.len()), 2);
    assert!(w.read(|v| v.versions.as_ref().is_some_and(|v| v.message.is_some())));
    std::fs::remove_dir_all(dir).unwrap();
}

/// 外で消された表は、編集していなくても聞かずに閉じない。
#[test]
fn closing_a_book_deleted_outside_asks_first() {
    let (mut w, dir, path) = open_with_backups("close-deleted");
    std::fs::remove_file(&path).unwrap();
    let closed =
        w.update(|v, window, cx| v.request_close(crate::save_view::Intent::Window, window, cx));
    assert!(!closed);
    w.settle();
    assert!(w.read(|v| v.close_ask.as_deref() == Some(ppew_ui::files::MSG_MISSING)));
    std::fs::remove_dir_all(dir).unwrap();
}

/// 画面に出す A 列の `r` 行目の文字（正確な値への置き換えは `plan` でする）。
fn shown(w: &Win<SheetsApp>, r: usize) -> String {
    book(w, |b| {
        let p = b.plan((900.0, 600.0));
        let c = p.cells.iter().find(|c| c.at == (r, 0));
        c.map(|c| c.text.clone()).unwrap_or_default()
    })
}

/// 精度の設定: ⌘K の機能で切り替え、セルの表示・「！」・直す・元に戻すまで通す。
#[test]
fn precision_exact_view_marks_and_fixes_a_rounding_mismatch() {
    use crate::command_palette::Command;
    use ppew_sml::Precision;

    let mut w = open();
    with_book(&mut w, |b| {
        for (i, v) in ["49", "=1/3", "=INT(1/A1*A1)", "=1/97"]
            .into_iter()
            .enumerate()
        {
            b.state.sel = (i, 0);
            b.begin_edit(Some(v));
            b.commit_edit();
        }
        b.state.sel = (2, 0);
    });
    let text = shown;
    let marks = |w: &mut Win<SheetsApp>| w.shown(&format!("exact-mark-{}", 2 * 16384));
    let plain = text(&w, 1);
    assert!(!marks(&mut w) && !w.shown("exact-note"));

    w.update(|v, window, cx| v.run_command(Command::Precision(Precision::ExactView), window, cx));
    assert_eq!(text(&w, 1), "0.3\u{307}");
    assert!(book(&w, |b| b.notice.as_deref().is_some_and(|n| {
        n.contains(crate::precision_ui::ABOUT_TEXT)
    })));
    assert!(marks(&mut w) && w.shown("exact-note"));
    // コピーは普通の数字。
    with_book(&mut w, |b| b.state.sel = (1, 0));
    let copied = w.update(|v, _, _| match &mut v.phase {
        Phase::Ready(b) => b.copy(false),
        _ => None,
    });
    assert!(copied.is_some_and(|t| t.trim().starts_with("0.333333")));
    // 長い循環はセルで「…」。
    assert!(text(&w, 3).ends_with('…'));

    // 「！」を押すと右の欄が開き、直すと印が消える。
    w.press(&format!("exact-mark-{}", 2 * 16384));
    assert_eq!(book(&w, |b| b.state.sel), (2, 0));
    assert!(w.read(|v| v.panel.is_open()) && w.shown("exact-close"));
    w.press("exact-fix");
    assert_eq!(text(&w, 2), "1");
    assert!(book(&w, |b| b.formula_text().contains("ROUND")));
    assert!(!marks(&mut w) && !w.shown("exact-fix"));
    w.keys("secondary-z");
    assert!(marks(&mut w));

    // 元に戻すは設定にも効き、表示が戻る。
    w.update(|v, window, cx| v.run_command(Command::Precision(Precision::Excel), window, cx));
    assert_eq!(text(&w, 1), plain);
    assert!(!marks(&mut w) && !w.shown("exact-note"));
    w.keys("secondary-z");
    assert_eq!(text(&w, 1), "0.3\u{307}");
    w.keys("secondary-z");
    w.keys("secondary-z");
}

/// データのメニューからも切り替えられる。正確な表示のまま入力しても、数式のセルは追いつく。
#[test]
fn precision_menu_switches_and_cells_follow_edits() {
    let mut w = open();
    with_book(&mut w, |b| {
        for (i, v) in ["3", "=1/A1"].into_iter().enumerate() {
            b.state.sel = (i, 0);
            b.begin_edit(Some(v));
            b.commit_edit();
        }
    });
    w.press("tb-data");
    w.press("precision-exact");
    let text = |w: &Win<SheetsApp>| shown(w, 1);
    assert_eq!(text(&w), "0.3\u{307}");
    with_book(&mut w, |b| {
        b.state.sel = (0, 0);
        b.begin_edit(Some("6"));
        b.commit_edit();
    });
    assert_eq!(text(&w), "0.16\u{307}");
}

/// D-211: ⌘C は文字（タブ区切り）に、見た目ごと貼るための表を添える。
#[test]
fn copy_attaches_the_table_with_its_look() {
    let mut w = open();
    with_book(&mut w, |b| {
        b.begin_edit(Some("10"));
        b.commit_edit();
    });
    w.update(|v, _, cx| {
        v.run_format(
            &crate::format_panel::FormatCmd::Toggle(crate::format_panel::Flag::Bold),
            cx,
        )
    });
    w.keys("secondary-c");
    let item = w
        .update(|_, _, cx| cx.read_from_clipboard())
        .expect("クリップボード");
    assert_eq!(item.text().as_deref().map(str::trim), Some("10"));
    let table = item
        .metadata()
        .and_then(|m| ppew_core::clip_table::ClipTable::decode(m))
        .expect("表");
    let cell = &table.rows[0][0];
    assert!(cell.text == "10" && cell.bold);
    assert_eq!(cell.align, ppew_core::model::Align::Right);
}

/// グラフを選んでいる間の文字入力（IME の変換中も）はセルに入れない。
#[test]
fn typing_with_a_chart_selected_does_not_reach_the_cell() {
    let mut w = open_saved();
    with_book(&mut w, |b| {
        for (i, v) in ["a", "b", "1", "2"].into_iter().enumerate() {
            b.state.sel = (i / 2, i % 2);
            b.begin_edit(Some(v));
            b.commit_edit();
        }
        b.sel.start_drag((0, 0));
        b.state.sel = (1, 1);
        assert!(b.add_chart(crate::chart_edit::NewKind::Bar));
    });
    w.keys("x y");
    assert!(book(&w, |b| b.edit.is_none() && b.chart_index().is_some()));
    with_book(&mut w, |b| {
        b.mark_text(None, "あ");
        b.type_text(None, "亜");
        assert!(b.edit.is_none() && !b.accepts_text());
    });
}

/// B2 から F6 へドラッグ・Shift+クリック・Shift+矢印しても、有効セルは始点のまま（Excel と同じ）。
#[test]
fn a_dragged_range_keeps_the_start_as_the_active_cell() {
    let mut w = open();
    let top = TITLE_H + TOOLBAR_H + FORMULA_H;
    let at = |r: f32, c: f32| {
        point(
            px(HDR_W + 64.0 * c + 30.0),
            px(top + HDR_H + ROW_H * r + 3.0),
        )
    };
    let range = |w: &Win<SheetsApp>| {
        book(w, |b| {
            (
                b.state.sel,
                crate::ui_layout::name_box(&b.sel.rect(b.state.sel)),
            )
        })
    };
    w.drag(at(1.0, 1.0), at(5.0, 5.0));
    assert_eq!(range(&w), ((1, 1), "B2:F6".to_string()));
    w.keys("shift-down");
    assert_eq!(range(&w), ((1, 1), "B2:F7".to_string()));
    w.cx.simulate_click(at(2.0, 2.0), gpui::Modifiers::shift());
    w.settle();
    assert_eq!(range(&w), ((1, 1), "B2:C3".to_string()));
    w.keys("x enter");
    assert_eq!(book(&w, |b| b.src().value(1, 1)), "x");
}

/// ⌘K の欄・右の欄・セルの編集中に ⌘V で文字を貼れる（1行の欄は改行を落とし、セルは残す。表には貼らない）。
#[test]
fn one_line_inputs_accept_paste() {
    let mut w = open();
    w.update(|_, _, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("太\n字".into())));
    let text = |w: &Win<SheetsApp>| book(w, |b| b.active_input().map(|i| i.text().to_string()));
    w.keys("secondary-k secondary-v");
    assert_eq!(text(&w).as_deref(), Some("太字"));
    w.keys("escape secondary-f");
    w.keys("secondary-v");
    assert_eq!(text(&w).as_deref(), Some("太字"));
    w.keys("escape");
    with_book(&mut w, |b| b.begin_edit(Some("")));
    w.keys("secondary-v");
    assert_eq!(text(&w).as_deref(), Some("太\n字"));
}

/// 主な画面のボタンと欄に、役割と名前がある（188）。
#[gpui::test]
fn buttons_and_fields_are_named_for_screen_readers() {
    use gpui::Role;
    let mut w = open();
    let s = w.spoken();
    s.has(Role::Button, "太字");
    let undo = if cfg!(target_os = "macos") {
        "元に戻す（⌘Z）"
    } else {
        "元に戻す（Ctrl+Z）"
    };
    s.has(Role::Button, undo);
    s.has(Role::Button, "機能を検索");
    s.has(Role::Tab, "Sheet1");
    s.has(Role::TextInput, "数式バー");
    s.has(Role::TextInput, "名前ボックス");
    s.has(Role::TextInput, "文字の大きさ");
}

/// 編集中の欄をクリック・ドラッグして文字を選び、Alt+Enter で改行できる。
#[test]
fn cell_editor_click_drag_and_alt_enter() {
    let mut w = open();
    w.keys("x y z alt-enter w");
    assert_eq!(book(&w, |b| b.formula_text()), "xyz\nw");
    let top = TITLE_H + TOOLBAR_H + FORMULA_H;
    let cell = point(px(HDR_W + 3.0), px(top + HDR_H + 4.0));
    let far = point(px(HDR_W + 60.0), cell.y);
    w.drag(cell, far);
    assert_eq!(
        book(&w, |b| b.edit_view().and_then(|v| v.selection)),
        Some(0..3)
    );
}

/// 値の種類が多いフィルターの一覧は、つぶれずに送れる（行が欠けず、一覧の高さは 240 まで）。
#[test]
fn filter_value_list_keeps_row_height_with_many_values() {
    let mut w = open();
    with_book(&mut w, |b| {
        for i in 0..40 {
            b.state.sel = (i, 0);
            b.begin_edit(Some(&format!("v{i:02}")));
            b.commit_edit();
        }
        b.state.sel = (0, 0);
        assert!(b.toggle_filter(), "{:?}", b.notice);
        assert!(b.open_filter(1), "{:?}", b.notice);
    });
    w.update(|v, _, cx| {
        v.panel.reveal(1280.0);
        cx.notify();
    });
    let first = w.find("f-val-0").expect("一覧の行");
    assert!(first.size.height >= px(16.0), "{first:?}");
    let list = w.find("f-list").expect("一覧");
    assert!(list.size.height <= px(240.0), "{list:?}");
}

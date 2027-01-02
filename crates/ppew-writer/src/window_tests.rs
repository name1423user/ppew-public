//! 本物の窓の道（クリック・キー・焦点・メニュー）を流すテスト。土台は ppew-ui の testkit（D-160）。

use gpui::{Pixels, Point, point, px};
use ppew_wml::edit::Pos;
use ppew_wml::model::{Block, Paragraph};

use crate::WriterApp;
use crate::command_palette::Command;
use crate::flow_tests::Desk;
use crate::page_view::PX_PER_PT;
use crate::screen::Menu;
use crate::table_ui::{self, TableSel};
use crate::testkit::Win;
use crate::text_input::TextInput;
use crate::ui_layout::SideTab;
use ppew_wml::image_edit::is_image;

/// 文書を開いた窓。`desk` は一時ファイルの持ち主。
struct App {
    win: Win<WriterApp>,
    desk: Desk,
}

impl std::ops::Deref for App {
    type Target = Win<WriterApp>;
    fn deref(&self) -> &Self::Target {
        &self.win
    }
}

impl std::ops::DerefMut for App {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.win
    }
}

impl App {
    fn new(name: &str, text: &str) -> Self {
        Self::on(Desk::new(&format!("win-{name}"), text))
    }

    /// 机の文書を保存して窓で開く。
    fn on(desk: Desk) -> Self {
        let path = desk.path.clone();
        let win = Win::open(1440., 900., |w, cx| {
            WriterApp::watch_close(w, cx);
            WriterApp::new(cx, false, Some(path))
        });
        assert!(win.read(|v| v.open.is_some() && !v.loading));
        Self { win, desk }
    }

    fn text(&self) -> String {
        self.read(|v| v.open.as_ref().unwrap().input.text())
    }

    fn input<R>(&self, f: impl FnOnce(&TextInput) -> R) -> R {
        self.read(|v| f(&v.open.as_ref().unwrap().input))
    }

    fn head(&self) -> Pos {
        self.input(|t| t.head())
    }

    fn para(&self, block: usize) -> Paragraph {
        self.input(|t| match &t.editor().document().body[block] {
            Block::Paragraph(p) => p.clone(),
            other => panic!("{other:?}"),
        })
    }

    /// キャレットのあるセル（行・列）。
    fn cell(&self) -> Option<(usize, usize)> {
        self.input(|t| t.cell().map(|c| (c.row, c.cell)))
    }

    /// 最初の表のセルの文字（段落は `/` でつなぐ）。
    fn cell_text(&self, row: usize, col: usize) -> String {
        self.input(|t| {
            let body = &t.editor().document().body;
            let t = body.iter().find_map(|b| match b {
                Block::Table(t) => Some(t),
                _ => None,
            });
            let paras = t.unwrap().rows[row].cells[col]
                .iter()
                .filter_map(|b| match b {
                    Block::Paragraph(p) => Some(p.runs.iter().map(|r| r.text.as_str()).collect()),
                    _ => None,
                });
            paras.collect::<Vec<String>>().join("/")
        })
    }

    /// 1ページ目のセルの真ん中の、画面の上の点。
    fn cell_at(&self, row: usize, col: usize) -> Point<Pixels> {
        self.read(|v| {
            let cells = v.open.as_ref().unwrap().view.cells(0);
            let c = cells.iter().find(|c| (c.row, c.cell) == (row, col));
            let r = c.unwrap().rect;
            on_paper(v, 0, r.x + r.width / 2.0, r.y + r.height / 2.0)
        })
    }

    fn scroll_to(&mut self, y: f32) {
        self.update(|v, _, cx| {
            v.scroll.set_offset(point(px(0.), px(y)));
            cx.notify();
        });
    }

    /// 本文の位置の、画面の上の点。
    fn at(&self, block: usize, offset: usize) -> Point<Pixels> {
        self.read(|v| {
            let o = v.open.as_ref().unwrap();
            let map = o.view.caret_map(o.input.editor().document());
            let (page, r) = map.caret(Pos { block, offset }).unwrap();
            on_paper(v, page, r.x, r.y + r.height / 2.0)
        })
    }
}

fn right_press(a: &mut App, at: Point<Pixels>) {
    let (button, modifiers) = (gpui::MouseButton::Right, gpui::Modifiers::default());
    a.win.cx.simulate_mouse_down(at, button, modifiers);
    a.win.cx.simulate_mouse_up(at, button, modifiers);
    a.settle();
}

fn on_paper(v: &WriterApp, page: usize, x: f32, y: f32) -> Point<Pixels> {
    let (b, scale) = (v.page_bounds.borrow()[page], PX_PER_PT * v.page_scale);
    b.origin + point(px(x * scale), px(y * scale))
}

#[test]
fn click_on_the_paper_then_type() {
    let mut a = App::new("type", "あいう\nかきく");
    let p = a.at(1, 1);
    a.press_at(p);
    a.typ("x Y");
    assert_eq!(a.text(), "あいう\nかx Yきく");
}

/// 道具バーでメニューを開くボタンと、そのメニュー・最初の行。
const MENUS: [(&str, Menu, &str); 8] = [
    ("tb-style", Menu::Style, "st-0"),
    ("tb-font", Menu::Font, "fo-0"),
    ("pt-list", Menu::Size, "sz-0"),
    ("tb-color", Menu::Color, "co-0"),
    ("tb-list", Menu::List, "li-0"),
    ("tb-align", Menu::Align, "al-0"),
    ("tb-insert", Menu::Insert, "in-0"),
    ("tb-export", Menu::Export, "ex-0"),
];

#[test]
fn toolbar_menus_open_and_close_by_escape_outside_and_another_button() {
    let mut a = App::new("menus", "あいう");
    let paper = a.at(0, 1);
    for (i, (id, menu, row)) in MENUS.into_iter().enumerate() {
        let open = |a: &App| a.read(|v| v.menu);
        a.press(id);
        assert!(open(&a) == Some(menu) && a.shown(row), "{id}");
        // 自分のボタンで閉じる。
        a.press(id);
        assert!(open(&a).is_none() && !a.shown(row), "{id}");
        // Esc で閉じて、本文に打てる。
        a.press(id);
        a.keys("escape");
        assert!(open(&a).is_none(), "{id}");
        // 紙を押すと閉じるだけ（キャレットは動かない）。
        let head = a.head();
        a.press(id);
        a.press_at(paper);
        assert_eq!((open(&a), a.head()), (None, head), "{id}");
        // 別のメニューのボタンは、1回で入れ替わる。
        let (other, next, _) = MENUS[(i + 1) % MENUS.len()];
        a.press(id);
        a.press(other);
        assert_eq!(open(&a), Some(next), "{id}");
        a.keys("escape");
        a.typ("x");
    }
    assert_eq!(a.text(), format!("{}あいう", "x".repeat(MENUS.len())));
}

#[test]
fn align_keys_work_on_the_body_and_enter_in_replace_replaces() {
    use ppew_wml::model::Align;
    let mut a = App::new("align", "abab");
    for (keys, want) in [
        ("secondary-e", Align::Center),
        ("secondary-r", Align::Right),
        ("secondary-j", Align::Justify),
        ("secondary-l", Align::Left),
    ] {
        a.keys(keys);
        assert_eq!(a.para(0).props.align, Some(want), "{keys}");
    }
    // 検索の欄に打っている間は本文を揃えない。置換の欄の Enter は置換する。
    a.keys("secondary-h secondary-e");
    assert_eq!(a.para(0).props.align, Some(Align::Left));
    a.typ("a");
    a.keys("tab");
    a.typ("x");
    a.keys("enter");
    assert_eq!(a.text(), "xbab");
    a.press("fb-repl-go-1");
    assert_eq!(a.text(), "xbxb");
    let status = a.read(|v| v.find.as_ref().unwrap().status());
    assert_eq!(status, "1件置換しました");
}

#[test]
fn zoom_keys_change_the_page_scale() {
    let mut a = App::new("zoomkeys", "abc");
    let now = |a: &App| a.read(|v| (v.page_scale * 100.0).round() as u32);
    a.keys("secondary-0");
    assert_eq!(now(&a), 100);
    a.keys("secondary-=");
    assert_eq!(now(&a), 110);
    a.keys("secondary--");
    a.keys("secondary--");
    assert_eq!(now(&a), 90);
}

#[test]
fn every_toolbar_button_works_in_one_press_even_over_an_open_menu() {
    for over_menu in [false, true] {
        let mut a = App::new(&format!("bar-{over_menu}"), "あいう\nかきく");
        let from = a.at(0, 0);
        let to = a.at(0, 3);
        a.drag(from, to);
        let press = |a: &mut App, id: &str| {
            if over_menu && a.shown("tb-insert") {
                a.press("tb-insert");
            }
            a.press(id);
            assert!(a.read(|v| v.menu.is_none()), "{id}");
        };
        let pick = |a: &mut App, button: &str, row: &str| {
            if over_menu {
                a.press("tb-insert");
            }
            a.press(button);
            a.press(row);
            assert!(a.read(|v| v.menu.is_none()), "{row}");
        };
        press(&mut a, "tb-bold");
        press(&mut a, "tb-italic");
        press(&mut a, "tb-under");
        pick(&mut a, "tb-font", "fo-3");
        pick(&mut a, "pt-list", "sz-3");
        press(&mut a, "pt-up");
        press(&mut a, "pt-up");
        press(&mut a, "pt-down");
        pick(&mut a, "tb-color", "co-1");
        let r = a.para(0).runs[0].clone();
        assert!(r.bold && r.italic && r.underline && r.text == "あいう");
        assert_eq!(
            (r.font.as_deref(), r.size, r.color.as_deref()),
            (Some("Arial"), Some(30), Some("C00000"))
        );
        assert!(!a.para(1).runs[0].bold);
        pick(&mut a, "tb-align", "al-1");
        pick(&mut a, "tb-list", "li-0");
        pick(&mut a, "tb-style", "st-1");
        let p = a.para(0);
        assert!(p.props.align.is_some() && p.numbering.is_some() && p.style_id.is_some());

        let state = |a: &App| {
            a.read(|v| {
                let t = v.open.as_ref().unwrap().input.is_tracking();
                (v.outline_open, v.side, t, v.palette.is_some())
            })
        };
        assert_eq!(state(&a), (false, None, false, false));
        press(&mut a, "tb-nav");
        press(&mut a, "tb-page");
        assert_eq!(state(&a), (true, Some(SideTab::Page), false, false));
        press(&mut a, "tb-side");
        press(&mut a, "tb-track");
        assert_eq!(state(&a), (true, Some(SideTab::Para), true, false));
        press(&mut a, "tb-track");
        press(&mut a, "tb-side");
        press(&mut a, "tb-nav");
        assert_eq!(state(&a), (false, None, false, false));
        // 選んだまま残っている。打つと置き換わり、題名の帯のボタンで戻す・やり直す。
        a.typ("z");
        assert_eq!(a.text(), "z\nかきく");
        press(&mut a, "tb-undo");
        press(&mut a, "tb-undo");
        assert_eq!(a.text(), "あいう\nかきく");
        press(&mut a, "tb-redo");
        press(&mut a, "tb-redo");
        assert_eq!(a.text(), "z\nかきく");
        // 下の帯と右の欄のボタンも同じ。
        let scale = a.read(|v| v.page_scale);
        press(&mut a, "zoom-out");
        assert!(a.read(|v| v.page_scale) < scale);
        press(&mut a, "tb-side");
        press(&mut a, "tab-page");
        press(&mut a, "side-close");
        assert_eq!(state(&a), (false, None, false, false));
        press(&mut a, "mode-read");
        press(&mut a, "mode-edit");
        assert!(!a.read(|v| v.reader.on));
        press(&mut a, "tb-search");
        assert_eq!(state(&a), (false, None, false, true));
    }
}

#[test]
fn insert_menu_puts_things_where_the_caret_is() {
    let mut a = App::new("insert", "あいう\nかきく");
    let p = a.at(0, 3);
    a.press_at(p);
    // ページ番号。
    a.press("tb-insert");
    a.press("in-7");
    assert!(a.para(0).runs.iter().any(|r| r.new_field.is_some()));
    // 脚注は帯で文字を入れる。
    a.press("tb-insert");
    a.press("in-2");
    a.typ("note");
    assert_eq!(
        a.read(|v| v.prompt.as_ref().unwrap().input.text().to_string()),
        "note"
    );
    a.press("pr-ok");
    assert!(a.read(|v| v.prompt.is_none()));
    assert!(a.para(0).runs.iter().any(|r| r.note_ref.is_some()));
    // 選んだ文字にコメント。
    let (from, to) = (a.at(1, 0), a.at(1, 2));
    a.drag(from, to);
    a.press("tb-insert");
    a.press("in-6");
    a.typ("hi");
    a.keys("enter");
    // 改ページ。
    a.press("tb-insert");
    a.press("in-break");
    assert_eq!(a.para(1).props.page_break_before, Some(true));
    // 表。そのまま最初のセルに打てる。
    a.press("tb-insert");
    a.press("in-0");
    a.typ("c");
    assert_eq!((a.cell(), a.cell_text(0, 0).as_str()), (Some((0, 0)), "c"));
    assert_eq!(a.read(|v| v.open.as_ref().unwrap().anchors.len()), 2);
}

#[test]
fn a_mark_opens_its_popover_and_the_popover_edits_the_document() {
    let mut a = App::new("marks", "あいう\nかきく");
    let (from, to) = (a.at(0, 0), a.at(0, 2));
    a.drag(from, to);
    a.press("tb-insert");
    a.press("in-6");
    a.typ("first");
    a.keys("enter");
    let p = a.at(1, 1);
    a.press_at(p);
    a.press("tb-track");
    a.typ("new");
    assert_eq!(a.text(), "あいう\nかnewきく");
    let mark = |a: &App| a.read(|v| matches!(v.menu, Some(Menu::Mark(_))));
    // 開く・閉じる（印・Esc・紙）。
    a.press("mark-0");
    assert!(mark(&a) && a.shown("cm-reply"));
    a.press("mark-0");
    assert!(!mark(&a));
    a.press("mark-0");
    a.keys("escape");
    assert!(!mark(&a));
    a.press("mark-0");
    let paper = a.at(0, 2);
    a.press_at(paper);
    assert!(!mark(&a));
    // 返信と解決。
    a.press("mark-0");
    a.press("cm-reply");
    a.typ("yes");
    a.press("pr-ok");
    a.press("mark-0");
    a.press("cm-done");
    let c = |a: &App| {
        a.read(|v| {
            v.open
                .as_ref()
                .unwrap()
                .input
                .editor()
                .document()
                .comments
                .clone()
        })
    };
    assert_eq!(c(&a).len(), 2);
    assert!(c(&a)[0].resolved);
    // 次の印へ移り、変更を却下する。
    a.press("mark-0");
    a.press("mk-next");
    assert!(a.shown("rev-rej") && !a.shown("cm-reply"));
    a.press("rev-rej");
    assert_eq!(a.text(), "あいう\nかきく");
    assert!(!mark(&a));
    // 状態の帯のメニューから印を隠す。
    a.press("st-review");
    a.press("rv-3");
    assert!(!a.shown("mark-0"));
}

#[test]
fn find_and_command_search_take_the_keys_wherever_the_focus_was() {
    let mut a = App::new("find", "abc\nxbz\nb");
    let p = a.at(0, 0);
    a.press_at(p);
    // ボタンに焦点があっても、打った文字は欄に入る。
    a.keys("f6");
    a.keys("secondary-f");
    a.typ("b");
    let find = |a: &App| {
        a.read(|v| {
            v.find
                .as_ref()
                .map(|b| (b.find.text().to_string(), b.hits.len(), b.cur))
        })
    };
    assert_eq!(find(&a), Some(("b".into(), 3, 0)));
    a.keys("enter");
    assert_eq!(find(&a), Some(("b".into(), 3, 1)));
    a.press("fb-step-0");
    assert_eq!(find(&a), Some(("b".into(), 3, 0)));
    // 欄で打つ編集キーは本文に効かない。
    a.keys("secondary-z secondary-b secondary-x backspace");
    assert_eq!(
        (a.text().as_str(), find(&a)),
        ("abc\nxbz\nb", Some((String::new(), 0, 0)))
    );
    a.compose(&["び", "びー"]);
    a.confirm("x");
    assert_eq!(find(&a), Some(("x".into(), 1, 0)));
    // 紙を押すと本文に戻り、欄は残る。
    let p = a.at(2, 1);
    a.press_at(p);
    a.typ("!");
    assert_eq!(
        (a.text().as_str(), find(&a).is_some()),
        ("abc\nxbz\nb!", true)
    );
    a.keys("escape");
    assert_eq!(find(&a), None);
    // 置換。
    a.keys("secondary-h");
    a.typ("!");
    a.keys("tab");
    a.typ("?");
    a.press("fb-repl-go-1");
    assert_eq!(a.text(), "abc\nxbz\nb?");
    a.press("fb-close");
    // 機能の検索。
    a.keys("f6");
    a.keys("secondary-k");
    a.typ("bold");
    assert_eq!(
        a.read(|v| v.palette.as_ref().unwrap().input.text().to_string()),
        "bold"
    );
    a.keys("enter");
    assert!(a.read(|v| v.palette.is_none()));
    let p = a.at(0, 3);
    a.press_at(p);
    a.keys("secondary-k");
    a.typ("bold");
    a.keys("enter");
    a.typ("d");
    let last = a.para(0).runs.last().unwrap().clone();
    assert_eq!((last.text.as_str(), last.bold), ("d", true));
    a.keys("secondary-k");
    a.keys("escape");
    a.typ("e");
    assert_eq!(a.text(), "abcde\nxbz\nb?");
}

#[test]
fn cells_take_clicks_tab_and_the_bar_without_moving_the_paper() {
    // 送れるだけの長さにする。
    let lines = vec!["行"; 60].join("\n");
    let mut a = App::new("cells", &lines);
    let p = a.at(4, 1);
    a.press_at(p);
    a.press("tb-insert");
    a.press("in-0");
    a.keys("escape");
    assert_eq!(a.cell(), None);
    let p = a.at(2, 0);
    a.press_at(p);
    a.scroll_to(-100.0);
    let paper = |a: &App| a.read(|v| v.page_bounds.borrow()[0].origin.y);
    let before = paper(&a);
    // 表の帯が出ても、紙は動かない。続けて押しても同じセル。
    let c = a.cell_at(1, 1);
    a.press_at(c);
    assert!(a.shown("tc-rows"));
    assert_eq!((a.cell(), paper(&a)), (Some((1, 1)), before));
    assert_eq!(a.cell_at(1, 1), c);
    a.press_at(c);
    a.typ("m");
    a.keys("tab");
    a.typ("n");
    a.keys("tab");
    a.keys("shift-tab");
    a.typ("o");
    assert_eq!(
        (a.cell_text(1, 1).as_str(), a.cell_text(1, 2).as_str()),
        ("m", "no")
    );
    // 帯のボタンとメニュー。
    a.press("cell-0");
    assert_eq!(a.cell(), Some((0, 2)));
    a.press("tc-rows");
    a.press("tr-1");
    assert_eq!(a.cell(), Some((1, 2)));
    a.press("tc-rows");
    a.press("tc-look");
    a.press("tk-15");
    let fill = a.read(|v| {
        let d = v.open.as_ref().unwrap().input.editor().document();
        table_ui::fill_at(d, 5, TableSel { row: 1, col: 2 }).map(String::from)
    });
    assert_eq!(fill.as_deref(), Some("DDEBF7"));
    // 本文に戻ると帯が消え、紙はやはり動かない。
    let p = a.at(2, 1);
    a.press_at(p);
    assert!(!a.shown("tc-rows"));
    assert_eq!((a.cell(), paper(&a)), (None, before));
}

#[test]
fn reading_mode_clears_the_notice_and_never_edits() {
    let mut a = App::new("read", "あいう\nかきく");
    let p = a.at(0, 1);
    a.press_at(p);
    // 選んでいないとコピーできない、の案内。
    a.keys("secondary-k");
    a.typ("cut");
    a.update(|v, w, cx| v.run_command(Command::Cut, w, cx));
    let notice = |a: &App| a.read(|v| v.open.as_ref().unwrap().input.notice.clone());
    assert!(notice(&a).is_some());
    a.keys("escape");
    a.press("mode-read");
    assert!(a.read(|v| v.reader.on) && notice(&a).is_none());
    assert!(!a.shown("tb-bold"));
    let p = a.at(0, 1);
    a.press_at(p);
    a.typ("x");
    a.keys("backspace secondary-b");
    assert_eq!(a.text(), "あいう\nかきく");
    // 閲覧の検索。
    a.keys("secondary-f");
    a.typ("き");
    assert_eq!(a.read(|v| v.reader.hits.clone()), [1]);
    a.press("rd-in");
    a.press("rd-spread-1");
    assert!(a.read(|v| v.reader.spread && v.reader.zoom_pct == 110));
    a.press("mode-edit");
    let p = a.at(0, 1);
    a.press_at(p);
    a.typ("x");
    assert_eq!(a.text(), "あxいう\nかきく");
}

#[test]
fn clicks_land_on_the_same_letter_after_zoom_and_spread() {
    let lines = vec!["あいうえお"; 90].join("\n");
    let mut a = App::new("zoom", &lines);
    let hit = |a: &mut App, block: usize| {
        let want = Pos { block, offset: 3 };
        let p = a.at(block, 3);
        a.press_at(p);
        assert_eq!(a.head(), want);
    };
    hit(&mut a, 2);
    for id in ["zoom-out", "zoom-out", "zoom-in", "zoom-fit"] {
        a.press(id);
        hit(&mut a, 3);
    }
    a.press("tb-page");
    a.press("spread-1");
    assert!(a.read(|v| v.spread));
    hit(&mut a, 3);
    a.press("tb-page");
    let second = a.read(|v| {
        let o = v.open.as_ref().unwrap();
        (0..90)
            .find(|&b| o.view.page_of_block(b) == Some(1))
            .unwrap()
    });
    a.press("zoom-out");
    let (left, right) = a.read(|v| (v.page_bounds.borrow()[0], v.page_bounds.borrow()[1]));
    assert!(left.origin.y == right.origin.y && left.right() < right.left());
    hit(&mut a, second + 1);
    hit(&mut a, 1);
}

#[test]
fn composing_then_confirming_in_the_body_and_in_a_cell() {
    let mut a = App::new("ime", "あい\n次");
    let p = a.at(0, 1);
    a.press_at(p);
    a.keys("secondary-b");
    a.compose(&["k", "か", "かん"]);
    // 変換中の Enter・矢印は IME の物。
    a.keys("left");
    assert_eq!(a.text(), "あかんい\n次");
    a.confirm("漢");
    assert_eq!(a.text(), "あ漢い\n次");
    assert!(a.para(0).runs.iter().any(|r| r.text == "漢" && r.bold));
    a.keys("secondary-z");
    assert_eq!(
        (a.text().as_str(), a.head()),
        (
            "あい\n次",
            Pos {
                block: 0,
                offset: 1
            }
        )
    );
    a.press("tb-insert");
    a.press("in-0");
    a.compose(&["せ", "せる"]);
    a.confirm("セル");
    a.keys("enter");
    a.typ("2");
    assert_eq!(a.cell_text(0, 0), "セル/2");
}

#[test]
fn save_with_the_keys_then_open_again() {
    let mut a = App::new("save", "あいう\nかきく");
    let p = a.at(0, 3);
    a.press_at(p);
    a.keys("enter");
    a.keys("secondary-u");
    a.typ("new");
    a.keys("secondary-s");
    assert!(a.read(|v| {
        let o = v.open.as_ref().unwrap();
        !o.save.dirty(o.input.rev) && o.message.is_none()
    }));
    let App { win, desk } = a;
    drop(win);
    let a = App::on(desk);
    assert_eq!(a.text(), "あいう\nnew\nかきく");
    assert!(a.para(1).runs.iter().all(|r| r.underline));
}

#[test]
fn a_toolbar_button_works_in_one_press_while_a_menu_is_open() {
    let mut a = App::new("menu-bar", "あ");
    a.press("tb-insert");
    assert!(a.read(|v| v.menu == Some(Menu::Insert)));
    assert!(a.shown("in-0"));
    a.press("tb-page");
    assert!(a.read(|v| v.menu.is_none() && v.side == Some(SideTab::Page)));
}

#[test]
fn export_menu_writes_copies_and_images_come_in_through_the_file_picker() {
    let mut a = App::new("export", "あいう\nかきく");
    let doc = a.desk.path.clone();
    for (row, ext, head) in [
        ("ex-0", "pdf", "%PDF".as_bytes()),
        ("ex-1", "docx", b"PK"),
        ("ex-2", "md", "あいう".as_bytes()),
        ("ex-3", "txt", "あいう".as_bytes()),
        ("ex-4", "rtf", b"{\\rtf1"),
        ("ex-5", "html", b"<!DOCTYPE html>"),
    ] {
        let to = doc.with_extension(format!("copy.{ext}"));
        a.press("tb-export");
        a.press(row);
        assert!(a.cx.did_prompt_for_new_path(), "{ext}");
        a.cx.simulate_new_path_selection(|_| Some(to.clone()));
        a.settle();
        // Markdown で消える書式（ページの設定）は、先に聞く。
        if ext == "md" {
            assert!(!to.exists());
            a.press("dlg-ok");
        }
        let bytes = std::fs::read(&to).unwrap();
        std::fs::remove_file(&to).unwrap();
        assert!(bytes.starts_with(head), "{ext}");
        assert_eq!(a.read(|v| v.open.as_ref().unwrap().message.clone()), None);
    }
    // やめたら何もしない。
    let rev = a.input(|t| t.rev);
    a.press("tb-insert");
    a.press("in-1");
    assert!(a.cx.did_prompt_for_paths());
    a.cx.simulate_path_prompt_response(|_| None);
    a.settle();
    assert_eq!(a.input(|t| t.rev), rev);
    assert!(a.read(|v| v.open.as_ref().unwrap().save.path() == Some(doc.as_path())));
}

#[test]
fn numbers_typed_in_the_side_panel_reach_the_document() {
    let mut a = App::new("value", "あいう");
    a.press("tb-side");
    a.press("num-0");
    a.typ("1.25");
    a.keys("enter");
    assert_eq!(a.para(0).props.line.map(|l| l.0), Some(300));
    assert!(a.read(|v| v.prompt.is_none()));
    // 読めない数は欄を閉じずに理由を出す。
    a.press("num-1");
    a.typ("9999");
    a.keys("enter");
    assert!(a.read(|v| v.prompt.is_some()));
    assert!(a.input(|t| t.notice.is_some()));
    a.keys("escape");
    a.press("tb-page");
    a.press("num-4");
    assert_eq!(
        a.read(|v| v.prompt.as_ref().map(|p| p.initial.clone())),
        Some("210 297".to_string())
    );
    a.keys("backspace backspace backspace backspace backspace backspace backspace");
    a.typ("100 200");
    a.keys("enter");
    let size = a.input(|t| t.editor().document().sections[0].page_size);
    assert_eq!(size, Some((5669, 11339)));
}

#[test]
fn image_size_typed_in_the_object_bar_keeps_or_breaks_the_ratio() {
    let mut a = App::new("ratio", "あいう");
    a.update(|v, _, cx| {
        v.act(cx, |t| {
            let at = t.head();
            t.edit_body(|e, _, _| e.insert_image(at, "png", vec![0], 720_000, 360_000));
        });
    });
    let size = |a: &App| {
        let runs = a.para(0).runs;
        let i = runs.iter().find_map(|r| r.new_image.clone()).unwrap();
        (i.cx, i.cy)
    };
    let width = |a: &mut App, cm: &str| {
        a.press("num-7");
        a.keys("backspace backspace backspace backspace");
        a.typ(cm);
        a.keys("enter");
    };
    width(&mut a, "4");
    assert_eq!(size(&a), (1_440_000, 720_000));
    a.press("im-ratio");
    width(&mut a, "1");
    assert_eq!(size(&a), (360_000, 720_000));
}

#[test]
fn the_default_font_of_a_new_document_survives_saving() {
    let path = std::env::temp_dir().join(format!("ppew-writer-font-{}.docx", std::process::id()));
    let mut save = crate::autosave::Autosave::new_document();
    let input = TextInput::new_blank();
    save.save_as(path.clone(), input.editor(), 1).unwrap();
    let (doc, _) = crate::autosave::Autosave::open(path.clone()).unwrap();
    let _ = std::fs::remove_file(path);
    assert_eq!(crate::toolbar_state::unset_font(&doc), "游明朝");
}

#[test]
fn command_search_applies_font_color_style_and_spread() {
    let mut a = App::new("look", "あいう");
    a.keys("secondary-a");
    let run = |a: &mut App, q: &str| {
        a.keys("secondary-k");
        let q = q.to_string();
        a.update(move |v, _, _| {
            let p = v.palette.as_mut().unwrap();
            p.input.replace(None, &q);
            p.refresh();
        });
        a.keys("enter");
    };
    run(&mut a, "書体 Arial");
    run(&mut a, "文字の色 赤");
    let first = a.para(0).runs[0].clone();
    assert_eq!(first.font.as_deref(), Some("Arial"));
    assert_eq!(first.color.as_deref(), Some("C00000"));
    let styles = a.input(|t| crate::styles_ui::choices(t.editor().document()));
    let (id, name) = styles.last().unwrap().clone();
    run(&mut a, &format!("スタイル: {name}"));
    assert_eq!(a.para(0).style_id, Some(id));
    run(&mut a, "1ページ／見開き");
    assert!(a.read(|v| v.spread));
}

#[test]
fn arrows_in_a_long_style_menu_scroll_to_the_focused_row() {
    let mut a = App::new("longmenu", "あいう");
    a.update(|v, _, cx| {
        v.act(cx, |t| {
            t.edit_document(|e| {
                let base = ppew_wml::model::Style {
                    is_paragraph: true,
                    ..Default::default()
                };
                e.set_styles(
                    (0..60)
                        .map(|i| ppew_wml::model::Style {
                            id: format!("S{i}"),
                            name: format!("style {i}"),
                            ..base.clone()
                        })
                        .collect(),
                );
                Ok(())
            });
        });
    });
    a.press("tb-style");
    for _ in 0..50 {
        a.keys("down");
    }
    let at = a.read(|v| v.menu_row_at).unwrap();
    assert!(at >= 40, "{at}");
    let row = a.find(&format!("st-{at}")).unwrap();
    let list = a.read(|v| v.menu_list.bounds());
    assert!(list.contains(&row.center()), "{row:?} {list:?}");
    a.press(&format!("st-{at}"));
    assert_eq!(a.para(0).style_id, Some(format!("S{at}")));
}

/// ボタンへは F6 と Tab で移る（マウスは焦点を移さない）。「決定」を見つけたら、その次が「やめる」。
#[test]
fn enter_on_the_cancel_button_does_not_commit() {
    let mut a = App::new("cancel", "あいう");
    // F6 の後、Tab を n 回した先のボタンで Enter を押して離す。
    let press = |a: &mut App, n: usize| {
        a.update(|v, w, cx| {
            (v.menu, v.find, v.palette) = (None, None, None);
            v.reader.on = false;
            v.open_value(crate::value_ui::Field::Line, cx);
            w.focus(&v.focus, cx);
        });
        a.typ("2");
        a.keys("f6");
        for _ in 0..n {
            a.keys("tab");
        }
        // 押した時点では、どのボタンでも欄は決定されない。
        a.keys("enter");
        assert!(a.read(|v| v.prompt.is_some()), "{n}");
        assert_eq!(a.para(0).props.line, None, "{n}");
        a.cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
        });
        a.settle();
    };
    let ok = (0..80).find(|&n| {
        press(&mut a, n);
        a.para(0).props.line.is_some()
    });
    let cancel = ok.expect("決定のボタン") + 1;
    a.update(|v, _, cx| v.act(cx, TextInput::undo));
    press(&mut a, cancel);
    assert!(a.read(|v| v.prompt.is_none()));
    assert_eq!(a.para(0).props.line, None);
}

#[test]
fn a_prefilled_number_is_replaced_by_typing_and_select_all() {
    let mut a = App::new("replace", "あいう");
    a.press("tb-page");
    a.press("num-4");
    let field = |a: &App| a.read(|v| v.prompt.as_ref().unwrap().input.text().to_string());
    a.typ("1");
    assert_eq!(field(&a), "1");
    a.keys("secondary-a");
    a.typ("23");
    assert_eq!(field(&a), "23");
    assert!(!a.input(|t| t.has_selection()));
    // 断られたら帯に理由が残る。
    a.keys("enter");
    assert!(a.read(|v| v.prompt.as_ref().unwrap().why.is_some()));
}

#[test]
fn a_refused_style_name_keeps_the_bar_open() {
    let mut a = App::new("style", "あいう");
    a.update(|v, w, cx| v.run_command(Command::StyleDef(5), w, cx));
    a.keys("enter");
    assert!(a.read(|v| v.prompt.as_ref().is_some_and(|p| p.why.is_some())));
}

#[test]
fn renumbering_nothing_and_exporting_leave_a_notice() {
    let mut a = App::new("notice", "あいう");
    a.update(|v, w, cx| v.run_command(Command::UpdateCaptions, w, cx));
    assert_eq!(a.input(|t| t.rev), 0);
    assert_eq!(
        a.input(|t| t.notice.clone()).as_deref(),
        Some("振り直す図表番号はありません")
    );
    let to = a.desk.path.with_extension("copy.txt");
    a.press("tb-export");
    a.press("ex-3");
    a.cx.simulate_new_path_selection(|_| Some(to.clone()));
    a.settle();
    // .txt は書式が消えるので、先に聞く。
    a.press("dlg-ok");
    a.settle();
    let name = to.file_name().unwrap().to_string_lossy().into_owned();
    let _ = std::fs::remove_file(&to);
    assert_eq!(
        a.input(|t| t.notice.clone()),
        Some(format!("書き出しました: {name}"))
    );
}

#[test]
fn find_conditions_are_in_the_command_search() {
    let mut a = App::new("findopt", "Ab ab");
    a.update(|v, w, cx| v.run_command(Command::FindOpt(0), w, cx));
    assert!(a.read(|v| v.find.as_ref().is_some_and(|b| b.opts.case_sensitive)));
    a.typ("ab");
    assert_eq!(a.read(|v| v.find.as_ref().unwrap().hits.len()), 1);
}

/// 前の版をのぞく（UX-01）。控えのファイルは読むだけ。
fn kept(path: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let dir = crate::autosave::backup_dir().unwrap();
    ppew_ui::files::versions_of(&dir, path)
        .unwrap()
        .into_iter()
        .map(|(p, _)| {
            let bytes = std::fs::read(&p).unwrap();
            (p, bytes)
        })
        .collect()
}

fn texts(a: &App) -> Vec<String> {
    a.input(|t| {
        let body = &t.editor().document().body;
        body.iter()
            .filter(|b| !matches!(b, Block::Other(_)))
            .map(crate::version_diff::text_of)
            .collect()
    })
}

/// 打った段落に印が付き、ここだけ戻すと1回の元に戻すで行き来でき、控えは変わらない。
#[test]
fn versions_restore_one_paragraph() {
    let mut a = App::new("ver-one", "一\n二\n三");
    a.update(|v, _, cx| v.act(cx, |t| t.commit("追")));
    let before = texts(&a);
    let path = a.desk.path.clone();
    let backups = kept(&path);
    assert!(!backups.is_empty());
    a.update(|v, w, cx| v.open_versions(w, cx));
    assert!(a.shown("version-pages"));
    a.read(|v| assert_eq!(v.versions.as_ref().unwrap().diff.len(), 1));
    a.press("restore-here-0");
    assert_eq!(texts(&a), ["一", "二", "三"]);
    a.read(|v| assert!(v.versions.as_ref().unwrap().diff.is_empty()));
    a.keys("secondary-z");
    assert_eq!(texts(&a), before);
    a.keys("escape");
    assert!(a.read(|v| v.versions.is_none()));
    for (p, bytes) in backups {
        assert_eq!(std::fs::read(p).unwrap(), bytes, "控えは変わらない");
    }
}

/// 前の保存の版（開いた時の本文に無い段落）も、ここだけ戻せて、保存して開き直しても残る。
/// 段落の追加と削除は、足す・消すで戻る。
#[test]
fn versions_restore_older_paragraphs_and_save() {
    let mut a = App::new("ver-old", "一\n二\n三");
    a.update(|v, w, cx| {
        v.act(cx, |t| {
            t.click(
                Pos {
                    block: 1,
                    offset: 1,
                },
                false,
            );
            t.commit("改");
            t.click(
                Pos {
                    block: 2,
                    offset: 1,
                },
                false,
            );
            t.key(crate::text_input::Key::Enter, false);
            t.commit("四");
        });
        v.save(w, cx);
    });
    let App { win, desk } = a;
    drop(win);
    // 開き直すと、前の版は開いた時の本文と違う。
    let mut a = App::on(desk);
    assert_eq!(texts(&a), ["一", "二改", "三", "四"]);
    a.update(|v, w, cx| v.open_versions(w, cx));
    // 直す前の内容の控え。
    let old = a.read(|v| {
        let items = &v.versions.as_ref().unwrap().items;
        items.iter().rposition(|(p, _)| {
            let d = crate::autosave::read_version(p).unwrap();
            let body = d.body.iter().filter(|b| !matches!(b, Block::Other(_)));
            body.map(crate::version_diff::text_of)
                .eq(["一", "二", "三"])
        })
    });
    a.update(|v, w, cx| v.pick_version(old.unwrap(), w, cx));
    a.read(|v| assert_eq!(v.versions.as_ref().unwrap().diff.len(), 2));
    a.press("restore-here-1");
    a.press("restore-here-0");
    assert_eq!(texts(&a), ["一", "二", "三"]);
    a.update(|v, w, cx| v.save(w, cx));
    let doc = crate::autosave::read_version(&a.desk.path).unwrap();
    let saved: Vec<_> = doc
        .body
        .iter()
        .filter(|b| !matches!(b, Block::Other(_)))
        .map(crate::version_diff::text_of)
        .collect();
    assert_eq!(saved, ["一", "二", "三"]);
}

/// 全部戻す: 確認の後、いまの内容の控えを足し、ファイルは版のバイト列そのままになる。
#[test]
fn versions_restore_all_keeps_current_first() {
    let mut a = App::new("ver-all", "一\n二");
    let path = a.desk.path.clone();
    let original = std::fs::read(&path).unwrap();
    a.update(|v, _, cx| v.act(cx, |t| t.commit("追")));
    let edited = texts(&a);
    let before = kept(&path);
    a.update(|v, w, cx| v.open_versions(w, cx));
    a.press("restore-all");
    assert_eq!(
        std::fs::read(&path).unwrap(),
        original,
        "確認の前は書かない"
    );
    a.press("restore-ok");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert_eq!(texts(&a), ["一", "二"]);
    a.input(|t| assert_eq!(t.notice.as_deref(), Some(crate::versions_ui::RESTORED)));
    let after = kept(&path);
    for b in &before {
        assert!(after.contains(b), "元の控えは変わらない");
    }
    let current = after.iter().any(|(p, _)| {
        let doc = crate::autosave::read_version(p).unwrap();
        let body = doc.body.iter().filter(|b| !matches!(b, Block::Other(_)));
        body.map(crate::version_diff::text_of).collect::<Vec<_>>() == edited
    });
    assert!(current, "戻す前の内容の控え");
}

/// 閲覧モードは見るだけ。壊れた控えは落ちずに理由を出す。写しは開いているファイルと控えへは書かない。
#[test]
fn versions_read_only_broken_and_copy_guard() {
    let mut a = App::new("ver-guard", "一");
    let path = a.desk.path.clone();
    let (backup, _) = kept(&path).pop().unwrap();
    let to = path.with_extension("copy.docx");
    assert!(crate::autosave::copy_version(&backup, &path, path.clone()).is_err());
    assert!(crate::autosave::copy_version(&backup, &path, backup.clone()).is_err());
    crate::autosave::copy_version(&backup, &path, to.clone()).unwrap();
    assert_eq!(std::fs::read(&to).unwrap(), std::fs::read(&backup).unwrap());
    let _ = std::fs::remove_file(to);
    a.update(|v, w, cx| {
        v.run_command(Command::ReaderMode, w, cx);
        v.run_command(Command::Versions, w, cx);
    });
    assert!(a.shown("version-pages") && a.shown("open-copy"));
    assert!(!a.shown("restore-all"));
    a.keys("escape");
    std::fs::write(&backup, b"broken").unwrap();
    a.update(|v, w, cx| v.open_versions(w, cx));
    a.read(|v| {
        let m = v.versions.as_ref().unwrap().message.clone().unwrap();
        assert!(m.starts_with(crate::versions_ui::BROKEN), "{m}");
    });
}

#[test]
fn quick_search_previews_the_page_and_applies_size_and_color() {
    let lines = vec!["行"; 150].join("\n");
    let mut a = App::new("quick", &lines);
    let top = |a: &App| a.read(|v| f32::from(v.scroll.offset().y));
    let before = top(&a);
    a.keys("secondary-k");
    a.typ("2ページ");
    assert!(top(&a) < before, "2ページ目を試しに見せる");
    a.keys("escape");
    assert_eq!(top(&a), before);
    a.keys("secondary-k");
    a.typ("2ページ");
    a.keys("enter");
    assert!(top(&a) < before && a.read(|v| v.palette.is_none() && v.preview.is_none()));
    // 文字を消すと試しも戻る。
    a.scroll_to(before);
    a.keys("secondary-k");
    a.typ("2ページ");
    a.keys("backspace");
    assert_eq!(top(&a), before);
    a.keys("escape");
    a.keys("secondary-a");
    for q in ["文字 48", "朱"] {
        a.keys("secondary-k");
        a.typ(q);
        a.keys("enter");
    }
    let run = a.para(0).runs[0].clone();
    assert_eq!((run.size, run.color.as_deref()), (Some(96), Some("EB6101")));
}

/// UX-03（D-167）: コピーした表の数字をつないで貼り、表が変わったら比べて、押した時だけ直す。
#[test]
fn a_linked_number_is_pasted_saved_checked_and_updated() {
    let mut a = App::new("linked", "予算は円です");
    let table = a.desk.path.with_extension("csv");
    std::fs::write(&table, "1234\n").unwrap();
    let (book, _) = ppew_sml::open_csv_bytes(b"1234\n", &Default::default()).unwrap();
    let copied = ppew_core::links::Copied {
        path: std::fs::canonicalize(&table).unwrap().display().to_string(),
        sheet: book.sheet_names()[0].clone(),
        cell: "A1".into(),
        value: "1234".into(),
    };
    let p = a.at(0, 3);
    a.press_at(p);
    a.update(|v, w, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string_with_metadata(
            copied.value.clone(),
            copied.encode(),
        ));
        v.run_command(Command::PasteLinked, w, cx);
    });
    assert_eq!(a.text(), "予算は1234円です");
    let path = a.desk.path.clone();
    let saved = |a: &mut App, dest: &std::path::Path| {
        a.update(|v, _, _| {
            let o = v.open.as_mut().unwrap();
            o.save.save(o.input.editor(), o.input.rev).unwrap();
            o.save.export_copy(dest, o.input.editor()).unwrap();
        });
        for p in [path.as_path(), dest] {
            let pkg = ppew_core::package::open_package(p, &Default::default()).unwrap();
            assert_eq!(ppew_wml::linked::load_links(&pkg).len(), 1, "{p:?}");
        }
    };
    let copy = path.with_file_name(format!("linked-copy-{}.docx", std::process::id()));
    saved(&mut a, &copy);
    // 開き直しても残る。
    a.update(|v, _, cx| v.load(path.clone(), cx));
    a.settle();
    assert_eq!(a.read(|v| v.open.as_ref().unwrap().links.len()), 1);

    std::fs::write(&table, "5678\n").unwrap();
    a.update(|v, w, cx| v.run_command(Command::CheckLinks, w, cx));
    a.settle();
    assert_eq!(a.text(), "予算は1234円です", "比べただけでは書き換えない");
    assert_eq!(
        a.input(|t| t.selection()),
        (
            Pos {
                block: 0,
                offset: 3
            },
            Pos {
                block: 0,
                offset: 7
            }
        ),
        "直す前に場所を見せる"
    );
    a.press("links-update-0");
    assert_eq!(a.text(), "予算は5678円です");
    assert!(a.read(|v| v.open.as_ref().unwrap().stale == Some(vec![])));
    a.update(|v, _, cx| v.act(cx, TextInput::undo));
    assert_eq!(a.text(), "予算は1234円です");
    assert_eq!(
        a.read(|v| v.open.as_ref().unwrap().links[0].1.value.clone()),
        "1234"
    );
    for p in [table, copy] {
        let _ = std::fs::remove_file(p);
    }
}

/// 後ろのページで打っても、打ったコマでそのページが描ける（AC-029）。離れたページは準備せず、飛べば作る。
#[test]
fn typing_on_a_late_page_draws_that_page_first() {
    let mut a = App::new("late", &vec!["あ"; 300].join("\n"));
    let pages = a.read(|v| v.open.as_ref().unwrap().view.page_count());
    assert!(pages > 4, "{pages}");
    let late = Pos {
        block: 299,
        offset: 1,
    };
    a.update(|v, _, cx| v.act(cx, |t| t.click(late, false)));
    let k = gpui::Keystroke {
        key: "x".into(),
        key_char: Some("x".into()),
        ..Default::default()
    };
    // `typ` は描き終わるまで進めるので、1コマだけ進める。
    a.cx.update(|w, cx| w.dispatch_keystroke(k, cx));
    a.cx.run_until_parked();
    let ready = |a: &App| -> Vec<bool> {
        a.read(|v| {
            let o = v.open.as_ref().unwrap();
            o.prepared.iter().map(Option::is_some).collect()
        })
    };
    let now = ready(&a);
    assert!(now[pages - 1] && !now[0], "{now:?}");
    a.settle();
    assert!(a.text().ends_with("あx"));
    assert!(!ready(&a)[0]);
    // 先頭へ飛ぶと、そこが描ける。
    a.update(|v, _, cx| v.jump_to_heading(0, cx));
    let now = ready(&a);
    assert!(now[0] && !now[pages - 1], "{now:?}");
}

#[test]
fn a_heading_in_the_list_takes_the_caret_and_comes_into_view() {
    let text: Vec<String> = (0..200).map(|i| format!("段落{i}")).collect();
    let mut a = App::new("goto-heading", &text.join("\n"));
    a.update(|v, _, cx| {
        v.act(cx, |t| {
            t.click_in(
                None,
                Pos {
                    block: 150,
                    offset: 2,
                },
            );
            t.edit_selection(|e, a, b| e.apply_style(a, b, Some("Heading1")));
            t.click_in(
                None,
                Pos {
                    block: 0,
                    offset: 0,
                },
            );
        });
    });
    a.settle();
    a.scroll_to(0.);
    a.settle();
    let h = a.input(|t| crate::outline::headings(t.editor().document()).remove(0));
    assert_eq!(h.body, 150);
    a.update(|v, _, cx| v.go_to_heading(h.block, h.body, cx));
    a.settle();
    a.settle();
    assert_eq!(
        a.head(),
        Pos {
            block: 150,
            offset: 0
        }
    );
    let (at, view) = (a.at(150, 0), a.read(|v| v.scroll.bounds()));
    assert!(view.contains(&at), "{at:?} {view:?}");
    a.typ("x");
    assert_eq!(a.para(150).runs[0].text.chars().next(), Some('x'));
}

#[test]
fn a_heading_in_the_middle_of_a_page_comes_into_view_while_reading() {
    let text: Vec<String> = (0..200).map(|i| format!("段落{i}")).collect();
    let mut a = App::new("goto-heading-reading", &text.join("\n"));
    a.update(|v, _, cx| {
        v.act(cx, |t| {
            t.click_in(
                None,
                Pos {
                    block: 165,
                    offset: 0,
                },
            );
            t.edit_selection(|e, a, b| e.apply_style(a, b, Some("Heading1")));
        });
    });
    a.update(|v, w, cx| v.run_command(Command::ReaderMode, w, cx));
    a.settle();
    a.scroll_to(0.);
    a.settle();
    let h = a.input(|t| crate::outline::headings(t.editor().document()).remove(0));
    a.update(|v, _, cx| v.go_to_heading(h.block, h.body, cx));
    a.settle();
    a.settle();
    let (at, view) = (a.at(165, 0), a.read(|v| v.scroll.bounds()));
    assert!(view.contains(&at), "{at:?} {view:?}");
}

#[test]
fn typing_after_inserting_a_toc_stays_out_of_the_toc() {
    let mut a = App::new("toc-caret", "見出し\n本文");
    let p = a.at(0, 1);
    a.press_at(p);
    a.update(|v, _, cx| {
        v.act(cx, |t| {
            t.edit_selection(|e, a, b| e.apply_style(a, b, Some("Heading1")));
        });
    });
    a.update(|v, w, cx| v.run_command(Command::InsertToc, w, cx));
    a.settle();
    assert_eq!(
        a.head(),
        Pos {
            block: 1,
            offset: 1
        }
    );
    a.typ("x");
    a.update(|v, w, cx| v.run_command(Command::UpdateToc, w, cx));
    a.settle();
    assert!(a.text().contains("見x出し\n本文"), "{:?}", a.text());
}

#[test]
fn updating_a_toc_with_a_new_heading_keeps_the_caret_on_its_paragraph() {
    let mut a = App::new("toc-grow", "見出し\n本文\n次");
    let heading = |a: &mut App, block| {
        let p = a.at(block, 1);
        a.press_at(p);
        a.update(|v, _, cx| {
            v.act(cx, |t| {
                t.edit_selection(|e, a, b| e.apply_style(a, b, Some("Heading1")));
            });
        });
    };
    heading(&mut a, 0);
    a.update(|v, w, cx| v.run_command(Command::InsertToc, w, cx));
    a.settle();
    heading(&mut a, 3);
    let p = a.at(2, 1);
    a.press_at(p);
    a.update(|v, w, cx| v.run_command(Command::UpdateToc, w, cx));
    a.settle();
    assert_eq!(
        a.head(),
        Pos {
            block: 3,
            offset: 1
        }
    );
    a.typ("x");
    assert!(a.text().contains("本x文"), "{:?}", a.text());
}

#[test]
fn menu_keys_close_the_window_after_saving() {
    let mut app = App::new("menu-keys", "あ");
    let p = app.at(0, 1);
    app.press_at(p);
    app.typ("い");
    app.cx.update(|w, cx| {
        crate::close_ui::set_app_menus(cx);
        w.activate_window();
    });
    let key = if cfg!(target_os = "macos") {
        "cmd-w"
    } else {
        "ctrl-w"
    };
    app.cx.simulate_keystrokes(key);
    assert!(app.win.cx.cx.windows().is_empty());
    let App { win, desk } = app;
    drop(win);
    assert_eq!(App::on(desk).text(), "あい");
}

#[test]
fn edit_menu_acts_like_the_key_and_the_key_still_arrives() {
    use ppew_ui::app_menu::{MenuRedo, MenuSelectAll, MenuUndo};
    let mut app = App::new("edit-menu", "あ");
    let p = app.at(0, 1);
    app.press_at(p);
    app.cx.update(|w, cx| {
        crate::close_ui::set_app_menus(cx);
        w.activate_window();
    });
    app.cx.dispatch_action(MenuSelectAll);
    app.cx.run_until_parked();
    app.typ("う");
    assert_eq!(app.text(), "う");
    // キーを打っても、メニューからでも、元に戻す・やり直すが効く。
    let undo = if cfg!(target_os = "macos") {
        "cmd-z"
    } else {
        "ctrl-z"
    };
    app.keys(undo);
    let undone = app.text();
    assert_ne!(undone, "う");
    app.cx.dispatch_action(MenuRedo);
    app.cx.run_until_parked();
    assert_eq!(app.text(), "う");
    app.cx.dispatch_action(MenuUndo);
    app.cx.run_until_parked();
    assert_eq!(app.text(), undone);
}

#[test]
fn arrows_move_by_the_lines_on_screen_and_by_words() {
    let long = "word ".repeat(60);
    let mut a = App::new("nav", &format!("{long}\nnext"));
    let p = a.at(0, 2);
    a.press_at(p);
    // 折り返した段落の中を1行ずつ。
    a.keys("down");
    let down = a.head();
    assert!(down.block == 0 && down.offset > 50, "{down:?}");
    a.keys("up");
    assert_eq!(
        a.head(),
        Pos {
            block: 0,
            offset: 2
        }
    );
    a.keys("end");
    let end = a.head().offset;
    assert!(end > 50 && end < 150, "{end}");
    a.keys("home");
    assert_eq!(a.head().offset, 0);
    let (word, doc_end) = if cfg!(target_os = "macos") {
        ("alt-", "cmd-down")
    } else {
        ("ctrl-", "ctrl-end")
    };
    a.keys(&format!("{word}right"));
    assert_eq!(a.head().offset, 5);
    a.keys(&format!("{word}backspace"));
    assert!(a.text().starts_with("word word"));
    assert_eq!(a.head().offset, 0);
    a.keys(doc_end);
    assert_eq!(
        a.head(),
        Pos {
            block: 1,
            offset: 4
        }
    );
}

#[test]
fn right_click_moves_the_caret_outside_the_selection_and_keeps_it_inside() {
    let mut a = App::new("context", "あいうえお\nかきく");
    let opened = |a: &App| a.read(|v| matches!(v.menu, Some(Menu::Context(_))));
    let p = a.at(1, 1);
    right_press(&mut a, p);
    assert!(
        opened(&a)
            && a.head()
                == Pos {
                    block: 1,
                    offset: 1
                }
    );
    // 選んでいないので、飾りの行は無い。
    assert!(a.shown("cx-4") && !a.shown("cx-6"));
    a.keys("escape");
    assert!(!opened(&a));
    // 選択の中は保ったまま、太字が効く。
    let (from, to, mid) = (a.at(0, 0), a.at(0, 4), a.at(0, 2));
    a.drag(from, to);
    right_press(&mut a, mid);
    assert_eq!(a.input(|t| t.selection().1.offset), 4);
    a.press("cx-6");
    assert!(!opened(&a) && a.para(0).runs[0].bold);
    // 選択の外を押すと、そこへ移る。
    right_press(&mut a, p);
    assert!(a.input(|t| !t.has_selection()) && a.head().block == 1);
    a.keys("escape");
    a.typ("x");
    assert_eq!(a.text(), "あいうえお\nかxきく");
}

#[test]
fn right_click_in_a_table_inserts_a_row_and_in_reader_mode_offers_no_edits() {
    let mut a = App::new("context-table", "あいう");
    a.press("tb-insert");
    a.press("in-0");
    let rows = |a: &App| {
        a.read(|v| {
            let o = v.open.as_ref().unwrap();
            let doc = o.input.editor().document();
            let block = table_ui::table_block(doc, 0, doc.body.len()).unwrap();
            table_ui::dims(doc, block).unwrap().0
        })
    };
    let p = a.cell_at(1, 1);
    right_press(&mut a, p);
    assert_eq!(a.cell(), Some((1, 1)));
    // 0〜4 は切り貼り、5 は区切り、6 は「上に行を追加」、7 は「下に行を追加」。
    let before = rows(&a);
    a.press("cx-7");
    assert_eq!(rows(&a), before + 1);
    a.update(|v, w, cx| v.run_command(Command::ReaderMode, w, cx));
    let p = a.at(0, 1);
    right_press(&mut a, p);
    assert!(a.shown("cx-0") && a.shown("cx-1") && !a.shown("cx-2"));
}

#[test]
fn right_click_on_a_markdown_link_asks_before_opening_it() {
    let desk = Desk::new("win-context-link", "");
    let path = desk.path.with_extension("md");
    std::fs::write(&path, "[あいうえお](https://example.com/)\n").unwrap();
    let win = Win::open(1440., 900., |w, cx| {
        WriterApp::watch_close(w, cx);
        WriterApp::new(cx, false, Some(path.clone()))
    });
    let mut a = App { win, desk };
    let p = a.at(0, 2);
    right_press(&mut a, p);
    a.press("cx-link");
    assert!(a.win.cx.has_pending_prompt());
    let _ = std::fs::remove_file(path);
}

#[test]
fn right_click_unlinks_a_link_and_deletes_an_image() {
    let desk = Desk::new("win-context-unlink", "");
    let path = desk.path.with_extension("md");
    let md = "[あいう](https://example.com/)\n\n![えお](a.png)\n";
    std::fs::write(&path, md).unwrap();
    let win = Win::open(1440., 900., |w, cx| {
        WriterApp::watch_close(w, cx);
        WriterApp::new(cx, false, Some(path.clone()))
    });
    let mut a = App { win, desk };
    // 0〜4 は切り貼り、5 は区切り、6 がリンクの解除（画像の段落では画像の削除）。
    let p = a.at(0, 2);
    right_press(&mut a, p);
    a.press("cx-6");
    assert!(a.para(0).runs.iter().all(|r| r.md_link.is_none()));
    assert!(a.text().starts_with("あいう"));
    let block = a.input(|t| {
        let body = &t.editor().document().body;
        let image = |b: &Block| matches!(b, Block::Paragraph(p) if p.runs.iter().any(is_image));
        body.iter().position(image).unwrap()
    });
    let p = a.at(block, 1);
    right_press(&mut a, p);
    a.press("cx-6");
    assert!(!a.text().contains("えお"));
    // 元に戻すと両方戻る。
    a.update(|v, w, cx| v.run_command(Command::Undo, w, cx));
    a.update(|v, w, cx| v.run_command(Command::Undo, w, cx));
    assert!(a.text().contains("えお"));
    assert!(a.para(0).runs.iter().any(|r| r.md_link.is_some()));
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_forced_quit_keeps_an_unsaved_new_document() {
    let mut a = Win::open(1440., 900., |w, cx| {
        WriterApp::watch_close(w, cx);
        WriterApp::new(cx, true, None)
    });
    a.keys("x");
    a.update(|v, _, _| v.flush_on_quit());
    let kept = crate::recent::load()
        .into_iter()
        .find(|p| p.to_string_lossy().contains("回復"))
        .expect("最近使った一覧に退避した文書がある");
    let (doc, _) = crate::autosave::Autosave::open(kept).unwrap();
    assert!(!doc.body.is_empty());
}

#[test]
fn tidy_headings_applies_only_the_chosen_lines() {
    let mut a = App::new("tidy", "第1章 目的\n本文の行です\n第2章 持ち物");
    let styles = |a: &App| {
        a.input(|t| {
            t.editor()
                .document()
                .body
                .iter()
                .map(|b| match b {
                    ppew_wml::model::Block::Paragraph(p) => p.style_id.clone(),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
    };
    a.update(|v, w, cx| v.run_command(Command::TidyHeadings, w, cx));
    a.settle();
    let rows = |a: &App| {
        a.read(|v| {
            let t = v.open.as_ref().and_then(|o| o.tidy.as_ref());
            t.map(|t| t.rows.iter().map(|r| r.1).collect::<Vec<_>>())
        })
    };
    assert_eq!(rows(&a), Some(vec![false, false]), "初めはどれも選ばない");
    a.press("tidy-on-1");
    a.press("tidy-apply");
    a.settle();
    assert_eq!(styles(&a), [None, None, Some("Heading1".to_string()), None]);
    assert_eq!(rows(&a), Some(vec![false]), "残りを調べ直す");
}

#[test]
fn preflight_lists_findings_and_goes_to_the_place() {
    let mut a = App::new("preflight", "本文\n提出者: ＿＿");
    a.update(|v, w, cx| v.run_command(Command::Preflight, w, cx));
    a.settle();
    let found = |a: &App| {
        a.read(|v| {
            let p = v.open.as_ref().and_then(|o| o.preflight.as_ref());
            p.map(|p| {
                p.found
                    .iter()
                    .filter(|f| f.kind == ppew_wml::check::Kind::Blank)
                    .count()
            })
        })
    };
    assert_eq!(found(&a), Some(1));
    a.press("preflight-go-0");
    a.settle();
    let sel = a.input(|t| t.selection());
    assert_eq!((sel.0.block, sel.0.offset, sel.1.offset), (1, 5, 7));
}

#[test]
fn an_unsaved_new_document_comes_back_until_it_is_saved_or_discarded() {
    let blank = || Win::open(1440., 900., |_, cx| WriterApp::new(cx, true, None));
    let typed = || {
        let mut w = blank();
        w.settle();
        w.typ("下書き");
        std::thread::sleep(crate::autosave::DELAY);
        w.update(|v, _, cx| v.tick(cx));
        w
    };
    let w = typed();
    // 書いている窓の控えは、ほかの窓には出さない。
    assert!(crate::drafts::list().is_empty());
    drop(w); // 落ちた
    let left = crate::drafts::list();
    assert_eq!(left.len(), 1);

    let mut w = Win::open(1440., 900., |_, cx| WriterApp::new(cx, false, None));
    let path = left[0].0.clone();
    w.update(|v, _, cx| v.open_path(path, cx));
    w.settle();
    w.read(|v| {
        let o = v.open.as_ref().unwrap();
        assert_eq!(o.input.text(), "下書き");
        assert!(o.save.path().is_none() && o.save.dirty(o.input.rev));
        assert!(v.recent.is_empty());
    });
    let desk = Desk::new("win-draft-save", "");
    let target = desk.path.with_file_name("saved.docx");
    w.update(|v, _, _| {
        let o = v.open.as_mut().unwrap();
        o.save
            .save_as(target, o.input.editor(), o.input.rev)
            .unwrap();
    });
    drop(w);
    assert!(crate::drafts::list().is_empty());

    let mut w = typed();
    w.update(|v, _, _| v.open.as_mut().unwrap().save.discard_draft());
    drop(w);
    assert!(crate::drafts::list().is_empty());
}

#[test]
fn secondary_enter_breaks_the_page_at_the_caret() {
    let mut a = App::new("pagebreak", "あいうえ");
    let p = a.at(0, 2);
    a.press_at(p);
    a.keys("secondary-enter");
    assert_eq!(a.text(), "あい\nうえ");
    assert_eq!(a.para(1).props.page_break_before, Some(true));
    assert_eq!(a.read(|v| v.open.as_ref().unwrap().prepared.len()), 2);
    a.keys("secondary-z");
    assert_eq!(a.text(), "あいうえ");
    a.keys("secondary-shift-z");
    assert_eq!(a.text(), "あい\nうえ");
    assert_eq!(a.para(1).props.page_break_before, Some(true));
}

#[test]
fn another_document_opens_in_its_own_window_and_the_same_one_is_not_opened_twice() {
    let desk = Desk::new("win-windows", "");
    let other = desk.path.with_file_name("other.txt");
    std::fs::write(&other, "べつ").unwrap();
    let third = desk.path.with_file_name("third.txt");
    std::fs::write(&third, "さんばん").unwrap();
    let mut w = Win::open(1440., 900., |_, cx| WriterApp::new(cx, false, None));
    // 起動画面の窓はそのまま使う。
    w.update(|v, _, cx| v.open_path(other.clone(), cx));
    w.settle();
    assert_eq!(w.cx.cx.windows().len(), 1);
    w.read(|v| assert_eq!(v.open.as_ref().unwrap().input.text(), "べつ"));
    // 別の文書は新しい窓。いまの文書はそのまま。
    w.update(|v, _, cx| v.open_path(third.clone(), cx));
    w.settle();
    assert_eq!(w.cx.cx.windows().len(), 2);
    w.read(|v| assert_eq!(v.open.as_ref().unwrap().input.text(), "べつ"));
    // もう開いている文書は増やさない。
    w.update(|v, _, cx| v.open_path(third.clone(), cx));
    w.settle();
    assert_eq!(w.cx.cx.windows().len(), 2);
}

#[test]
fn several_dropped_photos_go_into_the_document_in_order() {
    let mut a = App::new("drop-photos", "あ");
    let dir = Desk::new("drop-photos-files", "");
    let png = |w: u8| {
        let mut b = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13];
        b.extend_from_slice(b"IHDR");
        b.extend_from_slice(&[0, 0, 0, w, 0, 0, 0, 10, 8, 2, 0, 0, 0]);
        b.extend_from_slice(b"\0\0\0\0\0\0\0\0IEND\0\0\0\0");
        b
    };
    let (one, two) = (
        dir.path.with_file_name("1.png"),
        dir.path.with_file_name("2.png"),
    );
    std::fs::write(&one, png(11)).unwrap();
    std::fs::write(&two, png(22)).unwrap();
    let at = a.at(0, 1);
    a.win
        .update(|v, _, cx| v.drop_files(&[one.clone(), two.clone()], at, cx));
    a.win.settle();
    let widths: Vec<u64> = a
        .para(0)
        .runs
        .iter()
        .filter_map(|r| r.new_image.as_ref().map(|i| i.cx))
        .collect();
    assert_eq!(widths, [11 * 9525, 22 * 9525]);
}

#[test]
fn overwriting_an_outside_change_keeps_their_version() {
    let mut a = App::new("overwrite", "あいう");
    a.typ("自分");
    let theirs = ppew_wml::save::save_new(&ppew_wml::model::Document::new_blank()).unwrap();
    std::fs::write(&a.desk.path, &theirs).unwrap();
    a.update(|v, _, cx| v.tick(cx));
    a.update(|v, w, cx| v.choose(crate::external_change::Choice::Overwrite, w, cx));
    assert_ne!(std::fs::read(&a.desk.path).unwrap(), theirs);
    let dir = crate::autosave::backup_dir().unwrap();
    let kept = ppew_ui::files::versions_of(&dir, &a.desk.path).unwrap();
    assert!(
        kept.iter().any(|(p, _)| {
            ppew_ui::files::unpack(p).unwrap();
            std::fs::read(p).unwrap() == theirs
        }),
        "相手の版が控えに残る"
    );
}

#[test]
fn reloading_keeps_my_unsaved_edits_as_a_draft() {
    let mut a = App::new("reload", "あいう");
    a.typ("自分");
    let theirs = ppew_wml::save::save_new(&ppew_wml::model::Document::new_blank()).unwrap();
    std::fs::write(&a.desk.path, &theirs).unwrap();
    a.update(|v, _, cx| v.tick(cx));
    let mine = a.text();
    a.update(|v, w, cx| v.choose(crate::external_change::Choice::Reload, w, cx));
    a.settle();
    assert_ne!(a.text(), mine, "読み直した");
    let drafts = crate::drafts::list();
    assert_eq!(drafts.len(), 1);
    let doc = crate::autosave::read_version(&drafts[0].0).unwrap();
    let text = crate::text_input::TextInput::new(doc, false).text();
    assert_eq!(text, mine);
}

#[test]
fn save_as_adds_the_extension_and_keeps_what_it_replaces() {
    let mut a = App::new("saveasext", "あいう");
    let typed = a
        .desk
        .path
        .with_file_name(format!("ppew-writer-{}-議事録 12.22", std::process::id()));
    let real = std::path::PathBuf::from(format!("{}.docx", typed.display()));
    // 選択画面の上書き確認を通っていない、同じ名前の別のファイル。
    std::fs::write(&real, b"someone else").unwrap();
    a.update(|v, w, cx| v.save_as(w, cx));
    a.cx.simulate_new_path_selection(|_| Some(typed.clone()));
    a.settle();
    assert!(!typed.exists());
    assert_eq!(&std::fs::read(&real).unwrap()[..2], b"PK");
    assert!(a.read(|v| v.open.as_ref().unwrap().save.path() == Some(real.as_path())));
    let dir = crate::autosave::backup_dir().unwrap();
    let kept = ppew_ui::files::versions_of(&dir, &real).unwrap();
    assert!(
        kept.iter()
            .any(|(p, _)| std::fs::read(p).unwrap() == b"someone else")
    );
    let _ = std::fs::remove_file(&real);
}

/// 拡張子を足した先に別のファイルがあれば、上書きしない（選択画面の上書き確認を通っていない）。
#[test]
fn pdf_export_and_version_copy_do_not_overwrite_a_renamed_target() {
    let mut a = App::new("renamed", "一");
    let pdf = a
        .desk
        .path
        .with_file_name(format!("renamed-{}.pdf", std::process::id()));
    let docx = a.desk.path.with_extension("renamed-copy.docx");
    std::fs::write(&pdf, b"someone else").unwrap();
    std::fs::write(&docx, b"someone else").unwrap();
    let typed = pdf.with_extension("");
    a.update(|v, w, cx| v.run_command(Command::ExportPdf, w, cx));
    a.cx.simulate_new_path_selection(move |_| Some(typed));
    a.settle();
    assert_eq!(std::fs::read(&pdf).unwrap(), b"someone else");
    a.update(|v, w, cx| v.run_command(Command::Versions, w, cx));
    a.settle();
    let typed = docx.with_extension("");
    a.press("open-copy");
    a.cx.simulate_new_path_selection(move |_| Some(typed));
    a.settle();
    assert_eq!(std::fs::read(&docx).unwrap(), b"someone else");
    let _ = std::fs::remove_file(pdf);
    let _ = std::fs::remove_file(docx);
}

/// 外で消された文書は、編集していなくても聞かずに閉じない。
#[test]
fn closing_a_document_deleted_outside_asks_first() {
    let mut a = App::new("close-deleted", "本文");
    std::fs::remove_file(&a.desk.path).unwrap();
    assert!(!a.update(|v, _, cx| v.request_close(cx)));
    let why = Some(Some(ppew_ui::files::MSG_MISSING.to_string()));
    assert!(a.read(|v| v.close_ask == why));
}

/// D-211: Sheets の表を見た目ごと貼る。保存して開き直しても残る。
#[test]
fn a_sheets_table_pastes_with_its_look_and_survives_reopening() {
    use ppew_core::clip_table::{ClipCell, ClipTable};
    let head = ClipCell {
        text: "品名".into(),
        bold: true,
        fill: Some(0xFFF2CC),
        span: (2, 1),
        ..ClipCell::default()
    };
    let hidden = ClipCell {
        span: (0, 0),
        ..ClipCell::default()
    };
    let cell = |t: &str| ClipCell {
        text: t.into(),
        ..ClipCell::default()
    };
    let table = ClipTable {
        widths: vec![60.0, 40.0],
        heights: vec![15.0, 15.0],
        rows: vec![vec![head, hidden], vec![cell("りんご"), cell("3")]],
    };
    let mut a = App::new("sheets-table", "前");
    let p = a.at(0, 1);
    a.press_at(p);
    a.update(|_, _, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string_with_metadata(
            "品名\t\nりんご\t3\n".into(),
            table.encode(),
        ));
    });
    a.keys("secondary-v");
    let pasted = |a: &mut App| {
        a.input(|t| {
            let found = t.editor().document().body.iter().find_map(|b| match b {
                ppew_wml::model::Block::Table(t) => Some(t.clone()),
                _ => None,
            });
            found.expect("表")
        })
    };
    let check = |t: ppew_wml::model::Table| {
        assert_eq!((t.rows.len(), t.cols()), (2, 2));
        assert_eq!(t.layout.merges.len(), 1);
        assert_eq!(t.layout.fills, vec![(0, 0, "FFF2CC".to_string())]);
        // 読み直したセルは、先頭にセルの設定（`Block::Other`）がある。
        let p = t.rows[0].cells[0].iter().find_map(|b| match b {
            ppew_wml::model::Block::Paragraph(p) => Some(p),
            _ => None,
        });
        let p = p.expect("段落");
        assert!(p.runs[0].bold && p.runs[0].text == "品名");
    };
    check(pasted(&mut a));
    let path = a.desk.path.clone();
    a.update(|v, _, _| {
        let o = v.open.as_mut().unwrap();
        o.save.save(o.input.editor(), o.input.rev).unwrap();
    });
    a.update(|v, _, cx| v.load(path, cx));
    a.settle();
    check(pasted(&mut a));
}

#[test]
fn a_clicked_picture_is_what_delete_backspace_and_cut_remove() {
    let mut a = App::new("pick-picture", "あいう");
    a.update(|v, _, cx| {
        v.act(cx, |t| {
            let at = Pos {
                block: 0,
                offset: 1,
            };
            t.edit_body(|e, _, _| e.insert_image(at, "png", vec![0], 720_000, 360_000));
        });
    });
    a.settle();
    let has = |a: &App| a.para(0).runs.iter().any(is_image);
    let picture = |a: &App| {
        a.read(|v| {
            let o = v.open.as_ref().unwrap();
            let hit = (0..600).flat_map(|y| (0..600).map(move |x| (x as f32, y as f32)));
            let (x, y) = hit
                .into_iter()
                .find(|&(x, y)| o.view.picture_at(0, x, y).is_some())
                .unwrap();
            on_paper(v, 0, x + 2.0, y + 2.0)
        })
    };
    let cut = if cfg!(target_os = "macos") {
        "cmd-x"
    } else {
        "ctrl-x"
    };
    for key in ["delete", "backspace", cut] {
        let p = picture(&a);
        a.press_at(p);
        a.keys(key);
        assert!(!has(&a), "{key}");
        assert_eq!(a.text(), "あいう", "{key}");
        a.update(|v, w, cx| v.run_command(Command::Undo, w, cx));
        a.settle();
        assert!(has(&a), "{key}");
    }
    // 打ち始めたり、ほかの所を押したりすると、画像は選ばれていない。
    let p = picture(&a);
    a.press_at(p);
    a.typ("x");
    a.keys("backspace");
    assert!(has(&a));
    assert_eq!(a.text(), "あいう");
    let p = picture(&a);
    a.press_at(p);
    let p = a.at(0, 3);
    a.press_at(p);
    a.keys("backspace");
    assert!(has(&a));
    assert_eq!(a.text(), "あい");
    // 大きさを変えても選んだまま。
    let p = picture(&a);
    a.press_at(p);
    a.update(|v, _, cx| v.run_image(0, cx));
    a.keys("delete");
    assert!(!has(&a));
    assert_eq!(a.text(), "あい");
}

#[test]
fn size_box_in_the_toolbar_changes_only_the_size() {
    let mut a = App::new("size", "あいう");
    a.keys("secondary-a");
    a.press("tb-size");
    a.typ("20");
    a.keys("enter");
    let size = |a: &App| a.para(0).runs[0].size;
    assert_eq!((a.text().as_str(), size(&a)), ("あいう", Some(40)));
    // おかしい大きさは断り、Esc で欄をやめても変わらない。本文にも入らない。
    for bad in ["0", "abc", "99999999999"] {
        a.press("tb-size");
        a.typ(bad);
        a.keys("enter");
        assert!(
            a.read(|v| v.prompt.as_ref().is_some_and(|p| p.why.is_some())),
            "{bad}"
        );
        a.keys("escape");
    }
    assert_eq!((a.text().as_str(), size(&a)), ("あいう", Some(40)));
}

#[test]
fn reopening_find_replaces_the_old_word() {
    let mut a = App::new("refind", "abc");
    a.keys("secondary-f");
    a.typ("ab");
    a.keys("secondary-f");
    a.typ("c");
    assert_eq!(
        a.read(|v| v.find.as_ref().map(|b| b.find.text().to_string())),
        Some("c".into())
    );
}

/// 主な画面のボタンと欄に、役割と名前がある（188）。
#[gpui::test]
fn buttons_and_fields_are_named_for_screen_readers() {
    use gpui::Role;
    let mut a = App::new("spoken", "あいう");
    let s = a.spoken();
    s.has(Role::Button, "太字（⌘B）");
    s.has(Role::Button, "元に戻す（⌘Z）");
    s.has(Role::Button, "機能を検索");
    s.has(Role::ComboBox, "書体");
    s.has(Role::TextInput, "文字の大きさ");
    a.keys("secondary-f");
    a.spoken().has(Role::TextInput, "検索");
}

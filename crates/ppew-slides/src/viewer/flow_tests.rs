//! 本物の窓の道（クリック・キー・焦点・メニュー）を流す通しのテスト。土台は ppew-ui の testkit（D-160）。
//! OS のダイアログは土台の返事、IME は `EntityInputHandler` の呼び出しで代える。

use std::path::{Path, PathBuf};

use gpui::{Modifiers, MouseButton, MouseDownEvent, Pixels, Point, point, px, size};
use ppew_core::edit::{ShapeAddr, TextTarget, text_body};
use ppew_core::model::{Rect, Run, ShapeKind};
use ppew_slides::canvas::paint::{MARGIN, slide_rect};
use ppew_slides::insert::{ChartPreset, ShapePreset};
use ppew_slides::inspector::TableAction;
use ppew_slides::slide_ops::MenuItem;

use super::screen::Menu;
use super::{Doc, Phase, Viewer};
use crate::testkit::Win;

/// テストの置き場所。アプリのデータ（最近使ったファイル・控え・パネルの開閉・設定）もここに向け、
/// 使う人の本物のフォルダには触らない。窓を開く前に必ず呼ぶ。
fn root() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ppew-slides-flow-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    ppew_slides::ui::recent::set_app_dir(dir.join("app"));
    dir
}

/// 見本の写し。
fn copy(name: &str) -> PathBuf {
    let path = root().join(format!("{name}.pptx"));
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/animation.pptx");
    std::fs::copy(from, &path).unwrap();
    path
}

struct App {
    win: Win<Viewer>,
    path: PathBuf,
}

impl std::ops::Deref for App {
    type Target = Win<Viewer>;
    fn deref(&self) -> &Self::Target {
        &self.win
    }
}

impl std::ops::DerefMut for App {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.win
    }
}

fn window(path: Option<PathBuf>) -> Win<Viewer> {
    root();
    Win::open(1920., 1080., |w, cx| {
        Viewer::watch_close(w, cx);
        Viewer::new(path, false, w, cx)
    })
}

impl App {
    fn new(name: &str) -> Self {
        let path = copy(name);
        let mut win = window(Some(path.clone()));
        // 最初の描画の後、配置ができた姿にする。
        win.update(|_, w, _| w.refresh());
        Self { win, path }
    }

    fn doc<R>(&self, f: impl FnOnce(&Doc) -> R) -> R {
        self.read(|v| match &v.phase {
            Phase::Ready(d) => f(d),
            _ => panic!("資料が開いていない"),
        })
    }

    fn read_only(&mut self) {
        self.update(|v, _, _| match &mut v.phase {
            Phase::Ready(d) => d.autosave.read_only(),
            _ => panic!("資料が開いていない"),
        });
    }

    /// 1枚目の図形を右の矢印で1回動かした（まだ保存していない）状態にする。
    fn edited(name: &str) -> Self {
        let mut app = Self::new(name);
        app.update(|v, _, cx| match &mut v.phase {
            Phase::Ready(d) => {
                d.selection.shapes = vec![0];
                cx.notify();
            }
            _ => panic!("資料が開いていない"),
        });
        app.keys("right");
        assert!(app.doc(|d| d.autosave.dirty()));
        app
    }

    /// スライドの上の EMU の点を、今の画面の点にする。紙の場所は描いた要素の枠から出し、
    /// 当たり判定が使う記録（`slide_area`）と同じことも確かめる。
    fn at(&mut self, x: i64, y: i64) -> Point<Pixels> {
        let bounds = self.find("slide-view").expect("紙が描かれていない");
        self.read(|v| {
            let Phase::Ready(d) = &v.phase else {
                panic!("資料が開いていない")
            };
            let list = &d.prepared(d.current).expect("配置がまだ").list;
            let (_, a) = slide_rect(list, bounds, MARGIN).expect("紙が無い");
            assert_eq!(v.slide_area(d), Some((a.x0, a.y0, a.x1, a.y1)));
            let (w, h) = d.size();
            point(
                px(a.x0 + (a.x1 - a.x0) * x as f32 / w as f32),
                px(a.y0 + (a.y1 - a.y0) * y as f32 / h as f32),
            )
        })
    }

    fn rect(&self, shape: usize) -> Rect {
        self.doc(|d| {
            d.presentation.slides[d.current].shapes[shape]
                .transform
                .rect
        })
    }

    /// 図形の中の点（左上から幅・高さの割合）。
    fn inside(&mut self, shape: usize, fx: f32, fy: f32) -> Point<Pixels> {
        let r = self.rect(shape);
        let x = r.x.0 + (r.width.0 as f32 * fx) as i64;
        let y = r.y.0 + (r.height.0 as f32 * fy) as i64;
        self.at(x, y)
    }

    fn double_click(&mut self, at: Point<Pixels>) {
        for click_count in [1, 2] {
            self.cx.simulate_event(MouseDownEvent {
                position: at,
                modifiers: Modifiers::default(),
                button: MouseButton::Left,
                click_count,
                first_mouse: false,
            });
            self.cx
                .simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
            self.settle();
        }
    }

    fn right_click(&mut self, id: &str) {
        let at = self.find(id).expect("右クリックする物").center();
        let none = Modifiers::default();
        self.cx.simulate_mouse_down(at, MouseButton::Right, none);
        self.cx.simulate_mouse_up(at, MouseButton::Right, none);
        self.settle();
    }

    /// 2枚目の図形（文字を持つ）の文字と、最後の run。
    fn text(&self) -> String {
        self.runs().into_iter().map(|r| r.text).collect()
    }

    fn last_run(&self) -> Run {
        self.runs().pop().unwrap()
    }

    fn runs(&self) -> Vec<Run> {
        self.doc(|d| {
            let target = TextTarget {
                shape: ShapeAddr::top(0, 1),
                cell: None,
            };
            let body = text_body(&d.presentation, &target).unwrap();
            body.paragraphs
                .iter()
                .flat_map(|p| p.runs.clone())
                .collect()
        })
    }

    fn menu(&self) -> Option<Menu> {
        self.read(|v| v.menu)
    }

    fn shapes(&self) -> usize {
        self.doc(|d| d.presentation.slides[d.current].shapes.len())
    }

    fn parts(&self) -> Vec<String> {
        self.doc(|d| {
            let slides = d.presentation.slides.iter();
            slides.map(|s| s.source.part.clone()).collect()
        })
    }
}

fn load(path: &Path) -> ppew_core::model::Presentation {
    let pkg = ppew_core::package::open_package(path, &Default::default()).unwrap();
    ppew_ooxml::load_presentation(&pkg).unwrap()
}

fn x_of(path: &Path) -> i64 {
    load(path).slides[0].shapes[0].transform.rect.x.0
}

#[test]
fn closing_writes_the_pending_edit_first() {
    let mut app = App::edited("close-save");
    let before = x_of(&app.path);
    assert!(app.cx.simulate_close(), "書けたら閉じる");
    assert!(x_of(&app.path) > before, "2秒待たなくても書かれている");
}

#[test]
fn closing_asks_when_it_cannot_write() {
    let mut app = App::edited("close-ask");
    let before = x_of(&app.path);
    app.read_only();
    assert!(!app.cx.simulate_close(), "書けないので閉じない");
    app.settle();
    assert_eq!(
        app.read(|v| v.close_ask.clone()),
        Some(Some(ppew_slides::autosave::MSG_READONLY.to_string()))
    );
    // 閉じない: 問いが消え、資料はそのまま。
    app.press("dlg-cancel");
    assert_eq!(app.read(|v| v.close_ask.clone()), None);
    assert!(app.doc(|d| d.autosave.dirty()));
    assert_eq!(x_of(&app.path), before);
}

#[test]
fn closing_can_save_as_and_then_closes() {
    let mut app = App::edited("close-save-as");
    let before = x_of(&app.path);
    app.read_only();
    assert!(!app.cx.simulate_close());
    app.settle();
    let other = app.path.with_file_name("close-save-as-copy.pptx");
    app.press("dlg-ok");
    let to = other.clone();
    app.cx.simulate_new_path_selection(move |_| Some(to));
    app.cx.run_until_parked();
    assert!(x_of(&other) > before);
    assert_eq!(x_of(&app.path), before, "元は書き換えない");
    assert!(app.cx.windows().is_empty(), "書けたら窓を閉じる");
}

#[test]
fn closing_can_throw_the_edit_away() {
    let mut app = App::edited("close-discard");
    let before = x_of(&app.path);
    app.update(|v, _, cx| v.toggle_reader(cx));
    assert!(!app.cx.simulate_close(), "閲覧中は勝手に書かずに聞く");
    app.settle();
    // 押すと窓が無くなるので、描き直しは待たない。
    let at = app.find("dlg-discard").unwrap().center();
    app.cx.simulate_click(at, Modifiers::default());
    app.cx.run_until_parked();
    assert!(app.cx.windows().is_empty());
    assert_eq!(x_of(&app.path), before);
}

#[test]
fn quitting_writes_the_pending_edit() {
    let app = App::edited("close-quit");
    let before = x_of(&app.path);
    app.cx.cx.update(|cx| cx.shutdown());
    assert!(x_of(&app.path) > before);
}

#[test]
fn a_notice_does_not_move_the_paper_and_the_first_drag_moves_the_shape() {
    // 「無いフォント」の知らせが出ている状態にする（端末にある書体しだいで出ないので、ここで足す）。
    let mut app = App::new("first-drag");
    app.update(|v, _, cx| match &mut v.phase {
        Phase::Ready(d) => {
            let subs = [("無い書体".to_string(), "代わりの書体".to_string())];
            d.missing.update(&subs.into());
            cx.notify();
        }
        _ => panic!("資料が開いていない"),
    });
    assert!(app.doc(|d| d.missing.text().is_some()));
    let paper = app.at(0, 0);
    let before = app.rect(1);
    let from = app.inside(1, 0.5, 0.5);
    app.drag(from, from + point(px(40.), px(0.)));
    let after = app.rect(1);
    assert!(
        after.x.0 > before.x.0 && after.y == before.y,
        "押した図形が横に動く"
    );
    app.update(|v, _, cx| v.notify("知らせ", false, cx));
    assert_eq!(app.at(0, 0), paper);
    // 無いフォントの知らせは紙より下（状態の帯）にあり、紙に重ならない。
    assert!(app.find("missing-fonts").expect("知らせ").top() > paper.y);
    app.press("missing-fonts-close");
    assert!(app.doc(|d| d.missing.text().is_none()));
    assert_eq!(app.at(0, 0), paper);
    // 窓の大きさを変えた直後も、記録と描いた場所が合う。
    app.cx.simulate_resize(size(px(1280.), px(800.)));
    app.settle();
    app.at(0, 0);
}

#[test]
fn double_click_edits_text_and_typing_goes_in() {
    let mut app = App::new("type");
    let p = app.inside(1, 0.8, 0.8);
    app.double_click(p);
    assert!(app.doc(|d| d.text.is_some()), "文字の編集に入る");
    let old = app.text();
    app.keys("end");
    app.typ("abc");
    assert_eq!(app.text(), format!("{old}abc"));
    // 日本語入力: 変換中は資料に入らず、確定で入る。
    app.compose(&["か", "かんじ"]);
    assert_eq!(app.text(), format!("{old}abc"));
    app.confirm("漢字");
    assert_eq!(app.text(), format!("{old}abc漢字"));
    // 打った分は1回で戻る（1文字ずつではない）。
    app.keys("secondary-z");
    assert_eq!(app.text(), old);
    // 何も選ばずに太字・大きさを押してから打つ。
    app.keys("end");
    app.press("tb-bold");
    app.press("pt-up");
    app.typ("z");
    let last = app.last_run();
    assert_eq!(last.text, "z");
    assert!(last.props.bold);
    assert_eq!(last.props.size, 1900);
    // 日本語入力でも同じ（斜体を押してから変換して確定）。
    app.press("tb-italic");
    app.compose(&["かんじ"]);
    app.confirm("漢字");
    let last = app.last_run();
    assert_eq!((last.text.as_str(), last.props.italic), ("漢字", true));
}

#[test]
fn slide_size_from_the_side_panel_and_the_palette() {
    use ppew_slides::slide_ops::SLIDE_SIZES;
    let mut app = App::new("slide-size");
    let size = |app: &App| app.doc(|d| d.presentation.slide_size);
    let (before, old) = (app.rect(1), size(&app));
    assert_eq!(old, SLIDE_SIZES[1].1);
    // 何も選んでいないときの右の欄。
    app.update(|v, _, cx| {
        v.panels.open(ppew_slides::ui::layout::SideTab::Format);
        cx.notify();
    });
    app.settle();
    app.press("slide-size");
    app.press("slide-size-0");
    assert_eq!(size(&app), SLIDE_SIZES[0].1);
    assert_eq!(app.rect(1).x.0, before.x.0 + 1_524_000, "中央に寄る");
    app.at(0, 0); // 紙も新しい形で描き直っている
    app.doc(|d| {
        let slides = 0..d.slides.len();
        let widths = slides.map(|i| d.prepared(i).expect("配置がまだ").list.size.width);
        assert!(widths.into_iter().all(|w| w == 960.));
    });
    app.keys("secondary-z");
    assert_eq!((size(&app), app.rect(1)), (old, before));
    // ⌘K から変えて、保存して開き直す。
    app.update(|v, w, cx| {
        v.run_command(ppew_slides::command_palette::Command::SlideSize(2), w, cx)
    });
    app.settle();
    assert!(app.doc(|d| d.autosave.dirty()));
    assert!(app.cx.simulate_close());
    assert_eq!(load(&app.path).slide_size, SLIDE_SIZES[2].1);
}

/// 1x1 の PNG。
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x08, 0xd7, 0x63, 0xf8, 0xcf, 0xc0, 0x00,
    0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xdd, 0x8d, 0xb0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
    0x44, 0xae, 0x42, 0x60, 0x82,
];

#[test]
fn move_resize_and_undo_with_the_mouse() {
    let mut app = App::new("resize");
    let before = app.rect(1);
    let from = app.inside(1, 0.5, 0.5);
    app.drag(from, from + point(px(30.), px(20.)));
    let moved = app.rect(1);
    assert!(moved.x.0 > before.x.0 && moved.y.0 > before.y.0);
    assert_eq!(moved.width, before.width);
    // 右下のつまみ。
    let corner = app.inside(1, 1.0, 1.0);
    app.drag(corner, corner + point(px(25.), px(15.)));
    let sized = app.rect(1);
    assert!(sized.width.0 > moved.width.0 && sized.height.0 > moved.height.0);
    assert_eq!((sized.x, sized.y), (moved.x, moved.y));
    app.keys("secondary-z");
    assert_eq!(app.rect(1), moved);
    app.press("tb-undo");
    assert_eq!(app.rect(1), before);
}

#[test]
fn add_reorder_and_delete_slides() {
    let mut app = App::new("slides");
    let first = app.parts();
    app.press("tb-add");
    app.press("add-0");
    assert_eq!(app.parts().len(), first.len() + 1);
    app.keys("secondary-z");
    assert_eq!(app.parts(), first);
    // 1枚目を3枚目の場所へドラッグする。
    let a = app.find("slide-row-0").unwrap().center();
    let b = app.find("slide-row-2").unwrap().center();
    app.drag(a, b);
    assert_eq!(
        app.parts(),
        [first[1].clone(), first[2].clone(), first[0].clone()]
    );
    // 右クリックのメニューから削除。
    app.right_click("slide-row-0");
    let delete = app.read(|v| {
        let items = &v.slide_menu.as_ref().unwrap().items;
        items.iter().position(|i| *i == MenuItem::Delete).unwrap()
    });
    app.press(&format!("slide-menu-{delete}"));
    assert_eq!(app.parts(), [first[2].clone(), first[0].clone()]);
}

#[test]
fn every_insert_item_adds_something_and_survives_reopening() {
    let mut app = App::new("insert");
    let mut expected = app.shapes();
    let mut items: Vec<String> = vec!["in-0".into()];
    items.extend((0..ShapePreset::ALL.len()).map(|i| format!("in-shape-{i}")));
    items.extend((0..ChartPreset::ALL.len()).map(|i| format!("in-chart-{i}")));
    items.push("table-size-203".into());
    for item in items {
        app.press("tb-insert");
        app.press(&item);
        expected += 1;
        assert_eq!(app.shapes(), expected, "{item}");
        app.keys("escape escape");
    }
    // 画像: 選ぶ画面の返事を代える。
    let png = root().join("dot.png");
    std::fs::write(&png, PNG).unwrap();
    app.press("tb-insert");
    app.press("in-1");
    app.cx
        .simulate_path_prompt_response(move |_| Some(vec![png]));
    app.settle();
    assert_eq!(app.shapes(), expected + 1);
    // 表はキーボードでも選べる。Tab だけでマス目まで行ける。
    app.press("tb-insert");
    let on_grid = |app: &mut App| app.update(|v, w, _| v.grid.is_focused(w));
    for _ in 0..80 {
        if on_grid(&mut app) {
            break;
        }
        app.keys("tab");
    }
    assert!(on_grid(&mut app));
    app.keys("right down right right enter");
    assert_eq!(app.menu(), None);
    let (rows, columns) =
        app.doc(
            |d| match &d.presentation.slides[0].shapes.last().unwrap().kind {
                ShapeKind::Table(t) => (t.rows.len(), t.column_widths.len()),
                k => panic!("表ではない: {k:?}"),
            },
        );
    assert_eq!((rows, columns), (2, 3));
    app.keys("secondary-s");
    assert_eq!(app.read(|v| v.notice.clone().filter(|n| n.1)), None);
    assert_eq!(load(&app.path).slides[0].shapes.len(), app.shapes());
}

#[test]
fn menus_close_and_switch_in_one_click() {
    let mut app = App::new("menus");
    app.press("tb-insert");
    assert_eq!(app.menu(), Some(Menu::Insert));
    app.press("tb-insert");
    assert_eq!(app.menu(), None, "同じボタンで閉じる");
    app.press("tb-insert");
    app.keys("escape");
    assert_eq!(app.menu(), None);
    // 外を押すと閉じ、押した所の図形は選ばれない。
    app.press("tb-export");
    let p = app.inside(1, 0.5, 0.5);
    app.press_at(p);
    assert_eq!(app.menu(), None);
    assert_eq!(app.doc(|d| d.selection.clone()), Default::default());
    // 別のボタンへは1回で移る（道具バー・題名の帯）。
    app.press("tb-export");
    app.press("tb-show");
    assert_eq!(app.menu(), Some(Menu::Show));
    app.press("tb-file");
    assert_eq!(app.menu(), Some(Menu::File));
    // ファイルのメニューは下の道具バーを覆うので、右端のボタンを経由する。
    app.press("tb-export");
    app.press("tb-add");
    assert_eq!(app.menu(), Some(Menu::AddSlide));
    // メニューでないボタンも、開いたまま1回で効く（道具バー・下の帯・右の欄）。
    app.press("tb-list");
    assert_eq!(app.menu(), None);
    assert!(!app.read(|v| v.panels.list), "道具バー");
    let notes = app.read(|v| v.notes.is_open());
    app.press("tb-export");
    app.press("status-notes");
    assert_eq!(app.menu(), None);
    assert_ne!(app.read(|v| v.notes.is_open()), notes, "下の帯");
}

#[test]
fn slideshow_starts_advances_and_ends() {
    let mut app = App::new("show");
    let position = |app: &App| {
        app.view.read_with(&app.cx, |v, cx| {
            v.show.as_ref().unwrap().show.read(cx).position()
        })
    };
    for item in ["sh-0", "sh-1", "sh-2"] {
        app.press("tb-show");
        // 発表中は描き続けることがあるので、描き終わりは待たない。
        let at = app.find(item).unwrap().center();
        app.cx.simulate_click(at, Modifiers::default());
        app.cx.run_until_parked();
        assert!(app.read(|v| v.show.is_some()), "{item}");
        let first = position(&app);
        for _ in 0..30 {
            if position(&app) != first {
                break;
            }
            app.cx.simulate_keystrokes("right");
        }
        assert_ne!(position(&app), first, "{item}: 次のスライドへ進む");
        app.cx.simulate_keystrokes("left escape");
        app.settle();
        assert!(app.read(|v| v.show.is_none()), "{item}");
    }
}

#[test]
fn palette_runs_a_command_while_text_is_being_edited() {
    let mut app = App::new("palette");
    let p = app.inside(1, 0.8, 0.8);
    app.double_click(p);
    app.keys("end secondary-k");
    let before = app.shapes();
    app.typ("四角");
    app.keys("enter");
    assert_eq!(app.shapes(), before + 1);
}

#[test]
fn palette_bold_applies_to_the_selected_characters_only() {
    let mut app = App::new("palette-bold");
    let p = app.inside(1, 0.8, 0.8);
    app.double_click(p);
    app.keys("end shift-left secondary-k");
    app.typ("太字");
    app.keys("enter");
    let bold: Vec<bool> = app.runs().iter().map(|r| r.props.bold).collect();
    assert!(bold.contains(&true) && bold.contains(&false), "{bold:?}");
}

/// ⌘K の行き先は、選んでいる間だけそのスライドを見せ、Esc で戻る。Enter で決まる（UX-04）。
#[test]
fn palette_previews_a_slide_and_escape_returns() {
    let mut app = App::new("quick");
    assert!(app.doc(|d| d.slides.len() > 1), "見本は2枚以上");
    let current = |app: &App| app.doc(|d| d.current);
    app.keys("secondary-k");
    app.typ("2枚目");
    assert_eq!(current(&app), 1);
    app.keys("escape");
    assert_eq!(current(&app), 0);
    app.keys("secondary-k");
    app.typ("2枚目");
    app.keys("enter");
    assert_eq!(current(&app), 1);
    assert!(!app.doc(|d| d.history.can_undo()));
}

#[test]
fn start_screen_opens_a_recent_file() {
    let path = copy("start");
    let mut win = window(None);
    let recent = path.clone();
    win.update(|v, _, cx| {
        v.recent = vec![recent];
        cx.notify();
    });
    assert!(win.shown("open") && win.shown("new"));
    win.press("recent-0");
    let opened = win.read(|v| match &v.phase {
        Phase::Ready(d) => Some(d.path.clone()),
        _ => None,
    });
    assert_eq!(opened, Some(path));
}

#[test]
fn reload_asks_before_throwing_edits_away() {
    let mut app = App::new("reload");
    let before = app.rect(1);
    let from = app.inside(1, 0.5, 0.5);
    app.drag(from, from + point(px(40.), px(0.)));
    let edited = app.rect(1);
    assert_ne!(edited, before);
    app.update(|v, w, cx| v.reload(w, cx));
    app.press("dlg-cancel");
    assert_eq!(app.rect(1), edited);
    app.update(|v, w, cx| v.reload(w, cx));
    app.keys("escape");
    assert!(!app.read(|v| v.reload_ask));
    app.update(|v, w, cx| v.reload(w, cx));
    app.press("dlg-discard");
    assert_eq!(app.rect(1), before);
}

#[test]
fn zoomed_paper_stays_centered_while_it_fits() {
    let mut app = App::new("zoom");
    // 横に長い窓: 高さで決まるので、110% でも紙は欄の幅より狭い。
    app.cx.simulate_resize(size(px(1800.), px(700.)));
    app.settle();
    let middle = |app: &mut App| {
        let (w, _) = app.doc(|d| d.size());
        let (left, right) = (app.at(0, 0), app.at(w, 0));
        (
            f32::from(left.x + right.x) / 2.,
            f32::from(right.x - left.x),
        )
    };
    let (center, width) = middle(&mut app);
    app.update(|v, _, cx| {
        v.zoom = 1.1;
        cx.notify();
    });
    let (zoomed_center, zoomed_width) = middle(&mut app);
    assert!(
        (zoomed_width - width * 1.1).abs() < 1.0,
        "{width} {zoomed_width}"
    );
    assert!(
        (zoomed_center - center).abs() < 1.0,
        "{center} {zoomed_center}"
    );
    let before = app.rect(1);
    let from = app.inside(1, 0.5, 0.5);
    app.drag(from, from + point(px(zoomed_width / 10.), px(0.)));
    let (w, _) = app.doc(|d| d.size());
    let moved = app.rect(1).x.0 - before.x.0;
    assert!((moved - w / 10).abs() < w / 100, "{moved}");
}

#[test]
fn find_and_replace_bar_does_not_move_the_paper() {
    let mut app = App::new("find");
    app.cx.simulate_resize(size(px(1280.), px(800.)));
    app.settle();
    let paper = app.at(0, 0);
    app.keys("secondary-f");
    assert!(app.shown("find-close"));
    assert_eq!(app.at(0, 0), paper);
    app.press("find-show-replace");
    assert_eq!(app.at(0, 0), paper);
    for id in ["find-with", "replace-all", "find-close"] {
        let b = app.find(id).expect(id);
        assert!(b.right() <= px(1280.), "{id} {b:?}");
    }
    app.press("find-close");
    assert_eq!(app.at(0, 0), paper);
}

/// 起動画面の「新しく作る」は保存先を聞かずに開く。
fn new_document() -> Win<Viewer> {
    let mut win = window(None);
    win.press("new");
    win.cx.run_until_parked();
    win.settle();
    win
}

fn draft_of(win: &Win<Viewer>) -> PathBuf {
    win.read(|v| match &v.phase {
        Phase::Ready(d) if d.draft.is_some() => d.path.clone(),
        _ => panic!("保存していない資料が開いていない"),
    })
}

#[test]
fn an_untouched_new_document_closes_without_a_trace() {
    let mut win = new_document();
    let draft = draft_of(&win);
    assert!(draft.exists());
    assert!(win.cx.simulate_close(), "何も足していなければ聞かない");
    assert!(!draft.exists());
}

#[test]
fn a_new_document_asks_where_to_save_only_when_saving() {
    let mut win = new_document();
    let draft = draft_of(&win);
    win.update(|v, _, cx| v.insert(ppew_slides::insert::Insert::Text, cx));
    win.typ("draft");
    assert!(!win.cx.simulate_close(), "保存していないので聞く");
    win.settle();
    let to = root().join("saved-new.pptx");
    let chosen = to.clone();
    win.press("dlg-ok");
    win.cx.simulate_new_path_selection(move |_| Some(chosen));
    win.cx.run_until_parked();
    assert!(to.exists());
    assert!(!draft.exists(), "保存したら控えは消す");
    assert!(win.cx.windows().is_empty());
}

#[test]
fn an_unsaved_new_document_comes_back_after_a_crash() {
    let mut win = new_document();
    let draft = draft_of(&win);
    win.update(|v, _, cx| v.insert(ppew_slides::insert::Insert::Text, cx));
    win.typ("draft");
    // 開いている間は、ほかの窓に出さない。
    let listed = |p: &Path| ppew_slides::autosave::drafts().iter().any(|(d, _)| d == p);
    assert!(!listed(&draft));
    win.update(|v, _, _| v.save_blocking().unwrap());
    drop(win); // 落ちた
    assert!(listed(&draft));
    assert_eq!(load(&draft).slides.len(), 1);
}

fn chart_flags(path: &Path) -> (bool, bool) {
    let pres = load(path);
    let chart = pres.slides[0]
        .shapes
        .iter()
        .find_map(|s| match &s.kind {
            ShapeKind::Chart(c) => c.chart.as_ref(),
            _ => None,
        })
        .unwrap();
    (chart.show_legend, !chart.hide_gridlines)
}

/// 凡例・目盛線の切り替え: 新しいグラフも、開き直した元からあるグラフも保存に残り、元に戻せる。
#[test]
fn chart_legend_and_gridlines_toggle_and_survive_reopening() {
    let mut app = App::new("chart-options");
    app.press("tb-insert");
    app.press("in-chart-0");
    app.keys("secondary-s");
    assert_eq!(chart_flags(&app.path), (true, true));
    let path = app.path.clone();
    drop(app);
    let mut win = window(Some(path.clone()));
    win.update(|_, w, _| w.refresh());
    let mut app = App { win, path };
    let index = app.shapes() - 1;
    app.update(|v, _, cx| {
        v.set_chart_options(index, false, false, cx);
    });
    app.keys("secondary-s");
    assert_eq!(chart_flags(&app.path), (false, false));
    app.keys("secondary-z");
    app.keys("secondary-s");
    assert_eq!(chart_flags(&app.path), (true, true));
    // 右パネルのボタンから。
    app.update(|v, _, cx| v.show_tab(ppew_slides::ui::layout::SideTab::Format, cx));
    app.update(|v, _, cx| match &mut v.phase {
        Phase::Ready(d) => {
            d.selection.shapes = vec![index];
            cx.notify();
        }
        _ => panic!("資料が開いていない"),
    });
    app.press("chart-legend-0");
    app.press("chart-grid-lines-0");
    app.keys("secondary-s");
    assert_eq!(chart_flags(&app.path), (false, false));
}

#[test]
fn transition_to_all_slides_undoes_at_once() {
    let mut app = App::new("transition-all");
    let kinds = |app: &App| {
        app.doc(|d| {
            let s = d.presentation.slides.iter();
            s.map(|s| s.transition.clone()).collect::<Vec<_>>()
        })
    };
    app.update(|v, _, cx| {
        v.set_transition(ppew_slides::inspector::TransitionChoice::Wipe, cx);
    });
    let before = kinds(&app);
    assert!(before.len() > 1);
    app.update(|v, _, cx| v.transition_to_all(cx));
    let after = kinds(&app);
    assert!(after.iter().all(|t| *t == before[0]));
    app.keys("secondary-s");
    let saved = load(&app.path);
    assert!(saved.slides.iter().all(|s| s.transition == before[0]));
    app.keys("secondary-z");
    assert_eq!(kinds(&app), before);
}

/// 画面の操作で足したコメントが、保存して開き直しても残る。
#[test]
fn comment_added_on_screen_survives_reopening() {
    let mut app = App::new("comment");
    let before = load(&app.path).slides[0].comments.len();
    app.update(|v, window, cx| {
        v.run_command(
            ppew_slides::command_palette::Command::AddComment,
            window,
            cx,
        )
    });
    app.settle();
    app.typ("check");
    app.keys("enter");
    // 作者名が未設定なら聞かれる。
    if app.read(|v| v.line.is_some()) {
        app.typ("tester");
        app.keys("enter");
    }
    assert_eq!(
        app.doc(|d| d.presentation.slides[0].comments.len()),
        before + 1
    );
    app.keys("secondary-s");
    assert_eq!(app.read(|v| v.notice.clone().filter(|n| n.1)), None);
    let saved = load(&app.path);
    assert_eq!(saved.slides[0].comments.len(), before + 1);
}

#[test]
fn menu_keys_close_the_window_after_saving() {
    let mut app = App::edited("menu-keys");
    app.cx.update(|w, cx| {
        super::set_app_menus(cx);
        w.activate_window();
    });
    let key = if cfg!(target_os = "macos") {
        "cmd-w"
    } else {
        "ctrl-w"
    };
    app.cx.simulate_keystrokes(key);
    assert!(app.win.cx.cx.windows().is_empty());
}

/// UX-03（D-167）: コピーした表の数字をつないで貼り、表が変わったら比べて、押した時だけ直す。
#[test]
fn a_linked_number_is_pasted_checked_and_updated() {
    use ppew_slides::command_palette::Command;

    let mut app = App::new("linked");
    let table = app.path.with_file_name("linked-table.csv");
    std::fs::write(&table, "1234\n").unwrap();
    let (book, _) = ppew_sml::open_csv_bytes(b"1234\n", &Default::default()).unwrap();
    let sheet = book.sheet_names()[0].clone();
    let copied = ppew_core::links::Copied {
        path: std::fs::canonicalize(&table).unwrap().display().to_string(),
        sheet,
        cell: "A1".into(),
        value: "1234".into(),
    };
    let p = app.inside(1, 0.8, 0.8);
    app.double_click(p);
    app.update(|v, w, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string_with_metadata(
            copied.value.clone(),
            copied.encode(),
        ));
        v.run_command(Command::PasteLinked, w, cx);
    });
    assert!(app.text().contains("1234"), "数字が入る");
    assert_eq!(app.doc(|d| d.links.len()), 1);
    app.update(|v, _, _| v.save_blocking().unwrap());
    let pkg = ppew_core::package::open_package(&app.path, &Default::default()).unwrap();
    assert_eq!(ppew_ooxml::load_links(&pkg).len(), 1);

    std::fs::write(&table, "5678\n").unwrap();
    app.update(|v, w, cx| v.run_command(Command::CheckLinks, w, cx));
    app.settle();
    assert_eq!(app.doc(|d| d.stale.clone().unwrap().len()), 1);
    assert!(app.text().contains("1234"), "比べただけでは書き換えない");
    app.update(|v, _, cx| v.update_links(None, cx));
    assert!(app.text().contains("5678"));
    assert!(app.doc(|d| d.stale.as_ref().unwrap().is_empty()));
}

/// 「全部この版に戻す」の直前の控えには、まだ書いていないつながった数字も入る。
#[test]
fn the_backup_before_restoring_keeps_linked_numbers() {
    use ppew_slides::command_palette::Command;

    let mut app = App::new("linked-restore");
    let copied = ppew_core::links::Copied {
        // Mac の一時フォルダは symlink。貼る側は資料を正規の場所にしてから比べる。
        path: std::fs::canonicalize(app.path.parent().unwrap())
            .unwrap()
            .join("t.csv")
            .display()
            .to_string(),
        sheet: "s".into(),
        cell: "A1".into(),
        value: "1234".into(),
    };
    let p = app.inside(1, 0.8, 0.8);
    app.double_click(p);
    app.update(|v, w, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string_with_metadata(
            copied.value.clone(),
            copied.encode(),
        ));
        v.run_command(Command::PasteLinked, w, cx);
    });
    assert_eq!(app.doc(|d| d.links.len()), 1);
    app.update(|v, w, cx| v.open_versions(w, cx));
    app.settle();
    app.update(|v, w, cx| v.pick_version(0, w, cx));
    app.settle();
    app.update(|v, w, cx| v.restore_all(w, cx));
    app.settle();
    let dir = ppew_slides::autosave::backup_dir().unwrap();
    // 戻した後には開き直しの控え（リンク無し）も増えるので、全部の控えから探す。
    let kept = ppew_ui::files::versions_of(&dir, &app.path).unwrap();
    assert!(kept.iter().any(|(path, _)| {
        ppew_ui::files::unpack(path).unwrap();
        let pkg = ppew_core::package::open_package(path, &Default::default()).unwrap();
        ppew_ooxml::load_links(&pkg).len() == 1
    }));
}

/// 外で消された資料は、編集していなくても聞かずに閉じない。
#[test]
fn closing_a_deleted_file_asks_even_without_edits() {
    let mut app = App::new("close-gone");
    std::fs::remove_file(&app.path).unwrap();
    assert!(!app.cx.simulate_close(), "聞かずに閉じない");
    app.settle();
    assert_eq!(
        app.read(|v| v.close_ask.clone()),
        Some(Some(ppew_ui::files::MSG_MISSING.to_string()))
    );
}

/// 外で消された資料は、聞けない終了（Dock の「終了」）なら退避する。
#[test]
fn quitting_after_the_file_was_deleted_keeps_a_recovery_copy() {
    let app = App::new("quit-gone");
    std::fs::remove_file(&app.path).unwrap();
    app.win.cx.cx.update(|cx| cx.shutdown());
    let dir = ppew_slides::autosave::backup_dir()
        .unwrap()
        .with_file_name("recovered");
    assert!(
        std::fs::read_dir(dir).expect("退避先が無い").any(|e| e
            .unwrap()
            .path()
            .to_string_lossy()
            .contains("quit-gone"))
    );
}

/// 図形は ⌘C・⌘V・⌘D・Delete で写して消せて、保存にも出る。文字は編集中に切り取って貼れる。
#[test]
fn shapes_and_text_can_be_copied_pasted_and_deleted() {
    let mut app = App::new("clipboard");
    let shapes = |app: &App| app.doc(|d| d.slide().unwrap().shapes.len());
    let before = shapes(&app);
    app.update(|v, _, cx| v.insert(ppew_slides::insert::Insert::Text, cx));
    app.typ("abc");
    let cmd = |k: &str| {
        if cfg!(target_os = "macos") {
            format!("cmd-{k}")
        } else {
            format!("ctrl-{k}")
        }
    };
    app.keys(&format!(
        "{} {} {} {}",
        cmd("a"),
        cmd("x"),
        cmd("v"),
        cmd("v")
    ));
    let typed = |app: &App| {
        app.doc(|d| {
            let target = TextTarget {
                shape: ShapeAddr::top(0, d.slide().unwrap().shapes.len() - 1),
                cell: None,
            };
            let body = text_body(&d.presentation, &target).unwrap();
            let runs = body.paragraphs.iter().flat_map(|p| &p.runs);
            runs.map(|r| r.text.as_str()).collect::<String>()
        })
    };
    assert_eq!(typed(&app), "abcabc");
    app.keys(&format!("escape {} {}", cmd("c"), cmd("v")));
    assert_eq!(shapes(&app), before + 2);
    app.keys(&cmd("d"));
    assert_eq!(shapes(&app), before + 3);
    let at = |app: &App, i: usize| app.doc(|d| d.slide().unwrap().shapes[i].transform.rect);
    assert_ne!(at(&app, before), at(&app, before + 1), "重ねて貼らない");
    app.update(|v, _, _| v.save_blocking().unwrap());
    app.keys("delete");
    assert_eq!(shapes(&app), before + 2);
    app.keys(&cmd("z"));
    assert_eq!(shapes(&app), before + 3);
    let pkg = ppew_core::package::open_package(&app.path, &Default::default()).unwrap();
    let saved = ppew_ooxml::load_presentation(&pkg).unwrap();
    assert_eq!(saved.slides[0].shapes.len(), before + 3);
    // 編集していなければ、⌘A はこのスライドの図形をすべて選ぶ
    app.keys(&format!("escape {}", cmd("a")));
    let own = app.doc(|d| {
        let s = d.slide().unwrap();
        s.shapes.iter().filter(|s| !s.inherited).count()
    });
    assert_eq!(app.doc(|d| d.selection.shapes.len()), own);
}

/// 一覧の ⌘C・⌘X はスライドを写し、前にコピーした図形が代わりに貼られない（208）。
#[test]
fn slides_can_be_copied_cut_and_pasted() {
    let mut app = App::new("slide-clipboard");
    let slides = |app: &App| app.doc(|d| d.presentation.slides.len());
    let shapes = |app: &App, i: usize| app.doc(|d| d.presentation.slides[i].shapes.len());
    let (before, first) = (slides(&app), shapes(&app, 0));
    let cmd = |k: &str| {
        if cfg!(target_os = "macos") {
            format!("cmd-{k}")
        } else {
            format!("ctrl-{k}")
        }
    };
    app.update(|v, _, cx| v.insert(ppew_slides::insert::Insert::Text, cx));
    app.typ("abc");
    app.keys(&format!("escape {} escape", cmd("c")));
    // 一覧の開け閉めは設定に残り、ほかのテストが閉じていることがある。
    app.update(|v, _, cx| {
        v.panels.list = true;
        cx.notify();
    });
    app.press("slide-row-0");
    app.keys(&format!("{} {}", cmd("c"), cmd("v")));
    assert_eq!(slides(&app), before + 1);
    assert_eq!(shapes(&app, 0), first + 1, "図形は貼られない");
    assert_eq!(shapes(&app, 1), first + 1);
    app.keys(&cmd("x"));
    assert_eq!(slides(&app), before);
    app.keys(&cmd("v"));
    assert_eq!(slides(&app), before + 1);
    app.update(|v, _, _| v.save_blocking().unwrap());
    let pkg = ppew_core::package::open_package(&app.path, &Default::default()).unwrap();
    let saved = ppew_ooxml::load_presentation(&pkg).unwrap();
    assert_eq!(saved.slides.len(), before + 1);
    // 切り取った後は次のスライドを見ているので、その後ろに入る
    assert_eq!(saved.slides[2].shapes.len(), first + 1);
}

/// よそで写したタブ区切りの文字は表になる（42）。
#[test]
fn pasted_tab_separated_text_becomes_a_table() {
    let mut app = App::new("paste-tsv");
    app.update(|_, _, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("a\tb\r\nc\t\r\n".into()))
    });
    app.keys(if cfg!(target_os = "macos") {
        "cmd-v"
    } else {
        "ctrl-v"
    });
    let cells = app.doc(|d| {
        let ShapeKind::Table(t) = &d.slide().unwrap().shapes.last().unwrap().kind else {
            panic!("表ではない");
        };
        t.rows
            .iter()
            .flat_map(|r| &r.cells)
            .map(|c| {
                let runs = c.text.paragraphs.iter().flat_map(|p| &p.runs);
                runs.map(|r| r.text.clone()).collect::<String>()
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(cells, ["a", "b", "c", ""]);
}

/// 表のマスを複数選んでも文字の書式が効く（60）。
#[test]
fn text_format_applies_to_the_selected_cells() {
    let mut app = App::new("cells-bold");
    app.update(|v, _, cx| v.insert(ppew_slides::insert::Insert::Table { rows: 2, cols: 2 }, cx));
    app.typ("a");
    app.keys("tab");
    app.typ("b");
    app.keys("escape");
    app.update(|v, _, _| {
        let Phase::Ready(doc) = &mut v.phase else {
            panic!("開いていない");
        };
        let i = doc.selection.shapes[0];
        let range = ppew_core::edit::CellRange {
            first: (0, 0),
            last: (0, 1),
        };
        doc.cells = Some((i, range));
    });
    app.keys(if cfg!(target_os = "macos") {
        "cmd-b"
    } else {
        "ctrl-b"
    });
    let bold = app.doc(|d| {
        let ShapeKind::Table(t) = &d.slide().unwrap().shapes.last().unwrap().kind else {
            panic!("表ではない");
        };
        t.rows[0]
            .cells
            .iter()
            .map(|c| c.text.paragraphs[0].runs[0].props.bold)
            .collect::<Vec<_>>()
    });
    assert_eq!(bold, [true, true]);
}

/// 図形を複数選んでも塗りをまとめて変えられる（61）。
#[test]
fn fill_applies_to_every_selected_shape() {
    let mut app = App::new("multi-fill");
    app.update(|v, _, cx| {
        for _ in 0..2 {
            v.insert(
                ppew_slides::insert::Insert::Shape(ppew_slides::insert::ShapePreset::Ellipse),
                cx,
            );
            v.exit_text(cx);
        }
        let Phase::Ready(doc) = &mut v.phase else {
            panic!("開いていない");
        };
        let n = doc.slide().unwrap().shapes.len();
        doc.selection.shapes = vec![n - 2, n - 1];
        v.set_fill(Some(3), cx);
    });
    let fills = app.doc(|d| {
        let shapes = &d.slide().unwrap().shapes;
        shapes[shapes.len() - 2..]
            .iter()
            .map(|s| match &s.kind {
                ShapeKind::Geometry(g) => ppew_slides::inspector::solid(g.fill.as_ref()),
                _ => None,
            })
            .collect::<Vec<_>>()
    });
    let red = Some(ppew_slides::inspector::COLORS[3].1);
    assert_eq!(fills, [red, red]);
}

/// 一覧で複数選ぶと、背景と画面切り替えは全部に付く（206）。
#[test]
fn background_and_transition_apply_to_the_marked_slides() {
    let mut app = App::new("marked-bg");
    app.update(|v, _, cx| {
        v.add_slide(None, cx);
        let Phase::Ready(doc) = &mut v.phase else {
            panic!("開いていない");
        };
        doc.marked = vec![0, 1];
        v.set_background(Some(3), cx);
        v.set_transition(ppew_slides::inspector::TransitionChoice::Fade, cx);
    });
    let got = app.doc(|d| {
        d.presentation.slides[..2]
            .iter()
            .map(|s| (s.background.is_some(), s.transition.is_some()))
            .collect::<Vec<_>>()
    });
    assert_eq!(got, [(true, true), (true, true)]);
}

/// 表は足したら左上のセルからすぐ打て、Tab / Shift+Tab で隣のセルへ移る。
#[test]
fn tab_moves_between_table_cells() {
    let mut app = App::new("tab-cells");
    app.update(|v, _, cx| v.insert(ppew_slides::insert::Insert::Table { rows: 2, cols: 2 }, cx));
    app.typ("a");
    app.keys("tab");
    app.typ("b");
    app.keys("tab");
    app.typ("c");
    app.keys("shift-tab");
    app.typ("B");
    let cells = app.doc(|d| {
        let shape = d.slide().unwrap().shapes.last().unwrap();
        let ShapeKind::Table(t) = &shape.kind else {
            panic!("表ではない");
        };
        let text = |c: &ppew_core::model::TableCell| {
            let runs = c.text.paragraphs.iter().flat_map(|p| &p.runs);
            runs.map(|r| r.text.clone()).collect::<String>()
        };
        t.rows
            .iter()
            .flat_map(|r| r.cells.iter().map(text))
            .collect::<Vec<_>>()
    });
    assert_eq!(cells, ["a", "B", "c", ""]);
    // 右下のセルの Tab は行を足して左端へ。
    app.keys("tab tab tab");
    app.typ("d");
    let rows = app.doc(|d| {
        let ShapeKind::Table(t) = &d.slide().unwrap().shapes.last().unwrap().kind else {
            panic!("表ではない");
        };
        let first = |r: &ppew_core::model::TableRow| {
            let runs = r.cells[0].text.paragraphs.iter().flat_map(|p| &p.runs);
            runs.map(|r| r.text.clone()).collect::<String>()
        };
        t.rows.iter().map(first).collect::<Vec<_>>()
    });
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[2], "d");
}

/// 表を1回押したマスが行・列の削除の対象。Shift+クリックで範囲。1マスだけなら Delete は表ごと消す。
#[test]
fn a_single_press_picks_the_table_cell() {
    let mut app = App::new("cell-press");
    app.update(|v, _, cx| v.insert(ppew_slides::insert::Insert::Table { rows: 4, cols: 4 }, cx));
    for (i, s) in ["a", "b", "c", "d"].into_iter().enumerate() {
        if i > 0 {
            app.keys("tab tab tab tab");
        }
        app.typ(s);
    }
    app.keys("escape escape");
    let table = app.shapes() - 1;
    let column = |app: &App| {
        app.doc(|d| {
            let ShapeKind::Table(t) = &d.slide().unwrap().shapes[table].kind else {
                panic!("表ではない");
            };
            let text = |r: &ppew_core::model::TableRow| {
                let runs = r.cells[0].text.paragraphs.iter().flat_map(|p| &p.runs);
                runs.map(|r| r.text.clone()).collect::<String>()
            };
            (
                t.rows.iter().map(text).collect::<String>(),
                t.column_widths.len(),
            )
        })
    };
    let second = app.inside(table, 0.1, 0.375);
    app.press_at(second);
    assert!(
        app.doc(|d| super::panel::table_range_rect(d).is_some()),
        "枠が出る"
    );
    app.update(|v, _, cx| v.table_action(TableAction::DeleteRows, cx));
    assert_eq!(column(&app), ("acd".into(), 4));
    // 押し直さず続けて削除: 同じ位置の次の行。末尾まで来たら最後の行に収まる。
    app.update(|v, _, cx| v.table_action(TableAction::DeleteRows, cx));
    assert_eq!(column(&app), ("ad".into(), 4));
    app.update(|v, _, cx| v.table_action(TableAction::DeleteRows, cx));
    assert_eq!(column(&app), ("a".into(), 4));
    assert!(
        app.doc(|d| super::panel::table_range_rect(d).is_some()),
        "枠が残る"
    );
    app.keys("secondary-z secondary-z");

    let second = app.inside(table, 0.375, 0.5);
    app.press_at(second);
    app.update(|v, _, cx| v.table_action(TableAction::DeleteColumns, cx));
    assert_eq!(column(&app), ("acd".into(), 3));

    let (first, last) = (app.inside(table, 0.1, 0.1), app.inside(table, 0.1, 0.5));
    app.press_at(first);
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    app.cx.simulate_mouse_down(last, MouseButton::Left, shift);
    app.cx.simulate_mouse_up(last, MouseButton::Left, shift);
    app.settle();
    app.update(|v, _, cx| v.table_action(TableAction::DeleteRows, cx));
    assert_eq!(column(&app), ("d".into(), 3));

    let shapes = app.shapes();
    let only = app.inside(table, 0.1, 0.5);
    app.press_at(only);
    app.keys("delete");
    assert_eq!(app.shapes(), shapes - 1);
}

/// 左端の列のマスを編集している間に列を続けて消しても、右端の列に飛ばない。行の挿入も同じ。
#[test]
fn repeated_table_actions_from_text_editing_stay_on_the_cell() {
    let mut app = App::new("cell-edit-repeat");
    app.update(|v, _, cx| v.insert(ppew_slides::insert::Insert::Table { rows: 3, cols: 4 }, cx));
    for (i, s) in ["a", "b", "c", "d"].into_iter().enumerate() {
        if i > 0 {
            app.keys("tab");
        }
        app.typ(s);
    }
    app.keys("escape escape");
    let table = app.shapes() - 1;
    let rows = |app: &App| {
        app.doc(|d| {
            let ShapeKind::Table(t) = &d.slide().unwrap().shapes[table].kind else {
                panic!("表ではない");
            };
            let text = |r: &ppew_core::model::TableRow| {
                let cells = r.cells.iter().flat_map(|c| &c.text.paragraphs);
                cells
                    .flat_map(|p| &p.runs)
                    .map(|r| r.text.clone())
                    .collect::<String>()
            };
            t.rows.iter().map(text).collect::<Vec<_>>()
        })
    };
    let first = app.inside(table, 0.1, 0.15);
    app.double_click(first);
    assert!(app.doc(|d| d.text.is_some()), "文字の編集に入る");
    for want in ["bcd", "cd"] {
        app.update(|v, _, cx| v.table_action(TableAction::DeleteColumns, cx));
        assert_eq!(rows(&app)[0], want);
    }
    app.keys("secondary-z secondary-z");
    let first = app.inside(table, 0.1, 0.15);
    app.double_click(first);
    for n in [4, 5] {
        app.update(|v, _, cx| v.table_action(TableAction::InsertRowBelow, cx));
        let rows = rows(&app);
        assert_eq!((rows.len(), rows[0].as_str()), (n, "abcd"));
        assert_eq!(rows[1], "", "{rows:?}");
    }
}

/// 画像や表を写して文字の中に貼っても、名前（Picture 1 など）は本文に入らない。
#[test]
fn pasting_shapes_into_text_never_types_their_names() {
    let mut app = App::new("paste-names");
    app.update(|v, _, cx| v.insert(ppew_slides::insert::Insert::Table { rows: 2, cols: 2 }, cx));
    app.typ("a");
    app.keys("tab");
    app.typ("b");
    app.keys("escape escape");
    let table = app.shapes() - 1;
    let (first, last) = (app.inside(table, 0.25, 0.25), app.inside(table, 0.75, 0.25));
    app.press_at(first);
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    app.cx.simulate_mouse_down(last, MouseButton::Left, shift);
    app.cx.simulate_mouse_up(last, MouseButton::Left, shift);
    app.settle();
    app.keys("secondary-c");
    let clip = |app: &mut App| app.cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(clip(&mut app).as_deref(), Some("a\tb"));

    // 文字の無い図形は、編集中に貼ると図形のまま増える。
    app.keys("escape escape escape");
    let image = app.shapes();
    app.update(|v, _, cx| {
        let img = ppew_slides::insert::check_image(PNG.to_vec()).unwrap();
        v.insert(ppew_slides::insert::Insert::Image(img), cx)
    });
    app.update(|v, _, _| {
        let Phase::Ready(d) = &mut v.phase else {
            panic!("資料が開いていない");
        };
        d.text = None;
        d.cells = None;
        d.selection.shapes = vec![image];
    });
    app.keys("secondary-c");
    assert_eq!(clip(&mut app), None);
    app.keys("escape");
    let p = app.inside(1, 0.95, 0.95);
    app.double_click(p);
    let before = (app.text(), app.shapes());
    app.keys("secondary-v");
    assert_eq!(app.shapes(), before.1 + 1);
    app.keys("secondary-z");
    let p = app.inside(1, 0.95, 0.95);
    app.double_click(p);
    assert_eq!(app.text(), before.0);
}

/// 読み取り専用のファイルは ⌘S でも上書きしない（開いた後に印が付いても）。
#[test]
fn save_key_refuses_a_read_only_file() {
    let mut app = App::edited("locked");
    let mut perm = std::fs::metadata(&app.path).unwrap().permissions();
    perm.set_readonly(true);
    std::fs::set_permissions(&app.path, perm).unwrap();
    let before = (
        std::fs::read(&app.path).unwrap(),
        std::fs::metadata(&app.path).unwrap().modified().unwrap(),
    );
    app.keys("secondary-s");
    app.settle();
    let after = (
        std::fs::read(&app.path).unwrap(),
        std::fs::metadata(&app.path).unwrap().modified().unwrap(),
    );
    assert!(before == after);
    assert_eq!(
        app.read(|v| v.notice.as_ref().map(|n| n.0.to_string())),
        Some(ppew_slides::autosave::MSG_READONLY.to_string())
    );
    app.update(|v, _, _| assert!(v.save_blocking().is_err()));
}

/// スライド一覧で選んだ後の Delete はそのスライドを消す。中央を押した後は消さない。
#[test]
fn delete_on_the_slide_list_removes_the_slide() {
    let mut app = App::new("list-delete");
    let count = |app: &App| app.doc(|d| d.presentation.slides.len());
    let before = count(&app);
    let center = app.inside(0, 0.5, 0.5);
    app.update(|v, _, cx| v.add_slide(None, cx));
    app.press("slide-row-0");
    app.keys("delete");
    assert_eq!(count(&app), before);
    app.keys("backspace");
    assert_eq!(count(&app), before - 1, "続けて消せる");
    app.press_at(center);
    app.keys("escape delete");
    assert_eq!(count(&app), before - 1);
}

/// 新しい資料: 最初の1枚は表紙の枠、足したスライドはタイトルと本文の枠を持ち、保存して開き直せる。
#[test]
fn a_new_deck_adds_title_and_body_slides() {
    let path = root().join("new-layouts.pptx");
    ppew_ooxml::save_presentation_new(
        &ppew_slides::slide_ops::blank_deck(),
        &path,
        ppew_ui::files::Existing::Own,
    )
    .unwrap();
    let mut win = window(Some(path.clone()));
    win.update(|v, _, cx| v.add_slide(None, cx));
    win.update(|v, _, cx| v.add_slide(None, cx));
    win.update(|v, _, _| v.save_blocking().unwrap());
    let saved = load(&path);
    let names: Vec<&str> = saved.layouts.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Blank", "タイトル スライド", "タイトルと本文"]);
    let kinds: Vec<Vec<&str>> = saved
        .slides
        .iter()
        .map(|s| {
            let ph = s.shapes.iter().filter_map(|s| s.placeholder.as_ref());
            ph.map(|p| p.kind.as_str()).collect()
        })
        .collect();
    assert_eq!(
        kinds,
        [
            vec!["ctrTitle", "subTitle"],
            vec!["title", "obj"],
            vec!["title", "obj"]
        ]
    );
    let title = &saved.slides[1].shapes[0];
    assert_eq!(title.transform.rect.x.0, 838_200);
    let ShapeKind::Geometry(g) = &title.kind else {
        panic!("図形ではない");
    };
    assert!(g.text.is_some());
}

/// テキストボックスは行が増えたら下へ伸び、元に戻すと文字と一緒に戻る。
#[test]
fn a_text_box_grows_with_its_lines() {
    let mut app = App::new("grow");
    app.update(|v, _, cx| v.insert(ppew_slides::insert::Insert::Text, cx));
    let height = |app: &App| {
        app.doc(|d| {
            d.slide()
                .unwrap()
                .shapes
                .last()
                .unwrap()
                .transform
                .rect
                .height
                .0
        })
    };
    let before = height(&app);
    app.typ("a");
    assert_eq!(height(&app), before, "収まる間はそのまま");
    app.keys("enter enter enter enter enter");
    assert!(height(&app) > before);
    let cmd = if cfg!(target_os = "macos") {
        "cmd-z"
    } else {
        "ctrl-z"
    };
    app.keys(&format!("{cmd} {cmd} {cmd} {cmd} {cmd}"));
    assert_eq!(height(&app), before);
}

/// 表のセルに枠より長い文字を打つと行が伸び、表の枠も同じだけ伸びる。
#[test]
fn a_table_row_grows_with_its_text() {
    let mut app = App::new("grow-row");
    app.update(|v, _, cx| v.insert(ppew_slides::insert::Insert::Table { rows: 2, cols: 2 }, cx));
    let heights = |app: &App| {
        app.doc(|d| {
            let s = d.slide().unwrap().shapes.last().unwrap();
            let ppew_core::model::ShapeKind::Table(t) = &s.kind else {
                panic!("表ではない");
            };
            let rows: i64 = t.rows.iter().map(|r| r.height.0).sum();
            (t.rows[0].height.0, rows, s.transform.rect.height.0)
        })
    };
    let before = heights(&app);
    app.typ("a");
    assert_eq!(heights(&app), before, "収まる間はそのまま");
    app.keys("enter enter enter");
    let after = heights(&app);
    assert!(after.0 > before.0);
    assert_eq!(after.2 - before.2, after.1 - before.1);
}

/// グラフの値は Enter で下、Tab で隣へ続けて打てる。
#[test]
fn chart_values_are_typed_one_after_another() {
    let mut app = App::new("chart-step");
    app.update(|v, _, cx| {
        v.insert(
            ppew_slides::insert::Insert::Chart(ppew_slides::insert::ChartPreset::Bar),
            cx,
        )
    });
    app.update(|v, _, cx| v.edit_chart(cx));
    app.typ("11");
    app.keys("enter");
    app.typ("22");
    app.keys("tab");
    app.typ("33");
    app.keys("enter");
    let values = app.doc(|d| {
        let ShapeKind::Chart(c) = &d.slide().unwrap().shapes.last().unwrap().kind else {
            panic!("グラフではない");
        };
        c.chart
            .iter()
            .flat_map(|c| &c.series)
            .map(|s| s.values.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(values[0][0], Some(11.0));
    assert_eq!(values[0][1], Some(22.0));
    assert_eq!(values[1][1], Some(33.0));
}

/// Ctrl+M は文字の編集中でも次に新しいスライドを足す。
#[test]
fn secondary_m_adds_a_slide() {
    let mut app = App::new("new-slide-key");
    app.update(|v, _, cx| v.insert(ppew_slides::insert::Insert::Text, cx));
    app.typ("a");
    let before = app.doc(|d| d.slides.len());
    app.keys("ctrl-m");
    assert_eq!(app.doc(|d| d.slides.len()), before + 1);
    assert!(app.doc(|d| d.text.is_none() && d.current == 1));
}

/// 大きさだけ読める PNG（描画はしない）。
fn png_header(w: u32, h: u32) -> Vec<u8> {
    let mut d = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
    d.extend_from_slice(b"IHDR");
    d.extend_from_slice(&w.to_be_bytes());
    d.extend_from_slice(&h.to_be_bytes());
    d.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
    d
}

/// 画像はまとめて足せて、少しずつずらして置き、全部を選ぶ。読めないファイルは飛ばす。
#[test]
fn images_are_added_together() {
    let mut app = App::new("images");
    let dir = app.path.parent().unwrap().to_path_buf();
    let png = dir.join("a.png");
    std::fs::write(&png, png_header(40, 20)).unwrap();
    let bad = dir.join("b.txt");
    std::fs::write(&bad, b"x").unwrap();
    let before = app.doc(|d| d.slide().unwrap().shapes.len());
    app.update(|v, _, cx| v.add_images(vec![png.clone(), bad, png], None, cx));
    app.cx.run_until_parked();
    let (n, selected, a, b) = app.doc(|d| {
        let s = &d.slide().unwrap().shapes;
        let n = s.len();
        (
            n,
            d.selection.shapes.len(),
            s[n - 2].transform.rect,
            s[n - 1].transform.rect,
        )
    });
    assert_eq!(n, before + 2);
    assert_eq!(selected, 2);
    assert!(b.x.0 > a.x.0 && b.y.0 > a.y.0);
}

/// 文字の枠を選んで打ち始めると末尾に入る（空白もページ送りにならない）。
#[test]
fn typing_on_a_selected_shape_starts_editing() {
    let mut app = App::new("type-on-shape");
    app.update(|v, _, cx| v.add_slide(None, cx));
    app.update(|v, _, cx| v.insert(ppew_slides::insert::Insert::Text, cx));
    app.typ("ab");
    app.keys("escape");
    assert!(app.doc(|d| d.text.is_none() && !d.selection.is_empty()));
    let slide = app.doc(|d| d.current);
    app.typ(" c");
    assert_eq!(app.doc(|d| d.current), slide);
    let text = app.doc(|d| {
        let index = d.selection.shapes[0];
        let target = TextTarget {
            shape: ShapeAddr::top(d.current, index),
            cell: None,
        };
        let body = text_body(&d.presentation, &target).unwrap();
        let runs = body.paragraphs.iter().flat_map(|p| &p.runs);
        runs.map(|r| r.text.as_str()).collect::<String>()
    });
    assert_eq!(text, "ab c");
}

/// F5 と ⌘Enter（Ctrl+Enter）で発表が始まる。
#[test]
fn f5_and_secondary_enter_start_the_show() {
    let secondary = if cfg!(target_os = "macos") {
        "cmd-enter"
    } else {
        "ctrl-enter"
    };
    for key in ["f5", secondary] {
        let mut app = App::new("show-key");
        // 発表は描き続けるので、描き終わりを待たない。
        app.cx.simulate_keystrokes(key);
        assert!(app.read(|v| v.show.is_some()), "{key}");
    }
}

impl App {
    fn right_click_at(&mut self, at: Point<Pixels>) {
        let none = Modifiers::default();
        self.cx.simulate_mouse_down(at, MouseButton::Right, none);
        self.cx.simulate_mouse_up(at, MouseButton::Right, none);
        self.settle();
    }

    /// 紙の左下の隅（何も無い所）。
    fn blank(&mut self) -> Point<Pixels> {
        let (w, h) = self.doc(|d| d.size());
        self.at(w / 100, h - h / 100)
    }
}

#[test]
fn right_click_changes_z_order_and_undo_keeps_selection() {
    let mut app = App::new("context-order");
    let ids = |app: &mut App| {
        app.doc(|d| {
            let shapes = &d.slide().unwrap().shapes;
            shapes.iter().map(|s| s.id).collect::<Vec<_>>()
        })
    };
    let selected = |app: &mut App| {
        app.doc(|d| {
            let shapes = &d.slide().unwrap().shapes;
            d.selection
                .shapes
                .iter()
                .map(|&i| shapes[i].id)
                .collect::<Vec<_>>()
        })
    };
    let before = ids(&mut app);
    let p = app.inside(1, 0.5, 0.5);
    app.right_click_at(p);
    let picked = selected(&mut app);
    let front = app.doc(|d| d.selection.shapes == [d.slide().unwrap().shapes.len() - 1]);
    app.press(if front {
        "最背面へ移動"
    } else {
        "最前面へ移動"
    });
    assert_ne!(ids(&mut app), before);
    assert_eq!(selected(&mut app), picked);
    app.cx.simulate_keystrokes("secondary-z");
    app.settle();
    assert_eq!(ids(&mut app), before);
    assert_eq!(selected(&mut app), picked);
}

#[test]
fn right_click_on_a_shape_and_on_blank_paper() {
    let mut app = App::new("context");
    let count = app.shapes();
    let p = app.inside(1, 0.5, 0.5);
    app.right_click_at(p);
    assert_eq!(app.menu(), Some(Menu::Context));
    assert_eq!(app.doc(|d| d.selection.shapes.clone()), [1]);
    app.press("コピー");
    assert_eq!(app.menu(), None);
    app.right_click_at(p);
    app.press("削除");
    assert_eq!(app.shapes(), count - 1);
    let blank = app.blank();
    app.right_click_at(blank);
    assert!(app.doc(|d| d.selection.is_empty()));
    app.press("貼り付け");
    assert_eq!(app.shapes(), count);
    let slides = app.parts().len();
    app.right_click_at(blank);
    app.press("スライドを追加");
    assert_eq!(app.parts().len(), slides + 1);
}

/// 右クリックのメニューは Esc で閉じ、その後のキーが効く（209）。
#[test]
fn escape_closes_the_context_menu() {
    let mut app = App::new("context-esc");
    let count = app.shapes();
    let p = app.inside(1, 0.5, 0.5);
    app.right_click_at(p);
    assert_eq!(app.menu(), Some(Menu::Context));
    app.keys("escape");
    assert_eq!(app.menu(), None);
    app.keys("delete");
    assert_eq!(app.shapes(), count - 1);
}

#[test]
fn right_click_while_editing_text() {
    let mut app = App::new("context-text");
    let p = app.inside(1, 0.8, 0.8);
    app.double_click(p);
    let old = app.text();
    app.right_click_at(p);
    assert_eq!(app.menu(), Some(Menu::Context));
    app.press("すべて選択");
    app.right_click_at(p);
    app.press("切り取り");
    assert_eq!(app.text(), "");
    app.right_click_at(p);
    app.press("貼り付け");
    assert_eq!(app.text(), old);
    assert!(app.doc(|d| d.text.is_some()), "編集は続く");
}

#[test]
fn double_click_on_blank_paper_makes_a_text_box() {
    let mut app = App::new("dbl-blank");
    let count = app.shapes();
    let blank = app.blank();
    // 何も打たずに抜けると残らない。
    app.double_click(blank);
    assert_eq!(app.shapes(), count + 1);
    assert!(app.doc(|d| d.text.is_some()));
    app.keys("escape");
    assert_eq!(app.shapes(), count);
    // 打たずにスライドを移っても残らない。
    app.double_click(blank);
    app.update(|v, _, cx| v.go(1, cx));
    app.update(|v, _, cx| v.go(0, cx));
    assert_eq!(app.shapes(), count);
    // 打てば、枠ごと1回で戻る。
    app.double_click(blank);
    app.typ("abc");
    app.keys("escape");
    assert_eq!(app.shapes(), count + 1);
    app.keys("secondary-z");
    assert_eq!(app.shapes(), count);
    // 閲覧モードでは何もしない。
    app.update(|v, _, cx| v.toggle_reader(cx));
    app.settle();
    let blank = app.blank();
    app.double_click(blank);
    app.right_click_at(blank);
    assert_eq!((app.shapes(), app.menu()), (count, None));
}

/// 回転したグループの中の図形はダブルクリックで直せて、選ぶのはグループ。元に戻せる。
#[test]
fn double_click_edits_text_inside_a_rotated_group() {
    let mut app = App::new("group-text");
    let index = app.shapes();
    app.update(|v, _, cx| {
        let Phase::Ready(d) = &mut v.phase else {
            panic!("資料が開いていない");
        };
        let mut child = d.presentation.slides[0].shapes[1].clone();
        child.id = 901;
        let r = child.transform.rect;
        let mut group = child.clone();
        group.id = 900;
        group.transform.rotation = 5_400_000;
        group.kind = ShapeKind::Group {
            child_rect: r,
            children: vec![child],
        };
        let at = ShapeAddr::top(0, d.presentation.slides[0].shapes.len());
        v.edit(
            vec![ppew_core::edit::Op::InsertShape {
                at,
                new: Box::new(group),
            }],
            cx,
        );
    });
    // 90度回した後の、回す前の枠の外（下側）の点。
    let r = app.rect(index);
    let (w, h) = (r.width.0, r.height.0);
    assert!(w > h);
    let p = app.at(r.x.0 + w / 2, r.y.0 + h / 2 + (w + h) / 4);
    app.double_click(p);
    let path = app.doc(|d| d.text.as_ref().map(|e| e.target.shape.path.clone()));
    assert_eq!(path, Some(vec![index, 0]));
    assert_eq!(app.doc(|d| d.selection.shapes.clone()), [index]);
    let text = |app: &App| {
        app.doc(|d| {
            let target = TextTarget {
                shape: ShapeAddr {
                    slide: 0,
                    path: vec![index, 0],
                },
                cell: None,
            };
            let body = text_body(&d.presentation, &target).unwrap();
            let runs = body.paragraphs.iter().flat_map(|p| &p.runs);
            runs.map(|r| r.text.clone()).collect::<String>()
        })
    };
    let old = text(&app);
    app.typ("abc");
    assert!(text(&app).contains("abc"));
    app.keys(if cfg!(target_os = "macos") {
        "cmd-z"
    } else {
        "ctrl-z"
    });
    assert_eq!(text(&app), old);
}

/// 練習は最後まで進んだ時だけ記録し、記録の画面が出る。途中でやめると前の記録が残る（UX-06）。
#[test]
fn practice_keeps_the_record_only_when_finished() {
    use ppew_slides::command_palette::Command;
    let mut app = App::new("practice");
    let file = root().join("app/practice.txt");
    let records = || {
        std::fs::read_to_string(&file)
            .unwrap_or_default()
            .lines()
            .filter(|l| l.contains("practice.pptx\t"))
            .count()
    };
    // 切り替えとアニメーションは実時間で進むので、テストの描画回数が先に尽きる。外して練習する。
    app.update(|v, _, _| match &mut v.phase {
        Phase::Ready(d) => {
            for s in &mut std::sync::Arc::make_mut(&mut d.presentation).slides {
                s.transition = None;
                s.animation.clear();
            }
        }
        _ => panic!("資料が開いていない"),
    });
    app.update(|v, w, cx| v.run_command(Command::Practice, w, cx));
    app.keys("escape");
    assert_eq!(records(), 0, "途中でやめたら残さない");
    app.update(|v, w, cx| v.run_command(Command::Practice, w, cx));
    // 「終わり」の画面まで進んでから閉じる。
    for _ in 0..100 {
        app.keys("right");
        if records() > 0 {
            break;
        }
    }
    assert!(records() > 0);
    app.keys("escape");
    assert!(app.shown("practice-close"));
    app.press("practice-fit");
    app.press("practice-close");
    assert!(!app.shown("practice-close"));
}

/// ばらつきは選んだ物だけを直し、1回で元に戻せる（UX-05）。
#[test]
fn tidy_applies_only_chosen_findings_and_undoes_once() {
    use ppew_slides::command_palette::Command;
    let mut app = App::new("tidy");
    // 2つの箱の上の位置を少しだけずらす。
    app.update(|v, _, _| match &mut v.phase {
        Phase::Ready(d) => {
            let shapes = &mut std::sync::Arc::make_mut(&mut d.presentation).slides[0].shapes;
            let mut a = shapes[1].clone();
            a.placeholder = None;
            let mut b = a.clone();
            b.transform.rect.y.0 += 30_000;
            b.transform.rect.x.0 += b.transform.rect.width.0 + 100_000;
            *shapes = vec![a, b];
        }
        _ => panic!("資料が開いていない"),
    });
    let before = app.rect(1);
    app.update(|v, w, cx| v.run_command(Command::Tidy, w, cx));
    assert!(app.shown("tidy-close"));
    assert!(!app.shown("tidy-apply"), "はじめは何も選ばない");
    app.press("tidy-close");
    assert_eq!(app.rect(1), before);
    app.update(|v, w, cx| v.run_command(Command::Tidy, w, cx));
    app.update(|v, _, cx| {
        v.tidy.as_mut().unwrap().chosen.insert(0);
        cx.notify();
    });
    app.press("tidy-apply");
    assert_eq!(app.rect(1).y, app.rect(0).y);
    app.keys("secondary-z");
    assert_eq!(app.rect(1), before);
}

/// 出す前の点検は一覧を出し、押した所へ移るだけで資料を変えない（UX-02）。
#[test]
fn preflight_jumps_to_the_finding_without_changing_the_deck() {
    use ppew_slides::command_palette::Command;
    let mut app = App::new("preflight");
    app.update(|v, _, _| match &mut v.phase {
        Phase::Ready(d) => {
            let notes = d.presentation.slides[0].shapes[1].clone();
            if let ppew_core::model::ShapeKind::Geometry(g) = notes.kind {
                std::sync::Arc::make_mut(&mut d.presentation).slides[0].notes = g.text;
            }
        }
        _ => panic!("資料が開いていない"),
    });
    let before = app.rect(1);
    app.update(|v, w, cx| v.run_command(Command::Preflight, w, cx));
    assert!(app.shown("preflight-close"));
    assert!(app.shown("preflight-go-0"));
    app.press("preflight-go-0");
    assert!(!app.shown("preflight-close"));
    assert_eq!(app.rect(1), before);
}

#[test]
fn several_slides_are_picked_copied_moved_and_deleted_together() {
    let mut app = App::new("multi-slides");
    let first = app.parts();
    // 行を押したのと同じ呼び出し（一覧を選んだ状態にする）
    let click = |app: &mut App, row: usize, secondary: bool, shift: bool| {
        app.update(|v, _, cx| {
            v.click_slide(row, secondary, shift, cx);
            v.list_active = true;
        });
    };
    // 1枚目から2枚目まで Shift で選んで複製し、まとめて消す
    click(&mut app, 0, false, false);
    click(&mut app, 1, false, true);
    app.keys("secondary-d");
    assert_eq!(app.parts().len(), first.len() + 2);
    app.keys("delete");
    assert_eq!(app.parts(), first);
    // 1枚目と2枚目を選んで3枚目の場所へ
    click(&mut app, 0, false, false);
    click(&mut app, 1, true, false);
    app.update(|v, _, cx| v.drop_slide(0, 2, cx));
    assert_eq!(
        app.parts(),
        [first[2].clone(), first[0].clone(), first[1].clone()]
    );
    app.keys("secondary-z");
    assert_eq!(app.parts(), first);
    // ⌘A で全部選んで消し、1回で戻る
    click(&mut app, 0, false, false);
    app.keys("secondary-a delete");
    assert_eq!(app.parts().len(), 0);
    app.keys("secondary-z");
    assert_eq!(app.parts(), first);
}

#[test]
fn a_line_is_glued_by_dragging_its_end_and_follows_the_shape() {
    let mut app = App::new("connector");
    let insert = |app: &mut App, preset: ShapePreset| {
        app.press("tb-insert");
        let i = ShapePreset::ALL.iter().position(|p| *p == preset).unwrap();
        app.press(&format!("in-shape-{i}"));
        app.keys("escape escape");
        app.shapes() - 1
    };
    let rect = insert(&mut app, ShapePreset::Rect);
    let line = insert(&mut app, ShapePreset::Arrow);
    let ends = |app: &App| {
        app.doc(|d| ppew_slides::connector::endpoints(&d.presentation.slides[0].shapes[line]))
    };
    // 線の右端をつかんで、四角の左の接続点へ落とす
    app.update(|v, _, _| {
        if let Phase::Ready(d) = &mut v.phase {
            d.selection.shapes = vec![line];
        }
    });
    let from = ends(&app)[1];
    let r = app.rect(rect);
    let site = (r.x.0, r.y.0 + r.height.0 / 2);
    let a = app.at(from.0, from.1);
    let b = app.at(site.0, site.1);
    app.drag(a, b);
    assert_eq!(ends(&app)[1], site);
    // 四角を矢印キーで動かすと、端が付いていく。元に戻すと1回で両方戻る
    app.update(|v, _, _| {
        if let Phase::Ready(d) = &mut v.phase {
            d.selection.shapes = vec![rect];
        }
    });
    app.keys("down");
    let moved = app.rect(rect);
    assert_eq!(ends(&app)[1], (moved.x.0, moved.y.0 + moved.height.0 / 2));
    app.keys("secondary-z");
    assert_eq!(ends(&app)[1], site);
    assert_eq!(app.rect(rect), r);
}

/// 新しい資料で枠を動かしただけでも「何も足していない」にしない。
#[test]
fn a_moved_frame_in_a_new_document_is_not_thrown_away() {
    let mut win = new_document();
    let draft = draft_of(&win);
    win.update(|v, _, cx| {
        let Phase::Ready(d) = &mut v.phase else {
            panic!("資料が開いていない")
        };
        d.selection.shapes = vec![0];
        cx.notify();
    });
    win.keys("right");
    assert!(!win.cx.simulate_close(), "聞かずに控えを消さない");
    assert!(draft.exists());
}

/// .ppt を編集中に終了しても、編集は .pptx の退避先に残る。
#[test]
fn quitting_with_an_edited_ppt_keeps_a_recovery_copy() {
    let path = root().join("quit-legacy.ppt");
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/basic.ppt");
    std::fs::copy(from, &path).unwrap();
    let mut win = window(Some(path));
    win.update(|v, _, cx| v.insert(ppew_slides::insert::Insert::Text, cx));
    win.typ("draft");
    win.cx.cx.update(|cx| cx.shutdown());
    let dir = ppew_slides::autosave::backup_dir()
        .unwrap()
        .with_file_name("recovered");
    let saved = std::fs::read_dir(dir)
        .expect("退避先が無い")
        .map(|e| e.unwrap().path())
        .find(|p| p.to_string_lossy().contains("quit-legacy"))
        .expect("退避していない");
    assert_eq!(saved.extension().unwrap(), "pptx");
    load(&saved);
}

/// 「別名で保存」で既にある別のファイルを選んだら、控えを取ってから書く。
#[test]
fn save_as_over_another_file_backs_it_up_first() {
    let mut app = App::edited("save-over");
    let other = copy("save-over-target");
    let old = std::fs::read(&other).unwrap();
    app.read_only();
    assert!(!app.cx.simulate_close());
    app.settle();
    app.press("dlg-ok");
    let to = other.clone();
    app.cx.simulate_new_path_selection(move |_| Some(to));
    app.cx.run_until_parked();
    assert_ne!(std::fs::read(&other).unwrap(), old);
    let dir = ppew_slides::autosave::backup_dir().unwrap();
    let kept = ppew_ui::files::versions_of(&dir, &other).unwrap();
    assert!(
        kept.iter().any(|(p, _)| std::fs::read(p).unwrap() == old),
        "上書きされた側の控えが無い"
    );
}

/// 「別名で保存」の書き込み中に足した編集があれば、窓を閉じない。
#[test]
fn an_edit_made_while_saving_as_keeps_the_window_open() {
    let mut app = App::edited("save-as-race");
    app.read_only();
    assert!(!app.cx.simulate_close());
    app.settle();
    let other = app.path.with_file_name("save-as-race-copy.pptx");
    let count = app.shapes();
    app.press("dlg-ok");
    let to = other.clone();
    app.cx.simulate_new_path_selection(move |_| Some(to));
    // 書き込みが始まったところで止めて、編集を足す。
    while !app.doc(|d| d.autosave.saving()) {
        assert!(app.cx.executor().tick(), "保存が始まらない");
    }
    let view = app.view.clone();
    view.update(&mut app.win.cx, |v, cx| {
        v.insert(ppew_slides::insert::Insert::Text, cx)
    });
    app.settle();
    assert_eq!(app.win.cx.cx.windows().len(), 1, "閉じない");
    assert_eq!(app.shapes(), count + 1);
    // 以後の保存は新しい場所へ。
    assert_eq!(app.doc(|d| d.path.clone()), other);
}

/// 開き直しの読み込み中に足した編集は、入れ替えで捨てない。
#[test]
fn an_edit_made_while_reopening_is_not_replaced() {
    let mut app = App::edited("reopen-race");
    let count = app.shapes();
    let path = app.path.clone();
    let view = app.view.clone();
    app.win.cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.open(path, w, cx);
            v.insert(ppew_slides::insert::Insert::Text, cx);
        })
    });
    app.settle();
    assert_eq!(app.shapes(), count + 1);
    assert!(app.doc(|d| d.autosave.dirty()));
}

/// 別の保存の途中で「別名で保存」になっても、閉じる問いをやり直せる。
#[test]
fn closing_save_as_during_another_save_does_not_stick() {
    let mut app = App::edited("close-busy");
    app.read_only();
    assert!(!app.cx.simulate_close());
    app.settle();
    let token = app.win.update(|v, _, _| match &mut v.phase {
        Phase::Ready(d) => d.autosave.begin(),
        _ => panic!("資料が開いていない"),
    });
    let other = app.path.with_file_name("close-busy-copy.pptx");
    app.press("dlg-ok");
    let to = other.clone();
    app.cx.simulate_new_path_selection(move |_| Some(to));
    app.cx.run_until_parked();
    assert!(!app.read(|v| v.closing), "閉じる途中のまま残らない");
    assert!(app.read(|v| v.notice.is_some()));
    app.win.update(|v, _, _| match &mut v.phase {
        Phase::Ready(d) => d.autosave.finished(token, Ok(())),
        _ => panic!("資料が開いていない"),
    });
}

/// 拡張子を足した先に別のファイルがあれば、上書きしない（選択画面の上書き確認を通っていない）。
#[test]
fn export_pdf_does_not_overwrite_a_renamed_target() {
    let mut app = App::new("pdf-renamed");
    let target = root().join("pdf-renamed-out.pdf");
    std::fs::write(&target, b"someone else").unwrap();
    let typed = target.with_extension("");
    app.update(|v, w, cx| v.export_pdf(w, cx));
    app.cx.simulate_new_path_selection(move |_| Some(typed));
    app.cx.run_until_parked();
    assert_eq!(std::fs::read(&target).unwrap(), b"someone else");
}

#[test]
fn version_copy_does_not_overwrite_a_renamed_target() {
    let mut app = App::new("ver-renamed");
    app.settle();
    let target = root().join("ver-renamed-out.pptx");
    std::fs::write(&target, b"someone else").unwrap();
    let typed = target.with_extension("");
    app.update(|v, w, cx| v.open_versions(w, cx));
    app.settle();
    app.press("open-copy");
    app.cx.simulate_new_path_selection(move |_| Some(typed));
    app.cx.run_until_parked();
    assert_eq!(std::fs::read(&target).unwrap(), b"someone else");
}

/// 控えに失敗した資料を別名で保存したら、書いた先の控えを取り直して自動保存が動く。
#[test]
fn autosave_resumes_after_save_as_when_the_first_backup_failed() {
    let mut app = App::new("backup-retry");
    app.update(|v, _, _| match &mut v.phase {
        Phase::Ready(d) => d.autosave.backup_done(false),
        _ => panic!("資料が開いていない"),
    });
    let other = root().join("backup-retry-copy.pptx");
    let to = other.clone();
    app.update(|v, w, cx| v.save_as(w, cx));
    app.cx.simulate_new_path_selection(move |_| Some(to));
    app.settle();
    app.update(|v, _, cx| v.insert(ppew_slides::insert::Insert::Text, cx));
    // 手が止まって2秒後に自動保存する状態か（時刻は実時間なので、先の時刻で聞く）。
    let later = std::time::Instant::now() + ppew_slides::autosave::DELAY;
    assert!(app.doc(|d| d.autosave.due(later)), "自動保存されない");
}

/// 文字の枠を足して `marker` を打つ。
fn type_marker(app: &mut App, marker: &str) {
    app.update(|v, _, cx| v.insert(ppew_slides::insert::Insert::Text, cx));
    app.typ(marker);
}

fn has_text(path: &Path, marker: &str) -> bool {
    format!("{:?}", load(path).slides).contains(marker)
}

/// 元のファイルに書けない間の編集は下書きに残り、落ちても次の起動から戻せる。
#[test]
fn edits_that_cannot_be_written_are_kept_as_a_draft() {
    let mut app = App::new("side-draft");
    app.read_only();
    type_marker(&mut app, "sidemarker");
    app.cx
        .executor()
        .advance_clock(ppew_slides::autosave::DELAY * 2);
    app.settle();
    drop(app); // 落ちた
    let listed = ppew_slides::autosave::drafts();
    assert!(listed.iter().any(|(p, _)| has_text(p, "sidemarker")));
}

/// 元の形では保存できない変更があるまま終了しても、編集は退避先に残る。
#[test]
fn quitting_with_an_unsavable_change_still_keeps_a_recovery_copy() {
    use ppew_core::model::{ChartKind, ShapeKind};
    let mut app = App::new("quit-unsupported");
    type_marker(&mut app, "quitmarker");
    app.keys("escape");
    app.press("tb-insert");
    app.press("in-chart-0");
    // 面グラフは元のパッケージへ足せない。
    app.update(|v, _, _| {
        let Phase::Ready(d) = &mut v.phase else {
            panic!("資料が開いていない")
        };
        let p = std::sync::Arc::make_mut(&mut d.presentation);
        for s in p.slides.iter_mut().flat_map(|s| s.shapes.iter_mut()) {
            if let ShapeKind::Chart(c) = &mut s.kind
                && let Some(chart) = &mut c.chart
            {
                chart.kind = ChartKind::Area;
            }
        }
    });
    app.win.cx.cx.update(|cx| cx.shutdown());
    let dir = ppew_slides::autosave::backup_dir()
        .unwrap()
        .with_file_name("recovered");
    let saved = std::fs::read_dir(dir).into_iter().flatten().any(|e| {
        let p = e.unwrap().path();
        p.to_string_lossy().contains("quit-unsupported") && has_text(&p, "quitmarker")
    });
    assert!(saved, "退避していない");
}

/// D-211: Sheets の表を見た目ごと貼る。保存して開き直しても残る。
#[test]
fn a_sheets_table_pastes_with_its_look_and_survives_reopening() {
    use ppew_core::clip_table::{ClipCell, ClipTable};
    use ppew_core::model::{Fill, ShapeKind};

    let styled = ClipCell {
        text: "売上".into(),
        bold: true,
        fill: Some(0xFFF2CC),
        borders: [Some((0, 0.75)); 4],
        span: (2, 1),
        ..ClipCell::default()
    };
    let hidden = ClipCell {
        span: (0, 0),
        ..ClipCell::default()
    };
    let table = ClipTable {
        widths: vec![60.0, 40.0],
        heights: vec![15.0],
        rows: vec![vec![styled, hidden]],
    };
    let mut app = App::new("sheets-table");
    app.update(|_, _, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string_with_metadata(
            "売上\t\n".into(),
            table.encode(),
        ));
    });
    app.keys("secondary-v");
    app.update(|v, _, _| v.save_blocking().unwrap());
    let saved = load(&app.path);
    let found = saved.slides[0]
        .shapes
        .iter()
        .find_map(|s| match &s.kind {
            ShapeKind::Table(t) => Some(t),
            _ => None,
        })
        .expect("表");
    let cell = &found.rows[0].cells[0];
    assert_eq!((found.column_widths.len(), cell.grid_span), (2, 2));
    // 100pt 幅の表は、上限の 4 倍に大きくする（字も同じ倍率）
    assert_eq!(
        found.column_widths.iter().map(|w| w.0).sum::<i64>(),
        400 * 12_700
    );
    assert_eq!(cell.text.paragraphs[0].runs[0].props.size, 4400);
    assert!(matches!(cell.fill, Some(Fill::Solid(_))));
    assert!(cell.borders.iter().all(Option::is_some));
    let run = &cell.text.paragraphs[0].runs[0];
    assert!(run.text == "売上" && run.props.bold);
}

#[test]
fn size_box_in_the_toolbar_takes_typing() {
    let mut app = App::new("size-box");
    let p = app.inside(1, 0.8, 0.8);
    app.double_click(p);
    let old = app.text();
    app.keys("secondary-a");
    app.press("tb-size");
    app.typ("20");
    app.keys("enter");
    assert_eq!((app.text(), app.last_run().props.size), (old.clone(), 2000));
    // おかしい大きさは断り、Esc で欄をやめる。本文にも入らず、次のキーは本文へ戻る。
    for bad in ["0", "abc", "99999999999"] {
        app.press("tb-size");
        app.typ(bad);
        app.keys("enter");
        assert!(
            app.read(|v| v.line.is_some() && v.notice.is_some()),
            "{bad}"
        );
        app.keys("escape");
    }
    assert_eq!((app.text(), app.last_run().props.size), (old.clone(), 2000));
    app.keys("end");
    app.typ("z");
    assert_eq!(app.text(), format!("{old}z"));
}

/// 主な画面のボタンと欄に、役割と名前がある（188）。
#[gpui::test]
fn buttons_and_fields_are_named_for_screen_readers() {
    use gpui::Role;
    let mut a = App::new("spoken");
    let s = a.spoken();
    let undo = if cfg!(target_os = "macos") {
        "元に戻す（⌘Z）"
    } else {
        "元に戻す（Ctrl+Z）"
    };
    s.has(Role::Button, undo);
    s.has(Role::Button, "スライドを足す");
    s.has(Role::Button, "機能を検索");
    s.has(Role::ComboBox, "書体");
    s.has(Role::TextInput, "文字の大きさ");
    s.has(Role::ListBoxOption, "スライド 1");
    a.keys("secondary-f");
    a.spoken().has(Role::TextInput, "検索する文字");
}

/// 1回押して選んだ表は、Shift+クリックでマスの範囲になる（62）。
#[test]
fn shift_click_extends_cells_of_a_table_selected_by_one_click() {
    let mut app = App::new("cells-shift");
    app.update(|v, _, cx| v.insert(ppew_slides::insert::Insert::Table { rows: 2, cols: 2 }, cx));
    app.keys("escape escape");
    let table = app.shapes() - 1;
    let first = app.inside(table, 0.25, 0.25);
    let last = app.inside(table, 0.75, 0.75);
    app.cx.simulate_click(first, Modifiers::default());
    app.settle();
    app.cx.simulate_click(last, Modifiers::shift());
    app.settle();
    let (selected, cells) = app.doc(|d| (d.selection.shapes.clone(), d.cells));
    assert_eq!(selected, [table]);
    assert_eq!(
        cells.map(|(_, r)| (r.first, r.last)),
        Some(((0, 0), (1, 1)))
    );
}

#[test]
fn tab_moves_from_find_to_the_replace_field() {
    let mut app = App::new("replace-tab");
    app.update(|v, _, cx| v.open_find(true, cx));
    app.typ("abc");
    app.keys("tab");
    app.typ("xyz");
    let fields = app.read(|v| v.find.as_ref().map(|f| (f.query.clone(), f.with.clone())));
    assert_eq!(fields, Some(("abc".into(), "xyz".into())));
}

/// 印を押すと、下の方のコメントまで右の一覧が送られる（79）。
#[test]
fn comment_marker_scrolls_the_list_to_that_comment() {
    let mut app = App::new("comment-scroll");
    app.update(|v, _, cx| {
        for i in 0..30 {
            let Phase::Ready(doc) = &v.phase else {
                panic!("資料が開いていない");
            };
            let op = ppew_slides::comments_panel::insert_op(
                &doc.presentation,
                0,
                &format!("c{i}"),
                "a",
                std::time::SystemTime::now(),
            )
            .unwrap();
            v.edit(vec![op], cx);
        }
    });
    app.settle();
    app.update(|v, _, cx| v.reveal_comment(0, 29, cx));
    app.settle();
    let y = app.read(|v| v.comment_scroll.offset().y);
    assert!(y < px(0.), "{y:?}");
}

/// コメントの欄は長い文を折り返して下へ伸びる（80）。
#[test]
fn long_comment_input_wraps() {
    let mut app = App::new("comment-wrap");
    app.update(|v, _, cx| {
        v.show_comments(cx);
        v.open_line(super::line::LineTarget::Comment, "", cx);
    });
    app.settle();
    let one = app.find("comment-input").unwrap().size.height;
    app.typ(&"長いコメント".repeat(8));
    app.settle();
    let many = app.find("comment-input").unwrap().size.height;
    assert!(many > one, "{one:?} {many:?}");
}

/// ノートの欄は上の境目を引いて広げられる（81）。
#[test]
fn notes_pane_can_be_dragged_taller() {
    let mut app = App::new("notes-resize");
    // 欄の開け閉めは設定に覚えるので、ほかのテストの後でも開くようにする。
    app.update(|v, _, cx| {
        v.notes.show();
        cx.notify();
    });
    app.settle();
    let from = app.find("notes-resize").unwrap().center();
    let to = point(from.x, from.y - px(100.));
    let none = Modifiers::default();
    app.cx.simulate_mouse_down(from, MouseButton::Left, none);
    app.cx
        .simulate_mouse_move(to, Some(MouseButton::Left), none);
    app.cx.simulate_mouse_up(to, MouseButton::Left, none);
    app.settle();
    let h = app.read(|v| v.notes_h);
    assert!((h - 220.).abs() < 1., "{h}");
}

/// スライドをつかんで一覧の下の端に置くと、一覧が送られる（85）。
#[test]
fn dragging_a_slide_to_the_edge_scrolls_the_list() {
    let mut app = App::new("slide-autoscroll");
    app.update(|v, _, cx| {
        for _ in 0..20 {
            v.add_slide(None, cx);
        }
        v.go(0, cx);
        v.list_scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
    });
    app.settle();
    let from = app.find("slide-row-0").unwrap().center();
    let height = app.cx.update(|w, _| w.viewport_size().height);
    let to = point(from.x, height - px(10.));
    let none = Modifiers::default();
    app.cx.simulate_mouse_down(from, MouseButton::Left, none);
    for y in [px(20.), to.y - from.y] {
        app.cx
            .simulate_mouse_move(point(from.x, from.y + y), Some(MouseButton::Left), none);
    }
    app.cx
        .executor()
        .advance_clock(std::time::Duration::from_millis(300));
    app.settle();
    let y = app.read(|v| v.list_scroll.0.borrow().base_handle.offset().y);
    assert!(y < px(0.), "{y:?}");
    app.cx.simulate_mouse_up(to, MouseButton::Left, none);
}

/// キーボードだけで図形を選べる（83）。端まで行くと外れて、道具へ移れる。
#[test]
fn tab_selects_shapes_one_by_one() {
    let mut app = App::new("shape-tab");
    let count = app.shapes();
    let selected = |app: &App| app.doc(|d| d.selection.shapes.clone());
    app.update(|v, w, cx| w.focus(&v.focus, cx));
    app.keys("tab");
    assert_eq!(selected(&app), [0]);
    app.keys("tab");
    assert_eq!(selected(&app), [1]);
    app.keys("shift-tab");
    assert_eq!(selected(&app), [0]);
    for _ in 0..count {
        app.keys("tab");
    }
    assert!(selected(&app).is_empty());
    assert!(!app.update(|v, w, _| v.focus.is_focused(w)));
}

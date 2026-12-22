//! 画面の操作の通し（GPUI の test-support）: 本物のクリックとキーを窓に流して、資料とファイルを確かめる。
//! OS のダイアログと IME は、テスト用の土台の返事・`EntityInputHandler` の呼び出しで代える。

use std::path::{Path, PathBuf};

use gpui::{
    Entity, EntityInputHandler, Modifiers, MouseButton, MouseDownEvent, Pixels, Point,
    TestAppContext, VisualTestContext, point, px,
};
use ppew_core::edit::{ShapeAddr, TextTarget, text_body};
use ppew_core::model::{Rect, ShapeKind};
use ppew_slides::insert::{ChartPreset, ShapePreset};
use ppew_slides::slide_ops::MenuItem;

use super::screen::Menu;
use super::{Phase, Viewer};
use ppew_slides::canvas::paint::{MARGIN, slide_rect};

type Cx<'a> = &'a mut VisualTestContext;

fn root() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ppew-slides-flow-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // 本物の設定・控えのフォルダには書かない。
    ppew_slides::ui::recent::set_app_dir(dir.join("app"));
    dir
}

/// 見本の写し。
fn copy(fixture: &str, name: &str) -> PathBuf {
    let path = root().join(format!("{name}.pptx"));
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(fixture);
    std::fs::copy(from, &path).unwrap();
    path
}

fn window<'a>(cx: &'a mut TestAppContext, path: Option<PathBuf>) -> (Entity<Viewer>, Cx<'a>) {
    root();
    let (view, cx) = cx.add_window_view(|window, cx| {
        Viewer::watch_close(window, cx);
        Viewer::new(path, false, window, cx)
    });
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    (view, cx)
}

fn ready<R>(view: &Entity<Viewer>, cx: Cx, f: impl FnOnce(&super::Doc) -> R) -> R {
    view.read_with(cx, |v, _| match &v.phase {
        Phase::Ready(d) => f(d),
        _ => panic!("資料が開いていない"),
    })
}

/// 開いて、1枚目の図形を右の矢印で1回動かした（まだ保存していない）状態。
fn edited<'a>(cx: &'a mut TestAppContext, name: &str) -> (Entity<Viewer>, Cx<'a>, PathBuf) {
    let path = copy("animation.pptx", name);
    let (view, cx) = window(cx, Some(path.clone()));
    view.update(cx, |v, cx| match &mut v.phase {
        Phase::Ready(d) => {
            d.selection.shapes = vec![0];
            cx.notify();
        }
        _ => panic!("資料が開いていない"),
    });
    cx.simulate_keystrokes("right");
    assert!(ready(&view, cx, |d| d.autosave.dirty()));
    (view, cx, path)
}

fn x_of(path: &Path) -> i64 {
    let pkg = ppew_core::package::open_package(path, &Default::default()).unwrap();
    let pres = ppew_ooxml::load_presentation(&pkg).unwrap();
    pres.slides[0].shapes[0].transform.rect.x.0
}

fn click(cx: Cx, selector: &'static str) {
    cx.run_until_parked();
    let b = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} が画面にない"));
    cx.simulate_click(b.center(), Default::default());
}

/// スライドの上の EMU の点を、今の画面の点にする。紙の場所は描いた要素の枠から出し、
/// 当たり判定が使う記録（`slide_area`）と同じことも確かめる。
fn at(view: &Entity<Viewer>, cx: Cx, x: i64, y: i64) -> Point<Pixels> {
    cx.run_until_parked();
    let bounds = cx.debug_bounds("slide-view").expect("紙が描かれていない");
    view.read_with(cx, |v, _| {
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

fn rect(view: &Entity<Viewer>, cx: Cx, slide: usize, shape: usize) -> Rect {
    ready(view, cx, |d| {
        d.presentation.slides[slide].shapes[shape].transform.rect
    })
}

/// 図形の中の点（左上から幅・高さの割合）。
fn inside(view: &Entity<Viewer>, cx: Cx, shape: usize, fx: f32, fy: f32) -> Point<Pixels> {
    let i = ready(view, cx, |d| d.current);
    let r = rect(view, cx, i, shape);
    let x = r.x.0 + (r.width.0 as f32 * fx) as i64;
    let y = r.y.0 + (r.height.0 as f32 * fy) as i64;
    at(view, cx, x, y)
}

fn drag(cx: Cx, from: Point<Pixels>, to: Point<Pixels>) {
    let none = Modifiers::default();
    cx.simulate_mouse_down(from, MouseButton::Left, none);
    cx.simulate_mouse_move(to, MouseButton::Left, none);
    cx.simulate_mouse_up(to, MouseButton::Left, none);
}

fn double_click(cx: Cx, p: Point<Pixels>) {
    for click_count in [1, 2] {
        cx.simulate_event(MouseDownEvent {
            position: p,
            modifiers: Default::default(),
            button: MouseButton::Left,
            click_count,
            first_mouse: false,
        });
        cx.simulate_mouse_up(p, MouseButton::Left, Default::default());
    }
}

#[gpui::test]
fn closing_writes_the_pending_edit_first(cx: &mut TestAppContext) {
    let (_view, cx, path) = edited(cx, "close-save");
    let before = x_of(&path);
    assert!(cx.simulate_close(), "書けたら閉じる");
    assert!(x_of(&path) > before, "2秒待たなくても書かれている");
}

#[gpui::test]
fn closing_asks_when_it_cannot_write(cx: &mut TestAppContext) {
    let (view, cx, path) = edited(cx, "close-ask");
    let before = x_of(&path);
    view.update(cx, |v, _| match &mut v.phase {
        Phase::Ready(d) => d.autosave.read_only(),
        _ => panic!("資料が開いていない"),
    });
    assert!(!cx.simulate_close(), "書けないので閉じない");
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |v, _| v.close_ask.clone()),
        Some(Some(ppew_slides::autosave::MSG_READONLY.to_string()))
    );
    // 閉じない: 問いが消え、資料はそのまま。
    click(cx, "dlg-cancel");
    assert_eq!(view.read_with(cx, |v, _| v.close_ask.clone()), None);
    assert!(ready(&view, cx, |d| d.autosave.dirty()));
    assert_eq!(x_of(&path), before);
}

#[gpui::test]
fn closing_can_save_as_and_then_closes(cx: &mut TestAppContext) {
    let (view, cx, path) = edited(cx, "close-save-as");
    let before = x_of(&path);
    view.update(cx, |v, _| match &mut v.phase {
        Phase::Ready(d) => d.autosave.read_only(),
        _ => panic!("資料が開いていない"),
    });
    assert!(!cx.simulate_close());
    cx.run_until_parked();
    let other = path.with_file_name("close-save-as-copy.pptx");
    click(cx, "dlg-ok");
    let to = other.clone();
    cx.simulate_new_path_selection(move |_| Some(to));
    cx.run_until_parked();
    assert!(x_of(&other) > before);
    assert_eq!(x_of(&path), before, "元は書き換えない");
    assert!(cx.windows().is_empty(), "書けたら窓を閉じる");
}

#[gpui::test]
fn closing_can_throw_the_edit_away(cx: &mut TestAppContext) {
    let (view, cx, path) = edited(cx, "close-discard");
    let before = x_of(&path);
    view.update(cx, |v, cx| v.toggle_reader(cx));
    assert!(!cx.simulate_close(), "閲覧中は勝手に書かずに聞く");
    cx.run_until_parked();
    click(cx, "dlg-discard");
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
    assert_eq!(x_of(&path), before);
}

#[gpui::test]
fn quitting_writes_the_pending_edit(cx: &mut TestAppContext) {
    let (_view, cx, path) = edited(cx, "close-quit");
    let before = x_of(&path);
    cx.cx.update(|cx| cx.shutdown());
    assert!(x_of(&path) > before);
}

#[gpui::test]
fn a_notice_does_not_move_the_paper_and_the_first_drag_moves_the_shape(cx: &mut TestAppContext) {
    // 開いた直後は「無いフォント」の知らせが出ている。
    let (view, cx) = window(cx, Some(copy("animation.pptx", "first-drag")));
    assert!(ready(&view, cx, |d| d.missing.text().is_some()));
    let paper = at(&view, cx, 0, 0);
    let before = rect(&view, cx, 0, 1);
    let from = inside(&view, cx, 1, 0.5, 0.5);
    drag(cx, from, from + point(px(40.), px(0.)));
    let after = rect(&view, cx, 0, 1);
    assert!(
        after.x.0 > before.x.0 && after.y == before.y,
        "押した図形が横に動く"
    );
    view.update(cx, |v, cx| v.notify("知らせ", false, cx));
    cx.run_until_parked();
    assert_eq!(at(&view, cx, 0, 0), paper);
    click(cx, "missing-fonts-close");
    assert_eq!(at(&view, cx, 0, 0), paper);
    // 窓の大きさを変えた直後も、記録と描いた場所が合う。
    cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    at(&view, cx, 0, 0);
}

#[gpui::test]
fn double_click_edits_text_and_typing_goes_in(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, Some(copy("animation.pptx", "type")));
    let p = inside(&view, cx, 1, 0.8, 0.8);
    double_click(cx, p);
    assert!(ready(&view, cx, |d| d.text.is_some()), "文字の編集に入る");
    let text = |view: &Entity<Viewer>, cx: Cx| {
        ready(view, cx, |d| {
            let b = text_body(
                &d.presentation,
                &TextTarget {
                    shape: ShapeAddr::top(0, 1),
                    cell: None,
                },
            )
            .unwrap();
            b.paragraphs
                .iter()
                .flat_map(|p| p.runs.iter().map(|r| r.text.clone()))
                .collect::<String>()
        })
    };
    let old = text(&view, cx);
    cx.simulate_keystrokes("end");
    cx.simulate_input("abc");
    assert_eq!(text(&view, cx), format!("{old}abc"));
    // 日本語入力: 変換中は資料に入らず、確定で入る。
    view.update_in(cx, |v, w, cx| {
        v.replace_and_mark_text_in_range(None, "かんじ", None, w, cx)
    });
    cx.run_until_parked();
    assert_eq!(text(&view, cx), format!("{old}abc"));
    view.update_in(cx, |v, w, cx| v.replace_text_in_range(None, "漢字", w, cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), format!("{old}abc漢字"));
    // 打った分は1回で戻る（1文字ずつではない）。
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(text(&view, cx), old);
    // 何も選ばずに太字・大きさを押してから打つ。
    cx.simulate_keystrokes("end");
    click(cx, "tb-bold");
    click(cx, "pt-up");
    cx.simulate_input("z");
    let last = ready(&view, cx, |d| {
        let b = text_body(
            &d.presentation,
            &TextTarget {
                shape: ShapeAddr::top(0, 1),
                cell: None,
            },
        )
        .unwrap();
        b.paragraphs.last().unwrap().runs.last().unwrap().clone()
    });
    assert_eq!(last.text, "z");
    assert!(last.props.bold);
    assert_eq!(last.props.size, 1900);
    // 日本語入力でも同じ（斜体を押してから変換して確定）。
    click(cx, "tb-italic");
    view.update_in(cx, |v, w, cx| {
        v.replace_and_mark_text_in_range(None, "かんじ", None, w, cx)
    });
    cx.run_until_parked();
    view.update_in(cx, |v, w, cx| v.replace_text_in_range(None, "漢字", w, cx));
    cx.run_until_parked();
    let last = ready(&view, cx, |d| {
        let target = TextTarget {
            shape: ShapeAddr::top(0, 1),
            cell: None,
        };
        let b = text_body(&d.presentation, &target).unwrap();
        b.paragraphs.last().unwrap().runs.last().unwrap().clone()
    });
    assert_eq!((last.text.as_str(), last.props.italic), ("漢字", true));
}

/// 1x1 の PNG。
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x08, 0xd7, 0x63, 0xf8, 0xcf, 0xc0, 0x00,
    0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xdd, 0x8d, 0xb0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
    0x44, 0xae, 0x42, 0x60, 0x82,
];

fn menu(view: &Entity<Viewer>, cx: Cx) -> Option<Menu> {
    view.read_with(cx, |v, _| v.menu)
}

fn shapes(view: &Entity<Viewer>, cx: Cx) -> usize {
    ready(view, cx, |d| d.presentation.slides[d.current].shapes.len())
}

#[gpui::test]
fn move_resize_and_undo_with_the_mouse(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, Some(copy("animation.pptx", "resize")));
    let before = rect(&view, cx, 0, 1);
    let from = inside(&view, cx, 1, 0.5, 0.5);
    drag(cx, from, from + point(px(30.), px(20.)));
    let moved = rect(&view, cx, 0, 1);
    assert!(moved.x.0 > before.x.0 && moved.y.0 > before.y.0);
    assert_eq!(moved.width, before.width);
    // 右下のつまみ。
    let corner = inside(&view, cx, 1, 1.0, 1.0);
    drag(cx, corner, corner + point(px(25.), px(15.)));
    let sized = rect(&view, cx, 0, 1);
    assert!(sized.width.0 > moved.width.0 && sized.height.0 > moved.height.0);
    assert_eq!((sized.x, sized.y), (moved.x, moved.y));
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(rect(&view, cx, 0, 1), moved);
    click(cx, "tb-undo");
    assert_eq!(rect(&view, cx, 0, 1), before);
}

#[gpui::test]
fn add_reorder_and_delete_slides(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, Some(copy("animation.pptx", "slides")));
    let parts = |view: &Entity<Viewer>, cx: Cx| {
        ready(view, cx, |d| {
            d.presentation
                .slides
                .iter()
                .map(|s| s.source.part.clone())
                .collect::<Vec<_>>()
        })
    };
    let first = parts(&view, cx);
    click(cx, "tb-add");
    click(cx, "add-0");
    assert_eq!(parts(&view, cx).len(), first.len() + 1);
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(parts(&view, cx), first);
    // 1枚目を3枚目の場所へドラッグする。
    cx.run_until_parked();
    let (a, b) = (
        cx.debug_bounds("slide-row-0").unwrap().center(),
        cx.debug_bounds("slide-row-2").unwrap().center(),
    );
    cx.simulate_mouse_down(a, MouseButton::Left, Default::default());
    cx.simulate_mouse_move(
        a + point(px(0.), px(20.)),
        MouseButton::Left,
        Default::default(),
    );
    cx.simulate_mouse_move(b, MouseButton::Left, Default::default());
    cx.simulate_mouse_up(b, MouseButton::Left, Default::default());
    assert_eq!(
        parts(&view, cx),
        [first[1].clone(), first[2].clone(), first[0].clone()]
    );
    // 右クリックのメニューから削除。
    let p = cx.debug_bounds("slide-row-0").unwrap().center();
    cx.simulate_mouse_down(p, MouseButton::Right, Default::default());
    cx.simulate_mouse_up(p, MouseButton::Right, Default::default());
    let last = view.read_with(cx, |v, _| v.slide_menu.as_ref().unwrap().items.len() - 1);
    assert_eq!(last, menu_delete_index(&view, cx));
    click_owned(cx, format!("slide-menu-{last}"));
    assert_eq!(parts(&view, cx), [first[2].clone(), first[0].clone()]);
}

fn menu_delete_index(view: &Entity<Viewer>, cx: Cx) -> usize {
    view.read_with(cx, |v, _| {
        let items = &v.slide_menu.as_ref().unwrap().items;
        items.iter().position(|i| *i == MenuItem::Delete).unwrap()
    })
}

fn click_owned(cx: Cx, selector: String) {
    click(cx, Box::leak(selector.into_boxed_str()));
}

#[gpui::test]
fn every_insert_item_adds_something_and_survives_reopening(cx: &mut TestAppContext) {
    let path = copy("animation.pptx", "insert");
    let (view, cx) = window(cx, Some(path.clone()));
    let start = shapes(&view, cx);
    let mut expected = start;
    let mut items: Vec<String> = vec!["in-0".into()];
    items.extend((0..ShapePreset::ALL.len()).map(|i| format!("in-shape-{i}")));
    items.extend((0..ChartPreset::ALL.len()).map(|i| format!("in-chart-{i}")));
    items.push("table-size-203".into());
    for item in items {
        click(cx, "tb-insert");
        click_owned(cx, item.clone());
        expected += 1;
        assert_eq!(shapes(&view, cx), expected, "{item}");
        cx.simulate_keystrokes("escape escape");
    }
    // 画像: 選ぶ画面の返事を代える。
    let png = root().join("dot.png");
    std::fs::write(&png, PNG).unwrap();
    click(cx, "tb-insert");
    click(cx, "in-1");
    cx.simulate_path_prompt_response(move |_| Some(vec![png]));
    cx.run_until_parked();
    assert_eq!(shapes(&view, cx), expected + 1);
    // 表はキーボードでも選べる。
    click(cx, "tb-insert");
    // Tab だけでマス目まで行ける。
    let on_grid =
        |view: &Entity<Viewer>, cx: Cx| view.update_in(cx, |v, w, _| v.grid.is_focused(w));
    for _ in 0..80 {
        if on_grid(&view, cx) {
            break;
        }
        cx.simulate_keystrokes("tab");
    }
    assert!(on_grid(&view, cx));
    cx.simulate_keystrokes("right down right right enter");
    assert_eq!(menu(&view, cx), None);
    let (rows, columns) = ready(&view, cx, |d| {
        match &d.presentation.slides[0].shapes.last().unwrap().kind {
            ShapeKind::Table(t) => (t.rows.len(), t.column_widths.len()),
            k => panic!("表ではない: {k:?}"),
        }
    });
    assert_eq!((rows, columns), (2, 3));
    cx.simulate_keystrokes("cmd-s");
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |v, _| v.notice.clone().filter(|n| n.1)),
        None
    );
    let pkg = ppew_core::package::open_package(&path, &Default::default()).unwrap();
    let pres = ppew_ooxml::load_presentation(&pkg).unwrap();
    let now = shapes(&view, cx);
    assert_eq!(pres.slides[0].shapes.len(), now);
}

#[gpui::test]
fn menus_close_and_switch_in_one_click(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, Some(copy("animation.pptx", "menus")));
    click(cx, "tb-insert");
    assert_eq!(menu(&view, cx), Some(Menu::Insert));
    click(cx, "tb-insert");
    assert_eq!(menu(&view, cx), None, "同じボタンで閉じる");
    click(cx, "tb-insert");
    cx.simulate_keystrokes("escape");
    assert_eq!(menu(&view, cx), None);
    // 外を押すと閉じ、押した所の図形は選ばれない。
    click(cx, "tb-export");
    let p = inside(&view, cx, 1, 0.5, 0.5);
    cx.simulate_click(p, Default::default());
    assert_eq!(menu(&view, cx), None);
    assert_eq!(
        ready(&view, cx, |d| d.selection.clone()),
        Default::default()
    );
    // 別のボタンへは1回で移る（道具バー・題名の帯）。
    click(cx, "tb-export");
    click(cx, "tb-show");
    assert_eq!(menu(&view, cx), Some(Menu::Show));
    click(cx, "tb-file");
    assert_eq!(menu(&view, cx), Some(Menu::File));
    click(cx, "tb-add");
    assert_eq!(menu(&view, cx), Some(Menu::AddSlide));
    // 開いたまま効くボタン（元に戻すの隣の表示切り替えなど）。
    click(cx, "tb-list");
    assert_eq!(menu(&view, cx), None);
    assert!(!view.read_with(cx, |v, _| v.panels.list), "1回で効く");
}

#[gpui::test]
fn slideshow_starts_advances_and_ends(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, Some(copy("animation.pptx", "show")));
    let showing = |view: &Entity<Viewer>, cx: Cx| view.read_with(cx, |v, _| v.show.is_some());
    for item in ["sh-0", "sh-1", "sh-2"] {
        click(cx, "tb-show");
        click(cx, item);
        cx.run_until_parked();
        assert!(showing(&view, cx), "{item}");
        let position = |view: &Entity<Viewer>, cx: Cx| {
            view.read_with(cx, |v, cx| {
                v.show.as_ref().unwrap().show.read(cx).position()
            })
        };
        let first = position(&view, cx);
        for _ in 0..30 {
            if position(&view, cx) != first {
                break;
            }
            cx.simulate_keystrokes("right");
        }
        assert_ne!(position(&view, cx), first, "{item}: 次のスライドへ進む");
        cx.simulate_keystrokes("left escape");
        cx.run_until_parked();
        assert!(!showing(&view, cx), "{item}");
    }
}

#[gpui::test]
fn palette_runs_a_command_while_text_is_being_edited(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, Some(copy("animation.pptx", "palette")));
    let p = inside(&view, cx, 1, 0.8, 0.8);
    double_click(cx, p);
    cx.simulate_keystrokes("end cmd-k");
    let before = shapes(&view, cx);
    cx.simulate_input("四角");
    cx.simulate_keystrokes("enter");
    assert_eq!(shapes(&view, cx), before + 1);
}

#[gpui::test]
fn start_screen_opens_a_recent_file(cx: &mut TestAppContext) {
    let path = copy("animation.pptx", "start");
    let (view, cx) = window(cx, None);
    view.update(cx, |v, cx| {
        v.recent = vec![path.clone()];
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("open").is_some() && cx.debug_bounds("new").is_some());
    click(cx, "recent-0");
    cx.run_until_parked();
    assert_eq!(ready(&view, cx, |d| d.path.clone()), path);
}

#[gpui::test]
fn reload_asks_before_throwing_edits_away(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, Some(copy("animation.pptx", "reload")));
    let before = rect(&view, cx, 0, 1);
    let from = inside(&view, cx, 1, 0.5, 0.5);
    drag(cx, from, from + point(px(40.), px(0.)));
    let edited = rect(&view, cx, 0, 1);
    assert_ne!(edited, before);
    view.update_in(cx, |v, w, cx| v.reload(w, cx));
    click(cx, "dlg-cancel");
    assert_eq!(rect(&view, cx, 0, 1), edited);
    view.update_in(cx, |v, w, cx| v.reload(w, cx));
    cx.simulate_keystrokes("escape");
    assert!(!view.read_with(cx, |v, _| v.reload_ask));
    view.update_in(cx, |v, w, cx| v.reload(w, cx));
    click(cx, "dlg-discard");
    cx.run_until_parked();
    assert_eq!(rect(&view, cx, 0, 1), before);
}

#[gpui::test]
fn zoomed_paper_stays_centered_while_it_fits(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, Some(copy("animation.pptx", "zoom")));
    // 横に長い窓: 高さで決まるので、110% でも紙は欄の幅より狭い。
    cx.simulate_resize(gpui::size(px(1800.), px(700.)));
    let middle = |view: &Entity<Viewer>, cx: Cx| {
        let (w, _) = ready(view, cx, |d| d.size());
        let left = at(view, cx, 0, 0);
        let right = at(view, cx, w, 0);
        (
            f32::from(left.x + right.x) / 2.,
            f32::from(right.x - left.x),
        )
    };
    let (center, width) = middle(&view, cx);
    view.update(cx, |v, cx| {
        v.zoom = 1.1;
        cx.notify();
    });
    cx.run_until_parked();
    let (zoomed_center, zoomed_width) = middle(&view, cx);
    assert!(
        (zoomed_width - width * 1.1).abs() < 1.0,
        "{width} {zoomed_width}"
    );
    assert!(
        (zoomed_center - center).abs() < 1.0,
        "{center} {zoomed_center}"
    );
    let before = rect(&view, cx, 0, 1);
    let from = inside(&view, cx, 1, 0.5, 0.5);
    drag(cx, from, from + point(px(zoomed_width / 10.), px(0.)));
    let (w, _) = ready(&view, cx, |d| d.size());
    let moved = rect(&view, cx, 0, 1).x.0 - before.x.0;
    assert!((moved - w / 10).abs() < w / 100, "{moved}");
}

#[gpui::test]
fn find_and_replace_bar_does_not_move_the_paper(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, Some(copy("animation.pptx", "find")));
    cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    let paper = at(&view, cx, 0, 0);
    cx.simulate_keystrokes("cmd-f");
    assert!(cx.debug_bounds("find-close").is_some());
    assert_eq!(at(&view, cx, 0, 0), paper);
    click(cx, "find-show-replace");
    assert_eq!(at(&view, cx, 0, 0), paper);
    for id in ["find-with", "replace-all", "find-close"] {
        let b = cx.debug_bounds(id).expect(id);
        assert!(b.right() <= px(1280.), "{id} {b:?}");
    }
    click(cx, "find-close");
    assert_eq!(at(&view, cx, 0, 0), paper);
}

#[gpui::test]
fn start_screen_shows_why_a_new_file_could_not_be_made(cx: &mut TestAppContext) {
    let (_view, cx) = window(cx, None);
    click(cx, "new");
    let bad = root().join("no-such-dir").join("a.pptx");
    cx.simulate_new_path_selection(move |_| Some(bad));
    cx.run_until_parked();
    assert!(cx.debug_bounds("notice-close").is_some());
}

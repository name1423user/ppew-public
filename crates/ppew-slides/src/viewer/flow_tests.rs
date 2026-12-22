//! 画面の操作の通し（GPUI の test-support）: 本物のクリックとキーを窓に流して、資料とファイルを確かめる。
//! OS のダイアログと IME は、テスト用の土台の返事・`EntityInputHandler` の呼び出しで代える。

use std::path::{Path, PathBuf};

use gpui::{
    Entity, EntityInputHandler, Modifiers, MouseButton, MouseDownEvent, Pixels, Point,
    TestAppContext, VisualTestContext, point, px,
};
use ppew_core::edit::{ShapeAddr, TextTarget, text_body};
use ppew_core::model::Rect;

use super::{Phase, Viewer};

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

/// スライドの上の EMU の点を、今の画面の点にする。
fn at(view: &Entity<Viewer>, cx: Cx, x: i64, y: i64) -> Point<Pixels> {
    view.read_with(cx, |v, _| {
        let Phase::Ready(d) = &v.phase else {
            panic!("資料が開いていない")
        };
        let (x0, y0, x1, y1) = v.slide_area(d).expect("紙が描かれていない");
        let (w, h) = d.size();
        point(
            px(x0 + (x1 - x0) * x as f32 / w as f32),
            px(y0 + (y1 - y0) * y as f32 / h as f32),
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
    cx.run_until_parked();
    assert_eq!(at(&view, cx, 0, 0), paper);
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
}

//! 本物の窓の道（クリック・キー・焦点・メニュー）を流すテスト。土台は ppew-ui の testkit（D-160）。

use std::path::PathBuf;

use crate::annotate_ui::Tool;
use crate::screen::ToolTab;
use crate::testkit::Win;
use crate::{PdfApp, State, settings};

/// テストごとの空のフォルダ。
fn desk(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ppew-pdf-win-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 1ページの文書を開いた窓。覚えておくことは `dir` に置く。
fn opened(name: &str) -> (Win<PdfApp>, PathBuf) {
    let dir = desk(name);
    let path = dir.join("a.pdf");
    std::fs::write(&path, crate::page_view::tests::tiny_pdf()).unwrap();
    let settings_dir = dir.clone();
    let win = Win::open(1280., 800., move |_, cx| {
        let mut app = PdfApp::new(Some(path.clone()), cx);
        app.use_settings(settings_dir, Some(&path));
        app
    });
    assert!(win.read(|v| matches!(v.state, State::Ready(_))));
    (win, dir)
}

#[test]
fn window_start_screen_lists_recent_files() {
    let dir = desk("start");
    let path = dir.join("old.pdf");
    std::fs::write(&path, b"%PDF-1.4").unwrap();
    settings::add_recent(&dir, &path);
    let settings_dir = dir.clone();
    let mut win = Win::open(1280., 800., move |_, cx| {
        let mut app = PdfApp::new(None, cx);
        app.use_settings(settings_dir, None);
        app
    });
    for id in ["start-open", "start-merge", "recent-0"] {
        assert!(win.shown(id), "{id}");
    }
    win.press("start-merge");
    assert!(win.shown("merge-add"));
    win.keys("escape");
    assert!(!win.shown("merge-add"));
}

#[test]
fn window_sides_start_closed_and_are_remembered() {
    let (mut win, dir) = opened("sides");
    assert!(!win.shown("left-tab-0") && win.read(|v| !v.panels.right));
    win.press("toggle-left");
    win.press("toggle-right");
    assert!(win.shown("left-tab-0") && win.shown("page-row-0"));
    assert_eq!(settings::panels(&dir), (true, true));
    assert_eq!(settings::recent(&dir), vec![dir.join("a.pdf")]);
}

#[test]
fn window_tool_tabs_and_reader_mode() {
    let (mut win, _dir) = opened("tabs");
    win.press(&format!("annot-tool-{}", Tool::Square as usize));
    assert_eq!(win.read(|v| v.annot.tool), Some(Tool::Square));
    win.press("tool-select");
    assert_eq!(win.read(|v| v.annot.tool), None);
    win.press(&format!("annot-tool-{}", Tool::Stamp as usize));
    win.press("annot-stamp-1");
    assert_eq!(win.read(|v| v.annot.stamp), 1);
    win.press("tab-page");
    assert_eq!(win.read(|v| v.tool_tab), ToolTab::Page);
    assert!(win.shown("page-op-0") && win.shown("page-split") && win.shown("page-row-0"));
    assert_eq!(win.read(|v| v.annot.tool), None);
    win.press("tab-sign");
    assert!(win.shown("sign-cert-start") && win.shown("sign-register"));
    win.press("tab-text");
    assert!(win.read(|v| v.text.on));
    win.press("tab-ocr");
    assert!(win.read(|v| !v.text.on && v.ocr.open));
    win.press("mode-read");
    assert!(!win.shown("tab-annot") && win.shown("toggle-left") && win.shown("mode-0"));
    win.press("mode-edit");
    assert!(win.shown("tab-annot"));
}

#[test]
fn window_file_menu_palette_and_search_by_keys() {
    let (mut win, _dir) = opened("menu");
    win.press("tb-file");
    assert!(win.shown("fl-0") && win.shown("fr-0") && win.shown("fl-1"));
    win.keys("escape");
    assert!(!win.shown("fl-0"));
    win.press("search-hint");
    assert!(win.read(|v| v.palette.is_some()));
    win.keys("escape");
    assert!(win.read(|v| v.palette.is_none()));
    win.keys("secondary-f");
    assert!(win.shown("search-field") && win.shown("search-next"));
}

#[test]
fn window_buttons_say_why_nothing_happened() {
    let (mut win, _dir) = opened("why");
    win.press("tab-form");
    win.press("form-prev");
    assert_eq!(
        win.read(|v| v.annot.status),
        Some("この PDF には記入できる欄がありません")
    );
    win.press("tab-page");
    win.press("page-op-2");
    assert_eq!(win.read(|v| v.annot.status), Some("先頭のページです"));
    win.press("page-op-3");
    assert_eq!(win.read(|v| v.annot.status), Some("最後のページです"));
}

#[test]
fn window_annotation_memo_numbers_colors_and_list_survive_save() {
    let (mut win, dir) = opened("annot-panel");
    win.press("toggle-right");
    win.press(&format!("annot-tool-{}", Tool::Square as usize));
    let area = win.read(|v| v.canvas_bounds.get()).unwrap();
    // ページは 40×20 pt で、表示の上端近くの中央にある。
    let at =
        |dx: f32, y: f32| gpui::point(area.center().x + gpui::px(dx), area.origin.y + gpui::px(y));
    win.drag(at(-15., 17.), at(15., 27.));
    win.press("tool-select");
    assert!(win.shown("ann-row-0"));
    win.press("ann-row-0");
    assert_eq!(win.read(|v| v.annot.selected), Some(0));
    // 紺（PALETTE の 5 番目から数えて 6 個目）。
    win.press("ann-color-5");
    win.press("ann-memo");
    win.typ("ab");
    win.keys("enter");
    win.typ("c");
    win.keys("escape");
    win.press("ann-w-num");
    win.keys("backspace backspace backspace");
    win.typ("7");
    win.keys("enter");
    win.press("ann-o-num");
    win.keys("backspace backspace backspace");
    win.typ("40");
    // 確定せずに保存しても入る。
    win.keys("secondary-s");
    win.settle();
    let data = std::fs::read(dir.join("a.pdf")).unwrap();
    let limits = ppew_pdfcore::load::Limits::default();
    let saved = ppew_pdfcore::save::load_annotations(&data, &limits).unwrap();
    let a = &saved[0].value;
    assert_eq!(a.contents, "ab\nc");
    assert_eq!(a.color, [0.122, 0.247, 0.561]);
    let st = a.style.unwrap();
    assert_eq!((st.width, st.opacity), (7.0, 0.4));
    assert!(!a.author.is_empty() || std::env::var("USER").is_err());
    assert!(crate::annotate_ui::date_label(&a.modified).is_some());
}

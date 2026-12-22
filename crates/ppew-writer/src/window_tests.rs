//! 本物の窓の道（クリック・キー・焦点・メニュー）を流すテスト。土台は ppew-ui の testkit（D-160）。

use gpui::{Pixels, Point, point, px};
use ppew_wml::edit::Pos;

use crate::WriterApp;
use crate::flow_tests::Desk;
use crate::page_view::PX_PER_PT;
use crate::screen::Menu;
use crate::testkit::Win;
use crate::ui_layout::SideTab;

/// 文書を開いた窓。`_desk` は一時ファイルの持ち主。
struct App {
    win: Win<WriterApp>,
    _desk: Desk,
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
        Self { win, _desk: desk }
    }

    fn text(&self) -> String {
        self.read(|v| v.open.as_ref().unwrap().input.text())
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

#[test]
fn a_toolbar_button_works_in_one_press_while_a_menu_is_open() {
    let mut a = App::new("menu-bar", "あ");
    a.press("tb-insert");
    assert!(a.read(|v| v.menu == Some(Menu::Insert)));
    assert!(a.shown("in-0"));
    a.press("tb-page");
    assert!(a.read(|v| v.menu.is_none() && v.side == Some(SideTab::Page)));
}

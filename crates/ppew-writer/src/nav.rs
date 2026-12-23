//! 矢印・Home/End・PageUp/Down などのキャレット移動。行は画面の折り返しで数える。

use gpui::{Context, Modifiers};
use ppew_wml::edit::Pos;

use crate::page_view::PX_PER_PT;
use crate::text_input::Key;
use crate::{Open, WriterApp};

/// PageUp・PageDown で飛ぶ行を数えるための、1行のおおよその高さ（pt）。
const LINE_PT: f32 = 18.0;

impl Open {
    /// `delta` 行下（負は上）へ。行の位置が分からない・表を飛び越えるときは false（段落単位の移動に任せる）。
    pub(crate) fn move_lines(&mut self, delta: isize, shift: bool) -> bool {
        let head = self.input.head();
        let goal = self.goal.filter(|g| g.0 == head).map(|g| g.1);
        let Some((to, x)) = self
            .caret_map()
            .and_then(|m| m.line_move(head, delta, goal))
        else {
            return false;
        };
        let jumps = self.input.crosses_object(head.block, to.block);
        if jumps && !shift && delta.abs() == 1 {
            return false;
        }
        self.goal = Some((to, x));
        self.input.click(to, shift);
        true
    }

    /// 表示の行の頭・末尾へ。
    pub(crate) fn move_line_edge(&mut self, end: bool, shift: bool) -> bool {
        let head: Pos = self.input.head();
        let Some(to) = self.caret_map().and_then(|m| m.line_edge(head, end)) else {
            return false;
        };
        self.input.click(to, shift);
        true
    }
}

impl WriterApp {
    /// 本文のキャレットを動かすキー。受け取ったら true。
    // mutants: untested — キーの配線（移動は Open・TextInput、通しは window_tests）
    pub(crate) fn nav_key(&mut self, key: &str, m: Modifiers, cx: &mut Context<Self>) -> bool {
        if self.reader.on || self.open.is_none() {
            return false;
        }
        let mac = cfg!(target_os = "macos");
        let word = if mac { m.alt } else { m.control };
        let doc = if mac { m.platform } else { m.control };
        let plain = !m.alt && !m.control && !m.platform;
        let shift = m.shift;
        let right = matches!(key, "right" | "end" | "down" | "pagedown" | "delete");
        let page = (f32::from(self.scroll.bounds().size.height)
            / (LINE_PT * PX_PER_PT * self.page_scale))
            .max(1.0) as isize;
        match key {
            "left" | "right" if word => self.act(cx, |t| t.move_word(right, shift)),
            "backspace" | "delete" if word => self.act(cx, |t| t.delete_word(right)),
            "home" | "end" if doc => self.act(cx, |t| t.move_doc(right, shift)),
            "up" | "down" if mac && m.platform => self.act(cx, |t| t.move_doc(right, shift)),
            "left" | "right" if mac && m.platform => self.line_end(right, shift, cx),
            "home" | "end" if plain => self.line_end(right, shift, cx),
            "up" | "down" | "pageup" | "pagedown" if plain => {
                let n = if key.starts_with("page") { page } else { 1 };
                let delta = if right { n } else { -n };
                let fallback = match key {
                    "up" => Some(Key::Up),
                    "down" => Some(Key::Down),
                    _ => None,
                };
                let moved = self.moved(cx, |o| o.move_lines(delta, shift));
                if let (false, Some(k)) = (moved, fallback) {
                    self.act(cx, |t| t.key(k, shift));
                }
            }
            _ => return false,
        }
        true
    }

    fn line_end(&mut self, end: bool, shift: bool, cx: &mut Context<Self>) {
        if !self.moved(cx, |o| o.move_line_edge(end, shift)) {
            let k = if end { Key::End } else { Key::Home };
            self.act(cx, |t| t.key(k, shift));
        }
    }

    /// 配置を使う移動。動いたらキャレットを追う。
    fn moved(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Open) -> bool) -> bool {
        let Some(o) = self.open.as_mut() else {
            return false;
        };
        o.input.clear_notice();
        if o.input.marked_utf16().is_some() || !f(o) {
            return false;
        }
        self.follow = true;
        self.follow_section();
        cx.notify();
        true
    }
}

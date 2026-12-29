//! 窓にクリックとキーを流すテストの土台（D-160）。画面の許可は要らず、窓も画面には出ない。
//! 通常のビルドに入れないため、ppew-ui のモジュールにはせず、使うアプリがテストの時だけ取り込む:
//!
//! ```ignore
//! #[cfg(test)]
//! #[path = "../../ppew-ui/testkit/window.rs"]
//! mod testkit;
//! ```
//!
//! アプリの Cargo.toml の dev-dependencies に gpui の `test-support` が要る。
//! 要素の場所は `button::button` に渡した id で探す（`("in", 3)` は `in-3`）。
//! ほかの要素は `.debug_selector(|| "名前".into())` を付ける。
//! 見た目（描く順番・色）は確かめられない。
#![allow(dead_code)]

use gpui::{
    Bounds, Context, Entity, EntityInputHandler, Keystroke, Modifiers, MouseButton, Pixels, Point,
    Render, Role, SharedString, TestAppContext, VisualTestContext, Window, point, px, size,
};

/// 描き終わるまでの描画の上限（これを超えて描き続けるのは不具合）。
const MAX_FRAMES: usize = 500;

pub struct Spoken(pub Vec<(Role, SharedString)>);

impl Spoken {
    #[track_caller]
    pub fn has(&self, role: Role, name: &str) {
        assert!(
            self.0.iter().any(|(r, n)| *r == role && n.as_ref() == name),
            "{role:?} {name} が無い: {:?}",
            self.0
        );
    }
}

pub struct Win<V> {
    pub view: Entity<V>,
    pub cx: VisualTestContext,
}

impl<V: Render + 'static> Win<V> {
    /// `w`×`h` の窓を開き、描き終わるまで進める。
    pub fn open(w: f32, h: f32, build: impl FnOnce(&mut Window, &mut Context<V>) -> V) -> Self {
        let mut app = TestAppContext::single();
        let handle = app.open_window(size(px(w), px(h)), build);
        let view = handle.root(&mut app).unwrap();
        let cx = VisualTestContext::from_window(handle.into(), &app);
        let mut win = Self { view, cx };
        win.settle();
        win
    }

    /// 裏の仕事と、頼まれた次の描画を、無くなるまで進める。
    pub fn settle(&mut self) {
        for _ in 0..MAX_FRAMES {
            self.cx.run_until_parked();
            if self.cx.update(|w, cx| w.simulate_next_frame(cx)) == 0 {
                return;
            }
        }
        panic!("描画が終わらない");
    }

    /// 描き直して、付いた役割と名前を集める。固定版の GPUI のテストの窓は読み上げの木を作らないので、
    /// `ppew_ui::a11y::named` の記録を読む。空の名前があれば失敗。
    #[track_caller]
    pub fn spoken(&mut self) -> Spoken {
        let seen = ppew_ui::a11y::capture(|| {
            self.update(|_, w, _| w.refresh());
        });
        assert!(seen.iter().all(|(_, n)| !n.trim().is_empty()), "{seen:?}");
        Spoken(seen)
    }

    pub fn read<R>(&self, f: impl FnOnce(&V) -> R) -> R {
        self.view.read_with(&self.cx, |v, _| f(v))
    }

    /// 画面を通さずに状態を作る（準備だけに使う）。
    pub fn update<R>(&mut self, f: impl FnOnce(&mut V, &mut Window, &mut Context<V>) -> R) -> R {
        let out = self.view.update_in(&mut self.cx, f);
        self.settle();
        out
    }

    /// 最後の描画での要素の場所。出ていなければ `None`。
    pub fn find(&mut self, id: &str) -> Option<Bounds<Pixels>> {
        // GPUI が `&'static str` しか受けない。
        self.cx.debug_bounds(String::from(id).leak())
    }

    pub fn shown(&mut self, id: &str) -> bool {
        self.find(id).is_some()
    }

    /// 要素の真ん中を1回押す。窓の外にあれば失敗。
    #[track_caller]
    pub fn press(&mut self, id: &str) {
        let Some(b) = self.find(id) else {
            panic!("{id} が出ていない");
        };
        let view = self.cx.update(|w, _| w.viewport_size());
        let at = b.center();
        assert!(
            Bounds::new(Point::default(), view).contains(&at),
            "{id} が窓の外にある: {b:?}"
        );
        self.press_at(at);
    }

    pub fn press_at(&mut self, at: Point<Pixels>) {
        self.press_with(at, Modifiers::default());
    }

    pub fn press_with(&mut self, at: Point<Pixels>, modifiers: Modifiers) {
        self.cx.simulate_mouse_move(at, None, modifiers);
        self.cx
            .simulate_mouse_down(at, MouseButton::Left, modifiers);
        // 押している間に描き直しても、離した所で効くこと。
        self.settle();
        self.cx.simulate_mouse_up(at, MouseButton::Left, modifiers);
        self.settle();
    }

    /// 左で押したまま動かして離す。
    pub fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        let (none, left) = (Modifiers::default(), MouseButton::Left);
        self.cx.simulate_mouse_move(from, None, none);
        self.cx.simulate_mouse_down(from, left, none);
        self.settle();
        for part in [0.5, 1.0] {
            let at = from + point((to.x - from.x) * part, (to.y - from.y) * part);
            self.cx.simulate_mouse_move(at, left, none);
            self.settle();
        }
        self.cx.simulate_mouse_up(to, left, none);
        self.settle();
    }

    /// 空白で区切ったキー（`"secondary-f escape"`。`secondary` は macOS では ⌘）。
    pub fn keys(&mut self, keys: &str) {
        for k in keys.split(' ') {
            self.cx.simulate_keystrokes(k);
            self.settle();
        }
    }

    /// 1文字ずつキーで打つ。
    pub fn typ(&mut self, text: &str) {
        for c in text.chars() {
            let k = Keystroke {
                key: c.to_lowercase().collect(),
                key_char: Some(c.to_string()),
                ..Default::default()
            };
            self.cx.update(|w, cx| w.dispatch_keystroke(k, cx));
            self.settle();
        }
    }
}

impl<V: Render + EntityInputHandler + 'static> Win<V> {
    /// 変換中の姿を順に渡す（OS の IME の代わりに、窓が受ける入口をじかに呼ぶ）。
    pub fn compose(&mut self, steps: &[&str]) {
        for s in steps {
            self.update(|v, w, cx| v.replace_and_mark_text_in_range(None, s, None, w, cx));
        }
    }

    /// 変換を確定する。
    pub fn confirm(&mut self, text: &str) {
        self.update(|v, w, cx| v.replace_text_in_range(None, text, w, cx));
    }
}

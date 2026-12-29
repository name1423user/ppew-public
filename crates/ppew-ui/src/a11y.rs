//! 読み上げソフト（AccessKit）に役割と名前を伝える。
//!
//! GPUI は `id` と `role` の両方がある要素だけを木に載せる。文字の子は名前にならないので、
//! 押す部品と欄には `named` で名前を付ける。`id` は先祖の `id` との組で同じ画面に1つにする。
//! 固定版の GPUI のテストの窓は木を作らないので、テストは付けた名前の記録（`capture`）を読む。

use std::cell::RefCell;

use gpui::{Role, SharedString, StatefulInteractiveElement};

thread_local! {
    /// `capture` の間だけ `Some`。
    static SEEN: RefCell<Option<Vec<(Role, SharedString)>>> = const { RefCell::new(None) };
}

/// 役割と名前を付ける。後から `.role(..)`・`.aria_label(..)` で上書きすると記録と食い違うので、ここで決める。
pub fn named<E: StatefulInteractiveElement>(el: E, role: Role, name: impl Into<SharedString>) -> E {
    let name = name.into();
    SEEN.with_borrow_mut(|seen| {
        if let Some(seen) = seen {
            seen.push((role, name.clone()));
        }
    });
    el.role(role).aria_label(name)
}

/// `f` の間に組んだ要素の役割と名前（テスト用）。
pub fn capture(f: impl FnOnce()) -> Vec<(Role, SharedString)> {
    SEEN.set(Some(Vec::new()));
    f();
    SEEN.take().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{button, menu, panel, side, theme};
    use gpui::Element;

    #[test]
    fn shared_parts_have_role_and_name() {
        let app = theme::SLIDES;
        let seen = capture(|| {
            let toggle = side::toggle("t", "見開き", true, app);
            assert_eq!(toggle.a11y_role(), Some(Role::Switch));
            assert_eq!(side::tab("a", "紙", true, app).a11y_role(), Some(Role::Tab));
            assert_eq!(
                menu::menu_row("m", "開く", "").a11y_role(),
                Some(Role::MenuItem)
            );
            assert_eq!(
                side::drop("d", "書体", "游ゴシック", app).a11y_role(),
                Some(Role::ComboBox)
            );
            let plain = button::primary("p", "保存", app);
            assert_eq!(plain.a11y_role(), Some(Role::Button));
            panel::named_button("add", "シートを追加", "＋");
        });
        let names: Vec<&str> = seen.iter().map(|(_, n)| n.as_ref()).collect();
        assert_eq!(
            names,
            ["見開き", "紙", "開く", "書体", "保存", "シートを追加"]
        );
    }
}

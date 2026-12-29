//! コマンド検索（⌘K / Ctrl+K）のアプリに依らない部分: あいまい検索・候補の並べ方・一覧の描画。
//!
//! コマンドの種類・一覧・使えるかどうかはアプリ側（Slides は `ppew_slides::command_palette`）。
//! 描画以外はウィンドウなしでテストできる。

use std::rc::Rc;

use crate::a11y::named;
use gpui::{Context, Deferred, MouseButton, Role, Window, deferred, div, prelude::*, px};

use crate::icon::{self, icon};
use crate::menu::float_shadow;
use crate::theme::{self, AppColor};

/// 一覧の1件。`command` はアプリ側のコマンド。`keywords` は名前に無い言い換え（空白区切り）。
#[derive(Clone, Debug, PartialEq)]
pub struct Entry<C> {
    pub command: C,
    pub name: String,
    pub keywords: &'static str,
    /// ショートカットの表示（無ければ空）。
    pub shortcut: &'static str,
}

/// 比べるための形（英字は小文字、全角の英数字は半角）。
pub(crate) fn norm(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            c => c,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// 1語の当たり方（小さいほど良い）。当たらなければ `None`。
fn word_score(word: &str, name: &str, keywords: &str) -> Option<usize> {
    if name == word {
        return Some(0);
    }
    if name.starts_with(word) {
        return Some(1);
    }
    if let Some(p) = name.find(word) {
        return Some(2 + p.min(60) / 3);
    }
    if keywords.split_whitespace().any(|k| k.starts_with(word)) {
        return Some(25);
    }
    if keywords.contains(word) {
        return Some(30);
    }
    // 名前の中に順に現れる（「左揃」→「左右中央揃え」など）
    let mut it = name.chars();
    word.chars().all(|c| it.any(|n| n == c)).then_some(40)
}

/// 検索語に当たる項目の番号を、良い順に返す（同点は登録順）。空なら全部を登録順に。
pub fn search<C>(entries: &[Entry<C>], query: &str) -> Vec<usize> {
    let q = norm(query);
    let words: Vec<&str> = q.split_whitespace().collect();
    let mut hits: Vec<(usize, usize)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let (name, kw) = (norm(&e.name), norm(e.keywords));
            words
                .iter()
                .map(|w| word_score(w, &name, &kw))
                .sum::<Option<usize>>()
                .map(|s| (s, i))
        })
        .collect();
    hits.sort();
    hits.into_iter().map(|(_, i)| i).collect()
}

/// コマンド検索を開いている間の状態。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Palette {
    /// 候補（`entries` の番号）と、選んでいる行。
    pub results: Vec<usize>,
    pub selected: usize,
    /// `update_quick` が一覧の前と後ろに足した件数。
    quick: (usize, usize),
}

impl Palette {
    pub fn update<C>(&mut self, entries: &[Entry<C>], query: &str) {
        self.results = search(entries, query);
        self.selected = 0;
    }

    /// `update` に、打った文字から作った候補（`quick`）を足す。`top` は機能より先、`bottom` は後ろに並ぶ。
    /// 前に足した分は `entries` から取り除く。
    pub fn update_quick<C: Clone>(
        &mut self,
        entries: &mut Vec<Entry<C>>,
        top: Vec<Entry<C>>,
        bottom: Vec<Entry<C>>,
        query: &str,
    ) {
        entries.truncate(entries.len() - self.quick.1);
        entries.drain(..self.quick.0);
        self.quick = (top.len(), bottom.len());
        let found = search(entries, query);
        let base = entries.len();
        entries.splice(0..0, top);
        entries.extend(bottom);
        let top = self.quick.0;
        self.results = (0..top)
            .chain(found.into_iter().map(|i| i + top))
            .chain(top + base..entries.len())
            .collect();
        self.selected = 0;
    }

    /// ↑↓ で選ぶ行を動かす（端で回る）。
    pub fn step(&mut self, down: bool) {
        let n = self.results.len();
        if n == 0 {
            return;
        }
        self.selected = if down {
            (self.selected + 1) % n
        } else {
            (self.selected + n - 1) % n
        };
    }

    pub fn chosen(&self) -> Option<usize> {
        self.results.get(self.selected).copied()
    }
}

/// ⌘K / Ctrl+K か。
pub fn is_palette_key(key: &str, secondary: bool, shift: bool) -> bool {
    key == "k" && secondary && !shift
}

/// 候補を何件まで並べるか。
const MAX_ROWS: usize = 10;

/// 選んだ行が見えるように、並べ始める行。
fn first_row(selected: usize) -> usize {
    selected.saturating_sub(MAX_ROWS - 1)
}

/// 古い呼び方。新しい画面は `window_view`。UI-2〜5 で消す。
pub fn view<V: 'static, C: Copy + 'static>(
    palette: &Palette,
    entries: &[Entry<C>],
    why: impl Fn(C) -> Option<&'static str>,
    input: impl IntoElement,
    on_pick: impl Fn(&mut V, C, &mut Window, &mut Context<V>) + 'static,
    on_close: impl Fn(&mut V, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> gpui::Div {
    let neutral = AppColor {
        accent: theme::TEXT,
        tint: theme::HOVER,
    };
    overlay(
        palette,
        entries,
        neutral,
        |_| None,
        why,
        input,
        on_pick,
        move |v, _, cx| on_close(v, cx),
        cx,
    )
}

/// 画面の上に重ねるコマンド検索（`shell::root()` の子として足す）。外を押すと `on_close`、行を押すと `on_pick`。
/// `glyph` は行のアイコン、`why` は使えない理由（ショートカットの代わりに出す）。
/// `input` は検索語の入力欄（アプリの1行の入力）。↑↓・Enter・Esc は入力欄を持つアプリが受ける。
#[allow(clippy::too_many_arguments)]
pub fn window_view<V: 'static, C: Copy + 'static>(
    palette: &Palette,
    entries: &[Entry<C>],
    app: AppColor,
    glyph: impl Fn(C) -> Option<&'static str>,
    why: impl Fn(C) -> Option<&'static str>,
    input: impl IntoElement,
    on_pick: impl Fn(&mut V, C, &mut Window, &mut Context<V>) + 'static,
    on_close: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> Deferred {
    deferred(overlay(
        palette, entries, app, glyph, why, input, on_pick, on_close, cx,
    ))
    .with_priority(2)
}

#[allow(clippy::too_many_arguments)]
fn overlay<V: 'static, C: Copy + 'static>(
    palette: &Palette,
    entries: &[Entry<C>],
    app: AppColor,
    glyph: impl Fn(C) -> Option<&'static str>,
    why: impl Fn(C) -> Option<&'static str>,
    input: impl IntoElement,
    on_pick: impl Fn(&mut V, C, &mut Window, &mut Context<V>) + 'static,
    on_close: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> gpui::Div {
    let on_pick = Rc::new(on_pick);
    let mut list = named(div().id("palette-list"), Role::ListBox, "機能の候補")
        .flex()
        .flex_col()
        .p(px(6.));
    if palette.results.is_empty() {
        list = list.child(
            div()
                .px(px(10.))
                .py(px(11.))
                .text_size(px(12.))
                .text_color(theme::TEXT_MUTED)
                .child("該当する機能がありません。別の言葉で探してください。"),
        );
    }
    let start = first_row(palette.selected);
    for (row, &i) in palette
        .results
        .iter()
        .enumerate()
        .skip(start)
        .take(MAX_ROWS)
    {
        let Some(e) = entries.get(i) else {
            continue;
        };
        let why = why(e.command);
        let cmd = e.command;
        let pick = on_pick.clone();
        let selected = row == palette.selected;
        let mark = div()
            .flex_none()
            .size(px(16.))
            .when_some(glyph(cmd), |d, g| {
                d.child(icon(
                    g,
                    16.,
                    if selected {
                        app.accent
                    } else {
                        theme::TEXT_MUTED
                    },
                ))
            });
        let name = e.name.clone();
        list = list.child(
            named(div().id(("palette-row", row)), Role::ListBoxOption, name)
                .aria_selected(selected)
                .aria_description(why.unwrap_or(e.shortcut))
                .group("palette-row")
                .h(px(40.))
                .px(px(10.))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(10.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(selected, |d| d.bg(app.tint))
                .hover(|s| s.bg(theme::HOVER))
                .on_click(cx.listener(move |v, _, window, cx| pick(v, cmd, window, cx)))
                .child(mark)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.))
                        .text_color(if why.is_some() {
                            theme::muted_on(selected)
                        } else {
                            theme::TEXT
                        })
                        .group_hover("palette-row", |s| s.text_color(theme::TEXT))
                        .child(e.name.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(11.))
                        .text_color(theme::muted_on(selected))
                        .group_hover("palette-row", |s| s.text_color(theme::TEXT))
                        .child(why.unwrap_or(e.shortcut)),
                ),
        );
    }
    let backdrop = div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |v, _, window, cx| {
                window.prevent_default();
                on_close(v, window, cx);
            }),
        );
    backdrop.flex().justify_center().items_start().child(
        named(div().id("palette"), Role::Dialog, "機能を検索")
            .mt(px(96.))
            .w(px(600.))
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(theme::BORDER)
            .bg(theme::PANEL)
            .shadow(float_shadow())
            .font_family(theme::UI_FONT)
            .text_color(theme::TEXT)
            .overflow_hidden()
            // 中を押しても閉じない
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(
                div()
                    .px(px(16.))
                    .h(px(48.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .border_b_1()
                    .border_color(theme::BORDER)
                    .text_size(px(13.))
                    .child(icon(icon::SEARCH, 16., theme::TEXT_MUTED))
                    .child(div().flex_1().min_w_0().child(input)),
            )
            .child(list),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(items: &[(&str, &'static str)]) -> Vec<Entry<usize>> {
        items
            .iter()
            .enumerate()
            .map(|(i, (name, keywords))| Entry {
                command: i,
                name: (*name).into(),
                keywords,
                shortcut: "",
            })
            .collect()
    }

    #[test]
    fn word_score_tiers() {
        assert_eq!(word_score("左揃え", "左揃え", ""), Some(0));
        assert_eq!(word_score("左", "左揃え", ""), Some(1));
        // 名前の途中: 2 + バイト位置 / 3（60 で頭打ち）
        assert_eq!(word_score("揃え", "左揃え", ""), Some(3));
        assert_eq!(word_score("b", "aaaaaab", ""), Some(4));
        let far = format!("{}b", "a".repeat(100));
        assert_eq!(word_score("b", &far, ""), Some(22));
        assert_eq!(word_score("pdf", "書き出し", "保存 pdf"), Some(25));
        assert_eq!(word_score("df", "書き出し", "保存 pdf"), Some(30));
        assert_eq!(word_score("左揃", "左右中央揃え", ""), Some(40));
        assert_eq!(word_score("揃左", "左右中央揃え", ""), None);
    }

    #[test]
    fn norm_folds_width_and_case() {
        assert_eq!(norm("ＰＤＦ"), "pdf");
        assert_eq!(norm("Ａｂ１！～"), "ab1!~");
        assert_eq!(norm("PDF 書き出し"), "pdf 書き出し");
    }

    #[test]
    fn search_orders_by_score_then_registration() {
        let e = entries(&[
            ("右揃え", ""),
            ("揃うえ", ""),
            ("揃える", ""),
            ("書き出し", "揃え"),
            ("揃え", ""),
            ("x揃え", ""),
            ("保存", "左揃え"),
            ("左揃え", ""),
        ]);
        // 完全一致 < 先頭 < 途中（位置の近い順、同点は登録順）< 言い換えの先頭 < 言い換えの途中 < 順に現れる
        assert_eq!(search(&e, "揃え"), [4, 2, 5, 0, 7, 3, 6, 1]);
        assert_eq!(search(&e, "ＸＡ揃え"), Vec::<usize>::new());
        assert_eq!(search(&e, "X揃え"), [5]);
        // 全部の語に当たるものだけ
        assert_eq!(search(&e, "揃え 右"), [0]);
        assert_eq!(search(&e, ""), [0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(search(&e, "  "), [0, 1, 2, 3, 4, 5, 6, 7]);
        assert!(search(&e, "ぬぬ").is_empty());
    }

    #[test]
    fn palette_selection_moves() {
        let e = entries(&[("左揃え", ""), ("右揃え", ""), ("中央揃え", "")]);
        let mut p = Palette::default();
        p.update(&e, "揃え");
        assert_eq!(p.results.len(), 3);
        assert_eq!(p.chosen(), p.results.first().copied());
        p.step(false);
        assert_eq!(p.selected, 2);
        p.step(true);
        assert_eq!(p.selected, 0);
        p.step(true);
        assert_eq!(p.selected, 1);
        assert_eq!(p.chosen(), p.results.get(1).copied());
        p.update(&e, "ぬぬ");
        assert_eq!(p.selected, 0);
        p.step(true);
        p.step(false);
        assert_eq!(p.chosen(), None);
        assert!(is_palette_key("k", true, false));
        assert!(!is_palette_key("k", false, false));
        assert!(!is_palette_key("k", true, true));
        assert!(!is_palette_key("j", true, false));
    }

    #[test]
    fn update_quick_replaces_extras_around_the_commands() {
        let mut e = entries(&[("左揃え", ""), ("右揃え", "")]);
        let extra = |n: &str| entries(&[(n, "")]);
        let mut p = Palette::default();
        p.update_quick(&mut e, extra("上"), extra("下"), "右");
        let names = |e: &[Entry<usize>], p: &Palette| -> Vec<String> {
            p.results.iter().map(|&i| e[i].name.clone()).collect()
        };
        assert_eq!(names(&e, &p), ["上", "右揃え", "下"]);
        p.update_quick(&mut e, Vec::new(), Vec::new(), "");
        assert_eq!(names(&e, &p), ["左揃え", "右揃え"]);
        assert_eq!(e.len(), 2);
    }

    #[test]
    fn first_row_keeps_selected_visible() {
        assert_eq!(first_row(0), 0);
        assert_eq!(first_row(MAX_ROWS - 1), 0);
        assert_eq!(first_row(MAX_ROWS), 1);
        assert_eq!(first_row(MAX_ROWS + 5), 6);
    }
}

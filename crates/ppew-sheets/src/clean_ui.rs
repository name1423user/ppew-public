//! データの掃除の画面（UX-08、AC-036）。調べる・選ぶ・直すの状態と、右の欄・表の中の印。
//! 中身は `ppew_sml` の `clean_scan` / `apply_clean`。直し方は覚えない。

use gpui::{Context, FontWeight, div, prelude::*, px};
use ppew_sml::{Candidate, CellRange, CleanKind};
use ppew_ui::button::button;
use ppew_ui::{icon, notice};

use crate::grid::col_name;
use crate::sheet_view::{Book, GridPlan};
use crate::ui_layout::Rect;
use crate::{SheetsApp, disabled, theme};

/// 1つの種類で欄に並べる件数の上限（超えた分もまとめて選んで直せる）。
const SHOWN: usize = 50;
/// 表の中の印の地と枠（白いセルの上。黒い文字が読める薄さ）。
const ON_FILL: u32 = 0xd6f0df;
const OFF_FILL: u32 = 0xfff0c2;
const DEL_FILL: u32 = 0xffdcdc;
const DEL_LINE: u32 = 0xb3261e;

const KINDS: [CleanKind; 4] = [
    CleanKind::Date,
    CleanKind::Number,
    CleanKind::Space,
    CleanKind::DuplicateRow,
];

/// 種類の名前と、直すと何が起きるか。
fn kind_text(k: CleanKind) -> (&'static str, &'static str) {
    match k {
        CleanKind::Date => ("文字の日付", "日付にします"),
        CleanKind::Number => (
            "文字の数字",
            "数にします（「冊」などの単位は消えます。頭の0は残します）",
        ),
        CleanKind::Space => ("余分な空白", "前後と連続の空白を除きます（␣ □ が空白）"),
        CleanKind::DuplicateRow => ("同じ行", "下の方の行を削除します"),
    }
}

/// 候補1件と、選んだかどうか。
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub cand: Candidate,
    pub on: bool,
    /// 読み方が2つある日付で選んだ方。
    pub choice: Option<usize>,
}

impl Item {
    /// 読み方を選ぶまで直せない。
    fn waits(&self) -> bool {
        self.cand.after.len() > 1 && self.choice.is_none()
    }

    /// 直す時に渡す形（読み方は選んだ1つにする）。
    fn pick(&self) -> Candidate {
        let mut c = self.cand.clone();
        if let Some(a) = self.choice.and_then(|i| c.after.get(i)).cloned() {
            c.after = vec![a];
        }
        c
    }
}

/// 開いている掃除の欄。
#[derive(Debug, Clone, PartialEq)]
pub struct CleanPanel {
    pub sheet: usize,
    pub range: CellRange,
    pub items: Vec<Item>,
    pub error: Option<String>,
    /// 直前に直した件数。
    pub fixed: Option<usize>,
    /// 調べた時の `Book::edits`（違えば表が変わっている）。
    edits: u64,
}

impl CleanPanel {
    pub fn selected(&self) -> usize {
        self.items.iter().filter(|i| i.on).count()
    }

    fn of(&self, kind: CleanKind) -> impl Iterator<Item = (usize, &Item)> {
        self.items
            .iter()
            .enumerate()
            .filter(move |(_, i)| i.cand.kind == kind)
    }

    /// 種類の中の (件数, 選んだ件数, 読み方を選んでいない件数)。
    fn counts(&self, kind: CleanKind) -> (usize, usize, usize) {
        self.of(kind).fold((0, 0, 0), |(n, on, w), (_, i)| {
            (n + 1, on + usize::from(i.on), w + usize::from(i.waits()))
        })
    }

    pub fn toggle(&mut self, i: usize) {
        if let Some(it) = self.items.get_mut(i)
            && !it.waits()
        {
            it.on = !it.on;
        }
    }

    /// 種類ごと: 選べる物が全部選ばれていれば全部外し、そうでなければ全部選ぶ。
    pub fn toggle_kind(&mut self, kind: CleanKind) {
        let (n, on, waits) = self.counts(kind);
        let to = on < n - waits;
        for it in self.items.iter_mut().filter(|i| i.cand.kind == kind) {
            it.on = to && !it.waits();
        }
    }

    /// 日付の読み方を選ぶ（選ぶと直す対象になる）。
    pub fn choose(&mut self, i: usize, choice: usize) {
        if let Some(it) = self.items.get_mut(i)
            && choice < it.cand.after.len()
        {
            it.choice = Some(choice);
            it.on = true;
        }
    }
}

/// 調べる範囲: 1セルならシート全体（中身が使っている範囲に切る）。
fn scan_range(r: &Rect) -> CellRange {
    let (max_r, max_c) = (1_048_576, 16_384);
    if r.is_single() {
        return (1, 1, max_r, max_c);
    }
    let one = |v: usize, max: i32| i32::try_from(v).map_or(max, |v| v.saturating_add(1).min(max));
    (
        one(r.r0, max_r),
        one(r.c0, max_c),
        one(r.r1, max_r),
        one(r.c1, max_c),
    )
}

fn range_text((r0, c0, r1, c1): CellRange) -> String {
    if (r0, c0, r1, c1) == (1, 1, 1_048_576, 16_384) {
        return "使っている範囲".to_string();
    }
    let at = |r: i32, c: i32| format!("{}{r}", col_name(index(c)));
    format!("{}:{}", at(r0, c0), at(r1, c1))
}

/// 1 始まりの番号を 0 始まりに。
fn index(v: i32) -> usize {
    usize::try_from(v - 1).unwrap_or(0)
}

/// 空白を見える字にする。
fn show_spaces(s: &str) -> String {
    s.replace([' ', '\u{a0}'], "␣")
        .replace('\u{3000}', "□")
        .replace('\t', "⇥")
}

impl Book {
    /// 掃除の欄を開いて調べる（表は変えない）。ほかの道具の欄は閉じる。
    pub fn open_clean(&mut self) {
        if self.reader || self.doc.is_none() {
            return;
        }
        self.leave_field();
        if !self.commit_edit() {
            return;
        }
        self.close_find();
        self.filter = None;
        self.cond.open = false;
        self.valid.open = false;
        self.chart_sel = None;
        self.whatif = None;
        let range = scan_range(&self.sel.rect(self.state.sel));
        self.scan_clean(range, None);
    }

    /// 同じ範囲を表示中のシートで調べ直す。
    pub fn rescan_clean(&mut self) {
        if let Some(p) = &self.clean {
            let range = p.range;
            self.scan_clean(range, None);
        }
    }

    fn scan_clean(&mut self, range: CellRange, fixed: Option<usize>) {
        let sheet = self.active;
        let Some(doc) = &mut self.doc else {
            return;
        };
        let found = doc
            .read(|wb, _| wb.clean_scan(sheet as u32, range))
            .and_then(|r| r);
        // 絞り込みで隠れた行は直さない・消さない
        let found = found.map(|mut v| {
            v.retain(|c| !self.is_filtered(sheet as u32, c.row));
            v
        });
        let (items, error) = match found {
            Ok(v) => (
                v.into_iter()
                    .map(|cand| Item {
                        on: cand.selected,
                        choice: None,
                        cand,
                    })
                    .collect(),
                None,
            ),
            Err(e) => (Vec::new(), Some(e)),
        };
        self.clean = Some(CleanPanel {
            sheet,
            range,
            items,
            error,
            fixed,
            edits: self.edits,
        });
    }

    /// 調べた後に表やシートが変わった。
    pub fn clean_stale(&self) -> bool {
        self.clean
            .as_ref()
            .is_some_and(|p| p.sheet != self.active || p.edits != self.edits)
    }

    /// 選んだ候補を1歩で直して、調べ直す。
    pub fn apply_clean(&mut self) {
        if self.reader || !self.commit_edit() || self.clean_stale() {
            return;
        }
        let Some(p) = &self.clean else {
            return;
        };
        let picks: Vec<Candidate> = p.items.iter().filter(|i| i.on).map(Item::pick).collect();
        let (sheet, range) = (p.sheet as u32, p.range);
        let Some(doc) = &mut self.doc else {
            return;
        };
        if picks.is_empty() {
            return;
        }
        match doc.calc(|wb, _| wb.apply_clean(sheet, range, &picks)) {
            Ok(a) => {
                self.note_applied(&a);
                if a.structure.is_some() {
                    self.changed(&a.warnings);
                } else {
                    self.changed_values(&a);
                }
                self.scan_clean(range, Some(picks.len()));
            }
            Err(e) => {
                if let Some(p) = &mut self.clean {
                    p.error = Some(e);
                }
            }
        }
    }

    /// 表の中で候補のセル（同じ行は行全体）に印を付ける。選んだ物は緑、削除する行は赤、ほかは黄。
    pub(crate) fn clean_marks(&self, plan: &mut GridPlan, view: (f32, f32)) {
        let Some(p) = &self.clean else {
            return;
        };
        if self.reader || self.clean_stale() {
            return;
        }
        let last_col = self.src().cols().saturating_sub(1);
        for it in &p.items {
            let dup = it.cand.kind == CleanKind::DuplicateRow;
            let row = index(it.cand.row);
            let (c0, c1) = if dup {
                (0, last_col)
            } else {
                let c = index(it.cand.col);
                (c, c)
            };
            let (fill, line) = match (it.on, dup) {
                (true, true) => (DEL_FILL, DEL_LINE),
                (true, false) => (ON_FILL, theme::CELL_SELECT),
                (false, _) => (OFF_FILL, theme::UNSUPPORTED_MARK),
            };
            let Some(b) = self.range_box((row, c0, row, c1), line, view) else {
                continue;
            };
            for cell in &mut plan.cells {
                let inside = cell.left >= b.x
                    && cell.left < b.x + b.w
                    && cell.top >= b.y
                    && cell.top < b.y + b.h;
                if inside {
                    cell.bg = fill;
                }
            }
            plan.ref_boxes.push(b);
        }
    }
}

// mutants: untested — GPUI の要素を作るだけ
fn check_box(
    id: (&'static str, usize),
    name: impl Into<gpui::SharedString>,
    mark: &'static str,
) -> gpui::Stateful<gpui::Div> {
    let on = !mark.is_empty();
    ppew_ui::button::button_as(id, gpui::Role::CheckBox, name)
        .aria_toggled(on.into())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(16.))
        .rounded(px(4.))
        .border_color(if on {
            theme::SHEETS.accent
        } else {
            theme::EDGE
        })
        .when(on, |d| d.bg(theme::SHEETS.accent))
        .text_size(px(11.))
        .font_weight(FontWeight::BOLD)
        .text_color(theme::INK)
        .child(mark)
}

fn line(text: impl Into<gpui::SharedString>, color: gpui::Rgba) -> gpui::Div {
    div()
        .text_size(px(11.))
        .text_color(color)
        .child(text.into())
}

impl SheetsApp {
    // mutants: untested — GPUI の要素を作るだけ
    fn clean_button(
        &self,
        id: impl Into<gpui::ElementId>,
        label: impl Into<gpui::SharedString>,
        primary: bool,
        op: fn(&mut Book),
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let make = if primary {
            ppew_ui::button::primary
        } else {
            ppew_ui::button::normal
        };
        make(id, label, theme::SHEETS).on_click(cx.listener(move |v, _, _, cx| v.book_op(op, cx)))
    }

    /// 右の欄の「データの掃除」。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（選び方・直し方は clean_ui と window_tests でテスト済み）
    pub(crate) fn clean_section(
        &self,
        b: &Book,
        p: &CleanPanel,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut sec = div().flex().flex_col().flex_none().gap(px(10.)).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(12.))
                        .font_weight(FontWeight::BOLD)
                        .child("データの掃除"),
                )
                .child(
                    notice::close_button("clean-close", "✕")
                        .on_click(cx.listener(|v, _, _, cx| v.book_op(|b| b.clean = None, cx))),
                ),
        );
        if b.clean_stale() {
            return sec
                .child(line("表かシートが変わりました。", theme::WARN))
                .child(self.clean_button(
                    "clean-rescan",
                    "もう一度調べる",
                    true,
                    Book::rescan_clean,
                    cx,
                ));
        }
        sec = sec.child(line(
            format!("調べた所: {}", range_text(p.range)),
            theme::TEXT_MUTED,
        ));
        if let Some(n) = p.fixed {
            sec = sec.child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(icon::icon(icon::CHECK, 16., theme::OK))
                    .child(
                        line(
                            format!("{n} 件を直しました。元に戻す1回で全部戻ります。"),
                            theme::OK,
                        )
                        .flex_1()
                        .min_w_0(),
                    ),
            );
        }
        if let Some(e) = &p.error {
            return sec
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .child(icon::icon(icon::ERROR, 16., theme::ERROR))
                        .child(line(notice::text(e, true), theme::ERROR).flex_1().min_w_0()),
                )
                .child(self.clean_button(
                    "clean-rescan",
                    "もう一度調べる",
                    false,
                    Book::rescan_clean,
                    cx,
                ));
        }
        if p.items.is_empty() {
            return sec
                .child(
                    div()
                        .debug_selector(|| "clean-empty".into())
                        .text_size(px(12.))
                        .child("直せる候補はありません"),
                )
                .child(line(
                    "文字の日付・文字の数字・余分な空白・同じ行を調べました。",
                    theme::TEXT_MUTED,
                ));
        }
        let selected = p.selected();
        let apply = self.clean_button(
            "clean-apply",
            format!("選んだ {selected} 件を直す"),
            true,
            Book::apply_clean,
            cx,
        );
        sec = sec
            .child(line(
                format!("候補 {} 件。表はまだ変わっていません。", p.items.len()),
                theme::TEXT,
            ))
            .child(if selected == 0 {
                disabled(apply)
            } else {
                apply
            });
        for (k, kind) in KINDS.into_iter().enumerate() {
            let (n, on, waits) = p.counts(kind);
            if n == 0 {
                continue;
            }
            let (name, what) = kind_text(kind);
            let mark = match on {
                0 => "",
                on if on == n => "✓",
                _ => "−",
            };
            let mut group = div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .pt(px(10.))
                .border_t_1()
                .border_color(theme::BORDER)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            check_box(("clean-kind", k), name, mark).on_click(cx.listener(
                                move |v, _, _, cx| {
                                    v.book_op(
                                        |b| {
                                            if let Some(p) = &mut b.clean {
                                                p.toggle_kind(kind);
                                            }
                                        },
                                        cx,
                                    )
                                },
                            )),
                        )
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(12.))
                                .font_weight(FontWeight::BOLD)
                                .child(name),
                        )
                        .child(line(format!("{on} / {n} 件"), theme::TEXT_MUTED)),
                )
                .child(line(what, theme::TEXT_MUTED));
            if waits > 0 {
                group = group.child(line(
                    format!("{waits} 件は読み方を選んでください。"),
                    theme::WARN,
                ));
            }
            for (i, it) in p.of(kind).take(SHOWN) {
                group = group.child(self.clean_item(i, it, cx));
            }
            if n > SHOWN {
                group = group.child(line(
                    format!(
                        "ほか {} 件（上の印でまとめて選べます。表にも印があります）",
                        n - SHOWN
                    ),
                    theme::TEXT_MUTED,
                ));
            }
            sec = sec.child(group);
        }
        sec
    }

    // mutants: untested — GPUI の要素の組み立てとクリックの配線
    fn clean_item(&self, i: usize, it: &Item, cx: &mut Context<Self>) -> gpui::Div {
        let c = &it.cand;
        let (row, col) = (index(c.row), if c.col == 0 { 0 } else { index(c.col) });
        let dup = c.kind == CleanKind::DuplicateRow;
        let at = if dup {
            format!("{}行", c.row)
        } else {
            format!("{}{}", col_name(col), c.row)
        };
        let toggle = check_box(
            ("clean-on", i),
            format!("{at} を直す"),
            if it.on { "✓" } else { "" },
        )
        .on_click(cx.listener(move |v, _, _, cx| {
            v.book_op(
                |b| {
                    if let Some(p) = &mut b.clean {
                        p.toggle(i);
                    }
                },
                cx,
            )
        }));
        let toggle = if it.waits() { disabled(toggle) } else { toggle };
        let shown = |s: &str| match c.kind {
            CleanKind::Space => show_spaces(s),
            _ => s.to_string(),
        };
        let change = if dup {
            div().child(line(
                format!("{}行と同じ → 削除", c.same_as.unwrap_or(0)),
                theme::TEXT,
            ))
        } else {
            let after = match (c.after.len(), it.choice) {
                (1, _) => shown(&c.after[0]),
                (_, Some(k)) => c.after.get(k).cloned().unwrap_or_default(),
                _ => "？".to_string(),
            };
            div()
                .flex()
                .gap(px(6.))
                .min_w_0()
                .child(line(shown(&c.before), theme::TEXT_MUTED).truncate())
                .child(line("→", theme::TEXT_MUTED).flex_none())
                .child(
                    line(after, theme::TEXT)
                        .font_weight(FontWeight::BOLD)
                        .truncate(),
                )
        };
        // 行を押すと、そのセルへ移る。
        let go = button(("clean-go", i), format!("{at} へ移る"))
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .px(px(4.))
            .h(px(24.))
            .rounded(px(4.))
            .hover(|s| s.bg(theme::HOVER))
            .child(line(at, theme::SHEETS.accent).w(px(44.)).flex_none())
            .child(change)
            .on_click(cx.listener(move |v, _, window, cx| {
                v.grid_op(
                    |b, vp| {
                        b.leave_field();
                        if !b.commit_edit() {
                            return;
                        }
                        let fz = b.panes();
                        let src = &*b.sheets[b.active].1;
                        b.state.select(row, col, src, vp, fz);
                        b.sel.collapse();
                    },
                    window,
                    cx,
                )
            }));
        let mut out = div().flex().flex_col().gap(px(4.)).child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(toggle)
                .child(go),
        );
        if c.after.len() > 1 {
            let picks = c.after.iter().enumerate().map(|(k, a)| {
                // 年/月/日 を「M月D日」でも見せて、取り違えないようにする。
                let mut parts = a.split('/').skip(1);
                let (m, d) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
                let on = it.choice == Some(k);
                ppew_ui::button::normal(
                    ("clean-date", i * 2 + k),
                    format!("{m}月{d}日"),
                    theme::SHEETS,
                )
                .h(px(24.))
                .when(on, |d| {
                    d.bg(theme::SELECT_FILL).border_color(theme::SELECT_BORDER)
                })
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.book_op(
                        |b| {
                            if let Some(p) = &mut b.clean {
                                p.choose(i, k);
                            }
                        },
                        cx,
                    )
                }))
            });
            out = out.child(div().flex().gap(px(6.)).pl(px(24.)).children(picks));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: CleanKind, after: &[&str], selected: bool) -> Item {
        Item {
            on: selected,
            choice: None,
            cand: Candidate {
                kind,
                row: 1,
                col: 1,
                before: String::new(),
                after: after.iter().map(|s| s.to_string()).collect(),
                same_as: None,
                selected,
            },
        }
    }

    #[test]
    fn clean_ui_choices_and_groups() {
        let mut p = CleanPanel {
            sheet: 0,
            range: (1, 1, 2, 2),
            items: vec![
                item(CleanKind::Date, &["2027/12/1", "2027/1/12"], false),
                item(CleanKind::Date, &["2027/1/13"], true),
                item(CleanKind::DuplicateRow, &[], false),
            ],
            error: None,
            fixed: None,
            edits: 0,
        };
        // 読み方を選ぶまで選べない。まとめて選んでも入らない。
        p.toggle(0);
        assert_eq!(p.selected(), 1);
        p.toggle_kind(CleanKind::Date);
        assert_eq!(p.selected(), 0);
        p.toggle_kind(CleanKind::Date);
        assert_eq!(p.selected(), 1);
        p.choose(0, 2);
        assert_eq!(p.selected(), 1);
        p.choose(0, 1);
        assert_eq!(p.selected(), 2);
        assert_eq!(p.items[0].pick().after, ["2027/1/12"]);
        p.toggle_kind(CleanKind::DuplicateRow);
        assert_eq!(p.counts(CleanKind::DuplicateRow), (1, 1, 0));
    }

    #[test]
    fn clean_ui_range_and_text() {
        let rect = |r0, c0, r1, c1| Rect { r0, c0, r1, c1 };
        assert_eq!(range_text(scan_range(&rect(3, 3, 3, 3))), "使っている範囲");
        assert_eq!(range_text(scan_range(&rect(0, 1, 4, 2))), "B1:C5");
        assert_eq!(scan_range(&rect(0, 0, usize::MAX, 0)), (1, 1, 1_048_576, 1));
        assert_eq!(show_spaces(" a\u{3000}b\t"), "␣a□b⇥");
    }
}

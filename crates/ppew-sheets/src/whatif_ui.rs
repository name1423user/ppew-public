//! 「試し書き」の画面（UX-09、AC-041〜）。数のセルを仮に動かし、依存するセルの「今 → 試し」を見る。
//! 中身は `ppew_sml` の `WhatIf`（本の写し）。「表に入れる」まで本は変えない。案はアプリの実行中だけ持つ。

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Bounds, Context, DragMoveEvent, FontWeight, MouseButton, MouseDownEvent, Pixels, SharedString,
    canvas, div, prelude::*, px, relative,
};
use ppew_sml::{Edit, Trial, TrialCell, WhatIf};
use ppew_ui::{notice, panel};

use crate::format_panel::{Field, Inspect};
use crate::formula_input::REF_COLORS;
use crate::grid::col_name;
use crate::sheet_view::{Book, GridPlan};
use crate::{SheetsApp, theme};

/// 残せる案の数。
pub const PLANS_MAX: usize = 4;
/// 欄に出す結果の数。
const OUTCOMES_SHOWN: usize = 12;
/// 名前を探して左・上へ見るセルの数。
const LABEL_LOOK: i32 = 20;

/// つまみで動かす数1つ。
#[derive(Debug, Clone, PartialEq)]
pub struct Knob {
    pub cell: TrialCell,
    pub name: String,
    pub value: f64,
    /// 今の値の画面の文字。
    pub shown: String,
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

/// 依存するセル1つの表示。
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub name: String,
    pub now: String,
    pub tried: String,
    pub diff: Option<String>,
    pub changed: bool,
    /// 残した案ごとの (案の番号, 値)。
    pub plans: Vec<(u32, String)>,
}

/// 残した案。
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub no: u32,
    pub sheet: usize,
    /// (行, 列, 値)。行・列は 1 始まり。
    pub values: Vec<(i32, i32, f64)>,
}

/// 開いている欄。
pub struct WhatIfPanel {
    pub sheet: usize,
    pub knobs: Vec<Knob>,
    pub rows: Vec<Row>,
    /// `rows` に出していない数。
    pub more: usize,
    pub error: Option<String>,
    /// 直前に表に入れた数。
    pub applied: Option<usize>,
    sim: Option<WhatIf>,
}

impl WhatIfPanel {
    pub fn changed(&self) -> usize {
        self.knobs.iter().filter(|k| k.value != k.cell.base).count()
    }
}

/// 打った数を読む。全角・桁区切り・末尾の % を許す。百分率のセルは % が無くても % の数とする。
pub fn parse_trial(text: &str, percent: bool) -> Option<f64> {
    let half: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ',' && *c != '，')
        .map(|c| match c {
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c),
            '．' => '.',
            '－' | '−' => '-',
            '％' => '%',
            c => c,
        })
        .collect();
    let (body, pct) = match half.strip_suffix('%') {
        Some(b) => (b, true),
        None => (half.as_str(), percent),
    };
    let v: f64 = body.parse().ok()?;
    let v = if pct { v / 100.0 } else { v };
    v.is_finite().then_some(v)
}

/// 入力欄に出す形（% のセルは % で）。
fn plain(v: f64, percent: bool) -> String {
    if percent {
        format!("{}%", round_to(v * 100.0, 1e-9))
    } else {
        format!("{v}")
    }
}

/// `step` の小数の桁に丸める（0.1 を足し重ねた端数を消す）。
fn round_to(v: f64, step: f64) -> f64 {
    let scale = 10f64.powf((-step.log10()).ceil().max(0.0));
    let r = (v * scale).round() / scale;
    if r.is_finite() { r } else { v }
}

/// つまみの (最小, 最大, 刻み)。
pub fn range_of(base: f64, percent: bool) -> (f64, f64, f64) {
    if percent && (0.0..=1.0).contains(&base) {
        return (0.0, 1.0, 0.01);
    }
    let (min, max) = if base > 0.0 {
        (0.0, (base * 2.0).max(base + 10.0))
    } else if base < 0.0 {
        ((base * 2.0).min(base - 10.0), 0.0)
    } else {
        (0.0, 100.0)
    };
    let mut step = 10f64.powf(((max - min) / 100.0).log10().floor());
    if base.fract() == 0.0 {
        step = step.max(1.0);
    }
    (min, max, step)
}

impl Knob {
    fn new(cell: TrialCell, name: String, value: f64) -> Self {
        let (min, max, step) = range_of(cell.base, cell.percent);
        let mut k = Self {
            shown: cell.text.clone(),
            cell,
            name,
            value: 0.0,
            min,
            max,
            step,
        };
        k.set(value);
        k
    }

    /// 値を入れる。つまみの外の数を打ったら、つまみの幅を広げる。
    fn set(&mut self, v: f64) {
        self.value = v;
        self.min = self.min.min(v);
        self.max = self.max.max(v);
    }

    /// つまみの位置（0〜1）。
    pub fn frac(&self, v: f64) -> f32 {
        ((v - self.min) / (self.max - self.min)).clamp(0.0, 1.0) as f32
    }

    /// つまみの位置の値。今の値を基準に刻むので、今の値へ必ず戻れる。
    pub fn at(&self, frac: f32) -> f64 {
        let raw = self.min + f64::from(frac.clamp(0.0, 1.0)) * (self.max - self.min);
        let n = ((raw - self.cell.base) / self.step).round();
        round_to(self.cell.base + n * self.step, self.step).clamp(self.min, self.max)
    }
}

fn cell_name(row: i32, col: i32) -> String {
    format!("{}{row}", col_name(index(col)))
}

/// 1 始まりの番号を 0 始まりに。
fn index(v: i32) -> usize {
    usize::try_from(v - 1).unwrap_or(0)
}

/// セルの呼び名: 左の文字（無ければ上の文字）と番地。
fn label(wb: &ppew_sml::Workbook, (s, r, c): (u32, i32, i32)) -> String {
    let text = |r: i32, c: i32| match wb.value(s, r, c) {
        ppew_sml::Value::Text(t) if !t.trim().is_empty() => Some(t.trim().to_string()),
        _ => None,
    };
    let found = (c - LABEL_LOOK..c)
        .rev()
        .filter(|&c| c >= 1)
        .find_map(|c| text(r, c))
        .or_else(|| {
            (r - LABEL_LOOK..r)
                .rev()
                .filter(|&r| r >= 1)
                .find_map(|r| text(r, c))
        });
    match found {
        Some(t) => format!("{t}（{}）", cell_name(r, c)),
        None => cell_name(r, c),
    }
}

impl Book {
    /// 選んでいる範囲の、打ち込まれた数のセル（行・列は 1 始まり）。
    pub fn trial_selection(&self) -> Vec<(i32, i32)> {
        let Some(doc) = &self.doc else {
            return Vec::new();
        };
        let r = self.sel.rect(self.state.sel);
        let one = |v: usize| i32::try_from(v).map_or(i32::MAX, |v| v.saturating_add(1));
        doc.wb.trial_cells(
            self.active as u32,
            (one(r.r0), one(r.c0), one(r.r1), one(r.c1)),
        )
    }

    /// 欄を開いて、選んでいる数を動かす対象にする（本は変えない）。ほかの道具の欄は閉じる。
    pub fn open_whatif(&mut self) {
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
        self.clean = None;
        self.explain = None;
        self.chart_sel = None;
        let cells = self.trial_selection();
        self.start_whatif(self.active, &cells, &[]);
    }

    /// `cells` を動かす欄を作る。`keep` の (行, 列) はその値にする。
    fn start_whatif(&mut self, sheet: usize, cells: &[(i32, i32)], keep: &[(i32, i32, f64)]) {
        let mut p = WhatIfPanel {
            sheet,
            knobs: Vec::new(),
            rows: Vec::new(),
            more: 0,
            error: None,
            applied: None,
            sim: None,
        };
        if let Some(doc) = &mut self.doc
            && !cells.is_empty()
        {
            let made = doc.read(|wb, _| {
                let sim = wb.what_if(sheet as u32, cells)?;
                let names: Vec<String> = sim.inputs().iter().map(|x| label(wb, x.at)).collect();
                Ok::<_, String>((sim, names))
            });
            match made.and_then(|r| r) {
                Ok((sim, names)) => {
                    p.knobs = sim
                        .inputs()
                        .iter()
                        .zip(names)
                        .map(|(x, name)| {
                            let kept = keep.iter().find(|k| (k.0, k.1) == (x.at.1, x.at.2));
                            Knob::new(x.clone(), name, kept.map_or(x.base, |k| k.2))
                        })
                        .collect();
                    p.sim = Some(sim);
                }
                Err(e) => p.error = Some(e),
            }
        }
        self.whatif = Some(p);
        self.run_whatif();
    }

    /// 今のつまみの値と、残した案を計算し直す。
    fn run_whatif(&mut self) {
        let Some(doc) = &self.doc else {
            return;
        };
        let Some(p) = &mut self.whatif else {
            return;
        };
        let Some(sim) = &mut p.sim else {
            return;
        };
        let names = doc.wb.sheet_names();
        let now: Vec<f64> = p.knobs.iter().map(|k| k.value).collect();
        // 案は、動かしているセルに全部あるものだけ比べる。今の値を最後に計算する。
        let mut compared: Vec<(u32, Trial)> = Vec::new();
        for plan in self.plans.iter().filter(|x| x.sheet == p.sheet) {
            let mut values: Vec<f64> = p.knobs.iter().map(|k| k.cell.base).collect();
            let all = plan.values.iter().all(|&(r, c, v)| {
                let i = p
                    .knobs
                    .iter()
                    .position(|k| (k.cell.at.1, k.cell.at.2) == (r, c));
                i.map(|i| values[i] = v).is_some()
            });
            if all && let Ok(t) = sim.run(&values) {
                compared.push((plan.no, t));
            }
        }
        let trial = match sim.run(&now) {
            Ok(t) => t,
            Err(e) => {
                p.error = Some(e);
                p.rows.clear();
                return;
            }
        };
        p.error = None;
        for (k, shown) in p.knobs.iter_mut().zip(&trial.inputs) {
            k.shown = shown.clone();
        }
        p.more = trial.more;
        p.rows = trial
            .outcomes
            .iter()
            .map(|o| {
                let (s, r, c) = o.at;
                let mut name = label(&doc.wb, o.at);
                if s as usize != p.sheet
                    && let Some(n) = names.get(s as usize)
                {
                    name = format!("{n}!{name}");
                }
                Row {
                    name,
                    now: o.now.clone(),
                    tried: o.tried.clone(),
                    diff: o.diff.clone(),
                    changed: o.changed,
                    plans: compared
                        .iter()
                        .filter_map(|(no, t)| {
                            let x = t.outcomes.iter().find(|x| x.at == (s, r, c))?;
                            Some((*no, x.tried.clone()))
                        })
                        .collect(),
                }
            })
            .collect();
    }

    /// 表が変わった後に作り直す。本の数が変わらないセルは、試している値を残す。
    pub(crate) fn refresh_whatif(&mut self) {
        let Some(p) = self.whatif.take() else {
            return;
        };
        let cells: Vec<(i32, i32)> = p.knobs.iter().map(|k| (k.cell.at.1, k.cell.at.2)).collect();
        let keep: Vec<(i32, i32, f64)> = p
            .knobs
            .iter()
            .filter(|k| {
                let (s, r, c) = k.cell.at;
                k.value != k.cell.base
                    && self.doc.as_ref().is_some_and(|d| {
                        d.wb.value(s, r, c) == ppew_sml::Value::Number(k.cell.base)
                    })
            })
            .map(|k| (k.cell.at.1, k.cell.at.2, k.value))
            .collect();
        self.start_whatif(p.sheet, &cells, &keep);
    }

    /// 行・列・シートが動いた: 番地がずれるので、欄と案を捨てる。
    pub(crate) fn forget_whatif(&mut self) {
        self.whatif = None;
        self.plans.clear();
    }

    pub fn whatif_visible(&self) -> bool {
        self.whatif.is_some()
            && !self.reader
            && !self.find.open
            && self.filter.is_none()
            && !self.cond.open
            && !self.valid.open
    }

    /// `i` 番目のつまみを `v` にする。
    pub fn whatif_set(&mut self, i: usize, v: f64) {
        let Some(p) = &mut self.whatif else {
            return;
        };
        let Some(k) = p.knobs.get_mut(i) else {
            return;
        };
        if k.value == v || !v.is_finite() {
            return;
        }
        k.set(v);
        p.applied = None;
        self.run_whatif();
    }

    /// つまみを `n` 刻み動かす。
    pub fn whatif_step(&mut self, i: usize, n: i32) {
        let Some(k) = self.whatif.as_ref().and_then(|p| p.knobs.get(i)) else {
            return;
        };
        self.whatif_set(i, round_to(k.value + f64::from(n) * k.step, k.step));
    }

    fn whatif_slide(&mut self, i: usize, frac: f32) {
        let Some(k) = self.whatif.as_ref().and_then(|p| p.knobs.get(i)) else {
            return;
        };
        self.whatif_set(i, k.at(frac));
    }

    pub fn whatif_reset(&mut self) {
        if let Some(p) = &mut self.whatif {
            p.applied = None;
            p.knobs.iter_mut().for_each(|k| k.value = k.cell.base);
            self.run_whatif();
        }
    }

    pub fn whatif_text(&self, i: usize) -> Option<String> {
        let k = self.whatif.as_ref()?.knobs.get(i)?;
        Some(plain(k.value, k.cell.percent))
    }

    /// 入力欄の数を当てる。読めなければ通知を出して false。
    pub fn set_whatif_text(&mut self, i: usize, text: &str) -> bool {
        let Some(k) = self.whatif.as_ref().and_then(|p| p.knobs.get(i)) else {
            return true;
        };
        if text.trim().is_empty() {
            return true;
        }
        let Some(v) = parse_trial(text, k.cell.percent) else {
            self.notice = Some("数を入れてください".into());
            return false;
        };
        self.whatif_set(i, v);
        true
    }

    /// 今のつまみの値を案として残す。
    pub fn save_plan(&mut self) {
        self.leave_field();
        let Some(p) = &self.whatif else {
            return;
        };
        if p.changed() == 0 || self.plans.len() >= PLANS_MAX {
            return;
        }
        let no = (1..)
            .find(|n| self.plans.iter().all(|x| x.no != *n))
            .unwrap_or(1);
        self.plans.push(Plan {
            no,
            sheet: p.sheet,
            values: p
                .knobs
                .iter()
                .map(|k| (k.cell.at.1, k.cell.at.2, k.value))
                .collect(),
        });
        self.plans.sort_by_key(|x| x.no);
        self.run_whatif();
    }

    /// 案の値をつまみに戻す（動かすセルは案のセルになる）。
    pub fn use_plan(&mut self, no: u32) {
        self.field = None;
        let Some(plan) = self.plans.iter().find(|x| x.no == no).cloned() else {
            return;
        };
        let cells: Vec<(i32, i32)> = plan.values.iter().map(|v| (v.0, v.1)).collect();
        self.start_whatif(plan.sheet, &cells, &plan.values);
    }

    pub fn delete_plan(&mut self, no: u32) {
        self.plans.retain(|x| x.no != no);
        self.run_whatif();
    }

    /// 試している値を表に入れる（1回の元に戻すで戻る）。入力規則の「停止」に当たれば何も入れない。
    pub fn apply_whatif(&mut self) {
        self.leave_field();
        if self.reader || !self.commit_edit() {
            return;
        }
        let Some(p) = &self.whatif else {
            return;
        };
        let sheet = p.sheet as u32;
        let cells: Vec<(i32, i32, String)> = p
            .knobs
            .iter()
            .filter(|k| k.value != k.cell.base)
            .map(|k| (k.cell.at.1, k.cell.at.2, format!("{}", k.value)))
            .collect();
        let count = cells.len();
        let Some(doc) = &mut self.doc else {
            return;
        };
        if count == 0 {
            return;
        }
        let checked = doc.read(|wb, _| {
            let mut tell = None;
            for (r, c, text) in &cells {
                if let Some(bad) = wb.check_input(sheet, *r, *c, text) {
                    match crate::validation::verdict(Some(&bad)) {
                        crate::validation::Verdict::Tell(m) => tell = Some(m),
                        // 「注意」の問いはここでは出せないので、入れずに理由を出す。
                        crate::validation::Verdict::Refuse(m)
                        | crate::validation::Verdict::Ask(m) => {
                            return Err(format!("{}: {m}", cell_name(*r, *c)));
                        }
                        crate::validation::Verdict::Commit => {}
                    }
                }
            }
            Ok(tell)
        });
        let tell = match checked.and_then(|r| r) {
            Ok(t) => t,
            Err(m) => {
                self.notice = Some(m);
                return;
            }
        };
        match doc.apply(Edit::SetInputs { sheet, cells }) {
            Ok(a) => {
                self.note_applied(&a);
                // 値を入れた後は本の値が今の値になる。
                self.changed_values(&a);
                if let Some(p) = &mut self.whatif {
                    p.applied = Some(count);
                }
                if tell.is_some() {
                    self.notice = tell;
                }
            }
            Err(e) => self.notice = Some(e),
        }
    }

    /// 表の中で、動かしているセルに色の枠を付ける（値は変えない）。
    pub(crate) fn whatif_marks(&self, plan: &mut GridPlan, view: (f32, f32)) {
        let Some(p) = self.whatif.as_ref().filter(|_| self.whatif_visible()) else {
            return;
        };
        if p.sheet != self.active {
            return;
        }
        for (i, k) in p.knobs.iter().enumerate() {
            let (r, c) = (index(k.cell.at.1), index(k.cell.at.2));
            if let Some(b) = self.range_box((r, c, r, c), REF_COLORS[i % REF_COLORS.len()], view) {
                plan.ref_boxes.push(b);
            }
        }
    }
}

/// つまみを引いている間の印（何番目か）。
struct SliderDrag(usize);

// mutants: untested — 引いている間は何も出さない
impl Render for SliderDrag {
    fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

// mutants: untested — GPUI の要素を作るだけ
fn line(text: impl Into<SharedString>, color: gpui::Rgba) -> gpui::Div {
    div()
        .text_size(px(11.))
        .text_color(color)
        .child(text.into())
}

// mutants: untested — GPUI の要素を作るだけ
fn section(title: &'static str) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .pt(px(8.))
        .border_t_1()
        .border_color(theme::BORDER)
        .child(panel::heading(title))
}

// mutants: untested — GPUI の要素の組み立てとドラッグの配線（値の決まりは Knob、操作は window_tests でテスト済み）
fn slider(i: usize, k: &Knob, cx: &mut Context<SheetsApp>) -> gpui::Stateful<gpui::Div> {
    let at = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let (set, down) = (at.clone(), at);
    let frac = k.frac(k.value);
    let frac_of = |b: Bounds<Pixels>, x: Pixels| (x - b.left()) / b.size.width;
    ppew_ui::button::button_as(("whatif-slider", i), gpui::Role::Slider, k.name.clone())
        .aria_numeric_value(k.value)
        .aria_min_numeric_value(k.min)
        .aria_max_numeric_value(k.max)
        .aria_value(k.shown.clone())
        .relative()
        .flex_1()
        .h(px(24.))
        .rounded(px(4.))
        .child(
            div()
                .absolute()
                .top(px(9.))
                .left_0()
                .w_full()
                .h(px(4.))
                .rounded(px(2.))
                .bg(theme::EDGE),
        )
        .child(
            div()
                .absolute()
                .top(px(9.))
                .left_0()
                .w(relative(frac))
                .h(px(4.))
                .rounded(px(2.))
                .bg(theme::SHEETS.accent),
        )
        // 本の今の値の目印。
        .child(
            div()
                .absolute()
                .top(px(4.))
                .left(relative(k.frac(k.cell.base)))
                .w(px(2.))
                .h(px(14.))
                .bg(theme::TEXT_MUTED),
        )
        .child(
            div()
                .absolute()
                .top(px(4.))
                .left(relative(frac))
                .ml(px(-7.))
                .size(px(14.))
                .rounded(px(7.))
                .bg(theme::TEXT),
        )
        .child(
            canvas(move |b, _, _| set.set(Some(b)), |_, _, _, _| {})
                .absolute()
                .size_full(),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                if let Some(b) = down.get() {
                    v.book_op(|bk| bk.whatif_slide(i, frac_of(b, e.position.x)), cx);
                }
            }),
        )
        .on_drag(SliderDrag(i), |d, _, _, cx| cx.new(|_| SliderDrag(d.0)))
        .on_drag_move(cx.listener(move |v, e: &DragMoveEvent<SliderDrag>, _, cx| {
            if e.drag(cx).0 == i {
                let f = frac_of(e.bounds, e.event.position.x);
                v.book_op(|bk| bk.whatif_slide(i, f), cx);
            }
        }))
        .on_key_down(cx.listener(move |v, e: &gpui::KeyDownEvent, _, cx| {
            let n = match e.keystroke.key.as_str() {
                "left" | "down" => -1,
                "right" | "up" => 1,
                _ => return,
            };
            cx.stop_propagation();
            v.book_op(|bk| bk.whatif_step(i, n), cx);
        }))
}

impl SheetsApp {
    // mutants: untested — GPUI の要素とクリックの配線
    fn whatif_button(
        &self,
        id: impl Into<gpui::ElementId>,
        label: impl Into<SharedString>,
        primary: bool,
        op: impl Fn(&mut Book) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let make = if primary {
            ppew_ui::button::primary
        } else {
            ppew_ui::button::normal
        };
        make(id, label, theme::SHEETS).on_click(cx.listener(move |v, _, _, cx| v.book_op(&op, cx)))
    }

    /// 右の欄の「試し書き」。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（中身は Book の操作、window_tests でテスト済み）
    pub(crate) fn whatif_section(
        &self,
        b: &Book,
        p: &WhatIfPanel,
        ins: Option<&Inspect>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut sec = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .font_weight(FontWeight::BOLD)
                            .child("試し書き"),
                    )
                    .child(
                        notice::close_button("whatif-close", "✕").on_click(cx.listener(
                            |v, _, _, cx| {
                                v.book_op(
                                    |b| {
                                        b.leave_field();
                                        b.whatif = None;
                                    },
                                    cx,
                                )
                            },
                        )),
                    ),
            )
            .child(line(
                "数を仮に動かして結果を見ます。「表に入れる」まで表は変わりません。",
                theme::TEXT_MUTED,
            ));

        // 選び直し。
        let picked = b.trial_selection();
        let cells: Vec<(i32, i32)> = p.knobs.iter().map(|k| (k.cell.at.1, k.cell.at.2)).collect();
        if !picked.is_empty() && (b.active != p.sheet || picked != cells) {
            let text = if p.knobs.is_empty() {
                "選んだ数で始める"
            } else {
                "選んだ数に入れ替える"
            };
            sec = sec.child(div().flex().child(self.whatif_button(
                "whatif-repick",
                text,
                true,
                Book::open_whatif,
                cx,
            )));
        }
        if let Some(e) = &p.error {
            sec = sec.child(line(e.clone(), theme::WARN));
        }
        if p.knobs.is_empty() {
            sec = sec.child(
                line(
                    "数を打ち込んだセル（数式でないもの）を選んでください。まとめて 8 個まで選べます。",
                    theme::TEXT,
                )
                .debug_selector(|| "whatif-empty".into()),
            );
        }

        for (i, k) in p.knobs.iter().enumerate() {
            let moved = k.value != k.cell.base;
            let mut knob = div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .flex_none()
                                .size(px(10.))
                                .rounded(px(2.))
                                .bg(theme::rgb(REF_COLORS[i % REF_COLORS.len()])),
                        )
                        .child(
                            line(k.name.clone(), theme::TEXT)
                                .font_weight(FontWeight::BOLD)
                                .truncate(),
                        ),
                )
                .child(line(
                    if moved {
                        format!("今 {} → 試し {}", k.cell.text, k.shown)
                    } else {
                        format!("今 {}", k.cell.text)
                    },
                    if moved {
                        theme::TEXT
                    } else {
                        theme::TEXT_MUTED
                    },
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(self.whatif_button(
                            ("whatif-minus", i),
                            "−",
                            false,
                            move |b| b.whatif_step(i, -1),
                            cx,
                        ))
                        .child(slider(i, k, cx))
                        .child(self.whatif_button(
                            ("whatif-plus", i),
                            "＋",
                            false,
                            move |b| b.whatif_step(i, 1),
                            cx,
                        )),
                );
            if let Ok(n) = u8::try_from(i) {
                knob = knob.child(self.field_box(Field::WhatIf(n), b, ins, cx));
            }
            sec = sec.child(knob);
        }

        let changed = p.changed();
        if !p.knobs.is_empty() {
            let mut act = panel::row().gap(px(6.));
            if changed > 0 {
                act = act
                    .child(self.whatif_button(
                        "whatif-apply",
                        format!("表に入れる（{changed} 件）"),
                        true,
                        Book::apply_whatif,
                        cx,
                    ))
                    .child(self.whatif_button(
                        "whatif-reset",
                        "今の数に戻す",
                        false,
                        Book::whatif_reset,
                        cx,
                    ));
                if b.plans.len() < PLANS_MAX {
                    act = act.child(self.whatif_button(
                        "whatif-keep",
                        "案に残す",
                        false,
                        Book::save_plan,
                        cx,
                    ));
                }
                sec = sec.child(act);
                if b.plans.len() >= PLANS_MAX {
                    sec = sec.child(line(
                        "案は4つまでです。1つ消すと、次を残せます。",
                        theme::TEXT_MUTED,
                    ));
                }
            } else if let Some(n) = p.applied {
                sec = sec.child(line(
                    format!("表に {n} 件入れました。元に戻す（⌘Z / Ctrl+Z）で1回で戻ります。"),
                    theme::TEXT,
                ));
            } else {
                sec = sec.child(line(
                    "つまみを動かすか、数を打ってください。",
                    theme::TEXT_MUTED,
                ));
            }

            let mut res = section("結果（今 → 試し）");
            if p.rows.is_empty() {
                res = res.child(line(
                    "この数を使っている数式はありません。",
                    theme::TEXT_MUTED,
                ));
            }
            for (i, r) in p.rows.iter().take(OUTCOMES_SHOWN).enumerate() {
                let mut row = div()
                    .debug_selector(move || format!("whatif-row-{i}"))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(line(r.name.clone(), theme::TEXT_MUTED).truncate());
                row = row.child(if r.changed {
                    let mut v = div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.))
                        .child(line(r.now.clone(), theme::TEXT_MUTED))
                        .child(line("→", theme::TEXT_MUTED))
                        .child(
                            div()
                                .text_size(px(16.))
                                .font_weight(FontWeight::BOLD)
                                .child(r.tried.clone()),
                        );
                    if let Some(d) = &r.diff {
                        v = v.child(line(d.clone(), theme::SHEETS.accent));
                    }
                    v
                } else {
                    div().child(line(r.now.clone(), theme::TEXT))
                });
                for (no, v) in &r.plans {
                    row = row.child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(line(format!("案{no}"), theme::TEXT_MUTED).w(px(32.)))
                            .child(line(v.clone(), theme::TEXT).truncate()),
                    );
                }
                res = res.child(row);
            }
            let rest = p.more + p.rows.len().saturating_sub(OUTCOMES_SHOWN);
            if rest > 0 {
                res = res.child(line(
                    format!("ほか {rest} 個のセルも使っています。"),
                    theme::TEXT_MUTED,
                ));
            }
            sec = sec.child(res);
        }

        if !b.plans.is_empty() {
            let mut list = section("残した案");
            for plan in &b.plans {
                let no = plan.no;
                let id = |name: &'static str| (name, no as usize);
                let what: Vec<String> = plan
                    .values
                    .iter()
                    .map(|&(r, c, v)| format!("{}={v}", cell_name(r, c)))
                    .collect();
                let mut what = what.join("、");
                if plan.sheet != p.sheet
                    && let Some(s) = b.sheets.get(plan.sheet)
                {
                    what = format!("{}: {what}", s.0);
                }
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(line(format!("案{no}"), theme::TEXT).font_weight(FontWeight::BOLD))
                        .child(line(what, theme::TEXT_MUTED).flex_1().min_w_0().truncate())
                        .child(self.whatif_button(
                            id("whatif-use"),
                            "呼び出す",
                            false,
                            move |b| b.use_plan(no),
                            cx,
                        ))
                        .child(notice::close_button(id("whatif-drop"), "✕").on_click(
                            cx.listener(move |v, _, _, cx| v.book_op(|b| b.delete_plan(no), cx)),
                        )),
                );
            }
            sec = sec.child(list.child(line(
                "案はアプリを閉じるまで残ります。ファイルには書きません。",
                theme::TEXT_MUTED,
            )));
        }
        sec
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whatif_parses_typed_numbers() {
        for (t, pct, want) in [
            ("12", false, Some(12.0)),
            (" １，２００．５ ", false, Some(1200.5)),
            ("−3", false, Some(-3.0)),
            ("15%", false, Some(0.15)),
            ("15", true, Some(0.15)),
            ("", false, None),
            ("=1+1", false, None),
            ("inf", false, None),
        ] {
            assert_eq!(parse_trial(t, pct), want, "{t}");
        }
    }

    #[test]
    fn whatif_knob_range_and_snap() {
        assert_eq!(range_of(10.0, false), (0.0, 20.0, 1.0));
        assert_eq!(range_of(0.0, false), (0.0, 100.0, 1.0));
        assert_eq!(range_of(-500.0, false), (-1000.0, 0.0, 10.0));
        assert_eq!(range_of(0.08, true), (0.0, 1.0, 0.01));
        let cell = TrialCell {
            at: (0, 1, 1),
            base: 1.5,
            text: "1.5".into(),
            percent: false,
        };
        let mut k = Knob::new(cell, "A1".into(), 1.5);
        assert_eq!(k.at(k.frac(1.5)), 1.5);
        assert_eq!(k.at(-1.0), 0.0);
        k.set(99.0);
        assert_eq!((k.value, k.max), (99.0, 99.0));
    }
}

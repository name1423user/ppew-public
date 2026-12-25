//! グラフの作成・選択・移動・大きさ・削除・右パネルでの変更（SH-M4-2b、PLAN sheets M4-T02、AC-020、D-057）。
//! GPUI に依存しない決まりだけを置く（画面は main.rs が配線するだけ）。
//!
//! - 作成: 選んだ範囲（1行目が系列名・1列目が分類、2行・2列以上）からグラフを作る。置き場所は範囲の右に
//!   1列あけて、8列×15行のセルに合わせた枠（右・下の端を越えるなら端に寄せる）。作ったグラフを選ぶ。
//! - 選択: 表の上のグラフを押すとグラフを選ぶ（後に描いた物が上）。選んだグラフは枠と四隅のつまみ。
//!   本体のドラッグで移動、つまみで大きさ（ドラッグ中は枠だけ描き直し、離したときに `MoveChart` で1歩）。
//!   置き方（セルに合わせる・合わせない）は変えない。Delete・Backspace で消す、Esc で選択を外す。
//! - 右パネル: 種類・タイトル・凡例・目盛り線・軸のタイトル・系列の色・データ範囲。変えるたびに `SetChart` で1歩。
//! - 閲覧モード: 選ぶことだけ（つまみを出さず、ドラッグ・消す・作る・変えるは断る）。
//! - グラフの操作の `Applied` にはセルも構造も入らないので、当てたら全シートを古い印にして作り直す
//!   （表の大きさがグラフに合わせて延び、グラフの控えも取り直す）。

use ppew_core::model::{ChartKind, Color};
use ppew_sml::{CHART_EMU_MAX, CellAnchor, ChartAnchor, ChartSpec, Edit};

use crate::chart_render::{self, EMU_PER_PX, Placed, Rect, SHEET_MAX_COLS, SHEET_MAX_ROWS};
use crate::grid::{Axis, COL_W, ROW_H};
use crate::sheet_view::Book;
use crate::ui_layout::{self, Whole};

/// つまみの一辺（px）。
pub const HANDLE: f32 = 8.0;
/// つまみの当たり判定（角からの距離、px）。
pub const HANDLE_SLOP: f32 = 6.0;
/// 大きさを変えるときの最小の幅・高さ（px）。
pub const MIN_SIZE: f32 = 16.0;
/// 新しいグラフの大きさ（セルの数）。
pub const NEW_COLS: i32 = 8;
pub const NEW_ROWS: i32 = 15;

pub const BAD_SHAPE: &str =
    "グラフのデータ範囲は2行・2列以上にしてください（1行目が系列名、1列目が分類）";
pub const WHOLE_RANGE: &str =
    "列全体・行全体の選択からはグラフを作れません。表の範囲を選んでください";
pub const UNSUPPORTED: &str = "このグラフは未対応の種類のため変更できません";
pub const BAD_DATA: &str = "データ範囲を読めません（例: A1:C5、Sheet1!A1:C5）";
pub const NO_SHEET: &str = "データ範囲のシートがありません";

/// 作れる種類（コマンド検索・右パネルのボタン）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewKind {
    Bar,
    Line,
    Pie,
    Scatter,
    Area,
}

impl NewKind {
    pub const ALL: [NewKind; 5] = [
        NewKind::Bar,
        NewKind::Line,
        NewKind::Pie,
        NewKind::Scatter,
        NewKind::Area,
    ];

    pub fn label(self) -> &'static str {
        match self {
            NewKind::Bar => "棒",
            NewKind::Line => "折れ線",
            NewKind::Pie => "円",
            NewKind::Scatter => "散布図",
            NewKind::Area => "面",
        }
    }

    pub fn kind(self) -> ChartKind {
        match self {
            NewKind::Bar => ChartKind::Bar,
            NewKind::Line => ChartKind::Line,
            NewKind::Pie => ChartKind::Pie,
            NewKind::Scatter => ChartKind::Scatter,
            NewKind::Area => ChartKind::Area,
        }
    }

    /// 右パネルで押された状態にする種類（横棒・積み上げも「棒」）。
    pub fn of(kind: &ChartKind) -> Option<Self> {
        Some(match kind {
            ChartKind::Bar | ChartKind::BarHorizontal | ChartKind::BarStacked => NewKind::Bar,
            ChartKind::Line => NewKind::Line,
            ChartKind::Pie => NewKind::Pie,
            ChartKind::Scatter => NewKind::Scatter,
            ChartKind::Area => NewKind::Area,
            ChartKind::Unsupported(_) => return None,
        })
    }
}

/// 右パネルのグラフの入力欄。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartField {
    Title,
    XTitle,
    YTitle,
    Data,
}

/// 押した所: 本体（移動）か、四隅のつまみ（大きさ）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Move,
    Corner { right: bool, bottom: bool },
}

/// グラフのドラッグの途中（矩形は表の並びの上の px。見出しを除いた左上が原点）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChartDrag {
    pub grip: Grip,
    /// 押した位置（表の左上から）。
    pub start: (f32, f32),
    pub from: Rect,
    pub to: Rect,
    /// 写真は四隅のドラッグで縦横比を保つ。
    pub keep_ratio: bool,
}

/// 選んでいるグラフ（表示中のシートの何番目か）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChartSel {
    pub index: usize,
    pub drag: Option<ChartDrag>,
}

/// 作れない範囲なら理由（2行・2列以上、列全体・行全体は不可）。
pub fn shape_error(r: &ui_layout::Rect, whole: Option<Whole>) -> Option<&'static str> {
    if whole.is_some() {
        Some(WHOLE_RANGE)
    } else if r.r1 <= r.r0 || r.c1 <= r.c0 {
        Some(BAD_SHAPE)
    } else {
        None
    }
}

/// 新しいグラフの置き場所: 範囲（0 始まり）と入力のある列（`used_cols` 本）の右に1列あけ、上の行から 8 列×15 行。
/// 隣のデータを覆わない。シートの端を越えるなら寄せる。
pub fn default_anchor(r: &ui_layout::Rect, used_cols: usize) -> ChartAnchor {
    let max_col = SHEET_MAX_COLS as i32 - NEW_COLS;
    let max_row = SHEET_MAX_ROWS as i32 - NEW_ROWS;
    let col = i32::try_from(used_cols.max(r.c1.saturating_add(1)))
        .unwrap_or(i32::MAX)
        .saturating_add(2)
        .min(max_col);
    let row = i32::try_from(r.r0)
        .unwrap_or(i32::MAX)
        .saturating_add(1)
        .min(max_row);
    let at = |row, col| CellAnchor {
        row,
        col,
        row_off: 0,
        col_off: 0,
    };
    ChartAnchor::TwoCell {
        from: at(row, col),
        to: at(row + NEW_ROWS, col + NEW_COLS),
    }
}

/// px → EMU（0〜上限）。
fn px_emu(v: f32) -> i64 {
    ((f64::from(v.max(0.0)) * EMU_PER_PX).round() as i64).clamp(0, CHART_EMU_MAX)
}

/// 軸の上の位置 `p`（px）のセル（1 始まり）とその中のオフセット（EMU）。`chart_render::content_rect` の逆。
/// 表より先は既定の大きさで数え、シートの最後のセルで止める。
fn cell_at(axis: &Axis, p: f32, default: f32, max: usize) -> (i32, i64) {
    let p = p.max(0.0);
    let n = axis.count();
    let i = match axis.at(p) {
        Some(i) => i,
        None if p >= axis.total() => n.saturating_add(((p - axis.total()) / default) as usize),
        None => 0,
    }
    .min(max.saturating_sub(1));
    let start = if i <= n {
        axis.start(i)
    } else {
        axis.total() + (i - n) as f32 * default
    };
    (i32::try_from(i + 1).unwrap_or(i32::MAX), px_emu(p - start))
}

fn corner(x: f32, y: f32, ca: &Axis, ra: &Axis) -> CellAnchor {
    let (col, col_off) = cell_at(ca, x, COL_W, SHEET_MAX_COLS);
    let (row, row_off) = cell_at(ra, y, ROW_H, SHEET_MAX_ROWS);
    CellAnchor {
        row,
        col,
        row_off,
        col_off,
    }
}

/// 矩形（表の並びの上の px）→ `old` と同じ置き方のアンカー（`MoveChart` は置き方を変えられない）。
pub fn anchor_for(old: &ChartAnchor, r: Rect, ca: &Axis, ra: &Axis) -> ChartAnchor {
    let size = |v: f32| px_emu(v).max(1);
    match old {
        ChartAnchor::TwoCell { .. } => ChartAnchor::TwoCell {
            from: corner(r.x, r.y, ca, ra),
            to: corner(r.x + r.w, r.y + r.h, ca, ra),
        },
        ChartAnchor::OneCell { .. } => ChartAnchor::OneCell {
            from: corner(r.x, r.y, ca, ra),
            cx: size(r.w),
            cy: size(r.h),
        },
        ChartAnchor::Absolute { .. } => ChartAnchor::Absolute {
            x: px_emu(r.x),
            y: px_emu(r.y),
            cx: size(r.w),
            cy: size(r.h),
        },
    }
}

/// ドラッグした量 `d`（px）→ 新しい矩形。移動は左上を 0 より前へ出さない。
/// つまみは向かいの角を動かさず、幅・高さを `MIN_SIZE` より小さくしない。
pub fn drag_rect(grip: Grip, from: Rect, d: (f32, f32)) -> Rect {
    match grip {
        Grip::Move => Rect {
            x: (from.x + d.0).max(0.0),
            y: (from.y + d.1).max(0.0),
            ..from
        },
        Grip::Corner { right, bottom } => {
            let (mut x0, mut y0) = (from.x, from.y);
            let (mut x1, mut y1) = (from.x + from.w, from.y + from.h);
            if right {
                x1 = (x1 + d.0).max(x0 + MIN_SIZE);
            } else {
                x0 = (x0 + d.0).min(x1 - MIN_SIZE).max(0.0);
            }
            if bottom {
                y1 = (y1 + d.1).max(y0 + MIN_SIZE);
            } else {
                y0 = (y0 + d.1).min(y1 - MIN_SIZE).max(0.0);
            }
            Rect {
                x: x0,
                y: y0,
                w: x1 - x0,
                h: y1 - y0,
            }
        }
    }
}

/// `drag_rect` の四隅を縦横比を保つ形にする（動きの大きい方の倍率を両方に掛ける）。
pub fn keep_ratio(grip: Grip, from: Rect, to: Rect) -> Rect {
    let Grip::Corner { right, bottom } = grip else {
        return to;
    };
    if from.w <= 0.0 || from.h <= 0.0 {
        return to;
    }
    let (sx, sy) = (to.w / from.w, to.h / from.h);
    let mut s = if (sx - 1.0).abs() > (sy - 1.0).abs() {
        sx
    } else {
        sy
    };
    // 左・上の角を動かすときは 0 より前へ出さない
    if !right {
        s = s.min((from.x + from.w) / from.w);
    }
    if !bottom {
        s = s.min((from.y + from.h) / from.h);
    }
    let (w, h) = (from.w * s, from.h * s);
    Rect {
        x: if right { from.x } else { from.x + from.w - w },
        y: if bottom { from.y } else { from.y + from.h - h },
        w,
        h,
    }
}

/// 四隅のつまみ（左上・右上・左下・右下の順。`r` と同じ座標）。
pub fn handles(r: Rect) -> [Rect; 4] {
    let at = |x: f32, y: f32| Rect {
        x: x - HANDLE / 2.0,
        y: y - HANDLE / 2.0,
        w: HANDLE,
        h: HANDLE,
    };
    [
        at(r.x, r.y),
        at(r.x + r.w, r.y),
        at(r.x, r.y + r.h),
        at(r.x + r.w, r.y + r.h),
    ]
}

fn inside(r: Rect, x: f32, y: f32) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

/// 押した所（表の左上から）がグラフのどこか。`grips` なら四隅のつまみを先に見る。見えている所の外は None。
pub fn grip_at(p: Placed, grips: bool, x: f32, y: f32) -> Option<Grip> {
    if grips {
        let r = p.rect;
        for (right, bottom) in [(false, false), (true, false), (false, true), (true, true)] {
            let cx = if right { r.x + r.w } else { r.x };
            let cy = if bottom { r.y + r.h } else { r.y };
            if (x - cx).abs() <= HANDLE_SLOP && (y - cy).abs() <= HANDLE_SLOP {
                return Some(Grip::Corner { right, bottom });
            }
        }
    }
    inside(p.clip, x, y).then_some(Grip::Move)
}

/// 画面の 0xRRGGBB → グラフの色。
pub fn to_color(c: u32) -> Color {
    Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// グラフの色 → 0xRRGGBB（色の見本の押された状態に使う）。
pub fn from_color(c: Color) -> u32 {
    (u32::from(c.r) << 16) | (u32::from(c.g) << 8) | u32::from(c.b)
}

impl Book {
    /// 選んでいるグラフの番号。
    pub fn chart_index(&self) -> Option<usize> {
        self.chart_sel.map(|s| s.index)
    }

    /// グラフをドラッグしている途中か。
    pub fn chart_dragging(&self) -> bool {
        self.chart_sel.is_some_and(|s| s.drag.is_some())
    }

    /// 表示中のシートのグラフの置き場所（軽い。範囲を読まない）。
    fn chart_anchors(&self) -> Vec<ChartAnchor> {
        self.doc
            .as_ref()
            .map(|d| d.wb.chart_anchors(self.active as u32))
            .unwrap_or_default()
    }

    /// 表を押した（`x`・`y` は表の左上から）: グラフの上ならそのグラフを選んで true（編集モードならドラッグを
    /// 始める）。グラフの外なら選択を外して false（セルの押下へ進む）。編集中のセルは先に確定する。
    pub fn chart_mouse_down(&mut self, x: f32, y: f32, view: (f32, f32)) -> bool {
        let anchors = self.chart_anchors();
        let (src, fz) = (self.src(), self.panes());
        let (ca, ra) = (src.col_axis(), src.row_axis());
        let selected = self.chart_index();
        let grips = !self.reader;
        let hit = anchors.iter().enumerate().rev().find_map(|(i, a)| {
            let p = chart_render::place(a, src, &self.state, fz, view)?;
            let g = grip_at(p, grips && selected == Some(i), x, y)?;
            Some((i, g, chart_render::content_rect(a, ca, ra)))
        });
        let Some((index, grip, rect)) = hit else {
            self.chart_sel = None;
            return false;
        };
        // 確定できない入力は残す（理由は通知に出ている）。押下はここで終える。
        if !self.commit_edit() {
            return true;
        }
        self.list_menu = None;
        let keep_ratio = self
            .chart_views()
            .views
            .get(index)
            .is_some_and(|v| v.picture);
        let drag = (!self.reader).then_some(ChartDrag {
            grip,
            start: (x, y),
            from: rect,
            to: rect,
            keep_ratio,
        });
        self.chart_sel = Some(ChartSel { index, drag });
        true
    }

    /// ドラッグ中（`x`・`y` は表の左上から）: 枠を動かす。変わったら true（描き直すだけで、当てない）。
    pub fn chart_drag(&mut self, x: f32, y: f32) -> bool {
        let Some(ChartSel { drag: Some(d), .. }) = &mut self.chart_sel else {
            return false;
        };
        let mut to = drag_rect(d.grip, d.from, (x - d.start.0, y - d.start.1));
        if d.keep_ratio {
            to = keep_ratio(d.grip, d.from, to);
        }
        let moved = to != d.to;
        d.to = to;
        moved
    }

    /// ドラッグをやめる（ウィンドウの外で離した）: 当てない。
    pub fn chart_cancel_drag(&mut self) {
        if let Some(s) = &mut self.chart_sel {
            s.drag = None;
        }
    }

    /// 離した: 置き場所が変わっていれば1歩の操作で動かす。動かしたら true。
    pub fn chart_end_drag(&mut self) -> bool {
        let Some(s) = &mut self.chart_sel else {
            return false;
        };
        let Some(d) = s.drag.take() else {
            return false;
        };
        let index = s.index;
        if d.from == d.to {
            return false;
        }
        let Some(old) = self.chart_anchors().get(index).copied() else {
            return false;
        };
        let src = self.src();
        let anchor = anchor_for(&old, d.to, src.col_axis(), src.row_axis());
        if anchor == old {
            return false;
        }
        self.apply_chart(Edit::MoveChart {
            sheet: self.active as u32,
            index,
            anchor,
        })
    }

    /// 選んだ範囲からグラフを作り、作ったグラフを選ぶ。作れなければ理由を通知に出して false。
    pub fn add_chart(&mut self, kind: NewKind) -> bool {
        if self.doc.is_none() || self.reader {
            return false;
        }
        self.leave_field();
        if !self.commit_edit() {
            return false;
        }
        let rect = self.sel.rect(self.state.sel);
        if let Some(why) = shape_error(&rect, self.sel.whole) {
            self.notice = Some(why.into());
            return false;
        }
        let sheet = self.active as u32;
        let spec = ChartSpec {
            kind: kind.kind(),
            title: None,
            legend: true,
            gridlines: true,
            x_title: None,
            y_title: None,
            colors: Vec::new(),
            data: Some((sheet, crate::format_panel::cell_range(&rect))),
        };
        let edit = Edit::AddChart {
            sheet,
            anchor: default_anchor(&rect, self.src().used().1),
            spec,
        };
        if !self.apply_chart(edit) {
            return false;
        }
        let n = self.chart_anchors().len();
        self.chart_sel = n.checked_sub(1).map(|index| ChartSel { index, drag: None });
        true
    }

    /// 選んだグラフを消す。消したら true。
    pub fn delete_chart(&mut self) -> bool {
        let Some(index) = self.chart_index() else {
            return false;
        };
        if self.reader {
            return false;
        }
        let edit = Edit::DeleteChart {
            sheet: self.active as u32,
            index,
        };
        if !self.apply_chart(edit) {
            return false;
        }
        self.chart_sel = None;
        true
    }

    /// 選んだグラフの種類・見た目・データ範囲（未対応・壊れたグラフ・選んでいなければ None）。
    pub fn selected_spec(&self) -> Option<ChartSpec> {
        let i = self.chart_index()?;
        self.doc.as_ref()?.wb.chart_spec(self.active as u32, i)
    }

    /// 選んだグラフの中身を `f` で変えて1歩で当てる。変わらなければ当てずに true。
    /// 未対応のグラフ・断られたら理由を通知に出して false。
    pub fn set_chart(&mut self, f: impl FnOnce(&mut ChartSpec)) -> bool {
        let Some(index) = self.chart_index() else {
            return false;
        };
        if self.reader || self.doc.is_none() {
            return false;
        }
        let Some(mut spec) = self.selected_spec() else {
            self.notice = Some(UNSUPPORTED.into());
            return false;
        };
        let old = spec.clone();
        f(&mut spec);
        if spec == old {
            return true;
        }
        self.apply_chart(Edit::SetChart {
            sheet: self.active as u32,
            index,
            spec,
        })
    }

    /// 種類を変える。押された状態の種類（横棒・積み上げを含む「棒」）なら変えない（作り直しで書式を消さない）。
    pub fn set_chart_kind(&mut self, k: NewKind) -> bool {
        self.set_chart(|s| {
            if NewKind::of(&s.kind) != Some(k) {
                // 円は目盛り線を持たないので、円から戻すときは既定（出す）にする
                s.gridlines |= s.kind == ChartKind::Pie;
                s.kind = k.kind();
            }
        })
    }

    /// 凡例の有無を切り替える。
    pub fn toggle_chart_legend(&mut self) -> bool {
        self.set_chart(|s| s.legend = !s.legend)
    }

    /// 値の軸の目盛り線の有無を切り替える（円には無いので何もしない）。
    pub fn toggle_chart_gridlines(&mut self) -> bool {
        self.set_chart(|s| s.gridlines = !s.gridlines && s.kind != ChartKind::Pie)
    }

    /// `i` 番目の系列の色（None はテーマの順番の色）。
    pub fn set_series_color(&mut self, i: usize, c: Option<u32>) -> bool {
        self.set_chart(|s| {
            if let Some(slot) = s.colors.get_mut(i) {
                *slot = c.map(to_color);
            }
        })
    }

    /// 右パネルの入力欄に出す値（使えない欄は None。円の軸のタイトルなど）。
    pub fn chart_text(&self, f: ChartField) -> Option<String> {
        let s = self.selected_spec()?;
        let pie = s.kind == ChartKind::Pie;
        match f {
            ChartField::Title => Some(s.title.unwrap_or_default()),
            ChartField::XTitle if !pie => Some(s.x_title.unwrap_or_default()),
            ChartField::YTitle if !pie => Some(s.y_title.unwrap_or_default()),
            ChartField::XTitle | ChartField::YTitle => None,
            ChartField::Data => Some(s.data.map_or_else(String::new, |(sheet, r)| {
                let name = self.sheets.get(sheet as usize).map(|s| s.0.as_str());
                let z = |v: i32| usize::try_from(v - 1).unwrap_or(0);
                crate::formula_input::ref_text(name, (z(r.0), z(r.1)), (z(r.2), z(r.3)))
            })),
        }
    }

    /// 右パネルの入力欄の値を当てる。当てた（変わらない）なら true、読めない・断られたら通知を出して false。
    pub fn set_chart_text(&mut self, f: ChartField, text: String) -> bool {
        let t = (!text.trim().is_empty()).then_some(text);
        match f {
            ChartField::Title => self.set_chart(|s| s.title = t),
            ChartField::XTitle => self.set_chart(|s| s.x_title = t),
            ChartField::YTitle => self.set_chart(|s| s.y_title = t),
            ChartField::Data => match self.parse_data(t.as_deref().unwrap_or("")) {
                Ok(data) => self.set_chart(|s| s.data = Some(data)),
                Err(why) => {
                    self.notice = Some(why.into());
                    false
                }
            },
        }
    }

    /// `A1:C5`・`Sheet1!$A$1:$C$5` → (シート, 1 始まりの範囲)。シート名が無ければ表示中のシート。
    fn parse_data(&self, text: &str) -> Result<(u32, ppew_sml::CellRange), &'static str> {
        let r = crate::formula_input::whole_ref(text).ok_or(BAD_DATA)?;
        let sheet = match &r.sheet {
            Some(n) => self.sheets.iter().position(|s| s.0 == *n).ok_or(NO_SHEET)?,
            None => self.active,
        };
        let (r0, c0, r1, c1) = r.bounds();
        let n = |v: usize| i32::try_from(v + 1).unwrap_or(i32::MAX);
        Ok((sheet as u32, (n(r0), n(c0), n(r1), n(c1))))
    }

    /// グラフを選んでいるときのキー: Delete・Backspace は消す、Esc は選択を外す。ほかのキーは選択を外して
    /// セルへ渡す（false）。扱ったら true。
    pub fn chart_key(&mut self, k: crate::sheet_view::CellKey) -> bool {
        use crate::sheet_view::CellKey;
        if self.chart_sel.is_none() {
            return false;
        }
        match k {
            CellKey::Clear | CellKey::Retype => {
                self.delete_chart();
                true
            }
            CellKey::ClearCopy | CellKey::Cancel => {
                self.chart_sel = None;
                true
            }
            _ => {
                self.chart_sel = None;
                false
            }
        }
    }

    /// 選んだグラフの枠と四隅のつまみ（表の左上から。閲覧モードはつまみ無し）。ドラッグ中は動かした先の枠。
    /// 見えていなければ None。
    pub fn chart_outline(&self, view: (f32, f32)) -> Option<(Rect, Vec<Rect>)> {
        let s = self.chart_sel?;
        let a = *self.chart_anchors().get(s.index)?;
        let p = chart_render::place(&a, self.src(), &self.state, self.panes(), view)?;
        let r = match s.drag {
            Some(d) => Rect {
                x: p.rect.x + d.to.x - d.from.x,
                y: p.rect.y + d.to.y - d.from.y,
                w: d.to.w,
                h: d.to.h,
            },
            None => p.rect,
        };
        let grips = if self.reader {
            Vec::new()
        } else {
            handles(r).to_vec()
        };
        Some((r, grips))
    }

    /// グラフの操作を当てる。断られたら文言を通知に出して false。表の大きさ（グラフで延びる）と
    /// グラフの控えを作り直すため、全シートを古い印にする。
    pub(crate) fn apply_chart(&mut self, edit: Edit) -> bool {
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.apply(edit) {
            Ok(a) => {
                self.note_applied(&a);
                self.changed(&a.warnings);
                self.charts.invalidate();
                true
            }
            Err(msg) => {
                self.notice = Some(msg);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_palette::{Command, Ctx, available};
    use crate::grid::{CellSource, HDR_H, HDR_W};
    use crate::sheet_view::{CellKey, load};
    use std::path::Path;

    const VP: (f32, f32) = (HDR_W + 2000.0, HDR_H + 1000.0);

    fn book(name: &str) -> Book {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (grids, w, f, prints, doc) =
            load(&dir.join("../../tests/fixtures").join(name)).unwrap_or_else(|e| panic!("{e}"));
        let sheets = grids
            .into_iter()
            .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
            .collect();
        let mut b = Book::from_parts(sheets, &w, f, prints, Some(doc))
            .unwrap_or_else(|| panic!("開けるはず"));
        b.notice = None;
        b
    }

    fn select(b: &mut Book, (r0, c0): (usize, usize), (r1, c1): (usize, usize)) {
        b.sel.collapse();
        b.state.sel = (r0, c0);
        b.sel.extend_from((r1, c1));
    }

    fn anchors(b: &Book) -> Vec<ChartAnchor> {
        b.chart_anchors()
    }

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    fn cell(row: i32, col: i32) -> CellAnchor {
        CellAnchor {
            row,
            col,
            row_off: 0,
            col_off: 0,
        }
    }

    /// 作ったグラフ（calc_basic の A1:C3 から棒）を選んだ本。
    fn with_chart() -> Book {
        let mut b = book("calc_basic.xlsx");
        select(&mut b, (0, 0), (2, 2));
        assert!(b.add_chart(NewKind::Bar), "{:?}", b.notice);
        b
    }

    /// 選んだグラフの中心（表の左上から）。
    fn center(b: &Book) -> (f32, f32) {
        let (o, _) = b.chart_outline(VP).unwrap_or_else(|| panic!("見えるはず"));
        (o.x + o.w / 2.0, o.y + o.h / 2.0)
    }

    #[test]
    fn chart_edit_shape_needs_two_rows_and_two_cols() {
        let rect = |r0, c0, r1, c1| ui_layout::Rect { r0, c0, r1, c1 };
        assert_eq!(shape_error(&rect(0, 0, 1, 1), None), None);
        assert_eq!(shape_error(&rect(0, 0, 0, 3), None), Some(BAD_SHAPE));
        assert_eq!(shape_error(&rect(0, 0, 3, 0), None), Some(BAD_SHAPE));
        assert_eq!(
            shape_error(&rect(0, 0, 5, 5), Some(Whole::Cols)),
            Some(WHOLE_RANGE)
        );
    }

    #[test]
    fn chart_edit_default_anchor_is_right_of_the_range_and_stays_on_the_sheet() {
        let rect = |r0, c0, r1, c1| ui_layout::Rect { r0, c0, r1, c1 };
        // A2:C4 → E2 から 8 列×15 行（C の右に D を1列あける）
        assert_eq!(
            default_anchor(&rect(1, 0, 3, 2), 0),
            ChartAnchor::TwoCell {
                from: cell(2, 5),
                to: cell(17, 13),
            }
        );
        // 右下の端: 最後の列・行で止める
        // 右に入力のある列（G まで）があれば、その先（I から）。
        let ChartAnchor::TwoCell { from, .. } = default_anchor(&rect(1, 0, 3, 2), 7) else {
            panic!("2点アンカーのはず");
        };
        assert_eq!(from, cell(2, 9));
        let far = default_anchor(&rect(SHEET_MAX_ROWS - 2, 0, SHEET_MAX_ROWS - 1, 16_383), 0);
        let max_c = SHEET_MAX_COLS as i32;
        let max_r = SHEET_MAX_ROWS as i32;
        assert_eq!(
            far,
            ChartAnchor::TwoCell {
                from: cell(max_r - NEW_ROWS, max_c - NEW_COLS),
                to: cell(max_r, max_c),
            }
        );
    }

    #[test]
    fn chart_edit_anchor_for_is_the_inverse_of_content_rect() {
        // 列 B は 100px、列 C は非表示、行は既定。表は 4 列×3 行（先は既定の大きさ）。
        let ca = Axis::new(4, COL_W, &[(1, 100.0), (2, 0.0)]);
        let ra = Axis::new(3, ROW_H, &[]);
        let two = ChartAnchor::TwoCell {
            from: cell(1, 1),
            to: cell(2, 2),
        };
        for want in [
            r(10.0, 5.0, 150.0, 40.0),
            r(COL_W + 30.0, 0.0, 300.0, 200.0),
            // 表より先
            r(2000.0, 900.0, 64.0, 32.0),
        ] {
            let a = anchor_for(&two, want, &ca, &ra);
            assert!(matches!(a, ChartAnchor::TwoCell { .. }));
            let got = chart_render::content_rect(&a, &ca, &ra);
            for (g, w) in [
                (got.x, want.x),
                (got.y, want.y),
                (got.w, want.w),
                (got.h, want.h),
            ] {
                assert!((g - w).abs() < 0.01, "{got:?} {want:?}");
            }
        }
        // 非表示の列 C の位置は D の始まり（オフセットは D の中）。
        let a = anchor_for(&two, r(COL_W + 100.0, 0.0, 10.0, 10.0), &ca, &ra);
        let ChartAnchor::TwoCell { from, .. } = a else {
            panic!("TwoCell のはず")
        };
        assert_eq!((from.col, from.col_off), (4, 0));
        // 置き方は変えない
        let one = ChartAnchor::OneCell {
            from: cell(1, 1),
            cx: 1,
            cy: 1,
        };
        assert_eq!(
            anchor_for(&one, r(COL_W + 5.0, ROW_H, 10.0, 20.0), &ca, &ra),
            ChartAnchor::OneCell {
                from: CellAnchor {
                    row: 2,
                    col: 2,
                    row_off: 0,
                    col_off: 47_625,
                },
                cx: 95_250,
                cy: 190_500,
            }
        );
        let abs = ChartAnchor::Absolute {
            x: 0,
            y: 0,
            cx: 1,
            cy: 1,
        };
        assert_eq!(
            anchor_for(&abs, r(1.0, 2.0, 0.0, 4.0), &ca, &ra),
            ChartAnchor::Absolute {
                x: 9525,
                y: 19_050,
                cx: 1,
                cy: 38_100,
            }
        );
        // シートの最後の列より先は最後の列で止める
        let a = anchor_for(&two, r(1.0e9, 0.0, 10.0, 10.0), &ca, &ra);
        let ChartAnchor::TwoCell { from, .. } = a else {
            panic!("TwoCell のはず")
        };
        assert_eq!(from.col, SHEET_MAX_COLS as i32);
        assert!(from.col_off > 0);
    }

    #[test]
    fn chart_edit_drag_moves_and_resizes_with_limits() {
        let from = r(100.0, 50.0, 200.0, 100.0);
        assert_eq!(
            drag_rect(Grip::Move, from, (10.0, -20.0)),
            r(110.0, 30.0, 200.0, 100.0)
        );
        // 左上より前へは出ない
        assert_eq!(
            drag_rect(Grip::Move, from, (-500.0, -500.0)),
            r(0.0, 0.0, 200.0, 100.0)
        );
        let br = Grip::Corner {
            right: true,
            bottom: true,
        };
        assert_eq!(
            drag_rect(br, from, (30.0, 40.0)),
            r(100.0, 50.0, 230.0, 140.0)
        );
        // 向かいの角を越えない
        assert_eq!(
            drag_rect(br, from, (-1000.0, -1000.0)),
            r(100.0, 50.0, MIN_SIZE, MIN_SIZE)
        );
        let tl = Grip::Corner {
            right: false,
            bottom: false,
        };
        assert_eq!(
            drag_rect(tl, from, (20.0, 10.0)),
            r(120.0, 60.0, 180.0, 90.0)
        );
        assert_eq!(
            drag_rect(tl, from, (1000.0, 1000.0)),
            r(300.0 - MIN_SIZE, 150.0 - MIN_SIZE, MIN_SIZE, MIN_SIZE)
        );
        assert_eq!(
            drag_rect(tl, from, (-1000.0, -1000.0)),
            r(0.0, 0.0, 300.0, 150.0)
        );
        let tr = Grip::Corner {
            right: true,
            bottom: false,
        };
        assert_eq!(drag_rect(tr, from, (5.0, 5.0)), r(100.0, 55.0, 205.0, 95.0));
    }

    #[test]
    fn chart_edit_grip_at_corners_then_body_within_the_clip() {
        let p = Placed {
            rect: r(100.0, 100.0, 200.0, 100.0),
            clip: r(100.0, 100.0, 150.0, 100.0),
        };
        let at = |x, y| grip_at(p, true, x, y);
        assert_eq!(
            at(100.0 + HANDLE_SLOP, 100.0 - HANDLE_SLOP),
            Some(Grip::Corner {
                right: false,
                bottom: false
            })
        );
        assert_eq!(
            at(300.0, 200.0),
            Some(Grip::Corner {
                right: true,
                bottom: true
            })
        );
        assert_eq!(at(150.0, 150.0), Some(Grip::Move));
        // 切り抜かれて見えない所・外は当たらない
        assert_eq!(at(260.0, 150.0), None);
        assert_eq!(at(100.0 - HANDLE_SLOP - 1.0, 150.0), None);
        // つまみを出さないときは角も本体
        assert_eq!(grip_at(p, false, 101.0, 101.0), Some(Grip::Move));
        assert_eq!(grip_at(p, false, 99.0, 99.0), None);
        assert_eq!(handles(p.rect)[3], r(296.0, 196.0, HANDLE, HANDLE));
    }

    #[test]
    fn chart_edit_gridlines_toggle_and_pie() {
        let mut b = with_chart();
        let grid = |b: &Book| b.selected_spec().map(|s| s.gridlines);
        assert_eq!(grid(&b), Some(true));
        assert!(b.toggle_chart_gridlines());
        assert_eq!(grid(&b), Some(false));
        assert!(b.set_chart_kind(NewKind::Pie));
        assert!(b.toggle_chart_gridlines());
        assert_eq!(grid(&b), Some(false));
        assert!(b.set_chart_kind(NewKind::Line));
        assert_eq!(grid(&b), Some(true));
    }

    #[test]
    fn chart_edit_colors_round_trip() {
        assert_eq!(from_color(to_color(0x12_34_56)), 0x12_34_56);
        assert_eq!(to_color(0xff_00_80), Color::rgb(0xff, 0, 0x80));
    }

    #[test]
    fn chart_edit_create_from_selection_selects_and_undo_removes() {
        let mut b = with_chart();
        let a = anchors(&b);
        assert_eq!(a.len(), 1);
        assert_eq!(b.chart_index(), Some(0));
        assert_eq!(
            a[0],
            ChartAnchor::TwoCell {
                from: cell(1, 7),
                to: cell(16, 15),
            }
        );
        let spec = b.selected_spec().unwrap_or_else(|| panic!("描けるはず"));
        assert_eq!(spec.kind, ChartKind::Bar);
        assert_eq!(spec.data, Some((0, (1, 1, 3, 3))));
        assert!(spec.legend);
        // 表がグラフの終わりまで延び、控えも取り直す
        assert!(b.src().cols() >= 15 && b.src().rows() >= 16);
        assert_eq!(b.chart_views().views.len(), 1);
        // 元に戻すと消えて、選択も外れる
        b.undo_redo(false, VP);
        assert!(anchors(&b).is_empty());
        assert_eq!(b.chart_index(), None);
        assert!(b.chart_outline(VP).is_none());
    }

    #[test]
    fn chart_edit_create_refuses_bad_ranges_with_a_reason() {
        let mut b = book("calc_basic.xlsx");
        select(&mut b, (0, 0), (0, 3));
        assert!(!b.add_chart(NewKind::Line));
        assert_eq!(b.notice.as_deref(), Some(BAD_SHAPE));
        assert!(anchors(&b).is_empty());
        assert!(b.doc.as_ref().is_some_and(|d| !d.wb.can_undo()));
    }

    #[test]
    fn chart_edit_click_selects_drag_moves_in_one_step() {
        let mut b = with_chart();
        let before = anchors(&b)[0];
        let (x, y) = center(&b);
        // 外を押すと選択が外れ、セルの押下へ進む
        assert!(!b.chart_mouse_down(HDR_W + 5.0, HDR_H + 5.0, VP));
        assert_eq!(b.chart_index(), None);
        // グラフを押して離すだけでは動かさない（元に戻すの歩数も増えない）
        assert!(b.chart_mouse_down(x, y, VP));
        assert_eq!(b.chart_index(), Some(0));
        assert!(b.chart_dragging());
        assert!(!b.chart_end_drag());
        assert_eq!(anchors(&b)[0], before);
        // ドラッグで 1 列ぶん右へ
        assert!(b.chart_mouse_down(x, y, VP));
        assert!(b.chart_drag(x + COL_W, y));
        assert!(!b.chart_drag(x + COL_W, y));
        // ドラッグ中は当てない（枠だけ動く）
        assert_eq!(anchors(&b)[0], before);
        let (o, grips) = b.chart_outline(VP).unwrap_or_else(|| panic!("見えるはず"));
        assert_eq!(grips.len(), 4);
        assert!((o.x + o.w / 2.0 - (x + COL_W)).abs() < 0.01);
        assert!(b.chart_end_drag());
        assert_eq!(
            anchors(&b)[0],
            ChartAnchor::TwoCell {
                from: cell(1, 8),
                to: cell(16, 16),
            }
        );
        assert_eq!(b.chart_index(), Some(0));
        // 1 歩で戻る（作成の前までは戻らない）
        b.undo_redo(false, VP);
        assert_eq!(anchors(&b), vec![before]);
    }

    #[test]
    fn chart_edit_corner_resizes_and_cancel_does_not_apply() {
        let mut b = with_chart();
        let (o, _) = b.chart_outline(VP).unwrap_or_else(|| panic!("見えるはず"));
        let (x, y) = (o.x + o.w, o.y + o.h);
        assert!(b.chart_mouse_down(x, y, VP));
        assert!(b.chart_drag(x - COL_W, y - ROW_H));
        // 外で離した: 当てない
        b.chart_cancel_drag();
        assert!(!b.chart_dragging());
        assert!(!b.chart_end_drag());
        assert_eq!(
            anchors(&b)[0],
            ChartAnchor::TwoCell {
                from: cell(1, 7),
                to: cell(16, 15),
            }
        );
        assert!(b.chart_mouse_down(x, y, VP));
        assert!(b.chart_drag(x - COL_W, y - ROW_H));
        assert!(b.chart_end_drag());
        assert_eq!(
            anchors(&b)[0],
            ChartAnchor::TwoCell {
                from: cell(1, 7),
                to: cell(15, 14),
            }
        );
    }

    #[test]
    fn chart_edit_delete_and_escape_keys_touch_the_chart_not_cells() {
        let mut b = with_chart();
        let a1 = b.src().input(0, 0);
        let (x, y) = center(&b);
        b.key(CellKey::ClearCopy, VP);
        assert_eq!(b.chart_index(), None);
        assert_eq!(anchors(&b).len(), 1);
        // 選択はセルの範囲 A1:C3 のまま。Delete はグラフだけを消す
        assert!(b.chart_mouse_down(x, y, VP));
        b.chart_end_drag();
        b.key(CellKey::Clear, VP);
        assert!(anchors(&b).is_empty());
        assert_eq!(b.chart_index(), None);
        assert_eq!(b.src().input(0, 0), a1);
        // ほかのキーは選択を外してセルへ
        b.undo_redo(false, VP);
        assert!(b.chart_mouse_down(x, y, VP));
        b.chart_end_drag();
        b.key(
            CellKey::Move {
                dr: 1,
                dc: 0,
                extend: false,
            },
            VP,
        );
        assert_eq!(b.chart_index(), None);
        assert_eq!(anchors(&b).len(), 1);
    }

    #[test]
    fn chart_edit_panel_changes_are_one_step_each() {
        let mut b = with_chart();
        assert_eq!(b.chart_text(ChartField::Title).as_deref(), Some(""));
        assert!(b.set_chart_text(ChartField::Title, "売上".into()));
        assert!(b.set_chart_text(ChartField::YTitle, "円".into()));
        assert!(b.toggle_chart_legend());
        assert!(b.set_series_color(1, Some(0xff0000)));
        let s = b.selected_spec().unwrap_or_else(|| panic!("描けるはず"));
        assert_eq!(s.title.as_deref(), Some("売上"));
        assert_eq!(s.y_title.as_deref(), Some("円"));
        assert!(!s.legend);
        assert_eq!(s.colors.len(), 2);
        assert_eq!(s.colors[1], Some(Color::rgb(0xff, 0, 0)));
        // 同じ値は当てない（歩数が増えない）
        assert!(b.set_chart_text(ChartField::Title, "売上".into()));
        // データ範囲（表示はシート名つき）
        let name = b.sheets[0].0.clone();
        assert_eq!(
            b.chart_text(ChartField::Data),
            Some(crate::formula_input::ref_text(Some(&name), (0, 0), (2, 2)))
        );
        assert!(b.set_chart_text(ChartField::Data, "$A$1:$B$4".into()));
        assert_eq!(
            b.selected_spec().and_then(|s| s.data),
            Some((0, (1, 1, 4, 2)))
        );
        assert!(!b.set_chart_text(ChartField::Data, "A1:".into()));
        assert_eq!(b.notice.as_deref(), Some(BAD_DATA));
        assert!(!b.set_chart_text(ChartField::Data, "'無いシート'!A1:B2".into()));
        assert_eq!(b.notice.as_deref(), Some(NO_SHEET));
        // ppew-sml の上限の文言をそのまま出す
        b.notice = None;
        assert!(!b.set_chart_text(ChartField::Data, "A1:A5".into()));
        assert!(b.notice.is_some());
        // 円は軸のタイトルの欄を使えない
        assert!(b.set_chart_kind(NewKind::Pie));
        assert_eq!(b.chart_text(ChartField::XTitle), None);
        assert_eq!(b.chart_text(ChartField::YTitle), None);
        assert_eq!(
            NewKind::of(&b.selected_spec().map(|s| s.kind).unwrap_or_default()),
            Some(NewKind::Pie)
        );
        // 6 歩（タイトル・軸・凡例・色・範囲・種類）を戻すと作った直後
        for _ in 0..6 {
            b.undo_redo(false, VP);
        }
        assert_eq!(anchors(&b).len(), 1);
        b.chart_sel = Some(ChartSel {
            index: 0,
            drag: None,
        });
        let s = b.selected_spec().unwrap_or_else(|| panic!("描けるはず"));
        assert_eq!((s.title, s.legend, s.kind), (None, true, ChartKind::Bar));
    }

    #[test]
    fn chart_edit_panel_field_opens_and_commits() {
        use crate::format_panel::Field;
        let mut b = with_chart();
        let f = Field::Chart(ChartField::Title);
        assert!(b.field_enabled(f));
        b.open_field(f);
        b.type_text(None, "題");
        b.commit_field();
        assert!(b.field.is_none());
        assert_eq!(
            b.selected_spec().and_then(|s| s.title).as_deref(),
            Some("題")
        );
        // 選んでいないときは使えない
        b.chart_sel = None;
        assert!(!b.field_enabled(f));
    }

    #[test]
    fn chart_edit_unsupported_chart_refuses_changes() {
        let mut b = book("sheet_charts.xlsx");
        let n = anchors(&b).len();
        let wb = &b.doc.as_ref().unwrap_or_else(|| panic!("本")).wb;
        let i = (0..n)
            .find(|&i| wb.chart_spec(0, i).is_none())
            .unwrap_or_else(|| panic!("未対応のグラフがあるはず"));
        b.chart_sel = Some(ChartSel {
            index: i,
            drag: None,
        });
        assert!(!b.set_chart_kind(NewKind::Line));
        assert_eq!(b.notice.as_deref(), Some(UNSUPPORTED));
        assert_eq!(b.chart_text(ChartField::Title), None);
    }

    #[test]
    fn chart_edit_reader_mode_stops_a_drag_in_progress() {
        let mut b = with_chart();
        let before = anchors(&b);
        let (x, y) = center(&b);
        assert!(b.chart_mouse_down(x, y, VP));
        assert!(b.chart_drag(x + 100.0, y));
        assert!(b.toggle_reader());
        assert!(!b.chart_end_drag());
        assert_eq!(anchors(&b), before);
    }

    #[test]
    fn chart_edit_same_kind_button_does_not_rebuild() {
        let mut b = with_chart();
        let can = |b: &Book| b.doc.as_ref().is_some_and(|d| d.wb.can_redo());
        // 棒のまま「棒」を押しても歩数が増えない（元に戻すと作成の前）
        assert!(b.set_chart(|s| s.kind = ChartKind::BarStacked));
        assert!(b.set_chart_kind(NewKind::Bar));
        assert_eq!(
            b.selected_spec().map(|s| s.kind),
            Some(ChartKind::BarStacked)
        );
        b.undo_redo(false, VP);
        assert_eq!(anchors(&b).len(), 1);
        assert!(can(&b));
    }

    #[test]
    fn chart_edit_reader_mode_only_selects() {
        let mut b = with_chart();
        let (x, y) = center(&b);
        b.chart_sel = None;
        assert!(b.toggle_reader());
        assert!(b.chart_mouse_down(x, y, VP));
        assert_eq!(b.chart_index(), Some(0));
        assert!(!b.chart_dragging());
        assert!(!b.chart_drag(x + 100.0, y));
        assert!(b.chart_outline(VP).is_some_and(|(_, g)| g.is_empty()));
        // 消す・変える・作るは断る
        b.key(CellKey::Clear, VP);
        assert_eq!(anchors(&b).len(), 1);
        assert!(!b.delete_chart());
        assert!(!b.set_chart_kind(NewKind::Line));
        assert!(!b.add_chart(NewKind::Bar));
        assert_eq!(anchors(&b).len(), 1);
        // Esc で外せる
        b.key(CellKey::ClearCopy, VP);
        assert_eq!(b.chart_index(), None);
        // コマンド検索も断る
        let ctx = Ctx::of(&b);
        assert_eq!(
            available(Command::AddChart(NewKind::Bar), &ctx),
            Err(crate::reader_mode::BLOCKED)
        );
    }

    #[test]
    fn chart_edit_switching_sheets_drops_the_selection() {
        let mut b = book("sheet_charts.xlsx");
        b.chart_sel = Some(ChartSel {
            index: 0,
            drag: None,
        });
        assert!(b.switch(1));
        assert_eq!(b.chart_index(), None);
    }
}

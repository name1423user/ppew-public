//! グラフの作成・変更・移動・削除（SH-M4-2a、PLAN sheets M4-T02、AC-020・AC-021）。
//!
//! どれもブック全体のグラフの控え（`SheetSnap::charts`）で1歩で戻す。保存は chart_save.rs が
//! 開いた時の控え（`History::charts_open`）と比べて、変えたグラフの部品だけを書き換える。

use super::{CellRange, Done, Edit};
use crate::chart::{ChartAnchor, ChartContent, ChartSpec, SheetChart, StoredChart};
use crate::{CellAnchor, Workbook, in_grid};
use ppew_core::model::{Chart, ChartKind, ChartSeries, Color};
use ppew_ooxml::SeriesRefs;

/// 1つのグラフの系列の数の上限（Excel と同じ）。
pub const CHART_MAX_SERIES: i32 = 255;
/// タイトル・軸のタイトルの文字数の上限（Excel と同じ）。
pub const CHART_TITLE_MAX_CHARS: usize = 255;
/// 置き場所の位置・大きさ（EMU）の上限（ECMA-376 の ST_PositiveCoordinate の最大）。
pub const CHART_EMU_MAX: i64 = 27_273_042_316_900;

const NO_CHART: &str = "そのグラフ・画像はありません";
const NO_DATA: &str = "グラフのデータ範囲を選んでください";
const BAD_RANGE: &str =
    "グラフのデータ範囲は2行・2列以上にしてください（1行目が系列名、1列目が分類）";
const TOO_BIG: &str = "グラフのデータ範囲が広すぎます";
const UNSUPPORTED: &str = "このグラフは未対応の種類のため変更できません";
const PICTURE: &str = "画像には種類やデータ範囲を設定できません";
const BAD_KIND: &str = "その種類のグラフは作れません";
const LONG_TITLE: &str = "グラフのタイトルが長すぎます";
const BAD_ANCHOR: &str = "グラフ・画像の位置と大きさが正しくありません";
const OTHER_ANCHOR: &str = "グラフ・画像の置き方（セルに合わせる・合わせない）は変えられません";

impl Workbook {
    /// グラフの操作を当てる。失敗したら何も変えない。
    pub(super) fn run_chart(&mut self, edit: &Edit) -> Result<Done, String> {
        let sheet = match *edit {
            Edit::AddChart { sheet, .. }
            | Edit::AddPicture { sheet, .. }
            | Edit::SetChart { sheet, .. }
            | Edit::MoveChart { sheet, .. }
            | Edit::DeleteChart { sheet, .. } => sheet,
            _ => return Err(NO_CHART.to_string()),
        };
        self.model.workbook.worksheet(sheet)?;
        let mut list = self.charts.get(sheet as usize).cloned().unwrap_or_default();
        match edit {
            Edit::AddChart { anchor, spec, .. } => {
                check_anchor(anchor)?;
                spec.data.ok_or(NO_DATA)?;
                let mut c = StoredChart {
                    chart: SheetChart {
                        anchor: *anchor,
                        part: String::new(),
                        content: ChartContent::Chart(Chart::default()),
                        gridlines: false,
                        axis_titles: Default::default(),
                    },
                    refs: Vec::new(),
                    spec: None,
                    origin: None,
                };
                self.set_spec(&mut c, spec)?;
                list.push(c);
            }
            Edit::AddPicture { anchor, data, .. } => {
                check_anchor(anchor)?;
                let checked = ppew_core::image::check_image(data.to_vec())?;
                list.push(StoredChart {
                    chart: SheetChart {
                        anchor: *anchor,
                        part: String::new(),
                        content: ChartContent::Picture(crate::SheetPicture {
                            data: checked.data,
                            format: Some(checked.ext),
                        }),
                        gridlines: false,
                        axis_titles: Default::default(),
                    },
                    refs: Vec::new(),
                    spec: None,
                    origin: None,
                });
            }
            Edit::SetChart { index, spec, .. } => {
                let c = list.get_mut(*index).ok_or(NO_CHART)?;
                self.set_spec(c, spec)?;
            }
            Edit::MoveChart { index, anchor, .. } => {
                let c = list.get_mut(*index).ok_or(NO_CHART)?;
                check_anchor(anchor)?;
                if std::mem::discriminant(anchor) != std::mem::discriminant(&c.chart.anchor) {
                    return Err(OTHER_ANCHOR.to_string());
                }
                c.chart.anchor = *anchor;
            }
            Edit::DeleteChart { index, .. } => {
                if *index >= list.len() {
                    return Err(NO_CHART.to_string());
                }
                list.remove(*index);
            }
            _ => return Err(NO_CHART.to_string()),
        }
        let mut snap = self.snap(sheet)?;
        let mut all = self.charts.clone();
        if all.len() <= sheet as usize {
            all.resize(sheet as usize + 1, Vec::new());
        }
        if let Some(slot) = all.get_mut(sheet as usize) {
            *slot = list;
        }
        snap.charts = Some(std::mem::replace(&mut self.charts, all));
        Ok((Vec::new(), Some((sheet, snap))))
    }

    /// 行・列の挿入削除に、グラフの参照・データ範囲・置き場所を付いていかせる（参照の式は `f` が動かす）。
    /// 開いた時の控えにも同じに当てるので、利用者が変えていないグラフは「変更なし」のまま。
    pub(super) fn shift_charts(
        &mut self,
        st: &super::Structure,
        mut f: impl FnMut(&str) -> Option<String>,
    ) {
        // 複製したシートのグラフは元のシートと同じ置き場所の番号を持つので、開いた時の控え
        // （`charts_open`）は動かさない（控えは `sheet_open` の側）
        let moved = self.model.workbook.worksheets.get(st.sheet as usize);
        let moved = moved.map(|w| w.sheet_id);
        let dup = moved.is_some_and(|id| self.duplicated_from(id).is_some());
        let here = self.charts.get(st.sheet as usize).filter(|_| !dup);
        let here: Vec<_> = here
            .into_iter()
            .flatten()
            .map(|c| c.origin.clone())
            .collect();
        let end = |a: &mut CellAnchor| {
            // 消える行・列に掛かる端は、消えた所のすぐ後へ寄せる（保存の struct_save と同じ）
            let x = if st.cols { &mut a.col } else { &mut a.row };
            *x = st.map(*x).unwrap_or(st.at);
        };
        let mut fix = |c: &mut StoredChart, here: bool| {
            for r in &mut c.refs {
                for t in [&mut r.name, &mut r.cat, &mut r.val, &mut r.x] {
                    if let Some(t) = t
                        && let Some(n) = f(t)
                    {
                        *t = n;
                    }
                }
            }
            if let Some(spec) = &mut c.spec
                && let Some((s, (r0, c0, r1, c1))) = spec.data
                && s == st.sheet
            {
                let span = |a, b| super::map_span(st, a, b);
                spec.data = if st.cols {
                    span(c0, c1).map(|(a, b)| (s, (r0, a, r1, b)))
                } else {
                    span(r0, r1).map(|(a, b)| (s, (a, c0, b, c1)))
                };
            }
            if here {
                match &mut c.chart.anchor {
                    ChartAnchor::TwoCell { from, to } => {
                        end(from);
                        end(to);
                    }
                    ChartAnchor::OneCell { from, .. } => end(from),
                    ChartAnchor::Absolute { .. } => {}
                }
            }
        };
        for (s, list) in (0u32..).zip(&mut self.charts) {
            list.iter_mut().for_each(|c| fix(c, s == st.sheet));
        }
        for c in self.history.charts_open.iter_mut().flatten() {
            let on = here.contains(&c.origin);
            fix(c, on);
        }
        for (id, list) in &mut self.history.sheet_open {
            let on = Some(*id) == moved;
            list.iter_mut().for_each(|c| fix(c, on));
        }
    }

    /// 開いた時のグラフを控える（読み込みの最後に1回）。
    pub(crate) fn keep_open_charts(&mut self) {
        self.history.charts_open = self.charts.clone();
        let ids = self.model.workbook.worksheets.iter().map(|w| w.sheet_id);
        self.history.sheet_open = ids.zip(self.charts.iter().cloned()).collect();
    }

    /// 開いた時のグラフ（シートごと）。
    pub(crate) fn charts_open(&self) -> &[Vec<StoredChart>] {
        &self.history.charts_open
    }

    /// `c` の中身を `spec` にする。データ範囲が変わったときだけ系列を作り直す。
    fn set_spec(&self, c: &mut StoredChart, spec: &ChartSpec) -> Result<(), String> {
        let spec = normalize(spec)?;
        if c.chart.content.is_picture() {
            return Err(PICTURE.to_string());
        }
        let ChartContent::Chart(old) = &c.chart.content else {
            return Err(UNSUPPORTED.to_string());
        };
        let mut chart = old.clone();
        let mut refs = c.refs.clone();
        if spec.data != c.spec.as_ref().and_then(|s| s.data) {
            refs = self.refs_from(spec.data.ok_or(NO_DATA)?)?;
            chart.series = vec![ChartSeries::default(); refs.len()];
            chart.categories.clear();
        }
        // 散布図の x と、ほかの種類の分類は同じ参照を使い回す
        let scatter = spec.kind == ChartKind::Scatter;
        for r in &mut refs {
            if scatter && r.x.is_none() {
                r.x = r.cat.take();
            } else if !scatter && r.cat.is_none() {
                r.cat = r.x.take();
            }
        }
        if scatter {
            chart.categories.clear();
        } else {
            chart.series.iter_mut().for_each(|s| s.x_values.clear());
        }
        let mut spec = spec;
        spec.colors.resize(chart.series.len(), None);
        for (s, col) in chart.series.iter_mut().zip(&spec.colors) {
            s.color = *col;
        }
        chart.kind = spec.kind.clone();
        chart.title = spec.title.clone();
        chart.show_legend = spec.legend;
        chart.legend_bottom &= spec.legend;
        self.overlay(&mut chart, &refs);
        c.chart.content = ChartContent::Chart(chart);
        c.chart.gridlines = spec.gridlines;
        c.chart.axis_titles = [spec.x_title.clone(), spec.y_title.clone()];
        c.refs = refs;
        c.spec = Some(spec);
        Ok(())
    }

    /// データ範囲から系列の参照を作る（1行目が系列名、1列目が分類、残りの列が1列ずつ系列）。
    fn refs_from(&self, (sheet, range): (u32, CellRange)) -> Result<Vec<SeriesRefs>, String> {
        let names = self.sheet_names();
        let name = names.get(sheet as usize).ok_or(NO_DATA)?;
        let (r0, c0, r1, c1) = range;
        if !(in_grid(r0, c0) && in_grid(r1, c1)) || r1 <= r0 || c1 <= c0 {
            return Err(BAD_RANGE.to_string());
        }
        let cells = (i64::from(r1 - r0) + 1) * (i64::from(c1 - c0) + 1);
        if c1 - c0 > CHART_MAX_SERIES || cells as u64 > crate::CHART_RANGE_MAX_CELLS {
            return Err(TOO_BIG.to_string());
        }
        let q = format!("'{}'", name.replace('\'', "''"));
        let col = crate::save::col_name;
        let span = |c: i32| format!("{q}!${0}${1}:${0}${2}", col(c), r0 + 1, r1);
        Ok((c0 + 1..=c1)
            .map(|c| SeriesRefs {
                name: Some(format!("{q}!${}${r0}", col(c))),
                cat: Some(span(c0)),
                val: Some(span(c)),
                x: None,
            })
            .collect())
    }
}

/// 入力の確かめと整え（空のタイトルは無し、色の不透明度は捨てる）。
fn normalize(spec: &ChartSpec) -> Result<ChartSpec, String> {
    if matches!(spec.kind, ChartKind::Unsupported(_)) {
        return Err(BAD_KIND.to_string());
    }
    let title = |t: &Option<String>| -> Result<Option<String>, String> {
        match t {
            Some(t) if t.chars().count() > CHART_TITLE_MAX_CHARS => Err(LONG_TITLE.to_string()),
            Some(t) if !t.is_empty() => Ok(Some(t.clone())),
            _ => Ok(None),
        }
    };
    // 円には軸が無いので軸のタイトルは持たない（保存しても残らない）
    let axis = |t: &Option<String>| match spec.kind {
        ChartKind::Pie => Ok(None),
        _ => title(t),
    };
    Ok(ChartSpec {
        kind: spec.kind.clone(),
        title: title(&spec.title)?,
        legend: spec.legend,
        gridlines: spec.gridlines && spec.kind != ChartKind::Pie,
        x_title: axis(&spec.x_title)?,
        y_title: axis(&spec.y_title)?,
        colors: spec
            .colors
            .iter()
            .map(|c| c.map(|c| Color::rgb(c.r, c.g, c.b)))
            .collect(),
        data: spec.data,
    })
}

fn check_anchor(a: &ChartAnchor) -> Result<(), String> {
    let emu = |v: i64| (0..=CHART_EMU_MAX).contains(&v);
    let size = |v: i64| (1..=CHART_EMU_MAX).contains(&v);
    let cell = |c: &CellAnchor| in_grid(c.row, c.col) && emu(c.row_off) && emu(c.col_off);
    let ok = match a {
        ChartAnchor::TwoCell { from, to } => {
            cell(from)
                && cell(to)
                && (to.row, to.row_off) >= (from.row, from.row_off)
                && (to.col, to.col_off) >= (from.col, from.col_off)
        }
        ChartAnchor::OneCell { from, cx, cy } => cell(from) && size(*cx) && size(*cy),
        ChartAnchor::Absolute { x, y, cx, cy } => emu(*x) && emu(*y) && size(*cx) && size(*cy),
    };
    if ok {
        Ok(())
    } else {
        Err(BAD_ANCHOR.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(row: i32, col: i32, off: i64) -> CellAnchor {
        CellAnchor {
            row,
            col,
            row_off: off,
            col_off: off,
        }
    }

    #[test]
    fn chart_edit_anchor_limits_exact_and_one_over() {
        let abs = |x, cx| ChartAnchor::Absolute { x, y: 0, cx, cy: 1 };
        assert!(check_anchor(&abs(CHART_EMU_MAX, CHART_EMU_MAX)).is_ok());
        assert!(check_anchor(&abs(CHART_EMU_MAX + 1, 1)).is_err());
        assert!(check_anchor(&abs(0, CHART_EMU_MAX + 1)).is_err());
        assert!(check_anchor(&abs(-1, 1)).is_err());
        assert!(check_anchor(&abs(0, 0)).is_err());
        let two = |from, to| ChartAnchor::TwoCell { from, to };
        assert!(check_anchor(&two(at(1, 1, 0), at(1_048_576, 16_384, CHART_EMU_MAX))).is_ok());
        assert!(check_anchor(&two(at(1, 1, 0), at(1_048_577, 1, 0))).is_err());
        // 終わりが始まりより前
        assert!(check_anchor(&two(at(3, 3, 5), at(3, 3, 4))).is_err());
        assert!(check_anchor(&two(at(3, 3, 5), at(3, 3, 5))).is_ok());
        let one = ChartAnchor::OneCell {
            from: at(1, 1, 0),
            cx: 1,
            cy: CHART_EMU_MAX,
        };
        assert!(check_anchor(&one).is_ok());
    }

    #[test]
    fn chart_edit_title_limit_exact_and_one_over() {
        let mut s = ChartSpec {
            kind: ChartKind::Bar,
            title: Some("あ".repeat(CHART_TITLE_MAX_CHARS)),
            legend: true,
            gridlines: true,
            x_title: Some(String::new()),
            y_title: None,
            colors: vec![Some(Color {
                r: 1,
                g: 2,
                b: 3,
                a: 9,
            })],
            data: None,
        };
        let n = normalize(&s).unwrap();
        assert_eq!(n.x_title, None);
        assert_eq!(n.colors, vec![Some(Color::rgb(1, 2, 3))]);
        s.y_title = Some("a".repeat(CHART_TITLE_MAX_CHARS + 1));
        assert_eq!(normalize(&s), Err(LONG_TITLE.to_string()));
        s.y_title = None;
        s.kind = ChartKind::Unsupported("radarChart".into());
        assert_eq!(normalize(&s), Err(BAD_KIND.to_string()));
    }

    #[test]
    fn chart_edit_series_limit_exact_and_one_over() {
        let wb = crate::tests::blank();
        let refs = wb.refs_from((0, (1, 1, 2, 1 + CHART_MAX_SERIES))).unwrap();
        assert_eq!(refs.len(), CHART_MAX_SERIES as usize);
        assert_eq!(
            wb.refs_from((0, (1, 1, 2, 2 + CHART_MAX_SERIES))),
            Err(TOO_BIG.to_string())
        );
        // セルの数の上限: ちょうどは作れる、1行超えると断る
        let rows = (crate::CHART_RANGE_MAX_CELLS / 2) as i32;
        assert!(wb.refs_from((0, (1, 1, rows, 2))).is_ok());
        assert_eq!(
            wb.refs_from((0, (1, 1, rows + 1, 2))),
            Err(TOO_BIG.to_string())
        );
        assert_eq!(wb.refs_from((0, (1, 1, 1, 3))), Err(BAD_RANGE.to_string()));
        assert_eq!(wb.refs_from((0, (1, 1, 5, 1))), Err(BAD_RANGE.to_string()));
        assert_eq!(wb.refs_from((1, (1, 1, 5, 3))), Err(NO_DATA.to_string()));
        assert_eq!(
            wb.refs_from((0, (2, 1, 4, 2))).unwrap(),
            vec![SeriesRefs {
                name: Some("'Sheet1'!$B$2".into()),
                cat: Some("'Sheet1'!$A$3:$A$4".into()),
                val: Some("'Sheet1'!$B$3:$B$4".into()),
                x: None,
            }]
        );
        // 始まりだけ表の外でも断る
        assert_eq!(wb.refs_from((0, (0, 1, 5, 3))), Err(BAD_RANGE.to_string()));
    }

    #[test]
    fn chart_edit_one_cell_anchor_needs_all_parts() {
        let one = |from, cx, cy| check_anchor(&ChartAnchor::OneCell { from, cx, cy });
        assert!(one(at(1, 1, 0), 1, 1).is_ok());
        assert!(one(at(0, 1, 0), 1, 1).is_err());
        assert!(one(at(1, 1, 0), 0, 1).is_err());
        assert!(one(at(1, 1, 0), 1, 0).is_err());
    }

    #[test]
    fn chart_edit_add_to_book_without_chart_list() {
        // 新しい本はシートごとのグラフの控えを持たない（足すときに伸ばす）
        let mut wb = crate::tests::blank();
        assert!(wb.charts.is_empty());
        wb.apply(Edit::AddChart {
            sheet: 0,
            anchor: ChartAnchor::Absolute {
                x: 0,
                y: 0,
                cx: 10,
                cy: 10,
            },
            spec: ChartSpec {
                kind: ChartKind::Bar,
                title: None,
                legend: true,
                gridlines: true,
                x_title: None,
                y_title: None,
                colors: vec![],
                data: Some((0, (1, 1, 3, 2))),
            },
        })
        .unwrap();
        assert_eq!(wb.charts(0).len(), 1);
    }
}

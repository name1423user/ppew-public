//! 結合を続けて当てるときの速さ（SH-M5-4c5）。IronCalc の `merge_cells` は結合の一覧を1回の結合で
//! 3 回なめる（重なりの判定 2 回と、隠れるセルごとの `is_covered_cell`）ので、1つずつ N 個結合すると
//! N の2乗になる（1 万個で 112ms、10 万個で 10 秒）。重なりはここで索引を引いて判定し、IronCalc には
//! 一覧を空にして渡す（IronCalc 自身も行・列の挿入で同じく一覧を外して戻す。actions.rs:638）。
//! 一覧は結合の前の並び＋足した分に戻すので、並び（保存の XML の順）は前と同じ。
use super::CellRange;
use crate::Workbook;
use ironcalc::base::expressions::types::Area;
use ironcalc::base::types::MergedCell;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

/// 索引の升の大きさ（行・列）。1つの結合は掛かる升すべてに入る。
const BUCKET_ROWS: i64 = 64;
const BUCKET_COLS: i64 = 16;
/// これより多くの升に掛かる結合（ファイルから読んだ広い結合・壊れた結合）は升に入れず、毎回なめる。
const BUCKET_MAX: i64 = 4_096;
/// 引く範囲の升の上限（結合できる範囲は `MERGE_MAX_CELLS` までなので、1列×最終行の 16,384 升に収まる）。
const QUERY_MAX: i64 = 1 << 15;

/// シートの結合の索引。升 → 結合の一覧の中の位置。続けて結合するあいだだけ持ち、ほかの操作・
/// 元に戻す・やり直すで捨てる（次の結合で作り直す）。
#[derive(Debug)]
pub(crate) struct MergeIdx {
    sheet: u32,
    len: usize,
    buckets: HashMap<(i64, i64), Vec<usize>>,
    /// 升に入れなかった結合の位置。
    big: Vec<usize>,
}

/// 範囲 `(r0, c0, r1, c1)`（1 始まり・両端を含む）の升。升の数が `max` を超えるか範囲が
/// 正しくなければ `None`。
fn buckets((r0, c0, r1, c1): (i64, i64, i64, i64), max: i64) -> Option<Vec<(i64, i64)>> {
    if r0 < 1 || c0 < 1 || r0 > r1 || c0 > c1 {
        return None;
    }
    let rs = (r0 - 1) / BUCKET_ROWS..=(r1 - 1) / BUCKET_ROWS;
    let cs = (c0 - 1) / BUCKET_COLS..=(c1 - 1) / BUCKET_COLS;
    let n = (rs.end() - rs.start() + 1) * (cs.end() - cs.start() + 1);
    if n > max {
        return None;
    }
    Some(rs.flat_map(|r| cs.clone().map(move |c| (r, c))).collect())
}

fn span(m: &MergedCell) -> (i64, i64, i64, i64) {
    let (r, c) = (i64::from(m.row), i64::from(m.column));
    (
        r,
        c,
        r + i64::from(m.height) - 1,
        c + i64::from(m.width) - 1,
    )
}

impl MergeIdx {
    fn new(sheet: u32, list: &[MergedCell]) -> Self {
        let mut idx = MergeIdx {
            sheet,
            len: 0,
            buckets: HashMap::new(),
            big: Vec::new(),
        };
        for m in list {
            idx.push(m);
        }
        idx
    }

    fn push(&mut self, m: &MergedCell) {
        match buckets(span(m), BUCKET_MAX) {
            Some(bs) => {
                for b in bs {
                    self.buckets.entry(b).or_default().push(self.len);
                }
            }
            None => self.big.push(self.len),
        }
        self.len += 1;
    }

    /// 範囲に掛かりうる結合の位置（重なるかは呼び手が確かめる）。範囲の升が多すぎれば全部。
    fn candidates(&self, range: CellRange) -> Vec<usize> {
        let (r0, c0, r1, c1) = range;
        let r = (i64::from(r0), i64::from(c0), i64::from(r1), i64::from(c1));
        let Some(bs) = buckets(r, QUERY_MAX) else {
            return (0..self.len).collect();
        };
        let mut out: Vec<usize> = bs
            .iter()
            .filter_map(|b| self.buckets.get(b))
            .flatten()
            .chain(&self.big)
            .copied()
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }
}

impl Workbook {
    /// 範囲に重なる結合のうち、一覧でいちばん前のもの（IronCalc の `check_merge_range` と同じ）。
    fn merge_hit(&mut self, sheet: u32, range: CellRange) -> Result<Option<MergedCell>, String> {
        let list = &self.model.workbook.worksheet(sheet)?.merged_cells;
        let stale = self
            .history
            .merge_idx
            .as_ref()
            .is_none_or(|i| i.sheet != sheet || i.len != list.len());
        if stale {
            self.history.merge_idx = Some(MergeIdx::new(sheet, list));
        }
        let list = &self.model.workbook.worksheet(sheet)?.merged_cells;
        let Some(idx) = &self.history.merge_idx else {
            return Ok(None);
        };
        let (r0, c0, r1, c1) = range;
        let (w, h) = (c1 - c0 + 1, r1 - r0 + 1);
        Ok(idx
            .candidates(range)
            .into_iter()
            .filter_map(|i| list.get(i))
            .find(|m| m.intersects(r0, c0, w, h))
            .copied())
    }

    /// `Model::merge_cells` と同じ結果を、結合の一覧をなめずに得る。
    pub(super) fn merge_indexed(&mut self, area: &Area) -> Result<(), String> {
        let sheet = area.sheet;
        let range = (
            area.row,
            area.column,
            area.row + area.height - 1,
            area.column + area.width - 1,
        );
        // 1セルの範囲は IronCalc が重なりより先に断る（文言を同じにする）
        if (area.width > 1 || area.height > 1)
            && let Some(m) = self.merge_hit(sheet, range)?
        {
            return Err(format!(
                "Range intersects the merged cell at row {}, column {}",
                m.row, m.column
            ));
        }
        let old = std::mem::take(&mut self.model.workbook.worksheet_mut(sheet)?.merged_cells);
        let model = &mut self.model;
        let r = catch_unwind(AssertUnwindSafe(|| model.merge_cells(area)));
        // 落ちても失敗しても一覧を戻す（足した分は後ろに付ける。失敗は呼び手がシートの控えで戻す）
        let ws = self.model.workbook.worksheet_mut(sheet)?;
        let added = std::mem::replace(&mut ws.merged_cells, old);
        ws.merged_cells.extend(added.iter().copied());
        match r {
            Ok(Ok(())) => {
                if let Some(idx) = self.history.merge_idx.as_mut().filter(|i| i.sheet == sheet) {
                    for m in &added {
                        idx.push(m);
                    }
                }
                Ok(())
            }
            Ok(Err(e)) => Err(e),
            Err(p) => resume_unwind(p),
        }
    }

    /// 試験用: 索引で引いた重なりが、一覧をなめた結果と同じか。
    #[cfg(test)]
    pub(crate) fn merge_hit_matches_scan(&mut self, sheet: u32, range: CellRange) -> bool {
        let (r0, c0, r1, c1) = range;
        let scan = self.model.workbook.worksheet(sheet).ok().and_then(|ws| {
            ws.merged_cells
                .iter()
                .find(|m| m.intersects(r0, c0, c1 - c0 + 1, r1 - r0 + 1))
                .copied()
        });
        self.merge_hit(sheet, range).ok().flatten() == scan
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{BorderChange, BorderTarget};
    use crate::{Edit, FormatChange, LineStyle};
    use ironcalc::base::types::Link;

    fn area((r0, c0, r1, c1): CellRange) -> Area {
        Area {
            sheet: 0,
            row: r0,
            column: c0,
            width: c1 - c0 + 1,
            height: r1 - r0 + 1,
        }
    }

    /// 決まった並びの疑似乱数（試験を毎回同じにする）。
    fn lcg(s: &mut u64) -> i32 {
        *s = s
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (*s >> 33) as i32
    }

    fn push(wb: &mut Workbook, row: i32, column: i32, width: i32, height: i32) {
        let ws = wb.model.workbook.worksheet_mut(0).unwrap();
        ws.merged_cells.push(MergedCell {
            row,
            column,
            width,
            height,
        });
    }

    /// 索引で引いた重なりは、一覧をなめた結果（いちばん前のもの）と同じ。広い結合・壊れた結合も含む。
    #[test]
    fn merge_index_matches_linear_scan() {
        let mut wb = crate::new_workbook().unwrap();
        let mut seed = 7u64;
        for _ in 0..400 {
            let (r, c) = (1 + lcg(&mut seed) % 300, 1 + lcg(&mut seed) % 60);
            let (h, w) = (1 + lcg(&mut seed) % 6, 1 + lcg(&mut seed) % 4);
            push(&mut wb, r, c, w, h);
        }
        // 升に入らない広い結合と、幅 0・高さが負の壊れた結合
        push(&mut wb, 500, 1, 16_384, 1_000);
        push(&mut wb, 5, 5, 0, 3);
        push(&mut wb, 9, 9, 2, -4);
        let mut hits = 0;
        for _ in 0..3_000 {
            let (r, c) = (1 + lcg(&mut seed) % 1_600, 1 + lcg(&mut seed) % 80);
            let (h, w) = (lcg(&mut seed) % 8, lcg(&mut seed) % 5);
            let range = (r, c, r + h, c + w);
            assert!(wb.merge_hit_matches_scan(0, range), "{range:?}");
            hits += usize::from(wb.merge_hit(0, range).unwrap().is_some());
        }
        assert!(
            hits > 500 && hits < 2_900,
            "重なる・重ならないの両方を試す（{hits}）"
        );
        // 1列×最終行の範囲（升 16,384 個）も索引で引ける
        assert!(wb.merge_hit_matches_scan(0, (1, 70, super::super::LAST_ROW, 70)));
        // 一覧が索引の外で変わったら（長さで分かる）作り直す
        push(&mut wb, 2_000, 1, 2, 1);
        assert!(wb.merge_hit(0, (2_000, 2, 2_000, 2)).unwrap().is_some());
    }

    /// 結合の結果（結合の一覧の並び・セル・リンク・文言）は IronCalc の `merge_cells` と同じ。
    #[test]
    fn merge_indexed_same_as_ironcalc() {
        let setup = |wb: &mut Workbook| {
            for (r, c, t) in [
                (1, 2, "x"),             // 左上でないセルの中身
                (4, 1, "=1+2"),          // 左上だけの数式
                (7, 3, "=A7*2"),         // 移る数式
                (10, 1, "=SEQUENCE(3)"), // こぼれる
                (14, 1, "a"),
                (14, 2, "b"), // 中身が2つ
            ] {
                wb.set_input(0, r, c, t).unwrap();
            }
            wb.apply(Edit::SetFormat {
                sheet: 0,
                range: (20, 1, 20, 1),
                change: FormatChange {
                    bold: Some(true),
                    border: Some(BorderChange {
                        target: BorderTarget::Outline,
                        line: Some((LineStyle::Thin, 0)),
                    }),
                    ..Default::default()
                },
            })
            .unwrap();
            let ws = wb.model.workbook.worksheet_mut(0).unwrap();
            ws.links.insert(
                (2, 2),
                Link::External {
                    target: "https://example.invalid/".to_string(),
                    tooltip: None,
                },
            );
            push(wb, 30, 2, 2, 2);
        };
        let ranges = [
            (1, 1, 2, 2),
            (4, 1, 5, 2),
            (7, 1, 7, 3),
            (11, 1, 12, 2), // こぼれ先
            (14, 1, 14, 2),
            (20, 1, 22, 3), // 罫線と太字の左上
            (31, 1, 32, 2), // 重なる
            (30, 2, 30, 2), // 1セル（重なるより先に断る）
            (40, 1, 41, 1),
        ];
        let mut a = crate::new_workbook().unwrap();
        let mut b = crate::new_workbook().unwrap();
        setup(&mut a);
        setup(&mut b);
        let cells = |w: &Workbook| {
            let ws = w.model.workbook.worksheet(0).unwrap();
            let v: Vec<_> = ws
                .sheet_data
                .cells()
                .map(|(r, c, x)| (r, c, x.into_owned()))
                .collect();
            (v, ws.merged_cells.clone(), ws.links.clone())
        };
        let mut errs = 0;
        for r in ranges {
            let x = a.merge_indexed(&area(r));
            let y = b.model.merge_cells(&area(r));
            assert_eq!(x, y, "{r:?}");
            errs += usize::from(x.is_err());
            assert_eq!(cells(&a), cells(&b), "{r:?}");
        }
        assert_eq!(errs, 3, "中身が2つ・重なる・1セル");
        assert_eq!(cells(&a).1.len(), 7);
    }

    fn mc(row: i32, column: i32, width: i32, height: i32) -> MergedCell {
        MergedCell {
            row,
            column,
            width,
            height,
        }
    }

    /// 升と範囲の計算の値（索引が一覧を全部なめる形に崩れても結果は同じなので、値で確かめる。SH-M5-1m-i）。
    #[test]
    fn merge_index_buckets_and_spans_are_exact() {
        assert_eq!(span(&mc(3, 5, 2, 4)), (3, 5, 6, 6));
        // 升の境界（64 行・16 列）
        assert_eq!(buckets((1, 1, 1, 1), 1), Some(vec![(0, 0)]));
        assert_eq!(buckets((2, 2, 2, 2), 1), Some(vec![(0, 0)]));
        assert_eq!(buckets((64, 16, 64, 16), 1), Some(vec![(0, 0)]));
        assert_eq!(buckets((65, 17, 65, 17), 1), Some(vec![(1, 1)]));
        // 正しくない範囲
        for r in [(0, 1, 1, 1), (1, 0, 1, 1), (2, 1, 1, 1), (1, 2, 1, 1)] {
            assert_eq!(buckets(r, 99), None, "{r:?}");
        }
        // 行の升 1..=3 × 列の升 1..=2 の 6 個。上限ちょうどは引け、1つ超えは None
        let r = (65, 17, 200, 40);
        let want = vec![(1, 1), (1, 2), (2, 1), (2, 2), (3, 1), (3, 2)];
        assert_eq!(buckets(r, 6), Some(want));
        assert_eq!(buckets(r, 5), None);
    }

    /// 索引の中身: 升に入る結合・広い結合・引いた候補（SH-M5-1m-i）。
    #[test]
    fn merge_index_candidates_are_only_the_touched_buckets() {
        let list = [
            mc(1, 1, 2, 2),
            mc(1, 70, 1, 1),
            mc(500, 1, 16_384, 1_000), // 升 17×1,024 個で BUCKET_MAX を超える
        ];
        let idx = MergeIdx::new(0, &list);
        assert_eq!(idx.len, 3);
        assert_eq!(idx.big, vec![2]);
        assert_eq!(idx.buckets.get(&(0, 0)), Some(&vec![0]));
        assert_eq!(idx.buckets.get(&(0, 4)), Some(&vec![1]));
        assert_eq!(idx.buckets.len(), 2);
        assert_eq!(idx.candidates((1, 1, 1, 1)), vec![0, 2]);
        // 1列×最終行（升 16,384 個）は QUERY_MAX に収まるので升で引く
        assert_eq!(
            idx.candidates((1, 70, super::super::LAST_ROW, 70)),
            vec![1, 2]
        );
    }

    /// 索引はシートごと。同じ件数の別のシートの索引を使わない。結合したら索引に足す（SH-M5-1m-i）。
    #[test]
    fn merge_index_is_per_sheet_and_grows_with_merges() {
        let mut wb = crate::new_workbook().unwrap();
        let (_, s1) = wb.model.new_sheet();
        push(&mut wb, 1, 1, 2, 2);
        wb.model
            .workbook
            .worksheet_mut(s1)
            .unwrap()
            .merged_cells
            .push(mc(500, 1, 2, 2));
        assert_eq!(wb.merge_hit(0, (1, 1, 1, 1)).unwrap(), Some(mc(1, 1, 2, 2)));
        assert_eq!(
            wb.merge_hit(s1, (500, 1, 500, 1)).unwrap(),
            Some(mc(500, 1, 2, 2))
        );
        assert_eq!(wb.merge_hit(0, (500, 1, 500, 1)).unwrap(), None);
        // 結合した分は作り直さずに索引へ足す
        wb.merge_indexed(&area((10, 1, 11, 2))).unwrap();
        let idx = wb.history.merge_idx.as_ref().unwrap();
        assert_eq!((idx.sheet, idx.len), (0, 2));
        assert_eq!(idx.buckets.get(&(0, 0)), Some(&vec![0, 1]));
    }

    /// 重なりは結合する範囲ちょうどで判定する。1列・1行の範囲も重なりを調べる（SH-M5-1m-i）。
    #[test]
    fn merge_indexed_checks_the_exact_range() {
        let mut wb = crate::new_workbook().unwrap();
        push(&mut wb, 3, 3, 2, 2); // C3:D4
        // すぐ上・すぐ左は重ならない
        assert_eq!(wb.merge_indexed(&area((1, 3, 2, 4))), Ok(()));
        assert_eq!(wb.merge_indexed(&area((3, 1, 4, 2))), Ok(()));
        let hit = Err("Range intersects the merged cell at row 3, column 3".to_string());
        assert_eq!(wb.merge_indexed(&area((5, 3, 6, 3))), Ok(()));
        assert_eq!(wb.merge_indexed(&area((4, 3, 5, 3))), hit, "1列×2行");
        assert_eq!(wb.merge_indexed(&area((4, 2, 4, 3))), hit, "2列×1行");
        let ws = wb.model.workbook.worksheet(0).unwrap();
        assert_eq!(
            ws.merged_cells,
            vec![
                mc(3, 3, 2, 2),
                mc(1, 3, 2, 2),
                mc(3, 1, 2, 2),
                mc(5, 3, 1, 2)
            ]
        );
    }
}

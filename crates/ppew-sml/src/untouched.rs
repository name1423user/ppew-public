//! 保存で、直していないマスの保存値を守る（D-217）。IronCalc の計算が Excel と違っても、直したマスと
//! それに依存するマスのほかは、元の `<c>` の値を残す。迷うマスは新しい値にする。

use crate::sheet_save::SheetMap;
use crate::{Value, Workbook, on_calc_stack};
use ironcalc::base::Affected;
use std::collections::HashSet;
use std::sync::OnceLock;

type Pos = (u32, i32, i32);

/// 元の保存値を残すマスの判定。
pub(crate) struct Untouched<'a> {
    wb: &'a Workbook,
    original: &'a [u8],
    map: &'a SheetMap,
    /// `None` は全部を新しい値にする。
    affected: Option<Affected>,
    /// 挿入やシートの操作があり、`affected` に無いマスも計算して比べる。
    compare_all: bool,
    /// 開いた時の本と今の本を全部計算して、値が同じだったマス。要るときに1回だけ計算する。
    same: OnceLock<HashSet<Pos>>,
}

impl<'a> Untouched<'a> {
    pub(crate) fn new(wb: &'a Workbook, original: &'a [u8], map: &'a SheetMap) -> Self {
        // シートを消すと、消えたマスに依存していた式が今の式からは分からない
        let deleted = map.renames.iter().any(|(_, now)| now.is_empty());
        Untouched {
            wb,
            original,
            map,
            affected: (!deleted).then(|| {
                let mut a = wb.model.affected_by(&wb.changed_inputs());
                a.certain.extend(wb.lost_readers());
                a
            }),
            compare_all: map.changed
                || wb.structure_changed()
                || !wb.stale_names(&map.stale).is_empty()
                || wb.array_edited(),
            same: OnceLock::new(),
        }
    }

    /// `pos` の保存値を、元のまま残すか。
    pub(crate) fn keep(&self, pos: Pos) -> bool {
        let Some(a) = &self.affected else {
            return false;
        };
        if a.certain.contains(&pos) {
            return false;
        }
        if !self.compare_all && !a.unsure.contains(&pos) {
            return true;
        }
        self.same
            .get_or_init(|| self.compare().unwrap_or_default())
            .contains(&pos)
    }

    /// 計算できなければ `None`（比べるマスは全部、新しい値にする）。
    fn compare(&self) -> Option<HashSet<Pos>> {
        let mut now = self.wb.save_copy().ok()?;
        on_calc_stack(move || {
            let mut open = crate::open_xlsx_bytes(self.original).ok()?;
            open.recalculate().ok()?;
            now.recalculate().ok()?;
            let mut same = HashSet::new();
            for (new, old) in (0u32..).zip(&self.map.orig) {
                let Some(old) = old.and_then(|o| u32::try_from(o).ok()) else {
                    continue;
                };
                for ((r, c), v) in open.cell_values(old) {
                    let start = (new, r as i32 + 1, c as i32 + 1);
                    let ops = self.wb.structures();
                    let at = ops.iter().try_fold(start, |p, st| st.map_pos(p));
                    if let Some(at) = at.filter(|p| now.value(p.0, p.1, p.2) == v) {
                        same.insert(at);
                    }
                }
            }
            // 値の変わったマスを読む式は、計算が同じエラーのままでも新しい値にする
            let mut changed = Vec::new();
            for (sheet, _) in (0u32..).zip(&self.map.orig) {
                // 空のセルは、書式だけ足したもの（中身を消したセルは `changed_inputs` にある）
                let cells = now.cell_values(sheet).filter(|(_, v)| *v != Value::Empty);
                let cells = cells.map(|((r, c), _)| (sheet, r as i32 + 1, c as i32 + 1));
                changed.extend(cells.filter(|p| !same.contains(p)));
            }
            let readers = self.wb.model.affected_by(&changed).certain;
            same.retain(|p| !readers.contains(p));
            Some(same)
        })
        .ok()?
    }
}

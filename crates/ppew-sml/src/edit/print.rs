//! 印刷設定の変更（用紙・向き・拡大縮小・印刷範囲）と、行・列の挿入削除に合わせた範囲のずらし。

use super::{Done, LAST_COL, LAST_ROW, Structure};
use crate::{PrintSetupInfo, Workbook};

impl Workbook {
    /// `sheet` の今の設定と `setup` を比べ、利用者が変えた側の印を足したもの。
    pub(super) fn marked_print(&self, sheet: u32, setup: &PrintSetupInfo) -> PrintSetupInfo {
        let old = self.print_setup(sheet);
        let mut new = setup.clone();
        new.area_edited = old.area_edited || old.print_area != new.print_area;
        let same_page = PrintSetupInfo {
            print_area: new.print_area,
            area_edited: new.area_edited,
            page_edited: new.page_edited,
            ..old.clone()
        } == new;
        new.page_edited = old.page_edited || !same_page;
        new
    }

    pub(super) fn run_print(&mut self, sheet: u32, setup: &PrintSetupInfo) -> Result<Done, String> {
        let mut snap = self.snap(sheet)?;
        let new = self.marked_print(sheet, setup);
        let count = self.model.workbook.worksheets.len();
        // .csv・.xls・新しい表は `prints` が空
        if self.prints.len() < count {
            self.prints.resize(count, PrintSetupInfo::default());
        }
        let slot = self.prints.get_mut(sheet as usize).ok_or("シートがない")?;
        snap.print = Some(std::mem::replace(slot, new));
        Ok((Vec::new(), Some((sheet, snap))))
    }

    /// 印刷範囲と手動の改ページを、行・列の挿入削除に合わせて動かす（範囲が全部消えたら解除）。
    pub(super) fn shift_print(&mut self, st: &Structure) {
        let Some(p) = self.prints.get_mut(st.sheet as usize) else {
            return;
        };
        let last = if st.cols { LAST_COL } else { LAST_ROW } as i64 - 1;
        let (at, n) = (i64::from(st.at) - 1, i64::from(st.count));
        // 挿入・削除した後の位置（0 始まり）。削除で消える位置は、消えた所の先頭（`end` なら1つ前）
        let shift = |x: u32, end: bool| -> i64 {
            let x = i64::from(x);
            match () {
                _ if x < at => x,
                _ if st.insert => (x + n).min(last),
                _ if x < at + n => at - i64::from(end),
                _ => x - n,
            }
        };
        if let Some((r0, c0, r1, c1)) = p.print_area {
            let (a, b) = if st.cols { (c0, c1) } else { (r0, r1) };
            let (a, b) = (shift(a, false), shift(b, true));
            p.print_area = (a <= b).then(|| {
                let (a, b) = (a as u32, b as u32);
                if st.cols {
                    (r0, a, r1, b)
                } else {
                    (a, c0, b, c1)
                }
            });
        }
        if !st.cols {
            p.title_rows = p.title_rows.and_then(|(a, b)| {
                let (a, b) = (shift(a, false), shift(b, true));
                (a <= b).then_some((a as u32, b as u32))
            });
        }
        let breaks = if st.cols {
            &mut p.col_breaks
        } else {
            &mut p.row_breaks
        };
        for b in breaks.iter_mut() {
            *b = shift(*b, false).max(0) as u32;
        }
        breaks.retain(|&b| b > 0);
        breaks.dedup();
    }
}

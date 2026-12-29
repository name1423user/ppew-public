//! シートの複製。写すのは値・数式・書式・列幅・行高・非表示・結合・枠の固定（保存では、元のシートの
//! XML からシートの既定の幅と高さ・表示・印刷の設定も引き継ぐ）。グラフ・コメントは dup_copy.rs。
//! ほかは写さず `duplicate_losses` で知らせる。

use super::{Pos, SHEET_NAME_MAX_CHARS};
use crate::{FrozenKind, Workbook};
use ironcalc::base::types::{ArrayKind, Cell};
use std::collections::BTreeSet;

/// 開いた時のシートの XML にある、複製で写さない要素と画面に出す名前。
const EXTRAS: &[(&str, &str)] = &[
    ("drawing", "図形・画像・グラフ"),
    ("legacyDrawing", "コメント"),
    ("tableParts", "テーブル"),
    ("conditionalFormatting", "条件付き書式"),
    ("dataValidations", "入力規則"),
    ("autoFilter", "オートフィルター"),
    ("hyperlinks", "ハイパーリンク"),
    ("oleObjects", "埋め込みオブジェクト"),
    ("controls", "コントロール"),
    ("extLst", "拡張の設定（スパークラインなど）"),
];

/// 写すと壊れるもの（埋め込みオブジェクト・コントロール・スライサー・ピボットグラフ）があるか。
fn has_uncopyable(pkg: &ppew_core::package::Package, sheet: &str) -> bool {
    let has = |part: &str, words: &[&str]| {
        pkg.read_xml_part(part).is_ok_and(|x| {
            let x = String::from_utf8_lossy(&x);
            words.iter().any(|w| x.contains(w))
        })
    };
    has(sheet, &["<oleObjects", "<controls"])
        || crate::chart::rels(pkg, sheet)
            .iter()
            .filter(|r| r.2.ends_with("/drawing"))
            .any(|d| {
                has(&d.1, &["slicer", "timeslicer"])
                    || crate::chart::rels(pkg, &d.1)
                        .iter()
                        .any(|c| c.2.ends_with("/chart") && has(&c.1, &["pivotSource"]))
            })
}

/// 印刷範囲などの Excel が予約する名前。
fn reserved(name: &str) -> bool {
    name.to_lowercase().starts_with("_xlnm")
}

impl Workbook {
    /// 読み込み時に、各シートの XML にある「複製で写さない要素」を控える。
    pub(crate) fn read_sheet_extras(&mut self, pkg: &ppew_core::package::Package) {
        let Ok(paths) = crate::save::sheet_paths(pkg) else {
            return;
        };
        for (path, ws) in paths.iter().zip(&self.model.workbook.worksheets) {
            if has_uncopyable(pkg, path) {
                self.history.no_copy.insert(ws.sheet_id);
            }
            let Ok(xml) = pkg.read_xml_part(path) else {
                continue;
            };
            if !EXTRAS.iter().any(|x| crate::print::mentions(&xml, x.0)) {
                continue;
            }
            let Some(els) = crate::chart_save::elements(&xml) else {
                continue;
            };
            // 根の直下だけ（extLst は入れ子にもある）
            let found: BTreeSet<&'static str> = els
                .iter()
                .filter(|e| e.depth == 2)
                .filter_map(|e| EXTRAS.iter().find(|x| x.0 == e.name()).map(|x| x.1))
                .collect();
            if !found.is_empty() {
                self.history.extras.insert(ws.sheet_id, found);
            }
        }
    }

    /// シートに中身があるか（値・式・書式・図形・画像・グラフ・コメント・入力規則など）。
    /// 削除の前に確かめる画面向け。
    pub fn sheet_has_content(&self, sheet: u32) -> bool {
        let Some(ws) = self.model.workbook.worksheets.get(sheet as usize) else {
            return false;
        };
        // 読んだファイルの部品（テキストボックスなど）。複製は元の部品を持つ
        let mut id = ws.sheet_id;
        loop {
            if self.history.extras.contains_key(&id) {
                return true;
            }
            match self.duplicated_from(id) {
                Some(from) if self.history.dup_objects.contains(&id) => id = from,
                _ => break,
            }
        }
        self.sheet_dims(sheet) != (0, 0)
            || !self.chart_anchors(sheet).is_empty()
            || !self.pivots(sheet).is_empty()
            || !ws.comments.is_empty()
            || !self.duplicate_losses(sheet).is_empty()
    }

    /// シート `sheet` を複製しても写らないもの（画面に出す名前）。
    pub fn duplicate_losses(&self, sheet: u32) -> Vec<&'static str> {
        let i = sheet as usize;
        let Some(ws) = self.model.workbook.worksheets.get(i) else {
            return Vec::new();
        };
        let mut out = self
            .history
            .extras
            .get(&ws.sheet_id)
            .cloned()
            .unwrap_or_default();
        // 開いた後に足したものと、XML の無い形式（.xls）の分
        let h = &self.history;
        for (has, name) in [
            (
                self.charts.get(i).is_some_and(|c| !c.is_empty()),
                "図形・画像・グラフ",
            ),
            (
                self.pivots.get(i).is_some_and(|p| !p.is_empty()),
                "ピボットテーブル（表の値は写ります）",
            ),
            (!ws.comments.is_empty(), "コメント"),
            (!ws.links.is_empty(), "ハイパーリンク"),
            (!ws.conditional_formatting.is_empty(), "条件付き書式"),
            (
                h.validations.get(&sheet).is_some_and(|v| !v.is_empty()),
                "入力規則",
            ),
            (h.filters.contains_key(&sheet), "オートフィルター"),
            (
                self.model.workbook.defined_names.iter().any(|d| {
                    reserved(&d.name) && d.sheet_id == Some(ws.sheet_id)
                        || !reserved(&d.name)
                            && crate::sheet_save::mentions(
                                &d.formula,
                                std::slice::from_ref(&ws.name),
                            )
                }),
                "名前の定義・印刷範囲（数式の名前は元のシートを指します）",
            ),
        ] {
            if has {
                out.insert(name);
            }
        }
        if self.copies_objects(sheet) {
            out.remove("図形・画像・グラフ");
            out.remove("コメント");
        }
        out.into_iter().collect()
    }

    /// 複製したシート `sheet_id` の元の sheetId。
    pub(crate) fn duplicated_from(&self, sheet_id: u32) -> Option<u32> {
        self.history.dup_from.get(&sheet_id).copied()
    }

    /// 複製できないシートなら理由を返す。
    pub(super) fn check_duplicate(&self, sheet: u32) -> Result<(), String> {
        let ws = self.model.workbook.worksheet(sheet)?;
        if self
            .frozen
            .iter()
            .any(|(p, (_, k))| p.0 == sheet && matches!(k, FrozenKind::External | FrozenKind::Web))
        {
            return Err("外部参照や Web 関数の数式があるため、このシートは複製できません".into());
        }
        if self
            .model
            .workbook
            .defined_names
            .iter()
            .any(|d| d.sheet_id == Some(ws.sheet_id) && !reserved(&d.name))
        {
            return Err("このシートだけの名前の定義があるため、複製できません".into());
        }
        // 保存で書けるのは普通の数式と、知らない関数の動的配列（save.rs の render_cell）だけ
        let array = ws.sheet_data.cells().any(|(r, c, cell)| match *cell {
            Cell::SpillCell { .. } => true,
            Cell::ArrayFormula {
                kind: ArrayKind::Dynamic,
                r: (1, 1),
                ..
            } => self
                .cell_node(sheet, r, c)
                .is_none_or(|n| crate::fn_case::fn_names(n).is_empty()),
            Cell::ArrayFormula { .. } => true,
            _ => false,
        });
        if array {
            return Err("配列数式があるため、このシートは複製できません".into());
        }
        Ok(())
    }

    /// 「元の名前 (2)」から順に、空いている名前（31 文字に収める）。
    pub(super) fn copy_name(&self, sheet: u32) -> String {
        let ws = &self.model.workbook.worksheets;
        let base = ws.get(sheet as usize).map_or("", |w| w.name.as_str());
        let used: BTreeSet<String> = ws.iter().map(|w| w.name.to_uppercase()).collect();
        (2..)
            .map(|n| {
                let tail = format!(" ({n})");
                let room = SHEET_NAME_MAX_CHARS.saturating_sub(tail.len());
                base.chars().take(room).collect::<String>() + &tail
            })
            .find(|n| !used.contains(&n.to_uppercase()))
            .unwrap_or_default()
    }

    /// `run_sheet` が複製し終えて番号を付け直した後: 控えを新しいシート（`sheet + 1`）へ写し、
    /// 保存がセル・幅・書式を全部書くようにする。
    pub(super) fn copy_sheet_state(&mut self, sheet: u32) {
        let to = sheet + 1;
        let cells: Vec<(i32, i32)> = self.model.workbook.worksheet(to).map_or_else(
            |_| Vec::new(),
            |ws| ws.sheet_data.cells().map(|(r, c, _)| (r, c)).collect(),
        );
        for (r, c) in cells {
            let (from, pos): (Pos, Pos) = ((sheet, r, c), (to, r, c));
            if let Some(f) = self.frozen.get(&from).cloned() {
                self.frozen.insert(pos, f);
            }
            if let Some(s) = self.open_cell_style(from) {
                self.history.fmt_cells.insert(pos, s);
            }
            self.history.base.insert(pos, None);
            self.dirty.insert(pos);
        }
        let h = &mut self.history;
        h.layout_sheets.insert(to, Default::default());
        h.fmt_sheets.insert(to, Default::default());
        h.panes_open.insert(to, (0, 0));
        if let Some(w) = h.wide.get(&sheet).cloned() {
            h.wide.insert(to, w);
        }
        if let Some(p) = self.prints.get(sheet as usize).cloned()
            && let Some(slot) = self.prints.get_mut(to as usize)
        {
            *slot = p;
        }
    }
}

#[cfg(test)]
mod content_tests {
    #[test]
    fn sheet_has_content_counts_objects_without_cells() {
        let mut wb = crate::new_workbook().unwrap();
        assert!(!wb.sheet_has_content(0));
        assert!(!wb.sheet_has_content(9));
        let id = wb.model.workbook.worksheets[0].sheet_id;
        // セルは空で、読んだファイルに図形（テキストボックス）だけがあるシート
        wb.history
            .extras
            .entry(id)
            .or_default()
            .insert("図形・画像・グラフ");
        assert!(wb.sheet_has_content(0));
        // その複製も部品を持つ
        wb.apply(crate::Edit::DuplicateSheet { sheet: 0 }).unwrap();
        assert!(wb.sheet_has_content(1));
    }
}

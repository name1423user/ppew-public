//! 保存できなくなる操作を始めない。判定はここ1か所で、`Workbook::apply`（画面の操作の入口はすべてここを通る）が使う。
//!
//! 元の .xlsx に書き戻す本は、危ない操作だけ当てたあと試しに保存し、保存できなければ戻す
//! （条件を写さないので、`save_xlsx_preserving` の断りが増えてもそのまま効く）。
//! 元の無い .xlsx は、毎回 `save::new_refusal`（軽い）を見て、IronCalc が書かない中身があれば試しの保存もする。

use crate::edit::{Applied, Edit};
use crate::{SaveError, Workbook};
use ironcalc::base::types::{ArrayKind, Cell};
use std::sync::Arc;

/// この本をどう保存するか。
#[derive(Debug, Clone, Default)]
pub enum SaveTarget {
    /// 判定しない（CSV・試験）。
    #[default]
    Any,
    /// 開いた時の .xlsx へ書き戻す（`save_xlsx_preserving`）。
    Preserving(Arc<[u8]>),
    /// 元の無い新しい .xlsx を書く（`save_xlsx_new`）。
    New,
}

impl Edit {
    /// 書き戻しの保存が断りうる操作か。入力と書式・幅は断られず、回数が多いので試しの保存をしない。
    // shortcut: ここに無い操作で断りが起きたら、画面の「保存されていません」の帯が受ける。足すのはこの一覧
    fn may_block_save(&self) -> bool {
        !matches!(
            self,
            Edit::SetInput { .. }
                | Edit::SetInputs { .. }
                | Edit::SetInputsInBook { .. }
                | Edit::AutoFill { .. }
                | Edit::SetFormat { .. }
                | Edit::SetColumnWidth { .. }
                | Edit::SetRowHeight { .. }
                | Edit::HideColumns { .. }
                | Edit::HideRows { .. }
                | Edit::SetPrint { .. }
        )
    }
}

/// 計算の部品（IronCalc）の英語の断りで、操作で起こせるものを日本語にする。
fn japanese(e: String) -> String {
    let m = if e.contains("more than one cell has content") {
        "中身のあるマスが2つ以上あるので、結合できません"
    } else if e.contains("part of a merged cell") {
        "結合したマスの一部は変えられません"
    } else if e.starts_with("Range intersects the merged cell") {
        "結合したマスと重なっています。先に結合を解除してください"
    } else if e.contains("array formula") {
        "配列数式の一部は変えられません"
    } else {
        return e;
    };
    m.to_string()
}

/// 理由の1文目（後ろの「元に戻すと保存できます」は、始めなかった操作には当てはまらない）。
fn first_sentence(why: &str) -> &str {
    why.split('。').next().unwrap_or(why)
}

impl Workbook {
    pub fn set_save_target(&mut self, target: SaveTarget) {
        self.save_target = target;
    }

    /// 今の本を保存できない理由（`trial` なら試しに保存する）。
    fn save_refusal(&self, trial: bool) -> Option<&'static str> {
        let saved = match &self.save_target {
            SaveTarget::Any => return None,
            SaveTarget::New => {
                let known = crate::save::new_refusal(self);
                if known.is_some() || !trial || !self.has_extras() {
                    return known;
                }
                crate::save_xlsx_new(self)
            }
            SaveTarget::Preserving(o) => crate::save_xlsx_preserving(o, self),
        };
        match saved {
            Err(SaveError::Unsupported(m) | SaveError::Broken(m)) => Some(m),
            _ => None,
        }
    }

    /// `cells` のうち、答えが複数のマスに広がる（広がれず `#SPILL!` の）式の番地。
    /// 書き戻しの保存はそういう式を書けず、残すと以後の編集もすべて保存できなくなる。
    fn spilled(&self, cells: &[(u32, i32, i32)]) -> Option<String> {
        cells.iter().find_map(|&(sheet, row, col)| {
            let ws = self.model.workbook.worksheet(sheet).ok()?;
            let spills = matches!(
                ws.cell(row, col).as_deref(),
                Some(Cell::ArrayFormula { kind: ArrayKind::Dynamic, r, v, .. })
                    if *r != (1, 1) || crate::save::is_spill_error(v)
            );
            spills.then(|| format!("{}{row}", crate::save::col_name(col)))
        })
    }

    /// 操作を適用して履歴に積む（やり直しの列は消える）。失敗したら何も変えない。
    /// 当てると保存できなくなる操作は、理由を返して何も変えない（やり直しの列も残る）。
    pub fn apply(&mut self, edit: Edit) -> Result<Applied, String> {
        self.apply_gated(edit).map_err(japanese)
    }

    fn apply_gated(&mut self, mut edit: Edit) -> Result<Applied, String> {
        edit.clean_text();
        let preserving = matches!(self.save_target, SaveTarget::Preserving(_));
        let skip = match self.save_target {
            SaveTarget::Any => true,
            // もう保存できない本（.xls などから来た中身）は、これ以上悪くならないので止めない
            SaveTarget::New => self.save_refusal(false).is_some(),
            SaveTarget::Preserving(_) => !edit.may_block_save(),
        };
        if skip && !preserving {
            return self.apply_unchecked(edit);
        }
        let trial = edit.may_block_save();
        let redo = self.take_redo();
        let pushed = self.pushed();
        let applied = self.apply_unchecked(edit);
        if applied.is_err() || self.pushed() == pushed {
            self.put_redo(redo);
            return applied;
        }
        if preserving
            && let Ok(a) = &applied
            && let Some(at) = self.spilled(&a.cells)
        {
            self.undo()?;
            self.put_redo(redo);
            return Err(format!(
                "{at} の式は答えが複数のマスに広がるため、入れられません（1マスに収まる式にしてください）"
            ));
        }
        if skip {
            return applied;
        }
        let Some(why) = self.save_refusal(trial) else {
            return applied;
        };
        self.undo()?;
        // 戻しても保存できないなら、この操作のせいではないので当て直す
        if self.save_refusal(trial).is_some() {
            self.redo()?;
            return applied;
        }
        self.put_redo(redo);
        Err(if preserving {
            format!(
                "この操作は行いませんでした（行うと保存できなくなります: {}）。先に保存してファイルを開き直すと行える場合があります",
                first_sentence(why)
            )
        } else {
            format!(
                "この操作は行いませんでした（{}）。先に保存してファイルを開き直すと使えます",
                first_sentence(why)
            )
        })
    }
}

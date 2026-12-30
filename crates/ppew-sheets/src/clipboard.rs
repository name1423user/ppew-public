//! コピー・切り取り・貼り付け（PLAN sheets M3-T05、AC-013）の画面側の決まり。
//!
//! - PPEW の中のコピーは `Edit::Paste`（相対参照がずれる・書式も運ぶ）。OS のクリップボードには
//!   `Workbook::copy_text` のタブ区切りの文字を書き、貼るときにクリップボードの文字がそれと同じなら
//!   中のコピー、違えば他のアプリから来た文字として `Workbook::paste_text_edit` で入れる。
//! - コピーの範囲は点線で示す。Esc・範囲のセルの編集・行列やシートの操作・元に戻すで解く（Excel と同じ。
//!   解いた後の ⌘V は何もしない）。切り取りは 1 回だけ貼れる。

use ppew_core::clip_table::{ClipCell, ClipTable, fits};
use ppew_core::model::Align;
use ppew_sml::{
    Applied, BorderChange, BorderTarget, CellRange, Edit, FormatChange, HAlign, PASTE_MAX_CELLS,
    PasteKind, VAlign, parse_tsv,
};

use crate::chart_render::{SHEET_MAX_COLS, SHEET_MAX_ROWS};
use crate::cross_book::{self, FORMAT_STEPS};
use crate::render_format;
use crate::sheet_view::{Book, CellKey};
use crate::ui_layout::Rect;

/// 行か列を数えるのはここまで（これを超えれば `fits` が断る）。
const MAX_LINE: usize = ppew_core::clip_table::MAX_ROWS + 1;

const FORMATS_OUTSIDE: &str = "書式だけの貼り付けは、PPEW の中でコピーした範囲から使えます（他のアプリの文字には書式がありません）";

/// コピー・切り取りした範囲（点線で示す）。
#[derive(Clone, Debug, PartialEq)]
pub struct CopyMark {
    pub sheet: usize,
    /// シートの追加・削除・並べ替えで番号がずれても追えるように名前も持つ。
    pub name: String,
    pub rect: Rect,
    pub cut: bool,
    /// 絞り込みで隠れた行を抜いてコピーした（`Edit::Paste` は隠れた行も写すので、文字で貼る）。
    pub visible_only: bool,
    /// クリップボードに書いた文字（貼るとき、クリップボードの文字と同じなら中のコピー）。
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    pub mark: Option<CopyMark>,
    /// 解いたコピー・貼り終えた切り取りの文字（OS のクリップボードに残っていても貼らない）。
    spent: Option<String>,
}

impl Clip {
    /// 点線を解く。クリップボードに残る同じ文字は、もう貼らない。
    pub fn drop_mark(&mut self) {
        if let Some(m) = self.mark.take() {
            self.spent = Some(m.text);
        }
    }
}

/// 改行の違い（OS が `\r\n` を `\n` に変えることがある）と末尾の改行を無視して同じか。
fn same_text(a: &str, b: &str) -> bool {
    let n = |s: &str| s.replace("\r\n", "\n").trim_end_matches('\n').to_string();
    n(a) == n(b)
}

/// 選択（0 始まり）→ ppew-sml の範囲（1 始まり）。列全体は最後の行まで。
pub(crate) fn cell_range(r: &Rect) -> CellRange {
    (
        r.r0 as i32 + 1,
        r.c0 as i32 + 1,
        r.r1 as i32 + 1,
        r.c1 as i32 + 1,
    )
}

const CHART_NO_COPY: &str = "グラフはコピーできません";
const FORMATS_PARTLY: &str = "書式の種類が多いため、一部の書式は貼り付けませんでした";
const COPY_TOO_WIDE: &str = "範囲が広すぎてコピーできません。範囲を小さく選んでください";
const CUT_FILTERED: &str = "絞り込みで隠れた行を含む範囲は切り取れません";
pub(crate) const INTO_FILTERED: &str =
    "絞り込みで隠れた行にかかるため、貼り付け・埋め込みはできません";
const RULES_NOT_CARRIED: &str =
    "条件付き書式と入力規則は貼り付けていません（別の本や、絞り込み中のコピーでは運べません）";
const VISIBLE_ONLY_FORMATS: &str = "絞り込み中にコピーした範囲は、書式だけの貼り付けができません";

/// 「つなげる形でコピー」が使えないときの文言。
pub const LINK_NEEDS_SAVED: &str = "つなげてコピーするには、先に表を保存してください";
pub const LINK_NEEDS_VALUE: &str =
    "値の入ったセルを 1 つ選んでください（改行のある文字は使えません）";

/// 書式を素に戻す差分（フォント名はそのまま、大きさは既定の 11pt）。
fn plain_format() -> FormatChange {
    FormatChange {
        num_fmt: Some("general".into()),
        size: Some(11),
        bold: Some(false),
        italic: Some(false),
        underline: Some(false),
        text_color: Some(None),
        fill: Some(None),
        h_align: Some(HAlign::General),
        v_align: Some(VAlign::Bottom),
        wrap: Some(false),
        border: Some(BorderChange {
            target: BorderTarget::All,
            line: None,
        }),
        font_name: None,
    }
}

impl Book {
    /// UX-03（D-167）: 選んだセル（範囲なら左上）の、表示どおりの文字と場所。
    pub fn copy_link(&self) -> Result<ppew_core::links::Copied, &'static str> {
        let file = self
            .file
            .as_ref()
            .filter(|f| !f.autosave.dirty() && self.edit.is_none())
            .ok_or(LINK_NEEDS_SAVED)?;
        let path = std::fs::canonicalize(&file.path).map_err(|_| LINK_NEEDS_SAVED)?;
        let doc = self.doc.as_ref().ok_or(LINK_NEEDS_SAVED)?;
        let rect = self.sel.rect(self.state.sel);
        let (row, col, ..) = cell_range(&rect);
        let value = doc.wb.cell_text(self.active as u32, row, col);
        let value = value.trim();
        if value.is_empty() || value.contains('\n') {
            return Err(LINK_NEEDS_VALUE);
        }
        let sheet = doc.wb.sheet_names().get(self.active).cloned();
        Ok(ppew_core::links::Copied {
            path: path.to_str().ok_or(LINK_NEEDS_SAVED)?.to_owned(),
            sheet: sheet.ok_or(LINK_NEEDS_SAVED)?,
            cell: format!("{}{row}", crate::grid::col_name(rect.c0)),
            value: value.to_owned(),
        })
    }

    /// 選んだ範囲を見た目ごと（Slides・Writer に表として貼る控え）。隠れた行・列は入れない。
    /// 大きすぎる範囲は `None`（文字だけのコピーになる）。
    pub fn copy_table(&self) -> Option<ClipTable> {
        let src = self.src();
        let rect = self.sel.rect(self.state.sel);
        // 列全体などは使用範囲で切る
        let (used_r, used_c) = src.used();
        let r1 = rect.r1.min(used_r.saturating_sub(1).max(rect.r0));
        let c1 = rect.c1.min(used_c.saturating_sub(1).max(rect.c0));
        let (ra, ca) = (src.row_axis(), src.col_axis());
        let shown = |from: usize, to: usize, size: &dyn Fn(usize) -> f32| -> Vec<usize> {
            (from..=to)
                .filter(|&i| size(i) > 0.0)
                .take(MAX_LINE)
                .collect()
        };
        let rows = shown(rect.r0, r1, &|r| ra.size(r));
        let cols = shown(rect.c0, c1, &|c| ca.size(c));
        if !fits(rows.len(), cols.len()) {
            return None;
        }
        // 画面の px → ポイント
        const PT: f32 = 72.0 / 96.0;
        let cell = |r: usize, c: usize| {
            let mut span = (1, 1);
            let mut text = src.value(r, c);
            if let Some(m) = src.merge_at(r, c) {
                // コピーの範囲に入っている分だけを結合にする。左上は範囲の中の最初のマス
                let inside = |all: &[usize], a: usize, b: usize| {
                    let mut it = all.iter().filter(move |&&i| i >= a && i <= b);
                    (it.next().copied(), 1 + it.count() as u32)
                };
                let (r0, h) = inside(&rows, m.r0, m.r1);
                let (c0, w) = inside(&cols, m.c0, m.c1);
                if (r0, c0) == (Some(r), Some(c)) {
                    span = (w, h);
                    text = src.value(m.r0, m.c0);
                } else {
                    span = (0, 0);
                    text = String::new();
                }
            }
            let st = src.style(r, c);
            let align = match render_format::resolve_align(st.halign, src.number(r, c).is_some()) {
                render_format::Align::Left => Align::Left,
                render_format::Align::Center => Align::Center,
                render_format::Align::Right => Align::Right,
            };
            let b = st.borders;
            ClipCell {
                text,
                bold: st.bold,
                italic: st.italic,
                underline: st.underline,
                size: st.size.map_or(11.0, |px| px * PT),
                color: st.color,
                fill: st.bg,
                align,
                borders: [b.left, b.top, b.right, b.bottom]
                    .map(|s| s.map(|s| (s.color, s.width * PT))),
                span,
            }
        };
        Some(ClipTable {
            widths: cols.iter().map(|&c| ca.size(c) * PT).collect(),
            heights: rows.iter().map(|&r| ra.size(r) * PT).collect(),
            rows: rows
                .iter()
                .map(|&r| cols.iter().map(|&c| cell(r, c)).collect())
                .collect(),
        })
    }

    /// ⌘C・⌘X・⌘V を当てる（他のキーは `key` へ）。`read` は OS のクリップボードの文字（⌘V のときだけ読む）。
    /// クリップボードに書く文字があれば返す。
    pub fn clip_key(
        &mut self,
        k: CellKey,
        vp: (f32, f32),
        read: impl FnOnce() -> Option<String>,
    ) -> Option<String> {
        if self.reader && !crate::reader_mode::allows_key(k) {
            return None;
        }
        match k {
            CellKey::Copy { cut } => self.copy(cut),
            CellKey::Paste => {
                self.paste(read(), PasteKind::All);
                None
            }
            _ => {
                self.key(k, vp);
                None
            }
        }
    }

    /// 選んだ範囲をコピー（`cut` なら切り取り）して点線を付け、クリップボードに書く文字を返す。
    /// 編集できない本・編集中は何もしない。
    pub fn copy(&mut self, cut: bool) -> Option<String> {
        if self.edit.is_some() || self.field.is_some() {
            return None;
        }
        // グラフを選んでいる間は、見えていない有効セル（空なら貼った先が消える）を写さない。
        if !self.cells_in_reach() {
            self.notice = Some(CHART_NO_COPY.to_string());
            return None;
        }
        let rect = self.sel.rect(self.state.sel);
        let visible_only = self.has_filtered(rect.r0, rect.r1);
        if cut && visible_only {
            self.notice = Some(CUT_FILTERED.to_string());
            return None;
        }
        if cut && self.in_pivot(self.active, &rect) {
            self.notice = Some(crate::pivot_ui::INTO_PIVOT.to_string());
            return None;
        }
        let doc = self.doc.as_ref()?;
        let sheet = self.active as u32;
        // 文字にするのは使っている所まで（`copy_text` と同じ）。それでも広すぎれば固まるので断る。
        let (mr, mc) = doc.wb.sheet_dims(sheet);
        let span = |a: usize, z: usize, used: i32| {
            z.min((used.max(1) as usize) - 1).saturating_sub(a) as u64 + 1
        };
        if span(rect.r0, rect.r1, mr) * span(rect.c0, rect.c1, mc) > PASTE_MAX_CELLS {
            self.notice = Some(COPY_TOO_WIDE.to_string());
            return None;
        }
        let name = doc
            .wb
            .sheet_names()
            .get(self.active)
            .cloned()
            .unwrap_or_default();
        let text = if visible_only {
            // 列全体は使用範囲で切ってから、見えている行の続きごとに文字にしてつなぐ。
            let last = (doc.wb.sheet_dims(sheet).0.max(1) as usize - 1).max(rect.r0);
            self.unfiltered_runs(rect.r0, rect.r1.min(last))
                .into_iter()
                .map(|(r0, r1)| {
                    doc.wb
                        .copy_text(sheet, cell_range(&Rect { r0, r1, ..rect }))
                })
                .collect()
        } else {
            doc.wb.copy_text(sheet, cell_range(&rect))
        };
        // 別の窓・別の本へ貼るときのために、入力と書式も控える（範囲の切り方は `copy_text` と同じ）。
        let cut_to_used = rect.r1 + 1 >= SHEET_MAX_ROWS
            || rect.c1 + 1 >= SHEET_MAX_COLS
            || span(rect.r0, rect.r1, i32::MAX) * span(rect.c0, rect.c1, i32::MAX)
                > PASTE_MAX_CELLS;
        let end = |a: usize, z: usize, used: i32| {
            if cut_to_used {
                a + span(a, z, used) as usize - 1
            } else {
                z
            }
        };
        let (r1, c1) = (end(rect.r0, rect.r1, mr), end(rect.c0, rect.c1, mc));
        let rows: Vec<usize> = if visible_only {
            self.unfiltered_runs(rect.r0, r1)
                .into_iter()
                .flat_map(|(a, z)| a..=z)
                .collect()
        } else {
            (rect.r0..=r1).collect()
        };
        let merges = self.src().merges().to_vec();
        let carried = text.clone();
        if let Some(Ok(c)) = self.doc.as_mut().map(|d| {
            d.read(|wb, _| cross_book::read(wb, sheet, &rows, (rect.c0, c1), &merges, carried))
        }) {
            cross_book::remember(c);
        }
        self.clip = Clip {
            mark: Some(CopyMark {
                sheet: self.active,
                name,
                rect,
                cut,
                visible_only,
                text: text.clone(),
            }),
            spent: None,
        };
        Some(text)
    }

    /// 道具バーの貼り付けのボタンを押せるか。切り取りの後は「すべて」だけ（Excel と同じ）、
    /// 書式だけは PPEW の中でコピーしたときだけ。
    pub fn can_paste(&self, kind: PasteKind) -> bool {
        let cut = self.clip.mark.as_ref().map(|m| m.cut);
        self.doc.is_some()
            && match kind {
                PasteKind::All => true,
                PasteKind::Values => cut != Some(true),
                PasteKind::Formats => {
                    cut == Some(false) && self.clip.mark.as_ref().is_none_or(|m| !m.visible_only)
                }
            }
    }

    /// 貼り付ける。`clip` は OS のクリップボードの文字。編集中なら先に確定する（できなければ何もしない）。
    /// 断られたら文言を通知に出す。貼ったら true。
    pub fn paste(&mut self, clip: Option<String>, kind: PasteKind) -> bool {
        // グラフ・写真を選んでいる間は、見えていない有効セルへ貼らない
        if !self.cells_in_reach() {
            return false;
        }
        self.leave_field();
        if self.doc.is_none() || !self.commit_edit() {
            return false;
        }
        let rect = self.sel.rect(self.state.sel);
        let sheet = self.active as u32;
        let inside = match (&self.clip.mark, &clip) {
            (Some(m), Some(t)) => same_text(&m.text, t),
            // クリップボードが読めない: 中のコピーを貼る
            (Some(_), None) => true,
            (None, _) => false,
        };
        let visible_only = inside && self.clip.mark.as_ref().is_some_and(|m| m.visible_only);
        if visible_only && kind == PasteKind::Formats {
            self.notice = Some(VISIBLE_ONLY_FORMATS.to_string());
            return false;
        }
        // 別の窓・別の本でコピーした範囲（文字が同じ）。
        let mut carried = None;
        let (edit, size) =
            if let Some(m) = self.clip.mark.as_ref().filter(|_| inside && !visible_only) {
                let from = (m.rect.r1 - m.rect.r0 + 1, m.rect.c1 - m.rect.c0 + 1);
                let edit = Edit::Paste {
                    from_sheet: m.sheet as u32,
                    from: cell_range(&m.rect),
                    sheet,
                    to: cell_range(&rect),
                    kind,
                    cut: m.cut,
                };
                (edit, from)
            } else {
                // 読めないときも、隠れた行を抜いた文字なら手元にある
                let kept = self.clip.mark.as_ref().filter(|_| visible_only);
                let Some(text) = clip.or_else(|| kept.map(|m| m.text.clone())) else {
                    return false;
                };
                if self
                    .clip
                    .spent
                    .as_deref()
                    .is_some_and(|s| same_text(s, &text))
                {
                    return false;
                }
                // クリップボードが他のアプリの文字に変わった: 中のコピーは終わり
                if !visible_only {
                    self.clip.drop_mark();
                }
                carried = cross_book::matching(|t| same_text(t, &text)).filter(|_| !inside);
                if kind == PasteKind::Formats && carried.is_none() {
                    self.notice = Some(FORMATS_OUTSIDE.to_string());
                    return false;
                }
                let Some(doc) = &self.doc else {
                    return false;
                };
                let rows = parse_tsv(&text);
                let w = rows.iter().map(Vec::len).max().unwrap_or(0);
                match doc
                    .wb
                    .paste_text_edit(sheet, rect.r0 as i32 + 1, rect.c0 as i32 + 1, &text)
                {
                    Ok(mut e) => {
                        if let (Some(c), Edit::SetInputs { cells, .. }) = (&carried, &mut e) {
                            if kind == PasteKind::Formats {
                                cells.clear();
                            }
                            for x in cells {
                                let at = (x.0 as usize - 1 - rect.r0, x.1 as usize - 1 - rect.c0);
                                x.2 = c.input(at, (rect.r0, rect.c0), kind == PasteKind::Values);
                            }
                        }
                        (e, (rows.len(), w))
                    }
                    Err(msg) => {
                        self.notice = Some(msg);
                        return false;
                    }
                }
            };
        // 貼る先の行数: 1 セルなら元の大きさ、範囲なら広い方
        let height = size.0.max(rect.r1 - rect.r0 + 1).max(1);
        if self.has_filtered(rect.r0, rect.r0 + height - 1) {
            self.notice = Some(INTO_FILTERED.to_string());
            return false;
        }
        // 書式だけの貼り付けは値を変えないので通す（Excel と同じ）
        let width = size.1.max(rect.c1 - rect.c0 + 1).max(1);
        let to = Rect {
            r1: rect.r0 + height - 1,
            c1: rect.c0 + width - 1,
            ..rect
        };
        if kind != PasteKind::Formats && self.in_pivot(self.active, &to) {
            self.notice = Some(crate::pivot_ui::INTO_PIVOT.to_string());
            return false;
        }
        // 中のコピー（`Edit::Paste`）でなければ、規則は付いて来ない
        let rules_left = kind != PasteKind::Values
            && (carried.as_ref().is_some_and(|c| c.rules)
                || self
                    .clip
                    .mark
                    .as_ref()
                    .filter(|_| visible_only)
                    .is_some_and(|m| {
                        self.doc
                            .as_ref()
                            .is_some_and(|d| d.wb.has_rules(m.sheet as u32, cell_range(&m.rect)))
                    }));
        let Some(doc) = &mut self.doc else {
            return false;
        };
        let a = match doc.apply(edit) {
            Ok(a) => a,
            Err(msg) => {
                self.notice = Some(msg);
                return false;
            }
        };
        if self.clip.mark.as_ref().is_some_and(|m| m.cut) {
            self.clip.drop_mark();
        }
        if let Some(c) = carried.filter(|_| kind != PasteKind::Values) {
            self.paste_formats(&c, (rect.r0, rect.c0), size);
        }
        if rules_left {
            self.notice
                .get_or_insert_with(|| RULES_NOT_CARRIED.to_string());
        }
        // 切り取りは別のシートのセルも変わり、結合と書式は cells に入らない: 全シートを描き直す。
        self.changed(&a.warnings);
        // 1 セルを選んで貼ったら、貼った範囲を選ぶ（表の中に収める）。
        if rect.is_single() && size.0.max(size.1) > 1 && size.0 > 0 && size.1 > 0 {
            let src = self.src();
            let far = (
                (rect.r0 + size.0 - 1).min(src.rows().saturating_sub(1)),
                (rect.c0 + size.1 - 1).min(src.cols().saturating_sub(1)),
            );
            self.sel.collapse();
            self.state.sel = (rect.r0, rect.c0);
            self.sel.extend_from(far);
        }
        true
    }

    /// 別の本の書式と結合を貼る。先に貼る先の書式を消す（元が素のマスは素になる）。
    fn paste_formats(&mut self, c: &cross_book::Carried, to: (usize, usize), size: (usize, usize)) {
        let src = self.src();
        let styled = (to.0..to.0 + size.0)
            .any(|r| (to.1..to.1 + size.1).any(|col| src.style(r, col) != Default::default()));
        let sheet = self.active as u32;
        let whole = cell_range(&Rect {
            r0: to.0,
            c0: to.1,
            r1: to.0 + size.0.max(1) - 1,
            c1: to.1 + size.1.max(1) - 1,
        });
        let reset = styled.then(|| (whole, plain_format()));
        let mut steps: Vec<Edit> = reset
            .into_iter()
            .chain(c.formats(to))
            .map(|(range, change)| Edit::SetFormat {
                sheet,
                range,
                change,
            })
            .collect();
        let partly = steps.len() > FORMAT_STEPS;
        steps.truncate(FORMAT_STEPS);
        steps.extend(c.merges(to).map(|range| Edit::Merge { sheet, range }));
        for edit in steps {
            let Some(doc) = &mut self.doc else {
                return;
            };
            match doc.apply(edit) {
                Ok(a) => self.note_applied(&a),
                Err(msg) => self.notice = Some(msg),
            }
        }
        if partly {
            self.notice = Some(FORMATS_PARTLY.to_string());
        }
    }

    /// 操作を当てた後: コピーの範囲のセルが変わった・行列やシートが動いた（範囲がずれる）なら点線を解く。
    /// 編集を当てたら必ず通る（`changed` を呼ばない枠の固定・シートの操作もここは通る）。
    pub(crate) fn note_applied(&mut self, a: &Applied) {
        self.edits += 1;
        if a.sheets || a.structure.is_some() {
            self.forget_whatif();
        }
        let Some(m) = &mut self.clip.mark else {
            return;
        };
        // シートの操作はコピー元のセルを変えない: 元のシートが残っていれば番号だけ直す（186）。
        if a.sheets {
            let names = self.doc.as_ref().map(|d| d.wb.sheet_names());
            match names.and_then(|n| n.iter().position(|n| *n == m.name)) {
                Some(i) => m.sheet = i,
                None => self.clip.drop_mark(),
            }
            return;
        }
        let touched = a.cells.iter().any(|&(s, r, c)| {
            s as usize == m.sheet
                && r >= 1
                && c >= 1
                && m.rect.contains(r as usize - 1, c as usize - 1)
        });
        if touched || a.structure.is_some() {
            self.clip.drop_mark();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::{CellSource, DemoSource, HDR_H, HDR_W};
    use crate::sheet_view::{cell_key, load};
    use crate::ui_layout::{LAST_ROWS, Whole};
    use std::path::Path;

    const VP: (f32, f32) = (HDR_W + 640.0, HDR_H + 400.0);

    fn book() -> Book {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (grids, w, f, prints, doc) = load(&dir.join("../../tests/fixtures/calc_basic.xlsx"))
            .unwrap_or_else(|e| panic!("{e}"));
        let sheets = grids
            .into_iter()
            .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
            .collect();
        let mut b = Book::from_parts(sheets, &w, f, prints, Some(doc))
            .unwrap_or_else(|| panic!("開けるはず"));
        b.notice = None; // 開いたときの通知（無いフォントなど）は見ない
        b
    }

    fn select(b: &mut Book, a: (usize, usize), z: (usize, usize)) {
        b.sel.collapse();
        b.state.sel = a;
        if a != z {
            b.sel.extend_from(a);
            b.state.sel = z;
        }
    }

    fn put(b: &mut Book, at: (usize, usize), text: &str) {
        select(b, at, at);
        b.type_text(None, text);
        assert!(b.commit_edit());
    }

    fn input(b: &Book, r: usize, c: usize) -> String {
        b.src().input(r, c)
    }

    /// ⌘ 付きのキーを押す。クリップボードは `board`（書いた文字はそこへ）。
    fn cmd(b: &mut Book, key: &str, board: &mut Option<String>) {
        let mode = b.edit.as_ref().map(|e| e.mode);
        if let Some(k) = cell_key(key, false, true, mode, false) {
            let seen = board.clone();
            if let Some(t) = b.clip_key(k, VP, || seen) {
                *board = Some(t);
            }
        }
    }

    fn blank_area(b: &mut Book) -> (usize, usize) {
        // calc_basic の使用範囲より右の空いた所
        let (_, cols) = b.src().used();
        (0, cols + 2)
    }

    #[test]
    fn clipboard_keys_map_like_excel() {
        let k = |key, editing| cell_key(key, false, true, editing, false);
        assert_eq!(k("c", None), Some(CellKey::Copy { cut: false }));
        assert_eq!(k("x", None), Some(CellKey::Copy { cut: true }));
        assert_eq!(k("v", None), Some(CellKey::Paste));
        let t = Some(crate::sheet_view::EditMode::Typed);
        // 編集中は範囲のコピー・貼り付けにしない
        assert_eq!(k("v", t), None);
        assert_eq!(
            k("c", t),
            Some(CellKey::Text(crate::sheet_view::TextOp::Copy))
        );
        assert_eq!(
            k("x", t),
            Some(CellKey::Text(crate::sheet_view::TextOp::Cut))
        );
        assert_eq!(
            k("z", t),
            Some(CellKey::Text(crate::sheet_view::TextOp::Undo))
        );
        assert_eq!(
            cell_key("escape", false, false, None, false),
            Some(CellKey::ClearCopy)
        );
    }

    #[test]
    fn clipboard_rect_to_range_reaches_last_row() {
        let r = Rect {
            r0: 0,
            c0: 2,
            r1: LAST_ROWS - 1,
            c1: 2,
        };
        assert_eq!(cell_range(&r), (1, 3, 1_048_576, 3));
        assert_eq!(
            cell_range(&Rect {
                r0: 4,
                c0: 1,
                r1: 5,
                c1: 3
            }),
            (5, 2, 6, 4)
        );
    }

    #[test]
    fn clipboard_same_text_ignores_line_endings() {
        assert!(same_text("1\t2\r\n3\t4\r\n", "1\t2\n3\t4"));
        assert!(!same_text("1\t2\r\n", "1\t3\r\n"));
        assert!(!same_text("1\r\n", "1\t\r\n"));
    }

    #[test]
    fn clipboard_copy_paste_shifts_references_and_repeats() {
        let mut b = book();
        let (r, c) = blank_area(&mut b);
        put(&mut b, (r, c), "1");
        put(&mut b, (r + 1, c), "2");
        let f = format!("={}{}*10", crate::grid::col_name(c), r + 1);
        put(&mut b, (r, c + 1), &f);
        select(&mut b, (r, c), (r, c + 1));
        let mut board = None;
        cmd(&mut b, "c", &mut board);
        let text = board.clone().unwrap_or_default();
        assert_eq!(text, "1\t10\r\n");
        assert!(b.clip.mark.is_some());
        // 1 つ下へ貼る: 参照が 1 行ずれる
        select(&mut b, (r + 1, c), (r + 1, c));
        cmd(&mut b, "v", &mut board);
        let f2 = format!("={}{}*10", crate::grid::col_name(c), r + 2);
        assert_eq!(input(&b, r + 1, c + 1), f2);
        assert_eq!(b.src().value(r + 1, c + 1), "10");
        // 貼った範囲が選ばれ、点線は残り、もう一度貼れる
        assert_eq!(
            b.sel.rect(b.state.sel),
            Rect {
                r0: r + 1,
                c0: c,
                r1: r + 1,
                c1: c + 1
            }
        );
        assert!(b.clip.mark.is_some());
        select(&mut b, (r + 3, c), (r + 3, c));
        cmd(&mut b, "v", &mut board);
        assert_eq!(input(&b, r + 3, c), "1");
        assert!(b.notice.is_none());
    }

    #[test]
    fn clipboard_cut_pastes_once_and_moves() {
        let mut b = book();
        let (r, c) = blank_area(&mut b);
        put(&mut b, (r, c), "7");
        select(&mut b, (r, c), (r, c));
        let mut board = None;
        cmd(&mut b, "x", &mut board);
        assert!(b.clip.mark.as_ref().is_some_and(|m| m.cut));
        assert!(!b.can_paste(PasteKind::Values));
        assert!(!b.can_paste(PasteKind::Formats));
        assert!(b.can_paste(PasteKind::All));
        select(&mut b, (r + 2, c), (r + 2, c));
        cmd(&mut b, "v", &mut board);
        assert_eq!(input(&b, r + 2, c), "7");
        assert_eq!(input(&b, r, c), "");
        assert!(b.clip.mark.is_none());
        // クリップボードに切り取りの文字が残っていても 2 回目は何もしない
        select(&mut b, (r + 4, c), (r + 4, c));
        cmd(&mut b, "v", &mut board);
        assert_eq!(input(&b, r + 4, c), "");
        assert!(b.notice.is_none());
    }

    #[test]
    fn clipboard_outside_text_is_typed_input() {
        let mut b = book();
        let (r, c) = blank_area(&mut b);
        select(&mut b, (r, c), (r, c));
        let mut board = Some("3\t4\r\n=1+1\t\r\n".to_string());
        cmd(&mut b, "v", &mut board);
        assert_eq!(input(&b, r, c), "3");
        assert_eq!(input(&b, r, c + 1), "4");
        assert_eq!(input(&b, r + 1, c), "=1+1");
        assert_eq!(b.src().value(r + 1, c), "2");
        assert_eq!(
            b.sel.rect(b.state.sel),
            Rect {
                r0: r,
                c0: c,
                r1: r + 1,
                c1: c + 1
            }
        );
        // 書式だけは他のアプリの文字では使えない（通知を出して何もしない）
        select(&mut b, (r + 5, c), (r + 5, c));
        assert!(!b.paste(Some("9".into()), PasteKind::Formats));
        assert_eq!(b.notice.as_deref(), Some(FORMATS_OUTSIDE));
        assert_eq!(input(&b, r + 5, c), "");
        // 値だけは文字をそのまま入れる
        assert!(b.paste(Some("9".into()), PasteKind::Values));
        assert_eq!(input(&b, r + 5, c), "9");
    }

    #[test]
    fn clipboard_changed_by_other_app_drops_mark() {
        let mut b = book();
        let (r, c) = blank_area(&mut b);
        put(&mut b, (r, c), "=1+2");
        select(&mut b, (r, c), (r, c));
        let mut board = None;
        cmd(&mut b, "c", &mut board);
        let mut other = Some("abc".to_string());
        select(&mut b, (r + 1, c), (r + 1, c));
        cmd(&mut b, "v", &mut other);
        assert_eq!(input(&b, r + 1, c), "abc");
        assert!(b.clip.mark.is_none());
        // 読めないクリップボードで中のコピーが残っていれば、中のコピーを貼る
        cmd(&mut b, "c", &mut board);
        select(&mut b, (r + 2, c), (r + 2, c));
        assert!(b.paste(None, PasteKind::All));
        assert_eq!(input(&b, r + 2, c), "abc");
        // 何も無ければ何もしない
        b.clip = Clip::default();
        assert!(!b.paste(None, PasteKind::All));
    }

    #[test]
    fn clipboard_to_another_book_tells_that_rules_stay() {
        let mut a = book();
        put(&mut a, (0, 0), "x");
        let doc = a.doc.as_mut().unwrap();
        doc.apply(Edit::AddValidation {
            sheet: 0,
            rule: ppew_sml::Validation::new(vec![(1, 1, 1, 1)], ppew_sml::ValidationKind::Any),
        })
        .unwrap();
        select(&mut a, (0, 0), (0, 0));
        let text = a.copy(false);
        let mut b = book();
        select(&mut b, (2, 2), (2, 2));
        assert!(b.paste(text, PasteKind::All));
        assert_eq!(b.notice.as_deref(), Some(RULES_NOT_CARRIED));
    }

    #[test]
    fn clipboard_values_and_formats_only() {
        let mut b = book();
        let (r, c) = blank_area(&mut b);
        put(&mut b, (r, c), "=2*3");
        select(&mut b, (r, c), (r, c));
        assert!(b.run_format(&crate::format_panel::FormatCmd::Toggle(
            crate::format_panel::Flag::Bold
        )));
        let mut board = None;
        cmd(&mut b, "c", &mut board);
        assert!(b.can_paste(PasteKind::Formats));
        select(&mut b, (r + 1, c), (r + 1, c));
        assert!(b.paste(board.clone(), PasteKind::Values));
        assert_eq!(input(&b, r + 1, c), "6");
        assert!(!b.src().style(r + 1, c).bold);
        put(&mut b, (r + 2, c), "x");
        // 編集したのはコピーの範囲の外: 点線は残る
        assert!(b.clip.mark.is_some());
        select(&mut b, (r + 2, c), (r + 2, c));
        assert!(b.paste(board.clone(), PasteKind::Formats));
        assert_eq!(input(&b, r + 2, c), "x");
        assert!(b.src().style(r + 2, c).bold);
    }

    #[test]
    fn clipboard_mark_cleared_by_escape_edit_and_structure() {
        let mut b = book();
        let (r, c) = blank_area(&mut b);
        put(&mut b, (r, c), "5");
        let mut board = None;
        // Esc: 解いた後の ⌘V は何もしない
        select(&mut b, (r, c), (r, c));
        cmd(&mut b, "c", &mut board);
        b.key(CellKey::ClearCopy, VP);
        assert!(b.clip.mark.is_none());
        select(&mut b, (r + 1, c), (r + 1, c));
        cmd(&mut b, "v", &mut board);
        assert_eq!(input(&b, r + 1, c), "");
        // 範囲のセルの編集
        select(&mut b, (r, c), (r, c));
        cmd(&mut b, "c", &mut board);
        put(&mut b, (r, c), "6");
        assert!(b.clip.mark.is_none());
        // Delete で範囲を空にする
        select(&mut b, (r, c), (r, c));
        cmd(&mut b, "c", &mut board);
        b.clear_selection();
        assert!(b.clip.mark.is_none());
        // 元に戻す（範囲のセルが戻る）
        cmd(&mut b, "c", &mut board);
        b.undo_redo(false, VP);
        assert!(b.clip.mark.is_none());
        // 行の挿入（範囲がずれる）
        cmd(&mut b, "c", &mut board);
        b.sel.whole = Some(Whole::Rows);
        assert!(b.run_structure(&crate::structure::StructCmd::InsertRows));
        assert!(b.clip.mark.is_none());
    }

    #[test]
    fn clipboard_refused_paste_shows_engine_message() {
        let mut b = book();
        let (r, c) = blank_area(&mut b);
        put(&mut b, (r, c), "1");
        put(&mut b, (r + 1, c), "2");
        select(&mut b, (r, c), (r + 1, c));
        let mut board = None;
        cmd(&mut b, "c", &mut board);
        // 3 行は 2 行の倍数でない
        select(&mut b, (r, c + 1), (r + 2, c + 1));
        cmd(&mut b, "v", &mut board);
        assert!(b.notice.as_deref().is_some_and(|n| n.contains("大きさ")));
        assert_eq!(input(&b, r, c + 1), "");
        assert!(b.clip.mark.is_some());
    }

    #[test]
    fn clipboard_box_only_on_its_sheet_and_visible() {
        let mut b = book();
        assert!(b.plan(VP).copy_box.is_none());
        select(&mut b, (1, 1), (2, 2));
        let mut board = None;
        cmd(&mut b, "c", &mut board);
        let p = b
            .plan(VP)
            .copy_box
            .unwrap_or_else(|| panic!("点線があるはず"));
        let ca = b.src().col_axis();
        let ra = b.src().row_axis();
        assert_eq!(p.x, HDR_W + ca.start(1));
        assert_eq!(p.y, HDR_H + ra.start(1));
        assert_eq!(p.w, ca.size(1) + ca.size(2));
        assert_eq!(p.h, ra.size(1) + ra.size(2));
        // スクロールして見えなくなれば描かない
        b.state.scroll = (0.0, 100_000.0);
        assert!(b.plan(VP).copy_box.is_none());
        b.state.scroll = (0.0, 0.0);
        // 列全体のコピーは表の端で切る
        b.sel.collapse();
        b.state.sel = (0, 1);
        b.sel.start_drag((0, 1));
        b.sel.whole = Some(Whole::Cols);
        cmd(&mut b, "c", &mut board);
        let p = b
            .plan(VP)
            .copy_box
            .unwrap_or_else(|| panic!("点線があるはず"));
        let rows = b.src().rows();
        assert_eq!(p.h, ra_total(&b, rows));
        // 別のシートでは描かない
        if b.sheets.len() > 1 {
            b.switch(1);
            assert!(b.plan(VP).copy_box.is_none());
        }
    }

    fn ra_total(b: &Book, rows: usize) -> f32 {
        let ra = b.src().row_axis();
        ra.start(rows - 1) + ra.size(rows - 1)
    }

    #[test]
    fn clipboard_across_sheets_copy_and_cut() {
        let mut b = book();
        assert!(b.add_sheet());
        let second = b.active;
        assert!(b.switch(0));
        let (r, c) = blank_area(&mut b);
        put(&mut b, (r, c), "4");
        let f = format!("={}{}+1", crate::grid::col_name(c), r + 1);
        put(&mut b, (r + 1, c), &f);
        select(&mut b, (r + 1, c), (r + 1, c));
        let mut board = None;
        cmd(&mut b, "c", &mut board);
        assert!(b.switch(second));
        assert!(b.plan(VP).copy_box.is_none());
        // 別のシートへ 1 行下に貼る: 参照もずれる
        select(&mut b, (r + 2, c), (r + 2, c));
        cmd(&mut b, "v", &mut board);
        let f2 = format!("={}{}+1", crate::grid::col_name(c), r + 2);
        assert_eq!(input(&b, r + 2, c), f2);
        // 切り取って別のシートへ: 元のシートの元のセルは空になる
        assert!(b.switch(0));
        select(&mut b, (r, c), (r, c));
        cmd(&mut b, "x", &mut board);
        assert!(b.switch(second));
        select(&mut b, (0, 0), (0, 0));
        cmd(&mut b, "v", &mut board);
        assert_eq!(input(&b, 0, 0), "4");
        assert!(b.switch(0));
        assert_eq!(input(&b, r, c), "");
    }

    #[test]
    fn clipboard_survives_adding_a_sheet_before_the_source() {
        let mut b = book();
        assert!(b.add_sheet());
        assert!(b.switch(0));
        let (r, c) = blank_area(&mut b);
        put(&mut b, (r, c), "8");
        select(&mut b, (r, c), (r, c));
        let mut board = None;
        cmd(&mut b, "c", &mut board);
        // 元の右に足してから、元を右へ動かす（番号がずれる）
        assert!(b.add_sheet());
        assert!(b.switch(0));
        assert!(b.drop_tab(0, 2));
        assert!(b.switch(0));
        select(&mut b, (0, 0), (0, 0));
        cmd(&mut b, "v", &mut board);
        assert_eq!(input(&b, 0, 0), "8", "{:?}", b.notice);
    }

    #[test]
    fn clipboard_needs_a_workbook() {
        let mut b = Book::new(vec![(
            "Demo".into(),
            Box::new(DemoSource::new(10, 5)) as Box<dyn CellSource>,
        )]);
        let mut board = Some("1".to_string());
        cmd(&mut b, "c", &mut board);
        assert_eq!(board.as_deref(), Some("1"));
        assert!(b.clip.mark.is_none());
        assert!(!b.paste(board, PasteKind::All));
        assert!(!b.can_paste(PasteKind::All));
    }
}

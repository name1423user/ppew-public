//! 範囲のコピー・切り取り・貼り付けと、タブ区切りの文字の書き出し・取り込み（PLAN sheets M3-T05、
//! AC-013）。
//!
//! IronCalc の `UserModel::paste_from_clipboard` は使わない（D-043 で UserModel を使わない決め）。
//! 参照のずらし方は IronCalc と同じく数式の木（相対参照は数式のセルからのずれで持つ）を書き直す。
//! 切り取りの「移動」で他のセルの参照を追従させる関数（cut_paste.rs）は `pub(crate)` で、別の
//! シートへの移動も追わないので、ここで書く。

use super::{
    CALC_FAILED, CellRange, Done, LAST_COL, LAST_ROW, Pos, Slot, StyleLookup, fmt_key, slot_cell,
    style_of, walk_ranges,
};
use crate::{FrozenKind, Value, Workbook, check_formula, guard::SmlLimits, in_grid};
use ironcalc::base::expressions::parser::Node;
use ironcalc::base::expressions::parser::stringify::to_english_string;
use ironcalc::base::expressions::token::{self, get_error_by_english_name};
use ironcalc::base::expressions::types::CellReferenceRC;
use ironcalc::base::types::{ArrayKind, Cell, FormulaValue, MergedCell, SpillValue};
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// 1回の貼り付けで書くセルの数の上限（タブ区切りの文字の取り込みも同じ）。列1本はちょうど収まる。
pub const PASTE_MAX_CELLS: u64 = LAST_ROW as u64;

const SIZE_MISMATCH: &str = "コピー元と貼り付け先の大きさが違うため、貼り付けられません。貼り付け先は1つのセルか、同じ大きさの範囲を選んでください";
const OFF_SHEET: &str = "貼り付け先がシートの外にはみ出すため、貼り付けられません";
const MERGE_PART: &str = "結合したセルの一部には貼り付けられません";
const ARRAY_PART: &str = "配列数式の一部は変えられません";
pub(super) const ARRAY_COPY: &str =
    "配列数式（Ctrl+Shift+Enter）に関わる範囲は、まだ貼り付け・切り取りできません";
const TOO_MANY: &str = "貼り付ける範囲が広すぎます";

/// 貼り付ける中身（Excel の「貼り付け」「値の貼り付け」「書式の貼り付け」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteKind {
    /// 入力（数式は参照をずらす）と書式と結合。
    All,
    /// 値だけ（数式は計算結果の定数になる）。貼り付け先の書式はそのまま。
    Values,
    /// 書式と結合だけ。貼り付け先の中身はそのまま。
    Formats,
}

/// 1セルへの書き込み。
#[derive(Debug, Clone)]
pub(super) enum Write {
    /// 中身をそのまま置く（定数・空のセル）。
    Cell(Cell, Option<(Value, FrozenKind)>),
    /// 数式（`=` 付き）と書式番号。
    Formula(String, i32, Option<(Value, FrozenKind)>),
    /// 値だけ（貼り付け先の書式のまま）。
    Value(Value),
    /// 書式番号だけ。
    Style(i32),
    /// 値と書式番号（オートフィルの連続データ。入力として解釈し直さない）。
    Styled(Value, i32),
    /// セルを消す（切り取りの元）。
    Remove,
}

/// 数式の参照の直し方。
#[derive(Clone, Copy)]
pub(super) enum Shift {
    /// コピー: 相対参照は数式と一緒にずれる。シートの外へ出たら `#REF!`。
    Copy,
    /// 切り取りの移動: `src`（シート, 範囲）の中を指す参照は `dst_sheet` へ `(dr, dc)` ずらす。
    /// `dst`（貼り付けで上書きされ、`src` に重ならない範囲）だけを指す参照は `#REF!`。
    /// ほかの参照は同じセルを指したまま。
    Move {
        src: (u32, CellRange),
        dst: (u32, CellRange),
        dr: i32,
        dc: i32,
    },
}

fn contains((r0, c0, r1, c1): CellRange, r: i32, c: i32) -> bool {
    (r0..=r1).contains(&r) && (c0..=c1).contains(&c)
}

pub(super) fn intersects(a: CellRange, b: CellRange) -> bool {
    a.0 <= b.2 && b.0 <= a.2 && a.1 <= b.3 && b.1 <= a.3
}

pub(super) fn merge_rect(m: &MergedCell) -> CellRange {
    (
        m.row,
        m.column,
        m.row + m.height - 1,
        m.column + m.width - 1,
    )
}

fn valid(r: CellRange) -> bool {
    in_grid(r.0, r.1) && in_grid(r.2, r.3) && r.0 <= r.2 && r.1 <= r.3
}

/// 書くセルの数が上限に収まるか（`PASTE_MAX_CELLS` ちょうどまで可）。
pub(super) fn check_size(cells: u64) -> Result<(), String> {
    if cells > PASTE_MAX_CELLS {
        return Err(TOO_MANY.to_string());
    }
    Ok(())
}

/// 数式の木を `from` から `to` のセルへ動かしたときの形に直す。`names` は全シートの名前。
fn relocate(node: &mut Node, from: Pos, to: Pos, shift: Shift, names: &[String]) {
    let abs = |is_abs: bool, v: i32, base: i32| if is_abs { v } else { v + base };
    let store = |is_abs: bool, v: i32, base: i32| if is_abs { v } else { v - base };
    // 参照の（シート, 範囲）の行き先。`None` は #REF!
    let target = |sheet: u32, rect: CellRange| -> Option<(u32, CellRange)> {
        match shift {
            Shift::Copy => Some((sheet, rect)),
            Shift::Move { src, dst, dr, dc } => {
                let (r0, c0, r1, c1) = rect;
                if sheet == src.0 && contains(src.1, r0, c0) && contains(src.1, r1, c1) {
                    Some((dst.0, (r0 + dr, c0 + dc, r1 + dr, c1 + dc)))
                } else if sheet == dst.0
                    && contains(dst.1, r0, c0)
                    && contains(dst.1, r1, c1)
                    && !(sheet == src.0 && intersects(src.1, rect))
                {
                    None
                } else {
                    Some((sheet, rect))
                }
            }
        }
    };
    let name = |s: u32, had: bool| {
        (had || s != to.0)
            .then(|| names.get(s as usize).cloned())
            .flatten()
    };
    let mut f = |n: &mut Node| -> bool {
        match n {
            Node::ReferenceKind {
                sheet_name,
                sheet_index,
                absolute_row: ar,
                absolute_column: ac,
                row,
                column,
            } => {
                let (base_r, base_c) = match shift {
                    Shift::Copy => (to.1, to.2),
                    Shift::Move { .. } => (from.1, from.2),
                };
                let (r, c) = (abs(*ar, *row, base_r), abs(*ac, *column, base_c));
                let Some((s, (nr, nc, _, _))) = target(*sheet_index, (r, c, r, c)) else {
                    *n = Node::ErrorKind(token::Error::REF);
                    return true;
                };
                if !in_grid(nr, nc) {
                    *n = Node::ErrorKind(token::Error::REF);
                    return true;
                }
                if let Shift::Move { .. } = shift {
                    *row = store(*ar, nr, to.1);
                    *column = store(*ac, nc, to.2);
                    *sheet_name = name(s, sheet_name.is_some());
                    *sheet_index = s;
                }
                true
            }
            Node::RangeKind {
                sheet_name,
                sheet_index,
                absolute_row1: ar1,
                absolute_column1: ac1,
                row1,
                column1,
                absolute_row2: ar2,
                absolute_column2: ac2,
                row2,
                column2,
            } => {
                let (base_r, base_c) = match shift {
                    Shift::Copy => (to.1, to.2),
                    Shift::Move { .. } => (from.1, from.2),
                };
                let rect = (
                    abs(*ar1, *row1, base_r),
                    abs(*ac1, *column1, base_c),
                    abs(*ar2, *row2, base_r),
                    abs(*ac2, *column2, base_c),
                );
                let Some((s, (a, b, c, d))) = target(*sheet_index, rect) else {
                    *n = Node::ErrorKind(token::Error::REF);
                    return true;
                };
                if !(in_grid(a, b) && in_grid(c, d)) {
                    *n = Node::ErrorKind(token::Error::REF);
                    return true;
                }
                if let Shift::Move { .. } = shift {
                    *row1 = store(*ar1, a, to.1);
                    *column1 = store(*ac1, b, to.2);
                    *row2 = store(*ar2, c, to.1);
                    *column2 = store(*ac2, d, to.2);
                    *sheet_name = name(s, sheet_name.is_some());
                    *sheet_index = s;
                }
                true
            }
            _ => false,
        }
    };
    walk_ranges(node, &mut f);
}

/// タブ区切りの文字を行・列に分ける（Excel と同じく `"` で囲んだ値はタブ・改行・`""` を含められる）。
/// 改行は `\r\n`・`\n`・`\r`。最後の改行の後の空の行は数えない。
pub fn parse_tsv(text: &str) -> Vec<Vec<String>> {
    let chars: Vec<char> = text.chars().collect();
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut i = 0;
    let n = chars.len();
    if n == 0 {
        return rows;
    }
    // close[p]: p から読む囲みの中身を閉じる `"`（`""` は飛ばす）の位置。後ろから一度で求めて、
    // 値ごとに先を読み直さない（全体を一度だけ見るので、どの文字でも長さに比例して終わる）
    let mut close = vec![None; n + 1];
    for p in (0..n).rev() {
        close[p] = match (chars[p], chars.get(p + 1)) {
            ('"', Some('"')) => close[p + 2],
            ('"', _) => Some(p),
            _ => close[p + 1],
        };
    }
    // 値の数は区切りの数＋1 以下なので n+1 回で必ず読み終わる（回数を決めておき、壊れても止まる）
    for _ in 0..=n {
        // 1つの値を読む。`"` で始まり、閉じる `"` の後がタブ・改行・終わりなら囲みとして読む
        let mut field = String::new();
        let mut quoted = false;
        if chars.get(i) == Some(&'"')
            && let Some(j) = close[i + 1]
            && matches!(chars.get(j + 1), None | Some('\t' | '\n' | '\r'))
        {
            // 中身の `"` は前から組んだ `""` だけ（close の作り方から）なので replace と同じ組み方
            field = chars[i + 1..j]
                .iter()
                .collect::<String>()
                .replace("\"\"", "\"");
            quoted = true;
            i = j + 1;
        }
        if !quoted {
            let end = chars[i..]
                .iter()
                .position(|c| matches!(c, '\t' | '\n' | '\r'))
                .map_or(n, |p| i + p);
            field.extend(&chars[i..end]);
            i = end;
        }
        row.push(field);
        match chars.get(i) {
            Some('\t') => i += 1,
            Some('\r') | Some('\n') => {
                i += if chars[i] == '\r' && chars.get(i + 1) == Some(&'\n') {
                    2
                } else {
                    1
                };
                rows.push(std::mem::take(&mut row));
                if i >= n {
                    break;
                }
            }
            _ => {
                rows.push(std::mem::take(&mut row));
                break;
            }
        }
    }
    rows
}

/// 1つの値をタブ区切りの文字に書く（タブ・改行を含むか `"` で始まるなら `"` で囲み、`"` を重ねる）。
fn tsv_field(s: &str) -> String {
    if s.contains(['\t', '\n', '\r']) || s.starts_with('"') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

impl Workbook {
    /// 範囲の表示の文字をタブ区切りで返す（他のアプリへのコピー）。行は `\r\n` で区切り、最後にも
    /// `\r\n` を付ける（Excel と同じ）。最後の行・列まで届く範囲と `PASTE_MAX_CELLS` を超える範囲は
    /// 使用範囲の右下で切る（列全体を選んでも 1,048,576 行を書かない）。
    pub fn copy_text(&self, sheet: u32, range: CellRange) -> String {
        let (r0, c0, r1, c1) = range;
        // 列全体・行全体・広すぎる範囲は使用範囲で切る（Excel は選んだ範囲の空の値も書く）
        let area = i64::from(r1 - r0 + 1) * i64::from(c1 - c0 + 1);
        let (r1, c1) = if r1 == LAST_ROW || c1 == LAST_COL || area as u64 > PASTE_MAX_CELLS {
            let (mr, mc) = self.sheet_dims(sheet);
            (r1.min(mr).max(r0), c1.min(mc).max(c0))
        } else {
            (r1, c1)
        };
        let mut out = String::new();
        for r in r0..=r1 {
            let line: Vec<String> = (c0..=c1)
                .map(|c| tsv_field(&self.cell_text(sheet, r, c)))
                .collect();
            out.push_str(&line.join("\t"));
            out.push_str("\r\n");
        }
        out
    }

    /// タブ区切りの文字（他のアプリからのコピー）を `(row, col)` を左上に貼り付ける操作を作る。
    /// 各値はセルへの入力と同じ扱い（`=` 始まりは数式、空はセルを空に）。適用は `apply`。
    /// シートの外へはみ出す・結合したセルの一部に掛かる・多すぎるときは `Err`（文言）。
    pub fn paste_text_edit(
        &self,
        sheet: u32,
        row: i32,
        col: i32,
        text: &str,
    ) -> Result<super::Edit, String> {
        let rows = parse_tsv(text);
        let h = rows.len() as i64;
        let w = rows.iter().map(Vec::len).max().unwrap_or(0) as i64;
        check_size((h * w) as u64)?;
        // mutants: equivalent — `||`→`&&`: parse_tsv は空の入力で0行、各行は値が1つ以上（tests/clipboard.rs の parse_tsv の試験）なので h と w は同時にだけ 0
        if h == 0 || w == 0 {
            return Ok(super::Edit::SetInputs {
                sheet,
                cells: Vec::new(),
            });
        }
        let (r1, c1) = (i64::from(row) + h - 1, i64::from(col) + w - 1);
        if !in_grid(row, col) || r1 > i64::from(LAST_ROW) || c1 > i64::from(LAST_COL) {
            return Err(OFF_SHEET.to_string());
        }
        let rect = (row, col, r1 as i32, c1 as i32);
        let ws = self.model.workbook.worksheet(sheet)?;
        if ws.merged_cells.iter().any(|m| {
            let mr = merge_rect(m);
            intersects(mr, rect)
                && !(contains(rect, mr.0, mr.1) && contains(rect, mr.2, mr.3))
                && !((h, w) == (1, 1) && (m.row, m.column) == (row, col))
        }) {
            return Err(MERGE_PART.to_string());
        }
        let mut cells = Vec::new();
        for (dr, line) in rows.into_iter().enumerate() {
            for (dc, v) in line.into_iter().enumerate() {
                let (r, c) = (row + dr as i32, col + dc as i32);
                // 結合の中の隠れたセルには書かない（左上だけ）
                if ws.is_covered_cell(r, c) {
                    continue;
                }
                cells.push((r, c, v));
            }
        }
        Ok(super::Edit::SetInputs { sheet, cells })
    }

    /// 範囲の貼り付け（`Edit::Paste`）を当てる。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn run_paste(
        &mut self,
        from_sheet: u32,
        from: CellRange,
        sheet: u32,
        to: CellRange,
        kind: PasteKind,
        cut: bool,
    ) -> Result<Done, String> {
        if !valid(from) || !valid(to) {
            return Err("範囲が正しくありません".to_string());
        }
        self.model.workbook.worksheet(from_sheet)?;
        self.model.workbook.worksheet(sheet)?;
        if cut && kind != PasteKind::All {
            return Err("切り取ったセルは、そのまま貼り付けてください".to_string());
        }
        let (h, w) = (from.2 - from.0 + 1, from.3 - from.1 + 1);
        let (th, tw) = (to.2 - to.0 + 1, to.3 - to.1 + 1);
        // 貼り付け先の範囲。1セルか同じ大きさならその位置へ1回、コピーで倍数なら繰り返して埋める
        let rect = if (th, tw) == (1, 1) || (th, tw) == (h, w) {
            let (r1, c1) = (
                i64::from(to.0) + i64::from(h) - 1,
                i64::from(to.1) + i64::from(w) - 1,
            );
            if r1 > i64::from(LAST_ROW) || c1 > i64::from(LAST_COL) {
                return Err(OFF_SHEET.to_string());
            }
            (to.0, to.1, r1 as i32, c1 as i32)
        } else if !cut && th % h == 0 && tw % w == 0 {
            to
        } else {
            return Err(SIZE_MISMATCH.to_string());
        };
        let (dr, dc) = (rect.0 - from.0, rect.1 - from.1);
        if cut && from_sheet == sheet && (dr, dc) == (0, 0) {
            return Ok((Vec::new(), None));
        }
        let tiles = (
            ((rect.2 - rect.0 + 1) / h) as u64,
            ((rect.3 - rect.1 + 1) / w) as u64,
        );
        let src_cells = self.cells_in(from_sheet, from)?;
        self.check_arrays(sheet, rect)?;
        if cut {
            self.check_arrays(from_sheet, from)?;
        }

        // 結合: 貼り付け先に全部入る結合は消し（値だけは残す）、一部だけ掛かるなら断る
        let src_merges: Vec<MergedCell> = if kind == PasteKind::Values {
            Vec::new()
        } else {
            let ws = self.model.workbook.worksheet(from_sheet)?;
            ws.merged_cells
                .iter()
                .filter(|m| {
                    let mr = merge_rect(m);
                    contains(from, mr.0, mr.1) && contains(from, mr.2, mr.3)
                })
                .copied()
                .collect()
        };
        // 空の元を全体へ貼るときも繰り返しの回数で止める
        let work = (src_cells.len() + src_merges.len()).max(1) as u64;
        check_size(tiles.0.saturating_mul(tiles.1).saturating_mul(work))?;
        if kind == PasteKind::All {
            let ws = self.model.workbook.worksheet(from_sheet)?;
            let cse = src_cells.iter().any(|&(_, r, c)| {
                matches!(
                    ws.cell(r, c).as_deref(),
                    Some(Cell::ArrayFormula {
                        kind: ArrayKind::Cse,
                        ..
                    })
                )
            });
            if cse {
                return Err(ARRAY_COPY.to_string());
            }
        }
        if cut && from_sheet != sheet && !src_merges.is_empty() {
            return Err(
                "結合したセルを含む範囲は、別のシートへ切り取って貼り付けられません".to_string(),
            );
        }
        let single = (h, w) == (1, 1) && rect.0 == rect.2 && rect.1 == rect.3;
        let old_merges = self.model.workbook.worksheet(sheet)?.merged_cells.clone();
        let mut kept = Vec::new();
        let mut merges_change = false;
        for m in &old_merges {
            let mr = merge_rect(m);
            let moving = cut && src_merges.contains(m);
            if moving {
                merges_change = true;
                continue;
            }
            if !intersects(mr, rect) {
                kept.push(*m);
            } else if contains(rect, mr.0, mr.1) && contains(rect, mr.2, mr.3) {
                if kind == PasteKind::Values {
                    kept.push(*m);
                } else {
                    merges_change = true;
                }
            } else if single && (m.row, m.column) == (rect.0, rect.1) {
                kept.push(*m);
            } else {
                return Err(MERGE_PART.to_string());
            }
        }
        let merge_tiles = if src_merges.is_empty() {
            0
        } else {
            tiles.0 as i32
        };
        for ty in 0..merge_tiles {
            for tx in 0..tiles.1 as i32 {
                for m in &src_merges {
                    merges_change = true;
                    kept.push(MergedCell {
                        row: m.row + dr + ty * h,
                        column: m.column + dc + tx * w,
                        width: m.width,
                        height: m.height,
                    });
                }
            }
        }
        let new_merges = kept;
        // 書式だけの貼り付けは中身が残る。結合で隠れた中身は開き直すと読めないので断る（結合と同じ）
        if kind == PasteKind::Formats && merges_change {
            let hides = self.cells_in(sheet, rect)?.into_iter().any(|(_, r, c)| {
                self.model.workbook.worksheet(sheet).is_ok_and(|ws| {
                    !matches!(
                        ws.cell(r, c).as_deref(),
                        None | Some(Cell::EmptyCell { .. })
                    )
                }) && new_merges
                    .iter()
                    .any(|m| m.contains(r, c) && (m.row, m.column) != (r, c))
            });
            if hides {
                return Err("結合で隠れる中身があるので、書式は貼り付けられません".to_string());
            }
        }
        // 値だけのときは、結合の中の隠れたセルには書かない
        let covered = |r: i32, c: i32| {
            kind == PasteKind::Values
                && new_merges
                    .iter()
                    .any(|m| m.contains(r, c) && (m.row, m.column) != (r, c))
        };

        // 書く中身を先に全部決める（同じシートで重なっても元を読み終えてから書く）
        let names: Vec<String> = self
            .model
            .workbook
            .worksheets
            .iter()
            .map(|w| w.get_name())
            .collect();
        let shift = if cut {
            Shift::Move {
                src: (from_sheet, from),
                dst: (sheet, rect),
                dr,
                dc,
            }
        } else {
            Shift::Copy
        };
        let mut plan: BTreeMap<Pos, Write> = BTreeMap::new();
        let src_ws = self.model.workbook.worksheet(from_sheet)?;
        let src_look = StyleLookup::new(src_ws);
        for &(_, sr, sc) in &src_cells {
            let Some(cell) = src_ws.cell(sr, sc).map(std::borrow::Cow::into_owned) else {
                continue;
            };
            let s = cell.get_style();
            let frozen = self.frozen.get(&(from_sheet, sr, sc)).cloned();
            // 値だけの貼り付けではエラーもエラーのまま
            // 循環の `#CIRC!` は定数にすると Excel に無い値が残るので、Excel と同じく 0
            let value = match self.typed_value(from_sheet, sr, sc) {
                Value::Error(e) if e == "#CIRC!" => Value::Number(0.0),
                v => v,
            };
            for ty in 0..tiles.0 as i32 {
                for tx in 0..tiles.1 as i32 {
                    let (r, c) = (sr + dr + ty * h, sc + dc + tx * w);
                    if covered(r, c) {
                        continue;
                    }
                    let write = match kind {
                        PasteKind::Formats => Write::Style(s),
                        PasteKind::Values => Write::Value(value.clone()),
                        PasteKind::All => match &cell {
                            Cell::CellFormula { f, .. } | Cell::ArrayFormula { f, .. } => {
                                let text = self.moved_formula(
                                    from_sheet,
                                    *f,
                                    (from_sheet, sr, sc),
                                    (sheet, r, c),
                                    shift,
                                    &names,
                                )?;
                                Write::Formula(text, s, if cut { frozen.clone() } else { None })
                            }
                            Cell::SpillCell { .. } => Write::Cell(Cell::EmptyCell { s }, None),
                            other => Write::Cell(other.clone(), None),
                        },
                    };
                    plan.insert((sheet, r, c), write);
                }
            }
        }
        // 貼り付け先で、元が空のところ（元の空のセルの書式で上書きする）
        for (_, r, c) in self.cells_in(sheet, rect)? {
            if plan.contains_key(&(sheet, r, c)) || covered(r, c) {
                continue;
            }
            let (sr, sc) = (
                from.0 + (r - rect.0).rem_euclid(h),
                from.1 + (c - rect.1).rem_euclid(w),
            );
            let s = src_look.index(src_ws, sr, sc);
            let write = match kind {
                PasteKind::All => Write::Cell(Cell::EmptyCell { s }, None),
                PasteKind::Values => Write::Value(Value::Empty),
                PasteKind::Formats => Write::Style(s),
            };
            plan.insert((sheet, r, c), write);
        }
        if cut {
            // 元のセルを消す
            for &(_, r, c) in &src_cells {
                let p = (from_sheet, r, c);
                plan.entry(p).or_insert(Write::Remove);
            }
            // 動かしたセルを指していた数式を、新しい位置を指すように直す
            for (i, ws) in self.model.workbook.worksheets.iter().enumerate() {
                let i = i as u32;
                for (r, c, cell) in ws.sheet_data.cells() {
                    let (Cell::CellFormula { f, s, .. } | Cell::ArrayFormula { f, s, .. }) = &*cell
                    else {
                        continue;
                    };
                    if plan.contains_key(&(i, r, c))
                        // mutants: equivalent — この行の `||`→`&&`: 切り取りでは元の範囲と貼り付け先の数式セルは全部計画にあり、計画はその外に無いので、どれも「計画にある」と同じ
                        || (i == from_sheet && contains(from, r, c))
                        // mutants: equivalent — この行の `||`→`&&`: 上の行と同じ理由
                        || (i == sheet && contains(rect, r, c))
                    {
                        continue;
                    }
                    let p = (i, r, c);
                    let text = self.moved_formula(i, *f, p, p, shift, &names)?;
                    if text != self.model.get_cell_formula(i, r, c)?.unwrap_or_default() {
                        if matches!(
                            &*cell,
                            Cell::ArrayFormula {
                                kind: ArrayKind::Cse,
                                ..
                            }
                        ) {
                            return Err(ARRAY_COPY.to_string());
                        }
                        plan.insert(p, Write::Formula(text, *s, self.frozen.get(&p).cloned()));
                    }
                }
            }
        }
        let merges = merges_change.then_some((sheet, new_merges));
        self.commit_plan(plan, merges)
    }

    /// 決めた書き込みを当てて再計算する（貼り付け・オートフィルの共通）。`merges` はシートの結合を
    /// 置き換えるとき。途中で失敗したら全部戻す。
    pub(super) fn commit_plan(
        &mut self,
        plan: BTreeMap<Pos, Write>,
        merges: Option<(u32, Vec<MergedCell>)>,
    ) -> Result<Done, String> {
        check_size(plan.len() as u64)?;
        for w in plan.values() {
            if let Write::Formula(t, ..) = w {
                check_formula(t, &SmlLimits::default())
                    .map_err(|_| "数式が長すぎるか、入れ子が深すぎます".to_string())?;
            }
        }

        // 書く
        let snap = match &merges {
            Some((sheet, _)) => Some((*sheet, self.snap(*sheet)?)),
            None => None,
        };
        let mut before: Vec<(Pos, Slot)> = Vec::with_capacity(plan.len());
        for pos in plan.keys() {
            before.push((*pos, self.slot(*pos)?));
        }
        // 変更箇所は開いた時のセルと比べるので、書く前の中身を先に控える
        for (pos, slot) in &before {
            self.history
                .base
                .entry(*pos)
                .or_insert_with(|| slot.cell.clone());
        }
        let r = catch_unwind(AssertUnwindSafe(|| -> Result<(), String> {
            for (pos, write) in plan {
                self.put(pos, write)?;
            }
            if let Some((sheet, m)) = merges {
                self.model.workbook.worksheet_mut(sheet)?.merged_cells = m;
            }
            Ok(())
        }));
        match r {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                self.revert(before, snap)?;
                return Err(e);
            }
            Err(_) => {
                self.revert(before, snap)?;
                return Err(CALC_FAILED.to_string());
            }
        }
        if self.recalculate().is_err() {
            self.revert(before, snap)?;
            return Err(CALC_FAILED.to_string());
        }
        if let Some((sh, s)) = &snap {
            self.history
                .fmt_sheets
                .entry(*sh)
                .or_insert_with(|| fmt_key(s));
        }
        // 書く途中で一度空にしたセルにも変更の印が付くので、同じ中身に戻ったセルも見直す
        for (pos, slot) in &before {
            self.touched(*pos, &slot.cell);
        }
        before.retain(|(p, s)| {
            slot_cell(self, *p) != s.cell || self.frozen.get(p) != s.frozen.as_ref()
        });
        for (pos, slot) in &before {
            self.history
                .fmt_cells
                .entry(*pos)
                .or_insert_with(|| style_of(&slot.cell));
        }
        Ok((before, snap))
    }

    /// 数式のセル（シート `sheet` の数式番号 `f`）を `from` から `to` へ動かした数式（`=` 付き）。
    pub(super) fn moved_formula(
        &self,
        sheet: u32,
        f: i32,
        from: Pos,
        to: Pos,
        shift: Shift,
        names: &[String],
    ) -> Result<String, String> {
        let (node, _) = self
            .model
            .parsed_formulas
            .get(sheet as usize)
            .and_then(|v| v.get(f as usize))
            .ok_or_else(|| "数式を読めませんでした".to_string())?;
        let mut node = Node::clone(node);
        relocate(&mut node, from, to, shift, names);
        let ctx = CellReferenceRC {
            sheet: names.get(to.0 as usize).cloned().unwrap_or_default(),
            row: to.1,
            column: to.2,
        };
        Ok(format!("={}", to_english_string(&node, &ctx)))
    }

    /// セルの値。`value` と違い、計算したエラーも `Value::Error` で返す（`value` は文字で返す）。
    pub(crate) fn typed_value(&self, sheet: u32, r: i32, c: i32) -> Value {
        if self.is_frozen(sheet, r, c) {
            return self.value(sheet, r, c);
        }
        let cell = self
            .model
            .workbook
            .worksheet(sheet)
            .ok()
            .and_then(|ws| ws.cell(r, c).map(std::borrow::Cow::into_owned));
        match cell {
            Some(
                Cell::CellFormula {
                    v: FormulaValue::Error { ei, .. },
                    ..
                }
                | Cell::ArrayFormula {
                    v: FormulaValue::Error { ei, .. },
                    ..
                }
                | Cell::SpillCell {
                    v: SpillValue::Error(ei),
                    ..
                }
                | Cell::ErrorCell { ei, .. },
            ) => Value::Error(ei.to_string()),
            _ => self.value(sheet, r, c),
        }
    }

    /// 範囲が配列数式（Ctrl+Shift+Enter）の一部だけに掛かるなら断る。
    pub(super) fn check_arrays(&self, sheet: u32, rect: CellRange) -> Result<(), String> {
        let ws = self.model.workbook.worksheet(sheet)?;
        for (r, c, cell) in ws.sheet_data.cells() {
            if let Cell::ArrayFormula {
                kind: ArrayKind::Cse,
                r: (w, h),
                ..
            } = &*cell
            {
                let ar = (r, c, r + h - 1, c + w - 1);
                if intersects(ar, rect)
                    && !(contains(rect, ar.0, ar.1) && contains(rect, ar.2, ar.3))
                {
                    return Err(ARRAY_PART.to_string());
                }
            }
        }
        Ok(())
    }

    /// 1セルに書く（再計算はしない）。
    fn put(&mut self, pos: Pos, write: Write) -> Result<(), String> {
        let (sheet, r, c) = pos;
        let empty = |cell| Slot { cell, frozen: None };
        match write {
            Write::Cell(cell, frozen) => self.restore(
                pos,
                Slot {
                    cell: Some(cell),
                    frozen,
                },
            ),
            Write::Remove => self.restore(pos, empty(None)),
            Write::Formula(text, s, frozen) => {
                // 動的配列のこぼれなどを先に片付ける
                self.restore(pos, empty(None))?;
                self.model.update_cell_with_formula(sheet, r, c, text)?;
                self.model
                    .workbook
                    .worksheet_mut(sheet)?
                    .set_cell_style(r, c, s)?;
                match frozen {
                    Some(f) => _ = self.frozen.insert(pos, f),
                    None => self.mark_typed(pos),
                }
                Ok(())
            }
            Write::Styled(v, s) => {
                self.put(pos, Write::Value(v))?;
                self.put(pos, Write::Style(s))
            }
            Write::Style(s) => self
                .model
                .workbook
                .worksheet_mut(sheet)?
                .set_cell_style(r, c, s),
            Write::Value(v) => {
                let had = slot_cell(self, pos);
                if let Some(old) = &had {
                    self.restore(pos, empty(Some(Cell::EmptyCell { s: old.get_style() })))?;
                } else {
                    self.frozen.remove(&pos);
                }
                let m = &mut self.model;
                match v {
                    Value::Empty => Ok(()),
                    Value::Number(n) => m.update_cell_with_number(sheet, r, c, n),
                    Value::Bool(b) => m.update_cell_with_bool(sheet, r, c, b),
                    Value::Text(t) => m.update_cell_with_text(sheet, r, c, &t),
                    Value::Error(e) => match get_error_by_english_name(&e) {
                        Some(ei) => {
                            let s = m.get_cell_style_index(sheet, r, c)?;
                            m.workbook.worksheet_mut(sheet)?.sheet_data.set_cell(
                                r,
                                c,
                                Cell::ErrorCell { ei, s },
                            );
                            Ok(())
                        }
                        None => m.update_cell_with_text(sheet, r, c, &e),
                    },
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::blank;

    fn paste(from: CellRange, to: CellRange, cut: bool) -> super::super::Edit {
        super::super::Edit::Paste {
            from_sheet: 0,
            from,
            sheet: 0,
            to,
            kind: PasteKind::All,
            cut,
        }
    }

    #[test]
    fn clipboard_cse_array_is_refused() {
        let mut wb = blank();
        wb.set_input(0, 1, 1, "1").unwrap();
        wb.set_input(0, 2, 1, "2").unwrap();
        wb.model
            .set_user_array_formula(0, 1, 2, 1, 2, "=A1:A2*10")
            .unwrap();
        wb.recalculate().unwrap();
        assert_eq!(wb.value(0, 2, 2), Value::Number(20.0));
        // 配列を含む範囲のコピー・配列の一部への貼り付け・配列が指す範囲の切り取り
        for (e, from, to, cut) in [
            ("copy", (1, 2, 2, 2), (5, 5, 5, 5), false),
            ("part", (1, 1, 1, 1), (2, 2, 2, 2), false),
            ("cut", (1, 1, 2, 1), (5, 1, 5, 1), true),
        ] {
            let r = wb.apply(paste(from, to, cut));
            assert!(
                r.as_ref().is_err_and(|m| m.contains("配列数式")),
                "{e}: {r:?}"
            );
        }
        assert_eq!(wb.value(0, 2, 2), Value::Number(20.0));
        assert_eq!(wb.cell_input(0, 1, 1), "1");
        // 配列を丸ごと上書きする値だけの貼り付けは通る
        let mut wb2 = blank();
        wb2.set_input(0, 1, 1, "7").unwrap();
        assert!(wb2.apply(paste((1, 1, 1, 1), (3, 3, 3, 3), false)).is_ok());
    }

    #[test]
    fn clipboard_size_check_exact_and_one_over() {
        assert!(check_size(PASTE_MAX_CELLS).is_ok());
        assert!(check_size(PASTE_MAX_CELLS + 1).is_err());
    }

    // ---- SH-M5-1m-g: mutants run 47263643359 の missed を値で捕まえる ----

    use crate::{Edit, FormatChange};

    fn run(
        wb: &mut Workbook,
        from: CellRange,
        to: CellRange,
        kind: PasteKind,
        cut: bool,
    ) -> Result<Done, String> {
        wb.run_paste(0, from, 0, to, kind, cut)
    }

    fn merge(wb: &mut Workbook, sheet: u32, range: CellRange) {
        wb.apply(Edit::Merge { sheet, range }).unwrap();
    }

    fn sorted(mut v: Vec<(u32, u32, u32, u32)>) -> Vec<(u32, u32, u32, u32)> {
        v.sort_unstable();
        v
    }

    #[test]
    fn mut_1m_g_bad_range_is_refused() {
        let mut wb = blank();
        wb.set_input(0, 1, 1, "1").unwrap();
        for from in [(0, 1, 0, 1), (2, 1, 1, 1)] {
            let r = run(&mut wb, from, (3, 3, 3, 3), PasteKind::All, false);
            assert_eq!(
                r.err().as_deref(),
                Some("範囲が正しくありません"),
                "{from:?}"
            );
        }
        assert_eq!(wb.value(0, 3, 3), Value::Empty);
    }

    #[test]
    fn mut_1m_g_cut_to_same_cell_of_other_sheet_moves() {
        let mut wb = blank();
        wb.apply(Edit::AddSheet {
            at: 1,
            name: Some("T".into()),
        })
        .unwrap();
        wb.set_input(0, 1, 1, "5").unwrap();
        wb.run_paste(0, (1, 1, 1, 1), 1, (1, 1, 1, 1), PasteKind::All, true)
            .unwrap();
        assert_eq!(wb.value(1, 1, 1), Value::Number(5.0));
        assert_eq!(wb.cell_input(0, 1, 1), "");
    }

    #[test]
    fn mut_1m_g_merge_partly_in_source_is_not_copied() {
        let mut wb = blank();
        wb.set_input(0, 1, 1, "a").unwrap();
        merge(&mut wb, 0, (1, 2, 1, 3));
        run(&mut wb, (1, 1, 1, 2), (5, 1, 5, 1), PasteKind::All, false).unwrap();
        assert_eq!(wb.merges(0), vec![(0, 1, 0, 2)]);
    }

    #[test]
    fn mut_1m_g_work_counts_cells_plus_merges_exact_and_one_over() {
        let mut wb = blank();
        wb.set_input(0, 1, 1, "x").unwrap();
        let ws = wb.model.workbook.worksheet_mut(0).unwrap();
        // 元の結合 A1:B1（セルは A1 だけ）と、貼り付け先に一部だけ掛かる結合 B3:C3
        for (row, column) in [(1, 1), (3, 2)] {
            ws.merged_cells.push(MergedCell {
                row,
                column,
                width: 2,
                height: 1,
            });
        }
        // 1回に書くのは (セル 1 + 結合 1) × 繰り返しの回数
        let half = (PASTE_MAX_CELLS / 2) as i32;
        let exact = run(
            &mut wb,
            (1, 1, 1, 2),
            (2, 1, 1 + half, 2),
            PasteKind::All,
            false,
        );
        assert_eq!(
            exact.err().as_deref(),
            Some(MERGE_PART),
            "ちょうどは大きさで断らない"
        );
        let over = run(
            &mut wb,
            (1, 1, 1, 2),
            (2, 1, 2 + half, 2),
            PasteKind::All,
            false,
        );
        assert_eq!(over.err().as_deref(), Some(TOO_MANY), "1つ超え");
    }

    #[test]
    fn mut_1m_g_cut_merge_within_sheet_moves_it() {
        let mut wb = blank();
        wb.set_input(0, 1, 1, "m").unwrap();
        merge(&mut wb, 0, (1, 1, 1, 2));
        run(&mut wb, (1, 1, 1, 2), (3, 1, 3, 1), PasteKind::All, true).unwrap();
        assert_eq!(wb.merges(0), vec![(2, 0, 2, 1)]);
        assert_eq!(wb.cell_input(0, 3, 1), "m");
    }

    #[test]
    fn mut_1m_g_one_cell_tiled_over_merge_corner_is_refused() {
        let mut wb = blank();
        wb.set_input(0, 1, 1, "1").unwrap();
        merge(&mut wb, 0, (1, 4, 1, 5));
        // 1セルを D1:D2 へ繰り返す。D1:E1 の結合は左上が同じでも一部だけ掛かる
        let r = run(&mut wb, (1, 1, 1, 1), (1, 4, 2, 4), PasteKind::All, false);
        assert_eq!(r.err().as_deref(), Some(MERGE_PART));
        assert_eq!(wb.merges(0), vec![(0, 3, 0, 4)]);
    }

    #[test]
    fn mut_1m_g_tiled_merges_land_at_each_tile() {
        let mut wb = blank();
        wb.set_input(0, 1, 1, "m").unwrap();
        merge(&mut wb, 0, (1, 1, 2, 2));
        // A1:B2 を D4:G7 へ（2×2 回）
        run(&mut wb, (1, 1, 2, 2), (4, 4, 7, 7), PasteKind::All, false).unwrap();
        assert_eq!(
            sorted(wb.merges(0)),
            vec![
                (0, 0, 1, 1),
                (3, 3, 4, 4),
                (3, 5, 4, 6),
                (5, 3, 6, 4),
                (5, 5, 6, 6)
            ]
        );
        for (r, c) in [(4, 4), (4, 6), (6, 4), (6, 6)] {
            assert_eq!(wb.cell_input(0, r, c), "m", "{r},{c}");
        }
    }

    #[test]
    fn mut_1m_g_tiled_values_land_at_each_tile() {
        let mut wb = blank();
        wb.set_input(0, 1, 1, "1").unwrap();
        wb.set_input(0, 1, 2, "2").unwrap();
        run(&mut wb, (1, 1, 1, 2), (1, 4, 1, 7), PasteKind::All, false).unwrap();
        let row: Vec<Value> = (4..=7).map(|c| wb.value(0, 1, c)).collect();
        let n = Value::Number;
        assert_eq!(row, vec![n(1.0), n(2.0), n(1.0), n(2.0)]);
        wb.set_input(0, 2, 1, "3").unwrap();
        run(&mut wb, (1, 1, 2, 1), (4, 1, 7, 1), PasteKind::All, false).unwrap();
        let col: Vec<Value> = (4..=7).map(|r| wb.value(0, r, 1)).collect();
        assert_eq!(col, vec![n(1.0), n(3.0), n(1.0), n(3.0)]);
    }

    #[test]
    fn mut_1m_g_values_skip_hidden_cells_of_merge() {
        let mut wb = blank();
        wb.set_input(0, 1, 1, "1").unwrap();
        wb.set_input(0, 1, 2, "2").unwrap();
        merge(&mut wb, 0, (1, 4, 1, 5));
        run(
            &mut wb,
            (1, 1, 1, 2),
            (1, 4, 1, 4),
            PasteKind::Values,
            false,
        )
        .unwrap();
        assert_eq!(wb.value(0, 1, 4), Value::Number(1.0), "結合の左上には書く");
        assert_eq!(wb.value(0, 1, 5), Value::Empty, "隠れたセルには書かない");
        assert_eq!(wb.merges(0), vec![(0, 3, 0, 4)]);
    }

    fn flags(wb: &Workbook, r: i32, c: i32) -> (bool, bool, bool) {
        let f = wb.cell_style(0, r as u32 - 1, c as u32 - 1);
        (f.bold, f.italic, f.underline)
    }

    fn style(wb: &mut Workbook, range: CellRange, k: usize) {
        let mut change = FormatChange::default();
        match k {
            0 => change.bold = Some(true),
            1 => change.italic = Some(true),
            _ => change.underline = Some(true),
        }
        wb.apply(Edit::SetFormat {
            sheet: 0,
            range,
            change,
        })
        .unwrap();
    }

    const B: (bool, bool, bool) = (true, false, false);
    const I: (bool, bool, bool) = (false, true, false);
    const U: (bool, bool, bool) = (false, false, true);

    #[test]
    fn mut_1m_g_empty_source_rows_style_the_matching_dest_row() {
        let mut wb = blank();
        // 元 B2:B4 はセルが無く、行の書式だけ（2 太字・3 斜体・4 下線）
        for k in 0..3 {
            let r = 2 + k as i32;
            style(&mut wb, (r, 1, r, LAST_COL), k);
        }
        for r in 5..=7 {
            wb.set_input(0, r, 5, "x").unwrap();
        }
        run(&mut wb, (2, 2, 4, 2), (5, 5, 7, 5), PasteKind::All, false).unwrap();
        let got: Vec<_> = (5..=7).map(|r| flags(&wb, r, 5)).collect();
        assert_eq!(got, vec![B, I, U]);
        assert_eq!(wb.cell_input(0, 5, 5), "");
    }

    #[test]
    fn mut_1m_g_empty_source_cols_style_the_matching_dest_col() {
        let mut wb = blank();
        for k in 0..3 {
            let c = 2 + k as i32;
            style(&mut wb, (1, c, LAST_ROW, c), k);
        }
        for c in 5..=7 {
            wb.set_input(0, 5, c, "x").unwrap();
        }
        run(&mut wb, (2, 2, 2, 4), (5, 5, 5, 7), PasteKind::All, false).unwrap();
        let got: Vec<_> = (5..=7).map(|c| flags(&wb, 5, c)).collect();
        assert_eq!(got, vec![B, I, U]);
    }

    #[test]
    fn mut_1m_g_cut_removes_source_formula_inside_moved_range() {
        let mut wb = blank();
        wb.set_input(0, 1, 1, "=B1").unwrap();
        wb.set_input(0, 1, 2, "1").unwrap();
        run(&mut wb, (1, 1, 1, 2), (5, 1, 5, 1), PasteKind::All, true).unwrap();
        assert_eq!(wb.cell_input(0, 1, 1), "");
        assert_eq!(wb.cell_input(0, 5, 1), "=B5");
        assert_eq!(wb.value(0, 5, 1), Value::Number(1.0));
    }

    #[test]
    fn mut_1m_g_cut_follows_reference_from_other_sheet_at_dest_coords() {
        let mut wb = blank();
        wb.apply(Edit::AddSheet {
            at: 1,
            name: Some("T".into()),
        })
        .unwrap();
        wb.set_input(0, 1, 1, "5").unwrap();
        // 別のシートの、貼り付け先と同じ番地のセル
        wb.set_input(1, 3, 1, "=Sheet1!A1").unwrap();
        run(&mut wb, (1, 1, 1, 1), (3, 1, 3, 1), PasteKind::All, true).unwrap();
        assert_eq!(wb.value(1, 3, 1), Value::Number(5.0));
        assert_eq!(wb.cell_input(1, 3, 1), "=Sheet1!A3");
    }

    #[test]
    fn mut_1m_g_check_arrays_bounds() {
        let mut wb = blank();
        wb.set_input(0, 1, 1, "1").unwrap();
        wb.set_input(0, 2, 1, "2").unwrap();
        // B1:B2 の配列数式
        wb.model
            .set_user_array_formula(0, 1, 2, 1, 2, "=A1:A2*10")
            .unwrap();
        wb.recalculate().unwrap();
        let part = Err(ARRAY_PART.to_string());
        // 配列のすぐ下・すぐ右は掛からない
        assert_eq!(wb.check_arrays(0, (3, 2, 3, 2)), Ok(()));
        assert_eq!(wb.check_arrays(0, (1, 3, 2, 3)), Ok(()));
        assert_eq!(wb.check_arrays(0, (1, 2, 2, 2)), Ok(()));
        assert_eq!(wb.check_arrays(0, (1, 1, 3, 3)), Ok(()));
        // 上だけ・下だけに掛かる
        assert_eq!(wb.check_arrays(0, (1, 2, 1, 2)), part);
        assert_eq!(wb.check_arrays(0, (2, 2, 2, 2)), part);
        assert_eq!(wb.check_arrays(0, (2, 1, 5, 5)), part);
    }
}

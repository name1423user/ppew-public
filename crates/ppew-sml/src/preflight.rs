//! 出す前の点検（UX-02、Sheets）。調べるだけで本は変えない。
//! エラー値のセル・中身のある非表示の行と列・非表示のシート・コメントを、シートの順に返す。
//! shortcut: 非表示のシートは中を見ない（名前を1件出すだけ）。書体・作成者名は Writer と違い見ない。

use std::collections::BTreeSet;

use ironcalc::base::expressions::utils::parse_reference_a1;
use ironcalc::base::types::CellType;

use crate::{SheetVisibility, Value, Workbook};

/// エラー値のセルは1シートにこの件数まで並べる（欄が重くならないように）。
const ERRORS_SHOWN: usize = 100;

/// 画面が移る先（シート、行と列は 0 始まり）。`cell` が `None` はシートごと（非表示で移れない）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub sheet: usize,
    pub cell: Option<(usize, usize)>,
    pub message: String,
}

fn a1(row: u32, col: u32) -> String {
    format!("{}{}", col_name(col), row + 1)
}

fn col_name(mut col: u32) -> String {
    let mut s = Vec::new();
    loop {
        s.push(char::from(b'A' + (col % 26) as u8));
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    s.iter().rev().collect()
}

/// 番号の並びを、続いている所ごとの (初め, 終わり) にする。
fn runs(set: &BTreeSet<u32>) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for &i in set {
        match out.last_mut() {
            Some(last) if last.1 + 1 == i => last.1 = i,
            _ => out.push((i, i)),
        }
    }
    out
}

impl Workbook {
    /// 出す前に見直す物の一覧。
    pub fn preflight(&self) -> Vec<Finding> {
        let mut out = Vec::new();
        for (sheet, name) in self.sheet_names().into_iter().enumerate() {
            let s = sheet as u32;
            let hidden = self
                .sheet_visibility(s)
                .is_some_and(|v| v != SheetVisibility::Visible);
            if hidden {
                out.push(Finding {
                    sheet,
                    cell: None,
                    message: format!("非表示のシートがあります: {name}"),
                });
                continue;
            }
            let zero = |v: Vec<(u32, f64)>| -> BTreeSet<u32> {
                v.into_iter().filter(|x| x.1 == 0.0).map(|x| x.0).collect()
            };
            let (rows, cols) = (zero(self.row_heights(s)), zero(self.col_widths(s)));
            // 中身のある非表示の行・列と、そこで最初のセル
            let mut in_rows = std::collections::BTreeMap::new();
            let mut in_cols = std::collections::BTreeMap::new();
            let mut errors = Vec::new();
            for ((r, c), v) in self.cell_values(s) {
                if v == Value::Empty {
                    continue;
                }
                if rows.contains(&r) {
                    in_rows.entry(r).or_insert(c);
                }
                if cols.contains(&c) {
                    in_cols.entry(c).or_insert(r);
                }
                let (row, col) = (r as i32 + 1, c as i32 + 1);
                // 計算の結果のエラーは `value` では文字になるので、セルの種類で見る
                let error = match self.saved((s, row, col)) {
                    Some(v) => matches!(v, Value::Error(_)),
                    None => self.model.get_cell_type(s, row, col) == Ok(CellType::ErrorValue),
                };
                if error {
                    errors.push((r, c, self.cell_text(s, row, col)));
                }
            }
            let mut push = |r: u32, c: u32, message: String| {
                out.push(Finding {
                    sheet,
                    cell: Some((r as usize, c as usize)),
                    message: format!("{name}: {message}"),
                });
            };
            for (r, c, e) in errors.iter().take(ERRORS_SHOWN) {
                push(*r, *c, format!("{} がエラーです（{e}）", a1(*r, *c)));
            }
            if let Some(&(r, c, _)) = errors.get(ERRORS_SHOWN) {
                let rest = errors.len() - ERRORS_SHOWN;
                push(r, c, format!("エラーのセルがほかに {rest} 件あります"));
            }
            for (from, to) in runs(&in_rows.keys().copied().collect()) {
                let range = if from == to {
                    format!("{}行目", from + 1)
                } else {
                    format!("{}〜{}行目", from + 1, to + 1)
                };
                let c = in_rows.get(&from).copied().unwrap_or(0);
                push(from, c, format!("中身のある {range}が非表示です"));
            }
            for (from, to) in runs(&in_cols.keys().copied().collect()) {
                let range = if from == to {
                    format!("{}列", col_name(from))
                } else {
                    format!("{}〜{}列", col_name(from), col_name(to))
                };
                let r = in_cols.get(&from).copied().unwrap_or(0);
                push(r, from, format!("中身のある {range}が非表示です"));
            }
            if let Ok(ws) = self.model.workbook.worksheet(s) {
                for comment in &ws.comments {
                    let Some(at) = parse_reference_a1(&comment.cell_ref) else {
                        continue;
                    };
                    let (r, c) = ((at.row - 1).max(0) as u32, (at.column - 1).max(0) as u32);
                    push(r, c, format!("{} にコメントがあります", a1(r, c)));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use ironcalc::base::types::{Comment, SheetState};

    #[test]
    fn preflight_lists_errors_hidden_parts_and_comments() {
        let mut wb = crate::new_workbook().unwrap();
        assert_eq!(wb.preflight(), []);
        for (r, c, t) in [(1, 1, "=1/0"), (3, 2, "x"), (4, 2, "y"), (1, 28, "z")] {
            wb.set_input(0, r, c, t).unwrap();
        }
        wb.model.set_row_hidden(0, 3, true).unwrap();
        wb.model.set_row_hidden(0, 4, true).unwrap();
        // 中身の無い非表示の行は出さない
        wb.model.set_row_hidden(0, 9, true).unwrap();
        wb.model.set_column_hidden(0, 28, true).unwrap();
        wb.model.workbook.worksheets[0].comments.push(Comment {
            text: "t".into(),
            author_name: "a".into(),
            author_id: None,
            cell_ref: "B3".into(),
        });
        wb.model.add_sheet("ura").unwrap();
        wb.model.workbook.worksheets[1].state = SheetState::Hidden;

        let found = wb.preflight();
        let got: Vec<_> = found
            .iter()
            .map(|f| (f.sheet, f.cell, f.message.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                (0, Some((0, 0)), "Sheet1: A1 がエラーです（#DIV/0!）"),
                (0, Some((2, 1)), "Sheet1: 中身のある 3〜4行目が非表示です"),
                (0, Some((0, 27)), "Sheet1: 中身のある AB列が非表示です"),
                (0, Some((2, 1)), "Sheet1: B3 にコメントがあります"),
                (1, None, "非表示のシートがあります: ura"),
            ]
        );
    }
}

//! .xls（BIFF8）の読み込み（office_oxide）。値だけを IronCalc に取り込み、足りない分は警告に残す。
//! .xls は元の形式では保存しない（.xlsx で別名保存）。

use crate::{OpenError, SmlLimits, Workbook};
use ironcalc::base::Model;
use office_oxide::cfb::CfbReader;
use office_oxide::xls::{CellValue, Sheet, XlsDocument};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// .xls のバイト列を開く。取り込めなかった要素は `Workbook::warnings()` に出る。
pub fn open_xls_bytes(bytes: &[u8]) -> Result<Workbook, OpenError> {
    let r = catch_unwind(AssertUnwindSafe(|| import(bytes)));
    r.unwrap_or(Err(OpenError::Panicked))
}

fn import(bytes: &[u8]) -> Result<Workbook, OpenError> {
    // 読めない OLE2 はここでは判定せず、下の .xls の読み込みの失敗にする
    if let Ok(cfb) = CfbReader::new(Cursor::new(bytes))
        && cfb.has_stream("EncryptionInfo")
        && cfb.has_stream("EncryptedPackage")
    {
        return Err(OpenError::Encrypted);
    }
    let doc =
        XlsDocument::from_reader(Cursor::new(bytes)).map_err(|e| OpenError::Xls(e.to_string()))?;
    // 壊れ・途中切れは読めた分だけ開き、その旨を先頭に出す（.xls は別名保存なので元は壊れない）。
    let mut warnings: Vec<String> = doc.warnings().to_vec();
    warnings.extend(doc.notices().iter().cloned());
    let has_images = !doc.images().is_empty();
    build(
        &doc.sheets,
        warnings,
        has_images,
        doc.has_macros(),
        &SmlLimits::default(),
    )
}

/// 読めたシートを IronCalc に入れる（上限はテストで小さくできる）。
fn build(
    sheets: &[Sheet],
    mut warnings: Vec<String>,
    has_images: bool,
    has_macros: bool,
    limits: &SmlLimits,
) -> Result<Workbook, OpenError> {
    let mut cells = 0u64;
    for s in sheets {
        if s.rows.len() as u64 > limits.max_rows {
            return Err(OpenError::TooManyRows);
        }
        for row in &s.rows {
            if row.len() as u64 > limits.max_cols {
                return Err(OpenError::TooManyCols);
            }
            cells += row.iter().filter(|c| **c != CellValue::Empty).count() as u64;
        }
    }
    if cells > limits.max_cells {
        return Err(OpenError::TooManyCells);
    }
    let mut model = Model::new_empty("book", "en", "UTC", "en").map_err(OpenError::Xls)?;
    let (mut merged, mut cond, mut valid, mut links, mut notes, mut errs) = (0, 0, 0, 0, 0, 0);
    for (i, s) in sheets.iter().enumerate() {
        let i = i as u32;
        if i > 0 {
            model.add_sheet(&s.name).map_err(OpenError::Xls)?;
        } else {
            model
                .rename_sheet_by_index(0, &s.name)
                .map_err(OpenError::Xls)?;
        }
        merged += s.merged_cells.len();
        cond += s.conditional_formats.len();
        valid += s.data_validations.len();
        links += s.hyperlinks.len();
        notes += s.comments.len();
        for (r, row) in s.rows.iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                let (r, c) = (r as i32 + 1, c as i32 + 1);
                let done = match v {
                    CellValue::Empty => Ok(()),
                    CellValue::Number(n) => model.update_cell_with_number(i, r, c, *n),
                    CellValue::Bool(b) => model.update_cell_with_bool(i, r, c, *b),
                    // 文字は quote 付きで入るので "=1" も式にならない。
                    CellValue::String(t) => model.update_cell_with_text(i, r, c, t),
                    CellValue::Error(_) => {
                        errs += 1;
                        model.update_cell_with_text(i, r, c, &v.as_text())
                    }
                };
                done.map_err(OpenError::Xls)?;
            }
        }
    }
    let mut note = |n: usize, text: &str| {
        if n > 0 {
            warnings.push(format!("{n} 件の{text}"));
        }
    };
    note(merged, "セルの結合は取り込めませんでした");
    note(cond, "条件付き書式は取り込めませんでした");
    note(valid, "入力規則は取り込めませんでした");
    note(links, "ハイパーリンクは取り込めませんでした");
    note(notes, "コメントは取り込めませんでした");
    note(errs, "エラー値は文字として取り込みました");
    if has_images {
        warnings.push("画像は取り込めませんでした".into());
    }
    if has_macros {
        warnings.push("マクロは取り込まず、実行もしません".into());
    }
    warnings.push("数式は計算結果の値だけを取り込みました".into());
    warnings.push("文字・数値の書式（日付・色・罫線・幅など）は取り込めませんでした".into());
    warnings.push("保存は .xlsx で別名保存になります".into());
    Ok(Workbook {
        save_target: Default::default(),
        precision: Default::default(),
        past_names: Default::default(),
        model,
        dirty: BTreeSet::new(),
        frozen: BTreeMap::new(),
        prints: Vec::new(),
        history: Default::default(),
        charts: Vec::new(),
        pivots: Vec::new(),
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use office_oxide::ir::{ConditionalFormat, DataValidation};
    use office_oxide::xls::{XlsComment, XlsHyperlink};

    fn lim(rows: u64, cols: u64, cells: u64) -> SmlLimits {
        SmlLimits {
            max_rows: rows,
            max_cols: cols,
            max_cells: cells,
            ..SmlLimits::default()
        }
    }

    fn sheet(name: &str, rows: Vec<Vec<CellValue>>) -> Sheet {
        Sheet {
            name: name.into(),
            rows,
            ..Sheet::default()
        }
    }

    fn n(v: f64) -> CellValue {
        CellValue::Number(v)
    }

    fn run(sheets: &[Sheet], l: &SmlLimits) -> Result<Workbook, OpenError> {
        build(sheets, Vec::new(), false, false, l)
    }

    #[test]
    fn row_limit_exact_and_one_over() {
        let s = [sheet("A", vec![vec![n(1.0)], vec![n(2.0)]])];
        assert!(run(&s, &lim(2, 9, 9)).is_ok());
        assert!(matches!(
            run(&s, &lim(1, 9, 9)),
            Err(OpenError::TooManyRows)
        ));
    }

    #[test]
    fn col_limit_exact_and_one_over() {
        let s = [sheet("A", vec![vec![n(1.0), n(2.0)]])];
        assert!(run(&s, &lim(9, 2, 9)).is_ok());
        assert!(matches!(
            run(&s, &lim(9, 1, 9)),
            Err(OpenError::TooManyCols)
        ));
    }

    #[test]
    fn cell_limit_counts_non_empty_cells_across_sheets() {
        let s = [
            sheet("A", vec![vec![n(1.0), CellValue::Empty, n(2.0)]]),
            sheet("B", vec![vec![n(3.0)]]),
        ];
        assert!(run(&s, &lim(9, 9, 3)).is_ok());
        assert!(matches!(
            run(&s, &lim(9, 9, 2)),
            Err(OpenError::TooManyCells)
        ));
    }

    #[test]
    fn values_and_unsupported_counts_go_to_warnings() {
        let mut a = sheet(
            "A",
            vec![vec![n(1.5), CellValue::Bool(true), CellValue::Error(7)]],
        );
        let mut b = sheet(
            "B",
            vec![vec![CellValue::Empty, CellValue::String("x".into())]],
        );
        a.merged_cells = vec![(0, 0, 0, 1); 2];
        b.merged_cells = vec![(0, 0, 0, 1); 3];
        a.conditional_formats = vec![ConditionalFormat::default(); 1];
        b.conditional_formats = vec![ConditionalFormat::default(); 3];
        a.data_validations = vec![DataValidation::default(); 2];
        b.data_validations = vec![DataValidation::default(); 1];
        let link = XlsHyperlink {
            row_first: 0,
            row_last: 0,
            col_first: 0,
            col_last: 0,
            target: String::new(),
        };
        a.hyperlinks = vec![link.clone(); 3];
        b.hyperlinks = vec![link; 3];
        let note = XlsComment {
            row: 0,
            col: 0,
            author: None,
            text: String::new(),
        };
        a.comments = vec![note.clone(); 2];
        b.comments = vec![note; 5];
        let wb = build(
            &[a, b],
            vec!["壊れ".into()],
            true,
            true,
            &SmlLimits::default(),
        )
        .unwrap();
        assert_eq!(wb.sheet_names(), vec!["A".to_string(), "B".to_string()]);
        assert_eq!(wb.value(0, 1, 1), crate::Value::Number(1.5));
        assert_eq!(wb.value(0, 1, 2), crate::Value::Bool(true));
        assert_eq!(wb.value(0, 1, 3), crate::Value::Text("#DIV/0!".into()));
        assert_eq!(wb.value(1, 1, 2), crate::Value::Text("x".into()));
        assert_eq!(
            wb.warnings(),
            [
                "壊れ",
                "5 件のセルの結合は取り込めませんでした",
                "4 件の条件付き書式は取り込めませんでした",
                "3 件の入力規則は取り込めませんでした",
                "6 件のハイパーリンクは取り込めませんでした",
                "7 件のコメントは取り込めませんでした",
                "1 件のエラー値は文字として取り込みました",
                "画像は取り込めませんでした",
                "マクロは取り込まず、実行もしません",
                "数式は計算結果の値だけを取り込みました",
                "文字・数値の書式（日付・色・罫線・幅など）は取り込めませんでした",
                "保存は .xlsx で別名保存になります",
            ]
        );
    }

    #[test]
    fn mini_xls_warnings_are_only_the_fixed_ones() {
        let p = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/mini.xls");
        let wb = open_xls_bytes(&std::fs::read(p).unwrap()).unwrap();
        assert_eq!(
            wb.warnings(),
            [
                "数式は計算結果の値だけを取り込みました",
                "文字・数値の書式（日付・色・罫線・幅など）は取り込めませんでした",
                "保存は .xlsx で別名保存になります",
            ]
        );
    }
}

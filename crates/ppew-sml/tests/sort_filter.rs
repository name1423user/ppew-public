//! SH-M3-8a（PLAN sheets M3-T06、AC-015）: 範囲の並べ替えとオートフィルター。
use ppew_sml::*;

fn read(name: &str) -> Vec<u8> {
    let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(p).unwrap()
}

/// calc_basic.xlsx（シート0の使用範囲は A1:E9）。並べ替え・フィルターは 20 行目から下で試す。
fn book() -> (Vec<u8>, Workbook) {
    let b = read("calc_basic.xlsx");
    let wb = open_xlsx_bytes(&b).unwrap();
    (b, wb)
}

fn set(wb: &mut Workbook, r: i32, c: i32, t: &str) {
    wb.set_input(0, r, c, t).unwrap();
}

/// 列 `c` の行 `r0..=r1` の入力。
fn col(wb: &Workbook, c: i32, r0: i32, r1: i32) -> Vec<String> {
    (r0..=r1).map(|r| wb.cell_input(0, r, c)).collect()
}

fn sort(range: CellRange, keys: &[(i32, bool)], header: bool) -> Edit {
    Edit::Sort {
        sheet: 0,
        range,
        keys: keys
            .iter()
            .map(|&(col, descending)| SortKey { col, descending })
            .collect(),
        header,
    }
}

/// 非表示の行（1 始まり。`row_heights` が 0 の行）。
fn hidden(wb: &Workbook) -> Vec<i32> {
    wb.row_heights(0)
        .into_iter()
        .filter(|x| x.1 == 0.0)
        .map(|x| x.0 as i32 + 1)
        .collect()
}

/// A20:B28 に型の混ざった値と、元の順の印（B）。
fn mixed(wb: &mut Workbook) {
    let vals = ["b", "TRUE", "", "10", "=1/0", "A", "FALSE", "-2", "a"];
    for (i, v) in vals.iter().enumerate() {
        set(wb, 20 + i as i32, 1, v);
        set(wb, 20 + i as i32, 2, &format!("k{i}"));
    }
}

#[test]
fn sort_filter_ascending_type_order_blank_last_and_stable() {
    let (_, mut wb) = book();
    mixed(&mut wb);
    wb.apply(sort((20, 1, 28, 2), &[(1, false)], false))
        .unwrap();
    // 数値 < 文字（大文字小文字を区別せず、同じなら元の順）< 真偽値 < エラー < 空
    assert_eq!(
        col(&wb, 1, 20, 28),
        ["-2", "10", "A", "a", "b", "FALSE", "TRUE", "=1/0", ""]
    );
    assert_eq!(
        col(&wb, 2, 20, 28),
        ["k7", "k3", "k5", "k8", "k0", "k6", "k1", "k4", "k2"]
    );
}

#[test]
fn sort_filter_descending_keeps_blank_last() {
    let (_, mut wb) = book();
    mixed(&mut wb);
    wb.apply(sort((20, 1, 28, 2), &[(1, true)], false)).unwrap();
    assert_eq!(
        col(&wb, 1, 20, 28),
        ["=1/0", "TRUE", "FALSE", "b", "A", "a", "10", "-2", ""]
    );
    assert_eq!(
        col(&wb, 2, 20, 28),
        ["k4", "k1", "k6", "k0", "k5", "k8", "k3", "k7", "k2"]
    );
}

#[test]
fn sort_filter_multiple_keys_and_header() {
    let (_, mut wb) = book();
    let rows = [
        ["名前", "組", "点"],
        ["c", "2", "50"],
        ["a", "1", "70"],
        ["d", "2", "90"],
        ["b", "1", "70"],
        ["e", "1", "80"],
    ];
    for (i, r) in rows.iter().enumerate() {
        for (j, v) in r.iter().enumerate() {
            set(&mut wb, 20 + i as i32, 1 + j as i32, v);
        }
    }
    // 組の昇順、同じ組は点の降順、同じ点は元の順。見出しは動かない
    wb.apply(sort((20, 1, 25, 3), &[(2, false), (3, true)], true))
        .unwrap();
    assert_eq!(col(&wb, 1, 20, 25), ["名前", "e", "a", "b", "d", "c"]);
    assert_eq!(col(&wb, 3, 20, 25), ["点", "80", "70", "70", "90", "50"]);
    // 見出しなしなら1行目も並べ替える（文字の「名前」は数値の後）
    wb.apply(sort((20, 3, 25, 3), &[(3, false)], false))
        .unwrap();
    assert_eq!(col(&wb, 3, 20, 25), ["50", "70", "70", "80", "90", "点"]);
    // 範囲の外の列（A・B）は動かない
    assert_eq!(col(&wb, 1, 20, 25), ["名前", "e", "a", "b", "d", "c"]);
}

#[test]
fn sort_filter_formulas_move_with_rows_and_shift_relative_refs() {
    let (_, mut wb) = book();
    for (i, v) in ["3", "1", "2"].iter().enumerate() {
        let r = 20 + i as i32;
        set(&mut wb, r, 1, v);
        set(&mut wb, r, 2, &format!("=A{r}*10+$A$1"));
    }
    // 他の行を指す相対参照（Excel と同じく行の移動量だけずれる）
    set(&mut wb, 20, 3, "=A21");
    wb.apply(sort((20, 1, 22, 3), &[(1, false)], false))
        .unwrap();
    assert_eq!(col(&wb, 1, 20, 22), ["1", "2", "3"]);
    assert_eq!(
        col(&wb, 2, 20, 22),
        ["=A20*10+$A$1", "=A21*10+$A$1", "=A22*10+$A$1"]
    );
    assert_eq!(col(&wb, 3, 20, 22), ["", "", "=A23"]);
    assert_eq!(wb.value(0, 20, 2), Value::Number(20.0));
    assert_eq!(wb.value(0, 22, 2), Value::Number(40.0));
}

#[test]
fn sort_filter_undo_is_one_step_and_redo() {
    let (orig, mut wb) = book();
    let untouched = save_xlsx_preserving(&orig, &open_xlsx_bytes(&orig).unwrap()).unwrap();
    // シート0の A5:B7（1 one, 2 two, 3 three）を降順に
    wb.apply(sort((5, 1, 7, 2), &[(1, true)], false)).unwrap();
    assert_eq!(col(&wb, 1, 5, 7), ["3", "2", "1"]);
    assert_eq!(col(&wb, 2, 5, 7), ["three", "two", "one"]);
    // VLOOKUP(2,A5:B7,...) は並べ替えた後も two
    assert_eq!(wb.value(0, 8, 1), Value::Text("two".into()));
    // 書式は同じなのでセルの変更として保存できる
    let saved = save_xlsx_preserving(&orig, &wb).unwrap();
    let back = open_xlsx_bytes(&saved).unwrap();
    assert_eq!(col(&back, 2, 5, 7), ["three", "two", "one"]);
    wb.undo().unwrap();
    assert!(!wb.can_undo());
    assert_eq!(col(&wb, 1, 5, 7), ["1", "2", "3"]);
    assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), untouched);
    wb.redo().unwrap();
    assert_eq!(col(&wb, 2, 5, 7), ["three", "two", "one"]);
}

#[test]
fn sort_filter_format_moves_with_row() {
    let (orig, mut wb) = book();
    wb.apply(Edit::SetFormat {
        sheet: 0,
        range: (5, 1, 5, 1),
        change: FormatChange {
            bold: Some(true),
            ..Default::default()
        },
    })
    .unwrap();
    wb.apply(sort((5, 1, 7, 2), &[(1, true)], false)).unwrap();
    assert!(wb.cell_style(0, 6, 0).bold, "1 は 7 行目へ動き、太字も一緒");
    assert!(!wb.cell_style(0, 4, 0).bold);
    // 書式も一緒に保存される（SH-M5-1d）
    let back = open_xlsx_bytes(&save_xlsx_preserving(&orig, &wb).unwrap()).unwrap();
    assert!(back.cell_style(0, 6, 0).bold);
    assert!(!back.cell_style(0, 4, 0).bold);
    assert_eq!(col(&back, 1, 5, 7), ["3", "2", "1"]);
}

#[test]
fn sort_filter_refuses_merge_array_and_bad_keys() {
    let (_, mut wb) = book();
    mixed(&mut wb);
    wb.apply(Edit::Merge {
        sheet: 0,
        range: (25, 3, 26, 3),
    })
    .unwrap();
    let e = wb
        .apply(sort((20, 1, 28, 3), &[(1, false)], false))
        .unwrap_err();
    assert_eq!(e, "結合したセルを含む範囲は並べ替えできません");
    assert_eq!(col(&wb, 1, 20, 21), ["b", "TRUE"]);
    // 結合に掛からない列だけなら通る
    assert!(wb.apply(sort((20, 1, 28, 2), &[(1, false)], false)).is_ok());
    for keys in [vec![], vec![(3, false)]] {
        assert!(wb.apply(sort((20, 1, 28, 2), &keys, false)).is_err());
    }
    let many: Vec<(i32, bool)> = (0..SORT_MAX_KEYS).map(|_| (1, false)).collect();
    assert!(wb.apply(sort((20, 1, 28, 2), &many, false)).is_ok());
    let over: Vec<(i32, bool)> = (0..=SORT_MAX_KEYS).map(|_| (1, false)).collect();
    assert!(wb.apply(sort((20, 1, 28, 2), &over, false)).is_err());
    // 動的配列（こぼれ）を含む範囲
    set(&mut wb, 30, 1, "=SEQUENCE(2)");
    let e = wb
        .apply(sort((30, 1, 31, 1), &[(1, true)], false))
        .unwrap_err();
    assert_eq!(e, "配列数式を含む範囲は並べ替えできません");
}

#[test]
fn sort_filter_hidden_rows_stay() {
    let (_, mut wb) = book();
    for (i, v) in ["4", "3", "2", "1"].iter().enumerate() {
        set(&mut wb, 20 + i as i32, 1, v);
    }
    wb.apply(Edit::HideRows {
        sheet: 0,
        first: 21,
        last: 21,
        hidden: true,
    })
    .unwrap();
    wb.apply(sort((20, 1, 23, 1), &[(1, false)], false))
        .unwrap();
    assert_eq!(col(&wb, 1, 20, 23), ["1", "3", "2", "4"]);
}

/// A20:C26 の表（見出し＋6行）にフィルターを掛ける。
fn table(wb: &mut Workbook) {
    let rows = [
        ["品名", "数", "メモ"],
        ["りんご", "5", "Apple pie"],
        ["みかん", "12", ""],
        ["りんご", "8", "apple"],
        ["", "3", "BANANA"],
        ["ぶどう", "x", "grape"],
        ["Melon", "20", "melon"],
    ];
    for (i, r) in rows.iter().enumerate() {
        for (j, v) in r.iter().enumerate() {
            if !v.is_empty() {
                set(wb, 20 + i as i32, 1 + j as i32, v);
            }
        }
    }
    wb.apply(Edit::SetAutoFilter {
        sheet: 0,
        range: (20, 1, 26, 3),
    })
    .unwrap();
}

fn cond(wb: &mut Workbook, col: i32, c: Option<FilterCond>) {
    wb.apply(Edit::SetFilterColumn {
        sheet: 0,
        col,
        cond: c,
    })
    .unwrap();
}

#[test]
fn sort_filter_values_selection_and_list() {
    let (_, mut wb) = book();
    table(&mut wb);
    assert_eq!(hidden(&wb), Vec::<i32>::new());
    assert_eq!(
        wb.filter_values(0, 1),
        (
            vec![
                "Melon".to_string(),
                "ぶどう".into(),
                "みかん".into(),
                "りんご".into()
            ],
            true
        )
    );
    // 数値 < 文字の順、重複なし
    assert_eq!(wb.filter_values(0, 2).0, ["3", "5", "8", "12", "20", "x"]);
    cond(
        &mut wb,
        1,
        Some(FilterCond::Values {
            values: vec!["りんご".into(), "melon".into()],
            blanks: false,
        }),
    );
    assert_eq!(hidden(&wb), [22, 24, 25]);
    // 他の列の一覧は、この列の条件で隠れた行を数えない
    assert_eq!(wb.filter_values(0, 2).0, ["5", "8", "20"]);
    // この列の一覧は全部
    assert_eq!(wb.filter_values(0, 1).0.len(), 4);
    cond(
        &mut wb,
        1,
        Some(FilterCond::Values {
            values: vec![],
            blanks: true,
        }),
    );
    assert_eq!(hidden(&wb), [21, 22, 23, 25, 26]);
    // 範囲の外の列・フィルターの無いシート
    assert_eq!(wb.filter_values(0, 4), (Vec::new(), false));
    assert!(
        wb.apply(Edit::SetFilterColumn {
            sheet: 0,
            col: 4,
            cond: None
        })
        .is_err()
    );
}

#[test]
fn sort_filter_number_conditions() {
    let n = |f| Some(FilterCond::Number(f));
    let cases = [
        (NumberFilter::Eq(8.0), vec![21, 22, 24, 25, 26]),
        (NumberFilter::Ne(8.0), vec![23]),
        (NumberFilter::Gt(8.0), vec![21, 23, 24, 25]),
        (NumberFilter::Ge(8.0), vec![21, 24, 25]),
        (NumberFilter::Lt(8.0), vec![22, 23, 25, 26]),
        (NumberFilter::Le(8.0), vec![22, 25, 26]),
        (NumberFilter::Between(12.0, 5.0), vec![24, 25, 26]),
    ];
    for (f, want) in cases {
        let (_, mut wb) = book();
        table(&mut wb);
        cond(&mut wb, 2, n(f));
        assert_eq!(hidden(&wb), want, "{f:?}");
    }
    let (_, mut wb) = book();
    table(&mut wb);
    let e = wb
        .apply(Edit::SetFilterColumn {
            sheet: 0,
            col: 2,
            cond: n(NumberFilter::Gt(f64::NAN)),
        })
        .unwrap_err();
    assert_eq!(e, "数値の条件に数値を入れてください");
}

#[test]
fn sort_filter_text_conditions_and_not() {
    let t = |filter, not| Some(FilterCond::Text { filter, not });
    let s = |x: &str| x.to_string();
    let cases = [
        (
            TextFilter::Equals(s("APPLE")),
            false,
            vec![21, 22, 24, 25, 26],
        ),
        (TextFilter::Equals(s("apple")), true, vec![23]),
        (TextFilter::Contains(s("PL")), false, vec![22, 24, 25, 26]),
        (TextFilter::Contains(s("pl")), true, vec![21, 23]),
        (TextFilter::BeginsWith(s("ap")), false, vec![22, 24, 25, 26]),
        (TextFilter::EndsWith(s("E")), false, vec![22, 24, 26]),
        (TextFilter::EndsWith(s("e")), true, vec![21, 23, 25]),
    ];
    for (f, not, want) in cases {
        let (_, mut wb) = book();
        table(&mut wb);
        cond(&mut wb, 3, t(f.clone(), not));
        assert_eq!(hidden(&wb), want, "{f:?} {not}");
    }
}

#[test]
fn sort_filter_columns_combine_and_clear_keeps_manual_hidden() {
    let (_, mut wb) = book();
    table(&mut wb);
    wb.apply(Edit::HideRows {
        sheet: 0,
        first: 26,
        last: 26,
        hidden: true,
    })
    .unwrap();
    cond(
        &mut wb,
        1,
        Some(FilterCond::Values {
            values: vec!["りんご".into(), "みかん".into()],
            blanks: false,
        }),
    );
    cond(&mut wb, 2, Some(FilterCond::Number(NumberFilter::Lt(10.0))));
    assert_eq!(hidden(&wb), [22, 24, 25, 26]);
    // フィルターで隠した行に手で隠した行は入らない
    let f = wb.auto_filter(0).unwrap();
    assert_eq!(f.hidden.iter().copied().collect::<Vec<_>>(), [22, 24, 25]);
    assert_eq!(f.range, (20, 1, 26, 3));
    // 列の条件を外すと決め直す
    cond(&mut wb, 1, None);
    assert_eq!(hidden(&wb), [22, 25, 26]);
    // 1歩ずつ元に戻せる
    wb.undo().unwrap();
    assert_eq!(hidden(&wb), [22, 24, 25, 26]);
    wb.redo().unwrap();
    wb.apply(Edit::ClearAutoFilter { sheet: 0 }).unwrap();
    assert!(wb.auto_filter(0).is_none());
    assert_eq!(hidden(&wb), [26]);
    wb.undo().unwrap();
    assert_eq!(hidden(&wb), [22, 25, 26]);
    // 範囲を設定し直すと条件は消える（1シートに1つ）
    wb.apply(Edit::SetAutoFilter {
        sheet: 0,
        range: (20, 1, 23, 2),
    })
    .unwrap();
    assert_eq!(hidden(&wb), [26]);
    assert!(wb.auto_filter(0).unwrap().columns.is_empty());
}

#[test]
fn sort_filter_sort_skips_filtered_rows() {
    let (_, mut wb) = book();
    table(&mut wb);
    cond(&mut wb, 2, Some(FilterCond::Number(NumberFilter::Gt(4.0))));
    assert_eq!(hidden(&wb), [24, 25]);
    wb.apply(sort((20, 1, 26, 3), &[(2, true)], true)).unwrap();
    assert_eq!(col(&wb, 2, 21, 26), ["20", "12", "8", "3", "x", "5"]);
}

fn sheet1(b: &[u8]) -> String {
    use std::io::{Cursor, Read};
    let mut z = zip::ZipArchive::new(Cursor::new(b.to_vec())).unwrap();
    let mut s = String::new();
    z.by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut s)
        .unwrap();
    s
}

#[test]
fn sort_filter_save_writes_auto_filter_and_hidden_rows() {
    let (orig, mut wb) = book();
    let untouched = save_xlsx_preserving(&orig, &open_xlsx_bytes(&orig).unwrap()).unwrap();
    table(&mut wb);
    cond(&mut wb, 2, Some(FilterCond::Number(NumberFilter::Gt(10.0))));
    cond(
        &mut wb,
        3,
        Some(FilterCond::Text {
            filter: TextFilter::Contains("e".into()),
            not: false,
        }),
    );
    assert_eq!(hidden(&wb), [21, 22, 23, 24, 25]);
    // 手で隠した行（フィルターの外）は手の非表示のまま
    wb.apply(Edit::HideRows {
        sheet: 0,
        first: 30,
        last: 30,
        hidden: true,
    })
    .unwrap();
    wb.apply(Edit::Merge {
        sheet: 0,
        range: (40, 1, 40, 2),
    })
    .unwrap();
    let out = save_xlsx_preserving(&orig, &wb).unwrap();
    let xml = sheet1(&out);
    assert!(xml.contains(r#"<autoFilter ref="A20:C26"><filterColumn colId="1"><customFilters><customFilter operator="greaterThan" val="10"/></customFilters></filterColumn><filterColumn colId="2"><customFilters><customFilter operator="equal" val="*e*"/></customFilters></filterColumn></autoFilter>"#), "{xml}");
    // CT_Worksheet の順: sheetData の後・mergeCells の前
    assert!(xml.contains("</sheetData><autoFilter "), "{xml}");
    assert!(xml.contains("</autoFilter><mergeCells "), "{xml}");
    let back = open_xlsx_bytes(&out).unwrap();
    let f = back.auto_filter(0).unwrap();
    assert_eq!(f.range, (20, 1, 26, 3));
    assert_eq!(f.columns, wb.auto_filter(0).unwrap().columns);
    assert_eq!(f.hidden, [21, 22, 23, 24, 25].into_iter().collect());
    assert_eq!(hidden(&back), [21, 22, 23, 24, 25, 30]);
    // 解除して保存すると要素も行の非表示も消える（手の非表示は残る）
    wb.apply(Edit::ClearAutoFilter { sheet: 0 }).unwrap();
    let out = save_xlsx_preserving(&orig, &wb).unwrap();
    assert!(!sheet1(&out).contains("autoFilter"));
    let back = open_xlsx_bytes(&out).unwrap();
    assert!(back.auto_filter(0).is_none());
    assert_eq!(hidden(&back), [30]);
    // 全部元に戻すと元と同じバイト
    while wb.can_undo() {
        wb.undo().unwrap();
    }
    assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), untouched);
}

#[test]
fn sort_filter_follows_row_insert_and_delete() {
    let (_, mut wb) = book();
    table(&mut wb);
    cond(&mut wb, 2, Some(FilterCond::Number(NumberFilter::Gt(10.0))));
    assert_eq!(hidden(&wb), [21, 23, 24, 25]);
    wb.apply(Edit::InsertRows {
        sheet: 0,
        at: 1,
        count: 2,
    })
    .unwrap();
    let f = wb.auto_filter(0).unwrap();
    assert_eq!(f.range, (22, 1, 28, 3));
    assert_eq!(hidden(&wb), [23, 25, 26, 27]);
    wb.apply(Edit::DeleteColumns {
        sheet: 0,
        at: 1,
        count: 1,
    })
    .unwrap();
    let f = wb.auto_filter(0).unwrap();
    assert_eq!(f.range, (22, 1, 28, 2));
    assert!(f.columns.contains_key(&1));
    wb.undo().unwrap();
    wb.undo().unwrap();
    assert_eq!(wb.auto_filter(0).unwrap().range, (20, 1, 26, 3));
    assert_eq!(hidden(&wb), [21, 23, 24, 25]);
}

/// calc_basic.xlsx のシートに `<autoFilter>` と、フィルターで隠れた行を足したもの。
fn filtered_book() -> Vec<u8> {
    use std::io::{Cursor, Read, Write};
    let mut zin = zip::ZipArchive::new(Cursor::new(read("calc_basic.xlsx"))).unwrap();
    let mut zout = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zin.len() {
        let mut f = zin.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut data = Vec::new();
        f.read_to_end(&mut data).unwrap();
        if name == "xl/worksheets/sheet1.xml" {
            let s = String::from_utf8(data)
                .unwrap()
                .replace("<row r=\"6\">", "<row r=\"6\" hidden=\"1\">")
                .replace(
                    "<c r=\"B1\"><v>3</v></c>",
                    "<c r=\"B1\"><v>3</v></c><c r=\"C1\"><f>SUBTOTAL(109,A5:A7)</f><v>4</v></c>",
                )
                .replace(
                    "</sheetData>",
                    "</sheetData><autoFilter ref=\"A4:B7\"><filterColumn colId=\"0\"><customFilters><customFilter operator=\"notEqual\" val=\"2\"/></customFilters></filterColumn><filterColumn colId=\"1\"><colorFilter dxfId=\"0\"/></filterColumn></autoFilter>",
                );
            data = s.into_bytes();
        }
        zout.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zout.write_all(&data).unwrap();
    }
    zout.finish().unwrap().into_inner()
}

#[test]
fn sort_filter_reads_auto_filter_from_file_and_saves_unchanged() {
    let orig = filtered_book();
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    let f = wb.auto_filter(0).unwrap();
    assert_eq!(f.range, (4, 1, 7, 2));
    // 読めない色の条件は無視
    assert_eq!(
        f.columns.iter().collect::<Vec<_>>(),
        [(&1, &FilterCond::Number(NumberFilter::Ne(2.0)))]
    );
    assert_eq!(hidden(&wb), [6]);
    // 触らなければ元のまま保存できる
    let saved = save_xlsx_preserving(&orig, &wb).unwrap();
    assert_eq!(
        saved,
        save_xlsx_preserving(&orig, &open_xlsx_bytes(&orig).unwrap()).unwrap()
    );
    let sheet = |b: &[u8]| {
        use std::io::{Cursor, Read};
        let mut z = zip::ZipArchive::new(Cursor::new(b.to_vec())).unwrap();
        let mut s = String::new();
        z.by_name("xl/worksheets/sheet1.xml")
            .unwrap()
            .read_to_string(&mut s)
            .unwrap();
        s
    };
    assert_eq!(sheet(&saved), sheet(&orig));
    // 開いただけでは隠れた行の計算は変わらない（SUBTOTAL(109) は隠れた 6 行目の 2 を除く）
    wb.recalculate().unwrap();
    assert_eq!(wb.value(0, 1, 3), Value::Number(4.0));
    // 解除すると表示に戻る（保存は断る）
    wb.apply(Edit::ClearAutoFilter { sheet: 0 }).unwrap();
    assert_eq!(hidden(&wb), Vec::<i32>::new());
    assert_eq!(wb.value(0, 1, 3), Value::Number(6.0));
    wb.undo().unwrap();
    assert_eq!(hidden(&wb), [6]);
    assert_eq!(wb.value(0, 1, 3), Value::Number(4.0));
    assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), saved);
    // 同じ条件を当て直しても変わらない（履歴に積まない）
    wb.apply(Edit::SetFilterColumn {
        sheet: 0,
        col: 1,
        cond: Some(FilterCond::Number(NumberFilter::Ne(2.0))),
    })
    .unwrap();
    assert!(!wb.can_undo());
    // 別の条件にすると、ファイルで隠れていた行も決め直す
    cond(&mut wb, 1, Some(FilterCond::Number(NumberFilter::Eq(2.0))));
    assert_eq!(hidden(&wb), [5, 7]);
    // 読めない条件（色）のある元のフィルターを変えたままでは保存しない
    match save_xlsx_preserving(&orig, &wb) {
        Err(SaveError::Unsupported(m)) => assert!(m.contains("読めない条件"), "{m}"),
        other => panic!("{other:?}"),
    }
    // 解除は要素ごと外して保存できる
    wb.apply(Edit::ClearAutoFilter { sheet: 0 }).unwrap();
    assert_eq!(hidden(&wb), Vec::<i32>::new());
    let out = save_xlsx_preserving(&orig, &wb).unwrap();
    assert!(!sheet(&out).contains("autoFilter"));
    assert!(!sheet(&out).contains("hidden"));
    let back = open_xlsx_bytes(&out).unwrap();
    assert!(back.auto_filter(0).is_none());
    assert_eq!(back.value(0, 1, 3), Value::Number(6.0));
}

#[test]
fn sort_filter_sort_size_limit_exact_and_one_over() {
    let (_, mut wb) = book();
    set(&mut wb, 1_048_576, 2, "1");
    set(&mut wb, 1_048_575, 1, "0");
    // 1列 × 1,048,576 行はちょうど上限（空ばかりで動く行は少ない）
    wb.apply(sort((1, 1, 1_048_576, 1), &[(1, false)], false))
        .unwrap();
    assert_eq!(wb.cell_input(0, 1, 1), "0");
    let e = wb
        .apply(sort((1, 1, 1_048_576, 2), &[(1, false)], false))
        .unwrap_err();
    assert_eq!(e, "並べ替える範囲が広すぎます");
}

/// calc_basic.xlsx のシート1の `</sheetData>` の後に `tail` を足したもの。
fn book_with(tail: &str) -> Vec<u8> {
    use std::io::{Cursor, Read, Write};
    let mut zin = zip::ZipArchive::new(Cursor::new(read("calc_basic.xlsx"))).unwrap();
    let mut zout = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zin.len() {
        let mut f = zin.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut data = Vec::new();
        f.read_to_end(&mut data).unwrap();
        if name == "xl/worksheets/sheet1.xml" {
            data = String::from_utf8(data)
                .unwrap()
                .replace("</sheetData>", &format!("</sheetData>{tail}"))
                .into_bytes();
        }
        zout.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zout.write_all(&data).unwrap();
    }
    zout.finish().unwrap().into_inner()
}

const SORT_STATE: &str = r#"<sortState ref="A5:B7"><sortCondition ref="A5:A7"/></sortState>"#;
const EXT: &str = r#"<extLst><ext uri="{X}"><y/></ext></extLst>"#;

#[test]
fn sort_filter_save_rewrites_readable_filter_keeps_sort_state_and_ext() {
    let orig = book_with(&format!(
        r#"<autoFilter ref="A4:B7"><filterColumn colId="0"><filters><filter val="1"/></filters></filterColumn>{SORT_STATE}{EXT}</autoFilter>"#
    ));
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    // 同じ範囲で条件を足す: sortState と extLst はそのまま
    cond(
        &mut wb,
        2,
        Some(FilterCond::Values {
            values: vec!["one".into()],
            blanks: true,
        }),
    );
    let out = save_xlsx_preserving(&orig, &wb).unwrap();
    let want = format!(
        r#"<autoFilter ref="A4:B7"><filterColumn colId="0"><filters><filter val="1"/></filters></filterColumn><filterColumn colId="1"><filters blank="1"><filter val="one"/></filters></filterColumn>{SORT_STATE}{EXT}</autoFilter>"#
    );
    assert!(sheet1(&out).contains(&want), "{}", sheet1(&out));
    let back = open_xlsx_bytes(&out).unwrap();
    assert_eq!(
        back.auto_filter(0).unwrap().columns,
        wb.auto_filter(0).unwrap().columns
    );
    assert_eq!(hidden(&back), hidden(&wb));
    assert_eq!(hidden(&back), [6, 7]);
    // 範囲を変える: 古い範囲の sortState は外し、extLst は残す
    wb.apply(Edit::SetAutoFilter {
        sheet: 0,
        range: (4, 1, 9, 2),
    })
    .unwrap();
    let out = save_xlsx_preserving(&orig, &wb).unwrap();
    let xml = sheet1(&out);
    assert!(
        xml.contains(&format!(r#"<autoFilter ref="A4:B9">{EXT}</autoFilter>"#)),
        "{xml}"
    );
    assert!(!xml.contains("sortState"));
}

#[test]
fn sort_filter_save_inserts_before_custom_sheet_views() {
    let views = r#"<customSheetViews><customSheetView guid="{G}"><autoFilter ref="A1:A2"/></customSheetView></customSheetViews>"#;
    let orig = book_with(views);
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    assert!(wb.auto_filter(0).is_none());
    wb.apply(Edit::SetAutoFilter {
        sheet: 0,
        range: (5, 1, 7, 2),
    })
    .unwrap();
    let out = save_xlsx_preserving(&orig, &wb).unwrap();
    let want = format!(r#"</sheetData><autoFilter ref="A5:B7"/>{views}"#);
    assert!(sheet1(&out).contains(&want), "{}", sheet1(&out));
    let back = open_xlsx_bytes(&out).unwrap();
    assert_eq!(back.auto_filter(0).unwrap().range, (5, 1, 7, 2));
}

#[test]
fn sort_filter_one_data_row_still_refuses_merges() {
    let (_, mut wb) = book();
    set(&mut wb, 20, 1, "h");
    set(&mut wb, 21, 1, "x");
    wb.apply(Edit::Merge {
        sheet: 0,
        range: (21, 1, 21, 2),
    })
    .unwrap();
    // 見出しの下が1行だけでも、結合に掛かれば断る
    let e = wb
        .apply(sort((20, 1, 21, 2), &[(1, false)], true))
        .unwrap_err();
    assert_eq!(e, "結合したセルを含む範囲は並べ替えできません");
    // 見出しだけ（データ行なし）は何もしない
    assert!(wb.apply(sort((20, 1, 20, 2), &[(1, false)], true)).is_ok());
}

#[test]
fn sort_filter_filtered_row_with_own_height_is_zero() {
    let (_, mut wb) = book();
    table(&mut wb);
    wb.apply(Edit::SetRowHeight {
        sheet: 0,
        first: 21,
        last: 21,
        height: 30.0,
    })
    .unwrap();
    cond(&mut wb, 2, Some(FilterCond::Number(NumberFilter::Gt(10.0))));
    // 高さを持つ行でも、フィルターで隠れていれば 0（30pt = 40px ではない）
    let h = wb.row_heights(0);
    assert_eq!(h.iter().find(|x| x.0 == 20), Some(&(20, 0.0)));
    assert_eq!(hidden(&wb), [21, 23, 24, 25]);
}

/// `b` のシート1の XML の文字を `pairs`（前, 後）で置き換えたもの。
fn sheet1_replaced(b: &[u8], pairs: &[(&str, &str)]) -> Vec<u8> {
    use std::io::{Cursor, Read, Write};
    let mut zin = zip::ZipArchive::new(Cursor::new(b.to_vec())).unwrap();
    let mut zout = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zin.len() {
        let mut f = zin.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut data = Vec::new();
        f.read_to_end(&mut data).unwrap();
        if name == "xl/worksheets/sheet1.xml" {
            let mut s = String::from_utf8(data).unwrap();
            for (from, to) in pairs {
                assert!(s.contains(from), "{from}");
                s = s.replace(from, to);
            }
            data = s.into_bytes();
        }
        zout.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zout.write_all(&data).unwrap();
    }
    zout.finish().unwrap().into_inner()
}

#[test]
fn sort_filter_hidden_header_row_is_not_a_filtered_row() {
    // 見出しの行（5行目）が隠れていても、フィルターで隠した行はデータ行（6行目）だけ
    let b = sheet1_replaced(
        &filtered_book(),
        &[
            (r#"ref="A4:B7""#, r#"ref="A5:B7""#),
            (r#"<row r="5">"#, r#"<row r="5" hidden="1">"#),
        ],
    );
    let wb = open_xlsx_bytes(&b).unwrap();
    let f = wb.auto_filter(0).unwrap();
    assert_eq!(f.range, (5, 1, 7, 2));
    assert_eq!(f.hidden.iter().copied().collect::<Vec<_>>(), [6]);
}

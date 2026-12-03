//! SH-M3-9a（PLAN sheets M3-T06、AC-016）: 検索と置換。
use ppew_sml::*;

fn read(name: &str) -> Vec<u8> {
    let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(p).unwrap()
}

/// print_setup.xlsx（2 シート。Sheet1 の B2=1、Sheet2 の A1=2）。検索は 20 行目から下で試す。
fn book() -> (Vec<u8>, Workbook) {
    let b = read("print_setup.xlsx");
    let wb = open_xlsx_bytes(&b).unwrap();
    (b, wb)
}

fn put(wb: &mut Workbook, sheet: u32, cells: &[(i32, i32, &str)]) {
    let cells = cells
        .iter()
        .map(|&(r, c, t)| (sheet, r, c, t.to_string()))
        .collect();
    wb.apply(Edit::SetInputsInBook { cells }).unwrap();
}

fn all(wb: &Workbook, q: &str, o: FindOptions) -> Vec<(u32, i32, i32)> {
    let r = wb.find_all(q, &o, 0).unwrap();
    assert!(!r.truncated);
    r.cells
}

fn opts() -> FindOptions {
    FindOptions::default()
}

#[test]
fn find_replace_match_case_and_whole_cell() {
    let (_, mut wb) = book();
    put(
        &mut wb,
        0,
        &[(20, 1, "Apple"), (21, 1, "apple pie"), (22, 1, "APPLE")],
    );
    assert_eq!(
        all(&wb, "apple", opts()),
        [(0, 20, 1), (0, 21, 1), (0, 22, 1)]
    );
    let case = FindOptions {
        match_case: true,
        ..opts()
    };
    assert_eq!(all(&wb, "apple", case), [(0, 21, 1)]);
    let whole = FindOptions {
        whole_cell: true,
        ..opts()
    };
    assert_eq!(all(&wb, "apple", whole), [(0, 20, 1), (0, 22, 1)]);
    let both = FindOptions {
        match_case: true,
        whole_cell: true,
        ..opts()
    };
    assert_eq!(all(&wb, "APPLE", both), [(0, 22, 1)]);
    // 空の検索語は何にも当たらない
    assert_eq!(all(&wb, "", opts()), []);
    assert_eq!(wb.find_next("", &opts(), (0, 1, 1), true).unwrap(), None);
}

#[test]
fn find_replace_look_in_values_or_formulas() {
    let (_, mut wb) = book();
    put(
        &mut wb,
        0,
        &[(20, 1, "5"), (20, 2, "=A20*2"), (20, 3, "10%")],
    );
    let values = FindOptions {
        look_in: LookIn::Values,
        whole_cell: true,
        ..opts()
    };
    let formulas = FindOptions {
        whole_cell: true,
        ..opts()
    };
    // 表示の 10 は数式の結果、入力の A20 は数式の中
    assert_eq!(all(&wb, "10", values), [(0, 20, 2)]);
    assert_eq!(all(&wb, "=A20*2", formulas), [(0, 20, 2)]);
    assert_eq!(all(&wb, "=A20*2", values), []);
    let part = FindOptions { ..opts() };
    assert_eq!(all(&wb, "a20", part), [(0, 20, 2)]);
    // 表示の文字（書式を当てた文字）
    assert_eq!(all(&wb, "10%", values), [(0, 20, 3)]);
}

#[test]
fn find_replace_wildcards_and_tilde_escape() {
    let (_, mut wb) = book();
    put(
        &mut wb,
        0,
        &[
            (20, 1, "a*b"),
            (21, 1, "axxb"),
            (22, 1, "a?b"),
            (23, 1, "ab"),
            (24, 1, "a~b"),
        ],
    );
    let whole = FindOptions {
        whole_cell: true,
        ..opts()
    };
    assert_eq!(
        all(&wb, "a*b", whole),
        [(0, 20, 1), (0, 21, 1), (0, 22, 1), (0, 23, 1), (0, 24, 1)]
    );
    assert_eq!(all(&wb, "a?b", whole), [(0, 20, 1), (0, 22, 1), (0, 24, 1)]);
    assert_eq!(all(&wb, "a~*b", whole), [(0, 20, 1)]);
    assert_eq!(all(&wb, "a~?b", whole), [(0, 22, 1)]);
    assert_eq!(all(&wb, "a~~b", whole), [(0, 24, 1)]);
}

#[test]
fn find_replace_order_rows_columns_and_hidden_cells() {
    let (_, mut wb) = book();
    put(
        &mut wb,
        0,
        &[(20, 2, "k"), (20, 3, "k"), (21, 1, "k"), (21, 3, "k")],
    );
    // 隠れた行・列のセルも当たる
    wb.apply(Edit::HideRows {
        sheet: 0,
        first: 21,
        last: 21,
        hidden: true,
    })
    .unwrap();
    wb.apply(Edit::HideColumns {
        sheet: 0,
        first: 3,
        last: 3,
        hidden: true,
    })
    .unwrap();
    assert_eq!(
        all(&wb, "k", opts()),
        [(0, 20, 2), (0, 20, 3), (0, 21, 1), (0, 21, 3)]
    );
    let cols = FindOptions {
        by_columns: true,
        ..opts()
    };
    assert_eq!(
        all(&wb, "k", cols),
        [(0, 21, 1), (0, 20, 2), (0, 20, 3), (0, 21, 3)]
    );
    // 次: 今のセルの後ろから、端で折り返す。前: 逆
    let next = |o: FindOptions, from, fwd| wb.find_next("k", &o, from, fwd).unwrap();
    assert_eq!(next(opts(), (0, 1, 1), true), Some((0, 20, 2)));
    assert_eq!(next(opts(), (0, 20, 2), true), Some((0, 20, 3)));
    assert_eq!(next(opts(), (0, 21, 3), true), Some((0, 20, 2)));
    assert_eq!(next(opts(), (0, 20, 2), false), Some((0, 21, 3)));
    assert_eq!(next(opts(), (0, 21, 1), false), Some((0, 20, 3)));
    assert_eq!(next(cols, (0, 21, 1), true), Some((0, 20, 2)));
    assert_eq!(next(cols, (0, 20, 2), false), Some((0, 21, 1)));
    // 1つしか無ければ今のセル
    assert_eq!(
        wb.find_next("2", &opts(), (1, 1, 1), true).unwrap(),
        Some((1, 1, 1))
    );
    assert_eq!(wb.find_next("zzz", &opts(), (0, 1, 1), true).unwrap(), None);
}

#[test]
fn find_replace_whole_book_goes_through_sheets_in_order() {
    let (_, mut wb) = book();
    put(&mut wb, 0, &[(20, 1, "k"), (30, 1, "k")]);
    put(&mut wb, 1, &[(5, 1, "k")]);
    let book = FindOptions {
        whole_book: true,
        ..opts()
    };
    let r = wb.find_all("k", &book, 0).unwrap();
    assert_eq!(r.cells, [(0, 20, 1), (0, 30, 1), (1, 5, 1)]);
    // シートだけなら今のシート
    assert_eq!(wb.find_all("k", &opts(), 1).unwrap().cells, [(1, 5, 1)]);
    let next = |from, fwd| wb.find_next("k", &book, from, fwd).unwrap();
    assert_eq!(next((0, 30, 1), true), Some((1, 5, 1)));
    assert_eq!(next((1, 5, 1), true), Some((0, 20, 1)));
    assert_eq!(next((0, 20, 1), false), Some((1, 5, 1)));
    assert_eq!(next((1, 1, 1), false), Some((0, 30, 1)));
    // 無いシート
    assert!(wb.find_all("k", &book, 9).is_err());
}

#[test]
fn find_replace_one_cell_rewrites_input_and_undoes() {
    let (_, mut wb) = book();
    put(
        &mut wb,
        0,
        &[(20, 1, "3"), (20, 2, "=A20+A20"), (21, 1, "cat cat")],
    );
    // 数式の中を置換すると結果も変わる
    let e = wb
        .replace_edit("A20", "A21", &opts(), (0, 20, 2))
        .unwrap()
        .unwrap();
    assert_eq!(
        e,
        Edit::SetInput {
            sheet: 0,
            row: 20,
            col: 2,
            text: "=A21+A21".into()
        }
    );
    // セルの中の一致は全部置換する
    let e2 = wb
        .replace_edit("cat", "dog", &opts(), (0, 21, 1))
        .unwrap()
        .unwrap();
    wb.apply(e).unwrap();
    wb.apply(e2).unwrap();
    assert_eq!(wb.cell_input(0, 20, 2), "=A21+A21");
    assert_eq!(wb.cell_input(0, 21, 1), "dog dog");
    wb.undo().unwrap();
    wb.undo().unwrap();
    assert_eq!(wb.cell_input(0, 20, 2), "=A20+A20");
    assert_eq!(wb.value(0, 20, 2), Value::Number(6.0));
    assert_eq!(wb.cell_input(0, 21, 1), "cat cat");
    // 当たらないセル・空のセルは None
    assert_eq!(
        wb.replace_edit("zzz", "y", &opts(), (0, 21, 1)).unwrap(),
        None
    );
    assert_eq!(
        wb.replace_edit("a", "y", &opts(), (0, 99, 1)).unwrap(),
        None
    );
}

#[test]
fn find_replace_value_only_hit_is_not_replaced() {
    let (_, mut wb) = book();
    put(&mut wb, 0, &[(20, 1, "=1+1"), (21, 1, "2")]);
    let values = FindOptions {
        look_in: LookIn::Values,
        ..opts()
    };
    // 値で検索すると =1+1（表示 2）も当たるが、置換は入力に 2 がある A21 だけ
    assert_eq!(all(&wb, "2", values), [(0, 20, 1), (0, 21, 1)]);
    assert_eq!(
        wb.replace_edit("2", "3", &values, (0, 20, 1)).unwrap(),
        None
    );
    let (e, n) = wb.replace_all_edit("2", "3", &values, 0).unwrap().unwrap();
    assert_eq!(n, 1);
    assert_eq!(
        e,
        Edit::SetInputsInBook {
            cells: vec![(0, 21, 1, "3".into())]
        }
    );
}

#[test]
fn find_replace_all_across_book_is_one_undo_step() {
    let (orig, mut wb) = book();
    put(&mut wb, 0, &[(20, 1, "x1"), (20, 2, "=\"x\"&Sheet2!A1")]);
    put(&mut wb, 1, &[(5, 1, "xx")]);
    let saved = save_xlsx_preserving(&orig, &wb).unwrap();
    let book = FindOptions {
        whole_book: true,
        ..opts()
    };
    let (e, n) = wb.replace_all_edit("x", "Y", &book, 1).unwrap().unwrap();
    assert_eq!(n, 3);
    let a = wb.apply(e).unwrap();
    assert_eq!(a.cells, [(0, 20, 1), (0, 20, 2), (1, 5, 1)]);
    assert_eq!(wb.cell_input(0, 20, 1), "Y1");
    assert_eq!(wb.cell_input(0, 20, 2), "=\"Y\"&Sheet2!A1");
    assert_eq!(wb.value(0, 20, 2), Value::Text("Y2".into()));
    assert_eq!(wb.cell_input(1, 5, 1), "YY");
    // 置換はセルの変更として保存できる
    let after = open_xlsx_bytes(&save_xlsx_preserving(&orig, &wb).unwrap()).unwrap();
    assert_eq!(after.cell_input(1, 5, 1), "YY");
    // 1歩で全部戻る
    wb.undo().unwrap();
    assert_eq!(wb.cell_input(0, 20, 1), "x1");
    assert_eq!(wb.cell_input(0, 20, 2), "=\"x\"&Sheet2!A1");
    assert_eq!(wb.value(0, 20, 2), Value::Text("x2".into()));
    assert_eq!(wb.cell_input(1, 5, 1), "xx");
    assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), saved);
    // 大文字小文字を区別して当たらなければ None
    let case = FindOptions {
        match_case: true,
        ..book
    };
    assert_eq!(wb.replace_all_edit("X", "Y", &case, 0).unwrap(), None);
}

#[test]
fn find_replace_whole_cell_and_retype_semantics() {
    let (_, mut wb) = book();
    put(
        &mut wb,
        0,
        &[(20, 1, "abc1"), (21, 1, "'007"), (22, 1, "abc")],
    );
    let whole = FindOptions {
        whole_cell: true,
        ..opts()
    };
    let (e, n) = wb.replace_all_edit("abc", "z", &whole, 0).unwrap().unwrap();
    assert_eq!(n, 1);
    wb.apply(e).unwrap();
    assert_eq!(wb.cell_input(0, 22, 1), "z");
    assert_eq!(wb.cell_input(0, 20, 1), "abc1");
    // 置換は入力し直すのと同じ（文字の数字は数値になる。Excel と同じ）
    let e = wb
        .replace_edit("abc", "", &opts(), (0, 20, 1))
        .unwrap()
        .unwrap();
    wb.apply(e).unwrap();
    assert_eq!(wb.value(0, 20, 1), Value::Number(1.0));
    // `'` 付きの文字は `'` を除いて照合し、文字のまま残す
    assert_eq!(all(&wb, "007", whole), [(0, 21, 1)]);
    let e = wb
        .replace_edit("7", "8", &opts(), (0, 21, 1))
        .unwrap()
        .unwrap();
    wb.apply(e).unwrap();
    assert_eq!(wb.value(0, 21, 1), Value::Text("008".into()));
}

#[test]
fn find_replace_result_gets_input_limits() {
    let (_, mut wb) = book();
    put(&mut wb, 0, &[(20, 1, "=X")]);
    // 入れ子 64 はちょうど通り、65 は断る（入力と同じ check_formula）
    let nest = |d: usize| format!("{}1{}", "(".repeat(d), ")".repeat(d));
    let ok = wb
        .replace_edit("X", &nest(64), &opts(), (0, 20, 1))
        .unwrap()
        .unwrap();
    assert!(
        wb.replace_edit("X", &nest(65), &opts(), (0, 20, 1))
            .is_err()
    );
    assert!(wb.replace_all_edit("X", &nest(65), &opts(), 0).is_err());
    assert_eq!(wb.cell_input(0, 20, 1), "=X");
    wb.apply(ok).unwrap();
    assert_eq!(wb.value(0, 20, 1), Value::Number(1.0));
    // 長さ: ちょうど 8,192 文字は通り、1つ超えは断る
    let max = SmlLimits::default().max_formula_len;
    put(&mut wb, 0, &[(21, 1, &format!("{}b", "a".repeat(max - 2)))]);
    let e = wb
        .replace_edit("b", "bb", &opts(), (0, 21, 1))
        .unwrap()
        .unwrap();
    wb.apply(e).unwrap();
    assert_eq!(wb.cell_input(0, 21, 1).chars().count(), max);
    assert!(wb.replace_edit("b", "bbb", &opts(), (0, 21, 1)).is_err());
    assert!(wb.replace_all_edit("b", "bbb", &opts(), 0).is_err());
}

#[test]
fn find_replace_query_and_replacement_length_limits() {
    let (_, wb) = book();
    let ok = "q".repeat(FIND_MAX_CHARS);
    let over = "q".repeat(FIND_MAX_CHARS + 1);
    assert!(wb.find_all(&ok, &opts(), 0).is_ok());
    assert!(wb.find_all(&over, &opts(), 0).is_err());
    assert!(wb.find_next(&over, &opts(), (0, 1, 1), true).is_err());
    assert!(wb.replace_all_edit("1", &ok, &opts(), 0).is_ok());
    assert!(wb.replace_all_edit("1", &over, &opts(), 0).is_err());
}

/// hidden_tabs.xlsx の workbook.xml の文字を `(from, to)` の順に置き換えたもの。
fn hidden_tabs_with(subs: &[(&str, &str)]) -> Vec<u8> {
    use std::io::{Read, Write};
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(read("hidden_tabs.xlsx"))).unwrap();
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut d = Vec::new();
        f.read_to_end(&mut d).unwrap();
        if name == "xl/workbook.xml" {
            let mut x = String::from_utf8(d).unwrap();
            for (from, to) in subs {
                x = x.replace(from, to);
            }
            d = x.into_bytes();
        }
        w.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(&d).unwrap();
    }
    w.finish().unwrap().into_inner()
}

#[test]
fn find_replace_skips_hidden_sheets_in_whole_book() {
    let mut wb = open_xlsx_bytes(&read("hidden_tabs.xlsx")).unwrap();
    assert_eq!(wb.sheet_names(), ["Main", "Hid", "Secret", "Tinted"]);
    assert_eq!(
        (0..4).map(|s| wb.sheet_visibility(s)).collect::<Vec<_>>(),
        [
            Some(SheetVisibility::Visible),
            Some(SheetVisibility::Hidden),
            Some(SheetVisibility::VeryHidden),
            Some(SheetVisibility::Visible)
        ]
    );
    assert_eq!(
        (0..4).map(|s| wb.sheet_tab_color(s)).collect::<Vec<_>>(),
        [None, Some(0xFF0000), Some(0x0070C0), Some(0x00B050)]
    );
    let book = FindOptions {
        whole_book: true,
        ..opts()
    };
    // 非表示（Hid）・とても非表示（Secret）は探さない（Excel と同じ）
    assert_eq!(all(&wb, "apple", book), [(0, 1, 1), (3, 1, 1)]);
    let next = |from, fwd| wb.find_next("apple", &book, from, fwd).unwrap();
    assert_eq!(next((0, 1, 1), true), Some((3, 1, 1)));
    assert_eq!(next((3, 1, 1), true), Some((0, 1, 1)));
    assert_eq!(next((0, 1, 1), false), Some((3, 1, 1)));
    // 今のシートだけの検索は、そのシートが非表示でも探す（画面が出しているシート）
    assert_eq!(wb.find_all("apple", &opts(), 1).unwrap().cells, [(1, 1, 1)]);
    // すべて置換も非表示のシートを書き換えない
    let (e, n) = wb
        .replace_all_edit("apple", "pear", &book, 0)
        .unwrap()
        .unwrap();
    assert_eq!(n, 2);
    wb.apply(e).unwrap();
    assert_eq!(
        (0..4).map(|s| wb.cell_input(s, 1, 1)).collect::<Vec<_>>(),
        ["pear", "apple", "apple", "pear"]
    );
}

#[test]
fn find_replace_all_hidden_book_searches_every_sheet() {
    // 全部が非表示の壊れたファイルは画面が全部見せる（D-082）ので全部探す
    let b = hidden_tabs_with(&[
        (r#"sheetId="1" "#, r#"sheetId="1" state="hidden" "#),
        (r#"sheetId="4" "#, r#"sheetId="4" state="hidden" "#),
    ]);
    let wb = open_xlsx_bytes(&b).unwrap();
    assert!((0..4).all(|s| wb.sheet_visibility(s) != Some(SheetVisibility::Visible)));
    let book = FindOptions {
        whole_book: true,
        ..opts()
    };
    assert_eq!(
        all(&wb, "apple", book),
        [(0, 1, 1), (1, 1, 1), (2, 1, 1), (3, 1, 1)]
    );
}

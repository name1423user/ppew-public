//! 保存は、直したマスとそれに依存するマスのほかの保存値を変えない（D-216）。
//! 見本の保存値 `999` は「IronCalc の計算が Excel と違う」の代わり。

use std::io::{Cursor, Read, Write};

use ppew_sml::*;

/// 2枚のシートの sheetData を差し替えた .xlsx。
fn book(rows: [&str; 2]) -> Vec<u8> {
    let mut wb = new_workbook().expect("new");
    wb.apply(Edit::AddSheet {
        at: 1,
        name: Some("Sheet2".into()),
    })
    .expect("sheet");
    let base = save_xlsx_new(&wb).expect("save");
    let mut src = zip::ZipArchive::new(Cursor::new(base)).expect("zip");
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..src.len() {
        let mut f = src.by_index(i).expect("entry");
        let part = f.name().expect("name").into_owned();
        let mut body = String::new();
        f.read_to_string(&mut body).expect("read");
        for (n, rows) in rows.iter().enumerate() {
            if part == format!("xl/worksheets/sheet{}.xml", n + 1) {
                let a = body.find("<sheetData").expect("sheetData");
                let b = a + body[a..].find('>').expect(">") + 1;
                let end = match body.find("</sheetData>") {
                    Some(e) => e + "</sheetData>".len(),
                    None => b,
                };
                body.replace_range(a..end, &format!("<sheetData>{rows}</sheetData>"));
            }
        }
        out.start_file(part, zip::write::SimpleFileOptions::default())
            .expect("start");
        out.write_all(body.as_bytes()).expect("write");
    }
    out.finish().expect("finish").into_inner()
}

/// 保存した `<c>` の（`t`, `<v>` の中身）。
fn cached(bytes: &[u8], sheet: usize, at: &str) -> (String, String) {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
    let mut xml = String::new();
    zip.by_name(&format!("xl/worksheets/sheet{sheet}.xml"))
        .expect("sheet")
        .read_to_string(&mut xml)
        .expect("read");
    let cell = xml
        .split("<c ")
        .find(|c| c.starts_with(&format!("r=\"{at}\"")))
        .unwrap_or_else(|| panic!("{at} が無い: {xml}"));
    let between = |a: &str, b: &str| {
        let s = cell.split_once(a).map_or("", |x| x.1);
        s.split_once(b).map_or("", |x| x.0).to_string()
    };
    (between(" t=\"", "\""), between("<v>", "</v>"))
}

fn value(bytes: &[u8], sheet: usize, at: &str) -> String {
    cached(bytes, sheet, at).1
}

/// A1=1、A2=2。C は A1 に（じかに・間接に・別のシートで・OFFSET と INDIRECT で）依存し、E は依存しない。
fn sample() -> Vec<u8> {
    book([
        concat!(
            r#"<row r="1"><c r="A1"><v>1</v></c><c r="C1"><f>A1+1</f><v>999</v></c>"#,
            r#"<c r="E1"><f>A2*2</f><v>999</v></c></row>"#,
            r#"<row r="2"><c r="A2"><v>2</v></c><c r="C2"><f>C1*10</f><v>999</v></c>"#,
            r#"<c r="E2" t="str"><f>IF(A2=2,"x","y")</f><v>old</v></c></row>"#,
            r#"<row r="3"><c r="C3"><f>OFFSET(A2,-1,0)</f><v>999</v></c>"#,
            r#"<c r="E3"><f>OFFSET(A3,-1,0)</f><v>999</v></c></row>"#,
            r#"<row r="4"><c r="C4"><f>INDIRECT("A"&amp;1)</f><v>999</v></c>"#,
            r#"<c r="E4"><f>MYVBA(A2)</f><v>999</v></c></row>"#,
            r#"<row r="5"><c r="C5"><f>C4+C3</f><v>999</v></c>"#,
            r#"<c r="E5"><f>E4+E3</f><v>999</v></c></row>"#,
            r#"<row r="6"><c r="C6"><f>Sheet2!A1+1</f><v>999</v></c>"#,
            r#"<c r="E6"><f>ROW()</f><v>999</v></c></row>"#,
        ),
        concat!(
            r#"<row r="1"><c r="A1"><f>Sheet1!A1*2</f><v>999</v></c>"#,
            r#"<c r="B1"><f>Sheet1!A2*2</f><v>999</v></c></row>"#,
        ),
    ])
}

const DEPENDENT: [&str; 6] = ["C1", "C2", "C3", "C4", "C5", "C6"];
const OTHERS: [&str; 5] = ["E1", "E3", "E4", "E5", "E6"];

/// 直して（全部の再計算もして）保存する。裏の保存と同じ写しからの保存も、同じ結果になること。
fn edit<T>(src: &[u8], f: impl FnOnce(&mut Workbook) -> T + Send) -> Vec<u8> {
    on_calc_stack(|| {
        let mut wb = open_xlsx_bytes(src).expect("open");
        f(&mut wb);
        wb.recalculate().expect("calc");
        let out = save_xlsx_preserving(src, &wb).expect("save");
        let copy = wb.save_copy().expect("copy");
        assert_eq!(out, save_xlsx_preserving(src, &copy).expect("save"));
        out
    })
    .expect("no panic")
}

fn assert_others_kept(out: &[u8]) {
    for at in OTHERS {
        assert_eq!(cached(out, 1, at), (String::new(), "999".into()), "{at}");
    }
    assert_eq!(cached(out, 1, "E2"), ("str".into(), "old".into()));
    assert_eq!(value(out, 2, "B1"), "999");
}

#[test]
fn an_unrelated_edit_keeps_every_saved_value() {
    let out = edit(&sample(), |wb| wb.set_input(0, 20, 9, "7").expect("edit"));
    assert_others_kept(&out);
    for at in DEPENDENT {
        assert_eq!(value(&out, 1, at), "999", "{at}");
    }
}

#[test]
fn an_edit_refreshes_only_what_reads_it() {
    let out = edit(&sample(), |wb| wb.set_input(0, 1, 1, "5").expect("edit"));
    assert_others_kept(&out);
    let now = DEPENDENT.map(|at| value(&out, 1, at));
    assert_eq!(now, ["6", "60", "5", "5", "10", "11"]);
    assert_eq!(value(&out, 2, "A1"), "10");
}

#[test]
fn undone_edits_keep_every_saved_value() {
    let out = edit(&sample(), |wb| {
        wb.set_input(0, 1, 1, "5").expect("edit");
        wb.undo().expect("undo");
        wb.set_input(0, 20, 9, "7").expect("edit");
    });
    assert_others_kept(&out);
    assert_eq!(value(&out, 1, "C1"), "999");
}

/// 太字にしただけの式は、値を直していない。
#[test]
fn formatting_a_formula_keeps_its_value() {
    let out = edit(&sample(), |wb| {
        wb.apply(Edit::SetFormat {
            sheet: 0,
            range: (1, 1, 6, 5),
            change: FormatChange {
                bold: Some(true),
                ..Default::default()
            },
        })
        .expect("format");
    });
    assert_others_kept(&out);
    assert_eq!(value(&out, 1, "C1"), "999");
    let back = open_xlsx_bytes(&out).expect("open");
    assert!(back.cell_style(0, 0, 4).bold);
}

#[test]
fn inserted_rows_move_the_saved_values() {
    let out = edit(&sample(), |wb| {
        wb.apply(Edit::InsertRows {
            sheet: 0,
            at: 3,
            count: 1,
        })
        .expect("insert");
        wb.set_input(0, 1, 1, "5").expect("edit");
    });
    assert_eq!(value(&out, 1, "E1"), "999");
    assert_eq!(cached(&out, 1, "E2"), ("str".into(), "old".into()));
    assert_eq!(value(&out, 1, "E5"), "999");
    // OFFSET の先は足した空の行になる。それを読む式も新しい値（計算できない関数のエラー）になる
    assert_eq!(value(&out, 1, "E4"), "0");
    assert_eq!(value(&out, 1, "E6"), "#NAME?");
    // ROW() は行が動くと変わる
    assert_eq!(value(&out, 1, "E7"), "7");
    assert_eq!(value(&out, 2, "B1"), "999");
    let now = ["C1", "C2", "C4", "C5", "C6", "C7"].map(|at| value(&out, 1, at));
    assert_eq!(now, ["6", "60", "5", "5", "10", "11"]);
}

/// 行を消すと、消したマスを読んでいた式だけが新しい値になる。ほかは元の保存値のまま。
#[test]
fn deleted_rows_refresh_only_what_read_them() {
    let out = edit(&sample(), |wb| {
        wb.apply(Edit::DeleteRows {
            sheet: 0,
            at: 1,
            count: 1,
        })
        .expect("delete");
    });
    // 1行目の A1 を読んでいた式（旧 C2 = 今の C1）と、その先
    assert_eq!(value(&out, 1, "C1"), "#REF!");
    assert_eq!(value(&out, 2, "A1"), "#REF!");
    // A2（今の A1）だけを読む式は、計算できなくても元のまま
    assert_eq!(cached(&out, 1, "E1"), ("str".into(), "old".into()));
    assert_eq!(value(&out, 1, "E3"), "999");
    assert_eq!(value(&out, 2, "B1"), "999");
}

#[test]
fn sheet_changes_keep_the_values_on_their_cells() {
    let out = edit(&sample(), |wb| {
        wb.apply(Edit::RenameSheet {
            sheet: 1,
            name: "改名".into(),
        })
        .expect("rename");
        wb.apply(Edit::MoveSheet { sheet: 1, to: 0 }).expect("move");
        wb.set_input(1, 1, 1, "5").expect("edit");
    });
    assert_others_kept(&out);
    assert_eq!(value(&out, 1, "C6"), "11");
    assert_eq!(value(&out, 2, "A1"), "10");
}

/// 日時は直さなくても変わり、INDIRECT がそれを読むかは式から分からない。どちらも新しい値にする。
#[test]
fn time_and_what_may_read_it_is_refreshed() {
    let src = book([
        concat!(
            r#"<row r="1"><c r="A1"><f>TODAY()</f><v>1</v></c><c r="B1"><f>A1*0+3</f><v>1</v></c>"#,
            r#"<c r="C1"><f>INDIRECT("A1")*0+3</f><v>1</v></c><c r="D1"><f>2+2</f><v>1</v></c></row>"#,
        ),
        "",
    ]);
    let out = edit(&src, |wb| wb.set_input(0, 20, 9, "7").expect("edit"));
    assert!(value(&out, 1, "A1").parse::<f64>().expect("day") > 46_000.0);
    let now = ["B1", "C1", "D1"].map(|at| value(&out, 1, at));
    assert_eq!(now, ["3", "3", "1"]);
}

/// 隠した行を数えない SUBTOTAL は、セルを直さなくても変わる。
#[test]
fn hiding_rows_refreshes_subtotals() {
    let src = book([
        concat!(
            r#"<row r="1"><c r="A1"><v>1</v></c><c r="B1"><f>SUBTOTAL(109,A1:A2)</f><v>3</v></c>"#,
            r#"<c r="C1"><f>SUBTOTAL(109,A2:A2)</f><v>999</v></c></row>"#,
            r#"<row r="2"><c r="A2"><v>2</v></c></row><row r="3"><c r="A3"><v>4</v></c></row>"#,
        ),
        "",
    ]);
    let out = edit(&src, |wb| {
        wb.apply(Edit::HideRows {
            sheet: 0,
            first: 1,
            last: 1,
            hidden: true,
        })
        .expect("hide");
    });
    assert_eq!(value(&out, 1, "B1"), "2");
    assert_eq!(value(&out, 1, "C1"), "999");
}

/// 外部参照を取り直したマスは、式が同じでも（書式も直していても）新しい値にする。
#[test]
fn refreshed_external_values_are_saved() {
    let src = book([
        concat!(
            r#"<row r="1"><c r="A1"><f>[1]Sheet1!A1</f><v>1</v></c><c r="B1"><f>A1+1</f><v>2</v></c>"#,
            r#"<c r="C1"><f>2+2</f><v>999</v></c></row>"#,
        ),
        "",
    ]);
    let out = edit(&src, |wb| {
        wb.apply(Edit::SetFormat {
            sheet: 0,
            range: (1, 1, 1, 1),
            change: FormatChange {
                bold: Some(true),
                ..Default::default()
            },
        })
        .expect("format");
        let mut other = new_workbook().expect("new");
        other.set_input(0, 1, 1, "50").expect("edit");
        assert_eq!(wb.refresh_external(&[Some(other)]).expect("refresh"), 1);
    });
    let now = ["A1", "B1", "C1"].map(|at| value(&out, 1, at));
    assert_eq!(now, ["50", "51", "999"]);
}

/// シートを足すと `SHEETS()` は変わる。直したセルが無くても、ほかのシートの保存値を見直す。
#[test]
fn added_sheets_refresh_what_counts_them() {
    let src = book([
        r#"<row r="1"><c r="A1"><f>SHEETS()</f><v>2</v></c></row>"#,
        "",
    ]);
    let out = edit(&src, |wb| {
        wb.apply(Edit::AddSheet { at: 2, name: None })
            .expect("sheet");
    });
    assert_eq!(value(&out, 1, "A1"), "3");
}

/// 値の変わったマスを読む式は、計算が同じエラーのままでも新しい値にする。
#[test]
fn readers_of_a_changed_cell_are_refreshed_even_when_equally_wrong() {
    let src = book([
        concat!(
            r#"<row r="2"><c r="B2"><f>MYVBA(A5)</f><v>999</v></c></row>"#,
            r#"<row r="5"><c r="A5"><f>ROW()</f><v>5</v></c></row>"#,
        ),
        "",
    ]);
    let out = edit(&src, |wb| {
        wb.apply(Edit::InsertRows {
            sheet: 0,
            at: 4,
            count: 1,
        })
        .expect("insert");
    });
    assert_eq!(value(&out, 1, "A6"), "6");
    assert_eq!(value(&out, 1, "B2"), "#NAME?");
}

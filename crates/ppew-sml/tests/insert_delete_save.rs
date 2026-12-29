//! SH-M5-1c（D-045）: 行・列の挿入削除の保存。見本 struct_save.xlsx は scripts/make_fixtures.py の struct_save
//! （Data: 値・式・共有の式・表・結合・条件付き書式・入力規則・リンク・コメント・グラフ。Other: Data を指す式）。
#![allow(clippy::disallowed_methods)]

use ppew_core::package::{Limits, open_package_bytes};
use ppew_sml::*;
use std::collections::BTreeMap;

fn orig() -> Vec<u8> {
    let p = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/struct_save.xlsx"
    );
    std::fs::read(p).expect("見本を読めない")
}

fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let pkg = open_package_bytes(bytes.to_vec(), &Limits::default()).expect("開けない");
    let names: Vec<String> = pkg.part_names().map(str::to_string).collect();
    names
        .into_iter()
        .map(|n| {
            let d = pkg.read_part(&n).expect("部品を読めない");
            (n, d)
        })
        .collect()
}

fn text(p: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
    String::from_utf8(p[name].clone()).expect("UTF-8")
}

/// `PPEW_DUMP_TMP=<フォルダ>` があるとき、出力をそこへ書く（openpyxl での確認用）。
fn dump(name: &str, bytes: &[u8]) {
    if let Some(d) = std::env::var_os("PPEW_DUMP_TMP") {
        std::fs::write(std::path::Path::new(&d).join(name), bytes).expect("書き出せない");
    }
}

const DATA: &str = "/xl/worksheets/sheet1.xml";
const OTHER: &str = "/xl/worksheets/sheet2.xml";
const WB: &str = "/xl/workbook.xml";
const COMMENTS: &str = "/xl/comments1.xml";
const VML: &str = "/xl/drawings/vmlDrawing1.vml";
const TABLE: &str = "/xl/tables/table1.xml";
const DRAWING: &str = "/xl/drawings/drawing1.xml";
const CHART: &str = "/xl/charts/chart1.xml";
const CALC_CHAIN: &str = "/xl/calcChain.xml";
/// 行・列の挿入削除で変わってよい部品（ほかはバイト単位で元と同じ）。
const MAY_CHANGE: &[&str] = &[
    DATA,
    OTHER,
    WB,
    COMMENTS,
    VML,
    TABLE,
    DRAWING,
    CHART,
    "/xl/_rels/workbook.xml.rels",
    "/[Content_Types].xml",
];

/// 保存して開き直すと、両シートのセルの入力・値・結合・条件付き書式・入力規則の範囲が保存前と同じ。
fn same_after_reopen(wb: &Workbook, out: &[u8]) -> Workbook {
    let back = open_xlsx_bytes(out).expect("開き直せない");
    for sheet in 0..2 {
        for row in 1..=12 {
            for col in 1..=10 {
                assert_eq!(
                    back.cell_input(sheet, row, col),
                    wb.cell_input(sheet, row, col),
                    "入力 {sheet} {row} {col}"
                );
                assert_eq!(
                    back.value(sheet, row, col),
                    wb.value(sheet, row, col),
                    "値 {sheet} {row} {col}"
                );
            }
        }
        assert_eq!(back.merges(sheet), wb.merges(sheet));
        assert_eq!(back.cond_formats(sheet), wb.cond_formats(sheet));
        let ranges = |w: &Workbook| -> Vec<Vec<CellRange>> {
            w.validations(sheet)
                .iter()
                .map(|v| v.ranges.clone())
                .collect()
        };
        assert_eq!(ranges(&back), ranges(wb));
    }
    back
}

/// 変わってよい部品のほかは元のバイト、calcChain は外れる。
fn others_same(o: &[u8], out: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let (a, b) = (parts(o), parts(out));
    for (name, data) in &a {
        if name == CALC_CHAIN {
            assert!(!b.contains_key(name), "calcChain が残った");
            continue;
        }
        if !MAY_CHANGE.contains(&name.as_str()) {
            assert_eq!(b.get(name), Some(data), "{name} が変わった");
        }
    }
    assert_eq!(a.len(), b.len() + 1, "部品の数");
    b
}

fn has(p: &BTreeMap<String, Vec<u8>>, part: &str, wants: &[&str]) {
    let x = text(p, part);
    for w in wants {
        assert!(x.contains(w), "{part} に {w} が無い:\n{x}");
    }
}

/// 編集してから元に戻すと、全部品が元のバイト。
fn undo_all(o: &[u8], wb: &mut Workbook) {
    while wb.can_undo() {
        wb.undo().expect("戻せない");
    }
    assert_eq!(
        parts(&save_xlsx_preserving(o, wb).expect("保存できない")),
        parts(o)
    );
}

fn saved(o: &[u8], wb: &Workbook, name: &str) -> Vec<u8> {
    let out = save_xlsx_preserving(o, wb).expect("保存できない");
    dump(name, &out);
    out
}

#[test]
fn insert_delete_insert_rows_moves_everything() {
    let o = orig();
    let mut wb = open_xlsx_bytes(&o).unwrap();
    wb.apply(Edit::InsertRows {
        sheet: 0,
        at: 3,
        count: 2,
    })
    .unwrap();
    let out = saved(&o, &wb, "insert_rows.xlsx");
    same_after_reopen(&wb, &out);
    let p = others_same(&o, &out);
    has(
        &p,
        DATA,
        &[
            r#"<dimension ref="A1:G8"/>"#,
            r#"<cols><col min="2" max="3" width="12.7109375" customWidth="1"/><col min="4" max="4" width="20.7109375" customWidth="1"/></cols>"#,
            r#"<c r="B1"><f>SUM(A1:A7)</f><v>15</v></c><c r="C1"><f>A1*2</f><v>2</v></c>"#,
            r#"<c r="D1" t="str"><f>_xlfn.CONCAT(A1,"x")</f><v>1x</v></c>"#,
            r#"<c r="C2"><f>A2*2</f><v>4</v></c>"#,
            r#"<row r="5" spans="1:7" ht="20" customHeight="1"><c r="A5"><v>3</v></c><c r="C5"><f>A5*2</f><v>6</v></c>"#,
            r#"<c r="B6"><f>A6+Other!A1</f><v>104</v></c>"#,
            r#"<row r="8" spans="1:7"><c r="A8"><f>SUM($A$1:$A$7)</f><v>15</v></c></row>"#,
            r#"<mergeCells count="1"><mergeCell ref="B7:C8"/></mergeCells>"#,
            r#"<conditionalFormatting sqref="A1:A7"><cfRule type="expression" dxfId="0" priority="1"><formula>A1&gt;$A$5</formula>"#,
            r#"sqref="D1:D7"><formula1>$A$1:$A$7</formula1>"#,
            r#"<hyperlink ref="A7" r:id="rId3"/>"#,
        ],
    );
    has(
        &p,
        OTHER,
        &[
            "<f>SUM(Data!A1:A7)</f><v>15</v>",
            "<f>Data!B6</f><v>104</v>",
        ],
    );
    has(
        &p,
        WB,
        &[
            r#"<definedName name="_xlnm.Print_Area" localSheetId="0">Data!$A$1:$D$8</definedName>"#,
            r#"<definedName name="Total">Data!$A$7</definedName>"#,
        ],
    );
    has(&p, COMMENTS, &[r#"<comment ref="A6" authorId="0">"#]);
    has(
        &p,
        VML,
        &[
            "<x:Anchor>1, 15, 4, 10, 3, 15, 8, 4</x:Anchor>",
            "<x:Row>5</x:Row><x:Column>0</x:Column>",
        ],
    );
    has(&p, TABLE, &[r#"ref="F1:G6"><autoFilter ref="F1:G6"/>"#]);
    has(
        &p,
        DRAWING,
        &[
            "<xdr:from><xdr:col>7</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row>",
            "<xdr:to><xdr:col>12</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>12</xdr:row>",
        ],
    );
    has(&p, CHART, &["<c:f>Data!$A$1:$A$7</c:f>"]);
    assert!(!text(&p, "/xl/_rels/workbook.xml.rels").contains("calcChain"));
    assert!(!text(&p, "/[Content_Types].xml").contains("calcChain"));
    undo_all(&o, &mut wb);
}

#[test]
fn insert_delete_delete_rows_shrinks_ranges() {
    let o = orig();
    let mut wb = open_xlsx_bytes(&o).unwrap();
    wb.apply(Edit::DeleteRows {
        sheet: 0,
        at: 2,
        count: 1,
    })
    .unwrap();
    let out = saved(&o, &wb, "delete_rows.xlsx");
    same_after_reopen(&wb, &out);
    let p = others_same(&o, &out);
    has(
        &p,
        DATA,
        &[
            r#"<dimension ref="A1:G5"/>"#,
            r#"<c r="B1"><f>SUM(A1:A4)</f><v>13</v></c><c r="C1"><f>A1*2</f><v>2</v></c>"#,
            r#"<row r="2" spans="1:7" ht="20" customHeight="1"><c r="A2"><v>3</v></c><c r="C2"><f>A2*2</f><v>6</v></c>"#,
            r#"<c r="B3"><f>A3+Other!A1</f><v>104</v></c>"#,
            r#"<row r="5" spans="1:7"><c r="A5"><f>SUM($A$1:$A$4)</f><v>13</v></c></row></sheetData>"#,
            r#"<mergeCell ref="B4:C5"/>"#,
            r#"sqref="A1:A4"><cfRule type="expression" dxfId="0" priority="1"><formula>A1&gt;$A$2</formula>"#,
            r#"sqref="D1:D4"><formula1>$A$1:$A$4</formula1>"#,
            r#"<hyperlink ref="A4" r:id="rId3"/>"#,
        ],
    );
    has(
        &p,
        OTHER,
        &[
            "<f>SUM(Data!A1:A4)</f><v>13</v>",
            "<f>Data!B3</f><v>104</v>",
        ],
    );
    has(
        &p,
        WB,
        &["Data!$A$1:$D$5</definedName>", "Data!$A$4</definedName>"],
    );
    has(&p, COMMENTS, &[r#"<comment ref="A3""#]);
    has(
        &p,
        VML,
        &[
            "<x:Anchor>1, 15, 1, 10, 3, 15, 5, 4</x:Anchor>",
            "<x:Row>2</x:Row>",
        ],
    );
    has(&p, TABLE, &[r#"ref="F1:G3"><autoFilter ref="F1:G3"/>"#]);
    // 図の上の端（2 行目）は消えたので、消えた所のすぐ後（新しい 2 行目）へ寄せる
    has(
        &p,
        DRAWING,
        &[
            "<xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>",
            "<xdr:row>9</xdr:row>",
        ],
    );
    has(&p, CHART, &["<c:f>Data!$A$1:$A$4</c:f>"]);
    undo_all(&o, &mut wb);
}

#[test]
fn insert_delete_insert_columns_moves_cols_and_table() {
    let o = orig();
    let mut wb = open_xlsx_bytes(&o).unwrap();
    wb.apply(Edit::InsertColumns {
        sheet: 0,
        at: 2,
        count: 1,
    })
    .unwrap();
    let out = saved(&o, &wb, "insert_cols.xlsx");
    same_after_reopen(&wb, &out);
    let p = others_same(&o, &out);
    has(
        &p,
        DATA,
        &[
            r#"<dimension ref="A1:H6"/>"#,
            r#"<cols><col min="3" max="4" width="12.7109375" customWidth="1"/><col min="5" max="5" width="20.7109375" customWidth="1"/></cols>"#,
            // 列の操作では spans を外す（任意の属性。古い列の範囲を残さない）
            r#"<row r="1"><c r="A1"><v>1</v></c><c r="C1"><f>SUM(A1:A5)</f><v>15</v></c><c r="D1"><f>A1*2</f><v>2</v></c>"#,
            r#"<c r="E1" t="str"><f>_xlfn.CONCAT(A1,"x")</f>"#,
            r#"<c r="G1" t="inlineStr"><is><t>k</t></is></c>"#,
            r#"<c r="C4"><f>A4+Other!A1</f><v>104</v></c>"#,
            r#"<mergeCell ref="C5:D6"/>"#,
            r#"sqref="E1:E5"><formula1>$A$1:$A$5</formula1>"#,
        ],
    );
    has(&p, OTHER, &["<f>Data!C4</f>"]);
    has(&p, WB, &["Data!$A$1:$E$6</definedName>"]);
    has(&p, VML, &["<x:Anchor>2, 15, 2, 10, 4, 15, 6, 4</x:Anchor>"]);
    has(&p, TABLE, &[r#"ref="G1:H4"><autoFilter ref="G1:H4"/>"#]);
    has(
        &p,
        DRAWING,
        &["<xdr:col>8</xdr:col>", "<xdr:col>13</xdr:col>"],
    );
    // コメントの A4 とグラフの A 列は動かない
    assert_eq!(parts(&o)[COMMENTS], p[COMMENTS]);
    assert_eq!(parts(&o)[CHART], p[CHART]);
    undo_all(&o, &mut wb);
}

#[test]
fn insert_delete_delete_column_drops_shared_formula() {
    let o = orig();
    let mut wb = open_xlsx_bytes(&o).unwrap();
    wb.apply(Edit::DeleteColumns {
        sheet: 0,
        at: 3,
        count: 1,
    })
    .unwrap();
    let out = saved(&o, &wb, "delete_cols.xlsx");
    same_after_reopen(&wb, &out);
    let p = others_same(&o, &out);
    let x = text(&p, DATA);
    assert!(!x.contains("shared"), "{x}");
    has(
        &p,
        DATA,
        &[
            r#"<dimension ref="A1:F6"/>"#,
            r#"<cols><col min="2" max="2" width="12.7109375" customWidth="1"/><col min="3" max="3" width="20.7109375" customWidth="1"/></cols>"#,
            r#"<row r="2"><c r="A2"><v>2</v></c><c r="E2"><v>1</v></c><c r="F2"><v>10</v></c></row>"#,
            r#"<mergeCell ref="B5:B6"/>"#,
            r#"sqref="C1:C5">"#,
        ],
    );
    has(&p, WB, &["Data!$A$1:$C$6</definedName>"]);
    has(&p, TABLE, &[r#"ref="E1:F4""#]);
    has(&p, VML, &["<x:Anchor>1, 15, 2, 10, 2, 15, 6, 4</x:Anchor>"]);
    undo_all(&o, &mut wb);
}

#[test]
fn insert_delete_steps_with_input_and_undo_redo() {
    let o = orig();
    let mut wb = open_xlsx_bytes(&o).unwrap();
    wb.apply(Edit::InsertRows {
        sheet: 0,
        at: 1,
        count: 1,
    })
    .unwrap();
    wb.set_input(0, 1, 1, "=A2+10").unwrap();
    wb.apply(Edit::DeleteColumns {
        sheet: 0,
        at: 2,
        count: 1,
    })
    .unwrap();
    wb.set_input(0, 3, 1, "7").unwrap();
    let out = saved(&o, &wb, "steps.xlsx");
    let back = same_after_reopen(&wb, &out);
    assert_eq!(back.cell_input(0, 1, 1), "=A2+10");
    assert_eq!(back.value(0, 1, 1), Value::Number(11.0));
    // 共有の式の元が動いたので組をほどき、新しい関数の印は残す
    let p = others_same(&o, &out);
    has(
        &p,
        DATA,
        &[
            r#"<c r="B2"><f>A2*2</f>"#,
            r#"<c r="B3"><f>A3*2</f>"#,
            r#"<c r="C2" t="str"><f>_xlfn.CONCAT(A2,"x")</f>"#,
        ],
    );
    has(&p, OTHER, &["<f>SUM(Data!A2:A6)</f>"]);
    // 1歩ずつ戻しても、各段で開き直すと同じ
    for _ in 0..3 {
        wb.undo().unwrap();
        let out = save_xlsx_preserving(&o, &wb).expect("保存できない");
        same_after_reopen(&wb, &out);
    }
    wb.redo().unwrap();
    same_after_reopen(&wb, &save_xlsx_preserving(&o, &wb).expect("保存できない"));
    undo_all(&o, &mut wb);
}

#[test]
fn insert_delete_refuses_what_it_cannot_move() {
    let o = orig();
    for (e, why) in [
        (
            Edit::DeleteRows {
                sheet: 0,
                at: 4,
                count: 1,
            },
            "コメント",
        ),
        (
            Edit::DeleteRows {
                sheet: 0,
                at: 1,
                count: 1,
            },
            "テーブル",
        ),
        (
            Edit::DeleteColumns {
                sheet: 0,
                at: 7,
                count: 1,
            },
            "テーブル",
        ),
        (
            Edit::InsertColumns {
                sheet: 0,
                at: 7,
                count: 1,
            },
            "テーブル",
        ),
    ] {
        let mut wb = open_xlsx_bytes(&o).unwrap();
        wb.apply(e.clone()).unwrap();
        match save_xlsx_preserving(&o, &wb) {
            Err(SaveError::Unsupported(m)) => assert!(m.contains(why), "{e:?}: {m}"),
            other => panic!("{e:?} を断らない: {other:?}"),
        }
        undo_all(&o, &mut wb);
    }
    // 表の左の端の列（F）への挿入は表ごと動く（ちょうど端は断らない）
    let mut wb = open_xlsx_bytes(&o).unwrap();
    wb.apply(Edit::InsertColumns {
        sheet: 0,
        at: 6,
        count: 1,
    })
    .unwrap();
    let p = parts(&saved(&o, &wb, "insert_col_table_edge.xlsx"));
    has(&p, TABLE, &[r#"ref="G1:H4""#]);
}

#[test]
fn insert_delete_unknown_sheet_element_is_refused() {
    // 動かし方を知らない要素（改ページ）があるシートの行の挿入は、黙って古い位置に残さず断る
    let o = orig();
    let mut p = parts(&o);
    let x = text(&p, DATA).replace(
        "<drawing ",
        r#"<rowBreaks count="1" manualBreakCount="1"><brk id="3" max="16383" man="1"/></rowBreaks><drawing "#,
    );
    p.insert(DATA.to_string(), x.into_bytes());
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, d) in &p {
        z.start_file(
            n.trim_start_matches('/'),
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        std::io::Write::write_all(&mut z, d).unwrap();
    }
    let o2 = z.finish().unwrap().into_inner();
    let mut wb = open_xlsx_bytes(&o2).unwrap();
    wb.apply(Edit::InsertRows {
        sheet: 0,
        at: 2,
        count: 1,
    })
    .unwrap();
    assert!(matches!(
        save_xlsx_preserving(&o2, &wb),
        Err(SaveError::Unsupported(m)) if m.contains("改ページ")
    ));
    // 列の挿入なら改ページの行は動かないので保存できる
    let mut wb = open_xlsx_bytes(&o2).unwrap();
    wb.apply(Edit::InsertColumns {
        sheet: 0,
        at: 2,
        count: 1,
    })
    .unwrap();
    assert!(save_xlsx_preserving(&o2, &wb).is_ok());
}

#[test]
fn insert_delete_pushes_out_past_last_row_and_column() {
    // 最後の1つ前（ちょうど最後へ動いて残る）と最後（1つ超えで消える）を別々の要素で持つ元を作る
    let o = orig();
    let mut wb = open_xlsx_bytes(&o).unwrap();
    for (first, hidden) in [(1_048_575, true), (1_048_576, true)] {
        wb.apply(Edit::HideRows {
            sheet: 0,
            first,
            last: first,
            hidden,
        })
        .unwrap();
    }
    wb.apply(Edit::SetColumnWidth {
        sheet: 0,
        first: 16_383,
        last: 16_383,
        width: 10.0,
    })
    .unwrap();
    wb.apply(Edit::HideColumns {
        sheet: 0,
        first: 16_384,
        last: 16_384,
        hidden: true,
    })
    .unwrap();
    let o2 = save_xlsx_preserving(&o, &wb).unwrap();
    let x = text(&parts(&o2), DATA);
    assert!(
        x.contains(r#"<row r="1048575" hidden="1"/><row r="1048576" hidden="1"/>"#),
        "{x}"
    );
    assert!(x.contains(r#"<col min="16383" max="16383" width="10.7109375" customWidth="1"/><col min="16384" max="16384" width="9.140625" hidden="1"/>"#), "{x}");

    let layout = |w: &Workbook| (w.col_widths(0), w.row_heights(0), w.fixed_rows(0));
    let mut wb = open_xlsx_bytes(&o2).unwrap();
    wb.apply(Edit::InsertRows {
        sheet: 0,
        at: 1,
        count: 1,
    })
    .unwrap();
    let out = save_xlsx_preserving(&o2, &wb).unwrap();
    let x = text(&parts(&out), DATA);
    assert!(
        x.contains(r#"<row r="1048576" hidden="1"/></sheetData>"#),
        "{x}"
    );
    assert!(!x.contains("1048577"), "{x}");
    let back = open_xlsx_bytes(&out).unwrap();
    assert_eq!(layout(&back), layout(&wb));

    let mut wb = open_xlsx_bytes(&o2).unwrap();
    wb.apply(Edit::InsertColumns {
        sheet: 0,
        at: 1,
        count: 1,
    })
    .unwrap();
    let out = save_xlsx_preserving(&o2, &wb).unwrap();
    let x = text(&parts(&out), DATA);
    assert!(
        x.contains(r#"<col min="16384" max="16384" width="10.7109375" customWidth="1"/></cols>"#),
        "{x}"
    );
    assert!(!x.contains("16385"), "{x}");
    let back = open_xlsx_bytes(&out).unwrap();
    assert_eq!(layout(&back), layout(&wb));
}

/// テーブルの見出しを書き換えると、部品の列の名前も書き換わる。
#[test]
fn renamed_table_header_renames_the_column() {
    let o = orig();
    let mut wb = open_xlsx_bytes(&o).expect("開けない");
    wb.set_input(0, 1, 6, "key <1>").expect("入力できない");
    let out = save_xlsx_preserving(&o, &wb).expect("保存できない");
    let p = parts(&out);
    has(&p, TABLE, &[r#"name="key &lt;1&gt;""#]);
    assert!(!text(&p, TABLE).contains(r#"name="k""#));
    open_xlsx_bytes(&out).expect("開き直せない");
    // 同じ名前になる書き換えは、列の名前を変えない
    wb.set_input(0, 1, 6, "v").expect("入力できない");
    let out = save_xlsx_preserving(&o, &wb).expect("保存できない");
    has(&parts(&out), TABLE, &[r#"name="k""#]);
}

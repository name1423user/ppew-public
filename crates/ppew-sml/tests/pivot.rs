//! M4-T03: ピボットのキャッシュと定義の読み込み・往復（`cargo test -p ppew-sml pivot`）。
#![allow(clippy::disallowed_methods)]

mod pivot {
    use ppew_core::package::{Limits, open_package_bytes};
    use ppew_ooxml::{PartChanges, save_with_changes_to_vec};
    use ppew_sml::{
        AxisField, CacheField, CacheSource, CacheValue, CsvOptions, DataField, Edit, PageField,
        PivotCache, PivotDest, PivotLayout, PivotTable, SaveError, Subtotal, Value, Workbook,
        open_csv_bytes, open_xlsx_bytes, pivot_grid, save_xlsx_new, save_xlsx_preserving,
    };
    use std::collections::BTreeMap;
    use std::sync::Arc;

    fn fixture() -> Vec<u8> {
        let p = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/pivot_basic.xlsx"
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

    /// 中身が違う部品の名前。
    fn changed(a: &[u8], b: &[u8]) -> Vec<String> {
        let (a, b) = (parts(a), parts(b));
        let mut keys: Vec<String> = a.keys().chain(b.keys()).cloned().collect();
        keys.sort();
        keys.dedup();
        keys.retain(|k| a.get(k) != b.get(k));
        keys
    }

    /// 見本の部品を1つ差し替えた .xlsx。
    fn with_part(name: &str, xml: &str) -> Vec<u8> {
        let pkg = open_package_bytes(fixture(), &Limits::default()).expect("開けない");
        let mut ch = PartChanges::new();
        ch.insert(name.to_string(), xml.as_bytes().to_vec());
        save_with_changes_to_vec(&pkg, &ch).expect("書けない")
    }

    const RECORDS: &str = "/xl/pivotCache/pivotCacheRecords1.xml";
    const PIVOT_PARTS: [&str; 7] = [
        "/xl/pivotCache/pivotCacheDefinition1.xml",
        RECORDS,
        "/xl/pivotCache/_rels/pivotCacheDefinition1.xml.rels",
        "/xl/pivotTables/pivotTable1.xml",
        "/xl/pivotTables/pivotTable2.xml",
        "/xl/pivotTables/_rels/pivotTable1.xml.rels",
        "/xl/workbook.xml",
    ];

    fn t(s: &str) -> CacheValue {
        CacheValue::Text(s.into())
    }

    fn n(v: f64) -> CacheValue {
        CacheValue::Number(v)
    }

    #[test]
    fn pivot_cache_is_read_with_fields_items_and_records() {
        let wb = open_xlsx_bytes(&fixture()).expect("開けない");
        assert!(wb.warnings().is_empty(), "{:?}", wb.warnings());
        assert!(wb.pivots(0).is_empty());
        let p = wb.pivots(1);
        assert_eq!(p.len(), 2);
        let c = &p[0].cache;
        // 2つの表は同じキャッシュを共有する
        assert!(Arc::ptr_eq(c, &p[1].cache));
        assert_eq!(c.part, "/xl/pivotCache/pivotCacheDefinition1.xml");
        let src = CacheSource::Range {
            sheet: "Data".into(),
            range: "A1:D6".into(),
        };
        assert_eq!(c.source, src);
        let field = |name: &str, items: Vec<CacheValue>| CacheField {
            name: name.into(),
            items,
        };
        let qty = (1..=5).map(|v| n(v as f64)).collect();
        assert_eq!(
            c.fields,
            vec![
                field("Region", vec![t("East"), t("West")]),
                field("Product", vec![t("Apple"), t("Pear")]),
                field("Sales", vec![]),
                field("Qty", qty),
                field("Bonus", vec![]),
            ]
        );
        let m = CacheValue::Missing;
        let rec = |r: &str, p: &str, s: f64, q: f64| vec![t(r), t(p), n(s), n(q), m.clone()];
        assert_eq!(
            c.records,
            vec![
                rec("East", "Apple", 10.0, 1.0),
                rec("West", "Apple", 20.0, 2.0),
                rec("East", "Pear", 30.0, 3.0),
                rec("West", "Pear", 40.0, 4.0),
                rec("East", "Apple", 50.0, 5.0),
            ]
        );
    }

    #[test]
    fn pivot_table_definitions_are_read() {
        let wb = open_xlsx_bytes(&fixture()).expect("開けない");
        let p = wb.pivots(1);
        let a = &p[0];
        assert_eq!(a.part, "/xl/pivotTables/pivotTable1.xml");
        assert_eq!(a.name, "PivotTable1");
        assert_eq!(a.location, (3, 1, 6, 6));
        let first = (a.first_header_row, a.first_data_row, a.first_data_col);
        assert_eq!(first, (0, 1, 1));
        assert_eq!(a.rows, vec![AxisField::Field(0)]);
        assert_eq!(a.cols, vec![AxisField::Values]);
        assert_eq!(
            a.pages,
            vec![PageField {
                field: 1,
                item: Some(0)
            }]
        );
        let d = |name: &str, field, subtotal| DataField {
            name: name.into(),
            field,
            subtotal,
        };
        assert_eq!(
            a.data,
            vec![
                d("Sum of Sales", 2, Subtotal::Sum),
                d("Count of Sales", 2, Subtotal::Count),
                d("Average of Qty", 3, Subtotal::Average),
                d("Max of Sales", 2, Subtotal::Max),
                d("Min of Sales", 2, Subtotal::Min),
            ]
        );
        assert_eq!(a.hidden, vec![Vec::<u32>::new(); 5]);

        let b = &p[1];
        assert_eq!(b.name, "PivotTable2");
        assert_eq!(b.location, (3, 8, 6, 9));
        assert_eq!(b.rows, vec![AxisField::Field(1)]);
        assert_eq!((b.cols.len(), b.pages.len()), (0, 0));
        assert_eq!(b.data, vec![d("Sum of Qty", 3, Subtotal::Sum)]);
        // 地域の West（共有項目 1）を隠している
        assert_eq!(b.hidden, vec![vec![1], vec![], vec![], vec![], vec![]]);
    }

    #[test]
    fn pivot_output_cells_are_plain_saved_values() {
        // IronCalc は出力のセルを普通の値として持つ（集計し直しは SH-M4-4）
        let wb = open_xlsx_bytes(&fixture()).expect("開けない");
        assert_eq!(wb.value(1, 4, 2), Value::Number(60.0));
        assert_eq!(wb.value(1, 6, 9), Value::Number(9.0));
    }

    #[test]
    fn pivot_unchanged_save_keeps_every_part() {
        let orig = fixture();
        let wb = open_xlsx_bytes(&orig).expect("開けない");
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        assert_eq!(parts(&out), parts(&orig));
    }

    #[test]
    fn pivot_parts_survive_editing_the_source_data() {
        let orig = fixture();
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        let edit = Edit::SetInput {
            sheet: 0,
            row: 2,
            col: 3,
            text: "99".into(),
        };
        wb.apply(edit).expect("入力できない");
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        if let Some(d) = std::env::var_os("PPEW_DUMP_TMP") {
            let p = std::path::Path::new(&d).join("pivot_edit.xlsx");
            std::fs::write(p, &out).expect("書き出せない");
        }
        let (a, b) = (parts(&orig), parts(&out));
        let changed: Vec<&String> = a.keys().filter(|k| a.get(*k) != b.get(*k)).collect();
        assert_eq!(changed, vec!["/xl/worksheets/sheet1.xml"]);
        for p in PIVOT_PARTS {
            assert_eq!(a.get(p), b.get(p), "{p}");
        }
        // 開き直してもピボットは同じに読める（キャッシュは更新前のまま）
        let again = open_xlsx_bytes(&out).expect("開けない");
        assert_eq!(again.pivots(1), wb.pivots(1));
    }

    #[test]
    fn pivot_follows_its_sheet_when_sheets_move() {
        let mut wb = open_xlsx_bytes(&fixture()).expect("開けない");
        let before = wb.pivots(1).to_vec();
        wb.apply(Edit::MoveSheet { sheet: 1, to: 0 })
            .expect("動かせない");
        assert_eq!(wb.pivots(0), before.as_slice());
        assert!(wb.pivots(1).is_empty());
        wb.undo().expect("戻せない");
        assert_eq!(wb.pivots(1), before.as_slice());
        wb.apply(Edit::DeleteSheet { sheet: 1 }).expect("消せない");
        assert!(wb.pivots(0).is_empty() && wb.pivots(1).is_empty());
    }

    #[test]
    fn pivot_broken_parts_open_the_file_with_a_warning() {
        let cases = [
            // 共有項目の外を指すレコード
            (
                RECORDS,
                r#"<pivotCacheRecords><r><x v="9"/></r></pivotCacheRecords>"#,
            ),
            // 閉じていない XML
            (RECORDS, "<pivotCacheRecords><r>"),
            // 無いフィールドを行に置いた
            (
                "/xl/pivotTables/pivotTable2.xml",
                r#"<pivotTableDefinition name="P"><location ref="H3:I6" firstHeaderRow="1" firstDataRow="1" firstDataCol="1"/><rowFields><field x="7"/></rowFields></pivotTableDefinition>"#,
            ),
        ];
        for (part, xml) in cases {
            let bytes = with_part(part, xml);
            let wb = open_xlsx_bytes(&bytes).expect("開けない");
            assert_eq!(
                wb.warnings(),
                ["ピボットテーブルの一部を読めませんでした（表示は保存された値のまま）"],
                "{xml}"
            );
            let names: Vec<&str> = wb.pivots(1).iter().map(|p| p.name.as_str()).collect();
            let want: &[&str] = if part == RECORDS {
                &[]
            } else {
                &["PivotTable1"]
            };
            assert_eq!(names, want, "{xml}");
            assert_eq!(wb.value(1, 4, 2), Value::Number(60.0));
            // 読めなかった部品も保存では元のまま
            let out = save_xlsx_preserving(&bytes, &wb).expect("保存できない");
            assert_eq!(parts(&out), parts(&bytes));
        }
    }

    #[test]
    fn pivot_duplicate_relations_to_one_part_are_read_once() {
        const T: &str =
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotTable";
        let rel = |id: &str, n: u32| {
            format!(
                r#"<Relationship Id="{id}" Type="{T}" Target="../pivotTables/pivotTable{n}.xml"/>"#
            )
        };
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{}{}{}</Relationships>"#,
            rel("rId1", 1),
            rel("rId3", 1),
            rel("rId2", 2)
        );
        let bytes = with_part("/xl/worksheets/_rels/sheet2.xml.rels", &xml);
        let wb = open_xlsx_bytes(&bytes).expect("開けない");
        assert!(wb.warnings().is_empty());
        let parts: Vec<&str> = wb.pivots(1).iter().map(|p| p.part.as_str()).collect();
        assert_eq!(
            parts,
            [
                "/xl/pivotTables/pivotTable1.xml",
                "/xl/pivotTables/pivotTable2.xml"
            ]
        );
    }

    fn vt(s: &str) -> Value {
        Value::Text(s.into())
    }

    fn vn(v: f64) -> Value {
        Value::Number(v)
    }

    const E: Value = Value::Empty;

    /// シートの範囲（1 始まり、両端を含む）の値。
    fn area(wb: &Workbook, sheet: u32, (r0, c0, r1, c1): (i32, i32, i32, i32)) -> Vec<Vec<Value>> {
        (r0..=r1)
            .map(|r| (c0..=c1).map(|c| wb.value(sheet, r, c)).collect())
            .collect()
    }

    /// 表1（Product=Apple の3件: East 10・50 / West 20、数量 1・5 / 2）の保存値。
    fn table1_saved() -> Vec<Vec<Value>> {
        vec![
            vec![
                vt("Row Labels"),
                vt("Sum of Sales"),
                vt("Count of Sales"),
                vt("Average of Qty"),
                vt("Max of Sales"),
                vt("Min of Sales"),
            ],
            vec![vt("East"), vn(60.0), vn(2.0), vn(3.0), vn(50.0), vn(10.0)],
            vec![vt("West"), vn(20.0), vn(1.0), vn(2.0), vn(20.0), vn(20.0)],
            // 平均は全体の合計÷件数 (1+2+5)/3。East と West の平均の平均 2.5 ではない
            vec![
                vt("Grand Total"),
                vn(80.0),
                vn(3.0),
                vn(8.0 / 3.0),
                vn(50.0),
                vn(10.0),
            ],
        ]
    }

    #[test]
    fn pivot_grid_matches_the_saved_output_of_both_tables() {
        let wb = open_xlsx_bytes(&fixture()).expect("開けない");
        let p = wb.pivots(1);
        let g = pivot_grid(&p[0]).expect("集計できない");
        assert_eq!(g.cells, table1_saved());
        assert_eq!(g.cells, area(&wb, 1, p[0].location));
        assert_eq!(
            (g.first_header_row, g.first_data_row, g.first_data_col),
            (0, 1, 1)
        );
        assert_eq!(g.pages, vec![("Product".to_string(), vt("Apple"))]);
        assert_eq!(
            area(&wb, 1, (1, 1, 1, 2)),
            vec![vec![vt("Product"), vt("Apple")]]
        );
        // 表2: 地域の West を隠す → East の数量だけ。Apple 1+5、Pear 3
        let g = pivot_grid(&p[1]).expect("集計できない");
        let want = vec![
            vec![vt("行ラベル"), vt("Sum of Qty")],
            vec![vt("Apple"), vn(6.0)],
            vec![vt("Pear"), vn(3.0)],
            vec![vt("総計"), vn(9.0)],
        ];
        assert_eq!(g.cells, want);
        assert_eq!(g.cells, area(&wb, 1, p[1].location));
        assert_eq!(
            (g.first_header_row, g.first_data_row, g.first_data_col),
            (1, 1, 1)
        );
        assert!(g.pages.is_empty());
    }

    #[test]
    fn pivot_refresh_with_unchanged_data_changes_nothing_and_saves() {
        let orig = fixture();
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        let before = wb.pivots(1).to_vec();
        let a = wb
            .apply(Edit::RefreshPivot { sheet: 1, index: 1 })
            .expect("更新できない");
        assert_eq!(a.cells, vec![]);
        assert_eq!(wb.pivots(1), before.as_slice());
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        assert_eq!(changed(&orig, &out), Vec::<String>::new());
    }

    #[test]
    fn pivot_refresh_reads_the_source_again_and_undoes_in_one_step() {
        let orig = fixture();
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        let before = wb.pivots(1).to_vec();
        // Data!C2（East・Apple の売上 10）を 99 に
        wb.set_input(0, 2, 3, "99").expect("入力できない");
        // 更新前は保存された値のまま
        assert_eq!(area(&wb, 1, (3, 1, 6, 6)), table1_saved());
        wb.apply(Edit::RefreshPivot { sheet: 1, index: 0 })
            .expect("更新できない");
        // 手で計算: East の Apple は 99・50 → 合計 149・個数 2・数量の平均 (1+5)/2=3・最大 99・最小 50
        // 総計は 99+20+50=169・3 件・(1+2+5)/3・最大 99・最小 20
        let mut want = table1_saved();
        want[1] = vec![vt("East"), vn(149.0), vn(2.0), vn(3.0), vn(99.0), vn(50.0)];
        want[3] = vec![
            vt("Grand Total"),
            vn(169.0),
            vn(3.0),
            vn(8.0 / 3.0),
            vn(99.0),
            vn(20.0),
        ];
        assert_eq!(area(&wb, 1, (3, 1, 6, 6)), want);
        // 同じキャッシュの表2も作り直したキャッシュを使う（数量は変わらないので値は同じ）
        let p = wb.pivots(1);
        assert!(Arc::ptr_eq(&p[0].cache, &p[1].cache));
        assert_eq!(p[0].cache.records[0][2], n(99.0));
        assert_eq!(
            area(&wb, 1, (4, 9, 6, 9)),
            vec![vec![vn(6.0)], vec![vn(3.0)], vec![vn(9.0)]]
        );
        // 更新したピボットは、キャッシュとそれを使う表を書き直して保存できる（SH-M5-1f）
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        dump("pivot_refresh.xlsx", &out);
        assert_eq!(
            changed(&orig, &out),
            vec![
                "/xl/pivotCache/pivotCacheDefinition1.xml",
                RECORDS,
                "/xl/pivotTables/pivotTable1.xml",
                "/xl/pivotTables/pivotTable2.xml",
                "/xl/worksheets/sheet1.xml",
                "/xl/worksheets/sheet2.xml",
            ]
        );
        let again = open_xlsx_bytes(&out).expect("開けない");
        assert_eq!(again.warnings(), Vec::<String>::new());
        assert_eq!(again.pivots(1), wb.pivots(1));
        let def = part_text(&out, "/xl/pivotCache/pivotCacheDefinition1.xml");
        // 計算フィールドは元の要素のまま、売上は共有項目に並べずレコードに値を書く
        assert!(
            def.contains(
                r#"<cacheField name="Bonus" numFmtId="0" formula="Sales*2" databaseField="0"/>"#
            ),
            "{def}"
        );
        assert!(
            def.contains(r#"<cacheField name="Sales" numFmtId="0"><sharedItems containsSemiMixedTypes="0" containsString="0" containsNumber="1" containsInteger="1" minValue="20" maxValue="99"/></cacheField>"#),
            "{def}"
        );
        let rec = part_text(&out, RECORDS);
        assert!(
            rec.contains(r#"count="5"><r><x v="0"/><x v="0"/><n v="99"/><x v="0"/></r>"#),
            "{rec}"
        );
        // 1歩で戻る（セルもピボットも）
        wb.undo().expect("戻せない");
        assert_eq!(area(&wb, 1, (3, 1, 6, 6)), table1_saved());
        assert_eq!(wb.pivots(1), before.as_slice());
        wb.redo().expect("やり直せない");
        assert_eq!(area(&wb, 1, (3, 1, 6, 6)), want);
        wb.undo().expect("戻せない");
        wb.undo().expect("戻せない");
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できる");
        assert_eq!(changed(&orig, &out), Vec::<String>::new());
    }

    fn sum_qty() -> DataField {
        DataField {
            name: "Sum of Qty".into(),
            field: 3,
            subtotal: Subtotal::Sum,
        }
    }

    #[test]
    fn pivot_set_fields_rebuilds_output_and_clears_the_old_cells() {
        let orig = fixture();
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        let before = wb.pivots(1).to_vec();
        let edit = Edit::SetPivotFields {
            sheet: 1,
            index: 1,
            rows: vec![AxisField::Field(0)],
            cols: vec![],
            pages: vec![],
            data: vec![sum_qty()],
        };
        wb.apply(edit).expect("差し替えられない");
        // 行=地域。West は隠したまま → East の数量 1+3+5=9 だけ。古い出力の6行目は消える
        let want = vec![
            vec![vt("行ラベル"), vt("Sum of Qty")],
            vec![vt("East"), vn(9.0)],
            vec![vt("総計"), vn(9.0)],
            vec![E, E],
        ];
        assert_eq!(area(&wb, 1, (3, 8, 6, 9)), want);
        let p = &wb.pivots(1)[1];
        assert_eq!(p.location, (3, 8, 5, 9));
        assert_eq!(p.rows, vec![AxisField::Field(0)]);
        // 表2だけ書き直す（キャッシュは中身が同じで refreshOnLoad も付いているので元のまま）
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        assert_eq!(
            changed(&orig, &out),
            vec![
                "/xl/pivotTables/pivotTable2.xml",
                "/xl/worksheets/sheet2.xml"
            ]
        );
        let again = open_xlsx_bytes(&out).expect("開けない");
        assert_eq!(again.pivots(1), wb.pivots(1));
        assert_eq!(
            pivot_grid(&again.pivots(1)[1]).expect("集計できない").cells,
            want[..3].to_vec()
        );
        let xml = part_text(&out, "/xl/pivotTables/pivotTable2.xml");
        let want_xml = concat!(
            r#"<location ref="H3:I5" firstHeaderRow="1" firstDataRow="1" firstDataCol="1"/>"#,
            r#"<pivotFields count="5"><pivotField showAll="0" axis="axisRow"><items count="3"><item x="0"/><item x="1" h="1"/><item t="default"/></items></pivotField>"#,
            r#"<pivotField showAll="0"><items count="3"><item x="0"/><item x="1"/><item t="default"/></items></pivotField>"#,
            r#"<pivotField showAll="0"/><pivotField showAll="0" dataField="1"/><pivotField showAll="0" defaultSubtotal="0"/></pivotFields>"#,
            r#"<rowFields count="1"><field x="0"/></rowFields>"#,
            r#"<dataFields count="1"><dataField name="Sum of Qty" fld="3" baseField="0" baseItem="0" subtotal="sum"/></dataFields></pivotTableDefinition>"#,
        );
        assert!(xml.ends_with(want_xml), "{xml}");
        wb.undo().expect("戻せない");
        assert_eq!(wb.pivots(1), before.as_slice());
        assert_eq!(area(&wb, 1, (6, 8, 6, 9)), vec![vec![vt("総計"), vn(9.0)]]);
        assert!(save_xlsx_preserving(&orig, &wb).is_ok());
    }

    #[test]
    fn pivot_set_fields_puts_values_on_columns_and_writes_the_filter() {
        let mut wb = open_xlsx_bytes(&fixture()).expect("開けない");
        let sum_sales = DataField {
            name: "Sum of Sales".into(),
            field: 2,
            subtotal: Subtotal::Sum,
        };
        // 表2（H3）: フィルター=地域(すべて) を足すと上の H1:I1 に出る。値2つで「Σ 値」は列の最後に
        let edit = Edit::SetPivotFields {
            sheet: 1,
            index: 1,
            rows: vec![AxisField::Field(1)],
            cols: vec![],
            pages: vec![PageField {
                field: 0,
                item: None,
            }],
            data: vec![sum_qty(), sum_sales],
        };
        wb.apply(edit).expect("差し替えられない");
        let p = &wb.pivots(1)[1];
        assert_eq!(p.cols, vec![AxisField::Values]);
        assert_eq!(
            area(&wb, 1, (1, 8, 1, 9)),
            vec![vec![vt("Region"), vt("(すべて)")]]
        );
        // West は隠したまま: Apple 数量 1+5・売上 10+50、Pear 3・30
        let want = vec![
            vec![vt("行ラベル"), vt("Sum of Qty"), vt("Sum of Sales")],
            vec![vt("Apple"), vn(6.0), vn(60.0)],
            vec![vt("Pear"), vn(3.0), vn(30.0)],
            vec![vt("総計"), vn(9.0), vn(90.0)],
        ];
        assert_eq!(area(&wb, 1, (3, 8, 6, 10)), want);
        assert_eq!(p.location, (3, 8, 6, 10));
        let first = (p.first_header_row, p.first_data_row, p.first_data_col);
        assert_eq!(first, (0, 1, 1));
        // フィルター・列の「Σ 値」を足した表を保存して読み直す
        let out = save_xlsx_preserving(&fixture(), &wb).expect("保存できない");
        dump("pivot_fields.xlsx", &out);
        let again = open_xlsx_bytes(&out).expect("開けない");
        assert_eq!(again.pivots(1), wb.pivots(1));
        let xml = part_text(&out, "/xl/pivotTables/pivotTable2.xml");
        for want in [
            r#"<location ref="H3:J6" firstHeaderRow="0" firstDataRow="1" firstDataCol="1" rowPageCount="1" colPageCount="1"/>"#,
            r#"<colFields count="1"><field x="-2"/></colFields><pageFields count="1"><pageField fld="0" hier="-1"/></pageFields>"#,
            r#"<pivotField showAll="0" dataField="1"/>"#,
        ] {
            assert!(xml.contains(want), "{xml}");
        }
    }

    fn part_text(bytes: &[u8], name: &str) -> String {
        let p = parts(bytes);
        String::from_utf8(p.get(name).cloned().unwrap_or_default()).expect("UTF-8 でない")
    }

    /// `PPEW_DUMP_TMP` があれば保存したファイルを書き出す（openpyxl で開けるか確かめる用）。
    fn dump(name: &str, bytes: &[u8]) {
        if let Some(d) = std::env::var_os("PPEW_DUMP_TMP") {
            std::fs::write(std::path::Path::new(&d).join(name), bytes).expect("書き出せない");
        }
    }

    #[test]
    fn pivot_refresh_with_a_new_item_appends_it_to_the_shared_items() {
        let orig = fixture();
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        // Data!A5（West・Pear）を North に
        wb.set_input(0, 5, 1, "North").expect("入力できない");
        wb.apply(Edit::RefreshPivot { sheet: 1, index: 0 })
            .expect("更新できない");
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        dump("pivot_new_item.xlsx", &out);
        let again = open_xlsx_bytes(&out).expect("開けない");
        assert_eq!(again.warnings(), Vec::<String>::new());
        // 元の East・West の番号は変えず、North を後ろに足す
        let c = &again.pivots(1)[0].cache;
        assert_eq!(c.fields[0].items, vec![t("East"), t("West"), t("North")]);
        assert_eq!(c.records[3][0], t("North"));
        let def = part_text(&out, "/xl/pivotCache/pivotCacheDefinition1.xml");
        assert!(
            def.contains(
                r#"<sharedItems count="3"><s v="East"/><s v="West"/><s v="North"/></sharedItems>"#
            ),
            "{def}"
        );
        // 表1の行（地域）の並びは元の East・West の後ろに North
        let xml = part_text(&out, "/xl/pivotTables/pivotTable1.xml");
        assert!(
            xml.contains(r#"<items count="4"><item x="0"/><item x="1"/><item x="2"/><item t="default"/></items>"#),
            "{xml}"
        );
        // セルと読み直した集計が同じ
        for (k, p) in again.pivots(1).iter().enumerate() {
            let g = pivot_grid(p).expect("集計できない");
            let (r0, c0, r1, c1) = p.location;
            assert_eq!(area(&again, 1, (r0, c0, r1, c1)), g.cells, "表{k}");
        }
    }

    #[test]
    fn pivot_filter_item_is_written_as_the_position_in_the_items() {
        // 表2の地域の並びを West・East にした見本（item は並びの位置）
        let orig = with_part(
            "/xl/pivotTables/pivotTable2.xml",
            concat!(
                r#"<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable2" cacheId="1" dataCaption="Values" dataPosition="0">"#,
                r#"<location ref="H3:I6" firstHeaderRow="1" firstDataRow="1" firstDataCol="1"/>"#,
                r#"<pivotFields count="5"><pivotField showAll="0"><items count="3"><item x="1"/><item x="0"/><item t="default"/></items></pivotField><pivotField axis="axisRow" showAll="0"><items count="3"><item x="0"/><item x="1"/><item t="default"/></items></pivotField>"#,
                r#"<pivotField showAll="0"/><pivotField dataField="1" showAll="0"/><pivotField showAll="0" defaultSubtotal="0"/></pivotFields>"#,
                r#"<rowFields count="1"><field x="1"/></rowFields><rowItems count="1"><i/></rowItems>"#,
                r#"<dataFields count="1"><dataField name="Sum of Qty" fld="3" baseField="0" baseItem="0"/></dataFields><pivotTableStyleInfo name="PivotStyleLight16"/></pivotTableDefinition>"#,
            ),
        );
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        assert_eq!(wb.pivots(1)[1].order[0], vec![1, 0]);
        let east = PageField {
            field: 0,
            item: Some(0),
        };
        let edit = Edit::SetPivotFields {
            sheet: 1,
            index: 1,
            rows: vec![AxisField::Field(1)],
            cols: vec![],
            pages: vec![east],
            data: vec![sum_qty()],
        };
        wb.apply(edit).expect("差し替えられない");
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        let xml = part_text(&out, "/xl/pivotTables/pivotTable2.xml");
        // East（共有項目 0）は並びの2番目 → item="1"。rowItems は外し、スタイルは残す。
        // 値が1つなので dataPosition は外す
        assert!(
            xml.contains(
                r#"<items count="3"><item x="1"/><item x="0"/><item t="default"/></items>"#
            ),
            "{xml}"
        );
        assert!(
            xml.contains(
                r#"<pageFields count="1"><pageField fld="0" item="1" hier="-1"/></pageFields>"#
            ),
            "{xml}"
        );
        assert!(
            !xml.contains("rowItems") && !xml.contains("dataPosition"),
            "{xml}"
        );
        assert!(xml.contains(r#"<pivotTableStyleInfo name="PivotStyleLight16"/>"#));
        let again = open_xlsx_bytes(&out).expect("開けない");
        assert_eq!(again.pivots(1)[1].pages, vec![east]);
        assert_eq!(again.pivots(1), wb.pivots(1));
    }

    #[test]
    fn pivot_change_with_inserted_rows_is_still_refused_on_save() {
        let orig = fixture();
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        let edit = Edit::SetPivotFields {
            sheet: 1,
            index: 1,
            rows: vec![AxisField::Field(0)],
            cols: vec![],
            pages: vec![],
            data: vec![sum_qty()],
        };
        wb.apply(edit).expect("差し替えられない");
        wb.apply(Edit::InsertRows {
            sheet: 0,
            at: 10,
            count: 1,
        })
        .expect("挿入できない");
        match save_xlsx_preserving(&orig, &wb) {
            Err(SaveError::Unsupported(m)) => assert!(m.contains("ピボットテーブル"), "{m}"),
            other => panic!("断るはず: {:?}", other.map(|_| ())),
        }
        wb.undo().expect("戻せない");
        assert!(save_xlsx_preserving(&orig, &wb).is_ok());
    }

    const CACHE: &str = "/xl/pivotCache/pivotCacheDefinition1.xml";

    /// 見本の部品 `name` の `from` を `to` に替えた .xlsx。
    fn with_edit(name: &str, from: &str, to: &str) -> Vec<u8> {
        let xml = part_text(&fixture(), name);
        assert!(xml.contains(from), "{from}");
        with_part(name, &xml.replacen(from, to, 1))
    }

    /// 表2の行を `rows` にする。
    fn table2_rows(rows: Vec<AxisField>) -> Edit {
        Edit::SetPivotFields {
            sheet: 1,
            index: 1,
            rows,
            cols: vec![],
            pages: vec![],
            data: vec![sum_qty()],
        }
    }

    #[test]
    fn pivot_cache_without_refresh_on_load_gets_only_the_flag() {
        let orig = with_edit(CACHE, r#" refreshOnLoad="1""#, "");
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        wb.apply(table2_rows(vec![AxisField::Field(0)]))
            .expect("差し替えられない");
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        assert_eq!(
            changed(&orig, &out),
            vec![
                CACHE,
                "/xl/pivotTables/pivotTable2.xml",
                "/xl/worksheets/sheet2.xml"
            ]
        );
        // 根の開始タグに足すだけで、フィールドは元のバイトのまま
        let (a, b) = (part_text(&orig, CACHE), part_text(&out, CACHE));
        let tail = |s: &str| s[s.find("<cacheSource").unwrap_or(0)..].to_string();
        assert_eq!(tail(&a), tail(&b));
        assert!(b.contains(r#"recordCount="5" refreshOnLoad="1">"#), "{b}");
    }

    #[test]
    fn pivot_numeric_field_put_on_rows_gets_its_shared_items_listed() {
        let orig = fixture();
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        // 売上（共有項目を並べていない数値のフィールド）を行に
        wb.apply(table2_rows(vec![AxisField::Field(2)]))
            .expect("差し替えられない");
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        dump("pivot_numeric_rows.xlsx", &out);
        let def = part_text(&out, CACHE);
        assert!(
            def.contains(r#"<cacheField name="Sales" numFmtId="0"><sharedItems containsSemiMixedTypes="0" containsString="0" containsNumber="1" containsInteger="1" minValue="10" maxValue="50" count="5"><n v="10"/><n v="20"/><n v="30"/><n v="40"/><n v="50"/></sharedItems></cacheField>"#),
            "{def}"
        );
        let rec = part_text(&out, RECORDS);
        assert!(
            rec.contains(r#"<r><x v="1"/><x v="1"/><x v="3"/><x v="3"/></r>"#),
            "{rec}"
        );
        let again = open_xlsx_bytes(&out).expect("開けない");
        assert_eq!(again.warnings(), Vec::<String>::new());
        let p = &again.pivots(1)[1];
        assert_eq!(p.rows, vec![AxisField::Field(2)]);
        let (r0, c0, r1, c1) = p.location;
        let g = pivot_grid(p).expect("集計できない");
        assert_eq!(area(&again, 1, (r0, c0, r1, c1)), g.cells);
        // East（West は隠したまま）の売上 10・30・50 の行
        assert_eq!(g.cells.len(), 5);
    }

    #[test]
    fn pivot_grouped_cache_is_refused_even_for_a_table_only_change() {
        let orig = with_edit(
            CACHE,
            r#"<s v="West"/></sharedItems>"#,
            r#"<s v="West"/></sharedItems><fieldGroup base="0"><groupItems count="1"><s v="g"/></groupItems></fieldGroup>"#,
        );
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        wb.apply(table2_rows(vec![AxisField::Field(0)]))
            .expect("差し替えられない");
        match save_xlsx_preserving(&orig, &wb) {
            Err(SaveError::Unsupported(m)) => assert!(m.contains("グループ"), "{m}"),
            other => panic!("断るはず: {:?}", other.map(|_| ())),
        }
        wb.undo().expect("戻せない");
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できる");
        assert_eq!(changed(&orig, &out), Vec::<String>::new());
    }

    #[test]
    fn pivot_function_subtotal_items_are_kept() {
        let orig = with_edit(
            "/xl/pivotTables/pivotTable2.xml",
            r#"<pivotField axis="axisRow" showAll="0"><items count="3"><item x="0"/><item x="1"/><item t="default"/></items>"#,
            r#"<pivotField axis="axisRow" showAll="0" sumSubtotal="1"><items count="4"><item x="0"/><item x="1"/><item t="sum"/><item t="default"/></items>"#,
        );
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        wb.apply(table2_rows(vec![AxisField::Field(1), AxisField::Field(0)]))
            .expect("差し替えられない");
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        let xml = part_text(&out, "/xl/pivotTables/pivotTable2.xml");
        assert!(
            xml.contains(r#"<pivotField showAll="0" sumSubtotal="1" axis="axisRow"><items count="4"><item x="0"/><item x="1"/><item t="sum"/><item t="default"/></items></pivotField>"#),
            "{xml}"
        );
    }

    #[test]
    fn pivot_sheet_deleted_drops_its_tables_and_keeps_the_cache() {
        let orig = fixture();
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        wb.apply(Edit::DeleteSheet { sheet: 1 }).expect("消せない");
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        dump("pivot_sheet_deleted.xlsx", &out);
        let p = parts(&out);
        assert!(!p.contains_key("/xl/pivotTables/pivotTable1.xml"));
        assert!(!p.contains_key("/xl/pivotTables/pivotTable2.xml"));
        let def = "/xl/pivotCache/pivotCacheDefinition1.xml";
        assert_eq!(p.get(def), parts(&orig).get(def));
        let again = open_xlsx_bytes(&out).expect("開けない");
        assert_eq!(again.warnings(), Vec::<String>::new());
    }

    #[test]
    fn pivot_refuses_to_overwrite_data_or_another_pivot() {
        let mut wb = open_xlsx_bytes(&fixture()).expect("開けない");
        wb.set_input(1, 5, 10, "x").expect("入力できない");
        let before = wb.pivots(1).to_vec();
        // 表2 に列=地域を足すと J 列まで広がる（J5 に別のデータ）
        let edit = Edit::SetPivotFields {
            sheet: 1,
            index: 1,
            rows: vec![AxisField::Field(1)],
            cols: vec![AxisField::Field(0)],
            pages: vec![],
            data: vec![sum_qty()],
        };
        assert_eq!(
            wb.apply(edit),
            Err("ピボットテーブルを置く場所（Pivot!J5）に別のデータがあります。そのセルを空けてからやり直してください".to_string())
        );
        assert_eq!(wb.pivots(1), before.as_slice());
        assert_eq!(wb.value(1, 4, 9), vn(6.0));
        // 表1 に列=地域を足すと値5つ×(2地域+総計)=15列になり、H 列の表2 と重なる
        let edit = Edit::SetPivotFields {
            sheet: 1,
            index: 0,
            rows: vec![],
            cols: vec![AxisField::Field(0)],
            pages: before[0].pages.clone(),
            data: before[0].data.clone(),
        };
        assert_eq!(
            wb.apply(edit),
            Err("ピボットテーブルは別のピボットテーブルと重ねられません".to_string())
        );
        assert_eq!(wb.pivots(1), before.as_slice());
        assert!(!wb.can_redo());
    }

    #[test]
    fn pivot_refresh_refuses_a_blank_header_and_a_missing_used_column() {
        let mut wb = open_xlsx_bytes(&fixture()).expect("開けない");
        wb.set_input(0, 1, 2, "").expect("入力できない");
        let r = wb.apply(Edit::RefreshPivot { sheet: 1, index: 0 });
        assert!(r.is_err_and(|e| e.contains("フィールド名が正しくありません")));
        // 見出しの名前を変えると、表1 のフィルターに置いた Product が見つからない
        wb.set_input(0, 1, 2, "Item").expect("入力できない");
        let r = wb.apply(Edit::RefreshPivot { sheet: 1, index: 0 });
        assert_eq!(
            r,
            Err("元のデータに「Product」の列が無いため更新できません".to_string())
        );
    }

    #[test]
    fn pivot_is_refused_after_inserting_or_deleting_rows() {
        let mut wb = open_xlsx_bytes(&fixture()).expect("開けない");
        // Pivot シートの2行目を消すと表は上にずれるが location はまだずらさない
        wb.apply(Edit::DeleteRows {
            sheet: 1,
            at: 2,
            count: 1,
        })
        .expect("消せない");
        let (cells, before) = (area(&wb, 1, (1, 1, 6, 9)), wb.pivots(1).to_vec());
        assert_eq!(
            wb.apply(Edit::RefreshPivot { sheet: 1, index: 0 }),
            Err("行・列の挿入・削除の後はピボットテーブルを作成・更新・変更できません。元に戻すとできます".to_string())
        );
        assert_eq!(area(&wb, 1, (1, 1, 6, 9)), cells);
        assert_eq!(wb.pivots(1), before.as_slice());
        wb.undo().expect("戻せない");
        assert!(wb.apply(Edit::RefreshPivot { sheet: 1, index: 0 }).is_ok());
    }

    #[test]
    fn pivot_aggregation_is_linear_in_records() {
        // 10 万件・行 100 項目 × 列 10 項目。O(件数) なら一瞬（目安 2 秒未満、デバッグビルドでも）
        let fields = ["A", "B", "V"].map(|n| CacheField {
            name: n.into(),
            items: vec![],
        });
        let records: Vec<Vec<CacheValue>> = (0..100_000)
            .map(|i| vec![n((i % 100) as f64), n((i / 100 % 10) as f64), n(1.0)])
            .collect();
        let t = PivotTable {
            part: "p".into(),
            name: "P".into(),
            location: (1, 1, 1, 1),
            first_header_row: 0,
            first_data_row: 0,
            first_data_col: 0,
            rows: vec![AxisField::Field(0)],
            cols: vec![AxisField::Field(1)],
            pages: vec![],
            data: vec![DataField {
                name: "S".into(),
                field: 2,
                subtotal: Subtotal::Sum,
            }],
            hidden: vec![vec![]; 3],
            order: vec![vec![]; 3],
            subtotals: vec![true; 3],
            layout: PivotLayout::default(),
            cache: Arc::new(PivotCache {
                part: "c".into(),
                source: CacheSource::Other(String::new()),
                fields: fields.to_vec(),
                records,
            }),
        };
        let start = std::time::Instant::now();
        let g = pivot_grid(&t).expect("集計できない");
        let took = start.elapsed();
        // 各枠 100 件、行の総計 1000 件、全体 100000 件
        assert_eq!(g.cells.len(), 2 + 100 + 1);
        assert_eq!(g.cells[2][1], vn(100.0));
        assert_eq!(g.cells[2][11], vn(1000.0));
        assert_eq!(g.cells[102][11], vn(100_000.0));
        assert!(took.as_secs_f64() < 2.0, "{took:?}");
    }

    fn sum_sales() -> DataField {
        DataField {
            name: "合計 / Sales".into(),
            field: 2,
            subtotal: Subtotal::Sum,
        }
    }

    /// Data!A1:D6 から 行=Region・列=Product・値=Sales の合計 を `dest` に作る。
    fn add_region_by_product(dest: PivotDest) -> Edit {
        Edit::AddPivot {
            source_sheet: 0,
            source: (1, 1, 6, 4),
            dest,
            rows: vec![AxisField::Field(0)],
            cols: vec![AxisField::Field(1)],
            pages: vec![],
            data: vec![sum_sales()],
        }
    }

    /// 手で計算: East は Apple 10+50=60・Pear 30、West は Apple 20・Pear 40。
    fn region_by_product() -> Vec<Vec<Value>> {
        vec![
            vec![vt("合計 / Sales"), vt("列ラベル"), E, E],
            vec![vt("行ラベル"), vt("Apple"), vt("Pear"), vt("総計")],
            vec![vt("East"), vn(60.0), vn(30.0), vn(90.0)],
            vec![vt("West"), vn(20.0), vn(40.0), vn(60.0)],
            vec![vt("総計"), vn(80.0), vn(70.0), vn(150.0)],
        ]
    }

    /// 作ったばかりの表: 日付の行の見出しは数でなく日付（193）。
    #[test]
    fn pivot_new_table_labels_dates() {
        let mut wb = ppew_sml::new_workbook().unwrap();
        for (r, row) in [
            ["日付", "品", "数"],
            ["2026/1/6", "りんご", "2"],
            ["2026/1/5", "みかん", "3"],
        ]
        .into_iter()
        .enumerate()
        {
            for (c, v) in row.into_iter().enumerate() {
                wb.set_input(0, r as i32 + 1, c as i32 + 1, v).unwrap();
            }
        }
        wb.apply(Edit::AddPivot {
            source_sheet: 0,
            source: (1, 1, 3, 3),
            dest: PivotDest::Cell {
                sheet: 0,
                row: 3,
                col: 6,
            },
            rows: vec![AxisField::Field(0)],
            cols: vec![],
            pages: vec![],
            data: vec![DataField {
                name: "合計 / 数".into(),
                field: 2,
                subtotal: Subtotal::Sum,
            }],
        })
        .unwrap();
        assert_eq!(wb.value(0, 4, 6), vt("2026/1/5"));
        assert_eq!(wb.value(0, 5, 6), vt("2026/1/6"));
    }

    /// 作ったばかりの表でも、文字の列はフィルターの項目を持つ。数の列は持たない（65）。
    #[test]
    fn pivot_new_table_lists_text_items() {
        let mut wb = ppew_sml::new_workbook().unwrap();
        for (r, row) in [["品", "数"], ["りんご", "2"], ["みかん", "3"]]
            .into_iter()
            .enumerate()
        {
            for (c, v) in row.into_iter().enumerate() {
                wb.set_input(0, r as i32 + 1, c as i32 + 1, v).unwrap();
            }
        }
        wb.apply(Edit::AddPivot {
            source_sheet: 0,
            source: (1, 1, 3, 2),
            dest: PivotDest::Cell {
                sheet: 0,
                row: 3,
                col: 6,
            },
            rows: vec![],
            cols: vec![],
            pages: vec![],
            data: vec![],
        })
        .unwrap();
        let items = [t("りんご"), t("みかん")];
        assert_eq!(wb.pivots(0)[0].cache.fields[0].items, items);
        assert_eq!(wb.pivots(0)[0].cache.fields[1].items, []);
        let back = open_xlsx_bytes(&ppew_sml::save_xlsx_new(&wb).unwrap()).unwrap();
        assert_eq!(back.pivots(0)[0].cache.fields[0].items, items);
    }

    #[test]
    fn pivot_add_in_a_cell_builds_cache_and_output_and_undoes_in_one_step() {
        let orig = fixture();
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        let before = (wb.pivots(0).to_vec(), wb.pivots(1).to_vec());
        let a = wb
            .apply(add_region_by_product(PivotDest::Cell {
                sheet: 0,
                row: 3,
                col: 6,
            }))
            .expect("作れない");
        assert!(!a.sheets);
        // Data!F3:I7
        assert_eq!(area(&wb, 0, (3, 6, 7, 9)), region_by_product());
        assert_eq!(a.cells.len(), 18);
        let p = &wb.pivots(0)[0];
        assert_eq!(p.name, "ピボットテーブル1");
        // 既存の部品名（pivotTable1・2、pivotCacheDefinition1）と重ならない
        assert_eq!(p.part, "/xl/pivotTables/pivotTable3.xml");
        assert_eq!(p.cache.part, "/xl/pivotCache/pivotCacheDefinition2.xml");
        let src = CacheSource::Range {
            sheet: "Data".into(),
            range: "A1:D6".into(),
        };
        assert_eq!(p.cache.source, src);
        let names: Vec<&str> = p.cache.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["Region", "Product", "Sales", "Qty"]);
        assert_eq!(
            p.cache.records[4],
            vec![t("East"), t("Apple"), n(50.0), n(5.0)]
        );
        assert_eq!(p.location, (3, 6, 7, 9));
        let first = (p.first_header_row, p.first_data_row, p.first_data_col);
        assert_eq!(first, (1, 2, 1));
        assert_eq!(p.hidden, vec![Vec::<u32>::new(); 4]);
        assert_eq!(p.subtotals, vec![true; 4]);
        // 作ったピボットは保存できる（中身は pivot_added_in_a_cell_is_saved_and_reads_back）
        assert!(save_xlsx_preserving(&orig, &wb).is_ok());
        // 1歩で戻る（セルもピボットも）
        wb.undo().expect("戻せない");
        assert_eq!(area(&wb, 0, (3, 6, 7, 9)), vec![vec![E; 4]; 5]);
        assert_eq!((wb.pivots(0).to_vec(), wb.pivots(1).to_vec()), before);
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できる");
        assert_eq!(changed(&orig, &out), Vec::<String>::new());
        wb.redo().expect("やり直せない");
        assert_eq!(area(&wb, 0, (3, 6, 7, 9)), region_by_product());
    }

    #[test]
    fn pivot_add_on_a_new_sheet_adds_the_sheet_in_the_same_step() {
        let orig = fixture();
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        let pivot1 = wb.pivots(1).to_vec();
        // Excel と同じく元のデータのシートの前に足す
        let a = wb
            .apply(add_region_by_product(PivotDest::NewSheet {
                at: 0,
                name: None,
            }))
            .expect("作れない");
        assert!(a.sheets);
        assert_eq!(a.structure, Some(0));
        assert_eq!(wb.sheet_names(), vec!["Sheet1", "Data", "Pivot"]);
        // A3 に置く（1・2行目は空）
        assert_eq!(area(&wb, 0, (3, 1, 7, 4)), region_by_product());
        assert_eq!(area(&wb, 0, (1, 1, 2, 4)), vec![vec![E; 4]; 2]);
        assert_eq!(wb.pivots(0)[0].location, (3, 1, 7, 4));
        assert_eq!(wb.pivots(2), pivot1.as_slice());
        // 元に戻すでシートもピボットも消える
        wb.undo().expect("戻せない");
        assert_eq!(wb.sheet_names(), vec!["Data", "Pivot"]);
        assert!(wb.pivots(0).is_empty());
        assert_eq!(wb.pivots(1), pivot1.as_slice());
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できる");
        assert_eq!(changed(&orig, &out), Vec::<String>::new());
        wb.redo().expect("やり直せない");
        assert_eq!(wb.sheet_names(), vec!["Sheet1", "Data", "Pivot"]);
        assert_eq!(area(&wb, 0, (3, 1, 7, 4)), region_by_product());
    }

    #[test]
    fn pivot_add_on_a_new_sheet_moves_down_for_two_filters() {
        let mut wb = open_xlsx_bytes(&fixture()).expect("開けない");
        let pg = |field| PageField { field, item: None };
        let edit = Edit::AddPivot {
            source_sheet: 0,
            source: (1, 1, 6, 4),
            dest: PivotDest::NewSheet {
                at: 2,
                name: Some("集計".into()),
            },
            rows: vec![],
            cols: vec![],
            pages: vec![pg(0), pg(1)],
            data: vec![sum_sales()],
        };
        wb.apply(edit).expect("作れない");
        assert_eq!(wb.sheet_names(), vec!["Data", "Pivot", "集計"]);
        // フィルター2つは1・2行目、3行目を空けて4行目から表
        assert_eq!(
            area(&wb, 2, (1, 1, 5, 2)),
            vec![
                vec![vt("Region"), vt("(すべて)")],
                vec![vt("Product"), vt("(すべて)")],
                vec![E, E],
                // 行のフィールドが無くても行ラベルの列を空けて出す（pivot_grid の今の形）
                vec![E, vt("合計 / Sales")],
                vec![E, vn(150.0)],
            ]
        );
        assert_eq!(wb.pivots(2)[0].location.0, 4);
    }

    #[test]
    fn pivot_add_refuses_overlap_data_blank_header_and_bad_fields() {
        let mut wb = open_xlsx_bytes(&fixture()).expect("開けない");
        let cells = area(&wb, 0, (1, 1, 6, 9));
        let at = |sheet, row, col| add_region_by_product(PivotDest::Cell { sheet, row, col });
        // 元のデータに掛かる
        assert_eq!(
            wb.apply(at(0, 3, 2)),
            Err("ピボットテーブルを置く場所（Data!B3）に別のデータがあります。そのセルを空けてからやり直してください".to_string())
        );
        // 既存の表（Pivot!A3:F6）に重なる
        assert_eq!(
            wb.apply(at(1, 6, 1)),
            Err("ピボットテーブルは別のピボットテーブルと重ねられません".to_string())
        );
        // 無いシート・範囲の外
        assert_eq!(
            wb.apply(at(5, 1, 1)),
            Err("ピボットテーブルを置くシートがありません".to_string())
        );
        assert_eq!(
            wb.apply(at(0, 0, 6)),
            Err("ピボットテーブルを置く場所が正しくありません".to_string())
        );
        let bad_range = Edit::AddPivot {
            source_sheet: 0,
            source: (2, 1, 1, 4),
            dest: PivotDest::Cell {
                sheet: 0,
                row: 3,
                col: 6,
            },
            rows: vec![],
            cols: vec![],
            pages: vec![],
            data: vec![],
        };
        assert_eq!(
            wb.apply(bad_range),
            Err("元のデータの範囲が正しくありません".to_string())
        );
        // 同じフィールドを行と列に（新しいシートは足されない）
        let dup = Edit::AddPivot {
            source_sheet: 0,
            source: (1, 1, 6, 4),
            dest: PivotDest::NewSheet { at: 0, name: None },
            rows: vec![AxisField::Field(0)],
            cols: vec![AxisField::Field(0)],
            pages: vec![],
            data: vec![],
        };
        assert_eq!(wb.apply(dup), Err("そのフィールドはありません".to_string()));
        assert_eq!(wb.sheet_names(), vec!["Data", "Pivot"]);
        // 見出しが空
        wb.set_input(0, 1, 2, "").expect("入力できない");
        let r = wb.apply(add_region_by_product(PivotDest::NewSheet {
            at: 0,
            name: None,
        }));
        assert!(r.is_err_and(|e| e.contains("フィールド名が正しくありません")));
        assert_eq!(wb.sheet_names(), vec!["Data", "Pivot"]);
        wb.undo().expect("戻せない");
        assert_eq!(area(&wb, 0, (1, 1, 6, 9)), cells);
        assert!(wb.pivots(0).is_empty());
        assert!(!wb.can_undo());
    }

    #[test]
    fn pivot_add_is_refused_after_inserting_rows() {
        let mut wb = open_xlsx_bytes(&fixture()).expect("開けない");
        wb.apply(Edit::InsertRows {
            sheet: 1,
            at: 2,
            count: 1,
        })
        .expect("挿入できない");
        assert_eq!(
            wb.apply(add_region_by_product(PivotDest::NewSheet {
                at: 0,
                name: None
            })),
            Err("行・列の挿入・削除の後はピボットテーブルを作成・更新・変更できません。元に戻すとできます".to_string())
        );
        assert_eq!(wb.sheet_names(), vec!["Data", "Pivot"]);
    }

    #[test]
    fn pivot_added_table_takes_set_fields_and_refresh() {
        let mut wb = open_xlsx_bytes(&fixture()).expect("開けない");
        let pivot1 = area(&wb, 1, (1, 1, 6, 9));
        let at = |row| PivotDest::Cell {
            sheet: 0,
            row,
            col: 6,
        };
        wb.apply(add_region_by_product(at(3))).expect("作れない");
        // 同じ範囲から2つ目（キャッシュも部品名も別）
        wb.apply(add_region_by_product(at(10))).expect("作れない");
        let p = wb.pivots(0);
        assert_eq!(p[1].name, "ピボットテーブル2");
        assert_eq!(p[1].part, "/xl/pivotTables/pivotTable4.xml");
        assert_eq!(p[1].cache.part, "/xl/pivotCache/pivotCacheDefinition3.xml");
        // 1つ目を 行=Product・値=Sales の合計 に
        wb.apply(Edit::SetPivotFields {
            sheet: 0,
            index: 0,
            rows: vec![AxisField::Field(1)],
            cols: vec![],
            pages: vec![],
            data: vec![sum_sales()],
        })
        .expect("差し替えられない");
        assert_eq!(
            area(&wb, 0, (3, 6, 7, 9)),
            vec![
                vec![vt("行ラベル"), vt("合計 / Sales"), E, E],
                vec![vt("Apple"), vn(80.0), E, E],
                vec![vt("Pear"), vn(70.0), E, E],
                vec![vt("総計"), vn(150.0), E, E],
                vec![E; 4],
            ]
        );
        // Data!C2（East・Apple の 10）を 99 に → 1つ目を更新: Apple 99+20+50=169・総計 239
        wb.set_input(0, 2, 3, "99").expect("入力できない");
        wb.apply(Edit::RefreshPivot { sheet: 0, index: 0 })
            .expect("更新できない");
        assert_eq!(
            area(&wb, 0, (4, 6, 6, 7)),
            vec![
                vec![vt("Apple"), vn(169.0)],
                vec![vt("Pear"), vn(70.0)],
                vec![vt("総計"), vn(239.0)],
            ]
        );
        // キャッシュが別の2つ目と、既存の Pivot シートの表は変わらない
        assert_eq!(area(&wb, 0, (10, 6, 14, 9)), region_by_product());
        assert_eq!(area(&wb, 1, (1, 1, 6, 9)), pivot1);
    }

    #[test]
    fn pivot_add_from_csv_is_kept_by_save_new() {
        let csv = b"Region,Sales\nEast,10\nWest,20\nEast,5\n";
        let (mut wb, _) = open_csv_bytes(csv, &CsvOptions::default()).expect("開けない");
        let edit = Edit::AddPivot {
            source_sheet: 0,
            source: (1, 1, 4, 2),
            dest: PivotDest::Cell {
                sheet: 0,
                row: 1,
                col: 4,
            },
            rows: vec![AxisField::Field(0)],
            cols: vec![],
            pages: vec![],
            data: vec![DataField {
                name: "合計 / Sales".into(),
                field: 1,
                subtotal: Subtotal::Sum,
            }],
        };
        wb.apply(edit).expect("作れない");
        // 手で計算: East 10+5=15・West 20・総計 35
        assert_eq!(
            area(&wb, 0, (1, 4, 4, 5)),
            vec![
                vec![vt("行ラベル"), vt("合計 / Sales")],
                vec![vt("East"), vn(15.0)],
                vec![vt("West"), vn(20.0)],
                vec![vt("総計"), vn(35.0)],
            ]
        );
        assert_eq!(wb.pivots(0)[0].part, "/xl/pivotTables/pivotTable1.xml");
        let back = open_xlsx_bytes(&save_xlsx_new(&wb).expect("保存")).expect("開き直せない");
        same_pivot(&back.pivots(0)[0], &wb.pivots(0)[0]);
        assert_eq!(area(&back, 0, (1, 4, 4, 5)), area(&wb, 0, (1, 4, 4, 5)));
        wb.undo().expect("戻せない");
        assert!(wb.pivots(0).is_empty());
        assert!(save_xlsx_new(&wb).is_ok());
    }

    #[test]
    fn pivot_add_refuses_a_source_over_the_limit() {
        let mut wb = open_xlsx_bytes(&fixture()).expect("開けない");
        let edit = Edit::AddPivot {
            source_sheet: 0,
            source: (1, 1, 1_048_576, 16_384),
            dest: PivotDest::NewSheet { at: 0, name: None },
            rows: vec![],
            cols: vec![],
            pages: vec![],
            data: vec![],
        };
        assert_eq!(
            wb.apply(edit),
            Err("元のデータが大きすぎるため作成できません".to_string())
        );
        assert_eq!(wb.sheet_names(), vec!["Data", "Pivot"]);
    }

    /// 保存したピボットを開き直したものが、メモリの表と同じ定義・同じ集計か（共有項目・並び・
    /// 見出しの既定値は読み直しで埋まるので構造体の == にしない）。
    fn same_pivot(a: &PivotTable, b: &PivotTable) {
        assert_eq!(a.name, b.name);
        assert_eq!(a.location, b.location);
        let first = |t: &PivotTable| (t.first_header_row, t.first_data_row, t.first_data_col);
        assert_eq!(first(a), first(b));
        assert_eq!(
            (&a.rows, &a.cols, &a.pages, &a.data),
            (&b.rows, &b.cols, &b.pages, &b.data)
        );
        assert_eq!(a.cache.source, b.cache.source);
        let names = |t: &PivotTable| -> Vec<String> {
            t.cache.fields.iter().map(|f| f.name.clone()).collect()
        };
        assert_eq!(names(a), names(b));
        assert_eq!(a.cache.records, b.cache.records);
        let ga = pivot_grid(a).expect("集計できない");
        let gb = pivot_grid(b).expect("集計できない");
        assert_eq!(ga.cells, gb.cells);
    }

    #[test]
    fn pivot_added_in_a_cell_is_saved_and_reads_back() {
        let orig = fixture();
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        wb.apply(add_region_by_product(PivotDest::Cell {
            sheet: 0,
            row: 3,
            col: 6,
        }))
        .expect("作れない");
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        dump("pivot_added_in_a_cell.xlsx", &out);
        assert_eq!(
            changed(&orig, &out),
            vec![
                "/[Content_Types].xml",
                "/xl/_rels/workbook.xml.rels",
                "/xl/pivotCache/_rels/pivotCacheDefinition2.xml.rels",
                "/xl/pivotCache/pivotCacheDefinition2.xml",
                "/xl/pivotCache/pivotCacheRecords2.xml",
                "/xl/pivotTables/_rels/pivotTable3.xml.rels",
                "/xl/pivotTables/pivotTable3.xml",
                "/xl/workbook.xml",
                "/xl/worksheets/_rels/sheet1.xml.rels",
                "/xl/worksheets/sheet1.xml",
            ]
        );
        // workbook.xml の cacheId と表の cacheId が合う。既存のキャッシュ（cacheId 1）はそのまま
        let book = part_text(&out, "/xl/workbook.xml");
        assert!(
            book.contains(r#"<pivotCaches><pivotCache cacheId="1" r:id="rId5"/><pivotCache xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" cacheId="2" r:id="rId6"/></pivotCaches>"#),
            "{book}"
        );
        let table = part_text(&out, "/xl/pivotTables/pivotTable3.xml");
        assert!(
            table.contains(r#"name="ピボットテーブル1" cacheId="2" dataCaption="値""#),
            "{table}"
        );
        assert!(
            table.contains(
                r#"<location ref="F3:I7" firstHeaderRow="1" firstDataRow="2" firstDataCol="1"/>"#
            ),
            "{table}"
        );
        let cache = part_text(&out, "/xl/pivotCache/pivotCacheDefinition2.xml");
        assert!(
            cache.contains(r#"refreshOnLoad="1""#)
                && cache.contains(r#"recordCount="5""#)
                && cache.contains(r#"<worksheetSource ref="A1:D6" sheet="Data"/>"#),
            "{cache}"
        );
        let again = open_xlsx_bytes(&out).expect("開けない");
        assert_eq!(again.warnings(), Vec::<String>::new());
        assert_eq!(again.pivots(0).len(), 1);
        same_pivot(&again.pivots(0)[0], &wb.pivots(0)[0]);
        assert_eq!(
            pivot_grid(&again.pivots(0)[0]).expect("集計できない").cells,
            region_by_product()
        );
        assert_eq!(again.pivots(0)[0].part, "/xl/pivotTables/pivotTable3.xml");
        // 既存の表は元のまま
        assert_eq!(
            again.pivots(1),
            open_xlsx_bytes(&orig).expect("開けない").pivots(1)
        );
        // 開き直した表は更新できる（元のデータは同じなので出力も同じ）
        let mut again = again;
        again
            .apply(Edit::RefreshPivot { sheet: 0, index: 0 })
            .expect("更新できない");
        assert_eq!(area(&again, 0, (3, 6, 7, 9)), region_by_product());
    }

    #[test]
    fn pivot_added_on_a_new_sheet_is_saved_and_reads_back() {
        let orig = fixture();
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        wb.apply(add_region_by_product(PivotDest::NewSheet {
            at: 0,
            name: None,
        }))
        .expect("作れない");
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        dump("pivot_added_on_a_new_sheet.xlsx", &out);
        let again = open_xlsx_bytes(&out).expect("開けない");
        assert_eq!(again.warnings(), Vec::<String>::new());
        assert_eq!(again.sheet_names(), vec!["Sheet1", "Data", "Pivot"]);
        assert_eq!(again.pivots(0).len(), 1);
        same_pivot(&again.pivots(0)[0], &wb.pivots(0)[0]);
        assert_eq!(again.pivots(0)[0].location, (3, 1, 7, 4));
        assert_eq!(area(&again, 0, (3, 1, 7, 4)), region_by_product());
        assert_eq!(
            again.pivots(2),
            open_xlsx_bytes(&orig).expect("開けない").pivots(1)
        );
    }

    #[test]
    fn pivot_two_added_tables_get_their_own_caches() {
        let orig = fixture();
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        for row in [3, 10] {
            wb.apply(add_region_by_product(PivotDest::Cell {
                sheet: 0,
                row,
                col: 6,
            }))
            .expect("作れない");
        }
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        let book = part_text(&out, "/xl/workbook.xml");
        assert!(book.contains(r#"cacheId="2" r:id="rId6"/>"#), "{book}");
        assert!(book.contains(r#"cacheId="3" r:id="rId7"/>"#), "{book}");
        let t4 = part_text(&out, "/xl/pivotTables/pivotTable4.xml");
        assert!(t4.contains(r#"cacheId="3""#), "{t4}");
        let again = open_xlsx_bytes(&out).expect("開けない");
        assert_eq!(again.pivots(0).len(), 2);
        for i in 0..2 {
            same_pivot(&again.pivots(0)[i], &wb.pivots(0)[i]);
        }
        assert_ne!(again.pivots(0)[0].cache.part, again.pivots(0)[1].cache.part);
    }

    #[test]
    fn pivot_added_after_its_sheet_was_deleted_takes_free_part_names() {
        let orig = fixture();
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        // Pivot シートを消すと表1・2は消え、メモリの番号は表1・キャッシュ1から取り直す
        wb.apply(Edit::DeleteSheet { sheet: 1 }).expect("消せない");
        wb.apply(add_region_by_product(PivotDest::Cell {
            sheet: 0,
            row: 3,
            col: 6,
        }))
        .expect("作れない");
        assert_eq!(wb.pivots(0)[0].part, "/xl/pivotTables/pivotTable1.xml");
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        let p = parts(&out);
        // 消す部品の名前（pivotTable1・2）とも重ねず3を使う。キャッシュ1は残るので2を使う
        assert!(!p.contains_key("/xl/pivotTables/pivotTable1.xml"));
        assert!(!p.contains_key("/xl/pivotTables/pivotTable2.xml"));
        assert!(p.contains_key("/xl/pivotTables/pivotTable3.xml"));
        let def = "/xl/pivotCache/pivotCacheDefinition1.xml";
        assert_eq!(p.get(def), parts(&orig).get(def));
        let again = open_xlsx_bytes(&out).expect("開けない");
        assert_eq!(again.warnings(), Vec::<String>::new());
        same_pivot(&again.pivots(0)[0], &wb.pivots(0)[0]);
        assert_eq!(
            again.pivots(0)[0].cache.part,
            "/xl/pivotCache/pivotCacheDefinition2.xml"
        );
    }

    #[test]
    fn pivot_source_sheet_rename_is_followed_and_saved() {
        let orig = fixture();
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        wb.apply(Edit::RenameSheet {
            sheet: 0,
            name: "Src".into(),
        })
        .expect("名前を変えられない");
        let src = CacheSource::Range {
            sheet: "Src".into(),
            range: "A1:D6".into(),
        };
        // 同じキャッシュを使う2つの表とも
        assert_eq!(wb.pivots(1)[0].cache.source, src);
        assert!(Arc::ptr_eq(&wb.pivots(1)[0].cache, &wb.pivots(1)[1].cache));
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        // キャッシュは sheet だけ書き換え、表とレコードは元のバイト
        assert_eq!(
            part_text(&out, CACHE),
            part_text(&orig, CACHE).replace(r#"sheet="Data""#, r#"sheet="Src""#)
        );
        let c = changed(&orig, &out);
        assert!(c.contains(&CACHE.to_string()), "{c:?}");
        for keep in [
            RECORDS,
            "/xl/pivotTables/pivotTable1.xml",
            "/xl/pivotTables/pivotTable2.xml",
        ] {
            assert!(!c.contains(&keep.to_string()), "{c:?}");
        }
        let again = open_xlsx_bytes(&out).expect("開けない");
        assert_eq!(again.pivots(1)[0].cache.source, src);
        // 名前を変えた後も更新できる（元のデータは同じなので出力も同じ）
        let cells = area(&wb, 1, (1, 1, 6, 9));
        wb.apply(Edit::RefreshPivot { sheet: 1, index: 0 })
            .expect("更新できない");
        assert_eq!(area(&wb, 1, (1, 1, 6, 9)), cells);
        // 元に戻すと元の名前に戻り、何も書き換えない
        wb.undo().expect("戻せない");
        wb.undo().expect("戻せない");
        assert_eq!(
            wb.pivots(1)[0].cache.source,
            CacheSource::Range {
                sheet: "Data".into(),
                range: "A1:D6".into(),
            }
        );
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        assert_eq!(changed(&orig, &out), Vec::<String>::new());
    }

    #[test]
    fn pivot_added_then_source_renamed_saves_the_new_name() {
        let orig = fixture();
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        wb.apply(add_region_by_product(PivotDest::Cell {
            sheet: 0,
            row: 3,
            col: 6,
        }))
        .expect("作れない");
        wb.apply(Edit::RenameSheet {
            sheet: 0,
            name: "Src".into(),
        })
        .expect("名前を変えられない");
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        let cache = part_text(&out, "/xl/pivotCache/pivotCacheDefinition2.xml");
        assert!(
            cache.contains(r#"<worksheetSource ref="A1:D6" sheet="Src"/>"#),
            "{cache}"
        );
        let again = open_xlsx_bytes(&out).expect("開けない");
        same_pivot(&again.pivots(0)[0], &wb.pivots(0)[0]);
    }

    #[test]
    fn pivot_unchanged_book_with_cut_source_is_refused_on_save() {
        let orig = fixture();
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        // ピボットは変えていないが、元の範囲の列を切る
        wb.apply(Edit::InsertColumns {
            sheet: 0,
            at: 2,
            count: 1,
        })
        .expect("挿入できない");
        match save_xlsx_preserving(&orig, &wb) {
            Err(SaveError::Unsupported(m)) => assert!(m.contains("ピボットテーブル"), "{m}"),
            other => panic!("断るはず: {:?}", other.map(|_| ())),
        }
        wb.undo().expect("戻せない");
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        assert_eq!(changed(&orig, &out), Vec::<String>::new());
    }
}

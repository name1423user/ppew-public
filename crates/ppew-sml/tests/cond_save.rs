//! SH-M5-1e3（PLAN sheets M5-T01、AC-017）: 条件付き書式の保存。
//! `cargo test -p ppew-sml cond_save` で選ばれるように mod に入れる。

mod cond_save {
    use ppew_sml::*;
    use std::io::{Cursor, Read};

    fn read(name: &str) -> Vec<u8> {
        let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(p).unwrap()
    }

    fn part(b: &[u8], name: &str) -> String {
        let mut z = zip::ZipArchive::new(Cursor::new(b.to_vec())).unwrap();
        let mut s = String::new();
        z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
        s
    }

    /// 最初の `<conditionalFormatting` から最後の `</conditionalFormatting>` まで。
    fn cf_xml(b: &[u8]) -> String {
        let s = part(b, "xl/worksheets/sheet1.xml");
        let i = s.find("<conditionalFormatting").unwrap();
        let end = "</conditionalFormatting>";
        let j = s.rfind(end).unwrap() + end.len();
        s[i..j].to_string()
    }

    fn style(fill: Option<u32>, bold: Option<bool>) -> CfStyle {
        CfStyle {
            fill,
            bold,
            ..Default::default()
        }
    }

    fn add(sheet: u32, ranges: Vec<CellRange>, rule: CfRuleSpec) -> Edit {
        Edit::AddCondFormat {
            sheet,
            ranges,
            rule,
        }
    }

    /// 一覧の中身（番号は操作で変わるので外す）。
    fn rules(wb: &Workbook, sheet: u32) -> Vec<(&'static str, String, u32, Option<CfRuleSpec>)> {
        wb.cond_formats(sheet)
            .into_iter()
            .map(|i| (i.kind, i.sqref, i.priority, i.rule))
            .collect()
    }

    fn index_of(wb: &Workbook, sqref: &str) -> usize {
        wb.cond_formats(0)
            .into_iter()
            .find(|i| i.sqref == sqref)
            .unwrap()
            .index
    }

    fn unsupported(r: Result<Vec<u8>, SaveError>, word: &str) {
        match r {
            Err(SaveError::Unsupported(m)) => assert!(m.contains(word), "{m}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn cond_save_add_update_delete_move() {
        let orig = read("cond_basic.xlsx");
        let mut wb = open_xlsx_bytes(&orig).unwrap();
        let untouched = save_xlsx_preserving(&orig, &wb).unwrap();
        assert_eq!(untouched, orig);
        wb.apply(add(
            0,
            vec![(1, 1, 4, 1)],
            CfRuleSpec::CellValue {
                op: CfOp::LessThan,
                value: "7".into(),
                value2: None,
                style: style(Some(0x00FF00), None),
            },
        ))
        .unwrap();
        let d = index_of(&wb, "D1:D3");
        wb.apply(Edit::UpdateCondFormat {
            sheet: 0,
            index: d,
            ranges: vec![(1, 4, 3, 4)],
            rule: CfRuleSpec::Formula {
                formula: "=D1>=2".into(),
                style: style(None, Some(true)),
            },
        })
        .unwrap();
        let b = index_of(&wb, "B1:B3");
        wb.apply(Edit::DeleteCondFormat { sheet: 0, index: b })
            .unwrap();
        let c = index_of(&wb, "C1:C3");
        wb.apply(Edit::MoveCondFormat {
            sheet: 0,
            index: c,
            up: true,
        })
        .unwrap();
        let want = rules(&wb, 0);
        assert_eq!(
            want.iter()
                .map(|r| (r.0, r.1.as_str(), r.2))
                .collect::<Vec<_>>(),
            [
                ("セルの値", "A1:A4", 1),
                ("データバー", "C1:C3", 2),
                ("セルの値", "A1:A4", 3),
                ("数式", "D1:D3", 4)
            ]
        );
        let saved = save_xlsx_preserving(&orig, &wb).unwrap();
        // 変えていない規則は元の文字のまま priority だけ、新しい・変えた規則は後ろに、dxf は元の2つの後
        assert_eq!(
            cf_xml(&saved),
            concat!(
                r#"<conditionalFormatting sqref="A1:A4"><cfRule type="cellIs" dxfId="0" priority="3" operator="greaterThan"><formula>10</formula></cfRule></conditionalFormatting>"#,
                r#"<conditionalFormatting sqref="C1:C3"><cfRule type="dataBar" priority="2"><dataBar><cfvo type="min"/><cfvo type="max"/><color rgb="FF638EC6"/></dataBar></cfRule></conditionalFormatting>"#,
                r#"<conditionalFormatting sqref="A1:A4"><cfRule type="cellIs" dxfId="2" priority="1" operator="lessThan"><formula>7</formula></cfRule></conditionalFormatting>"#,
                r#"<conditionalFormatting sqref="D1:D3"><cfRule type="expression" dxfId="3" priority="4"><formula>D1&gt;=2</formula></cfRule></conditionalFormatting>"#,
            )
        );
        let st = part(&saved, "xl/styles.xml");
        assert!(
            st.ends_with(concat!(
                r#"<dxfs count="4"><dxf><fill><patternFill patternType="solid"><fgColor rgb="FFFF0000"/><bgColor rgb="FFFF0000"/></patternFill></fill></dxf><dxf><font><b/><color rgb="FF0000FF"/></font></dxf>"#,
                r#"<dxf><fill><patternFill patternType="solid"><fgColor rgb="FF00FF00"/><bgColor rgb="FF00FF00"/></patternFill></fill></dxf><dxf><font><b/></font></dxf></dxfs></styleSheet>"#
            )),
            "{st}"
        );
        let back = open_xlsx_bytes(&saved).unwrap();
        assert_eq!(rules(&back, 0), want);
        // 開き直した表示も同じ（A = 5,10,11,20: 5 は < 7 の緑、11・20 は > 10 の赤）
        let fills: Vec<_> = (0..4)
            .map(|r| back.conditional_format(0, r, 0).and_then(|d| d.fill))
            .collect();
        assert_eq!(
            fills,
            [Some(0x00FF00), None, Some(0xFF0000), Some(0xFF0000)]
        );
        // 全部元に戻すと元のバイト列
        for _ in 0..4 {
            wb.undo().unwrap();
        }
        assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), orig);
    }

    #[test]
    fn cond_save_data_bar_hidden_value_survives_change() {
        let orig = read("cond_basic.xlsx");
        let bar = |color| CfRuleSpec::DataBar {
            color,
            show_value: false,
        };
        let mut wb = open_xlsx_bytes(&orig).unwrap();
        wb.apply(add(0, vec![(1, 1, 4, 1)], bar(0x5B9BD5))).unwrap();
        let saved = save_xlsx_preserving(&orig, &wb).unwrap();
        let mut back = open_xlsx_bytes(&saved).unwrap();
        let info = back
            .cond_formats(0)
            .into_iter()
            .find(|i| i.rule == Some(bar(0x5B9BD5)))
            .unwrap();
        let shown = |wb: &Workbook| {
            wb.conditional_format(0, 1, 0)
                .and_then(|d| d.data_bar)
                .map(|b| b.show_value)
        };
        assert_eq!(shown(&back), Some(false));
        back.apply(Edit::UpdateCondFormat {
            sheet: 0,
            index: info.index,
            ranges: info.ranges,
            rule: bar(0xFF0000),
        })
        .unwrap();
        assert_eq!(shown(&back), Some(false));
        let again = save_xlsx_preserving(&saved, &back).unwrap();
        assert!(cf_xml(&again).contains(r#"<dataBar showValue="0">"#));
    }

    #[test]
    fn cond_save_every_kind_reads_back() {
        let orig = read("cond_basic.xlsx");
        let mut wb = open_xlsx_bytes(&orig).unwrap();
        let specs = [
            CfRuleSpec::CellValue {
                op: CfOp::NotBetween,
                value: "2".into(),
                value2: Some("=$B$1".into()),
                style: CfStyle {
                    text_color: Some(0x112233),
                    italic: Some(true),
                    underline: Some(true),
                    ..Default::default()
                },
            },
            CfRuleSpec::CellValue {
                op: CfOp::Equal,
                value: "a\"<b".into(),
                value2: None,
                style: style(Some(0xABCDEF), None),
            },
            CfRuleSpec::TopBottom {
                bottom: true,
                rank: 15,
                percent: true,
                style: style(Some(0x010203), None),
            },
            CfRuleSpec::TopBottom {
                bottom: false,
                rank: 1000,
                percent: false,
                style: style(None, Some(true)),
            },
            CfRuleSpec::DataBar {
                color: 0x5B9BD5,
                show_value: true,
            },
            CfRuleSpec::ColorScale {
                colors: vec![0xF8696B, 0xFFEB84, 0x63BE7B],
            },
            CfRuleSpec::Formula {
                formula: "=AND($A1>1,B1<>\"x\")".into(),
                style: style(Some(0xFFFF00), Some(true)),
            },
        ];
        for (n, s) in specs.into_iter().enumerate() {
            let c = n as i32 + 6;
            wb.apply(add(0, vec![(1, c, 3, c), (5, c, 5, c)], s))
                .unwrap();
        }
        let saved = save_xlsx_preserving(&orig, &wb).unwrap();
        let back = open_xlsx_bytes(&saved).unwrap();
        assert_eq!(rules(&back, 0), rules(&wb, 0));
        assert_eq!(rules(&back, 0).len(), 11);
        // 足した規則の範囲は2つに分かれたまま
        assert!(cf_xml(&saved).contains(r#"<conditionalFormatting sqref="L1:L3 L5">"#));
    }

    #[test]
    fn cond_save_x14_rules_kept_and_renumbered() {
        let orig = read("cond_x14.xlsx");
        let mut wb = open_xlsx_bytes(&orig).unwrap();
        // 読めない B は一覧に出ない。並びは元の priority の順（A=2, D=3, C=4）
        assert_eq!(
            rules(&wb, 0)
                .iter()
                .map(|r| (r.0, r.1.as_str(), r.2))
                .collect::<Vec<_>>(),
            [
                ("セルの値", "A1:A4", 1),
                ("数式", "D1:D3", 2),
                ("データバー", "C1:C3", 3)
            ]
        );
        wb.apply(add(
            0,
            vec![(1, 5, 1, 5)],
            CfRuleSpec::Formula {
                formula: "=TRUE".into(),
                style: style(Some(0x0000FF), None),
            },
        ))
        .unwrap();
        let a = index_of(&wb, "A1:A4");
        wb.apply(Edit::MoveCondFormat {
            sheet: 0,
            index: a,
            up: false,
        })
        .unwrap();
        let want = rules(&wb, 0);
        let saved = save_xlsx_preserving(&orig, &wb).unwrap();
        let s = part(&saved, "xl/worksheets/sheet1.xml");
        // 新しい規則が 1、読めない B は元の順（一番先）のまま 2、D が 3、A が 4、C が 5
        assert_eq!(want.len(), 4);
        assert!(
            s.contains(r#"<conditionalFormatting sqref="A1:A4"><cfRule type="cellIs" dxfId="0" priority="4" operator="greaterThan">"#),
            "{s}"
        );
        assert!(
            s.contains(r#"<conditionalFormatting sqref="B1:B3"><cfRule type="futureKind" priority="2"/></conditionalFormatting>"#),
            "{s}"
        );
        assert!(
            s.contains(r#"<cfRule type="dataBar" priority="5"><dataBar>"#),
            "{s}"
        );
        assert!(
            s.contains(r#"<x14:cfRule type="expression" priority="3" id="{00000002-0000-4000-8000-000000000002}">"#),
            "{s}"
        );
        assert!(
            s.contains(r#"<x14:negativeFillColor rgb="FF00B050"/>"#),
            "{s}"
        );
        // IronCalc が読まない x14 の cellIs（元 5）も同じ並びで一番後ろの 6 に付け直す
        assert!(
            s.contains(r#"<x14:cfRule type="cellIs" priority="6" operator="equal" id="{00000003-0000-4000-8000-000000000003}">"#),
            "{s}"
        );
        assert!(
            s.contains(r#"<conditionalFormatting sqref="E1"><cfRule type="expression" dxfId="2" priority="1"><formula>TRUE</formula></cfRule></conditionalFormatting><extLst>"#),
            "{s}"
        );
        let back = open_xlsx_bytes(&saved).unwrap();
        assert_eq!(rules(&back, 0), want);
    }

    #[test]
    fn cond_save_x14_change_is_refused() {
        let orig = read("cond_x14.xlsx");
        let mut wb = open_xlsx_bytes(&orig).unwrap();
        // extLst だけの数式を消す
        let d = index_of(&wb, "D1:D3");
        wb.apply(Edit::DeleteCondFormat { sheet: 0, index: d })
            .unwrap();
        unsupported(save_xlsx_preserving(&orig, &wb), "x14");
        wb.undo().unwrap();
        // x14 の id でつながったデータバーを変える
        let c = index_of(&wb, "C1:C3");
        wb.apply(Edit::UpdateCondFormat {
            sheet: 0,
            index: c,
            ranges: vec![(1, 3, 3, 3)],
            rule: CfRuleSpec::DataBar {
                color: 0xFF0000,
                show_value: true,
            },
        })
        .unwrap();
        unsupported(save_xlsx_preserving(&orig, &wb), "x14");
        wb.undo().unwrap();
        // 本体の規則は消せる（読めない規則は残る）
        let a = index_of(&wb, "A1:A4");
        wb.apply(Edit::DeleteCondFormat { sheet: 0, index: a })
            .unwrap();
        let saved = save_xlsx_preserving(&orig, &wb).unwrap();
        let s = part(&saved, "xl/worksheets/sheet1.xml");
        assert!(!s.contains(r#"sqref="A1:A4""#), "{s}");
        assert!(
            s.contains(r#"<cfRule type="futureKind" priority="1"/>"#),
            "{s}"
        );
        assert_eq!(rules(&open_xlsx_bytes(&saved).unwrap(), 0), rules(&wb, 0));
    }

    #[test]
    fn cond_save_book_without_dxfs_and_new_sheet() {
        let orig = read("calc_basic.xlsx");
        let mut wb = open_xlsx_bytes(&orig).unwrap();
        wb.apply(Edit::AddSheet { at: 1, name: None }).unwrap();
        let fill = CfRuleSpec::CellValue {
            op: CfOp::GreaterThan,
            value: "0".into(),
            value2: None,
            style: style(Some(0xFF0000), None),
        };
        wb.apply(add(0, vec![(1, 1, 2, 2)], fill.clone())).unwrap();
        // 同じ見た目の dxf は1つにまとめる
        wb.apply(add(0, vec![(3, 1, 3, 1)], fill.clone())).unwrap();
        wb.apply(add(
            1,
            vec![(1, 1, 1, 1)],
            CfRuleSpec::TopBottom {
                bottom: false,
                rank: 3,
                percent: false,
                style: style(None, Some(true)),
            },
        ))
        .unwrap();
        let saved = save_xlsx_preserving(&orig, &wb).unwrap();
        let st = part(&saved, "xl/styles.xml");
        // dxfs の無い本は cellStyles の後に作る
        assert!(
            st.ends_with(concat!(
                r#"</cellStyles><dxfs count="2"><dxf><fill><patternFill patternType="solid"><fgColor rgb="FFFF0000"/><bgColor rgb="FFFF0000"/></patternFill></fill></dxf>"#,
                r#"<dxf><font><b/></font></dxf></dxfs></styleSheet>"#
            )),
            "{st}"
        );
        let back = open_xlsx_bytes(&saved).unwrap();
        assert_eq!(rules(&back, 0), rules(&wb, 0));
        assert_eq!(rules(&back, 1), rules(&wb, 1));
    }

    #[test]
    fn cond_save_with_row_insert_is_refused() {
        let orig = read("cond_basic.xlsx");
        let mut wb = open_xlsx_bytes(&orig).unwrap();
        wb.apply(add(
            0,
            vec![(1, 5, 2, 5)],
            CfRuleSpec::DataBar {
                color: 1,
                show_value: true,
            },
        ))
        .unwrap();
        let alone = save_xlsx_preserving(&orig, &wb).unwrap();
        wb.apply(Edit::InsertRows {
            sheet: 0,
            at: 1,
            count: 1,
        })
        .unwrap();
        // 変えた規則も、挿入で動いた形のまま保存できる
        let both = save_xlsx_preserving(&orig, &wb).unwrap();
        assert_eq!(rules(&open_xlsx_bytes(&both).unwrap(), 0), rules(&wb, 0));
        wb.undo().unwrap();
        assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), alone);
        // 規則を変えていないシートの挿入は保存できる（規則は IronCalc と XML の両方で動く）
        wb.undo().unwrap();
        wb.apply(Edit::InsertRows {
            sheet: 0,
            at: 1,
            count: 1,
        })
        .unwrap();
        let saved = save_xlsx_preserving(&orig, &wb).unwrap();
        assert_eq!(rules(&open_xlsx_bytes(&saved).unwrap(), 0), rules(&wb, 0));
    }

    /// 見本の sheet1.xml の `from` を `to` に置き換えた本。
    fn patched(name: &str, from: &str, to: &str) -> Vec<u8> {
        use std::io::Write;
        let mut zin = zip::ZipArchive::new(Cursor::new(read(name))).unwrap();
        let mut zout = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..zin.len() {
            let mut f = zin.by_index(i).unwrap();
            let name = f.name().unwrap().to_string();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            if name == "xl/worksheets/sheet1.xml" {
                let s = String::from_utf8(data).unwrap();
                assert!(s.contains(from), "{s}");
                data = s.replacen(from, to, 1).into_bytes();
            }
            zout.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zout.write_all(&data).unwrap();
        }
        zout.finish().unwrap().into_inner()
    }

    fn add_bar(wb: &mut Workbook) {
        wb.apply(add(
            0,
            vec![(1, 6, 2, 6)],
            CfRuleSpec::DataBar {
                color: 1,
                show_value: true,
            },
        ))
        .unwrap();
    }

    #[test]
    fn cond_save_group_with_read_and_unread_rules_is_kept() {
        let rule = r#"<formula>10</formula></cfRule>"#;
        let orig = patched(
            "cond_basic.xlsx",
            rule,
            r#"<formula>10</formula></cfRule><cfRule type="futureKind" priority="5"/>"#,
        );
        let mut wb = open_xlsx_bytes(&orig).unwrap();
        add_bar(&mut wb);
        let saved = save_xlsx_preserving(&orig, &wb).unwrap();
        let s = part(&saved, "xl/worksheets/sheet1.xml");
        // 読める規則と読めない規則が1つずつ残る群は、群ごと残す
        assert!(
            s.contains(
                r#"<conditionalFormatting sqref="A1:A4"><cfRule type="cellIs" dxfId="0" priority=""#
            ),
            "{s}"
        );
        assert!(
            s.contains(r#"<formula>10</formula></cfRule><cfRule type="futureKind" priority=""#),
            "{s}"
        );
    }

    #[test]
    fn cond_save_x14_range_read_differently_is_refused() {
        // IronCalc は文字参照を戻して D1:D3 と読むが、XML の文字は D1:D&#51; のまま。ずれは断る
        let orig = patched(
            "cond_x14.xlsx",
            "<xm:sqref>D1:D3</xm:sqref>",
            "<xm:sqref>D1:D&#51;</xm:sqref>",
        );
        let mut wb = open_xlsx_bytes(&orig).unwrap();
        add_bar(&mut wb);
        unsupported(save_xlsx_preserving(&orig, &wb), "読み方");
    }

    #[test]
    fn cond_save_other_ext_with_cf_like_children_is_left_alone() {
        // extLst の深さ 5 にあっても conditionalFormatting でない要素は規則として読まない
        let other = r#"<ext uri="{PPEW-TEST}"><bar><baz><sqref>A1</sqref><cfRule type="expression" priority="9"/></baz></bar></ext>"#;
        let orig = patched(
            "cond_x14.xlsx",
            "</extLst></worksheet>",
            &format!("{other}</extLst></worksheet>"),
        );
        let mut wb = open_xlsx_bytes(&orig).unwrap();
        add_bar(&mut wb);
        let saved = save_xlsx_preserving(&orig, &wb).unwrap();
        let s = part(&saved, "xl/worksheets/sheet1.xml");
        assert!(s.contains(other), "{s}");
    }
}

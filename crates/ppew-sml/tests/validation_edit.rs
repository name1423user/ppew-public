//! SH-M3-10a（PLAN sheets M3-T07、AC-019）: 入力規則の読み込み・追加・変更・削除・判定。
//! `cargo test -p ppew-sml validation` で選ばれるように mod に入れる。

mod validation {
    use ppew_sml::*;

    fn read(name: &str) -> Vec<u8> {
        let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(p).unwrap()
    }

    fn open() -> (Vec<u8>, Workbook) {
        let b = read("validation.xlsx");
        let wb = open_xlsx_bytes(&b).unwrap();
        (b, wb)
    }

    fn bad(wb: &Workbook, row: i32, col: i32, text: &str) -> Option<ErrorStyle> {
        wb.check_input(0, row, col, text).map(|i| i.style)
    }

    #[test]
    fn validation_reads_every_kind_from_file() {
        let (_, wb) = open();
        let l = wb.validations(0);
        let kinds: Vec<_> = l.iter().map(|v| (v.kind, v.ranges.clone())).collect();
        assert_eq!(
            kinds,
            [
                (ValidationKind::List, vec![(1, 6, 5, 6)]),
                (ValidationKind::List, vec![(1, 7, 3, 7)]),
                (ValidationKind::Whole, vec![(1, 8, 5, 8)]),
                (ValidationKind::Decimal, vec![(1, 9, 1, 9)]),
                (
                    ValidationKind::TextLength,
                    vec![(1, 10, 2, 10), (1, 12, 1, 12)]
                ),
                (ValidationKind::Custom, vec![(1, 11, 5, 11)]),
                (ValidationKind::Date, vec![(1, 13, 1, 13)]),
                (ValidationKind::List, vec![(1, 14, 1, 14)]),
                (ValidationKind::List, vec![(1, 16, 2, 16)]),
            ]
        );
        assert_eq!(
            l[0],
            Validation {
                value1: "Yes,No,Maybe".into(),
                prompt_title: "選ぶ".into(),
                prompt: "一覧から選びます".into(),
                ..Validation::new(vec![(1, 6, 5, 6)], ValidationKind::List)
            }
        );
        assert_eq!(l[1].value1, "=$A$1:$A$4");
        assert_eq!(
            (
                l[2].op,
                l[2].value1.as_str(),
                l[2].value2.as_str(),
                l[2].error_style
            ),
            (ValidationOp::Between, "1", "10", ErrorStyle::Warning)
        );
        assert_eq!(
            (l[2].error_title.as_str(), l[2].error.as_str()),
            ("範囲外", "1〜10 の整数")
        );
        assert_eq!(
            (l[3].op, l[3].value1.as_str()),
            (ValidationOp::GreaterThan, "=$B$1")
        );
        assert_eq!(l[3].error_style, ErrorStyle::Information);
        assert_eq!(l[5].value1, "=ISEVEN(K1)");
        assert_eq!(
            (l[6].value1.as_str(), l[6].value2.as_str()),
            ("46023", "46387")
        );
        // showDropDown="1" はプルダウンを出さない。showErrorMessage が無ければエラーを出さない
        assert_eq!(
            (
                l[7].value1.as_str(),
                l[7].in_cell_dropdown,
                l[7].show_error,
                l[7].allow_blank
            ),
            ("a & b,c", false, false, false)
        );
        assert_eq!(l[8].value1, "=Sheet1!$C$1:$C$3");
        // 読めない種類は数えて警告する（保存は元の XML のまま）
        assert!(
            wb.warnings().iter().any(|w| w.contains("入力規則")),
            "{:?}",
            wb.warnings()
        );
        assert!(wb.validations(1).is_empty());
        assert_eq!(wb.validation_at(0, 1, 12).map(|(i, _)| i), Some(4));
        assert_eq!(wb.validation_at(0, 2, 12), None);
    }

    #[test]
    fn validation_list_items() {
        let (_, wb) = open();
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(wb.list_items(0, 1, 6), Some(s(&["Yes", "No", "Maybe"])));
        assert_eq!(wb.list_items(0, 5, 6), Some(s(&["Yes", "No", "Maybe"])));
        assert_eq!(wb.list_items(0, 6, 6), None);
        assert_eq!(wb.list_items(0, 2, 7), Some(s(&["5", "10", "11", "20"])));
        assert_eq!(wb.list_items(0, 1, 16), Some(s(&["10", "20", "40"])));
        assert_eq!(wb.list_items(0, 1, 14), Some(s(&["a & b", "c"])));
        assert_eq!(wb.list_items(0, 1, 8), None);
        assert_eq!(wb.list_items(0, 1, 1), None);
    }

    #[test]
    fn validation_check_input_by_kind() {
        let (_, wb) = open();
        // リスト（大文字小文字は区別しない）
        assert_eq!(bad(&wb, 1, 6, "yes"), None);
        assert_eq!(bad(&wb, 1, 6, "Nope"), Some(ErrorStyle::Stop));
        let i = wb.check_input(0, 1, 6, "Nope").unwrap();
        assert_eq!(i.title, "入力規則");
        assert!(i.message.contains("データ入力規則"), "{}", i.message);
        assert_eq!(bad(&wb, 1, 7, "11"), None);
        assert_eq!(bad(&wb, 1, 7, "12"), Some(ErrorStyle::Stop));
        assert_eq!(bad(&wb, 2, 16, "40"), None);
        assert_eq!(bad(&wb, 2, 16, "41"), Some(ErrorStyle::Stop));
        // 整数 1〜10（両端を含む）。注意の種類と文
        for ok in ["1", "10", "7"] {
            assert_eq!(bad(&wb, 3, 8, ok), None, "{ok}");
        }
        for ng in ["0", "11", "5.5", "abc"] {
            assert_eq!(bad(&wb, 3, 8, ng), Some(ErrorStyle::Warning), "{ng}");
        }
        let i = wb.check_input(0, 3, 8, "0").unwrap();
        assert_eq!(
            (i.title.as_str(), i.message.as_str()),
            ("範囲外", "1〜10 の整数")
        );
        // 小数 > $B$1（= 1）。情報の種類
        assert_eq!(bad(&wb, 1, 9, "1"), Some(ErrorStyle::Information));
        assert_eq!(bad(&wb, 1, 9, "1.01"), None);
        // 文字の長さ <= 3。2つ目の範囲（L1）も左上（J1）から見た相対で判定
        assert_eq!(bad(&wb, 2, 10, "abc"), None);
        assert_eq!(bad(&wb, 2, 10, "abcd"), Some(ErrorStyle::Stop));
        assert_eq!(bad(&wb, 1, 12, "abcd"), Some(ErrorStyle::Stop));
        // ユーザー設定 ISEVEN(K1) を K3 に
        assert_eq!(bad(&wb, 3, 11, "4"), None);
        assert_eq!(bad(&wb, 3, 11, "3"), Some(ErrorStyle::Stop));
        // 日付 2026/1/1〜2026/12/31
        assert_eq!(bad(&wb, 1, 13, "46023"), None);
        assert_eq!(bad(&wb, 1, 13, "46388"), Some(ErrorStyle::Stop));
        // エラーを出さない規則・空の入力・規則の無いセルは判定しない
        assert_eq!(bad(&wb, 1, 14, "zzz"), None);
        assert_eq!(bad(&wb, 3, 8, ""), None);
        assert_eq!(bad(&wb, 1, 1, "x"), None);
        // 判定はブックを変えない
        assert_eq!(wb.value(0, 3, 8), Value::Empty);
        assert!(!wb.can_undo());
    }

    fn list(ranges: Vec<CellRange>, v: &str) -> Validation {
        Validation {
            value1: v.into(),
            ..Validation::new(ranges, ValidationKind::List)
        }
    }

    #[test]
    fn validation_add_update_delete_undo_and_save() {
        let (orig, mut wb) = open();
        let saved = save_xlsx_preserving(&orig, &wb).unwrap();
        let a = wb
            .apply(Edit::AddValidation {
                sheet: 0,
                rule: list(vec![(1, 17, 3, 17)], "x,y"),
            })
            .unwrap();
        assert!(a.cells.is_empty());
        assert_eq!(wb.validations(0).len(), 10);
        assert_eq!(wb.list_items(0, 3, 17), Some(vec!["x".into(), "y".into()]));
        assert_eq!(bad(&wb, 3, 17, "z"), Some(ErrorStyle::Stop));
        assert_ne!(save_xlsx_preserving(&orig, &wb).unwrap(), saved);
        // 重なる範囲は断る
        assert!(
            wb.apply(Edit::AddValidation {
                sheet: 0,
                rule: list(vec![(5, 6, 6, 6)], "q"),
            })
            .is_err()
        );
        // 変更（自分とは重ならない扱い）と削除
        wb.apply(Edit::UpdateValidation {
            sheet: 0,
            index: 0,
            rule: list(vec![(1, 6, 9, 6)], "p,q"),
        })
        .unwrap();
        assert_eq!(wb.list_items(0, 9, 6), Some(vec!["p".into(), "q".into()]));
        wb.apply(Edit::DeleteValidation { sheet: 0, index: 1 })
            .unwrap();
        assert_eq!(wb.list_items(0, 1, 7), None);
        assert!(
            wb.apply(Edit::DeleteValidation {
                sheet: 0,
                index: 99
            })
            .is_err()
        );
        assert!(
            wb.apply(Edit::UpdateValidation {
                sheet: 0,
                index: 99,
                rule: list(vec![(1, 1, 1, 1)], "a"),
            })
            .is_err()
        );
        wb.undo().unwrap();
        assert_eq!(wb.list_items(0, 1, 7).map(|v| v.len()), Some(4));
        wb.undo().unwrap();
        assert_eq!(wb.list_items(0, 9, 6), None);
        wb.redo().unwrap();
        assert_eq!(wb.list_items(0, 9, 6).map(|v| v.len()), Some(2));
        wb.undo().unwrap();
        wb.undo().unwrap();
        assert_eq!(wb.validations(0).len(), 9);
        assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), saved);
    }

    #[test]
    fn validation_rule_checks_and_list_limit() {
        let (_, mut wb) = open();
        let add = |rule| Edit::AddValidation { sheet: 0, rule };
        let at = |v: &str| list(vec![(1, 20, 1, 20)], v);
        // 直接書くリストは 255 文字ちょうどまで
        assert!(wb.apply(add(at(&"a".repeat(LIST_MAX_CHARS)))).is_ok());
        wb.undo().unwrap();
        assert!(wb.apply(add(at(&"a".repeat(LIST_MAX_CHARS + 1)))).is_err());
        assert!(wb.apply(add(at(""))).is_err());
        assert!(wb.apply(add(list(vec![], "a"))).is_err());
        assert!(wb.apply(add(list(vec![(0, 1, 1, 1)], "a"))).is_err());
        // between は2つ目の値が要る
        let whole = Validation {
            value1: "1".into(),
            ..Validation::new(vec![(1, 20, 1, 20)], ValidationKind::Whole)
        };
        assert!(wb.apply(add(whole.clone())).is_err());
        // 何でも（メッセージだけ）は値が要らない
        assert!(
            wb.apply(add(Validation::new(
                vec![(1, 20, 1, 20)],
                ValidationKind::Any
            )))
            .is_ok()
        );
        assert_eq!(bad(&wb, 1, 20, "anything"), None);
    }

    #[test]
    fn validation_date_and_time_text_values() {
        let (_, mut wb) = open();
        let rule = |kind, v1: &str, v2: &str, col| Validation {
            value1: v1.into(),
            value2: v2.into(),
            ..Validation::new(vec![(1, col, 1, col)], kind)
        };
        wb.apply(Edit::AddValidation {
            sheet: 0,
            rule: rule(ValidationKind::Date, "2026/1/1", "2026-12-31", 20),
        })
        .unwrap();
        assert_eq!(bad(&wb, 1, 20, "46023"), None);
        assert_eq!(bad(&wb, 1, 20, "46022"), Some(ErrorStyle::Stop));
        assert_eq!(bad(&wb, 1, 20, "46387"), None);
        wb.apply(Edit::AddValidation {
            sheet: 0,
            rule: rule(ValidationKind::Time, "9:00", "17:00", 21),
        })
        .unwrap();
        assert_eq!(bad(&wb, 1, 21, "0.5"), None);
        assert_eq!(bad(&wb, 1, 21, "0.8"), Some(ErrorStyle::Stop));
    }

    #[test]
    fn validation_ranges_follow_row_insert_and_delete() {
        let (_, mut wb) = open();
        wb.apply(Edit::InsertRows {
            sheet: 0,
            at: 2,
            count: 2,
        })
        .unwrap();
        // F1:F5 は中に挿入されたので F1:F7 に広がる
        assert_eq!(wb.validations(0)[0].ranges, vec![(1, 6, 7, 6)]);
        wb.undo().unwrap();
        assert_eq!(wb.validations(0)[0].ranges, vec![(1, 6, 5, 6)]);
        // I1 だけの規則は1行目を消すと無くなる
        wb.apply(Edit::DeleteRows {
            sheet: 0,
            at: 1,
            count: 1,
        })
        .unwrap();
        assert_eq!(wb.validations(0).len(), 6);
        assert_eq!(wb.validations(0)[0].ranges, vec![(1, 6, 4, 6)]);
        wb.undo().unwrap();
        assert_eq!(wb.validations(0).len(), 9);
    }

    #[test]
    fn validation_moves_with_sheet_order() {
        let (_, mut wb) = open();
        wb.apply(Edit::AddSheet { at: 0, name: None }).unwrap();
        assert!(wb.validations(0).is_empty());
        assert_eq!(wb.validations(1).len(), 9);
        assert_eq!(wb.list_items(1, 1, 7).map(|v| v.len()), Some(4));
        wb.undo().unwrap();
        assert_eq!(wb.validations(0).len(), 9);
    }

    #[test]
    fn validation_too_deep_formula_is_not_parsed() {
        let (_, mut wb) = open();
        let deep = format!("={}1{}", "(".repeat(100), ")".repeat(100));
        // 判定は IronCalc に渡さず通す（apply が断る）
        assert_eq!(wb.check_input(0, 3, 11, &deep), None);
        assert!(wb.set_input(0, 3, 11, &deep).is_err());
        let rule = Validation {
            value1: deep.clone(),
            ..Validation::new(vec![(1, 20, 1, 20)], ValidationKind::Custom)
        };
        assert!(wb.apply(Edit::AddValidation { sheet: 0, rule }).is_err());
        let cf = Edit::AddCondFormat {
            sheet: 0,
            ranges: vec![(1, 1, 1, 1)],
            rule: CfRuleSpec::Formula {
                formula: deep,
                style: CfStyle::default(),
            },
        };
        assert!(wb.apply(cf).is_err());
    }

    #[test]
    fn validation_typed_dates_are_judged_as_dates() {
        let (_, wb) = open();
        assert_eq!(bad(&wb, 1, 13, "2026/6/1"), None);
        assert_eq!(bad(&wb, 1, 13, "2026-06-01"), None);
        assert_eq!(bad(&wb, 1, 13, "2027/1/5"), Some(ErrorStyle::Stop));
        assert_eq!(bad(&wb, 1, 13, "2025/12/31"), Some(ErrorStyle::Stop));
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

    /// `a` から次の `b` の終わりまで。
    fn between<'a>(s: &'a str, a: &str, b: &str) -> &'a str {
        let i = s.find(a).unwrap();
        let j = s[i..].find(b).unwrap() + i + b.len();
        &s[i..j]
    }

    const IME_RULE: &str = r#"<dataValidation type="whole" errorStyle="warning" imeMode="hiragana" allowBlank="1" showErrorMessage="1" errorTitle="範囲外" error="1〜10 の整数" sqref="H1:H5"><formula1>1</formula1><formula2>10</formula2></dataValidation>"#;
    const UNREAD_RULE: &str = r#"<dataValidation type="futureKind" sqref="O1"/>"#;

    #[test]
    fn validation_save_add_keeps_untouched_rules_and_ext() {
        let (orig, mut wb) = open();
        let before = sheet1(&orig);
        let mut rule = list(vec![(1, 17, 3, 17), (5, 18, 5, 18)], "x,\"y\" & <z>");
        rule.error = "一覧から\n選んでください".into();
        rule.error_style = ErrorStyle::Warning;
        wb.apply(Edit::AddValidation {
            sheet: 0,
            rule: rule.clone(),
        })
        .unwrap();
        let saved = save_xlsx_preserving(&orig, &wb).unwrap();
        let x = sheet1(&saved);
        let added = r#"<dataValidation type="list" errorStyle="warning" allowBlank="1" showInputMessage="1" showErrorMessage="1" error="一覧から&#10;選んでください" sqref="Q1:Q3 R5"><formula1>"x,""y"" &amp; &lt;z&gt;"</formula1></dataValidation>"#;
        // 元の規則は元の文字のまま（imeMode・読めない種類・xWindow）、count を合わせて後ろに足す
        let want = between(&before, "<dataValidations", "</dataValidations>")
            .replace(r#"count="9""#, r#"count="10""#)
            .replace("</dataValidations>", &format!("{added}</dataValidations>"));
        assert_eq!(between(&x, "<dataValidations", "</dataValidations>"), want);
        assert!(want.contains(IME_RULE) && want.contains(UNREAD_RULE));
        // x14 は extLst にそのまま、ほかも元のまま
        assert_eq!(
            x.replace(&want, ""),
            before.replace(
                between(&before, "<dataValidations", "</dataValidations>"),
                ""
            )
        );
        // 開き直すと同じ規則
        let back = open_xlsx_bytes(&saved).unwrap();
        assert_eq!(back.validations(0).len(), 10);
        // 読み込みは本体の規則の後に x14 の規則
        assert_eq!(back.validations(0)[..8], wb.validations(0)[..8]);
        assert_eq!(back.validations(0)[8], rule);
        assert_eq!(back.validations(0)[9], wb.validations(0)[8]);
        assert_eq!(save_xlsx_preserving(&saved, &back).unwrap(), saved);
    }

    #[test]
    fn validation_save_update_and_delete() {
        let (orig, mut wb) = open();
        // H の規則（imeMode あり）を変えると書き直し（imeMode は持たないので落ちる）、ほかは元のまま
        let mut h = wb.validations(0)[2].clone();
        h.value2 = "20".into();
        wb.apply(Edit::UpdateValidation {
            sheet: 0,
            index: 2,
            rule: h.clone(),
        })
        .unwrap();
        wb.apply(Edit::DeleteValidation { sheet: 0, index: 0 })
            .unwrap();
        let saved = save_xlsx_preserving(&orig, &wb).unwrap();
        let x = sheet1(&saved);
        assert!(
            x.contains(r#"<dataValidations xWindow="10" count="8">"#),
            "{x}"
        );
        assert!(!x.contains("imeMode") && !x.contains("Yes,No,Maybe"), "{x}");
        assert!(x.contains(UNREAD_RULE), "{x}");
        assert!(
            x.contains(r#"<dataValidation type="whole" errorStyle="warning" allowBlank="1" showErrorMessage="1" errorTitle="範囲外" error="1〜10 の整数" sqref="H1:H5"><formula1>1</formula1><formula2>20</formula2></dataValidation></dataValidations><extLst>"#),
            "{x}"
        );
        let back = open_xlsx_bytes(&saved).unwrap();
        assert_eq!(back.validations(0).len(), 8);
        assert_eq!(back.validations(0)[6], h);
        // 読める規則を全部消しても、読めない規則と x14 は残る
        let (orig, mut wb) = open();
        for _ in 0..8 {
            wb.apply(Edit::DeleteValidation { sheet: 0, index: 0 })
                .unwrap();
        }
        let x = sheet1(&save_xlsx_preserving(&orig, &wb).unwrap());
        assert!(
            x.contains(&format!(
                r#"<dataValidations xWindow="10" count="1">{UNREAD_RULE}</dataValidations><extLst>"#
            )),
            "{x}"
        );
    }

    /// 見本から読めない規則を外した本（本体の規則を全部消すと `<dataValidations>` が空になる）。
    fn without_unread_rule() -> Vec<u8> {
        use std::io::{Cursor, Read, Write};
        let mut zin = zip::ZipArchive::new(Cursor::new(read("validation.xlsx"))).unwrap();
        let mut zout = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..zin.len() {
            let mut f = zin.by_index(i).unwrap();
            let name = f.name().unwrap().to_string();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            if name == "xl/worksheets/sheet1.xml" {
                let s = String::from_utf8(data).unwrap();
                assert!(s.contains(UNREAD_RULE));
                data = s.replacen(UNREAD_RULE, "", 1).into_bytes();
            }
            zout.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zout.write_all(&data).unwrap();
        }
        zout.finish().unwrap().into_inner()
    }

    #[test]
    fn validation_save_delete_all_removes_empty_element() {
        let orig = without_unread_rule();
        let mut wb = open_xlsx_bytes(&orig).unwrap();
        assert_eq!(wb.validations(0).len(), 9);
        for _ in 0..8 {
            wb.apply(Edit::DeleteValidation { sheet: 0, index: 0 })
                .unwrap();
        }
        let saved = save_xlsx_preserving(&orig, &wb).unwrap();
        let x = sheet1(&saved);
        // 本体の規則が無くなったら要素ごと消す（空の <dataValidations> は書かない）。x14 は残る
        assert!(!x.contains("<dataValidations"), "{x}");
        assert!(x.contains("<x14:dataValidations"), "{x}");
        assert_eq!(open_xlsx_bytes(&saved).unwrap().validations(0).len(), 1);
    }

    #[test]
    fn validation_save_refuses_x14_change() {
        let (orig, mut wb) = open();
        assert_eq!(wb.validations(0)[8].ranges, vec![(1, 16, 2, 16)]);
        let mut p = wb.validations(0)[8].clone();
        p.value1 = "=$A$1:$A$2".into();
        wb.apply(Edit::UpdateValidation {
            sheet: 0,
            index: 8,
            rule: p,
        })
        .unwrap();
        let x14 = |wb: &Workbook| match save_xlsx_preserving(&orig, wb) {
            Err(SaveError::Unsupported(m)) => assert!(m.contains("x14"), "{m}"),
            other => panic!("{other:?}"),
        };
        x14(&wb);
        wb.undo().unwrap();
        wb.apply(Edit::DeleteValidation { sheet: 0, index: 8 })
            .unwrap();
        x14(&wb);
        wb.undo().unwrap();
        assert_eq!(
            save_xlsx_preserving(&orig, &wb).unwrap(),
            save_xlsx_preserving(&orig, &open().1).unwrap()
        );
    }

    #[test]
    fn validation_save_inserts_in_schema_order() {
        let dv = r#"<dataValidations count="1"><dataValidation type="list" allowBlank="1" showInputMessage="1" showErrorMessage="1" sqref="F1:F2"><formula1>"a,b"</formula1></dataValidation></dataValidations>"#;
        // 条件付き書式の後ろ
        let orig = read("cond_basic.xlsx");
        let mut wb = open_xlsx_bytes(&orig).unwrap();
        let rule = list(vec![(1, 6, 2, 6)], "a,b");
        wb.apply(Edit::AddValidation {
            sheet: 0,
            rule: rule.clone(),
        })
        .unwrap();
        let x = sheet1(&save_xlsx_preserving(&orig, &wb).unwrap());
        assert!(
            x.ends_with(&format!("</conditionalFormatting>{dv}</worksheet>")),
            "{x}"
        );
        // pageMargins の前
        let orig = read("print_setup.xlsx");
        let mut wb = open_xlsx_bytes(&orig).unwrap();
        wb.apply(Edit::AddValidation { sheet: 0, rule }).unwrap();
        let x = sheet1(&save_xlsx_preserving(&orig, &wb).unwrap());
        assert!(x.contains(&format!("</sheetData>{dv}<pageMargins")), "{x}");
        // 足して消したら元のまま
        wb.apply(Edit::DeleteValidation { sheet: 0, index: 0 })
            .unwrap();
        assert!(!sheet1(&save_xlsx_preserving(&orig, &wb).unwrap()).contains("dataValidation"));
    }

    /// シートの追加と一緒でも、規則を変えたシートの部品に書く（並びの番号と部品の取り違えなし）。
    #[test]
    fn validation_save_with_added_sheet() {
        use std::io::{Cursor, Read};
        let part = |b: &[u8], name: &str| {
            let mut z = zip::ZipArchive::new(Cursor::new(b.to_vec())).unwrap();
            let mut s = String::new();
            z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
            s
        };
        let (orig, mut wb) = open();
        wb.apply(Edit::AddSheet { at: 0, name: None }).unwrap();
        let mut f = wb.validations(1)[0].clone();
        f.value1 = "p,q".into();
        wb.apply(Edit::UpdateValidation {
            sheet: 1,
            index: 0,
            rule: f.clone(),
        })
        .unwrap();
        let new = list(vec![(2, 2, 2, 2)], "n");
        wb.apply(Edit::AddValidation {
            sheet: 0,
            rule: new.clone(),
        })
        .unwrap();
        let saved = save_xlsx_preserving(&orig, &wb).unwrap();
        let x = sheet1(&saved);
        assert!(
            x.contains(r#"<dataValidations xWindow="10" count="9">"#),
            "{x}"
        );
        assert!(
            x.contains(r#"sqref="F1:F5"><formula1>"p,q"</formula1>"#),
            "{x}"
        );
        assert!(x.contains(IME_RULE), "{x}");
        let back = open_xlsx_bytes(&saved).unwrap();
        assert_eq!(back.validations(0), [new]);
        assert_eq!(back.validations(1)[7], f);
        assert_eq!(back.validations(1).len(), 9);
        // 新しいシートの部品には足した規則だけ
        let names: Vec<String> = zip::ZipArchive::new(Cursor::new(saved.clone()))
            .unwrap()
            .file_names()
            .filter_map(Result::ok)
            .map(|n| n.to_string())
            .filter(|n| n.starts_with("xl/worksheets/") && n != "xl/worksheets/sheet1.xml")
            .collect();
        assert_eq!(names.len(), 1, "{names:?}");
        let n = part(&saved, &names[0]);
        assert_eq!(n.matches("<dataValidation ").count(), 1, "{n}");
        assert!(n.contains(r#"<dataValidations count="1">"#), "{n}");
    }

    #[test]
    fn validation_save_with_row_insert() {
        let orig = read("cond_basic.xlsx");
        let mut wb = open_xlsx_bytes(&orig).unwrap();
        wb.apply(Edit::AddValidation {
            sheet: 0,
            rule: list(vec![(1, 6, 2, 6)], "a,b"),
        })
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
        let back = open_xlsx_bytes(&both).unwrap();
        assert_eq!(back.validations(0), wb.validations(0));
        assert_eq!(back.validations(0)[0].ranges, [(2, 6, 3, 6)]);
        wb.undo().unwrap();
        assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), alone);
    }
}

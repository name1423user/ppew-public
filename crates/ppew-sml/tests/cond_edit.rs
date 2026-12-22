//! SH-M3-10a（PLAN sheets M3-T07、AC-017）: 条件付き書式の追加・変更・削除・優先順位。
//! `cargo test -p ppew-sml conditional_format` で選ばれるように mod に入れる。

mod conditional_format {
    use ppew_sml::*;

    fn read(name: &str) -> Vec<u8> {
        let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(p).unwrap()
    }

    fn open() -> (Vec<u8>, Workbook) {
        let b = read("cond_basic.xlsx");
        let wb = open_xlsx_bytes(&b).unwrap();
        (b, wb)
    }

    fn fill(c: u32) -> CfStyle {
        CfStyle {
            fill: Some(c),
            ..Default::default()
        }
    }

    fn add(ranges: Vec<CellRange>, rule: CfRuleSpec) -> Edit {
        Edit::AddCondFormat {
            sheet: 0,
            ranges,
            rule,
        }
    }

    fn fills(wb: &Workbook, col: u32, rows: u32) -> Vec<Option<u32>> {
        (0..rows)
            .map(|r| wb.conditional_format(0, r, col).and_then(|d| d.fill))
            .collect()
    }

    #[test]
    fn conditional_format_list_reads_file_rules() {
        let (_, wb) = open();
        let l = wb.cond_formats(0);
        let kinds: Vec<_> = l
            .iter()
            .map(|i| (i.kind, i.sqref.as_str(), i.priority))
            .collect();
        assert_eq!(
            kinds,
            [
                ("セルの値", "A1:A4", 1),
                ("カラースケール", "B1:B3", 2),
                ("データバー", "C1:C3", 3),
                ("数式", "D1:D3", 4)
            ]
        );
        assert_eq!(l[0].ranges, vec![(1, 1, 4, 1)]);
        assert_eq!(
            l[0].rule,
            Some(CfRuleSpec::CellValue {
                op: CfOp::GreaterThan,
                value: "10".into(),
                value2: None,
                style: fill(0xFF0000),
            })
        );
        assert_eq!(
            l[1].rule,
            Some(CfRuleSpec::ColorScale {
                colors: vec![0xFFFFFF, 0xFF0000]
            })
        );
        assert_eq!(
            l[2].rule,
            Some(CfRuleSpec::DataBar {
                color: 0x638EC6,
                show_value: true
            })
        );
        assert_eq!(
            l[3].rule,
            Some(CfRuleSpec::Formula {
                formula: "=D1>1".into(),
                style: CfStyle {
                    text_color: Some(0x0000FF),
                    bold: Some(true),
                    ..Default::default()
                },
            })
        );
        assert!(wb.cond_formats(9).is_empty());
    }

    #[test]
    fn conditional_format_add_goes_first_and_move_swaps_winner() {
        let (_, mut wb) = open();
        // A = 5,10,11,20。既存の規則は > 10 で赤。足した規則（> 5 で緑）が先に当たる
        let rule = CfRuleSpec::CellValue {
            op: CfOp::GreaterThan,
            value: "5".into(),
            value2: None,
            style: fill(0x00FF00),
        };
        let a = wb.apply(add(vec![(1, 1, 4, 1)], rule.clone())).unwrap();
        assert!(a.cells.is_empty() && a.structure.is_none());
        assert_eq!(
            fills(&wb, 0, 4),
            [None, Some(0x00FF00), Some(0x00FF00), Some(0x00FF00)]
        );
        let l = wb.cond_formats(0);
        assert_eq!(
            (l[0].index, l[0].priority, l[0].rule.clone()),
            (4, 1, Some(rule))
        );
        assert_eq!(
            l.iter().map(|i| i.priority).collect::<Vec<_>>(),
            [1, 2, 3, 4, 5]
        );
        // 下げると、> 10 の行は赤が勝つ
        wb.apply(Edit::MoveCondFormat {
            sheet: 0,
            index: 4,
            up: false,
        })
        .unwrap();
        assert_eq!(
            fills(&wb, 0, 4),
            [None, Some(0x00FF00), Some(0xFF0000), Some(0xFF0000)]
        );
        assert_eq!(wb.cond_formats(0)[0].index, 0);
        // 一番先の規則を上げても何もしない（履歴に積まない）
        let before = wb.can_redo();
        wb.undo().unwrap();
        assert!(wb.can_redo() && !before);
        let top = wb.cond_formats(0)[0].index;
        wb.apply(Edit::MoveCondFormat {
            sheet: 0,
            index: top,
            up: true,
        })
        .unwrap();
        // 積まなかったのでやり直しの列は残る
        assert!(wb.can_redo());
        assert_eq!(fills(&wb, 0, 4)[2], Some(0x00FF00));
        // 足したのを元に戻すと元の表示
        wb.undo().unwrap();
        assert_eq!(
            fills(&wb, 0, 4),
            [None, None, Some(0xFF0000), Some(0xFF0000)]
        );
        assert_eq!(wb.cond_formats(0).len(), 4);
        wb.redo().unwrap();
        assert_eq!(fills(&wb, 0, 4)[1], Some(0x00FF00));
    }

    #[test]
    fn conditional_format_text_value_is_quoted_and_between() {
        let (_, mut wb) = open();
        // B = 1,2,3。between 2 と 3
        wb.apply(add(
            vec![(1, 2, 3, 2)],
            CfRuleSpec::CellValue {
                op: CfOp::Between,
                value: "2".into(),
                value2: Some("=1+2".into()),
                style: CfStyle {
                    bold: Some(true),
                    ..Default::default()
                },
            },
        ))
        .unwrap();
        let bold: Vec<_> = (0..3)
            .map(|r| wb.conditional_format(0, r, 1).and_then(|d| d.bold))
            .collect();
        assert_eq!(bold, [None, Some(true), Some(true)]);
        assert_eq!(
            wb.cond_formats(0)[0].rule,
            Some(CfRuleSpec::CellValue {
                op: CfOp::Between,
                value: "2".into(),
                value2: Some("=1+2".into()),
                style: CfStyle {
                    bold: Some(true),
                    ..Default::default()
                },
            })
        );
        // 2つ目の値が無いと断る
        let e = wb.apply(add(
            vec![(1, 2, 3, 2)],
            CfRuleSpec::CellValue {
                op: CfOp::NotBetween,
                value: "2".into(),
                value2: None,
                style: CfStyle::default(),
            },
        ));
        assert!(e.is_err());
        // 文字は " で囲んで比べる（"abc" に等しい、は数値のセルに当たらない）
        wb.apply(add(
            vec![(1, 1, 4, 1)],
            CfRuleSpec::CellValue {
                op: CfOp::Equal,
                value: "abc".into(),
                value2: None,
                style: fill(0x123456),
            },
        ))
        .unwrap();
        assert_eq!(
            wb.cond_formats(0)[0].rule.as_ref().map(|r| match r {
                CfRuleSpec::CellValue { value, .. } => value.clone(),
                _ => String::new(),
            }),
            Some("=\"abc\"".to_string())
        );
        assert!(!fills(&wb, 0, 4).contains(&Some(0x123456)));
    }

    #[test]
    fn conditional_format_top_bottom_and_rank_limits() {
        let (_, mut wb) = open();
        let tb = |bottom, rank, percent| {
            add(
                vec![(1, 1, 4, 1)],
                CfRuleSpec::TopBottom {
                    bottom,
                    rank,
                    percent,
                    style: fill(0x0000FF),
                },
            )
        };
        wb.apply(tb(false, 1, false)).unwrap();
        assert_eq!(
            fills(&wb, 0, 4),
            [None, None, Some(0xFF0000), Some(0x0000FF)]
        );
        wb.undo().unwrap();
        wb.apply(tb(true, 2, false)).unwrap();
        assert_eq!(
            fills(&wb, 0, 4),
            [
                Some(0x0000FF),
                Some(0x0000FF),
                Some(0xFF0000),
                Some(0xFF0000)
            ]
        );
        // 上限はちょうどなら通り、1つ超えると断る
        assert!(wb.apply(tb(false, CF_RANK_MAX, false)).is_ok());
        assert!(wb.apply(tb(false, CF_RANK_MAX + 1, false)).is_err());
        assert!(wb.apply(tb(false, 100, true)).is_ok());
        assert!(wb.apply(tb(false, 101, true)).is_err());
        assert!(wb.apply(tb(false, 0, false)).is_err());
    }

    #[test]
    fn conditional_format_data_bar_color_scale_formula() {
        let (_, mut wb) = open();
        // D = 1,2,3 にデータバー
        wb.apply(add(
            vec![(1, 4, 3, 4)],
            CfRuleSpec::DataBar {
                color: 0x00AA00,
                show_value: true,
            },
        ))
        .unwrap();
        let bars: Vec<_> = (0..3)
            .map(|r| {
                wb.conditional_format(0, r, 3)
                    .and_then(|d| d.data_bar)
                    .map(|b| (b.len, b.color))
            })
            .collect();
        assert_eq!(
            bars,
            [
                Some((1.0 / 3.0, 0x00AA00)),
                Some((2.0 / 3.0, 0x00AA00)),
                Some((1.0, 0x00AA00))
            ]
        );
        // B = 1,2,3 に3色（中は 50 百分位 = 2）
        wb.apply(add(
            vec![(1, 2, 3, 2)],
            CfRuleSpec::ColorScale {
                colors: vec![0x000000, 0x00FF00, 0xFFFFFF],
            },
        ))
        .unwrap();
        assert_eq!(
            fills(&wb, 1, 3),
            [Some(0x000000), Some(0x00FF00), Some(0xFFFFFF)]
        );
        assert!(
            wb.apply(add(
                vec![(1, 2, 3, 2)],
                CfRuleSpec::ColorScale { colors: vec![1] }
            ))
            .is_err()
        );
        // 数式は左上から見た相対参照（A1>10 を A1:A4 に）
        wb.apply(add(
            vec![(1, 1, 4, 1)],
            CfRuleSpec::Formula {
                formula: "=A1>10".into(),
                style: CfStyle {
                    italic: Some(true),
                    ..Default::default()
                },
            },
        ))
        .unwrap();
        let it: Vec<_> = (0..4)
            .map(|r| wb.conditional_format(0, r, 0).and_then(|d| d.italic))
            .collect();
        assert_eq!(it, [None, None, Some(true), Some(true)]);
        // 壊れた数式・範囲は断り、何も変えない
        let n = wb.cond_formats(0).len();
        assert!(
            wb.apply(add(
                vec![(1, 1, 4, 1)],
                CfRuleSpec::Formula {
                    formula: "=SUM(".into(),
                    style: CfStyle::default()
                }
            ))
            .is_err()
        );
        assert!(
            wb.apply(add(
                vec![],
                CfRuleSpec::DataBar {
                    color: 0,
                    show_value: true
                }
            ))
            .is_err()
        );
        assert!(
            wb.apply(add(
                vec![(0, 1, 1, 1)],
                CfRuleSpec::DataBar {
                    color: 0,
                    show_value: true
                }
            ))
            .is_err()
        );
        assert!(
            wb.apply(add(
                vec![(2, 1, 1, 1)],
                CfRuleSpec::DataBar {
                    color: 0,
                    show_value: true
                }
            ))
            .is_err()
        );
        assert_eq!(wb.cond_formats(0).len(), n);
    }

    #[test]
    fn conditional_format_update_delete_undo() {
        let (_, mut wb) = open();
        let rule = CfRuleSpec::CellValue {
            op: CfOp::LessThan,
            value: "11".into(),
            value2: None,
            style: fill(0x00FFFF),
        };
        wb.apply(Edit::UpdateCondFormat {
            sheet: 0,
            index: 0,
            ranges: vec![(1, 1, 2, 1), (4, 1, 4, 1)],
            rule: rule.clone(),
        })
        .unwrap();
        let l = wb.cond_formats(0);
        assert_eq!((l[0].sqref.as_str(), l[0].priority), ("A1:A2 A4", 1));
        assert_eq!(
            fills(&wb, 0, 4),
            [Some(0x00FFFF), Some(0x00FFFF), None, None]
        );
        wb.apply(Edit::DeleteCondFormat { sheet: 0, index: 1 })
            .unwrap();
        assert_eq!(fills(&wb, 1, 3), [None, None, None]);
        assert!(
            wb.apply(Edit::DeleteCondFormat { sheet: 0, index: 9 })
                .is_err()
        );
        assert!(
            wb.apply(Edit::UpdateCondFormat {
                sheet: 0,
                index: 9,
                ranges: vec![(1, 1, 1, 1)],
                rule
            })
            .is_err()
        );
        wb.undo().unwrap();
        assert_eq!(
            fills(&wb, 1, 3),
            [Some(0xFFFFFF), Some(0xFF8080), Some(0xFF0000)]
        );
        wb.undo().unwrap();
        assert_eq!(
            fills(&wb, 0, 4),
            [None, None, Some(0xFF0000), Some(0xFF0000)]
        );
    }

    #[test]
    fn conditional_format_save_back_to_original_after_undo() {
        let (orig, mut wb) = open();
        let saved = save_xlsx_preserving(&orig, &wb).unwrap();
        wb.apply(add(
            vec![(1, 1, 1, 1)],
            CfRuleSpec::DataBar {
                color: 1,
                show_value: true,
            },
        ))
        .unwrap();
        // 保存できる（SH-M5-1e3。中身は tests/cond_save.rs）
        assert_ne!(save_xlsx_preserving(&orig, &wb).unwrap(), saved);
        wb.undo().unwrap();
        assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), saved);
        // 消して元に戻しても同じ
        wb.apply(Edit::DeleteCondFormat { sheet: 0, index: 2 })
            .unwrap();
        assert_ne!(save_xlsx_preserving(&orig, &wb).unwrap(), saved);
        wb.undo().unwrap();
        assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), saved);
    }

    #[test]
    fn conditional_format_follows_row_insert() {
        let (_, mut wb) = open();
        wb.apply(Edit::InsertRows {
            sheet: 0,
            at: 1,
            count: 2,
        })
        .unwrap();
        assert_eq!(wb.cond_formats(0)[0].sqref, "A3:A6");
        assert_eq!(fills(&wb, 0, 6)[4..], [Some(0xFF0000), Some(0xFF0000)]);
    }
}

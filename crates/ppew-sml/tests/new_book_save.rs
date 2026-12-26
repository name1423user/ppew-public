//! 新しい表（元のファイルなし）に足したグラフ・ピボット・入力規則・フィルターを新しい .xlsx に保存する（D-180）。
#![allow(clippy::disallowed_methods)]

use ppew_sml::*;
use std::sync::Arc;

const TITLE: &str = "売上 & <合計>";

fn book() -> Workbook {
    let mut wb = new_workbook().unwrap();
    wb.set_save_target(SaveTarget::New);
    wb.apply(Edit::RenameSheet {
        sheet: 0,
        name: "売上 表".into(),
    })
    .unwrap();
    let rows = [
        ["店", "数", "金額"],
        ["東", "1", "=B2*10"],
        ["西", "2", "=B3*10"],
        ["東", "3", "=B4*10"],
        ["南", "4", "=B5*10"],
    ];
    for (r, row) in rows.iter().enumerate() {
        for (c, t) in row.iter().enumerate() {
            wb.set_input(0, r as i32 + 1, c as i32 + 1, t).unwrap();
        }
    }
    wb.apply(Edit::AddSheet { at: 1, name: None }).unwrap();
    wb
}

fn chart(sheet: u32, data: (i32, i32, i32, i32)) -> Edit {
    let at = |row, col| CellAnchor {
        row,
        col,
        ..Default::default()
    };
    Edit::AddChart {
        sheet,
        anchor: ChartAnchor::TwoCell {
            from: at(8, 2),
            to: at(20, 8),
        },
        spec: ChartSpec {
            kind: ppew_core::model::ChartKind::Pie,
            title: Some(TITLE.into()),
            legend: true,
            gridlines: false,
            x_title: None,
            y_title: None,
            colors: Vec::new(),
            data: Some((0, data)),
        },
    }
}

fn list_rule(sheet: u32, value1: &str) -> Edit {
    let rule = Validation {
        value1: value1.into(),
        ..Validation::new(vec![(2, 5, 9, 5)], ValidationKind::List)
    };
    Edit::AddValidation { sheet, rule }
}

fn filter() -> [Edit; 2] {
    [
        Edit::SetAutoFilter {
            sheet: 0,
            range: (1, 1, 5, 3),
        },
        Edit::SetFilterColumn {
            sheet: 0,
            col: 1,
            cond: Some(FilterCond::Values {
                values: vec!["東".into()],
                blanks: false,
            }),
        },
    ]
}

/// 保存して開き直し、値・式・足した中身が同じことを確かめる。
fn round(wb: &Workbook, name: &str) -> Workbook {
    let out = save_xlsx_new(wb).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    if let Some(d) = std::env::var_os("PPEW_DUMP_TMP") {
        std::fs::write(std::path::Path::new(&d).join(format!("{name}.xlsx")), &out).unwrap();
    }
    let back = open_xlsx_bytes(&out).unwrap();
    assert_eq!(back.warnings(), &[] as &[String]);
    assert_eq!(back.sheet_names(), wb.sheet_names());
    for s in 0..wb.sheet_names().len() as u32 {
        for r in 1..=30 {
            for c in 1..=8 {
                assert_eq!(
                    back.cell_input(s, r, c),
                    wb.cell_input(s, r, c),
                    "{s} {r} {c}"
                );
                assert_eq!(back.value(s, r, c), wb.value(s, r, c), "{s} {r} {c}");
            }
        }
        assert_eq!(back.auto_filter(s), wb.auto_filter(s));
        assert_eq!(back.validations(s), wb.validations(s));
        assert_eq!(back.cond_formats(s).len(), wb.cond_formats(s).len());
        let (now, was) = (back.charts(s), wb.charts(s));
        assert_eq!(now.len(), was.len());
        for (i, (a, b)) in now.iter().zip(&was).enumerate() {
            assert_eq!(a.anchor, b.anchor);
            let (ChartContent::Chart(x), ChartContent::Chart(y)) = (&a.content, &b.content) else {
                panic!("描けるグラフのはず");
            };
            assert_eq!(
                (&x.categories, x.series.len()),
                (&y.categories, y.series.len())
            );
            assert_eq!(x.series[0].values, y.series[0].values);
            assert_eq!(back.chart_spec(s, i), wb.chart_spec(s, i));
        }
        assert_eq!(back.pivots(s).len(), wb.pivots(s).len());
    }
    // 保存したものは、そのまま往復保存できる
    let same = save_xlsx_preserving(&out, &back).unwrap();
    assert_eq!(same, out, "{name}");
    back
}

fn pivot() -> Edit {
    Edit::AddPivot {
        source_sheet: 0,
        source: (1, 1, 5, 3),
        dest: PivotDest::NewSheet {
            at: 1,
            name: Some("集計".into()),
        },
        rows: vec![AxisField::Field(0)],
        cols: vec![],
        pages: vec![],
        data: vec![DataField {
            field: 2,
            name: "合計 / 金額".into(),
            subtotal: Subtotal::Sum,
        }],
    }
}

fn cond() -> Edit {
    Edit::AddCondFormat {
        sheet: 0,
        ranges: vec![(2, 2, 5, 2)],
        rule: CfRuleSpec::CellValue {
            op: CfOp::GreaterThan,
            value: "2".into(),
            value2: None,
            style: CfStyle {
                fill: Some(0xff_0000),
                ..Default::default()
            },
        },
    }
}

/// 1つずつと、全部まとめて。
#[test]
fn new_book_extras_round_trip() {
    let one = |name: &str, edits: Vec<Edit>| {
        let mut wb = book();
        for e in edits {
            wb.apply(e.clone()).unwrap_or_else(|m| panic!("{e:?}: {m}"));
        }
        round(&wb, name)
    };
    one("plain", vec![]);
    one(
        "chart",
        vec![chart(0, (1, 1, 5, 2)), chart(1, (1, 1, 5, 2))],
    );
    one("filter", filter().to_vec());
    one(
        "rules",
        vec![list_rule(0, "a,b"), list_rule(1, "='売上 表'!$A$2:$A$5")],
    );
    one("cond", vec![cond()]);
    one("pivot", vec![pivot()]);
    let mut all = vec![chart(0, (1, 1, 5, 2)), list_rule(0, "a,b"), cond()];
    all.extend(filter());
    all.extend([chart(1, (1, 1, 5, 2)), pivot()]);
    let back = one("all", all);
    // 隠した行（西・南）はフィルターのまま残る
    let hidden = &back.auto_filter(0).unwrap().hidden;
    assert_eq!(hidden.iter().copied().collect::<Vec<_>>(), [3, 5]);
    assert_eq!(back.pivots(1).len(), 1);
}

/// 新しい表でも、足した中身と行・列の挿入削除・シートの操作を、どの順の3手でも混ぜて保存できる。
#[test]
fn new_book_mixes_extras_with_structure_and_sheet_ops() {
    let ins = |sheet| Edit::InsertRows {
        sheet,
        at: 2,
        count: 2,
    };
    let col = Edit::InsertColumns {
        sheet: 0,
        at: 2,
        count: 1,
    };
    let del = Edit::DeleteRows {
        sheet: 0,
        at: 3,
        count: 1,
    };
    let steps = [
        chart(0, (1, 1, 5, 2)),
        chart(1, (1, 1, 5, 2)),
        list_rule(0, "='売上 表'!$A$2:$A$5"),
        list_rule(1, "='売上 表'!$A$2:$A$5"),
        filter()[0].clone(),
        ins(0),
        ins(1),
        col,
        del,
        Edit::AddSheet { at: 0, name: None },
        Edit::MoveSheet { sheet: 0, to: 1 },
        Edit::DuplicateSheet { sheet: 0 },
        Edit::DeleteSheet { sheet: 0 },
        Edit::RenameSheet {
            sheet: 0,
            name: "It's 1".into(),
        },
    ];
    let mut refused = std::collections::BTreeMap::<String, usize>::new();
    let all = std::env::var_os("PPEW_ALL_TRIPLES").is_some();
    for (i, a) in steps.iter().enumerate() {
        for (j, b) in steps.iter().enumerate() {
            for (k, c) in steps.iter().enumerate() {
                // 全部（2,744 通り、約3分）は保存を変えたときに回す
                if !all && !(i + 3 * j + 9 * k).is_multiple_of(11) {
                    continue;
                }
                let mut wb = book();
                for e in [a, b, c] {
                    if let Err(m) = wb.apply(e.clone()) {
                        *refused.entry(m).or_default() += 1;
                    }
                }
                round(&wb, &format!("mix-{i}-{j}-{k}"));
                while wb.can_undo() {
                    wb.undo().unwrap();
                }
                assert!(wb.charts(0).is_empty() && wb.charts(1).is_empty());
            }
        }
    }
    println!("{refused:#?}");
    // 保存のために断ったものは無い
    assert!(refused.keys().all(|m| !m.contains("保存")), "{refused:#?}");
}

/// グラフの参照・範囲・置き場所は、挿入削除と並べ替えに付いていく（開いた本も同じ。元に戻る）。
#[test]
fn charts_follow_structure_and_sheet_moves() {
    let mut wb = book();
    wb.apply(chart(1, (1, 1, 5, 2))).unwrap();
    wb.apply(chart(0, (1, 1, 5, 2))).unwrap();
    let bytes: Arc<[u8]> = save_xlsx_new(&wb).unwrap().into();
    let mut opened = open_xlsx_bytes(&bytes).unwrap();
    opened.set_save_target(SaveTarget::Preserving(bytes.clone()));
    for (mut wb, from_file) in [(wb, false), (opened, true)] {
        let values = |wb: &Workbook, s| {
            let ChartContent::Chart(c) = &wb.charts(s)[0].content else {
                panic!("描けるグラフのはず");
            };
            c.series[0].values.clone()
        };
        let (was, spec) = (values(&wb, 1), wb.chart_spec(1, 0));
        let anchor = wb.charts(1)[0].anchor;
        assert_eq!(was, [1.0, 2.0, 3.0, 4.0].map(Some));
        wb.apply(Edit::InsertRows {
            sheet: 0,
            at: 1,
            count: 3,
        })
        .unwrap();
        assert_eq!(values(&wb, 1), was);
        assert_eq!(wb.chart_spec(1, 0).unwrap().data, Some((0, (4, 1, 8, 2))));
        let ChartAnchor::TwoCell { from, .. } = wb.charts(0)[0].anchor else {
            panic!("セルに合わせた置き方のはず");
        };
        assert_eq!((from.row, from.col), (11, 2));
        assert_eq!(wb.charts(1)[0].anchor, anchor);
        wb.apply(Edit::MoveSheet { sheet: 0, to: 1 }).unwrap();
        assert_eq!(wb.chart_spec(0, 0).unwrap().data, Some((1, (4, 1, 8, 2))));
        assert_eq!(values(&wb, 0), was);
        let out = match from_file {
            true => save_xlsx_preserving(&bytes, &wb),
            false => save_xlsx_new(&wb),
        };
        let back = open_xlsx_bytes(&out.unwrap()).unwrap();
        assert_eq!(back.chart_spec(0, 0), wb.chart_spec(0, 0));
        assert_eq!(back.charts(1)[0].anchor, wb.charts(1)[0].anchor);
        assert_eq!(values(&back, 0), was);
        wb.undo().unwrap();
        wb.undo().unwrap();
        assert_eq!(wb.chart_spec(1, 0), spec);
        assert_eq!(values(&wb, 1), was);
    }
}

/// 新しいシートのピボットは「行ラベル」が切れない幅にする。
#[test]
fn a_new_pivot_sheet_is_wide_enough_for_its_labels() {
    let mut wb = new_workbook().unwrap();
    for (r, row) in [["品", "数"], ["りんご", "1"]].iter().enumerate() {
        for (c, text) in row.iter().enumerate() {
            wb.set_input(0, r as i32 + 1, c as i32 + 1, text).unwrap();
        }
    }
    let Edit::AddPivot { data, .. } = pivot() else {
        unreachable!()
    };
    wb.apply(Edit::AddPivot {
        source_sheet: 0,
        source: (1, 1, 2, 2),
        dest: PivotDest::NewSheet { at: 1, name: None },
        rows: vec![AxisField::Field(0)],
        cols: vec![],
        pages: vec![],
        data: vec![DataField {
            field: 1,
            ..data[0].clone()
        }],
    })
    .unwrap();
    assert_eq!(wb.cell_text(1, 3, 1), "行ラベル");
    let width = wb
        .col_widths(1)
        .into_iter()
        .find(|(c, _)| *c == 0)
        .map(|w| w.1);
    assert!(width.is_some_and(|w| w >= 70.0), "{width:?}");
}

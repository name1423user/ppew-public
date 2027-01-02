//! M4-T01: シートの中のグラフの位置・種類・値の参照・往復（`cargo test -p ppew-sml chart_render`）。

mod chart_render {
    use ppew_core::chart::chart_display_list;
    use ppew_core::display_list::Size;
    use ppew_core::layout::FontSystem;
    use ppew_core::model::{Chart, ChartKind, ChartSeries};
    use ppew_core::package::{Limits, open_package_bytes};
    use ppew_ooxml::{PartChanges, save_with_changes_to_vec};
    use ppew_sml::SheetPicture;
    use ppew_sml::{
        CHART_RANGE_MAX_CELLS, CellAnchor, ChartAnchor, ChartContent, Edit, SheetChart, Value,
        Workbook, open_xlsx_bytes, save_xlsx_preserving,
    };

    fn fixture() -> Vec<u8> {
        let p = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/sheet_charts.xlsx"
        );
        std::fs::read(p).expect("見本を読めない")
    }

    fn cell(row: i32, col: i32, row_off: i64, col_off: i64) -> CellAnchor {
        CellAnchor {
            row,
            col,
            row_off,
            col_off,
        }
    }

    fn two(c0: i32, r0: i32, c1: i32, r1: i32) -> ChartAnchor {
        ChartAnchor::TwoCell {
            from: cell(r0 + 1, c0 + 1, 0, 0),
            to: cell(r1 + 1, c1 + 1, 0, 0),
        }
    }

    fn chart(anchor: ChartAnchor, n: &str, content: ChartContent) -> SheetChart {
        let part = if n.is_empty() {
            String::new()
        } else {
            format!("/xl/charts/{n}.xml")
        };
        SheetChart {
            anchor,
            part,
            content,
            gridlines: false,
            axis_titles: Default::default(),
        }
    }

    fn kind(k: &str) -> ChartContent {
        ChartContent::Unsupported(k.into())
    }

    /// 見本の5種類の中身（系列は Data の B 列 1 つ。`b` は B2:B4 の値）。
    fn drawn(kind: ChartKind, b: [f64; 3]) -> ChartContent {
        let scatter = kind == ChartKind::Scatter;
        let categories = if scatter {
            vec![]
        } else {
            vec!["Q1".into(), "Q2".into(), "Q3".into()]
        };
        let x_values = if scatter {
            vec![Some(1.0), Some(2.0), Some(3.0)]
        } else {
            vec![]
        };
        ChartContent::Chart(Chart {
            data_labels: None,
            legend_bottom: false,
            text_pt: None,
            // 見本の散布図の軸には目盛線が無い。
            hide_gridlines: scatter,
            kind,
            title: None,
            categories,
            series: vec![ChartSeries {
                name: "Sales".into(),
                values: b.map(Some).to_vec(),
                x_values,
                color: None,
            }],
            show_legend: true,
        })
    }

    const FIVE: [ChartKind; 5] = [
        ChartKind::Bar,
        ChartKind::Line,
        ChartKind::Pie,
        ChartKind::Scatter,
        ChartKind::Area,
    ];

    /// Data シートのグラフ（`charts(sheet)` の並び順）。
    fn data_charts(b: [f64; 3]) -> Vec<SheetChart> {
        let first = ChartAnchor::TwoCell {
            from: cell(6, 1, 19050, 9525),
            to: cell(21, 6, 0, 0),
        };
        let [bar, line, pie, scatter, area] = FIVE.map(|k| drawn(k, b));
        vec![
            chart(first, "chart1", bar),
            chart(two(6, 5, 11, 20), "chart2", line),
            chart(
                ChartAnchor::OneCell {
                    from: cell(23, 1, 0, 0),
                    cx: 3_000_000,
                    cy: 2_000_000,
                },
                "chart3",
                pie,
            ),
            chart(
                ChartAnchor::Absolute {
                    x: 100,
                    y: 200,
                    cx: 4_000_000,
                    cy: 3_000_000,
                },
                "chart4",
                scatter,
            ),
            chart(two(12, 5, 17, 20), "chart5", area),
            chart(two(12, 22, 17, 37), "chart6", kind("radarChart")),
            // 組み合わせは要素名を + でつなぐ
            chart(two(18, 5, 23, 20), "chart7", kind("barChart+lineChart")),
            // 壊れた XML は枠だけ（ファイルは開ける）
            chart(two(18, 22, 23, 37), "chart8", ChartContent::Broken),
            // chartex（mc:Fallback の代わりの図形は見ない）
            chart(two(24, 5, 29, 20), "chartEx1", kind("cx:chart")),
            // 関係の無い r:id
            chart(two(24, 22, 29, 37), "", ChartContent::Broken),
            // 画像のアンカー（30,5）。関係の無い r:embed・大きさの無い spPr は表示できない写真のまま
            chart(
                two(30, 5, 32, 8),
                "",
                ChartContent::Picture(SheetPicture {
                    data: Vec::new().into(),
                    format: None,
                }),
            ),
            // 3D は未対応の枠
            chart(two(30, 22, 35, 37), "chart10", kind("bar3DChart")),
        ]
    }

    /// 2枚目のシート（`My 'Q' Sheet`）のグラフ。値はそのシートの A1。
    fn q_charts(a1: f64) -> Vec<SheetChart> {
        let c = Chart {
            kind: ChartKind::Bar,
            series: vec![ChartSeries {
                values: vec![Some(a1)],
                ..Default::default()
            }],
            ..Default::default()
        };
        vec![chart(two(1, 1, 4, 10), "chart11", ChartContent::Chart(c))]
    }

    fn sheet_charts(wb: &Workbook) -> Vec<Vec<SheetChart>> {
        (0..wb.sheet_names().len() as u32)
            .map(|s| wb.charts(s))
            .collect()
    }

    #[test]
    fn chart_render_positions_and_kinds() {
        let wb = open_xlsx_bytes(&fixture()).expect("開けない");
        // 保存値は [10,20,30] で系列名の保存値は空、今のセルは同じ値と "Sales"
        assert_eq!(wb.charts(0), data_charts([10.0, 20.0, 30.0]));
        // 保存値は 7、今の A1 は 5
        assert_eq!(wb.charts(1), q_charts(5.0));
        assert_eq!(wb.charts(2), vec![]);
        assert_eq!(wb.charts(99), vec![]);
    }

    fn anchors_of(charts: Vec<SheetChart>) -> Vec<ChartAnchor> {
        charts.into_iter().map(|c| c.anchor).collect()
    }

    fn sheet_anchors(wb: &Workbook) -> Vec<Vec<ChartAnchor>> {
        (0..wb.sheet_names().len() as u32)
            .map(|s| wb.chart_anchors(s))
            .collect()
    }

    #[test]
    fn chart_render_anchors_only() {
        let mut wb = open_xlsx_bytes(&fixture()).expect("開けない");
        let data = anchors_of(data_charts([10.0, 20.0, 30.0]));
        let q = anchors_of(q_charts(5.0));
        // 一番下・右のアンカー（chart10 の to = 行 38・列 36、chartEx1 の to = 行 21・列 30）も入る
        assert_eq!(data[8], two(24, 5, 29, 20));
        assert_eq!(data[11], two(30, 22, 35, 37));
        assert_eq!(sheet_anchors(&wb), vec![data.clone(), q.clone()]);
        assert_eq!(wb.chart_anchors(2), vec![]);
        assert_eq!(wb.chart_anchors(99), vec![]);
        // シートの移動・追加・削除と元に戻すに付いて回る
        let steps = [
            (
                Edit::MoveSheet { sheet: 0, to: 1 },
                vec![q.clone(), data.clone()],
            ),
            (
                Edit::AddSheet {
                    at: 0,
                    name: Some("New".into()),
                },
                vec![vec![], data.clone(), q.clone()],
            ),
            (Edit::DeleteSheet { sheet: 0 }, vec![q.clone()]),
        ];
        for (edit, expected) in steps {
            let before = sheet_anchors(&wb);
            wb.apply(edit.clone()).expect("操作できない");
            assert_eq!(sheet_anchors(&wb), expected, "{edit:?}");
            wb.undo().expect("戻せない");
            assert_eq!(sheet_anchors(&wb), before, "{edit:?} を戻した");
        }
    }

    #[test]
    fn chart_render_series_follow_cell_edits() {
        let mut wb = open_xlsx_bytes(&fixture()).expect("開けない");
        wb.set_input(0, 2, 2, "15").expect("入力できない");
        wb.set_input(0, 1, 2, "Revenue").expect("入力できない");
        wb.set_input(0, 3, 1, "Mid").expect("入力できない");
        wb.set_input(0, 3, 3, "9").expect("入力できない");
        wb.set_input(1, 1, 1, "8").expect("入力できない");
        let ChartContent::Chart(bar) = &wb.charts(0)[0].content else {
            panic!("棒が描けない");
        };
        assert_eq!(bar.categories, ["Q1", "Mid", "Q3"]);
        assert_eq!(bar.series[0].name, "Revenue");
        // B4 = B2+B3 も計算し直した値
        assert_eq!(bar.series[0].values, [Some(15.0), Some(20.0), Some(35.0)]);
        let ChartContent::Chart(sc) = &wb.charts(0)[3].content else {
            panic!("散布図が描けない");
        };
        assert_eq!(sc.series[0].x_values, [Some(1.0), Some(9.0), Some(3.0)]);
        assert_eq!(wb.charts(1), q_charts(8.0));
        // 数でないセルは空の点
        wb.set_input(0, 3, 2, "abc").expect("入力できない");
        let ChartContent::Chart(line) = &wb.charts(0)[1].content else {
            panic!("折れ線が描けない");
        };
        assert_eq!(line.series[0].values, [Some(15.0), None, None]);
    }

    #[test]
    fn chart_render_refs_follow_sheet_rename() {
        let mut wb = open_xlsx_bytes(&fixture()).expect("開けない");
        wb.set_input(0, 2, 2, "15").expect("入力できない");
        // 名前を変えても c:f の `Data!` が新しい名前を追う（SH-M5-1b。以前は保存値に戻っていた）
        wb.apply(Edit::RenameSheet {
            sheet: 0,
            name: "Other".into(),
        })
        .expect("名前を変えられない");
        let ChartContent::Chart(bar) = &wb.charts(0)[0].content else {
            panic!("棒が描けない");
        };
        assert_eq!(bar.series[0].values, [Some(15.0), Some(20.0), Some(35.0)]);
        assert_eq!(bar.series[0].name, "Sales");
        assert_eq!(bar.categories, ["Q1", "Q2", "Q3"]);
        // 元に戻すと参照も元の名前（値は今のセル）
        wb.undo().expect("戻せない");
        let ChartContent::Chart(bar) = &wb.charts(0)[0].content else {
            panic!("棒が描けない");
        };
        assert_eq!(bar.series[0].values, [Some(15.0), Some(20.0), Some(35.0)]);
    }

    #[test]
    fn chart_render_charts_follow_sheet_moves() {
        let mut wb = open_xlsx_bytes(&fixture()).expect("開けない");
        let data = data_charts([10.0, 20.0, 30.0]);
        let q = q_charts(5.0);
        let steps = [
            (
                Edit::MoveSheet { sheet: 0, to: 1 },
                vec![q.clone(), data.clone()],
            ),
            (
                Edit::AddSheet {
                    at: 0,
                    name: Some("New".into()),
                },
                vec![vec![], data.clone(), q.clone()],
            ),
            (Edit::DeleteSheet { sheet: 0 }, vec![q.clone()]),
        ];
        for (edit, expected) in steps {
            let before = sheet_charts(&wb);
            assert_eq!(before, vec![data.clone(), q.clone()]);
            wb.apply(edit.clone()).expect("操作できない");
            let after = sheet_charts(&wb);
            assert_eq!(after, expected, "{edit:?}");
            wb.undo().expect("戻せない");
            assert_eq!(sheet_charts(&wb), before, "{edit:?} を戻した");
            wb.redo().expect("やり直せない");
            assert_eq!(sheet_charts(&wb), after, "{edit:?} をやり直した");
            wb.undo().expect("戻せない");
        }
    }

    #[test]
    fn chart_render_deleted_sheet_charts_do_not_reappear() {
        let mut wb = open_xlsx_bytes(&fixture()).expect("開けない");
        // 一番大きい id のシートを消して足す（IronCalc の既定は同じ id を付け直すが、PPEW は新しい id を渡す。SH-M5-1b）
        wb.apply(Edit::DeleteSheet { sheet: 1 }).expect("消せない");
        wb.apply(Edit::AddSheet {
            at: 1,
            name: Some("New".into()),
        })
        .expect("足せない");
        assert_eq!(wb.charts(1), vec![]);
        assert_eq!(wb.charts(0), data_charts([10.0, 20.0, 30.0]));
        wb.undo().expect("戻せない");
        wb.undo().expect("戻せない");
        assert_eq!(wb.charts(1), q_charts(5.0));
    }

    #[test]
    fn chart_render_five_kinds_draw() {
        let wb = open_xlsx_bytes(&fixture()).expect("開けない");
        let mut fonts = FontSystem::bundled_only();
        let size = Size {
            width: 360.0,
            height: 216.0,
        };
        let drawn: Vec<ChartKind> = wb
            .charts(0)
            .iter()
            .filter_map(|c| match &c.content {
                ChartContent::Chart(ch) => {
                    let list = chart_display_list(ch, size, &mut fonts);
                    assert!(list.is_some_and(|l| !l.items.is_empty()), "{:?}", ch.kind);
                    Some(ch.kind.clone())
                }
                _ => None,
            })
            .collect();
        assert_eq!(drawn, FIVE);
    }

    #[test]
    fn chart_render_values_follow_cells() {
        let mut wb = open_xlsx_bytes(&fixture()).expect("開けない");
        let r = "Data!$B$2:$B$4";
        assert_eq!(
            wb.range_numbers(r),
            Some(vec![Some(10.0), Some(20.0), Some(30.0)])
        );
        wb.set_input(0, 2, 2, "15").expect("入力できない");
        assert_eq!(
            wb.range_numbers(r),
            Some(vec![Some(15.0), Some(20.0), Some(35.0)])
        );
        // 文字・空のセルは None（分類は表示文字）
        assert_eq!(wb.range_numbers("Data!A1:A3"), Some(vec![None, None, None]));
        assert_eq!(
            wb.range_texts("Data!$A$2:$A$4"),
            Some(vec!["Q1".into(), "Q2".into(), "Q3".into()])
        );
        assert_eq!(wb.range_texts("Data!$B$1"), Some(vec!["Sales".into()]));
        // 2次元は行ごと
        assert_eq!(
            wb.range_numbers("Data!$B$3:$C$4"),
            Some(vec![Some(20.0), Some(2.0), Some(35.0), Some(3.0)])
        );
        assert_eq!(
            wb.range_numbers("'My ''Q'' Sheet'!$A$1"),
            Some(vec![Some(5.0)])
        );
    }

    #[test]
    fn chart_render_unreadable_refs_fall_back() {
        let wb = open_xlsx_bytes(&fixture()).expect("開けない");
        for r in [
            "Nope!$A$1",
            "(Data!$B$2,Data!$B$4)",
            "Data!$B$2,Data!$B$4",
            "Data!$B$2,$B$4",
            "MyName",
            "Data!$B:$B",
            "Data!$A$0",
            "'My ''Q'' Sheet!$A$1",
            "",
        ] {
            assert_eq!(wb.range_numbers(r), None, "{r}");
            assert_eq!(wb.range_texts(r), None, "{r}");
        }
    }

    #[test]
    fn chart_render_range_limit_exact_and_one_over() {
        let wb = open_xlsx_bytes(&fixture()).expect("開けない");
        let max = CHART_RANGE_MAX_CELLS;
        let ok = wb.range_numbers(&format!("Data!$A$1:$A${max}"));
        assert_eq!(ok.map(|v| v.len() as u64), Some(max));
        assert_eq!(wb.range_numbers(&format!("Data!$A$1:$A${}", max + 1)), None);
        // 2列（A 列から始まらない）: 行数×列数で数える
        let half = max / 2;
        let ok = wb.range_numbers(&format!("Data!$B$1:$C${half}"));
        assert_eq!(ok.map(|v| v.len() as u64), Some(max));
        assert_eq!(
            wb.range_numbers(&format!("Data!$B$1:$C${}", half + 1)),
            None
        );
        // 列の端・行の端は読める、その外は読まない
        assert_eq!(wb.range_numbers("Data!XFD1048576"), Some(vec![None]));
        assert_eq!(wb.range_numbers("Data!XFE1"), None);
        assert_eq!(wb.range_numbers("Data!A1048577"), None);
    }

    #[test]
    fn chart_render_scatter_x_follows_cells_that_become_text() {
        let mut wb = open_xlsx_bytes(&fixture()).expect("開けない");
        for r in 2..=4 {
            wb.set_input(0, r, 3, "x").expect("入力できない");
        }
        let ChartContent::Chart(c) = &wb.charts(0)[3].content else {
            panic!("散布図が読めない");
        };
        assert_eq!(c.kind, ChartKind::Scatter);
        assert_eq!(c.series[0].x_values, vec![None, None, None]);
    }

    #[test]
    fn chart_render_infinite_cells_are_not_numbers() {
        let pkg = open_package_bytes(fixture(), &Limits::default()).expect("開けない");
        let sheet = pkg
            .read_part("/xl/worksheets/sheet1.xml")
            .expect("読めない");
        let sheet = String::from_utf8(sheet).expect("UTF-8");
        let sheet = sheet
            .replace(r#"<c r="C2"><v>1</v>"#, r#"<c r="C2"><v>1e999</v>"#)
            .replace(r#"<c r="C3"><v>2</v>"#, r#"<c r="C3"><v>inf</v>"#)
            .replace(r#"<c r="C4"><v>3</v>"#, r#"<c r="C4"><v>NaN</v>"#);
        let mut wb =
            open_xlsx_bytes(&with_part("/xl/worksheets/sheet1.xml", &sheet)).expect("開けない");
        wb.set_input(0, 5, 3, "=1E308*10").expect("入力できない");
        wb.set_input(0, 6, 3, "1e999").expect("入力できない");
        // 読み込み・入力・計算のどれでも、無限大は数値のセルにならない（range_numbers の is_finite の根拠）
        for r in 2..=6 {
            let v = wb.value(0, r, 3);
            assert!(
                !matches!(v, Value::Number(n) if !n.is_finite()),
                "{r}: {v:?}"
            );
        }
    }

    /// 見本の部品を1つ差し替えた .xlsx。
    fn with_part(name: &str, xml: &str) -> Vec<u8> {
        let pkg = open_package_bytes(fixture(), &Limits::default()).expect("開けない");
        let mut ch = PartChanges::new();
        ch.insert(name.to_string(), xml.as_bytes().to_vec());
        save_with_changes_to_vec(&pkg, &ch).expect("書けない")
    }

    #[test]
    fn chart_render_external_and_non_relationship_targets_are_not_charts() {
        let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart";
        let rels = format!(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel}" Target="../charts/chart1.xml" TargetMode="Internal"/><Relationship Id="rId2" Type="{rel}" Target="../charts/chart2.xml" TargetMode="External"/><Foo Id="rId77" Type="{rel}" Target="../charts/chart1.xml"/></Relationships>"#
        );
        let wb = open_xlsx_bytes(&with_part("/xl/drawings/_rels/drawing1.xml.rels", &rels))
            .expect("開けない");
        let got = wb.charts(0);
        assert_eq!(got[0], data_charts([10.0, 20.0, 30.0])[0]);
        // 外部のグラフ・Relationship でない要素の r:id は関係の無い r:id と同じ
        for i in [1, 9] {
            assert_eq!(got[i].part, "", "{i}");
            assert_eq!(got[i].content, ChartContent::Broken, "{i}");
        }
    }

    #[test]
    fn chart_render_parts_are_kept_on_save() {
        let orig = fixture();
        let mut wb = open_xlsx_bytes(&orig).expect("開けない");
        wb.set_input(0, 2, 2, "15").expect("入力できない");
        let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
        let (a, b) = (
            open_package_bytes(orig, &Limits::default()).expect("開けない"),
            open_package_bytes(out, &Limits::default()).expect("開けない"),
        );
        let names: Vec<String> = a
            .part_names()
            .filter(|n| n.contains("/drawings/") || n.contains("/charts/"))
            .map(str::to_string)
            .collect();
        assert_eq!(names.len(), 15, "{names:?}");
        for n in names {
            assert_eq!(a.read_part(&n).ok(), b.read_part(&n).ok(), "{n} が変わった");
        }
        // 保存したファイルからも同じグラフが読める
        let again = open_xlsx_bytes(&save_xlsx_preserving(&fixture(), &wb).expect("保存"))
            .expect("開けない");
        assert_eq!(sheet_charts(&again), sheet_charts(&wb));
        assert_eq!(again.charts(0), data_charts([15.0, 20.0, 35.0]));
    }
}

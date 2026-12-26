//! SH-M4-2a: グラフの作成・変更・移動・削除と保存（`cargo test -p ppew-sml chart_edit_roundtrip`）。
#![allow(clippy::disallowed_methods)]

mod chart_edit_roundtrip {
    use ppew_core::model::{ChartKind, Color};
    use ppew_sml::{
        CellAnchor, ChartAnchor, ChartContent, ChartSpec, Edit, SheetChart, Value, Workbook,
        open_xlsx_bytes, save_xlsx_preserving,
    };
    use std::collections::BTreeMap;
    use std::io::{Cursor, Read};

    fn fixture(name: &str) -> Vec<u8> {
        let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(p).expect("見本を読めない")
    }

    fn entries(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
        let mut out = BTreeMap::new();
        for i in 0..z.len() {
            let mut f = z.by_index(i).expect("部品");
            let name = f.name().expect("名前").to_string();
            let mut data = Vec::new();
            f.read_to_end(&mut data).expect("読めない");
            out.insert(name, data);
        }
        out
    }

    fn text(e: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
        String::from_utf8(e[name].clone()).expect("UTF-8")
    }

    /// `changed` 以外の部品が元とバイト単位で同じ。
    fn same_except(orig: &[u8], saved: &[u8], changed: &[&str]) {
        let (a, b) = (entries(orig), entries(saved));
        assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
        for (k, v) in &a {
            if changed.contains(&k.as_str()) {
                assert_ne!(v, &b[k], "{k} が変わっていない");
            } else {
                assert_eq!(v, &b[k], "{k} が変わった");
            }
        }
    }

    /// `c:plotArea` の直下の要素名。
    fn plot_children(xml: &str) -> Vec<String> {
        use quick_xml::events::Event;
        let mut r = quick_xml::Reader::from_str(xml);
        let (mut path, mut out) = (Vec::<String>::new(), Vec::new());
        loop {
            match r.read_event().expect("XML") {
                Event::Start(e) => {
                    let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                    if path.last().is_some_and(|p| p == "plotArea") {
                        out.push(name.clone());
                    }
                    path.push(name);
                }
                Event::Empty(e) if path.last().is_some_and(|p| p == "plotArea") => {
                    out.push(String::from_utf8_lossy(e.local_name().as_ref()).into_owned());
                }
                Event::End(_) => {
                    path.pop();
                }
                Event::Eof => return out,
                _ => {}
            }
        }
    }

    /// 環境変数 PPEW_SML_DUMP があれば保存したファイルを書き出す（openpyxl での確かめ用）。
    fn dump(name: &str, bytes: &[u8]) {
        if let Ok(dir) = std::env::var("PPEW_SML_DUMP") {
            std::fs::write(format!("{dir}/{name}"), bytes).expect("書けない");
        }
    }

    /// 部品名を除いた中身（作ったばかりのグラフは保存するまで部品名が空）。
    fn no_part(mut v: Vec<SheetChart>) -> Vec<SheetChart> {
        v.iter_mut().for_each(|c| c.part.clear());
        v
    }

    fn rgb(hex: u32) -> Option<Color> {
        Some(Color::rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8))
    }

    fn open() -> (Vec<u8>, Workbook) {
        let b = fixture("chart_edit.xlsx");
        let wb = open_xlsx_bytes(&b).expect("開けない");
        (b, wb)
    }

    fn bar_spec() -> ChartSpec {
        ChartSpec {
            kind: ChartKind::Bar,
            title: Some("売上と費用".into()),
            legend: true,
            gridlines: true,
            x_title: None,
            y_title: Some("金額".into()),
            colors: vec![rgb(0x4472C4), rgb(0xED7D31)],
            data: Some((0, (1, 1, 4, 3))),
        }
    }

    fn cell(row: i32, col: i32, row_off: i64, col_off: i64) -> CellAnchor {
        CellAnchor {
            row,
            col,
            row_off,
            col_off,
        }
    }

    #[test]
    fn reads_spec_of_existing_chart() {
        let (_, wb) = open();
        assert_eq!(wb.chart_spec(0, 0), Some(bar_spec()));
        let line = wb.chart_spec(0, 1).expect("折れ線");
        assert_eq!(line.kind, ChartKind::Line);
        assert_eq!((line.title, line.legend), (None, false));
        assert_eq!(line.data, Some((0, (1, 1, 4, 2))));
        assert_eq!(wb.chart_spec(0, 2), None);
        assert_eq!(wb.chart_spec(1, 0), None);
    }

    #[test]
    fn unchanged_save_is_identical() {
        let (b, wb) = open();
        let saved = save_xlsx_preserving(&b, &wb).expect("保存");
        same_except(&b, &saved, &[]);
    }

    #[test]
    fn title_legend_axis_color_patch_only_those_elements() {
        let (b, mut wb) = open();
        let mut spec = bar_spec();
        spec.title = Some("新しい <題>".into());
        spec.legend = false;
        spec.x_title = Some("四半期".into());
        spec.y_title = None;
        spec.colors = vec![rgb(0x4472C4), rgb(0x112233)];
        wb.apply(Edit::SetChart {
            sheet: 0,
            index: 0,
            spec: spec.clone(),
        })
        .expect("変更");
        assert_eq!(wb.chart_spec(0, 0), Some(spec.clone()));
        let ChartContent::Chart(c) = &wb.charts(0)[0].content else {
            panic!("描けない");
        };
        assert_eq!(c.title.as_deref(), Some("新しい <題>"));
        assert!(!c.show_legend);
        assert_eq!(c.series[1].color, rgb(0x112233));
        assert_eq!(c.series[1].values, vec![Some(5.0), Some(6.0), Some(7.0)]);

        let saved = save_xlsx_preserving(&b, &wb).expect("保存");
        dump("chart_patch.xlsx", &saved);
        same_except(&b, &saved, &["xl/charts/chart1.xml"]);
        // 変えた要素以外は元の文字のまま
        let orig = text(&entries(&b), "xl/charts/chart1.xml");
        let a = r#" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main""#;
        let old_title = r#"<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz="1400" b="0"/></a:pPr><a:r><a:rPr lang="ja-JP"/><a:t>売上と費用</a:t></a:r></a:p></c:rich></c:tx><c:overlay val="0"/></c:title>"#;
        let old_ax = r#"<c:title><c:tx><c:rich><a:bodyPr rot="-5400000" vert="horz"/><a:lstStyle/><a:p><a:pPr><a:defRPr/></a:pPr><a:r><a:rPr lang="ja-JP"/><a:t>金額</a:t></a:r></a:p></c:rich></c:tx><c:overlay val="0"/></c:title>"#;
        let new_title = |t: &str| {
            format!(
                r#"<c:title><c:tx><c:rich{a}><a:bodyPr/><a:p><a:r><a:t>{t}</a:t></a:r></a:p></c:rich></c:tx><c:overlay val="0"/></c:title>"#
            )
        };
        let expected = orig
            .replace(old_title, &new_title("新しい &lt;題&gt;"))
            .replace(old_ax, "")
            .replace(
                r#"<c:axPos val="b"/>"#,
                &format!(r#"<c:axPos val="b"/>{}"#, new_title("四半期")),
            )
            .replace(
                r#"<c:legend><c:legendPos val="b"/><c:overlay val="0"/></c:legend>"#,
                "",
            )
            .replace(
                r#"<c:spPr><a:solidFill><a:srgbClr val="ED7D31"/></a:solidFill></c:spPr>"#,
                &format!(
                    r#"<c:spPr{a}><a:solidFill><a:srgbClr val="112233"/></a:solidFill></c:spPr>"#
                ),
            );
        assert_eq!(text(&entries(&saved), "xl/charts/chart1.xml"), expected);

        let again = open_xlsx_bytes(&saved).expect("開き直す");
        assert_eq!(again.chart_spec(0, 0), Some(spec));
        assert_eq!(again.charts(0), wb.charts(0));
    }

    #[test]
    fn kind_and_data_change_rebuilds_plot_and_roundtrips() {
        let (b, mut wb) = open();
        for (kind, groups) in [
            (ChartKind::Line, "layout,lineChart,catAx,valAx,spPr"),
            (ChartKind::Pie, "layout,pieChart,spPr"),
            (ChartKind::Scatter, "layout,scatterChart,valAx,valAx,spPr"),
            (ChartKind::BarHorizontal, "layout,barChart,catAx,valAx,spPr"),
            (ChartKind::BarStacked, "layout,barChart,catAx,valAx,spPr"),
            (ChartKind::Area, "layout,areaChart,catAx,valAx,spPr"),
        ] {
            let mut spec = bar_spec();
            spec.kind = kind.clone();
            spec.data = Some((0, (1, 1, 3, 2)));
            spec.colors = vec![rgb(0xAA0000)];
            spec.x_title = Some("横".into());
            wb.apply(Edit::SetChart {
                sheet: 0,
                index: 0,
                spec: spec.clone(),
            })
            .expect("変更");
            let saved = save_xlsx_preserving(&b, &wb).expect("保存");
            dump(&format!("chart_{kind:?}.xlsx"), &saved);
            same_except(&b, &saved, &["xl/charts/chart1.xml"]);
            let xml = text(&entries(&saved), "xl/charts/chart1.xml");
            // plotArea の子の並び（Excel の修復を避けるため ECMA-376 の順）
            let kids = plot_children(&xml);
            assert_eq!(kids.join(","), groups, "{kind:?}");
            assert!(xml.contains("<c:printSettings>") && xml.contains("<c:extLst>"));
            assert!(xml.contains(r#"<c:f>'Data'!$B$2:$B$3</c:f>"#), "{kind:?}");

            let again = open_xlsx_bytes(&saved).expect("開き直す");
            let mut want = spec.clone();
            if kind == ChartKind::Pie {
                // 円には軸が無いので軸のタイトルは持たない
                (want.x_title, want.y_title, want.gridlines) = (None, None, false);
            }
            assert_eq!(wb.chart_spec(0, 0), Some(want.clone()), "{kind:?}");
            assert_eq!(again.chart_spec(0, 0), Some(want), "{kind:?}");
            let (ChartContent::Chart(a), ChartContent::Chart(c)) =
                (&again.charts(0)[0].content, &wb.charts(0)[0].content)
            else {
                panic!("描けない");
            };
            assert_eq!(a, c, "{kind:?}");
            assert_eq!(a.series.len(), 1);
            assert_eq!(a.series[0].name, "売上");
            assert_eq!(a.series[0].values, vec![Some(10.0), Some(20.0)]);
            if kind == ChartKind::Scatter {
                assert!(a.categories.is_empty());
            } else {
                assert_eq!(a.categories, vec!["Q1", "Q2"]);
            }
        }
    }

    #[test]
    fn gridlines_toggle_patches_only_the_element_and_reopens() {
        let (b, mut wb) = open();
        let mut spec = bar_spec();
        spec.gridlines = false;
        let set = |wb: &mut Workbook, spec: &ChartSpec| {
            wb.apply(Edit::SetChart {
                sheet: 0,
                index: 0,
                spec: spec.clone(),
            })
            .expect("変更");
        };
        set(&mut wb, &spec);
        assert!(!wb.charts(0)[0].gridlines);
        let saved = save_xlsx_preserving(&b, &wb).expect("保存");
        same_except(&b, &saved, &["xl/charts/chart1.xml"]);
        let orig = text(&entries(&b), "xl/charts/chart1.xml");
        assert_eq!(
            text(&entries(&saved), "xl/charts/chart1.xml"),
            orig.replace("<c:majorGridlines/>", "")
        );
        let mut again = open_xlsx_bytes(&saved).expect("開き直す");
        assert_eq!(again.chart_spec(0, 0), Some(spec.clone()));
        assert!(!again.charts(0)[0].gridlines);
        // 出し直すと元の位置（axPos の後・title の前）に戻る
        spec.gridlines = true;
        set(&mut again, &spec);
        let back = save_xlsx_preserving(&saved, &again).expect("保存");
        assert_eq!(text(&entries(&back), "xl/charts/chart1.xml"), orig);
        // 種類を変えて作り直しても、消した指定は残る
        spec.gridlines = false;
        spec.kind = ChartKind::Line;
        set(&mut again, &spec);
        let line = save_xlsx_preserving(&saved, &again).expect("保存");
        assert!(!text(&entries(&line), "xl/charts/chart1.xml").contains("majorGridlines"));
    }

    #[test]
    fn move_and_resize_patch_only_anchor_position() {
        let (b, mut wb) = open();
        let two = ChartAnchor::TwoCell {
            from: cell(3, 2, 10, 20),
            to: cell(20, 9, 0, 0),
        };
        let one = ChartAnchor::OneCell {
            from: cell(30, 1, 0, 0),
            cx: 100,
            cy: 200,
        };
        wb.apply(Edit::MoveChart {
            sheet: 0,
            index: 0,
            anchor: two,
        })
        .expect("動かす");
        wb.apply(Edit::MoveChart {
            sheet: 0,
            index: 1,
            anchor: one,
        })
        .expect("大きさ");
        assert_eq!(wb.chart_anchors(0), vec![two, one]);
        // 置き方は変えられない
        assert!(
            wb.apply(Edit::MoveChart {
                sheet: 0,
                index: 0,
                anchor: one,
            })
            .is_err()
        );
        let saved = save_xlsx_preserving(&b, &wb).expect("保存");
        dump("chart_move.xlsx", &saved);
        same_except(&b, &saved, &["xl/drawings/drawing1.xml"]);
        let orig = text(&entries(&b), "xl/drawings/drawing1.xml");
        let expected = orig
            .replace(
                "<xdr:from><xdr:col>4</xdr:col><xdr:colOff>95250</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>19050</xdr:rowOff></xdr:from><xdr:to><xdr:col>11</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>16</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>",
                "<xdr:from><xdr:col>1</xdr:col><xdr:colOff>20</xdr:colOff><xdr:row>2</xdr:row><xdr:rowOff>10</xdr:rowOff></xdr:from><xdr:to><xdr:col>8</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>19</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>",
            )
            .replace(
                r#"<xdr:from><xdr:col>4</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>18</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx="4572000" cy="2743200"/>"#,
                r#"<xdr:from><xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>29</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx="100" cy="200"/>"#,
            );
        assert_eq!(text(&entries(&saved), "xl/drawings/drawing1.xml"), expected);
        let again = open_xlsx_bytes(&saved).expect("開き直す");
        assert_eq!(again.chart_anchors(0), vec![two, one]);
    }

    #[test]
    fn absolute_anchor_moves_in_other_fixture() {
        let b = fixture("sheet_charts.xlsx");
        let mut wb = open_xlsx_bytes(&b).expect("開けない");
        let i = wb
            .chart_anchors(0)
            .iter()
            .position(|a| matches!(a, ChartAnchor::Absolute { .. }))
            .expect("絶対の置き場所");
        let to = ChartAnchor::Absolute {
            x: 5,
            y: 6,
            cx: 7,
            cy: 8,
        };
        wb.apply(Edit::MoveChart {
            sheet: 0,
            index: i,
            anchor: to,
        })
        .expect("動かす");
        let saved = save_xlsx_preserving(&b, &wb).expect("保存");
        same_except(&b, &saved, &["xl/drawings/drawing1.xml"]);
        let again = open_xlsx_bytes(&saved).expect("開き直す");
        assert_eq!(again.chart_anchors(0), wb.chart_anchors(0));
    }

    #[test]
    fn unsupported_chart_refuses_content_change_but_moves() {
        let b = fixture("sheet_charts.xlsx");
        let mut wb = open_xlsx_bytes(&b).expect("開けない");
        let i = wb
            .charts(0)
            .iter()
            .position(|c| matches!(&c.content, ChartContent::Unsupported(k) if k == "radarChart"))
            .expect("レーダー");
        assert_eq!(wb.chart_spec(0, i), None);
        let err = wb.apply(Edit::SetChart {
            sheet: 0,
            index: i,
            spec: bar_spec(),
        });
        assert_eq!(
            err.err().as_deref(),
            Some("このグラフは未対応の種類のため変更できません")
        );
        assert!(!wb.can_undo());
        let ChartAnchor::TwoCell { from, to } = wb.chart_anchors(0)[i] else {
            panic!("2セル");
        };
        let moved = ChartAnchor::TwoCell {
            from: CellAnchor {
                row: from.row + 1,
                ..from
            },
            to: CellAnchor {
                row: to.row + 1,
                ..to
            },
        };
        wb.apply(Edit::MoveChart {
            sheet: 0,
            index: i,
            anchor: moved,
        })
        .expect("動かす");
        let saved = save_xlsx_preserving(&b, &wb).expect("保存");
        same_except(&b, &saved, &["xl/drawings/drawing1.xml"]);
        assert_eq!(
            open_xlsx_bytes(&saved).expect("開き直す").chart_anchors(0)[i],
            moved
        );
    }

    #[test]
    fn add_follows_cells_and_undo_redo() {
        let (b, mut wb) = open();
        let anchor = ChartAnchor::TwoCell {
            from: cell(2, 2, 0, 0),
            to: cell(15, 8, 0, 0),
        };
        let mut spec = bar_spec();
        spec.kind = ChartKind::Pie;
        spec.title = None;
        spec.colors = Vec::new();
        spec.data = Some((0, (1, 1, 4, 2)));
        wb.apply(Edit::AddChart {
            sheet: 1,
            anchor,
            spec: spec.clone(),
        })
        .expect("作る");
        assert_eq!(wb.chart_anchors(1), vec![anchor]);
        (spec.colors, spec.y_title, spec.gridlines) = (vec![None], None, false);
        assert_eq!(wb.chart_spec(1, 0), Some(spec));
        let ChartContent::Chart(c) = &wb.charts(1)[0].content else {
            panic!("描けない");
        };
        assert_eq!(c.kind, ChartKind::Pie);
        assert_eq!(c.categories, vec!["Q1", "Q2", "Q3"]);
        assert_eq!(c.series[0].name, "売上");
        assert_eq!(c.series[0].values, vec![Some(10.0), Some(20.0), Some(30.0)]);
        // セルの値に追従する
        wb.set_input(0, 3, 2, "25").expect("入力");
        let ChartContent::Chart(c) = &wb.charts(1)[0].content else {
            panic!("描けない");
        };
        assert_eq!(c.series[0].values[1], Some(25.0));
        assert_eq!(wb.value(0, 3, 2), Value::Number(25.0));
        // 保存して開き直すと、セルの変更と作ったグラフの両方がある
        let saved = save_xlsx_preserving(&b, &wb).expect("保存");
        let again = open_xlsx_bytes(&saved).expect("開き直す");
        assert_eq!(again.value(0, 3, 2), Value::Number(25.0));
        assert_eq!(again.chart_anchors(1), vec![anchor]);
        assert_eq!(no_part(again.charts(1)), no_part(wb.charts(1)));
        wb.undo().expect("戻す（入力）");
        wb.undo().expect("戻す（作成）");
        assert!(wb.charts(1).is_empty());
        let saved = save_xlsx_preserving(&b, &wb).expect("保存");
        same_except(&b, &saved, &[]);
        wb.redo().expect("やり直す");
        assert_eq!(wb.chart_anchors(1), vec![anchor]);
    }

    #[test]
    fn delete_and_undo() {
        let (b, mut wb) = open();
        let before = wb.charts(0);
        assert!(wb.apply(Edit::DeleteChart { sheet: 0, index: 2 }).is_err());
        wb.apply(Edit::DeleteChart { sheet: 0, index: 0 })
            .expect("消す");
        assert_eq!(wb.charts(0), before[1..].to_vec());
        let saved = save_xlsx_preserving(&b, &wb).expect("保存");
        dump("chart_deleted.xlsx", &saved);
        let again = open_xlsx_bytes(&saved).expect("開き直す");
        assert_eq!(again.charts(0), wb.charts(0));
        let e = entries(&saved);
        // chart1 とその関係が消え、drawing の関係・内容の種類からも外れる。ほかは元のまま
        assert!(!e.contains_key("xl/charts/chart1.xml"));
        assert_eq!(
            text(&e, "xl/drawings/_rels/drawing1.xml.rels"),
            text(&entries(&b), "xl/drawings/_rels/drawing1.xml.rels").replace(
                r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart" Target="../charts/chart1.xml"/>"#,
                ""
            )
        );
        assert!(!text(&e, "[Content_Types].xml").contains("/xl/charts/chart1.xml"));
        let drawing = text(&e, "xl/drawings/drawing1.xml");
        assert!(!drawing.contains(r#"r:id="rId1""#) && drawing.contains(r#"r:id="rId2""#));
        for (k, v) in entries(&b) {
            if ![
                "xl/charts/chart1.xml",
                "xl/drawings/drawing1.xml",
                "xl/drawings/_rels/drawing1.xml.rels",
                "[Content_Types].xml",
            ]
            .contains(&k.as_str())
            {
                assert_eq!(e[&k], v, "{k} が変わった");
            }
        }
        wb.undo().expect("戻す");
        assert_eq!(wb.charts(0), before);
        let saved = save_xlsx_preserving(&b, &wb).expect("保存");
        same_except(&b, &saved, &[]);
    }

    /// 作って保存して開き直すと同じグラフ（全種類・置き方3つ）。drawing の無いシートには drawing ごと作る。
    #[test]
    fn add_saves_and_reopens_same_chart() {
        let kinds = [
            ChartKind::Bar,
            ChartKind::BarHorizontal,
            ChartKind::BarStacked,
            ChartKind::Line,
            ChartKind::Pie,
            ChartKind::Scatter,
            ChartKind::Area,
        ];
        let anchors = [
            ChartAnchor::TwoCell {
                from: cell(2, 2, 10, 20),
                to: cell(15, 8, 0, 0),
            },
            ChartAnchor::OneCell {
                from: cell(20, 3, 0, 0),
                cx: 4_000_000,
                cy: 2_000_000,
            },
            ChartAnchor::Absolute {
                x: 100,
                y: 200,
                cx: 3_000_000,
                cy: 1_000_000,
            },
        ];
        for (i, kind) in kinds.iter().enumerate() {
            for sheet in [0u32, 1] {
                let (b, mut wb) = open();
                let mut spec = bar_spec();
                spec.kind = kind.clone();
                spec.x_title = Some("横".into());
                if i % 2 == 1 {
                    (spec.title, spec.legend, spec.colors) = (None, false, Vec::new());
                }
                let anchor = anchors[i % 3];
                wb.apply(Edit::AddChart {
                    sheet,
                    anchor,
                    spec,
                })
                .expect("作る");
                let saved = save_xlsx_preserving(&b, &wb).expect("保存");
                dump(&format!("chart_add_{kind:?}_{sheet}.xlsx"), &saved);
                let again = open_xlsx_bytes(&saved).expect("開き直す");
                let n = wb.charts(sheet).len() - 1;
                assert_eq!(
                    no_part(again.charts(sheet)),
                    no_part(wb.charts(sheet)),
                    "{kind:?} {sheet}"
                );
                assert_eq!(
                    again.chart_spec(sheet, n),
                    wb.chart_spec(sheet, n),
                    "{kind:?}"
                );
                assert_eq!(again.charts(1 - sheet), wb.charts(1 - sheet));
                let e = entries(&saved);
                let ct = text(&e, "[Content_Types].xml");
                // 新しい部品の名前は既存と重ならず、内容の種類は Override で書く
                assert!(ct.contains(r#"<Override PartName="/xl/charts/chart3.xml" ContentType="application/vnd.openxmlformats-officedocument.drawingml.chart+xml"/>"#));
                let changed: &[&str] = if sheet == 0 {
                    assert!(e.contains_key("xl/charts/chart3.xml"));
                    let d = text(&e, "xl/drawings/drawing1.xml");
                    assert!(d.contains(r#"<xdr:cNvPr id="4" name="Chart 4"/>"#));
                    &[
                        "[Content_Types].xml",
                        "xl/drawings/drawing1.xml",
                        "xl/drawings/_rels/drawing1.xml.rels",
                    ]
                } else {
                    assert!(ct.contains(r#"<Override PartName="/xl/drawings/drawing2.xml" ContentType="application/vnd.openxmlformats-officedocument.drawing+xml"/>"#));
                    assert_eq!(
                        text(&e, "xl/worksheets/_rels/sheet2.xml.rels"),
                        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing2.xml"/></Relationships>"#
                    );
                    assert!(text(&e, "xl/worksheets/sheet2.xml").ends_with(r#"<sheetData/><drawing xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:id="rId1"/></worksheet>"#));
                    &["[Content_Types].xml", "xl/worksheets/sheet2.xml"]
                };
                // 元からある部品は、書き直したもの以外バイト単位で同じ
                for (k, v) in entries(&b) {
                    if !changed.contains(&k.as_str()) {
                        assert_eq!(e[&k], v, "{k} が変わった");
                    }
                }
            }
        }
    }

    /// 消すと作るを同じ保存で（同じ drawing の消したアンカーと足したアンカー）。
    #[test]
    fn delete_and_add_in_one_save() {
        let (b, mut wb) = open();
        wb.apply(Edit::DeleteChart { sheet: 0, index: 0 })
            .expect("消す");
        let anchor = ChartAnchor::TwoCell {
            from: cell(30, 1, 0, 0),
            to: cell(40, 5, 0, 0),
        };
        wb.apply(Edit::AddChart {
            sheet: 0,
            anchor,
            spec: bar_spec(),
        })
        .expect("作る");
        wb.apply(Edit::MoveChart {
            sheet: 0,
            index: 0,
            anchor: ChartAnchor::OneCell {
                from: cell(1, 1, 0, 0),
                cx: 5,
                cy: 5,
            },
        })
        .expect("動かす");
        let saved = save_xlsx_preserving(&b, &wb).expect("保存");
        let again = open_xlsx_bytes(&saved).expect("開き直す");
        assert_eq!(no_part(again.charts(0)), no_part(wb.charts(0)));
        let e = entries(&saved);
        // 消した chart1 の名前は使い回さず、新しいのは chart3
        assert!(!e.contains_key("xl/charts/chart1.xml") && e.contains_key("xl/charts/chart3.xml"));
    }

    #[test]
    fn change_then_undo_saves_original_bytes() {
        let (b, mut wb) = open();
        let mut spec = bar_spec();
        spec.kind = ChartKind::Line;
        wb.apply(Edit::SetChart {
            sheet: 0,
            index: 0,
            spec,
        })
        .expect("変更");
        wb.apply(Edit::MoveChart {
            sheet: 0,
            index: 1,
            anchor: ChartAnchor::OneCell {
                from: cell(1, 1, 0, 0),
                cx: 5,
                cy: 5,
            },
        })
        .expect("動かす");
        wb.undo().expect("戻す");
        wb.undo().expect("戻す");
        assert_eq!(wb.chart_spec(0, 0), Some(bar_spec()));
        let saved = save_xlsx_preserving(&b, &wb).expect("保存");
        same_except(&b, &saved, &[]);
        // やり直すと同じ変更になる
        wb.redo().expect("やり直す");
        assert_eq!(wb.chart_spec(0, 0).map(|s| s.kind), Some(ChartKind::Line));
    }

    #[test]
    fn bad_input_is_refused_without_history() {
        let (_, mut wb) = open();
        let mut spec = bar_spec();
        spec.data = Some((0, (1, 1, 1, 3)));
        assert!(
            wb.apply(Edit::SetChart {
                sheet: 0,
                index: 0,
                spec,
            })
            .is_err()
        );
        let mut spec = bar_spec();
        spec.data = None;
        let anchor = ChartAnchor::Absolute {
            x: 0,
            y: 0,
            cx: 1,
            cy: 1,
        };
        assert!(
            wb.apply(Edit::AddChart {
                sheet: 0,
                anchor,
                spec: spec.clone(),
            })
            .is_err()
        );
        assert!(
            wb.apply(Edit::AddChart {
                sheet: 9,
                anchor,
                spec: bar_spec(),
            })
            .is_err()
        );
        assert!(
            wb.apply(Edit::SetChart {
                sheet: 0,
                index: 5,
                spec: bar_spec(),
            })
            .is_err()
        );
        assert!(!wb.can_undo());
        assert_eq!(wb.chart_spec(0, 0), Some(bar_spec()));
    }
}

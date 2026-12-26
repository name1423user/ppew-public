//! M1-T06: グラフの読み取りと数値の往復（POC-003）。
//! `cargo test -p ppew-ooxml chart_edit_roundtrip`（PowerPoint での確認は手動）
#![allow(clippy::disallowed_methods)]

mod common;

use ppew_core::edit::{History, Op, ShapeAddr};
use ppew_core::model::{Chart, ChartKind, Presentation, ShapeKind};
use ppew_core::package::{Limits, Package, open_package, open_package_bytes};
use ppew_ooxml::{
    ChartEditError, PartChanges, chart_part_changes, load_presentation, save_with_changes,
    save_with_changes_to_vec, set_chart_value, set_chart_x_value,
};

const CHART1: &str = "/ppt/charts/chart1.xml";
const EMBED1: &str = "/ppt/embeddings/Microsoft_Excel_Sheet1.xlsx";

fn charts(p: &Presentation) -> Vec<(String, Option<Chart>)> {
    p.slides
        .iter()
        .flat_map(|s| s.shapes.iter())
        .filter_map(|sh| match &sh.kind {
            ShapeKind::Chart(c) => Some((c.part.clone(), c.chart.clone())),
            _ => None,
        })
        .collect()
}

fn chart_of(pkg: &Package, part: &str) -> Chart {
    let pres = load_presentation(pkg).unwrap();
    charts(&pres)
        .into_iter()
        .find(|(p, _)| p == part)
        .and_then(|(_, c)| c)
        .expect("グラフが読めません")
}

/// 中の Excel のシート1のセルの `<v>` の中身。
fn cell_value(xlsx: Vec<u8>, cell: &str) -> String {
    let book = open_package_bytes(xlsx, &Limits::default()).unwrap();
    let sheet = String::from_utf8(book.read_part("/xl/worksheets/sheet1.xml").unwrap()).unwrap();
    let at = sheet
        .find(&format!("<c r=\"{cell}\""))
        .expect("セルがありません");
    let rest = &sheet[at..];
    let v = rest.find("<v>").unwrap() + 3;
    rest[v..v + rest[v..].find("</v>").unwrap()].to_owned()
}

fn pkg() -> Package {
    open_package(common::fixture("charts.pptx"), &Limits::default()).unwrap()
}

#[test]
fn chart_read_kinds_and_values() {
    let pres = load_presentation(&pkg()).unwrap();
    let all = charts(&pres);
    let kinds: Vec<_> = all
        .iter()
        .map(|(_, c)| c.as_ref().map(|c| c.kind.clone()))
        .collect();
    assert_eq!(
        kinds,
        vec![
            Some(ChartKind::Bar),
            Some(ChartKind::Line),
            Some(ChartKind::Pie),
            Some(ChartKind::Scatter)
        ]
    );
    let bar = chart_of(&pkg(), CHART1);
    assert_eq!(bar.categories, ["1月", "2月", "3月"]);
    assert_eq!(bar.series.len(), 2);
    assert_eq!(bar.series[0].name, "売上");
    assert_eq!(bar.series[0].values, [Some(10.0), Some(20.0), Some(30.0)]);
    assert_eq!(bar.series[1].values, [Some(8.0), Some(12.0), Some(15.0)]);
    let scatter = all[3].1.as_ref().unwrap();
    assert!(!scatter.series[0].x_values.is_empty());
}

/// POC-003 の自動で確かめられる部分: 値を1つ変えて保存すると、グラフのキャッシュ値と
/// 中の Excel の両方が新しい値になり、他の部品はバイト単位で同じ。
#[test]
fn chart_edit_roundtrip() {
    let before = pkg();
    let mut changes = PartChanges::new();
    set_chart_value(&before, &mut changes, CHART1, 0, 1, 25.5).unwrap();
    assert_eq!(
        changes.keys().collect::<Vec<_>>(),
        vec![CHART1, EMBED1],
        "書き直すのはグラフと中の Excel だけ"
    );

    let dir = common::temp_dir("chart_edit");
    let out = dir.join("charts.pptx");
    save_with_changes(&before, &changes, &out, ppew_core::fsio::Existing::Own).unwrap();
    let after = open_package(&out, &Limits::default()).unwrap();

    // グラフ（資料モデル）が新しい値になっている
    let chart = chart_of(&after, CHART1);
    assert_eq!(chart.series[0].values, [Some(10.0), Some(25.5), Some(30.0)]);
    assert_eq!(chart.series[1].values, [Some(8.0), Some(12.0), Some(15.0)]);

    // グラフの XML は、その値の文字だけが変わっている
    let x0 = String::from_utf8(before.read_part(CHART1).unwrap()).unwrap();
    let x1 = String::from_utf8(after.read_part(CHART1).unwrap()).unwrap();
    let old = r#"<c:pt idx="1"><c:v>20</c:v>"#;
    let new = r#"<c:pt idx="1"><c:v>25.5</c:v>"#;
    assert_eq!(x0.replacen(old, new, 1), x1);

    // 中の Excel のセルも同じ値（「データの編集」で開く表）
    assert_eq!(cell_value(after.read_part(EMBED1).unwrap(), "B3"), "25.5");
    assert_eq!(cell_value(after.read_part(EMBED1).unwrap(), "B2"), "10");

    // 他の部品はバイト単位で同じ
    for part in before.part_names() {
        if part == CHART1 || part == EMBED1 {
            continue;
        }
        assert_eq!(
            before.read_part(part).unwrap(),
            after.read_part(part).unwrap(),
            "{part} が変わりました"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 同じ変更の集まりに編集を重ねられる（2つ目の編集は1つ目の結果を元にする）。
#[test]
fn chart_edit_stacks() {
    let before = pkg();
    let mut changes = PartChanges::new();
    set_chart_value(&before, &mut changes, CHART1, 0, 0, 1.0).unwrap();
    set_chart_value(&before, &mut changes, CHART1, 1, 2, -3.25).unwrap();
    let bytes = save_with_changes_to_vec(&before, &changes).unwrap();
    let after = open_package_bytes(bytes, &Limits::default()).unwrap();
    let chart = chart_of(&after, CHART1);
    assert_eq!(chart.series[0].values, [Some(1.0), Some(20.0), Some(30.0)]);
    assert_eq!(chart.series[1].values, [Some(8.0), Some(12.0), Some(-3.25)]);
    let xlsx = after.read_part(EMBED1).unwrap();
    assert_eq!(cell_value(xlsx.clone(), "B2"), "1");
    assert_eq!(cell_value(xlsx, "C4"), "-3.25");
}

/// 中の Excel は外側の上限の残りで開く（入れ子の zip 爆弾で上限を何倍にもさせない）。
#[test]
fn chart_edit_nested_workbook_uses_outer_rest() {
    let bytes = std::fs::read(common::fixture("charts.pptx")).unwrap();
    let total: u64 = pkg()
        .part_names()
        .map(|n| pkg().part_size(n).unwrap())
        .sum();
    let open_with_rest = |rest: u64| {
        let limits = Limits {
            max_total_size: total + rest,
            ..Limits::default()
        };
        open_package_bytes(bytes.clone(), &limits).unwrap()
    };
    let tight = open_with_rest(1000);
    let mut changes = PartChanges::new();
    assert!(matches!(
        set_chart_value(&tight, &mut changes, CHART1, 0, 1, 25.5),
        Err(ChartEditError::Open(
            ppew_core::package::OpenError::TotalTooLarge
        ))
    ));
    assert!(changes.is_empty());
    let roomy = open_with_rest(1 << 20);
    set_chart_value(&roomy, &mut changes, CHART1, 0, 1, 25.5).unwrap();
}

#[test]
fn chart_edit_errors_leave_changes_untouched() {
    let before = pkg();
    let mut changes = PartChanges::new();
    let err = |r: Result<(), ChartEditError>| r.unwrap_err();
    assert!(matches!(
        err(set_chart_value(&before, &mut changes, CHART1, 5, 0, 1.0)),
        ChartEditError::SeriesNotFound
    ));
    assert!(matches!(
        err(set_chart_value(&before, &mut changes, CHART1, 0, 9, 1.0)),
        ChartEditError::PointNotFound
    ));
    assert!(matches!(
        err(set_chart_value(
            &before,
            &mut changes,
            CHART1,
            0,
            0,
            f64::NAN
        )),
        ChartEditError::InvalidValue
    ));
    assert!(set_chart_value(&before, &mut changes, "/ppt/charts/none.xml", 0, 0, 1.0).is_err());
    assert!(changes.is_empty());
}

/// L-4: 編集済みの中の Excel を使う編集が中の Excel の途中（シートが無い）で失敗しても、
/// 先に重ねた編集（グラフの XML と中の Excel の両方）を失わない。
#[test]
fn chart_edit_failure_keeps_earlier_edits() {
    let before = pkg();
    let mut changes = PartChanges::new();
    set_chart_value(&before, &mut changes, CHART1, 0, 0, 1.0).unwrap();
    // 2つ目の系列の参照式だけ無いシートにする（編集済みのグラフの XML を元にさせる）
    let chart = String::from_utf8(changes[CHART1].clone()).unwrap();
    assert!(chart.contains("Sheet1!$C$2:$C$4"));
    changes.insert(
        CHART1.to_owned(),
        chart
            .replace("Sheet1!$C$2:$C$4", "Nope!$C$2:$C$4")
            .into_bytes(),
    );
    let snapshot = changes.clone();
    assert!(matches!(
        set_chart_value(&before, &mut changes, CHART1, 1, 0, 5.0),
        Err(ChartEditError::SheetNotFound)
    ));
    assert_eq!(changes, snapshot);
    assert_eq!(cell_value(changes[EMBED1].clone(), "B2"), "1");
}

/// L-4: 編集済みの中の Excel が開けない（壊れている）ときも、`changes` の中身をそのまま戻す
/// （写さずに外して開くので、失敗の道で戻し忘れると失う）。直せば続きの編集を重ねられる。
#[test]
fn chart_edit_open_failure_restores_edited_workbook() {
    let before = pkg();
    let mut changes = PartChanges::new();
    set_chart_value(&before, &mut changes, CHART1, 0, 0, 1.0).unwrap();
    let good = changes[EMBED1].clone();
    changes.insert(EMBED1.to_owned(), b"broken workbook".to_vec());
    let snapshot = changes.clone();
    assert!(matches!(
        set_chart_value(&before, &mut changes, CHART1, 0, 1, 2.0),
        Err(ChartEditError::Open(_))
    ));
    assert_eq!(changes, snapshot);

    changes.insert(EMBED1.to_owned(), good);
    set_chart_value(&before, &mut changes, CHART1, 0, 1, 2.0).unwrap();
    let xlsx = changes[EMBED1].clone();
    assert_eq!(cell_value(xlsx.clone(), "B2"), "1");
    assert_eq!(cell_value(xlsx, "B3"), "2");
}

/// 1つのグラフの複数の値をまとめて書き直す（中の Excel は1回で書く）と、どの値も両方に入る。
/// 途中に空にする値があれば何も書かない。
#[test]
fn chart_part_changes_writes_many_points_at_once() {
    use ppew_core::edit::Change;
    let before = pkg();
    let mut pres = load_presentation(&before).unwrap();
    let (addr, part) = chart_addrs(&pres).remove(0);
    assert_eq!(part, CHART1);
    let set = |pres: &mut Presentation, s: usize, i: usize, v: Option<f64>| {
        if let ShapeKind::Chart(c) = &mut pres.slides[addr.slide].shapes[addr.path[0]].kind {
            c.chart.as_mut().unwrap().series[s].values[i] = v;
        }
    };
    set(&mut pres, 0, 0, Some(1.5));
    set(&mut pres, 0, 2, Some(2.5));
    set(&mut pres, 1, 1, Some(-4.0));
    let changed = [Change::Chart { part: part.clone() }];
    let changes = chart_part_changes(&before, &pres, &changed).unwrap();
    assert_eq!(changes.len(), 2, "{:?}", changes.keys());
    let bytes = save_with_changes_to_vec(&before, &changes).unwrap();
    let after = open_package_bytes(bytes, &Limits::default()).unwrap();
    let chart = chart_of(&after, &part);
    assert_eq!(chart.series[0].values, [Some(1.5), Some(20.0), Some(2.5)]);
    assert_eq!(chart.series[1].values, [Some(8.0), Some(-4.0), Some(15.0)]);
    let xlsx = after.read_part(EMBED1).unwrap();
    assert_eq!(cell_value(xlsx.clone(), "B2"), "1.5");
    assert_eq!(cell_value(xlsx.clone(), "B4"), "2.5");
    assert_eq!(cell_value(xlsx, "C3"), "-4");

    set(&mut pres, 1, 2, None);
    assert!(matches!(
        chart_part_changes(&before, &pres, &changed),
        Err(ChartEditError::InvalidValue)
    ));
}

#[test]
fn save_rejects_unknown_part() {
    let mut changes = PartChanges::new();
    changes.insert("/ppt/nothing.xml".into(), b"<x/>".to_vec());
    assert!(save_with_changes_to_vec(&pkg(), &changes).is_err());
}

/// グラフの図形の場所（スライド直下にある見本だけ扱う）。
fn chart_addrs(p: &Presentation) -> Vec<(ShapeAddr, String)> {
    let mut out = Vec::new();
    for (si, slide) in p.slides.iter().enumerate() {
        for (i, sh) in slide.shapes.iter().enumerate() {
            if let ShapeKind::Chart(c) = &sh.kind {
                out.push((ShapeAddr::top(si, i), c.part.clone()));
            }
        }
    }
    out
}

/// AC-009 の自動で確かめられる部分: 棒・折れ線・円・散布図の値を編集操作（History）で1つずつ変え、
/// 変更の通知からグラフの部品の変更を作って保存すると、開き直した資料モデルと中の Excel の
/// 両方が新しい値になり、他の部品はバイト単位で同じ。散布図は x の値も変える。
#[test]
fn chart_edit_roundtrip_all_kinds() {
    let before = pkg();
    let mut pres = load_presentation(&before).unwrap();
    let addrs = chart_addrs(&pres);
    assert_eq!(addrs.len(), 4);
    let mut history = History::new();
    for (i, (shape, _)) in addrs.iter().enumerate() {
        let op = Op::SetChartValue {
            shape: shape.clone(),
            series: 0,
            index: 1,
            value: Some(40.25 + i as f64),
        };
        history.apply(&mut pres, op).unwrap();
    }
    // 描き直しに使う資料モデルの値が変わっている
    for (i, (_, c)) in charts(&pres).iter().enumerate() {
        assert_eq!(
            c.as_ref().unwrap().series[0].values[1],
            Some(40.25 + i as f64)
        );
    }
    let mut changes = chart_part_changes(&before, &pres, &history.take_changes()).unwrap();
    let scatter = &addrs[3].1;
    set_chart_x_value(&before, &mut changes, scatter, 0, 1, 2.5).unwrap();
    assert_eq!(
        changes.len(),
        8,
        "グラフ4つと中の Excel 4つ: {:?}",
        changes.keys()
    );

    let bytes = save_with_changes_to_vec(&before, &changes).unwrap();
    let after = open_package_bytes(bytes, &Limits::default()).unwrap();
    let reopened = load_presentation(&after).unwrap();
    for (i, (part, c)) in charts(&reopened).iter().enumerate() {
        let c = c.as_ref().unwrap();
        let want = 40.25 + i as f64;
        assert_eq!(c.series[0].values[1], Some(want), "{part}");
        let embed = format!("/ppt/embeddings/Microsoft_Excel_Sheet{}.xlsx", i + 1);
        let xlsx = after.read_part(&embed).unwrap();
        assert_eq!(cell_value(xlsx.clone(), "B3"), format!("{want}"), "{embed}");
        if i == 3 {
            assert_eq!(c.series[0].x_values, [Some(1.0), Some(2.5), Some(3.0)]);
            assert_eq!(cell_value(xlsx, "A3"), "2.5");
        }
    }
    for part in before.part_names() {
        if changes.contains_key(part) {
            continue;
        }
        assert_eq!(
            before.read_part(part).unwrap(),
            after.read_part(part).unwrap(),
            "{part} が変わりました"
        );
    }
}

/// 変えて元に戻した値は書き直さない。グラフ以外の変更は無視する。空にする編集は断る。
#[test]
fn chart_part_changes_undo_and_empty() {
    let before = pkg();
    let mut pres = load_presentation(&before).unwrap();
    let (shape, _) = chart_addrs(&pres).remove(0);
    let mut history = History::new();
    let set = |v| Op::SetChartValue {
        shape: shape.clone(),
        series: 1,
        index: 2,
        value: v,
    };
    history.apply(&mut pres, set(Some(99.0))).unwrap();
    history.undo(&mut pres).unwrap();
    let changes = history.take_changes();
    assert!(!changes.is_empty());
    assert!(
        chart_part_changes(&before, &pres, &changes)
            .unwrap()
            .is_empty()
    );

    history.apply(&mut pres, set(None)).unwrap();
    assert!(matches!(
        chart_part_changes(&before, &pres, &history.take_changes()),
        Err(ChartEditError::InvalidValue)
    ));
}

/// グループの中のグラフの値も書き直す。
#[test]
fn chart_part_changes_finds_chart_in_group() {
    use ppew_core::edit::Change;
    use ppew_core::model::{Rect, Shape};
    let before = pkg();
    let mut pres = load_presentation(&before).unwrap();
    let (addr, part) = chart_addrs(&pres).remove(0);
    let slide = &mut pres.slides[addr.slide];
    let mut chart = slide.shapes.remove(addr.path[0]);
    if let ShapeKind::Chart(c) = &mut chart.kind {
        c.chart.as_mut().unwrap().series[0].values[1] = Some(77.0);
    }
    let group = Shape {
        kind: ShapeKind::Group {
            child_rect: Rect::default(),
            children: vec![chart.clone()],
        },
        ..chart
    };
    slide.shapes.push(group);
    let changes =
        chart_part_changes(&before, &pres, &[Change::Chart { part: part.clone() }]).unwrap();
    assert!(changes.contains_key(part.as_str()), "{:?}", changes.keys());
}

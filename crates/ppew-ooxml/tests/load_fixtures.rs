//! M1-T02: 見本を資料モデルにする（POC-001）。
//! `PPEW_FIXTURES=~/ppew-fixtures cargo test -p ppew-ooxml load_fixtures`

mod common;

use ppew_core::model::{
    Align, Bullet, Color, Emu, Fill, Presentation, Rect, Shape, ShapeKind, VerticalAnchor,
};
use ppew_core::package::{Limits, open_package};
use ppew_ooxml::load_presentation;

fn load(name: &str) -> Presentation {
    let pkg = open_package(common::fixture(name), &Limits::default()).unwrap();
    load_presentation(&pkg).unwrap()
}

fn rect(x: i64, y: i64, w: i64, h: i64) -> Rect {
    Rect {
        x: Emu(x),
        y: Emu(y),
        width: Emu(w),
        height: Emu(h),
    }
}

fn text(shape: &Shape) -> String {
    let ShapeKind::Geometry(g) = &shape.kind else {
        panic!("図形ではありません: {:?}", shape.kind);
    };
    g.text
        .as_ref()
        .map(|t| {
            t.paragraphs
                .iter()
                .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

#[test]
fn load_fixtures_basic() {
    let p = load("basic.pptx");
    assert_eq!(p.slide_size, (Emu(9_144_000), Emu(6_858_000)));
    assert_eq!(p.slides.len(), 5);
    assert!(p.fonts_used.iter().any(|f| f == "Calibri"));

    // 1枚目: タイトルとサブタイトル（位置・大きさはレイアウト、書式はマスターから継承）
    let s = &p.slides[0];
    assert_eq!(s.source.part, "/ppt/slides/slide1.xml");
    assert_eq!(s.background, Some(Fill::Solid(Color::WHITE)));
    assert_eq!(s.shapes.len(), 2);
    let title = &s.shapes[0];
    assert_eq!(text(title), "Forma 見本");
    assert_eq!(
        title.transform.rect,
        rect(685_800, 2_130_425, 7_772_400, 1_470_025)
    );
    assert_eq!(title.source.part, "/ppt/slides/slide1.xml");
    assert_eq!(title.source.path, vec![0, 0, 2]);
    let ShapeKind::Geometry(g) = &title.kind else {
        panic!()
    };
    let body = g.text.as_ref().unwrap();
    assert_eq!(body.anchor, VerticalAnchor::Middle);
    let para = &body.paragraphs[0];
    assert_eq!(para.align, Align::Center);
    assert_eq!(para.runs[0].props.size, 4400);
    assert_eq!(para.runs[0].props.latin_font, "Calibri");
    assert_eq!(para.runs[0].props.east_asian_font, "ＭＳ Ｐゴシック");
    assert_eq!(para.runs[0].props.color, Color::BLACK);

    let sub = &s.shapes[1];
    assert_eq!(text(sub), "自作の見本ファイル");
    assert_eq!(
        sub.transform.rect,
        rect(1_371_600, 3_886_200, 6_400_800, 1_752_600)
    );
    let ShapeKind::Geometry(g) = &sub.kind else {
        panic!()
    };
    let para = &g.text.as_ref().unwrap().paragraphs[0];
    assert_eq!(para.align, Align::Center);
    assert_eq!(para.bullet, None);
    assert_eq!(para.runs[0].props.size, 3200);
    assert_eq!(para.runs[0].props.color, Color::rgb(64, 64, 64)); // tx1 + tint 75%

    // 2枚目: テキストボックス（既定の書式は defaultTextStyle）
    let s = &p.slides[1];
    assert_eq!(s.shapes.len(), 1);
    let tb = &s.shapes[0];
    assert_eq!(
        tb.transform.rect,
        rect(914_400, 914_400, 5_486_400, 1_828_800)
    );
    assert_eq!(
        text(tb),
        "日本語と English の混在した段落。長い文は折り返される。\n太字・赤・24pt"
    );
    let ShapeKind::Geometry(g) = &tb.kind else {
        panic!()
    };
    assert_eq!(g.fill, None);
    let body = g.text.as_ref().unwrap();
    assert!(body.wrap);
    assert_eq!(body.paragraphs[0].runs[0].props.size, 1800);
    let red = &body.paragraphs[1].runs[0].props;
    assert!(red.bold);
    assert_eq!(red.size, 2400);
    assert_eq!(red.color, Color::rgb(0xC0, 0, 0));

    // 3枚目: 図形と画像
    let s = &p.slides[2];
    assert_eq!(s.shapes.len(), 4);
    let ShapeKind::Geometry(g) = &s.shapes[0].kind else {
        panic!()
    };
    assert_eq!(g.preset.as_deref(), Some("rect"));
    assert_eq!(g.fill, Some(Fill::Solid(Color::rgb(0x2F, 0x6F, 0xBF))));
    let line = g.line.as_ref().unwrap();
    assert_eq!(line.width, Emu(9525));
    assert_eq!(text(&s.shapes[0]), "四角形");
    let run = &g.text.as_ref().unwrap().paragraphs[0].runs[0];
    assert_eq!(run.props.color, Color::WHITE); // p:style の fontRef（lt1）
    assert_eq!(
        s.shapes[0].transform.rect,
        rect(914_400, 914_400, 2_743_200, 1_828_800)
    );

    let oval = &s.shapes[1];
    assert_eq!(oval.transform.rotation, 1_800_000);
    let ShapeKind::Geometry(g) = &oval.kind else {
        panic!()
    };
    assert_eq!(g.preset.as_deref(), Some("ellipse"));
    let ShapeKind::Geometry(g) = &s.shapes[2].kind else {
        panic!()
    };
    assert_eq!(g.preset.as_deref(), Some("roundRect"));
    assert!(matches!(g.fill, Some(Fill::LinearGradient { .. }))); // fillRef idx=3
    let ShapeKind::Picture(pic) = &s.shapes[3].kind else {
        panic!("画像ではありません")
    };
    assert_eq!(pic.image.part, "/ppt/media/image1.png");
    assert!(pic.image.data.starts_with(b"\x89PNG"));
    assert_eq!(
        s.shapes[3].transform.rect,
        rect(4_572_000, 3_657_600, 1_828_800, 1_371_600)
    );

    // 4枚目: 表
    let ShapeKind::Table(t) = &p.slides[3].shapes[0].kind else {
        panic!("表ではありません")
    };
    assert_eq!(t.column_widths, vec![Emu(1_828_800); 3]);
    assert_eq!(t.rows.len(), 3);
    assert_eq!(t.rows[1].height, Emu(609_600));
    let cell = &t.rows[1].cells[2];
    assert_eq!(cell.text.paragraphs[0].runs[0].text, "R2C3");
    assert_eq!((cell.grid_span, cell.row_span, cell.merged), (1, 1, false));

    // 5枚目: グループ
    let g = &p.slides[4].shapes[0];
    let ShapeKind::Group {
        child_rect,
        children,
    } = &g.kind
    else {
        panic!("グループではありません")
    };
    assert_eq!(*child_rect, rect(914_400, 914_400, 2_743_200, 914_400));
    assert_eq!(children.len(), 2);
    assert_eq!(
        children[1].transform.rect,
        rect(2_743_200, 914_400, 914_400, 914_400)
    );
    assert_eq!(children[1].source.path, vec![0, 0, 2, 3]);
}

#[test]
fn load_fixtures_charts() {
    let p = load("charts.pptx");
    assert_eq!(p.slides.len(), 4);
    for (i, s) in p.slides.iter().enumerate() {
        assert_eq!(s.shapes.len(), 1);
        let ShapeKind::Chart(c) = &s.shapes[0].kind else {
            panic!("グラフではありません")
        };
        assert_eq!(c.part, format!("/ppt/charts/chart{}.xml", i + 1));
        assert_eq!(
            s.shapes[0].transform.rect,
            rect(914_400, 914_400, 6_400_800, 4_572_000)
        );
    }
}

#[test]
fn load_fixtures_50slides() {
    let p = load("50slides.pptx");
    assert_eq!(p.slides.len(), 50);
    for (i, s) in p.slides.iter().enumerate() {
        assert_eq!(s.source.part, format!("/ppt/slides/slide{}.xml", i + 1));
        assert_eq!(text(&s.shapes[0]), format!("スライド {}", i + 1));
        assert_eq!(
            s.shapes[0].transform.rect,
            rect(457_200, 274_638, 8_229_600, 1_143_000)
        );
        let body = &s.shapes[1];
        assert_eq!(text(body), "箇条書き1\n箇条書き2\n箇条書き3");
        assert_eq!(
            body.transform.rect,
            rect(457_200, 1_600_200, 8_229_600, 4_525_963)
        );
        let ShapeKind::Geometry(g) = &body.kind else {
            panic!()
        };
        let para = &g.text.as_ref().unwrap().paragraphs[0];
        assert_eq!(para.bullet, Some(Bullet::Char("•".into())));
        assert_eq!(para.runs[0].props.size, 3200);
        assert_eq!(para.margin_left, Emu(342_900));
        assert_eq!(para.indent, Emu(-342_900));
        assert_eq!(para.space_before, Emu(3200 * 127 * 20 / 100)); // spcPct 20%
    }
}

/// 実物の見本（リポジトリ外）がすべて panic せず資料モデルになる。
#[test]
fn load_fixtures_external() {
    for path in common::external_fixtures("load_fixtures_external") {
        let pkg = open_package(&path, &Limits::default())
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let p = load_presentation(&pkg).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        println!("{}: {} 枚", path.display(), p.slides.len());
    }
}

/// M3-T08: レイアウトの一覧（マスターの `sldLayoutIdLst` の順）と、スライドが使うレイアウト。
#[test]
fn load_fixtures_layouts() {
    let p = load("basic.pptx");
    assert_eq!(p.layouts.len(), 11);
    assert_eq!(p.layouts[0].name, "Title Slide");
    assert_eq!(p.layouts[0].part, "/ppt/slideLayouts/slideLayout1.xml");
    let used: Vec<&str> = p
        .slides
        .iter()
        .map(|s| p.layouts[s.layout.unwrap()].name.as_str())
        .collect();
    assert_eq!(used, ["Title Slide", "Blank", "Blank", "Blank", "Blank"]);
    let kinds: Vec<&str> = p.layouts[0]
        .placeholders
        .iter()
        .map(|ph| ph.kind.as_str())
        .collect();
    assert_eq!(kinds, ["ctrTitle", "subTitle", "dt", "ftr", "sldNum"]);
    let sub = &p.layouts[0].placeholders[1];
    assert_eq!(sub.idx, Some(1));
    assert_eq!(
        sub.shape.placeholder,
        Some(ppew_core::model::Placeholder {
            kind: "subTitle".into(),
            idx: Some(1),
        })
    );
    // 読み込んだスライドの枠にも種類が入る（レイアウトを変えたときに中身を移す手がかり）
    let slide_kinds: Vec<&str> = p.slides[0]
        .shapes
        .iter()
        .filter(|x| !x.inherited)
        .filter_map(|x| x.placeholder.as_ref().map(|ph| ph.kind.as_str()))
        .collect();
    assert!(slide_kinds.contains(&"ctrTitle"), "{slide_kinds:?}");
    assert!(sub.shape.transform.rect.width.0 > 0);
    assert_eq!(sub.shape.source.part, "/ppt/slideLayouts/slideLayout1.xml");
    // 入力の案内は消え、書式だけの空の段落が1つ残る
    let ShapeKind::Geometry(g) = &sub.shape.kind else {
        panic!("図形ではありません")
    };
    let text = g.text.as_ref().unwrap();
    assert_eq!(text.paragraphs.len(), 1);
    assert!(text.paragraphs[0].runs.is_empty());
    assert!(p.layouts[0].background.is_some());
    // 飾りの図形は inherited の印つき（D-010）
    assert!(p.layouts.iter().flat_map(|l| &l.decor).all(|s| s.inherited));
    assert!(p.slides.iter().all(|s| {
        s.shapes
            .iter()
            .all(|x| x.inherited == (x.source.part != s.source.part))
    }));
}

/// M3-T06: 表の元の位置と、指定の無いセルの既定の余白・罫線。
#[test]
fn load_fixtures_table_sources_and_defaults() {
    let p = load("basic.pptx");
    let ShapeKind::Table(t) = &p.slides[3].shapes[0].kind else {
        panic!("表ではありません")
    };
    assert_eq!(t.column_sources, [Some(0), Some(1), Some(2)]);
    assert_eq!(t.rows[2].source, Some(2));
    let cell = &t.rows[1].cells[2];
    assert_eq!(cell.source, Some(2));
    assert_eq!(
        cell.text.insets,
        [Emu(91_440), Emu(45_720), Emu(91_440), Emu(45_720)]
    );
    assert_eq!(cell.text.anchor, VerticalAnchor::Top);
    // shortcut: 表の様式を読まないので、指定の無い辺は細い黒線
    let thin = Some(ppew_core::model::Line {
        dash: Default::default(),
        color: Color::BLACK,
        width: Emu(9_525),
    });
    assert_eq!(
        cell.borders,
        [thin.clone(), thin.clone(), thin.clone(), thin]
    );
}

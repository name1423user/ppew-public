//! M4-T01: 編集した内容の保存（AC-008・009・010・011(b)）。
//!
//! 編集 → `save_presentation_to_vec` → 読み直して、(1) 資料モデルが編集後と一致し、(2) 変えたはずの
//! 部品以外がバイト単位で同じで、(3) 書き直した部品も元の要素（理解しない要素を含む）を保つことを確かめる。

use std::collections::BTreeSet;
use std::io::{Cursor, Read, Write};

use ppew_core::edit::{
    CellRange, Format, History, Op, ShapeAddr, TextPos, TextTarget, cell_fill_op, delete_column_op,
    delete_row_op, format_op, insert_column_op, insert_row_op, merge_cells_op,
    new_slide_from_layout_op, set_column_width_op, set_row_height_op, split_paragraph_op,
};
use ppew_core::model::{
    Color, Emu, Fill, Paragraph, Presentation, Run, Shape, ShapeKind, Slide, SourceRef, TextBody,
};
use ppew_core::package::{Limits, Package, open_package, open_package_bytes};
use ppew_ooxml::{load_presentation, save_presentation, save_presentation_to_vec};

use crate::common;

fn open(name: &str) -> (Package, Presentation) {
    let pkg = open_package(common::fixture(name), &Limits::default()).unwrap();
    let pres = load_presentation(&pkg).unwrap();
    (pkg, pres)
}

/// 保存して読み直す。読み直したパッケージと資料モデルを返す。
/// `PPEW_DUMP_TMP=<フォルダ>` を付けると、保存したファイルをそこに書く（PowerPoint での手動確認用）。
fn save_reload(pkg: &Package, base: &Presentation, pres: &Presentation) -> (Package, Presentation) {
    let bytes = save_presentation_to_vec(pkg, base, pres).unwrap();
    if let Some(d) = std::env::var_os("PPEW_DUMP_TMP") {
        let n = std::thread::current()
            .name()
            .unwrap_or("x")
            .replace("::", "_");
        std::fs::write(std::path::Path::new(&d).join(format!("{n}.pptx")), &bytes).unwrap();
    }
    let after = open_package_bytes(bytes, &Limits::default()).unwrap();
    let reloaded = load_presentation(&after).unwrap();
    (after, reloaded)
}

/// 書き直した・足した・消した部品の名前。
fn changed_parts(before: &Package, after: &Package) -> BTreeSet<String> {
    let a: BTreeSet<&str> = before.part_names().collect();
    let b: BTreeSet<&str> = after.part_names().collect();
    let mut out: BTreeSet<String> = a.symmetric_difference(&b).map(|s| s.to_string()).collect();
    for p in a.intersection(&b) {
        if before.read_part(p).unwrap() != after.read_part(p).unwrap() {
            out.insert(p.to_string());
        }
    }
    out
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|s| s.to_string()).collect()
}

/// 比べるために、保存で変わってよいもの（元の位置 `source`・ランの区切り）をそろえる。
fn normalize(p: &Presentation) -> Presentation {
    fn text(t: &mut TextBody) {
        for p in &mut t.paragraphs {
            para(p);
        }
    }
    fn para(p: &mut Paragraph) {
        let mut runs: Vec<Run> = Vec::new();
        for r in p.runs.drain(..) {
            match runs.last_mut() {
                Some(l) if l.props == r.props => l.text.push_str(&r.text),
                _ if r.text.is_empty() => {}
                _ => runs.push(r),
            }
        }
        p.runs = runs;
    }
    fn shape(s: &mut Shape) {
        s.source = SourceRef::default();
        match &mut s.kind {
            ShapeKind::Geometry(g) => {
                if let Some(t) = &mut g.text {
                    text(t);
                }
            }
            ShapeKind::Table(t) => {
                t.column_sources.iter_mut().for_each(|c| *c = None);
                for r in &mut t.rows {
                    r.source = None;
                    for c in &mut r.cells {
                        c.source = None;
                        text(&mut c.text);
                    }
                }
            }
            ShapeKind::Group { children, .. } | ShapeKind::Diagram { children } => {
                children.iter_mut().for_each(shape)
            }
            ShapeKind::Chart(c) => c.part.clear(),
            // 新しく足した画像は保存で部品名が付く
            ShapeKind::Picture(p) => p.image.part.clear(),
            _ => {}
        }
    }
    let mut p = p.clone();
    p.fonts_used.clear();
    // 読み込み時の警告は保存で比べない（D-022）。壊れた部品を書き直すと消える
    p.warnings.clear();
    for s in &mut p.slides {
        s.source = SourceRef::default();
        s.shapes.iter_mut().for_each(shape);
        if let Some(n) = &mut s.notes {
            text(n);
        }
    }
    for l in &mut p.layouts {
        l.decor.iter_mut().for_each(shape);
        for ph in &mut l.placeholders {
            shape(&mut ph.shape);
        }
    }
    p
}

fn assert_same_model(edited: &Presentation, reloaded: &Presentation) {
    let (a, b) = (normalize(edited), normalize(reloaded));
    assert_eq!(a.slides.len(), b.slides.len(), "スライドの枚数");
    for (i, (x, y)) in a.slides.iter().zip(&b.slides).enumerate() {
        assert_eq!(x.shapes.len(), y.shapes.len(), "スライド {i} の図形の数");
        for (j, (s, t)) in x.shapes.iter().zip(&y.shapes).enumerate() {
            assert_eq!(s, t, "スライド {i} の図形 {j}");
        }
        assert_eq!(x, y, "スライド {i}");
    }
    assert_eq!(a, b);
}

fn target(slide: usize, shape: usize) -> TextTarget {
    TextTarget {
        shape: ShapeAddr::top(slide, shape),
        cell: None,
    }
}

/// 飾りを除いたスライドの図形の番号。
fn own(pres: &Presentation, slide: usize, n: usize) -> usize {
    pres.slides[slide]
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.inherited)
        .nth(n)
        .unwrap()
        .0
}

fn part_text(pkg: &Package, part: &str) -> String {
    String::from_utf8(pkg.read_part(part).unwrap()).unwrap()
}

/// 何も変えずに保存すると全部品がバイト単位で同じ（AC-011(a) を新しい保存の入口でも）。
#[test]
fn save_without_edits_keeps_every_byte() {
    for path in common::own_fixtures() {
        let pkg = open_package(&path, &Limits::default()).unwrap();
        let base = load_presentation(&pkg).unwrap();
        let bytes = save_presentation_to_vec(&pkg, &base, &base.clone()).unwrap();
        let after = open_package_bytes(bytes, &Limits::default()).unwrap();
        assert!(changed_parts(&pkg, &after).is_empty(), "{}", path.display());
    }
}

/// 文字を1か所変えて保存（AC-011(b)）: 書き直すのはそのスライドの部品だけ。
#[test]
fn text_edit_roundtrip() {
    let (pkg, base) = open("basic.pptx");
    let mut pres = base.clone();
    let mut h = History::new();
    let i = own(&pres, 1, 0);
    h.apply(
        &mut pres,
        Op::InsertText {
            target: target(1, i),
            paragraph: 0,
            offset: 0,
            text: "追加 & <文字> ".into(),
        },
    )
    .unwrap();
    // 2段落目の一部を斜体・青に、1段落目を2つに分ける
    let t = target(1, i);
    for f in [Format::Italic(true), Format::Color(Color::rgb(0, 0, 255))] {
        let op = format_op(
            &pres,
            &t,
            TextPos {
                paragraph: 1,
                offset: 0,
            },
            TextPos {
                paragraph: 1,
                offset: 6,
            },
            &f,
        )
        .unwrap();
        h.apply(&mut pres, op).unwrap();
    }
    let (op, _) = split_paragraph_op(
        &pres,
        &t,
        TextPos {
            paragraph: 0,
            offset: 9,
        },
    )
    .unwrap();
    h.apply(&mut pres, op).unwrap();
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    assert_eq!(
        changed_parts(&pkg, &after),
        set(&["/ppt/slides/slide2.xml"])
    );
    // 書き直した部品も、変えていない段落は元の要素のまま
    let xml = part_text(&after, "/ppt/slides/slide2.xml");
    assert!(
        xml.contains("<a:bodyPr wrap=\"square\"><a:spAutoFit/></a:bodyPr>"),
        "{xml}"
    );
    assert!(
        xml.contains("追加 &amp; ") && xml.contains("&lt;文字&gt; "),
        "{xml}"
    );
}

/// 図形の移動・大きさ・塗り・削除・追加（AC-011）。
#[test]
fn shape_edit_roundtrip() {
    let (pkg, base) = open("basic.pptx");
    let mut pres = base.clone();
    let mut h = History::new();
    let rect = own(&pres, 2, 0);
    let oval = own(&pres, 2, 1);
    let mut t = pres.slides[2].shapes[rect].transform;
    t.rect.x = Emu(t.rect.x.0 + 12_345);
    t.rect.width = Emu(t.rect.width.0 * 2);
    t.rotation = 5_400_000;
    h.apply(
        &mut pres,
        Op::SetTransform {
            shape: ShapeAddr::top(2, rect),
            transform: t,
        },
    )
    .unwrap();
    let mut s = pres.slides[2].shapes[rect].clone();
    if let ShapeKind::Geometry(g) = &mut s.kind {
        g.fill = Some(Fill::LinearGradient {
            stops: vec![(0, Color::rgb(255, 0, 0)), (100_000, Color::rgb(0, 0, 255))],
            angle: 5_400_000,
        });
        g.line = Some(ppew_core::model::Line {
            dash: Default::default(),
            color: Color::rgb(1, 2, 3),
            width: Emu(25_400),
        });
    }
    h.apply(
        &mut pres,
        Op::ReplaceShape {
            shape: ShapeAddr::top(2, rect),
            new: Box::new(s.clone()),
        },
    )
    .unwrap();
    h.apply(
        &mut pres,
        Op::DeleteShape {
            shape: ShapeAddr::top(2, oval),
        },
    )
    .unwrap();
    // 写し元の無い新しい図形（資料モデルから書く）
    let mut fresh = s;
    fresh.source = SourceRef::default();
    fresh.id = 99;
    fresh.name = "新しい図形".into();
    fresh.transform.rect.y = Emu(100);
    let n = pres.slides[2].shapes.len();
    h.apply(
        &mut pres,
        Op::InsertShape {
            at: ShapeAddr::top(2, n),
            new: Box::new(fresh),
        },
    )
    .unwrap();
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    assert_eq!(
        changed_parts(&pkg, &after),
        set(&["/ppt/slides/slide3.xml"])
    );
}

/// 表のセルの文字・行と列の追加と削除・結合・幅・高さ・塗り（AC-008）。
#[test]
fn table_edit_roundtrip() {
    let (pkg, base) = open("basic.pptx");
    let mut pres = base.clone();
    let mut h = History::new();
    let ti = own(&pres, 3, 0);
    let addr = ShapeAddr::top(3, ti);
    h.apply(
        &mut pres,
        Op::InsertText {
            target: TextTarget {
                shape: addr.clone(),
                cell: Some((0, 0)),
            },
            paragraph: 0,
            offset: 0,
            text: "直した".into(),
        },
    )
    .unwrap();
    type Step<'a> = Box<dyn Fn(&Presentation) -> Vec<Op> + 'a>;
    let steps: Vec<Step> = vec![
        Box::new(|p| insert_row_op(p, &addr, 1).unwrap()),
        Box::new(|p| insert_column_op(p, &addr, 3).unwrap()),
        Box::new(|p| delete_row_op(p, &addr, 3).unwrap()),
        Box::new(|p| delete_column_op(p, &addr, 0).unwrap()),
        Box::new(|p| insert_row_op(p, &addr, 3).unwrap()),
        Box::new(|p| {
            merge_cells_op(
                p,
                &addr,
                CellRange {
                    first: (1, 0),
                    last: (2, 1),
                },
            )
            .unwrap()
        }),
        Box::new(|p| set_column_width_op(p, &addr, 2, Emu(1_000_000)).unwrap()),
        Box::new(|p| set_row_height_op(p, &addr, 0, Emu(600_000)).unwrap()),
        Box::new(|p| {
            cell_fill_op(
                p,
                &addr,
                CellRange {
                    first: (0, 0),
                    last: (0, 2),
                },
                Some(Fill::Solid(Color::rgb(0x12, 0x34, 0x56))),
            )
            .unwrap()
        }),
    ];
    for step in &steps {
        let ops = step(&pres);
        h.apply_group(&mut pres, ops).unwrap();
    }
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    assert_eq!(
        changed_parts(&pkg, &after),
        set(&["/ppt/slides/slide4.xml"])
    );
    let ShapeKind::Table(t) = &reloaded.slides[3].shapes[own(&reloaded, 3, 0)].kind else {
        panic!("表がありません");
    };
    assert_eq!((t.rows.len(), t.column_widths.len()), (4, 3));
    let xml = part_text(&after, "/ppt/slides/slide4.xml");
    assert!(
        xml.contains("hMerge=\"1\"") && xml.contains("vMerge=\"1\""),
        "{xml}"
    );
}

/// グラフの値と散布図の x の値（AC-009）: グラフの XML と中の Excel の両方が変わる。
#[test]
fn chart_edit_roundtrip() {
    let (pkg, base) = open("charts.pptx");
    let mut pres = base.clone();
    let mut h = History::new();
    let bar = own(&pres, 0, 0);
    h.apply(
        &mut pres,
        Op::SetChartValue {
            shape: ShapeAddr::top(0, bar),
            series: 1,
            index: 2,
            value: Some(42.5),
        },
    )
    .unwrap();
    let sc = own(&pres, 3, 0);
    h.apply(
        &mut pres,
        Op::SetChartXValue {
            shape: ShapeAddr::top(3, sc),
            series: 0,
            index: 0,
            value: Some(7.0),
        },
    )
    .unwrap();
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    let changed = changed_parts(&pkg, &after);
    assert_eq!(changed.len(), 4, "{changed:?}");
    assert!(
        changed
            .iter()
            .all(|p| p.starts_with("/ppt/charts/") || p.starts_with("/ppt/embeddings/"))
    );
}

/// スライドのレイアウトから追加・複製・削除・並べ替え・背景・レイアウト変更（AC-010）。
#[test]
fn slide_ops_roundtrip() {
    let (pkg, base) = open("basic.pptx");
    let mut pres = base.clone();
    let mut h = History::new();
    // 画像のスライドを複製（UI の slide_ops::duplicate と同じ形。D-013）
    let dup = Slide {
        source: SourceRef::default(),
        ..pres.slides[2].clone()
    };
    h.apply(
        &mut pres,
        Op::InsertSlide {
            index: 3,
            slide: Box::new(dup),
        },
    )
    .unwrap();
    // 「タイトルとコンテンツ」から追加して文字を入れる
    let op = new_slide_from_layout_op(&pres, 1, 1).unwrap();
    h.apply(&mut pres, op).unwrap();
    let ph = own(&pres, 1, 0);
    h.apply(
        &mut pres,
        Op::InsertText {
            target: target(1, ph),
            paragraph: 0,
            offset: 0,
            text: "新しいタイトル".into(),
        },
    )
    .unwrap();
    // 表のスライド（今は 5 番目）を消し、先頭を末尾へ
    h.apply(&mut pres, Op::DeleteSlide { index: 5 }).unwrap();
    let n = pres.slides.len();
    h.apply(&mut pres, Op::MoveSlide { from: 0, to: n - 1 })
        .unwrap();
    // 背景とレイアウトの変更
    h.apply(
        &mut pres,
        Op::SetSlideBackground {
            index: 1,
            fill: Some(Fill::Solid(Color::rgb(0xFE, 0xDC, 0xBA))),
        },
    )
    .unwrap();
    let last = pres.slides.len() - 1;
    h.apply(
        &mut pres,
        Op::SetSlideLayout {
            index: last,
            layout: 1,
        },
    )
    .unwrap();
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    let changed = changed_parts(&pkg, &after);
    // 消したスライドの部品は消え、新しいスライドは新しい部品になる
    assert!(changed.contains("/ppt/slides/slide4.xml"), "{changed:?}");
    assert!(!after.contains("/ppt/slides/slide4.xml"));
    assert!(after.contains("/ppt/slides/slide6.xml") && after.contains("/ppt/slides/slide7.xml"));
    // 触っていないスライドとレイアウト・画像はバイト単位で同じ
    for p in [
        "/ppt/slides/slide3.xml",
        "/ppt/slides/slide5.xml",
        "/ppt/media/image1.png",
    ] {
        assert!(!changed.contains(p), "{p} が変わりました: {changed:?}");
    }
    assert!(changed.iter().all(|p| !p.starts_with("/ppt/slideLayouts/")));
    // 新しいスライドの内容の種類が登録されている
    let ct = part_text(&after, "/[Content_Types].xml");
    assert!(ct.contains("/ppt/slides/slide6.xml") && !ct.contains("/ppt/slides/slide4.xml"));
}

/// 複製したスライドのグラフは部品ごと複製し、複製側の値の変更は元のグラフに影響しない（D-013）。
#[test]
fn duplicated_chart_is_independent() {
    let (pkg, base) = open("charts.pptx");
    let mut pres = base.clone();
    let mut h = History::new();
    let dup = Slide {
        source: SourceRef::default(),
        ..pres.slides[0].clone()
    };
    h.apply(
        &mut pres,
        Op::InsertSlide {
            index: 1,
            slide: Box::new(dup),
        },
    )
    .unwrap();
    let bar = own(&pres, 1, 0);
    h.apply(
        &mut pres,
        Op::SetChartValue {
            shape: ShapeAddr::top(1, bar),
            series: 0,
            index: 0,
            value: Some(99.0),
        },
    )
    .unwrap();
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    let part = |p: &Presentation, i: usize| match &p.slides[i].shapes[own(p, i, 0)].kind {
        ShapeKind::Chart(c) => c.part.clone(),
        _ => panic!("グラフがありません"),
    };
    assert_ne!(part(&reloaded, 0), part(&reloaded, 1));
    // 元のグラフと中の Excel は変わらない
    let changed = changed_parts(&pkg, &after);
    assert!(
        !changed.iter().any(|p| p == "/ppt/charts/chart1.xml"),
        "{changed:?}"
    );
    assert!(
        !changed
            .iter()
            .any(|p| p.starts_with("/ppt/embeddings/") && pkg.contains(p))
    );
}

/// アニメーションの付いた図形を消すと、その効果も外れる（PowerPoint の修復を避ける）。
#[test]
fn delete_animated_shape_roundtrip() {
    let (pkg, base) = open("animation.pptx");
    let (si, idx) = base
        .slides
        .iter()
        .enumerate()
        .find_map(|(i, s)| {
            let id = s.animation.first()?.effects.first()?.shape_id;
            Some((
                i,
                s.shapes
                    .iter()
                    .position(|sh| sh.id == id && !sh.inherited)?,
            ))
        })
        .unwrap();
    let mut pres = base.clone();
    let mut h = History::new();
    h.apply(
        &mut pres,
        Op::DeleteShape {
            shape: ShapeAddr::top(si, idx),
        },
    )
    .unwrap();
    let (_, reloaded) = save_reload(&pkg, &base, &pres);
    let id = base.slides[si].shapes[idx].id;
    assert!(
        reloaded.slides[si]
            .animation
            .iter()
            .flat_map(|a| &a.effects)
            .all(|e| e.shape_id != id)
    );
    assert_eq!(
        reloaded.slides[si].shapes.len(),
        pres.slides[si].shapes.len()
    );
}

/// 理解しない要素・属性・名前空間宣言は、書き直す部品でも残る（AC-011・CLAUDE.md 0章）。
#[test]
fn unknown_elements_survive_edit() {
    let src = std::fs::read(common::fixture("basic.pptx")).unwrap();
    let bytes = patch_zip(&src, "ppt/slides/slide2.xml", |xml| {
        xml.replacen(
            "<p:sld ",
            "<p:sld xmlns:x=\"urn:ppew:x\" x:keep=\"1\" ",
            1,
        )
        .replacen(
            "</p:txBody></p:sp>",
            "</p:txBody><p:extLst><p:ext uri=\"{PPEW}\"><x:data v=\"2\"/></p:ext></p:extLst></p:sp><x:unknown a=\"b\"><x:c/></x:unknown>",
            1,
        )
        .replacen("<a:r><a:t>", "<a:r><a:rPr lang=\"ja-JP\" x:mark=\"3\"/><a:t>", 1)
    });
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let base = load_presentation(&pkg).unwrap();
    let mut pres = base.clone();
    let i = own(&pres, 1, 0);
    History::new()
        .apply(
            &mut pres,
            Op::InsertText {
                target: target(1, i),
                paragraph: 0,
                offset: 3,
                text: "X".into(),
            },
        )
        .unwrap();
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    let xml = part_text(&after, "/ppt/slides/slide2.xml");
    for keep in [
        "xmlns:x=\"urn:ppew:x\"",
        "x:keep=\"1\"",
        "<x:data v=\"2\"/>",
        "<x:unknown a=\"b\"><x:c/></x:unknown>",
        "lang=\"ja-JP\" x:mark=\"3\"",
    ] {
        assert!(xml.contains(keep), "{keep} が消えました: {xml}");
    }
}

/// 外部のツール（python-pptx）でも読めることは手で確かめる。ここでは上書き保存の入口を確かめる。
#[test]
fn save_presentation_writes_file() {
    let (pkg, base) = open("basic.pptx");
    let mut pres = base.clone();
    pres.slides.swap(0, 1);
    let dir = common::temp_dir("save_presentation");
    let out = dir.join("out.pptx");
    save_presentation(&pkg, &base, &pres, &out, ppew_core::fsio::Existing::Own).unwrap();
    let again = open_package(&out, &Limits::default()).unwrap();
    assert_same_model(&pres, &load_presentation(&again).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 見本（`PPEW_FIXTURES`）で、各スライドの最初の文字を1か所変えて保存（AC-011(b)）。
#[test]
fn text_edit_external_fixtures() {
    for path in common::external_fixtures("text_edit_external_fixtures") {
        let pkg = open_package(&path, &Limits::default()).unwrap();
        let base = load_presentation(&pkg).unwrap();
        let mut pres = base.clone();
        let found = pres.slides.iter().enumerate().find_map(|(si, s)| {
            s.shapes
                .iter()
                .enumerate()
                .find_map(|(i, sh)| match &sh.kind {
                    ShapeKind::Geometry(g)
                        if !sh.inherited
                            && g.text.as_ref().is_some_and(|t| !t.paragraphs.is_empty()) =>
                    {
                        Some((si, i))
                    }
                    _ => None,
                })
        });
        let Some((si, i)) = found else { continue };
        History::new()
            .apply(
                &mut pres,
                Op::InsertText {
                    target: target(si, i),
                    paragraph: 0,
                    offset: 0,
                    text: "PPEW".into(),
                },
            )
            .unwrap();
        let (after, reloaded) = save_reload(&pkg, &base, &pres);
        assert_same_model(&pres, &reloaded);
        let changed = changed_parts(&pkg, &after);
        assert_eq!(changed.len(), 1, "{}: {changed:?}", path.display());
    }
}

/// zip の1つの部品を書き換えた写しを作る（テスト用の見本）。
fn patch_zip(src: &[u8], name: &str, f: impl Fn(&str) -> String) -> Vec<u8> {
    let mut zin = zip::ZipArchive::new(Cursor::new(src)).unwrap();
    let mut zout = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zin.len() {
        let mut file = zin.by_index(i).unwrap();
        let n = file.name().unwrap().into_owned();
        let mut data = Vec::new();
        file.read_to_end(&mut data).unwrap();
        if n == name {
            data = f(std::str::from_utf8(&data).unwrap()).into_bytes();
        }
        zout.start_file(n, zip::write::SimpleFileOptions::default())
            .unwrap();
        zout.write_all(&data).unwrap();
    }
    zout.finish().unwrap().into_inner()
}

/// グループの中の図形の移動と、グループの子の削除（AC-011）。
#[test]
fn group_edit_roundtrip() {
    let (pkg, base) = open("basic.pptx");
    let mut pres = base.clone();
    let mut h = History::new();
    let g = own(&pres, 4, 0);
    let first = ShapeAddr {
        slide: 4,
        path: vec![g, 0],
    };
    let ShapeKind::Group { children, .. } = &pres.slides[4].shapes[g].kind else {
        panic!("グループがありません");
    };
    let mut t = children[0].transform;
    t.rect.y = Emu(t.rect.y.0 + 254_000);
    h.apply(
        &mut pres,
        Op::SetTransform {
            shape: first,
            transform: t,
        },
    )
    .unwrap();
    h.apply(
        &mut pres,
        Op::DeleteShape {
            shape: ShapeAddr {
                slide: 4,
                path: vec![g, 1],
            },
        },
    )
    .unwrap();
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    assert_eq!(
        changed_parts(&pkg, &after),
        set(&["/ppt/slides/slide5.xml"])
    );
}

/// 影・グラデーション・切り抜き・自由形状・SmartArt・無いフォントのスライドを複製し、
/// 複製側の文字を変えても、元のスライドと複製が読み直して一致する（D-013）。
#[test]
fn duplicate_fidelity_slides_roundtrip() {
    let (pkg, base) = open("fidelity.pptx");
    let mut pres = base.clone();
    let mut h = History::new();
    for i in 0..base.slides.len() {
        let dup = Slide {
            source: SourceRef::default(),
            ..pres.slides[i].clone()
        };
        let n = pres.slides.len();
        h.apply(
            &mut pres,
            Op::InsertSlide {
                index: n,
                slide: Box::new(dup),
            },
        )
        .unwrap();
    }
    // 複製した1枚目の「無いフォント」の文字に足す
    let si = base.slides.len();
    let (i, _) = pres.slides[si]
        .shapes
        .iter()
        .enumerate()
        .find(|(_, s)| {
            matches!(&s.kind, ShapeKind::Geometry(g) if g.text.as_ref().is_some_and(|t| t.paragraphs.iter().any(|p| p.runs.iter().any(|r| r.props.latin_font == "Forma Missing Font"))))
        })
        .unwrap();
    h.apply(
        &mut pres,
        Op::InsertText {
            target: target(si, i),
            paragraph: 0,
            offset: 0,
            text: "複製: ".into(),
        },
    )
    .unwrap();
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    // 元のスライドと画像・SmartArt の部品は変わらない
    let changed = changed_parts(&pkg, &after);
    assert!(
        changed.iter().all(|p| !pkg.contains(p)
            || p == "/ppt/presentation.xml"
            || p == "/ppt/_rels/presentation.xml.rels"
            || p == "/[Content_Types].xml"),
        "{changed:?}"
    );
    let xml = part_text(&after, "/ppt/slides/slide3.xml");
    assert!(
        xml.contains("Forma Missing EA") && xml.contains("複製: "),
        "{xml}"
    );
}

#[path = "insert.rs"]
mod insert;

#[path = "stage2.rs"]
mod stage2;

#[path = "notes.rs"]
mod notes;

#[path = "comments.rs"]
mod comments;

#[path = "slide_size.rs"]
mod slide_size;

/// 重ね順: 保存して開き直すと順が残り、アニメーション（図形 ID を指す）も同じ。元に戻すと元の順。
#[test]
fn move_shape_roundtrip() {
    let (pkg, base) = open("animation.pptx");
    let slide = base
        .slides
        .iter()
        .position(|s| {
            !s.animation.is_empty() && s.shapes.iter().filter(|x| !x.inherited).count() > 1
        })
        .unwrap();
    let mut pres = base.clone();
    let back = own(&pres, slide, 0);
    let front = pres.slides[slide].shapes.len() - 1;
    let mut h = History::new();
    h.apply(
        &mut pres,
        Op::MoveShape {
            shape: ShapeAddr::top(slide, back),
            to: front,
        },
    )
    .unwrap();
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    assert_eq!(changed_parts(&pkg, &after).len(), 1);
    h.undo(&mut pres).unwrap();
    assert_eq!(pres, base);
}

//! UI-3c: スライドの大きさの変更の保存（D-162）。

use ppew_core::edit::{EditError, History, Op, ShapeAddr, new_slide_from_layout_op};
use ppew_core::model::{Emu, Presentation, Shape, ShapeKind, Slide, SourceRef};
use ppew_ooxml::{save_presentation_new_to_vec, save_presentation_to_vec};

use super::insert::check_with_python;
use super::{assert_same_model, changed_parts, open, own, part_text, save_reload};
use crate::common;

const WIDE: (Emu, Emu) = (Emu(12_192_000), Emu(6_858_000));
/// 見本（4:3）から変えると 0.75 倍になる大きさ。
const SMALL: (Emu, Emu) = (Emu(9_144_000), Emu(5_143_500));

fn resize(pres: &mut Presentation, h: &mut History, size: (Emu, Emu)) {
    h.apply(pres, Op::SetSlideSize { size }).unwrap();
}

/// 開き直した資料には無い、変える前の大きさの記録を外す。
fn reopened(pres: &Presentation) -> Presentation {
    Presentation {
        prev_sizes: Vec::new(),
        ..pres.clone()
    }
}

/// どの見本も、変えて保存して開き直すと画面の資料と同じになる（続けて2回変えても）。
#[test]
fn slide_size_roundtrips_every_fixture() {
    for path in common::own_fixtures() {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let (pkg, base) = open(&name);
        for sizes in [&[SMALL][..], &[WIDE], &[SMALL, WIDE]] {
            println!("{name} {sizes:?}");
            let mut pres = base.clone();
            let mut h = History::new();
            for s in sizes {
                resize(&mut pres, &mut h, *s);
            }
            let (after, reloaded) = save_reload(&pkg, &base, &pres);
            assert_eq!(reloaded.slide_size, *sizes.last().unwrap());
            assert_same_model(&reopened(&pres), &reloaded);
            // 部品は増えも減りもしない
            assert_eq!(pkg.part_names().count(), after.part_names().count());
            // 元に戻すと、保存しても全部品が元のまま
            while h.undo(&mut pres).unwrap() {}
            assert_eq!(pres, base);
            let (back, _) = save_reload(&pkg, &base, &pres);
            assert!(changed_parts(&pkg, &back).is_empty());
        }
    }
}

/// 継承は切らない: スライドのプレースホルダに位置も文字の大きさも書き足さず、マスターの方を縮める。
#[test]
fn slide_size_keeps_inheritance_and_other_parts() {
    let (pkg, base) = open("basic.pptx");
    let mut pres = base.clone();
    resize(&mut pres, &mut History::new(), SMALL);
    let (after, _) = save_reload(&pkg, &base, &pres);
    let count = |p: &ppew_core::package::Package, part: &str, s: &str| {
        part_text(p, part).matches(s).count()
    };
    for i in 1..=base.slides.len() {
        let part = format!("/ppt/slides/slide{i}.xml");
        for s in ["<a:xfrm", " sz=", "<a:rPr", "<a:fld"] {
            assert_eq!(count(&pkg, &part, s), count(&after, &part, s), "{part} {s}");
        }
    }
    let xml = part_text(&after, "/ppt/presentation.xml");
    assert!(
        xml.contains(
            r#"<p:sldSz cx="9144000" cy="5143500"/><p:notesSz cx="6858000" cy="9144000"/>"#
        ),
        "{xml}"
    );
    let master = "/ppt/slideMasters/slideMaster1.xml";
    assert_eq!(count(&pkg, master, r#"sz="4400""#), 1);
    assert_eq!(count(&after, master, r#"sz="3300""#), 1);
    let changed = changed_parts(&pkg, &after);
    let resized = |p: &String| {
        ["/ppt/slides/", "/ppt/slideLayouts/", "/ppt/slideMasters/"]
            .iter()
            .any(|d| p.starts_with(d))
            || p == "/ppt/presentation.xml"
    };
    assert!(changed.iter().all(resized), "{changed:?}");
    check_with_python(
        "slide_size",
        &save_presentation_to_vec(&pkg, &base, &pres).unwrap(),
        r#"
import sys, pptx
p = pptx.Presentation(sys.argv[1])
assert (p.slide_width, p.slide_height) == (9144000, 5143500)
for s in p.slides:
    for sh in s.shapes:
        assert sh.left >= 0 and sh.left + sh.width <= p.slide_width, (sh.name, sh.left, sh.width)
"#,
        &[],
    );
}

/// 大きさを変えた前と後の編集（移動・追加・複製・削除・並べ替え）も一緒に保存できる。
#[test]
fn slide_size_with_other_edits() {
    let (pkg, base) = open("basic.pptx");
    let mut pres = base.clone();
    let mut h = History::new();
    let shape = ShapeAddr::top(1, own(&pres, 1, 0));
    let shift = |pres: &mut Presentation, h: &mut History| {
        let mut transform = pres.slides[1].shapes[shape.path[0]].transform;
        transform.rect.x.0 += 100_000;
        let shape = shape.clone();
        h.apply(pres, Op::SetTransform { shape, transform })
            .unwrap();
    };
    shift(&mut pres, &mut h);
    resize(&mut pres, &mut h, SMALL);
    shift(&mut pres, &mut h);
    let new = new_slide_from_layout_op(&pres, 1, 0).unwrap();
    let copy = Slide {
        source: SourceRef::default(),
        ..pres.slides[1].clone()
    };
    for op in [
        new,
        Op::InsertSlide {
            index: 3,
            slide: Box::new(copy),
        },
        Op::DeleteSlide { index: 1 },
        Op::MoveSlide { from: 0, to: 2 },
    ] {
        h.apply(&mut pres, op).unwrap();
    }
    let (_, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&reopened(&pres), &reloaded);
}

/// SmartArt は描画済みの図形も縮める。
#[test]
fn slide_size_scales_smartart_drawing() {
    let (pkg, base) = open("fidelity.pptx");
    let mut pres = base.clone();
    resize(&mut pres, &mut History::new(), SMALL);
    let (_, reloaded) = save_reload(&pkg, &base, &pres);
    let first = |p: &Presentation| {
        let find = |s: &Shape| match &s.kind {
            ShapeKind::Diagram { children } => children.first().cloned(),
            _ => None,
        };
        let shapes = p.slides.iter().flat_map(|s| &s.shapes);
        shapes.filter_map(find).next().unwrap().transform.rect.width
    };
    assert_eq!(first(&reloaded).0 * 4, first(&base).0 * 3);
}

/// 元の .pptx が無い資料（.ppt・新規）も新しい大きさで書く。範囲の外は断る。
#[test]
fn slide_size_new_file_and_limits() {
    let (_, mut pres) = open("basic.pptx");
    let mut h = History::new();
    resize(&mut pres, &mut h, WIDE);
    let (bytes, _) = save_presentation_new_to_vec(&pres).unwrap();
    let pkg = ppew_core::package::open_package_bytes(bytes, &Default::default()).unwrap();
    let back = ppew_ooxml::load_presentation(&pkg).unwrap();
    assert_eq!(back.slide_size, WIDE);
    let before = pres.clone();
    let size = (Emu(914_399), Emu(6_858_000));
    assert_eq!(
        h.apply(&mut pres, Op::SetSlideSize { size }),
        Err(EditError::BadSlideSize)
    );
    assert_eq!(pres, before);
}

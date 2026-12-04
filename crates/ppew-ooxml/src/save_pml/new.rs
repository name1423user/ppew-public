//! 元のパッケージの無い資料（.ppt から開いた資料）を .pptx として書き出す（M4-T02・D-012）。
//!
//! 空のマスター・白紙のレイアウト1つ・テーマだけの骨組みのパッケージを作り、そこへ全スライドを
//! 「新しいスライド」として [`Writer`] で書く（`save_presentation` と同じ書き方を使う）。
//! - マスター由来の図形（`inherited`）は各スライドの図形として書く（見た目を保つため）。
//! - 読めたグラフは新しいグラフとして書く。読めなかったグラフ・SmartArt・未対応の図形は書けないので省き、省いた数を返す。
//! - 画像は `/ppt/media/imageN.ext` の部品として骨組みに入れる。

use std::collections::HashMap;
use std::io::{Cursor, Seek, Write};
use std::path::Path;

use ppew_core::model::{Fill, Presentation, Shape, ShapeKind, SourceRef};
use ppew_core::package::{Limits, open_package_bytes};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::{NS_A, NS_P, NS_R, NS_RELS, PROLOG, Writer, image_content_type, image_ext};
use crate::save::write_atomically;
use crate::{SaveError, load_presentation};

/// 元のパッケージの無い資料 `pres` を .pptx として `path` へ書き出す（一時ファイルに書いて差し替える）。
/// 戻り値は書き出せずに省いた図形（読めなかったグラフ・SmartArt・未対応の図形）の数。
pub fn save_presentation_new(
    pres: &Presentation,
    path: impl AsRef<Path>,
) -> Result<usize, SaveError> {
    let mut omitted = 0;
    write_atomically(
        path.as_ref(),
        |f| {
            omitted = write_new(pres, f)?.1;
            Ok(())
        },
        |_| Ok(()),
    )?;
    Ok(omitted)
}

/// [`save_presentation_new`] の結果をバイト列で返す（.pptx のバイト列, 省いた図形の数）。
pub fn save_presentation_new_to_vec(pres: &Presentation) -> Result<(Vec<u8>, usize), SaveError> {
    let (out, omitted) = write_new(pres, Cursor::new(Vec::new()))?;
    Ok((out.into_inner(), omitted))
}

/// .pptx を `out` へ直接書く。戻り値は (`out`, 省いた図形の数)。
fn write_new<W: Write + Seek>(pres: &Presentation, out: W) -> Result<(W, usize), SaveError> {
    let mut pres = pres.clone();
    let mut omitted = 0;
    let mut images: HashMap<String, (String, std::sync::Arc<[u8]>)> = HashMap::new();
    for slide in &mut pres.slides {
        slide.source = SourceRef::default();
        slide.layout = None;
        if let Some(f) = &mut slide.background {
            media(f, &mut images);
        }
        slide.shapes = prepare(std::mem::take(&mut slide.shapes), &mut images, &mut omitted);
    }
    let skeleton = skeleton(pres.slide_size, &images)?;
    let pkg = open_package_bytes(skeleton, &Limits::default()).map_err(|_| SaveError::Broken)?;
    let base = load_presentation(&pkg).map_err(|_| SaveError::Broken)?;
    let mut w = Writer::new(&pkg, &base)?;
    w.run(&pres)?;
    Ok((w.finish(out)?, omitted))
}

/// 写し元を外し、マスター由来の図形を普通の図形にし、書けない図形を省く。画像の部品名を付け替える。
fn prepare(
    shapes: Vec<Shape>,
    images: &mut HashMap<String, (String, std::sync::Arc<[u8]>)>,
    omitted: &mut usize,
) -> Vec<Shape> {
    let mut out = Vec::with_capacity(shapes.len());
    for mut s in shapes {
        s.source = SourceRef::default();
        s.inherited = false;
        match &mut s.kind {
            // 読めたグラフは資料モデルの値から新しいグラフとして書く（M5-T03）
            ShapeKind::Chart(c)
                if c.chart.as_ref().is_some_and(|c| {
                    !matches!(
                        c.kind,
                        ppew_core::model::ChartKind::Area
                            | ppew_core::model::ChartKind::Unsupported(_)
                    )
                }) =>
            {
                c.part.clear();
            }
            ShapeKind::Chart(_) | ShapeKind::Diagram { .. } | ShapeKind::Unsupported { .. } => {
                *omitted += 1;
                continue;
            }
            ShapeKind::Group { children, .. } => {
                *children = prepare(std::mem::take(children), images, omitted);
            }
            ShapeKind::Geometry(g) => {
                if let Some(f) = &mut g.fill {
                    media(f, images);
                }
            }
            ShapeKind::Picture(p) => rename(&mut p.image, images),
            ShapeKind::Table(t) => {
                for f in t
                    .rows
                    .iter_mut()
                    .flat_map(|r| &mut r.cells)
                    .filter_map(|c| c.fill.as_mut())
                {
                    media(f, images);
                }
            }
        }
        out.push(s);
    }
    out
}

fn media(f: &mut Fill, images: &mut HashMap<String, (String, std::sync::Arc<[u8]>)>) {
    if let Fill::Image(img) = f {
        rename(img, images);
    }
}

/// 画像を `/ppt/media/imageN.ext` に付け替える（元の部品名が同じ画像は同じ部品にする）。
fn rename(
    img: &mut ppew_core::model::Image,
    images: &mut HashMap<String, (String, std::sync::Arc<[u8]>)>,
) {
    let n = images.len() + 1;
    let ext = image_ext(&img.data, &img.part);
    let (name, _) = images
        .entry(img.part.clone())
        .or_insert_with(|| (format!("/ppt/media/image{n}.{ext}"), img.data.clone()));
    img.part = name.clone();
}

const CT_MAIN: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml";
const CT_MASTER: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml";
const CT_LAYOUT: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml";
const CT_THEME: &str = "application/vnd.openxmlformats-officedocument.theme+xml";
const REL_BASE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// 骨組みのパッケージ（スライドなし）の zip。
fn skeleton(
    (cx, cy): (ppew_core::model::Emu, ppew_core::model::Emu),
    images: &HashMap<String, (String, std::sync::Arc<[u8]>)>,
) -> Result<Vec<u8>, SaveError> {
    let rels = |items: &[(&str, &str)]| {
        let mut s = format!("<Relationships xmlns=\"{NS_RELS}\">");
        for (i, (ty, target)) in items.iter().enumerate() {
            s += &format!(
                "<Relationship Id=\"rId{}\" Type=\"{REL_BASE}/{ty}\" Target=\"{target}\"/>",
                i + 1
            );
        }
        s + "</Relationships>"
    };
    let mut exts: Vec<&str> = images
        .values()
        .filter_map(|(n, _)| n.rsplit_once('.').map(|(_, e)| e))
        .collect();
    exts.sort_unstable();
    exts.dedup();
    let mut ct = String::from(
        "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>",
    );
    for e in exts.iter().filter(|e| !["rels", "xml"].contains(e)) {
        ct += &format!(
            "<Default Extension=\"{e}\" ContentType=\"{}\"/>",
            image_content_type(e)
        );
    }
    for (part, ty) in [
        ("/ppt/presentation.xml", CT_MAIN),
        ("/ppt/slideMasters/slideMaster1.xml", CT_MASTER),
        ("/ppt/slideLayouts/slideLayout1.xml", CT_LAYOUT),
        ("/ppt/theme/theme1.xml", CT_THEME),
    ] {
        ct += &format!("<Override PartName=\"{part}\" ContentType=\"{ty}\"/>");
    }
    ct += "</Types>";
    let ns = format!("xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\"");
    let tree = "<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
<p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr></p:spTree>";
    let presentation = format!(
        "<p:presentation {ns}><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst>\
<p:sldSz cx=\"{}\" cy=\"{}\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>",
        cx.0, cy.0
    );
    let master = format!(
        "<p:sldMaster {ns}><p:cSld><p:bg><p:bgRef idx=\"1001\"><a:schemeClr val=\"bg1\"/></p:bgRef></p:bg>{tree}</p:cSld>\
<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" \
accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/>\
<p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rId1\"/></p:sldLayoutIdLst></p:sldMaster>"
    );
    let layout = format!(
        "<p:sldLayout {ns} type=\"blank\" preserve=\"1\"><p:cSld name=\"Blank\">{tree}</p:cSld>\
<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"
    );
    let parts: Vec<(String, Vec<u8>)> = [
        ("[Content_Types].xml", ct),
        (
            "_rels/.rels",
            rels(&[("officeDocument", "ppt/presentation.xml")]),
        ),
        ("ppt/presentation.xml", presentation),
        (
            "ppt/_rels/presentation.xml.rels",
            rels(&[
                ("slideMaster", "slideMasters/slideMaster1.xml"),
                ("theme", "theme/theme1.xml"),
            ]),
        ),
        ("ppt/slideMasters/slideMaster1.xml", master),
        (
            "ppt/slideMasters/_rels/slideMaster1.xml.rels",
            rels(&[
                ("slideLayout", "../slideLayouts/slideLayout1.xml"),
                ("theme", "../theme/theme1.xml"),
            ]),
        ),
        ("ppt/slideLayouts/slideLayout1.xml", layout),
        (
            "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
            rels(&[("slideMaster", "../slideMasters/slideMaster1.xml")]),
        ),
        ("ppt/theme/theme1.xml", theme()),
    ]
    .into_iter()
    .map(|(n, s)| (n.to_owned(), [PROLOG, s.as_bytes()].concat()))
    .collect();
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    // 画像は資料モデルの中身を写さずに書く（L-3）
    let pictures = images
        .values()
        .map(|(n, d)| (n.trim_start_matches('/'), &d[..]));
    for (name, data) in parts
        .iter()
        .map(|(n, d)| (n.as_str(), &d[..]))
        .chain(pictures)
    {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(data)?;
    }
    Ok(zip.finish()?.into_inner())
}

/// Office の既定に近い最小のテーマ。
fn theme() -> String {
    let colors = [
        ("dk1", "000000"),
        ("lt1", "FFFFFF"),
        ("dk2", "44546A"),
        ("lt2", "E7E6E6"),
        ("accent1", "4472C4"),
        ("accent2", "ED7D31"),
        ("accent3", "A5A5A5"),
        ("accent4", "FFC000"),
        ("accent5", "5B9BD5"),
        ("accent6", "70AD47"),
        ("hlink", "0563C1"),
        ("folHlink", "954F72"),
    ]
    .iter()
    .map(|(n, c)| format!("<a:{n}><a:srgbClr val=\"{c}\"/></a:{n}>"))
    .collect::<String>();
    let font =
        |f: &str| format!("<a:latin typeface=\"{f}\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/>");
    let fill = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>";
    let line = format!("<a:ln w=\"6350\">{fill}</a:ln>");
    format!(
        "<a:theme xmlns:a=\"{NS_A}\" name=\"Office\"><a:themeElements><a:clrScheme name=\"Office\">{colors}</a:clrScheme>\
<a:fontScheme name=\"Office\"><a:majorFont>{}</a:majorFont><a:minorFont>{}</a:minorFont></a:fontScheme>\
<a:fmtScheme name=\"Office\"><a:fillStyleLst>{fill}{fill}{fill}</a:fillStyleLst>\
<a:lnStyleLst>{line}{line}{line}</a:lnStyleLst>\
<a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst>\
<a:bgFillStyleLst>{fill}{fill}{fill}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>",
        font("Calibri Light"),
        font("Calibri")
    )
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::sync::Arc;

    use ppew_core::model::{Chart, ChartKind, ChartRef, Emu, Image, Rect};

    use super::*;

    fn template() -> Shape {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/basic.pptx"
        );
        let pkg = ppew_core::package::open_package(path, &Limits::default()).unwrap(); // allow-compliance
        load_presentation(&pkg).unwrap().slides[0].shapes[0].clone() // allow-compliance
    }

    fn chart(kind: Option<ChartKind>) -> Shape {
        let mut s = template();
        s.kind = ShapeKind::Chart(ChartRef {
            part: "/ppt/charts/chart1.xml".into(),
            chart: kind.map(|kind| Chart {
                kind,
                ..Chart::default()
            }),
        });
        s
    }

    /// 読めたグラフ（面を除く）だけ残して部品名を外し、他のグラフはグループの中も含めて省いて数える。
    #[test]
    fn prepare_keeps_only_writable_charts() {
        let mut group = template();
        group.kind = ShapeKind::Group {
            child_rect: Rect::default(),
            children: vec![chart(Some(ChartKind::Unsupported("x".into())))],
        };
        let shapes = vec![
            chart(Some(ChartKind::Line)),
            chart(Some(ChartKind::Area)),
            chart(None),
            group,
        ];
        let mut omitted = 0;
        let out = prepare(shapes, &mut HashMap::new(), &mut omitted);
        assert_eq!(omitted, 3);
        assert_eq!(out.len(), 2);
        assert!(
            matches!(&out[0].kind, ShapeKind::Chart(c) if c.part.is_empty()
            && c.chart.as_ref().is_some_and(|c| c.kind == ChartKind::Line))
        );
        assert!(matches!(&out[1].kind, ShapeKind::Group { children, .. } if children.is_empty()));
    }

    /// 画像は `/ppt/media/imageN.ext` に付け替え、元の部品名が同じなら同じ部品にする。塗りの画像も同じ。
    #[test]
    fn images_are_renamed_once_per_part() {
        let png: Arc<[u8]> = Arc::from(&b"\x89PNG\r\n\x1a\n.."[..]);
        let img = |part: &str| Image {
            part: part.into(),
            data: png.clone(),
        };
        let mut images = HashMap::new();
        let (mut a, mut b) = (img("/ppt/media/a.gif"), img("/ppt/media/a.gif"));
        rename(&mut a, &mut images);
        rename(&mut b, &mut images);
        let mut fill = Fill::Image(img("/x/b.bin"));
        media(&mut fill, &mut images);
        assert_eq!(a.part, "/ppt/media/image1.png");
        assert_eq!(b.part, "/ppt/media/image1.png");
        assert!(matches!(&fill, Fill::Image(i) if i.part == "/ppt/media/image2.png"));
        assert_eq!(images.len(), 2);
        assert_eq!(images["/x/b.bin"].0, "/ppt/media/image2.png");
    }

    /// 骨組みの目次: 画像の拡張子の Default を足し、rels・xml は重ねない。
    #[test]
    fn skeleton_declares_image_extensions() {
        let data: Arc<[u8]> = Arc::from(&b"x"[..]);
        let images = HashMap::from([
            (
                "a".to_owned(),
                ("/ppt/media/image1.png".to_owned(), data.clone()),
            ),
            ("b".to_owned(), ("/ppt/media/image2.xml".to_owned(), data)),
        ]);
        let zip = skeleton((Emu(100), Emu(200)), &images).unwrap(); // allow-compliance
        let mut archive = zip::ZipArchive::new(Cursor::new(zip)).unwrap(); // allow-compliance
        let mut ct = String::new();
        archive
            .by_name("[Content_Types].xml")
            .unwrap() // allow-compliance
            .read_to_string(&mut ct)
            .unwrap(); // allow-compliance
        assert!(ct.contains(r#"<Default Extension="png" ContentType="image/png"/>"#));
        assert_eq!(ct.matches(r#"Extension="xml""#).count(), 1);
        assert_eq!(ct.matches(r#"Extension="rels""#).count(), 1);
    }
}

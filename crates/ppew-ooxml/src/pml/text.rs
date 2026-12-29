//! テキスト（`txBody`）の解決。段落・ランの書式は、近い方から次の順で探す:
//! ラン/段落自身 → 図形の `lstStyle` → `p:style` の `fontRef` → レイアウト・マスターの図形の `lstStyle`
//! → マスターの `txStyles`（`titleStyle` など）→ プレゼンテーションの `defaultTextStyle`。

use ppew_core::model::{
    Align, AutoFit, Bullet, Color, Emu, Paragraph, Run, RunProps, TextBody, VerticalAnchor,
};

use super::color::ColorCtx;
use crate::xml::Element;

/// 書式を探す層。`own` は図形自身の `lstStyle`、`inherited` はそれより遠い層（近い順）。
pub(super) struct TextLayers<'a> {
    /// 図形がある部品の関係（ハイパーリンクの URL を引く）。
    pub rels: &'a super::Rels,
    pub own: Option<&'a Element>,
    /// `p:style/a:fontRef` から作った `a:defRPr`。
    pub font_ref: Option<Element>,
    pub inherited: Vec<&'a Element>,
}

/// `p:style/a:fontRef` を `a:defRPr` の形にする（色と major/minor のフォント）。
pub(super) fn font_ref_props(font_ref: &Element) -> Element {
    let face = match font_ref.attr("idx") {
        Some("major") => "+mj",
        Some("minor") => "+mn",
        _ => "",
    };
    let mut children = Vec::new();
    if let Some(color) = font_ref.children.first() {
        children.push(Element {
            name: "a:solidFill".into(),
            children: vec![color.clone()],
            ..Element::default()
        });
    }
    if !face.is_empty() {
        for (n, s) in [("a:latin", "-lt"), ("a:ea", "-ea")] {
            children.push(Element {
                name: n.into(),
                attrs: vec![("typeface".into(), format!("{face}{s}"))],
                ..Element::default()
            });
        }
    }
    Element {
        name: "a:defRPr".into(),
        children,
        ..Element::default()
    }
}

thread_local! {
    /// 縦書きの指定がある文字を読んだ（横書きで出るので知らせる。読み込みがスライドごとに見る）。
    pub(super) static VERTICAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn note_vertical(vert: Option<&str>) {
    if vert.is_some_and(|v| v != "horz") {
        VERTICAL.set(true);
    }
}

/// `body_prs` は `a:bodyPr` を近い順に（図形自身 → レイアウト → マスター）。
pub(super) fn text_body(
    tx: &Element,
    body_prs: &[&Element],
    layers: &TextLayers<'_>,
    cc: &ColorCtx<'_>,
    fonts: &mut Vec<String>,
) -> TextBody {
    let attr = |n: &str| body_prs.iter().find_map(|b| b.attr(n));
    note_vertical(attr("vert"));
    let inset = |n: &str, d: i64| Emu(attr(n).and_then(|v| v.parse().ok()).unwrap_or(d));
    let anchor = match attr("anchor") {
        Some("ctr") => VerticalAnchor::Middle,
        Some("b") => VerticalAnchor::Bottom,
        _ => VerticalAnchor::Top,
    };
    let autofit = body_prs
        .iter()
        .find_map(|b| {
            b.children.iter().find_map(|c| match c.name.as_str() {
                "a:normAutofit" => {
                    let f = |n: &str, d: i64| c.attr_i64(n).unwrap_or(d) as f32 / 100_000.0;
                    Some(AutoFit::Shrink {
                        font_scale: f("fontScale", 100_000),
                        line_spacing_reduction: f("lnSpcReduction", 0),
                    })
                }
                "a:spAutoFit" => Some(AutoFit::ResizeShape),
                "a:noAutofit" => Some(AutoFit::None),
                _ => None,
            })
        })
        .unwrap_or_default();
    TextBody {
        insets: [
            inset("lIns", 91_440),
            inset("tIns", 45_720),
            inset("rIns", 91_440),
            inset("bIns", 45_720),
        ],
        anchor,
        wrap: attr("wrap") != Some("none"),
        autofit,
        paragraphs: tx
            .children_named("a:p")
            .map(|p| paragraph(p, layers, cc, fonts))
            .collect(),
    }
}

fn paragraph(
    p: &Element,
    layers: &TextLayers<'_>,
    cc: &ColorCtx<'_>,
    fonts: &mut Vec<String>,
) -> Paragraph {
    let own = p.child("a:pPr");
    let level = own.and_then(|e| e.attr_i64("lvl")).unwrap_or(0).clamp(0, 8) as u8;
    let name = format!("a:lvl{}pPr", level + 1);
    let own_lvl = layers.own.and_then(|l| l.child(&name));
    let inherited: Vec<&Element> = layers
        .inherited
        .iter()
        .filter_map(|l| l.child(&name))
        .collect();
    let pprs: Vec<&Element> = own
        .into_iter()
        .chain(own_lvl)
        .chain(inherited.iter().copied())
        .collect();
    let defaults: Vec<&Element> = own
        .into_iter()
        .chain(own_lvl)
        .filter_map(|e| e.child("a:defRPr"))
        .chain(layers.font_ref.as_ref())
        .chain(inherited.iter().filter_map(|e| e.child("a:defRPr")))
        .collect();

    let resolve = |rpr: Option<&Element>, fonts: &mut Vec<String>| {
        let chain: Vec<&Element> = rpr.into_iter().chain(defaults.iter().copied()).collect();
        run_props(&chain, cc, fonts)
    };
    let mut runs = Vec::new();
    for c in &p.children {
        let text = match c.name.as_str() {
            "a:r" | "a:fld" => c.child("a:t").map(|t| t.text.clone()).unwrap_or_default(),
            "a:br" => "\n".to_owned(),
            _ => continue,
        };
        let mut props = resolve(c.child("a:rPr"), fonts);
        props.hyperlink = c
            .path(&["a:rPr", "a:hlinkClick"])
            .and_then(|l| layers.rels.hyperlink(l));
        if c.name == "a:fld" && c.attr("type") == Some("slidenum") {
            props.slide_number = Some(text.clone());
        }
        runs.push(Run { text, props });
    }
    let end_props = resolve(p.child("a:endParaRPr"), fonts);

    let attr = |n: &str| pprs.iter().find_map(|e| e.attr(n));
    let emu = |n: &str| Emu(attr(n).and_then(|v| v.parse().ok()).unwrap_or(0));
    let size = runs.first().map_or(end_props.size, |r| r.props.size);
    let spacing = |n: &str| {
        let el = pprs.iter().find_map(|e| e.child(n))?;
        if let Some(pts) = el.child("a:spcPts").and_then(|e| e.attr_i64("val")) {
            Some(Spacing::Points(pts))
        } else {
            el.child("a:spcPct")
                .and_then(|e| e.attr_i64("val"))
                .map(Spacing::Percent)
        }
    };
    let to_emu = |s: Option<Spacing>| match s {
        // 1/100 ポイント → EMU（1 ポイント = 12700 EMU）
        Some(Spacing::Points(v)) => Emu(v.saturating_mul(127)),
        Some(Spacing::Percent(v)) => {
            Emu(i64::from(size).saturating_mul(127).saturating_mul(v) / 100_000)
        }
        None => Emu(0),
    };
    let line_spacing = match spacing("a:lnSpc") {
        Some(Spacing::Percent(v)) => v as f32 / 100_000.0,
        // shortcut: 固定の行間は「文字の大きさの 1.2 倍 = 1.0」として倍率に直す。model に固定値の欄が要る
        Some(Spacing::Points(v)) if size > 0 => v as f32 / (size as f32 * 1.2),
        _ => 1.0,
    };
    let bullet = pprs.iter().find_map(|e| {
        e.children.iter().find_map(|c| match c.name.as_str() {
            "a:buNone" => Some(None),
            "a:buChar" => Some(c.attr("char").map(|s| Bullet::Char(s.to_owned()))),
            "a:buAutoNum" => Some(Some(Bullet::AutoNumber {
                scheme: c.attr("type").unwrap_or("arabicPeriod").to_owned(),
                start_at: c
                    .attr_i64("startAt")
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(1),
            })),
            _ => None,
        })
    });
    Paragraph {
        align: match attr("algn") {
            Some("ctr") => Align::Center,
            Some("r") => Align::Right,
            Some("just") | Some("dist") | Some("justLow") | Some("thaiDist") => Align::Justify,
            _ => Align::Left,
        },
        level,
        indent: emu("indent"),
        margin_left: emu("marL"),
        line_spacing,
        line_spacing_points: None,
        space_before: to_emu(spacing("a:spcBef")),
        space_after: to_emu(spacing("a:spcAft")),
        bullet: bullet.flatten(),
        runs,
        end_props,
    }
}

enum Spacing {
    Points(i64),
    Percent(i64),
}

fn run_props(chain: &[&Element], cc: &ColorCtx<'_>, fonts: &mut Vec<String>) -> RunProps {
    let attr = |n: &str| chain.iter().find_map(|e| e.attr(n));
    let flag = |n: &str| attr(n).is_some_and(|v| matches!(v, "1" | "true"));
    let face = |n: &str| {
        chain
            .iter()
            .find_map(|e| e.child(n).and_then(|f| f.attr("typeface")))
            .map(|t| cc.theme.resolve_font(t))
            .unwrap_or_default()
    };
    let color = chain
        .iter()
        .find_map(|e| e.child("a:solidFill"))
        .and_then(|f| cc.color_in(f, None))
        .unwrap_or(Color::BLACK);
    let props = RunProps {
        latin_font: face("a:latin"),
        east_asian_font: face("a:ea"),
        size: attr("sz")
            .and_then(|v| v.parse().ok())
            .unwrap_or(RunProps::default().size),
        bold: flag("b"),
        italic: flag("i"),
        underline: attr("u").is_some_and(|u| u != "none"),
        strike: attr("strike").is_some_and(|v| v != "noStrike"),
        baseline: attr("baseline")
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(0)
            .clamp(-100_000, 100_000),
        color,
        hyperlink: None,
        slide_number: None,
    };
    for f in [&props.latin_font, &props.east_asian_font] {
        if !f.is_empty() && !fonts.contains(f) {
            fonts.push(f.clone());
        }
    }
    props
}

#[cfg(test)]
mod tests {
    use super::super::Rels;
    use super::super::color::Theme;
    use super::*;

    /// `<w>` で包んで名前空間を付け、最初の子を返す。
    fn x(inner: &str) -> Element {
        let doc = format!(
            r#"<w xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">{inner}</w>"#
        );
        let w = crate::xml::parse(doc.as_bytes()).unwrap(); // allow-compliance
        w.children.into_iter().next().unwrap() // allow-compliance
    }

    fn body(tx: &str, body_prs: &[&str], fonts: &mut Vec<String>) -> TextBody {
        let theme = Theme {
            rels: Default::default(),
            root: Element::default(),
        };
        let cc = ColorCtx {
            theme: &theme,
            clr_map: None,
        };
        let rels = Rels::default();
        let layers = TextLayers {
            rels: &rels,
            own: None,
            font_ref: None,
            inherited: Vec::new(),
        };
        let prs: Vec<Element> = body_prs.iter().map(|b| x(b)).collect();
        let prs: Vec<&Element> = prs.iter().collect();
        text_body(&x(tx), &prs, &layers, &cc, fonts)
    }

    #[test]
    fn font_ref_to_def_rpr() {
        let r = font_ref_props(&x(
            r#"<a:fontRef idx="major"><a:schemeClr val="tx1"/></a:fontRef>"#,
        ));
        assert_eq!(r.name, "a:defRPr");
        let names: Vec<&str> = r.children.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["a:solidFill", "a:latin", "a:ea"]);
        assert_eq!(r.children[0].children[0].name, "a:schemeClr");
        assert_eq!(r.children[1].attr("typeface"), Some("+mj-lt"));
        assert_eq!(r.children[2].attr("typeface"), Some("+mj-ea"));
        let r = font_ref_props(&x(r#"<a:fontRef idx="minor"/>"#));
        assert_eq!(r.children[0].attr("typeface"), Some("+mn-lt"));
        assert_eq!(r.children[1].attr("typeface"), Some("+mn-ea"));
        let r = font_ref_props(&x(r#"<a:fontRef idx="none"/>"#));
        assert!(r.children.is_empty());
    }

    #[test]
    fn body_anchor_and_autofit() {
        let tx = "<a:txBody/>";
        let b = body(
            tx,
            &[
                r#"<a:bodyPr anchor="b"><a:normAutofit fontScale="62500" lnSpcReduction="20000"/></a:bodyPr>"#,
            ],
            &mut Vec::new(),
        );
        assert_eq!(b.anchor, VerticalAnchor::Bottom);
        assert_eq!(
            b.autofit,
            AutoFit::Shrink {
                font_scale: 0.625,
                line_spacing_reduction: 0.2,
            }
        );
        // 近い層の noAutofit が遠い層の spAutoFit より勝つ
        let b = body(
            tx,
            &[
                "<a:bodyPr><a:noAutofit/></a:bodyPr>",
                "<a:bodyPr><a:spAutoFit/></a:bodyPr>",
            ],
            &mut Vec::new(),
        );
        assert_eq!(b.autofit, AutoFit::None);
        let b = body(
            tx,
            &["<a:bodyPr><a:spAutoFit/></a:bodyPr>"],
            &mut Vec::new(),
        );
        assert_eq!(b.autofit, AutoFit::ResizeShape);
    }

    #[test]
    fn paragraph_props() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-4 * b, "{a} != {b}");
        let mut fonts = Vec::new();
        let b = body(
            r#"<a:txBody>
            <a:p><a:pPr algn="r"><a:lnSpc><a:spcPct val="150000"/></a:lnSpc><a:buAutoNum type="romanUcPeriod" startAt="3"/></a:pPr>
              <a:r><a:rPr sz="2000"><a:latin typeface="Arial"/></a:rPr><a:t>A</a:t></a:r><a:br/>
              <a:r><a:rPr><a:latin typeface="Arial"/></a:rPr><a:t>B</a:t></a:r></a:p>
            <a:p><a:pPr algn="just"><a:lnSpc><a:spcPts val="3600"/></a:lnSpc></a:pPr><a:r><a:rPr sz="2000"/><a:t>C</a:t></a:r></a:p>
            <a:p><a:pPr algn="dist"><a:lnSpc><a:spcPts val="3600"/></a:lnSpc></a:pPr><a:r><a:rPr sz="0"/><a:t>D</a:t></a:r></a:p>
            <a:p><a:pPr><a:lnSpc><a:spcPts val="3600"/></a:lnSpc></a:pPr><a:r><a:rPr sz="1"/><a:t>E</a:t></a:r></a:p>
            </a:txBody>"#,
            &[],
            &mut fonts,
        );
        let p = &b.paragraphs;
        assert_eq!(p[0].align, Align::Right);
        near(p[0].line_spacing, 1.5);
        assert_eq!(
            p[0].bullet,
            Some(Bullet::AutoNumber {
                scheme: "romanUcPeriod".into(),
                start_at: 3,
            })
        );
        let texts: Vec<&str> = p[0].runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["A", "\n", "B"]);
        // 空の名前も重複も足さない
        assert_eq!(fonts, ["Arial"]);
        assert_eq!(p[1].align, Align::Justify);
        // 固定 36pt ÷（20pt × 1.2）
        near(p[1].line_spacing, 1.5);
        assert_eq!(p[2].align, Align::Justify);
        // 大きさ 0 ちょうどは倍率にしない
        assert_eq!(p[2].line_spacing, 1.0);
        // 大きさ 1（0 を1つ超え）は 3600 ÷ 1.2
        near(p[3].line_spacing, 3000.0);
    }
}

//! テーマ・色・塗り・線の解決（DrawingML）。

use ppew_core::model::{Color, Dash, Emu, Fill, Image, Line, Shadow};

use crate::xml::Element;

/// テーマ部品（`a:theme`）。
pub(super) struct Theme {
    pub root: Element,
    /// テーマ部品の関係。テーマの様式の画像（`a:blip r:embed`）はここで引く。
    pub rels: super::Rels,
}

impl Theme {
    fn elements(&self) -> Option<&Element> {
        self.root.child("a:themeElements")
    }

    pub(super) fn scheme_color(&self, name: &str) -> Option<Color> {
        let el = self.elements()?.path(&["a:clrScheme", name])?;
        el.children.iter().find_map(|c| base_color(c, None))
    }

    /// テーマフォント。`ea` の名前が空なら日本語用（`script="Jpan"`）を使う。
    pub fn font(&self, major: bool, east_asian: bool) -> String {
        let kind = if major { "a:majorFont" } else { "a:minorFont" };
        let Some(f) = self
            .elements()
            .and_then(|e| e.path(&["a:fontScheme", kind]))
        else {
            return String::new();
        };
        let get = |n: &str| f.child(n).and_then(|e| e.attr("typeface")).unwrap_or("");
        if !east_asian {
            return get("a:latin").to_owned();
        }
        let ea = get("a:ea");
        if !ea.is_empty() {
            return ea.to_owned();
        }
        f.children_named("a:font")
            .find(|e| e.attr("script") == Some("Jpan"))
            .and_then(|e| e.attr("typeface"))
            .unwrap_or("")
            .to_owned()
    }

    /// `fmtScheme` の一覧（`a:fillStyleLst` など）の `idx` 番目（1 始まり）。
    pub fn format_style(&self, list: &str, idx: i64) -> Option<&Element> {
        let list = self.elements()?.path(&["a:fmtScheme", list])?;
        list.children
            .get(usize::try_from(idx.checked_sub(1)?).ok()?)
    }

    /// `+mj-lt` などのテーマフォント参照を名前にする。それ以外はそのまま。
    pub fn resolve_font(&self, typeface: &str) -> String {
        match typeface {
            "+mj-lt" => self.font(true, false),
            "+mn-lt" => self.font(false, false),
            "+mj-ea" => self.font(true, true),
            "+mn-ea" => self.font(false, true),
            "+mj-cs" | "+mn-cs" => String::new(),
            other => other.to_owned(),
        }
    }
}

/// 色を解決するための文脈（テーマとマスターの色の対応 `p:clrMap`）。
#[derive(Clone, Copy)]
pub(super) struct ColorCtx<'a> {
    pub theme: &'a Theme,
    pub clr_map: Option<&'a Element>,
}

impl ColorCtx<'_> {
    /// 色の要素（`a:srgbClr`・`a:schemeClr` など）を解決する。`ph` は `phClr` の色。
    pub fn color(&self, el: &Element, ph: Option<Color>) -> Option<Color> {
        let base = if el.name == "a:schemeClr" {
            let val = el.attr("val")?;
            match val {
                "phClr" => ph?,
                "bg1" | "tx1" | "bg2" | "tx2" => {
                    let mapped = self.clr_map.and_then(|m| m.attr(val)).unwrap_or(match val {
                        "bg1" => "lt1",
                        "tx1" => "dk1",
                        "bg2" => "lt2",
                        _ => "dk2",
                    });
                    self.theme.scheme_color(&format!("a:{mapped}"))?
                }
                other => self.theme.scheme_color(&format!("a:{other}"))?,
            }
        } else {
            base_color(el, ph)?
        };
        Some(apply_mods(base, el))
    }

    /// 子のうち最初の色の要素を解決する。
    pub fn color_in(&self, container: &Element, ph: Option<Color>) -> Option<Color> {
        container
            .children
            .iter()
            .find(|c| is_color(&c.name))
            .and_then(|c| self.color(c, ph))
    }

    /// `container`（`p:spPr` など）の塗り。外側の `None` は指定なし、`Some(None)` は塗りなし。
    pub fn fill(
        &self,
        container: &Element,
        ph: Option<Color>,
        image: &dyn Fn(&str) -> Option<Image>,
    ) -> Option<Option<Fill>> {
        container
            .children
            .iter()
            .find_map(|c| self.fill_element(c, ph, image))
    }

    /// 塗りの要素1つ（`a:solidFill` など）。塗りの要素でなければ `None`。
    pub fn fill_element(
        &self,
        el: &Element,
        ph: Option<Color>,
        image: &dyn Fn(&str) -> Option<Image>,
    ) -> Option<Option<Fill>> {
        match el.name.as_str() {
            "a:noFill" => Some(None),
            "a:solidFill" => Some(self.color_in(el, ph).map(Fill::Solid)),
            "a:gradFill" => {
                let stops: Vec<(u32, Color)> = el
                    .child("a:gsLst")
                    .map(|l| {
                        l.children_named("a:gs")
                            .filter_map(|gs| {
                                let pos = u32::try_from(gs.attr_i64("pos")?).ok()?;
                                Some((pos, self.color_in(gs, ph)?))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let angle = el
                    .child("a:lin")
                    .and_then(|l| l.attr_i64("ang"))
                    .and_then(|a| i32::try_from(a).ok())
                    .unwrap_or(0);
                Some((!stops.is_empty()).then_some(Fill::LinearGradient { stops, angle }))
            }
            "a:blipFill" => Some(
                el.child("a:blip")
                    .and_then(|b| b.attr("r:embed"))
                    .and_then(image)
                    .map(Fill::Image),
            ),
            // 模様は前景色で近似する（shortcut: 模様そのものは描かない。M2-T01 で必要なら足す）
            "a:pattFill" => Some(
                el.child("a:fgClr")
                    .and_then(|c| self.color_in(c, ph))
                    .map(Fill::Solid),
            ),
            _ => None,
        }
    }

    /// `container`（`p:spPr` や `a:effectStyle`）の外側の影。外側の `None` は指定なし、`Some(None)` は影なし。
    pub fn shadow(&self, container: &Element, ph: Option<Color>) -> Option<Option<Shadow>> {
        let lst = container.child("a:effectLst")?;
        Some(lst.child("a:outerShdw").and_then(|s| {
            let dist = s.attr_i64("dist").unwrap_or(0) as f64;
            let dir = (s.attr_i64("dir").unwrap_or(0) as f64 / 60_000.0).to_radians();
            Some(Shadow {
                color: self.color_in(s, ph)?,
                offset_x: Emu((dist * dir.cos()).round() as i64),
                offset_y: Emu((dist * dir.sin()).round() as i64),
                blur: Emu(s.attr_i64("blurRad").unwrap_or(0).max(0)),
            })
        }))
    }

    /// 線（`a:ln`）。外側の `None` は指定なし、`Some(None)` は線なし。
    pub fn line(&self, ln: &Element, ph: Option<Color>) -> Option<Option<Line>> {
        let width = ln.attr_i64("w").map(Emu);
        let fill = ln.children.iter().find_map(|c| match c.name.as_str() {
            "a:noFill" => Some(None),
            "a:solidFill" => Some(self.color_in(c, ph)),
            "a:gradFill" => Some(
                c.path(&["a:gsLst", "a:gs"])
                    .and_then(|gs| self.color_in(gs, ph)),
            ),
            _ => None,
        });
        match fill {
            Some(None) => Some(None),
            Some(Some(color)) => Some(Some(Line {
                dash: dash_of(ln).unwrap_or_default(),
                color,
                width: width.unwrap_or(Emu(12_700)),
            })),
            None => None,
        }
    }
}

/// `a:ln` の線種。指定が無ければ `None`。`custDash` は破線として扱う（元の XML は残る）。
pub fn dash_of(ln: &Element) -> Option<Dash> {
    if ln.child("a:custDash").is_some() {
        return Some(Dash::Dash);
    }
    Some(match ln.child("a:prstDash")?.attr("val")? {
        "dot" | "sysDot" => Dash::Dot,
        "dash" | "sysDash" => Dash::Dash,
        "lgDash" => Dash::LongDash,
        "dashDot" | "sysDashDot" | "lgDashDot" | "lgDashDotDot" | "sysDashDotDot" => Dash::DashDot,
        _ => Dash::Solid,
    })
}

fn is_color(name: &str) -> bool {
    matches!(
        name,
        "a:srgbClr" | "a:schemeClr" | "a:sysClr" | "a:scrgbClr" | "a:prstClr" | "a:hslClr"
    )
}

fn base_color(el: &Element, ph: Option<Color>) -> Option<Color> {
    match el.name.as_str() {
        "a:srgbClr" => hex(el.attr("val")?),
        "a:sysClr" => hex(el.attr("lastClr").unwrap_or(match el.attr("val") {
            Some("window") => "FFFFFF",
            _ => "000000",
        })),
        "a:scrgbClr" => {
            // shortcut: 線形の値をそのまま sRGB として扱う（ガンマ補正なし）。色ずれが目立てば直す
            let c = |n: &str| (el.attr_i64(n).unwrap_or(0).clamp(0, 100_000) * 255 / 100_000) as u8;
            Some(Color::rgb(c("r"), c("g"), c("b")))
        }
        "a:hslClr" => {
            // 色相は 1/60000 度。from_hsl は 0〜6（60 度ずつ）で受ける
            let h = el.attr_i64("hue").unwrap_or(0) as f32 / 3_600_000.0;
            let s = el.attr_i64("sat").unwrap_or(0) as f32 / 100_000.0;
            let l = el.attr_i64("lum").unwrap_or(0) as f32 / 100_000.0;
            Some(from_hsl(h, s, l, 255))
        }
        "a:prstClr" => match el.attr("val")? {
            "black" => hex("000000"),
            "white" => hex("FFFFFF"),
            "red" => hex("FF0000"),
            "green" => hex("008000"),
            "blue" => hex("0000FF"),
            "yellow" => hex("FFFF00"),
            "gray" => hex("808080"),
            _ => None,
        },
        "a:schemeClr" if el.attr("val") == Some("phClr") => ph,
        _ => None,
    }
}

fn hex(s: &str) -> Option<Color> {
    let v = u32::from_str_radix(s.get(..6)?, 16).ok()?;
    Some(Color::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// 色の変更（`a:lumMod`・`a:tint` など）を順に当てる。
fn apply_mods(mut c: Color, el: &Element) -> Color {
    for m in &el.children {
        let Some(v) = m.attr_i64("val") else { continue };
        let f = v as f32 / 100_000.0;
        match m.name.as_str() {
            "a:alpha" => c.a = (f.clamp(0.0, 1.0) * 255.0).round() as u8,
            "a:tint" => {
                let t = |x: u8| {
                    (x as f32 + (255.0 - x as f32) * (1.0 - f.clamp(0.0, 1.0))).round() as u8
                };
                c = Color {
                    r: t(c.r),
                    g: t(c.g),
                    b: t(c.b),
                    a: c.a,
                };
            }
            "a:shade" => {
                let s = |x: u8| (x as f32 * f.clamp(0.0, 1.0)).round() as u8;
                c = Color {
                    r: s(c.r),
                    g: s(c.g),
                    b: s(c.b),
                    a: c.a,
                };
            }
            "a:lumMod" | "a:lumOff" | "a:satMod" => {
                let (h, s, l) = to_hsl(c);
                let (s, l) = match m.name.as_str() {
                    "a:lumMod" => (s, l * f),
                    "a:lumOff" => (s, l + f),
                    _ => (s * f, l),
                };
                c = from_hsl(h, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0), c.a);
            }
            _ => {}
        }
    }
    c
}

/// 色相（0〜6）・彩度・明度（0〜1）。
fn to_hsl(c: Color) -> (f32, f32, f32) {
    let (r, g, b) = (c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h, s, l)
}

fn from_hsl(h: f32, s: f32, l: f32, a: u8) -> Color {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match h.rem_euclid(6.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let u = |v: f32| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    Color {
        r: u(r),
        g: u(g),
        b: u(b),
        a,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsl_roundtrip_and_mods() {
        let c = Color::rgb(0x4F, 0x81, 0xBD);
        let (h, s, l) = to_hsl(c);
        assert_eq!(from_hsl(h, s, l, 255), c);
        let el = crate::xml::parse(
            br#"<a:srgbClr xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" val="FFFFFF"><a:lumMod val="50000"/></a:srgbClr>"#,
        )
        .unwrap(); // allow-compliance
        assert_eq!(apply_mods(Color::WHITE, &el), Color::rgb(128, 128, 128));
    }

    /// `<w>` で包んで名前空間を付け、最初の子を返す。
    fn x(inner: &str) -> Element {
        let doc = format!(
            r#"<w xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">{inner}</w>"#
        );
        let w = crate::xml::parse(doc.as_bytes()).unwrap(); // allow-compliance
        w.children.into_iter().next().unwrap() // allow-compliance
    }

    fn theme() -> Theme {
        Theme {
            rels: Default::default(),
            root: x(r#"<a:theme><a:themeElements><a:clrScheme>
                <a:dk1><a:srgbClr val="010101"/></a:dk1>
                <a:lt1><a:srgbClr val="020202"/></a:lt1>
                <a:dk2><a:srgbClr val="030303"/></a:dk2>
                <a:lt2><a:srgbClr val="040404"/></a:lt2>
                </a:clrScheme></a:themeElements></a:theme>"#),
        }
    }

    fn base(s: &str) -> Option<Color> {
        base_color(&x(s), Some(Color::rgb(9, 9, 9)))
    }

    #[test]
    fn scheme_colors_default_map() {
        let t = theme();
        let cc = ColorCtx {
            theme: &t,
            clr_map: None,
        };
        let get = |v: &str| cc.color(&x(&format!(r#"<a:schemeClr val="{v}"/>"#)), None);
        assert_eq!(get("bg1"), Some(Color::rgb(2, 2, 2)));
        assert_eq!(get("tx1"), Some(Color::rgb(1, 1, 1)));
        assert_eq!(get("bg2"), Some(Color::rgb(4, 4, 4)));
        assert_eq!(get("tx2"), Some(Color::rgb(3, 3, 3)));
    }

    #[test]
    fn fills_and_lines() {
        let t = theme();
        let cc = ColorCtx {
            theme: &t,
            clr_map: None,
        };
        let img = Image {
            part: "/ppt/media/image1.png".into(),
            data: vec![1u8, 2].into(),
        };
        let image = |id: &str| (id == "rId1").then(|| img.clone());
        let fill = |s: &str| cc.fill_element(&x(s), None, &image);
        assert_eq!(fill("<a:noFill/>"), Some(None));
        assert_eq!(
            fill(r#"<a:blipFill><a:blip r:embed="rId1"/></a:blipFill>"#),
            Some(Some(Fill::Image(img.clone())))
        );
        assert_eq!(
            fill(r#"<a:pattFill><a:fgClr><a:srgbClr val="112233"/></a:fgClr></a:pattFill>"#),
            Some(Some(Fill::Solid(Color::rgb(0x11, 0x22, 0x33))))
        );
        // 色でない子は飛ばして、最初の色の要素を使う
        assert_eq!(
            fill(r#"<a:solidFill><a:extLst/><a:srgbClr val="445566"/></a:solidFill>"#),
            Some(Some(Fill::Solid(Color::rgb(0x44, 0x55, 0x66))))
        );
        let ln = x(
            r#"<a:ln w="25400"><a:gradFill><a:gsLst><a:gs pos="0"><a:srgbClr val="778899"/></a:gs></a:gsLst></a:gradFill></a:ln>"#,
        );
        assert_eq!(
            cc.line(&ln, None),
            Some(Some(Line {
                dash: Default::default(),
                color: Color::rgb(0x77, 0x88, 0x99),
                width: Emu(25_400),
            }))
        );
    }

    #[test]
    fn base_colors() {
        assert_eq!(base(r#"<a:sysClr val="window"/>"#), Some(Color::WHITE));
        assert_eq!(base(r#"<a:sysClr val="windowText"/>"#), Some(Color::BLACK));
        // 100000 ちょうど → 255、半分 → 127（切り捨て）、上限を1つ超えても 255
        assert_eq!(
            base(r#"<a:scrgbClr r="100000" g="50000" b="100001"/>"#),
            Some(Color::rgb(255, 127, 255))
        );
        // 色相 240 度・彩度 50%・明度 50% → くすんだ青
        assert_eq!(
            base(r#"<a:hslClr hue="14400000" sat="50000" lum="50000"/>"#),
            Some(Color::rgb(64, 64, 191))
        );
        for (name, c) in [
            ("black", Color::rgb(0, 0, 0)),
            ("white", Color::rgb(255, 255, 255)),
            ("red", Color::rgb(255, 0, 0)),
            ("green", Color::rgb(0, 128, 0)),
            ("blue", Color::rgb(0, 0, 255)),
            ("yellow", Color::rgb(255, 255, 0)),
            ("gray", Color::rgb(128, 128, 128)),
        ] {
            assert_eq!(
                base(&format!(r#"<a:prstClr val="{name}"/>"#)),
                Some(c),
                "{name}"
            );
        }
        assert_eq!(
            base(r#"<a:schemeClr val="phClr"/>"#),
            Some(Color::rgb(9, 9, 9))
        );
        assert_eq!(base(r#"<a:schemeClr val="accent1"/>"#), None);
    }

    #[test]
    fn color_mods_values() {
        let m = |c: Color, s: &str| apply_mods(c, &x(&format!("<a:srgbClr>{s}</a:srgbClr>")));
        let grey = Color::rgb(100, 100, 100);
        assert_eq!(
            m(grey, r#"<a:tint val="50000"/>"#),
            Color::rgb(178, 178, 178)
        );
        assert_eq!(
            m(Color::rgb(200, 100, 0), r#"<a:shade val="50000"/>"#),
            Color::rgb(100, 50, 0)
        );
        assert_eq!(
            m(Color::BLACK, r#"<a:lumOff val="50000"/>"#),
            Color::rgb(128, 128, 128)
        );
        assert_eq!(
            m(Color::rgb(255, 0, 0), r#"<a:satMod val="50000"/>"#),
            Color::rgb(191, 64, 64)
        );
    }

    #[test]
    fn hsl_values() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} != {b}");
        // 赤が最大で緑 < 青（rem_euclid で 6 に回る）
        let (h, s, l) = to_hsl(Color::rgb(204, 51, 102));
        near(h, 5.0 + 2.0 / 3.0);
        near(s, 0.6);
        near(l, 0.5);
        // 緑が最大
        let (h, _, _) = to_hsl(Color::rgb(51, 204, 102));
        near(h, 2.0 + 1.0 / 3.0);
        for (h, c) in [
            (0.5, Color::rgb(255, 128, 0)),
            (1.5, Color::rgb(128, 255, 0)),
            (2.5, Color::rgb(0, 255, 128)),
            (3.5, Color::rgb(0, 128, 255)),
            (4.5, Color::rgb(128, 0, 255)),
            (5.5, Color::rgb(255, 0, 128)),
        ] {
            assert_eq!(from_hsl(h, 1.0, 0.5, 255), c, "{h}");
        }
    }
}

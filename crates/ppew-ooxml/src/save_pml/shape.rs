//! 図形・文字・表の XML（M4-T01）。元の要素を写し、資料モデルの値が元と違う所だけを書き換える。
//! 元の無いもの（新しく足した図形・行・列・段落）は資料モデルから書く。

use std::collections::HashSet;

use ppew_core::edit::cell_owner;
use ppew_core::model::{
    Align, ArrowKind, AutoFit, Bullet, Color, Dash, Emu, Fill, Geometry, Line, Paragraph, Picture,
    RunProps, Shadow, Shape, ShapeKind, Table, TableCell, TextBody, Transform, VerticalAnchor,
};
use ppew_core::package::part_key;

use super::new_chart::{REL_CHART, chart_frame};
use super::text_align::{Keep, Plan, plan};
use super::{Ctx, REL_HYPERLINK, REL_IMAGE, Rel, Writer};
use crate::SaveError;
use crate::raw::{El, Kid};

pub(super) const SP_ORDER: &[&str] = &[
    "p:nvSpPr",
    "p:nvPicPr",
    "p:nvCxnSpPr",
    "p:blipFill",
    "p:spPr",
    "p:style",
    "p:txBody",
    "p:extLst",
];
const GF_ORDER: &[&str] = &["p:nvGraphicFramePr", "p:xfrm", "a:graphic", "p:extLst"];
const GRP_ORDER: &[&str] = &["p:nvGrpSpPr", "p:grpSpPr"];
const FILLS: &[&str] = &[
    "a:noFill",
    "a:solidFill",
    "a:gradFill",
    "a:blipFill",
    "a:pattFill",
    "a:grpFill",
];
const SPPR_ORDER: &[&str] = &[
    "a:xfrm",
    "a:custGeom",
    "a:prstGeom",
    "a:noFill",
    "a:solidFill",
    "a:gradFill",
    "a:blipFill",
    "a:pattFill",
    "a:grpFill",
    "a:ln",
    "a:effectLst",
    "a:effectDag",
    "a:scene3d",
    "a:sp3d",
    "a:extLst",
];
const LN_ORDER: &[&str] = &[
    "a:noFill",
    "a:solidFill",
    "a:gradFill",
    "a:pattFill",
    "a:prstDash",
    "a:custDash",
    "a:round",
    "a:bevel",
    "a:miter",
    "a:headEnd",
    "a:tailEnd",
    "a:extLst",
];
const XFRM_ORDER: &[&str] = &["a:off", "a:ext", "a:chOff", "a:chExt"];
const BLIPFILL_ORDER: &[&str] = &["a:blip", "a:srcRect", "a:tile", "a:stretch"];
const TX_ORDER: &[&str] = &["a:bodyPr", "a:lstStyle", "a:p"];
const BODYPR_ORDER: &[&str] = &[
    "a:prstTxWarp",
    "a:noAutofit",
    "a:normAutofit",
    "a:spAutoFit",
    "a:scene3d",
    "a:sp3d",
    "a:flatTx",
    "a:extLst",
];
const AUTOFITS: &[&str] = &["a:noAutofit", "a:normAutofit", "a:spAutoFit"];
pub(super) const PPR_ORDER: &[&str] = &[
    "a:lnSpc",
    "a:spcBef",
    "a:spcAft",
    "a:buClrTx",
    "a:buClr",
    "a:buSzTx",
    "a:buSzPct",
    "a:buSzPts",
    "a:buFontTx",
    "a:buFont",
    "a:buNone",
    "a:buAutoNum",
    "a:buChar",
    "a:buBlip",
    "a:tabLst",
    "a:defRPr",
    "a:extLst",
];
const BULLETS: &[&str] = &["a:buNone", "a:buAutoNum", "a:buChar", "a:buBlip"];
const RPR_ORDER: &[&str] = &[
    "a:ln",
    "a:noFill",
    "a:solidFill",
    "a:gradFill",
    "a:blipFill",
    "a:pattFill",
    "a:grpFill",
    "a:effectLst",
    "a:effectDag",
    "a:highlight",
    "a:uLnTx",
    "a:uLn",
    "a:uFillTx",
    "a:uFill",
    "a:latin",
    "a:ea",
    "a:cs",
    "a:sym",
    "a:hlinkClick",
    "a:hlinkMouseOver",
    "a:rtl",
    "a:extLst",
];
const TC_ORDER: &[&str] = &["a:txBody", "a:tcPr", "a:extLst"];
const TCPR_ORDER: &[&str] = &[
    "a:lnL",
    "a:lnR",
    "a:lnT",
    "a:lnB",
    "a:lnTlToBr",
    "a:lnBlToTr",
    "a:cell3D",
    "a:noFill",
    "a:solidFill",
    "a:gradFill",
    "a:blipFill",
    "a:pattFill",
    "a:grpFill",
    "a:headers",
    "a:extLst",
];

/// 読み込みで書式の指定が無いときの値（`pml/text.rs`・`pml/mod.rs` と同じ）。
fn default_body() -> TextBody {
    TextBody {
        insets: [Emu(91_440), Emu(45_720), Emu(91_440), Emu(45_720)],
        anchor: VerticalAnchor::Top,
        wrap: true,
        autofit: AutoFit::None,
        paragraphs: Vec::new(),
    }
}

fn default_cell() -> TableCell {
    let line = Some(Line {
        dash: Default::default(),
        color: Color::BLACK,
        width: Emu(9_525),
    });
    TableCell {
        text: default_body(),
        fill: None,
        borders: [line.clone(), line.clone(), line.clone(), line],
        grid_span: 1,
        row_span: 1,
        merged: false,
        source: None,
    }
}

/// 図形を作る元の XML の要素（モデル→XML で、接頭辞は標準の `a:`・`p:`・`r:`）。
fn is_model_shape(e: &El) -> bool {
    match e.name.as_str() {
        "p:sp" | "p:cxnSp" | "p:pic" | "p:graphicFrame" | "p:grpSp" => true,
        "mc:AlternateContent" => e
            .child("mc:Fallback")
            .is_some_and(|f| f.els().any(is_model_shape)),
        _ => false,
    }
}

fn srgb(c: Color) -> El {
    let mut e = El::new("a:srgbClr").with("val", format!("{:02X}{:02X}{:02X}", c.r, c.g, c.b));
    if c.a != 255 {
        let alpha = (f64::from(c.a) * 100_000.0 / 255.0).round() as i64;
        e = e.child_el(El::new("a:alpha").with("val", alpha));
    }
    e
}

fn solid(c: Color) -> El {
    El::new("a:solidFill").child_el(srgb(c))
}

fn renamed(e: &El, name: &str) -> El {
    El {
        name: name.to_owned(),
        ..e.clone()
    }
}

/// そのまま写す段落へ、ほかの段落から移った要素を入れる（頭なら `a:pPr` の後、ほかは末尾の書式の前）。
fn insert_extras(p: &mut El, extras: Vec<(usize, El)>) {
    let named = |k: &Kid, n: &str| matches!(k, Kid::El(e) if e.name == n);
    let mut head = usize::from(p.kids.first().is_some_and(|k| named(k, "a:pPr")));
    for (at, e) in extras {
        let i = if at == 0 {
            head += 1;
            head - 1
        } else {
            let end = p.kids.iter().position(|k| named(k, "a:endParaRPr"));
            end.unwrap_or(p.kids.len())
        };
        p.kids.insert(i.min(p.kids.len()), Kid::El(e));
    }
}

fn run_kids(p: &El) -> Vec<&El> {
    p.els()
        .filter(|e| matches!(e.name.as_str(), "a:r" | "a:fld" | "a:br"))
        .collect()
}

fn flag(on: bool) -> Option<String> {
    on.then(|| "1".to_owned())
}

/// コネクタ（`p:cxnSp`）の接続先を書く。ほかの図形には何もしない。
fn set_connect(el: &mut El, connect: [Option<(u32, u32)>; 2]) {
    let Some(c) = el
        .child_mut("p:nvCxnSpPr")
        .and_then(|nv| nv.child_mut("p:cNvCxnSpPr"))
    else {
        return;
    };
    const ORDER: &[&str] = &["a:cxnSpLocks", "a:stCxn", "a:endCxn", "a:extLst"];
    for (name, link) in ["a:stCxn", "a:endCxn"].into_iter().zip(connect) {
        let link = link.map(|(id, idx)| El::new(name).with("id", id).with("idx", idx));
        c.put(&[name], link, ORDER);
    }
}

fn c_nv_pr(el: &mut El) -> Option<&mut El> {
    el.els_mut()
        .find(|e| e.name.starts_with("p:nv"))
        .and_then(|nv| nv.child_mut("p:cNvPr"))
}

/// `p:sp` のプレースホルダの種類と番号。
fn ph_key(sp: &El) -> Option<(Option<&str>, Option<&str>)> {
    let ph = sp.child("p:nvSpPr")?.child("p:nvPr")?.child("p:ph")?;
    Some((ph.attr("type"), ph.attr("idx")))
}

/// 図形の位置（`a:xfrm` / `p:xfrm`）を書く。
fn set_xfrm(el: &mut El, t: &Transform) {
    let x = match el.name.as_str() {
        "p:graphicFrame" => el.ensure("p:xfrm", GF_ORDER),
        "p:grpSp" => el
            .ensure("p:grpSpPr", GRP_ORDER)
            .ensure("a:xfrm", SPPR_ORDER),
        _ => el.ensure("p:spPr", SP_ORDER).ensure("a:xfrm", SPPR_ORDER),
    };
    x.set("rot", (t.rotation != 0).then(|| t.rotation.to_string()));
    x.set("flipH", flag(t.flip_h));
    x.set("flipV", flag(t.flip_v));
    let off = x.ensure("a:off", XFRM_ORDER);
    off.set("x", Some(t.rect.x.0.to_string()));
    off.set("y", Some(t.rect.y.0.to_string()));
    let ext = x.ensure("a:ext", XFRM_ORDER);
    ext.set("cx", Some(t.rect.width.0.to_string()));
    ext.set("cy", Some(t.rect.height.0.to_string()));
}

fn dash_el(d: Dash) -> El {
    let val = match d {
        Dash::Solid => "solid",
        Dash::Dot => "dot",
        Dash::Dash => "dash",
        Dash::DashDot => "dashDot",
        Dash::LongDash => "lgDash",
    };
    El::new("a:prstDash").with("val", val)
}

fn line_el(name: &str, line: Option<&Line>) -> El {
    match line {
        Some(l) => {
            let ln = El::new(name).with("w", l.width.0).child_el(solid(l.color));
            match l.dash {
                Dash::Solid => ln,
                d => ln.child_el(dash_el(d)),
            }
        }
        None => El::new(name).child_el(El::new("a:noFill")),
    }
}

fn effect_el(shadow: Option<&Shadow>) -> El {
    let Some(s) = shadow else {
        return El::new("a:effectLst");
    };
    let (x, y) = (s.offset_x.0 as f64, s.offset_y.0 as f64);
    let dist = x.hypot(y).round() as i64;
    let mut dir = (y.atan2(x).to_degrees() * 60_000.0).round() as i64;
    if dir < 0 {
        dir += 21_600_000;
    }
    El::new("a:effectLst").child_el(
        El::new("a:outerShdw")
            .with("blurRad", s.blur.0)
            .with("dist", dist)
            .with("dir", dir)
            .with("algn", "tl")
            .with("rotWithShape", 0)
            .child_el(srgb(s.color)),
    )
}

fn patch_body_pr(bp: &mut El, base: Option<&TextBody>, now: &TextBody, cell: bool) {
    let def = default_body();
    let fresh = base.is_none();
    let b = base.unwrap_or(&def);
    if !cell {
        for (i, name) in ["lIns", "tIns", "rIns", "bIns"].iter().enumerate() {
            if fresh || b.insets.get(i) != now.insets.get(i) {
                bp.set(name, now.insets.get(i).map(|v| v.0.to_string()));
            }
        }
        if fresh || b.anchor != now.anchor {
            bp.set("anchor", Some(anchor_val(now.anchor).to_owned()));
        }
    }
    if fresh || b.wrap != now.wrap {
        let v = if now.wrap { "square" } else { "none" };
        bp.set("wrap", Some(v.to_owned()));
    }
    if fresh || b.autofit != now.autofit {
        let el = match now.autofit {
            AutoFit::None => El::new("a:noAutofit"),
            AutoFit::ResizeShape => El::new("a:spAutoFit"),
            AutoFit::Shrink {
                font_scale,
                line_spacing_reduction,
            } => {
                let mut e = El::new("a:normAutofit");
                let fs = (f64::from(font_scale) * 100_000.0).round() as i64;
                let ln = (f64::from(line_spacing_reduction) * 100_000.0).round() as i64;
                if fs != 100_000 {
                    e = e.with("fontScale", fs);
                }
                if ln != 0 {
                    e = e.with("lnSpcReduction", ln);
                }
                e
            }
        };
        bp.put(AUTOFITS, Some(el), BODYPR_ORDER);
    }
}

fn anchor_val(a: VerticalAnchor) -> &'static str {
    match a {
        VerticalAnchor::Top => "t",
        VerticalAnchor::Middle => "ctr",
        VerticalAnchor::Bottom => "b",
    }
}

fn spacing_pts(name: &str, v: Emu) -> El {
    El::new(name).child_el(El::new("a:spcPts").with("val", v.0 / 127))
}

/// 段落の書式（`a:pPr`）を、元の段落 `tp`（`None` は新しい段落＝全部書く）と違う所だけ書く。
fn patch_ppr(ppr: &mut Option<El>, tp: Option<&Paragraph>, p: &Paragraph) {
    let def = Paragraph {
        // mutants: equivalent — def は fresh のときだけ使い、行間を比べる条件は fresh で常に真
        line_spacing: 1.0,
        ..Paragraph::default()
    };
    // 段落の深さが変わると継承元が変わるので、見えている書式をすべて書く
    let fresh = tp.is_none_or(|t| t.level != p.level);
    let t = tp.unwrap_or(&def);
    let mut el = ppr.take().unwrap_or_else(|| El::new("a:pPr"));
    if fresh || t.align != p.align {
        let v = match p.align {
            Align::Left => "l",
            Align::Center => "ctr",
            Align::Right => "r",
            Align::Justify => "just",
        };
        el.set("algn", Some(v.to_owned()));
    }
    if t.level != p.level {
        el.set("lvl", (p.level != 0).then(|| p.level.to_string()));
    }
    if fresh || t.margin_left != p.margin_left {
        el.set("marL", Some(p.margin_left.0.to_string()));
    }
    if fresh || t.indent != p.indent {
        el.set("indent", Some(p.indent.0.to_string()));
    }
    if fresh || t.line_spacing != p.line_spacing || t.line_spacing_points != p.line_spacing_points {
        let inner = match p.line_spacing_points {
            Some(v) => El::new("a:spcPts").with("val", v.0 / 127),
            None => El::new("a:spcPct").with(
                "val",
                (f64::from(p.line_spacing) * 100_000.0).round() as i64,
            ),
        };
        el.put(
            &["a:lnSpc"],
            Some(El::new("a:lnSpc").child_el(inner)),
            PPR_ORDER,
        );
    }
    if fresh || t.space_before != p.space_before {
        el.put(
            &["a:spcBef"],
            Some(spacing_pts("a:spcBef", p.space_before)),
            PPR_ORDER,
        );
    }
    if fresh || t.space_after != p.space_after {
        el.put(
            &["a:spcAft"],
            Some(spacing_pts("a:spcAft", p.space_after)),
            PPR_ORDER,
        );
    }
    if fresh || t.bullet != p.bullet {
        let b = match &p.bullet {
            None => El::new("a:buNone"),
            Some(Bullet::Char(c)) => El::new("a:buChar").with("char", c),
            Some(Bullet::AutoNumber { scheme, start_at }) => {
                let mut e = El::new("a:buAutoNum").with("type", scheme);
                if *start_at != 1 {
                    e = e.with("startAt", start_at);
                }
                e
            }
        };
        el.put(BULLETS, Some(b), PPR_ORDER);
    }
    if !el.attrs.is_empty() || !el.kids.is_empty() {
        *ppr = Some(el);
    }
}

/// 書式の写し元: （元の `a:rPr` など, その資料モデルの値）。
type RunTpl = (Option<El>, Option<RunProps>);

impl Writer<'_> {
    /// 図形の並び（`p:spTree` かグループ）を資料モデルの順に組み立てる。`orig` は写し元の入れ物
    /// （部品 `part` の `path` の要素）。資料モデルに出てこない子（理解しない要素）は元の位置に残す。
    pub(super) fn rebuild_tree(
        &mut self,
        ctx: &Ctx,
        orig: &El,
        part: &str,
        path: &[u32],
        shapes: &[Shape],
    ) -> Result<Vec<Kid>, SaveError> {
        let n = path.len();
        let direct = |s: &Shape| -> Option<usize> {
            let same = part_key(&s.source.part) == part_key(part)
                // mutants: equivalent — `>=` にしても長さ n の path は get(n) が None で同じ（同じ行の `&&`・`<`・`==` はテストで捕まえる）
                && s.source.path.len() > n
                && s.source.path.get(..n) == Some(path);
            if same {
                s.source.path.get(n).and_then(|&i| usize::try_from(i).ok())
            } else {
                None
            }
        };
        let cross = part_key(part) != part_key(&ctx.target);
        // mutants: equivalent — `||` にしても src_doc は cross のときしか使わない（`!` の削除はテストで捕まえる）
        let src_doc = if cross && !part.is_empty() {
            self.doc_or_none(part)?
        } else {
            None
        };
        let ancestors: Vec<&El> = src_doc
            .as_ref()
            .map(|d| (0..=n).filter_map(|i| d.root.at(path.get(..i)?)).collect())
            .unwrap_or_default();
        let orig_els: Vec<&El> = orig.els().collect();
        let mut out = Vec::new();
        let mut flushed = 0usize;
        let mut flush = |w: &mut Self, upto: usize, out: &mut Vec<Kid>| -> Result<(), SaveError> {
            for e in orig_els.iter().take(upto).skip(flushed) {
                if is_model_shape(e) {
                    continue;
                }
                let mut c = (*e).clone();
                if cross {
                    w.remap(ctx, part, &mut c, None, &ancestors)?;
                }
                out.push(Kid::El(c));
            }
            flushed = flushed.max(upto);
            Ok(())
        };
        let first = orig_els
            .iter()
            .position(|e| is_model_shape(e))
            .unwrap_or(orig_els.len());
        flush(self, first, &mut out)?;
        let mut alt_done = HashSet::new();
        for s in shapes.iter().filter(|s| !s.inherited) {
            if let Some(j) = direct(s) {
                flush(self, j, &mut out)?;
            }
            if let Some(el) = self.shape_el(ctx, s, &mut alt_done)? {
                out.push(Kid::El(el));
            }
        }
        flush(self, orig_els.len(), &mut out)?;
        Ok(out)
    }

    /// 図形1つの要素。写し元があれば写して違う所だけ書き換え、無ければ資料モデルから書く。
    fn shape_el(
        &mut self,
        ctx: &Ctx,
        s: &Shape,
        alt_done: &mut HashSet<Vec<u32>>,
    ) -> Result<Option<El>, SaveError> {
        let base = self.base_shape(&s.source);
        let doc = if s.source.part.is_empty() {
            None
        } else {
            self.doc_or_none(&s.source.part)?
        };
        let (Some(b), Some(doc)) = (base, doc) else {
            return self.fresh_shape(ctx, s).map(Some);
        };
        let path = &s.source.path;
        let Some(src) = doc.root.at(path) else {
            return self.fresh_shape(ctx, s).map(Some);
        };
        let has_ph = src
            .child("p:nvSpPr")
            .and_then(|n| n.child("p:nvPr"))
            .and_then(|n| n.child("p:ph"))
            .is_some();
        if has_ph && self.is_layout_part(&s.source.part) {
            let mut el = self.placeholder_shape(ctx, src, b, s)?;
            // 同じ type と idx の枠が2つ以上あると、位置を省いた図形は開き直すと1つ目の位置に重なる
            let siblings = path
                .len()
                .checked_sub(1)
                .and_then(|n| doc.root.at(path.get(..n)?));
            let key = ph_key(src);
            // （type が違っても idx が同じなら、読み込みは先の枠を継ぐことがある）
            let twin = |e: &&El| {
                ph_key(e).is_some_and(|k| {
                    Some(k) == key || k.1.is_some() && key.is_some_and(|s| s.1 == k.1)
                })
            };
            if siblings.is_some_and(|p| p.els().filter(twin).count() > 1) {
                set_xfrm(&mut el, &s.transform);
            }
            self.keep_position(ctx, &mut el, s)?;
            return Ok(Some(el));
        }
        let ancestors: Vec<&El> = (0..path.len())
            .filter_map(|i| doc.root.at(path.get(..i)?))
            .collect();
        // 同じスライドに貼った写しのグラフは部品を分ける（共有すると片方の編集が両方に出る）
        let twice = matches!(&s.kind, ShapeKind::Chart(c)
            if !self.charts_used.insert((part_key(&ctx.target), part_key(&c.part))));
        let cross = twice || part_key(&s.source.part) != part_key(&ctx.target);
        // mc:AlternateContent の Fallback から読んだ図形: 変えていなければ AlternateContent ごと写す
        let k = ancestors.len();
        if s == b
            && k >= 2
            && ancestors
                .get(k - 1)
                .is_some_and(|e| e.name == "mc:Fallback")
            && let Some(alt) = ancestors
                .get(k - 2)
                .filter(|e| e.name == "mc:AlternateContent")
        {
            let key = path.get(..path.len() - 2).unwrap_or_default().to_vec();
            if !alt_done.insert(key) {
                return Ok(None);
            }
            let mut alt = (*alt).clone();
            if cross {
                self.remap(ctx, &s.source.part, &mut alt, Some(s), &ancestors[..k - 2])?;
            }
            return Ok(Some(alt));
        }
        // つないだ線は `p:cxnSp` でしか書けない（元が `p:sp` の線なら書き直す）
        let linked = matches!(&s.kind, ShapeKind::Geometry(g) if g.connect != [None; 2]);
        if std::mem::discriminant(&b.kind) != std::mem::discriminant(&s.kind)
            || linked && src.name == "p:sp"
        {
            return self.fresh_shape(ctx, s).map(Some);
        }
        let mut el = src.clone();
        if cross {
            self.remap(ctx, &s.source.part, &mut el, Some(s), &ancestors)?;
        }
        if s != b {
            self.patch_shape(ctx, &mut el, b, s, cross)?;
        }
        if has_ph {
            self.keep_position(ctx, &mut el, s)?;
        }
        Ok(Some(el))
    }

    /// 写した図形の要素 `el` を、元の資料モデル `b` と今の `s` の違う所だけ書き換える。
    fn patch_shape(
        &mut self,
        ctx: &Ctx,
        el: &mut El,
        b: &Shape,
        s: &Shape,
        cross: bool,
    ) -> Result<(), SaveError> {
        match (&b.kind, &s.kind) {
            (ShapeKind::Geometry(bg), ShapeKind::Geometry(ng)) if bg != ng => {
                self.patch_geometry(ctx, el, Some(bg), ng)?;
            }
            // mutants: equivalent — 条件を常に真にしても、同じ画像なら patch_picture は何も書かない（`!=`・常に偽はテストで捕まえる）
            (ShapeKind::Picture(bp), ShapeKind::Picture(np)) if bp != np => {
                self.patch_picture(ctx, el, Some(bp), np)?;
            }
            (ShapeKind::Table(bt), ShapeKind::Table(nt)) if bt != nt => {
                self.patch_table(ctx, el, Some(bt), nt)?;
            }
            (
                ShapeKind::Group {
                    child_rect: bc,
                    children: bch,
                },
                ShapeKind::Group {
                    child_rect: nc,
                    children: nch,
                },
            ) => {
                if bch != nch {
                    // 写し元の（関係を付け替える前の）グループから組み立て直す
                    let orig = self
                        .doc(&s.source.part)?
                        .root
                        .at(&s.source.path)
                        .cloned()
                        .ok_or(SaveError::Broken)?;
                    let kids =
                        self.rebuild_tree(ctx, &orig, &s.source.part, &s.source.path, nch)?;
                    let header: Vec<Kid> = el
                        .kids
                        .iter()
                        .filter(|k| matches!(k, Kid::El(e) if GRP_ORDER.contains(&e.name.as_str())))
                        .cloned()
                        .collect();
                    el.kids = header
                        .into_iter()
                        .chain(kids.into_iter().filter(
                            |k| !matches!(k, Kid::El(e) if GRP_ORDER.contains(&e.name.as_str())),
                        ))
                        .collect();
                }
                if bc != nc {
                    let x = el
                        .ensure("p:grpSpPr", GRP_ORDER)
                        .ensure("a:xfrm", SPPR_ORDER);
                    let off = x.ensure("a:chOff", XFRM_ORDER);
                    off.set("x", Some(nc.x.0.to_string()));
                    off.set("y", Some(nc.y.0.to_string()));
                    let ext = x.ensure("a:chExt", XFRM_ORDER);
                    ext.set("cx", Some(nc.width.0.to_string()));
                    ext.set("cy", Some(nc.height.0.to_string()));
                }
            }
            (ShapeKind::Chart(bc), ShapeKind::Chart(nc)) if bc != nc && !cross => {
                // 複製したグラフは remap で値を合わせて部品ごと写し済み
                if let Some(ch) = &nc.chart {
                    self.write_chart_values(&nc.part, ch)?;
                }
            }
            _ => {}
        }
        if let Some(c) = c_nv_pr(el) {
            if b.name != s.name {
                c.set("name", Some(s.name.clone()));
            }
            if b.id != s.id {
                c.set("id", Some(s.id.to_string()));
            }
        }
        if b.transform != s.transform {
            set_xfrm(el, &s.transform);
        }
        Ok(())
    }

    /// 位置を継承するプレースホルダーを、開いた時と違うレイアウトのスライドへ写すと貼り先の位置へ
    /// 動く。そのときだけ今の位置を書く。
    fn keep_position(&mut self, ctx: &Ctx, el: &mut El, s: &Shape) -> Result<(), SaveError> {
        let own = el.child("p:spPr").and_then(|p| p.child("a:xfrm")).is_some();
        if el.name != "p:sp" || own {
            return Ok(());
        }
        // 写し元は開いた時のレイアウトで見る（保存中にレイアウトの関係を書き換えるため）
        let from = if self.is_layout_part(&s.source.part) {
            Some(part_key(&s.source.part))
        } else {
            self.base_layout(&s.source.part)
        };
        if from.is_some() && from != self.layout_of(&ctx.target)? {
            set_xfrm(el, &s.transform);
        }
        Ok(())
    }

    /// レイアウトのプレースホルダから作った図形（D-013）。`p:ph` だけを写し、位置・書式は
    /// レイアウトと違う所だけ書く（同じなら継承させる）。
    fn placeholder_shape(
        &mut self,
        ctx: &Ctx,
        layout_el: &El,
        b: &Shape,
        s: &Shape,
    ) -> Result<El, SaveError> {
        let (ShapeKind::Geometry(bg), ShapeKind::Geometry(ng)) = (&b.kind, &s.kind) else {
            return self.fresh_shape(ctx, s);
        };
        let mut ph = layout_el
            .child("p:nvSpPr")
            .and_then(|n| n.child("p:nvPr"))
            .and_then(|n| n.child("p:ph"))
            .cloned()
            .unwrap_or_else(|| El::new("p:ph"));
        ph.set("hasCustomPrompt", None);
        let mut el = El::new("p:sp")
            .child_el(
                El::new("p:nvSpPr")
                    .child_el(El::new("p:cNvPr").with("id", s.id).with("name", &s.name))
                    .child_el(El::new("p:cNvSpPr").child_el(El::new("a:spLocks").with("noGrp", 1)))
                    .child_el(El::new("p:nvPr").child_el(ph)),
            )
            .child_el(El::new("p:spPr"));
        if s.transform != b.transform {
            set_xfrm(&mut el, &s.transform);
        }
        let (mut bg2, mut ng2) = (bg.clone(), ng.clone());
        bg2.text = None;
        ng2.text = None;
        self.patch_geometry(ctx, &mut el, Some(&bg2), &ng2)?;
        if let Some(t) = &ng.text {
            let tx = el.ensure("p:txBody", SP_ORDER);
            tx.ensure("a:bodyPr", TX_ORDER);
            tx.ensure("a:lstStyle", TX_ORDER);
            self.write_text(ctx, tx, bg.text.as_ref(), t, false)?;
        }
        Ok(el)
    }

    /// 写し元の無い図形を資料モデルから書く。
    fn fresh_shape(&mut self, ctx: &Ctx, s: &Shape) -> Result<El, SaveError> {
        let mut nv_pr = El::new("p:nvPr");
        if let Some(ph) = &s.placeholder {
            let mut e = El::new("p:ph").with("type", &ph.kind);
            if let Some(i) = ph.idx {
                e = e.with("idx", i);
            }
            nv_pr = nv_pr.child_el(e);
        }
        let c_nv = El::new("p:cNvPr").with("id", s.id).with("name", &s.name);
        let mut el = match &s.kind {
            ShapeKind::Geometry(g) => {
                let line = g.is_line();
                let [name, nv, c_nv_sp] = if line && g.text.is_none() {
                    ["p:cxnSp", "p:nvCxnSpPr", "p:cNvCxnSpPr"]
                } else {
                    ["p:sp", "p:nvSpPr", "p:cNvSpPr"]
                };
                let mut el = El::new(name)
                    .child_el(
                        El::new(nv)
                            .child_el(c_nv)
                            .child_el(El::new(c_nv_sp))
                            .child_el(nv_pr),
                    )
                    .child_el(El::new("p:spPr"));
                set_connect(&mut el, g.connect);
                self.patch_geometry(ctx, &mut el, None, g)?;
                el
            }
            ShapeKind::Picture(p) => {
                let mut el = El::new("p:pic")
                    .child_el(
                        El::new("p:nvPicPr")
                            .child_el(c_nv)
                            .child_el(
                                El::new("p:cNvPicPr")
                                    .child_el(El::new("a:picLocks").with("noChangeAspect", 1)),
                            )
                            .child_el(nv_pr),
                    )
                    .child_el(
                        El::new("p:blipFill")
                            .child_el(El::new("a:blip"))
                            .child_el(El::new("a:stretch").child_el(El::new("a:fillRect"))),
                    )
                    .child_el(
                        El::new("p:spPr").child_el(
                            El::new("a:prstGeom")
                                .with("prst", "rect")
                                .child_el(El::new("a:avLst")),
                        ),
                    );
                self.patch_picture(ctx, &mut el, None, p)?;
                el
            }
            ShapeKind::Table(t) => {
                let mut el = El::new("p:graphicFrame")
                    .child_el(
                        El::new("p:nvGraphicFramePr")
                            .child_el(c_nv)
                            .child_el(
                                El::new("p:cNvGraphicFramePr")
                                    .child_el(El::new("a:graphicFrameLocks").with("noGrp", 1)),
                            )
                            .child_el(nv_pr),
                    )
                    .child_el(
                        El::new("a:graphic").child_el(
                            El::new("a:graphicData")
                                .with(
                                    "uri",
                                    "http://schemas.openxmlformats.org/drawingml/2006/table",
                                )
                                .child_el(
                                    El::new("a:tbl")
                                        .child_el(El::new("a:tblPr"))
                                        .child_el(El::new("a:tblGrid")),
                                ),
                        ),
                    );
                self.patch_table(ctx, &mut el, None, t)?;
                el
            }
            ShapeKind::Group {
                child_rect,
                children,
            } => {
                let r = child_rect;
                let mut el = El::new("p:grpSp")
                    .child_el(
                        El::new("p:nvGrpSpPr")
                            .child_el(c_nv)
                            .child_el(El::new("p:cNvGrpSpPr"))
                            .child_el(nv_pr),
                    )
                    .child_el(
                        El::new("p:grpSpPr").child_el(
                            El::new("a:xfrm")
                                .child_el(El::new("a:off"))
                                .child_el(El::new("a:ext"))
                                .child_el(El::new("a:chOff").with("x", r.x.0).with("y", r.y.0))
                                .child_el(
                                    El::new("a:chExt")
                                        .with("cx", r.width.0)
                                        .with("cy", r.height.0),
                                ),
                        ),
                    );
                let mut alt_done = HashSet::new();
                for c in children.iter().filter(|c| !c.inherited) {
                    if let Some(k) = self.shape_el(ctx, c, &mut alt_done)? {
                        el.kids.push(Kid::El(k));
                    }
                }
                el
            }
            ShapeKind::Chart(c) => {
                let Some(chart) = &c.chart else {
                    return Err(SaveError::Unsupported(
                        "読めなかったグラフは新しい場所へ保存できません",
                    ));
                };
                let part = self.new_chart(chart)?;
                let rid = self.add_internal_rel(&ctx.target, REL_CHART, &part)?;
                chart_frame(c_nv, nv_pr, &rid)
            }
            ShapeKind::Unsupported { .. } | ShapeKind::Diagram { .. } => {
                return Err(SaveError::Unsupported(
                    "新しく足した未対応の図形はまだ保存できません",
                ));
            }
        };
        set_xfrm(&mut el, &s.transform);
        Ok(el)
    }

    /// 塗りの要素（`None` は塗りなし）。画像は関係を足す。
    pub(super) fn fill_el(&mut self, ctx: &Ctx, fill: Option<&Fill>) -> Result<El, SaveError> {
        Ok(match fill {
            None => El::new("a:noFill"),
            Some(Fill::Solid(c)) => solid(*c),
            Some(Fill::LinearGradient { stops, angle }) => {
                let mut gs = El::new("a:gsLst");
                for (pos, c) in stops {
                    gs = gs.child_el(El::new("a:gs").with("pos", pos).child_el(srgb(*c)));
                }
                El::new("a:gradFill")
                    .with("rotWithShape", 1)
                    .child_el(gs)
                    .child_el(El::new("a:lin").with("ang", angle).with("scaled", 0))
            }
            Some(Fill::Image(img)) => {
                let part = self.image_part(img)?;
                let rid = self.add_internal_rel(&ctx.target, REL_IMAGE, &part)?;
                El::new("a:blipFill")
                    .with("rotWithShape", 1)
                    .child_el(El::new("a:blip").with("r:embed", rid))
                    .child_el(El::new("a:stretch").child_el(El::new("a:fillRect")))
            }
        })
    }

    /// 図形（`p:sp`）の形・塗り・線・影・文字を、元 `b`（`None` は新しい図形）と違う所だけ書く。
    fn patch_geometry(
        &mut self,
        ctx: &Ctx,
        el: &mut El,
        b: Option<&Geometry>,
        n: &Geometry,
    ) -> Result<(), SaveError> {
        let fill = match b.is_none_or(|b| b.fill != n.fill) && (b.is_some() || n.fill.is_some()) {
            true => Some(self.fill_el(ctx, n.fill.as_ref())?),
            false => None,
        };
        let sp_pr = el.ensure("p:spPr", SP_ORDER);
        if b.is_none_or(|b| b.preset != n.preset || b.adjust != n.adjust) {
            // shortcut: 自由形状（custGeom）は書けないので元のまま残す。自由形状の編集を足すときに書く
            if b.is_none() || n.preset.is_some() {
                let mut av = El::new("a:avLst");
                for (name, v) in &n.adjust {
                    av = av.child_el(
                        El::new("a:gd")
                            .with("name", name)
                            .with("fmla", format!("val {v}")),
                    );
                }
                let prst = El::new("a:prstGeom")
                    .with("prst", n.preset.as_deref().unwrap_or("rect"))
                    .child_el(av);
                sp_pr.put(&["a:prstGeom", "a:custGeom"], Some(prst), SPPR_ORDER);
            }
        }
        if let Some(f) = fill {
            sp_pr.put(FILLS, Some(f), SPPR_ORDER);
        }
        if b.is_none_or(|b| b.line != n.line)
            && (b.is_some() || n.line.is_some() || n.arrows != [None; 2])
        {
            let ln = sp_pr.ensure("a:ln", SPPR_ORDER);
            match &n.line {
                Some(l) => {
                    let old = b.and_then(|b| b.line.as_ref());
                    // 線種だけを変えたときは、太さと塗り（グラデーションなど）を触らない
                    if old.is_none_or(|o| o.color != l.color || o.width != l.width) {
                        ln.set("w", Some(l.width.0.to_string()));
                        ln.put(FILLS, Some(solid(l.color)), LN_ORDER);
                    }
                    if old.map_or(l.dash != Dash::Solid, |o| o.dash != l.dash) {
                        ln.put(
                            &["a:prstDash", "a:custDash"],
                            Some(dash_el(l.dash)),
                            LN_ORDER,
                        );
                    }
                }
                None => ln.put(FILLS, Some(El::new("a:noFill")), LN_ORDER),
            }
            // 矢印は画面で変えられないので、新しく書く図形にだけ出す（既存の XML はそのまま残る）。
            if b.is_none() {
                for (name, end) in ["a:headEnd", "a:tailEnd"].into_iter().zip(n.arrows) {
                    let Some(end) = end else { continue };
                    let kind = match end.kind {
                        ArrowKind::Triangle => "triangle",
                        ArrowKind::Open => "arrow",
                        ArrowKind::Oval => "oval",
                        ArrowKind::Diamond => "diamond",
                    };
                    let size = |v| match v {
                        2 => "sm",
                        5 => "lg",
                        _ => "med",
                    };
                    let el = El::new(name)
                        .with("type", kind)
                        .with("w", size(end.width))
                        .with("len", size(end.length));
                    ln.put(&[name], Some(el), LN_ORDER);
                }
            }
        }
        if b.is_none_or(|b| b.shadow != n.shadow) && (b.is_some() || n.shadow.is_some()) {
            sp_pr.put(
                &["a:effectLst", "a:effectDag"],
                Some(effect_el(n.shadow.as_ref())),
                SPPR_ORDER,
            );
        }
        if b.is_some_and(|b| b.connect != n.connect) {
            set_connect(el, n.connect);
        }
        if b.is_none_or(|b| b.text != n.text) {
            match &n.text {
                None => el.put(&["p:txBody"], None, SP_ORDER),
                Some(t) => {
                    let had = el.child("p:txBody").is_some();
                    let tx = el.ensure("p:txBody", SP_ORDER);
                    let base = if had {
                        b.and_then(|b| b.text.as_ref())
                    } else {
                        None
                    };
                    self.write_text(ctx, tx, base, t, false)?;
                }
            }
        }
        Ok(())
    }

    fn patch_picture(
        &mut self,
        ctx: &Ctx,
        el: &mut El,
        b: Option<&Picture>,
        n: &Picture,
    ) -> Result<(), SaveError> {
        if b.is_none_or(|b| b.image.part != n.image.part) {
            let part = self.image_part(&n.image)?;
            let rid = self.add_internal_rel(&ctx.target, REL_IMAGE, &part)?;
            el.ensure("p:blipFill", SP_ORDER)
                .ensure("a:blip", BLIPFILL_ORDER)
                .set("r:embed", Some(rid));
        }
        if b.is_none_or(|b| b.crop != n.crop) {
            let src = (n.crop != [0; 4]).then(|| {
                let mut e = El::new("a:srcRect");
                for (name, v) in ["l", "t", "r", "b"].iter().zip(n.crop) {
                    if v != 0 {
                        e = e.with(name, v);
                    }
                }
                e
            });
            el.ensure("p:blipFill", SP_ORDER)
                .put(&["a:srcRect"], src, BLIPFILL_ORDER);
        }
        if b.map_or(!n.descr.is_empty(), |b| b.descr != n.descr)
            && let Some(c) = c_nv_pr(el)
        {
            c.set("descr", (!n.descr.is_empty()).then(|| n.descr.clone()));
        }
        if b.map_or(n.line.is_some(), |b| b.line != n.line) {
            el.ensure("p:spPr", SP_ORDER).put(
                &["a:ln"],
                Some(line_el("a:ln", n.line.as_ref())),
                SPPR_ORDER,
            );
        }
        if b.is_none_or(|b| b.shadow != n.shadow) && (b.is_some() || n.shadow.is_some()) {
            el.ensure("p:spPr", SP_ORDER).put(
                &["a:effectLst", "a:effectDag"],
                Some(effect_el(n.shadow.as_ref())),
                SPPR_ORDER,
            );
        }
        Ok(())
    }

    /// 表（`a:tbl`）を組み立て直す。行・列・セルは元の要素（`source`）を写し、違う所だけ書き換える。
    /// 足した行・列のセルは、同じ列（無ければ近く）の元のセルを書式の写し元にする。
    fn patch_table(
        &mut self,
        ctx: &Ctx,
        el: &mut El,
        b: Option<&Table>,
        n: &Table,
    ) -> Result<(), SaveError> {
        let orig = el
            .path_mut(&["a:graphic", "a:graphicData", "a:tbl"])
            .ok_or(SaveError::Broken)?
            .clone();
        let orig_rows: Vec<&El> = orig.els().filter(|e| e.name == "a:tr").collect();
        let orig_cols: Vec<&El> = orig
            .child("a:tblGrid")
            .map(|g| g.els().filter(|e| e.name == "a:gridCol").collect())
            .unwrap_or_default();
        let empty = Table::default();
        let bt = b.unwrap_or(&empty);
        let idx = |v: u32| usize::try_from(v).unwrap_or(usize::MAX);

        let mut grid = orig
            .child("a:tblGrid")
            .cloned()
            .unwrap_or_else(|| El::new("a:tblGrid"));
        grid.kids = n
            .column_widths
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let src = n.column_sources.get(i).copied().flatten();
                let mut c = src
                    .and_then(|s| orig_cols.get(idx(s)))
                    .map(|e| (*e).clone())
                    .unwrap_or_else(|| El::new("a:gridCol"));
                c.set("w", Some(w.0.to_string()));
                Kid::El(c)
            })
            .collect();

        let first_src_row = n.rows.iter().find_map(|r| r.source);
        let mut rows = Vec::new();
        for (ri, row) in n.rows.iter().enumerate() {
            let orig_tr = row.source.and_then(|s| orig_rows.get(idx(s))).copied();
            let mut tr = El::new("a:tr");
            if let Some(t) = orig_tr {
                tr.attrs = t.attrs.clone();
            }
            tr.set("h", Some(row.height.0.to_string()));
            for (ci, cell) in row.cells.iter().enumerate() {
                let exact = match (row.source, cell.source) {
                    (Some(rs), Some(cs)) => cell_at(&orig_rows, bt, idx(rs), idx(cs)),
                    _ => None,
                };
                let tpl = exact.or_else(|| {
                    let rs = idx(row.source.or(first_src_row)?);
                    let cs = n
                        .column_sources
                        .get(ci)
                        .copied()
                        .flatten()
                        .or(cell.source)
                        .map_or(0, idx);
                    cell_at(&orig_rows, bt, rs, cs).or_else(|| cell_at(&orig_rows, bt, rs, 0))
                });
                let (h, v) = if cell.merged {
                    match cell_owner(n, ri, ci) {
                        Some((r0, c0)) => (c0 < ci, r0 < ri),
                        None => (true, false),
                    }
                } else {
                    (false, false)
                };
                let tc = self.cell_el(ctx, tpl, exact.is_some(), cell, h, v)?;
                tr.kids.push(Kid::El(tc));
            }
            if let Some(t) = orig_tr {
                tr.kids
                    .extend(t.els().filter(|e| e.name != "a:tc").cloned().map(Kid::El));
            }
            rows.push(Kid::El(tr));
        }

        let mut kids = Vec::new();
        let mut had_grid = false;
        for k in &orig.kids {
            match k {
                Kid::El(e) if e.name == "a:tr" => {}
                Kid::El(e) if e.name == "a:tblGrid" => {
                    had_grid = true;
                    kids.push(Kid::El(grid.clone()));
                }
                other => kids.push(other.clone()),
            }
        }
        if !had_grid {
            let at = kids
                .iter()
                .position(|k| matches!(k, Kid::El(e) if e.name == "a:tblPr"))
                .map_or(0, |i| i + 1);
            kids.insert(at, Kid::El(grid));
        }
        kids.extend(rows);
        if let Some(tbl) = el.path_mut(&["a:graphic", "a:graphicData", "a:tbl"]) {
            tbl.kids = kids;
            let new = [("firstRow", n.first_row), ("bandRow", n.band_row)];
            let old = [bt.first_row, bt.band_row];
            for ((name, now), was) in new.into_iter().zip(old) {
                if now != was {
                    if tbl.child("a:tblPr").is_none() {
                        tbl.kids.insert(0, Kid::El(El::new("a:tblPr")));
                    }
                    if let Some(pr) = tbl.child_mut("a:tblPr") {
                        pr.set(name, flag(now));
                    }
                }
            }
        }
        Ok(())
    }

    /// 表のセル（`a:tc`）。`tpl` は写し元のセル（要素と資料モデル）、`exact` はそれが同じセルか。
    fn cell_el(
        &mut self,
        ctx: &Ctx,
        tpl: Option<(&El, &TableCell)>,
        exact: bool,
        cell: &TableCell,
        h: bool,
        v: bool,
    ) -> Result<El, SaveError> {
        let on = |e: &El, n: &str| e.attr(n).is_some_and(|x| matches!(x, "1" | "true"));
        if let Some((e, bc)) = tpl
            && exact
            && bc == cell
            && on(e, "hMerge") == h
            && on(e, "vMerge") == v
        {
            return Ok(e.clone());
        }
        let (mut tc, bc) = match tpl {
            Some((e, c)) => (e.clone(), Some(c)),
            None => (El::new("a:tc"), None),
        };
        let span = |n: u32| (n > 1).then(|| n.to_string());
        tc.set("gridSpan", span(cell.grid_span));
        tc.set("rowSpan", span(cell.row_span));
        tc.set("hMerge", flag(h));
        tc.set("vMerge", flag(v));
        let def = default_cell();
        let bcell = bc.unwrap_or(&def);
        let had = tc.child("a:txBody").is_some();
        let tx = tc.ensure("a:txBody", TC_ORDER);
        let base = if had { bc.map(|c| &c.text) } else { None };
        self.write_text(ctx, tx, base, &cell.text, true)?;
        let fill = if bcell.fill != cell.fill {
            Some(self.fill_el(ctx, cell.fill.as_ref())?)
        } else {
            None
        };
        let pr = tc.ensure("a:tcPr", TC_ORDER);
        for (i, name) in ["marL", "marT", "marR", "marB"].iter().enumerate() {
            if bcell.text.insets.get(i) != cell.text.insets.get(i) {
                pr.set(name, cell.text.insets.get(i).map(|v| v.0.to_string()));
            }
        }
        if bcell.text.anchor != cell.text.anchor {
            pr.set("anchor", Some(anchor_val(cell.text.anchor).to_owned()));
        }
        for (i, name) in [(0, "a:lnL"), (1, "a:lnT"), (2, "a:lnR"), (3, "a:lnB")] {
            let (old, new) = (bcell.borders.get(i), cell.borders.get(i));
            if old != new {
                let line = new.and_then(Option::as_ref);
                pr.put(&[name], Some(line_el(name, line)), TCPR_ORDER);
            }
        }
        if let Some(f) = fill {
            pr.put(FILLS, Some(f), TCPR_ORDER);
        }
        Ok(tc)
    }

    /// 文字（`p:txBody` / `a:txBody`）を書く。`base` は元の文字の資料モデル（`None` は新しく作る＝
    /// 書式を全部書く）。同じ段落は元の要素のまま、違う段落は元の書式を写して違う所だけ書く。
    /// `cell` は表のセル（余白と縦の配置は `a:tcPr` に書くので `a:bodyPr` には書かない）。
    pub(super) fn write_text(
        &mut self,
        ctx: &Ctx,
        tx: &mut El,
        base: Option<&TextBody>,
        now: &TextBody,
        cell: bool,
    ) -> Result<(), SaveError> {
        let had_body_pr = tx.child("a:bodyPr").is_some();
        patch_body_pr(tx.ensure("a:bodyPr", TX_ORDER), base, now, cell);
        if !had_body_pr {
            tx.ensure("a:lstStyle", TX_ORDER);
        }
        let orig_ps: Vec<El> = tx.els().filter(|e| e.name == "a:p").cloned().collect();
        // 同じ書式の元の `a:rPr` を探すための一覧（同じ文字の同じ深さの段落だけ。深さが違うと継承の元が違う）
        let mut pool = Vec::new();
        for (j, p) in base.map_or(&[][..], |b| &b.paragraphs).iter().enumerate() {
            match orig_ps.get(j) {
                Some(raw) => {
                    for (r, kid) in p.runs.iter().zip(run_kids(raw)) {
                        pool.push((p.level, (kid.child("a:rPr").cloned(), r.props.clone())));
                    }
                    let end = raw.child("a:endParaRPr").cloned();
                    pool.push((p.level, (end, p.end_props.clone())));
                }
                None => pool.push((p.level, (None, p.end_props.clone()))),
            }
        }
        let base_ps = base.map_or(&[][..], |b| &b.paragraphs);
        let mut new_ps = Vec::new();
        for (p, plan) in now
            .paragraphs
            .iter()
            .zip(plan(base_ps, &orig_ps, &now.paragraphs)?)
        {
            let (tpl, keep) = match plan {
                Plan::Copy(i, keep) => {
                    let mut raw = orig_ps.get(i).cloned().ok_or(SaveError::Broken)?;
                    insert_extras(&mut raw, keep.extras);
                    new_ps.push(raw);
                    continue;
                }
                Plan::Build { tpl, keep } => (tpl, keep),
            };
            let from: Vec<Option<Src>> = keep
                .from
                .iter()
                .map(|f| {
                    let (i, k) = (*f)?;
                    let para = base_ps.get(i)?;
                    Some(Src {
                        kid: run_kids(orig_ps.get(i)?).get(k).copied()?,
                        props: &para.runs.get(k)?.props,
                        level: para.level,
                    })
                })
                .collect();
            let tpl = tpl.and_then(|t| Some((orig_ps.get(t), base_ps.get(t)?)));
            let same_level: Vec<_> = pool
                .iter()
                .filter(|(level, _)| *level == p.level)
                .map(|(_, entry)| entry.clone())
                .collect();
            new_ps.push(self.paragraph_el(ctx, p, tpl, &same_level, &keep, &from)?);
        }
        if new_ps.is_empty() {
            new_ps.push(El::new("a:p"));
        }
        let at = tx
            .kids
            .iter()
            .position(|k| matches!(k, Kid::El(e) if e.name == "a:p"))
            .unwrap_or(tx.kids.len());
        tx.kids
            .retain(|k| !matches!(k, Kid::El(e) if e.name == "a:p"));
        let at = at.min(tx.kids.len());
        tx.kids.splice(at..at, new_ps.into_iter().map(Kid::El));
        Ok(())
    }

    fn paragraph_el(
        &mut self,
        ctx: &Ctx,
        p: &Paragraph,
        tpl: Option<(Option<&El>, &Paragraph)>,
        pool: &[(Option<El>, RunProps)],
        keep: &Keep,
        from: &[Option<Src>],
    ) -> Result<El, SaveError> {
        let (raw, tp) = match tpl {
            Some((r, t)) => (r, Some(t)),
            None => (None, None),
        };
        let mut el = El::new("a:p");
        let mut ppr = raw.and_then(|r| r.child("a:pPr")).cloned();
        patch_ppr(&mut ppr, tp, p);
        if let Some(x) = ppr {
            el.kids.push(Kid::El(x));
        }
        let tkids = raw.map(run_kids).unwrap_or_default();
        // 段落の深さが変わったら、文字の書式も継承に任せず全部書く（元の要素の知らない属性は残す）
        let moved = tp.is_some_and(|t| t.level != p.level);
        let pool = if moved { &[][..] } else { pool };
        let tp = tp.filter(|_| !moved);
        let end_tpl: RunTpl = (
            raw.and_then(|r| r.child("a:endParaRPr")).cloned(),
            tp.map(|t| t.end_props.clone()),
        );
        let run_tpl: RunTpl = match (tkids.first(), tp.and_then(|t| t.runs.first())) {
            (Some(k), Some(r)) => (k.child("a:rPr").cloned(), Some(r.props.clone())),
            (None, Some(r)) => (None, Some(r.props.clone())),
            (Some(k), None) => (k.child("a:rPr").cloned(), None),
            _ => end_tpl.clone(),
        };
        let sources = sources(p, from, pool);
        let source = |at: usize| sources.get(at).copied().flatten();
        let mut extras = keep.extras.iter().peekable();
        let mut fields = keep.fields.iter().peekable();
        // 段落の中の文字数と、フィールドが書き終えた位置
        let (mut pos, mut done) = (0, 0);
        for (k, run) in p.runs.iter().enumerate() {
            let chars: Vec<char> = run.text.chars().collect();
            let end = pos + chars.len();
            while let Some((_, e)) = extras.next_if(|x| x.0 <= pos) {
                el.kids.push(Kid::El(e.clone()));
            }
            let uncut = done <= pos
                && fields.peek().is_none_or(|f| f.0 >= end)
                && extras.peek().is_none_or(|x| x.0 >= end);
            if uncut
                && let (Some(tp), Some(kid)) = (tp, tkids.get(k))
                && kid.name != "a:fld"
                && tp.runs.get(k) == Some(run)
                && (pos..end).all(|i| source(i).is_none_or(|s| std::ptr::eq(s.kid, *kid)))
            {
                el.kids.push(Kid::El((*kid).clone()));
                pos = end;
                continue;
            }
            let mut at = pos.max(done);
            while at < end {
                while let Some((_, e)) = extras.next_if(|x| x.0 <= at) {
                    el.kids.push(Kid::El(e.clone()));
                }
                if let Some((_, len, fld, old)) = fields.next_if(|f| f.0 <= at) {
                    let mut fld = fld.clone();
                    if moved || *old != run.props {
                        let own = fld.child("a:rPr").cloned();
                        let tpl = (own, (!moved).then(|| old.clone()));
                        let rpr = self.rpr_el(ctx, "a:rPr", &run.props, pool, &tpl)?;
                        fld.kids
                            .retain(|k| !matches!(k, Kid::El(e) if e.name == "a:rPr"));
                        if let Some(r) = rpr {
                            fld.kids.insert(0, Kid::El(r));
                        }
                    }
                    el.kids.push(Kid::El(fld));
                    done = at + len;
                    at = done;
                    continue;
                }
                // 元のランが違う所で分ける（モデルが知らない書式を残す）
                let src = source(at);
                let same = |i: usize| source(i).map(|s| s.kid as *const El);
                let next = (at + 1..end).find(|&i| same(i) != same(at));
                let stop = [fields.peek().map(|f| f.0), extras.peek().map(|x| x.0), next]
                    .into_iter()
                    .flatten()
                    .fold(end, usize::min);
                let rpr = match src {
                    Some(s) if s.level == p.level && *s.props == run.props => {
                        s.kid.child("a:rPr").map(|r| renamed(r, "a:rPr"))
                    }
                    Some(s) => {
                        let same_level = (s.level == p.level).then(|| s.props.clone());
                        let tpl = (s.kid.child("a:rPr").cloned(), same_level);
                        self.rpr_el(ctx, "a:rPr", &run.props, &[], &tpl)?
                    }
                    None => self.rpr_el(ctx, "a:rPr", &run.props, pool, &run_tpl)?,
                };
                let text: String = chars.iter().take(stop - pos).skip(at - pos).collect();
                for (i, seg) in text.split('\n').enumerate() {
                    if i > 0 {
                        let mut br = El::new("a:br");
                        br.kids.extend(rpr.clone().map(Kid::El));
                        el.kids.push(Kid::El(br));
                    }
                    if !seg.is_empty() {
                        let mut r = El::new("a:r");
                        r.kids.extend(rpr.clone().map(Kid::El));
                        r.kids.push(Kid::El(El::new("a:t").text(seg)));
                        el.kids.push(Kid::El(r));
                    }
                }
                at = stop;
            }
            pos = end;
        }
        el.kids.extend(extras.map(|(_, e)| Kid::El(e.clone())));
        let end = if tp.is_some_and(|t| t.end_props == p.end_props) && raw.is_some() {
            end_tpl.0.clone()
        } else {
            self.rpr_el(ctx, "a:endParaRPr", &p.end_props, pool, &end_tpl)?
        };
        el.kids.extend(end.map(Kid::El));
        Ok(el)
    }

    /// 文字の書式の要素。同じ書式の元の要素があれば写し、無ければ `tpl` を写して違う所だけ書く。
    /// `None` は要素が要らない（継承のままで同じ書式になる）。
    fn rpr_el(
        &mut self,
        ctx: &Ctx,
        tag: &str,
        want: &RunProps,
        pool: &[(Option<El>, RunProps)],
        tpl: &RunTpl,
    ) -> Result<Option<El>, SaveError> {
        if let Some((raw, _)) = pool.iter().find(|(_, p)| p == want) {
            return Ok(raw.as_ref().map(|r| renamed(r, tag)));
        }
        let mut r = tpl
            .0
            .as_ref()
            .map_or_else(|| El::new(tag), |r| renamed(r, tag));
        let t = tpl.1.as_ref();
        let differs = |f: &dyn Fn(&RunProps) -> bool| t.is_none_or(|t| !f(t));
        if differs(&|t| t.size == want.size) {
            r.set("sz", Some(want.size.to_string()));
        }
        let bit = |v: bool| Some(if v { "1" } else { "0" }.to_owned());
        if differs(&|t| t.bold == want.bold) {
            r.set("b", bit(want.bold));
        }
        if differs(&|t| t.italic == want.italic) {
            r.set("i", bit(want.italic));
        }
        if differs(&|t| t.underline == want.underline) {
            let u = if want.underline { "sng" } else { "none" };
            r.set("u", Some(u.to_owned()));
        }
        // 指定の無い既定値は書かない（写し元があるときだけ打ち消しを書く）
        if differs(&|t| t.strike == want.strike) && (t.is_some() || want.strike) {
            let v = if want.strike { "sngStrike" } else { "noStrike" };
            r.set("strike", Some(v.to_owned()));
        }
        if differs(&|t| t.baseline == want.baseline) && (t.is_some() || want.baseline != 0) {
            r.set("baseline", Some(want.baseline.to_string()));
        }
        if differs(&|t| t.color == want.color) {
            r.put(FILLS, Some(solid(want.color)), RPR_ORDER);
        }
        for (name, font) in [
            ("a:latin", &want.latin_font),
            ("a:ea", &want.east_asian_font),
        ] {
            let old = t.map(|t| {
                if name == "a:latin" {
                    &t.latin_font
                } else {
                    &t.east_asian_font
                }
            });
            if old != Some(font) && (t.is_some() || !font.is_empty()) {
                let e = (!font.is_empty()).then(|| El::new(name).with("typeface", font));
                r.put(&[name], e, RPR_ORDER);
            }
        }
        // 発表の中の移動（`ppaction:`）は書き起こさない。写し元の `a:hlinkClick` のまま残す
        let internal =
            |l: &Option<String>| l.as_deref().is_some_and(|u| u.starts_with("ppaction:"));
        if differs(&|t| t.hyperlink == want.hyperlink)
            && (t.is_some() || want.hyperlink.is_some())
            && !internal(&want.hyperlink)
        {
            let e = match &want.hyperlink {
                Some(url) => {
                    // 外部のリンクは辿らない。関係に書くだけ（AC-027）
                    let rel = Rel {
                        ty: REL_HYPERLINK.to_owned(),
                        target: url.clone(),
                        external: true,
                    };
                    let rid = self.add_rel(&ctx.target, &rel)?;
                    Some(El::new("a:hlinkClick").with("r:id", rid))
                }
                None => None,
            };
            r.put(&["a:hlinkClick"], e, RPR_ORDER);
        }
        Ok(Some(r))
    }
}

/// 文字の元になったラン。
#[derive(Clone, Copy)]
struct Src<'a> {
    kid: &'a El,
    props: &'a RunProps,
    level: u8,
}

/// 段落の文字ごとの書式の写し元。足した文字は、同じ書式の前の字、次の字の順で借りる。どちらも違って
/// 同じ書式の元の要素が `pool` にも無ければ、隣の字を写して違う所だけ書く。
fn sources<'a>(
    p: &Paragraph,
    from: &[Option<Src<'a>>],
    pool: &[(Option<El>, RunProps)],
) -> Vec<Option<Src<'a>>> {
    let wants: Vec<&RunProps> = p
        .runs
        .iter()
        .flat_map(|r| r.text.chars().map(move |_| &r.props))
        .collect();
    let mut after = vec![None; wants.len()];
    let mut next = None;
    for (i, slot) in after.iter_mut().enumerate().rev() {
        next = from.get(i).copied().flatten().or(next);
        *slot = next;
    }
    let mut prev: Option<Src<'a>> = None;
    let mut out = Vec::with_capacity(wants.len());
    for (i, want) in wants.into_iter().enumerate() {
        let src = from.get(i).copied().flatten().or_else(|| {
            let fits = |s: &Src| s.props == want;
            prev.filter(fits).or(after[i].filter(fits)).or_else(|| {
                match pool.iter().any(|(_, p)| p == want) {
                    true => None,
                    false => prev.or(after[i]),
                }
            })
        });
        out.push(src);
        prev = src;
    }
    out
}

/// 元の表の `rs` 行 `cs` 番目のセル（要素と資料モデル）。
fn cell_at<'e>(
    rows: &[&'e El],
    bt: &'e Table,
    rs: usize,
    cs: usize,
) -> Option<(&'e El, &'e TableCell)> {
    let tc = rows.get(rs)?.els().filter(|e| e.name == "a:tc").nth(cs)?;
    Some((tc, bt.rows.get(rs)?.cells.get(cs)?))
}

#[cfg(test)]
mod tests {
    //! SH-M5-1m-c: 書き出す XML の断片（属性の値・並び）を固定する。
    use std::io::{Cursor, Read, Write};
    use std::sync::Arc;

    use ppew_core::model::{Image, Presentation, Rect, Run, SourceRef, TableRow};
    use ppew_core::package::{Limits, Package, open_package_bytes};

    use super::*;
    use crate::raw::Doc;

    const SLIDE1: &str = "/ppt/slides/slide1.xml";
    const TC: &str = "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p/></a:txBody></a:tc>";
    const PIC: &str = concat!(
        r#"<p:pic><p:nvPicPr><p:cNvPr id="2" name="P"/></p:nvPicPr>"#,
        r#"<p:blipFill><a:blip r:embed="rId99"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>"#,
        "<p:spPr/></p:pic>"
    );
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nppew";

    fn fixture_bytes() -> Vec<u8> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/basic.pptx"
        );
        std::fs::read(path).unwrap()
    }

    fn load(bytes: Vec<u8>) -> (Package, Presentation) {
        let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
        let pres = crate::load_presentation(&pkg).unwrap();
        (pkg, pres)
    }

    /// basic.pptx の slide2 を `slide2` に差し替えた zip。
    fn with_slide2(slide2: &str) -> Vec<u8> {
        let mut zin = zip::ZipArchive::new(Cursor::new(fixture_bytes())).unwrap();
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..zin.len() {
            let mut f = zin.by_index(i).unwrap();
            let name = f.name().unwrap().into_owned();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            if name == "ppt/slides/slide2.xml" {
                data = slide2.as_bytes().to_vec();
            }
            out.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            out.write_all(&data).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    fn ctx(target: &str) -> Ctx {
        Ctx {
            target: target.to_owned(),
            root_ns: Vec::new(),
        }
    }

    fn xml(e: &El) -> String {
        let mut out = Vec::new();
        e.write(&mut out);
        String::from_utf8(out).unwrap()
    }

    fn parse(s: &str) -> El {
        Doc::parse(s.as_bytes()).unwrap().root
    }

    fn shape(name: &str, kind: ShapeKind) -> Shape {
        Shape {
            id: 2,
            name: name.to_owned(),
            transform: Transform::default(),
            kind,
            source: SourceRef::default(),
            inherited: false,
            hyperlink: None,
            placeholder: None,
        }
    }

    /// `default_body` と同じ値（変異の影響を受けないように書き下す）。
    fn body() -> TextBody {
        TextBody {
            insets: [Emu(91_440), Emu(45_720), Emu(91_440), Emu(45_720)],
            anchor: VerticalAnchor::Top,
            wrap: true,
            autofit: AutoFit::None,
            paragraphs: Vec::new(),
        }
    }

    /// `default_cell` と同じ値。
    fn cell() -> TableCell {
        let line = Some(Line {
            dash: Default::default(),
            color: Color::BLACK,
            width: Emu(9_525),
        });
        TableCell {
            text: body(),
            fill: None,
            borders: [line.clone(), line.clone(), line.clone(), line],
            grid_span: 1,
            row_span: 1,
            merged: false,
            source: None,
        }
    }

    fn para() -> Paragraph {
        Paragraph {
            line_spacing: 1.0,
            ..Paragraph::default()
        }
    }

    fn shadow100() -> Shadow {
        Shadow {
            color: Color::BLACK,
            offset_x: Emu(100),
            offset_y: Emu(0),
            blur: Emu(0),
        }
    }

    fn pic(part: &str, data: &[u8]) -> Picture {
        Picture {
            shown: None,
            line: None,
            descr: String::new(),
            image: Image {
                part: part.to_owned(),
                data: Arc::from(data),
            },
            crop: [0; 4],
            shadow: None,
            media: None,
        }
    }

    // ===== 純粋な関数 =====

    fn ppr(tp: Option<&Paragraph>, p: &Paragraph) -> Option<String> {
        let mut el = None;
        patch_ppr(&mut el, tp, p);
        el.as_ref().map(xml)
    }

    fn changed(f: impl Fn(&mut Paragraph)) -> Option<String> {
        let mut p = para();
        f(&mut p);
        ppr(Some(&para()), &p)
    }

    #[test]
    fn ppr_new_paragraph_writes_everything() {
        assert_eq!(
            ppr(None, &para()).as_deref(),
            Some(concat!(
                r#"<a:pPr algn="l" marL="0" indent="0">"#,
                r#"<a:lnSpc><a:spcPct val="100000"/></a:lnSpc>"#,
                r#"<a:spcBef><a:spcPts val="0"/></a:spcBef>"#,
                r#"<a:spcAft><a:spcPts val="0"/></a:spcAft>"#,
                "<a:buNone/></a:pPr>"
            ))
        );
        assert_eq!(ppr(Some(&para()), &para()), None);
    }

    #[test]
    fn ppr_writes_only_what_changed() {
        assert_eq!(
            changed(|p| p.align = Align::Center).as_deref(),
            Some(r#"<a:pPr algn="ctr"/>"#)
        );
        let deeper = changed(|p| p.level = 2).unwrap_or_default();
        assert!(
            deeper.starts_with(r#"<a:pPr algn="l" lvl="2" marL="0""#),
            "{deeper}"
        );
        assert_eq!(
            changed(|p| p.line_spacing = 1.5).as_deref(),
            Some(r#"<a:pPr><a:lnSpc><a:spcPct val="150000"/></a:lnSpc></a:pPr>"#)
        );
        assert_eq!(
            changed(|p| p.line_spacing_points = Some(Emu(228_600))).as_deref(),
            Some(r#"<a:pPr><a:lnSpc><a:spcPts val="1800"/></a:lnSpc></a:pPr>"#)
        );
        assert_eq!(
            changed(|p| {
                p.space_before = Emu(7_620);
                p.space_after = Emu(12_700);
            })
            .as_deref(),
            Some(concat!(
                r#"<a:pPr><a:spcBef><a:spcPts val="60"/></a:spcBef>"#,
                r#"<a:spcAft><a:spcPts val="100"/></a:spcAft></a:pPr>"#
            ))
        );
        let numbered = |start_at: u32| {
            changed(move |p| {
                p.bullet = Some(Bullet::AutoNumber {
                    scheme: "arabicPeriod".to_owned(),
                    start_at,
                });
            })
        };
        assert_eq!(
            numbered(3).as_deref(),
            Some(r#"<a:pPr><a:buAutoNum type="arabicPeriod" startAt="3"/></a:pPr>"#)
        );
        assert_eq!(
            numbered(1).as_deref(),
            Some(r#"<a:pPr><a:buAutoNum type="arabicPeriod"/></a:pPr>"#)
        );
    }

    fn body_pr(base: Option<&TextBody>, now: &TextBody, cell: bool) -> String {
        let mut bp = El::new("a:bodyPr");
        patch_body_pr(&mut bp, base, now, cell);
        xml(&bp)
    }

    #[test]
    fn body_pr_new_text_writes_everything() {
        assert_eq!(
            body_pr(None, &body(), false),
            concat!(
                r#"<a:bodyPr lIns="91440" tIns="45720" rIns="91440" bIns="45720" anchor="t" wrap="square">"#,
                "<a:noAutofit/></a:bodyPr>"
            )
        );
        assert_eq!(
            body_pr(None, &body(), true),
            r#"<a:bodyPr wrap="square"><a:noAutofit/></a:bodyPr>"#
        );
        assert_eq!(body_pr(Some(&body()), &body(), false), "<a:bodyPr/>");
    }

    #[test]
    fn body_pr_shrink_scales_in_hundred_thousandths() {
        let shrink = |font_scale: f32, line_spacing_reduction: f32| TextBody {
            autofit: AutoFit::Shrink {
                font_scale,
                line_spacing_reduction,
            },
            ..body()
        };
        assert_eq!(
            body_pr(Some(&body()), &shrink(0.5, 0.2), false),
            r#"<a:bodyPr><a:normAutofit fontScale="50000" lnSpcReduction="20000"/></a:bodyPr>"#
        );
        assert_eq!(
            body_pr(Some(&body()), &shrink(1.0, 0.0), false),
            "<a:bodyPr><a:normAutofit/></a:bodyPr>"
        );
    }

    #[test]
    fn effect_direction_is_in_sixty_thousandths_of_a_degree() {
        let dir = |x: i64, y: i64| -> Option<String> {
            let s = Shadow {
                offset_x: Emu(x),
                offset_y: Emu(y),
                ..shadow100()
            };
            effect_el(Some(&s))
                .child("a:outerShdw")
                .and_then(|o| o.attr("dir"))
                .map(str::to_owned)
        };
        assert_eq!(
            xml(&effect_el(Some(&shadow100()))),
            concat!(
                r#"<a:effectLst><a:outerShdw blurRad="0" dist="100" dir="0" algn="tl" rotWithShape="0">"#,
                r#"<a:srgbClr val="000000"/></a:outerShdw></a:effectLst>"#
            )
        );
        assert_eq!(dir(0, 100).as_deref(), Some("5400000"));
        assert_eq!(dir(0, -100).as_deref(), Some("16200000"));
        assert_eq!(xml(&effect_el(None)), "<a:effectLst/>");
    }

    #[test]
    fn small_helpers() {
        let alt = |inner: &str| {
            parse(&format!(
                "<mc:AlternateContent><mc:Choice/><mc:Fallback>{inner}</mc:Fallback></mc:AlternateContent>"
            ))
        };
        assert!(is_model_shape(&alt("<p:sp/>")));
        assert!(!is_model_shape(&alt("<x:other/>")));
        let r = renamed(&El::new("a:rPr").with("lang", "ja-JP"), "a:endParaRPr");
        assert_eq!(xml(&r), r#"<a:endParaRPr lang="ja-JP"/>"#);
        let mut sp = parse(r#"<p:sp><p:nvSpPr><p:cNvPr id="5" name="N"/></p:nvSpPr></p:sp>"#);
        let c = c_nv_pr(&mut sp).cloned();
        assert_eq!(
            c.as_ref().map(xml).as_deref(),
            Some(r#"<p:cNvPr id="5" name="N"/>"#)
        );
        assert_eq!(
            xml(&spacing_pts("a:spcBef", Emu(1_270))),
            r#"<a:spcBef><a:spcPts val="10"/></a:spcBef>"#
        );
    }

    #[test]
    fn cell_at_counts_only_cells() {
        let tr = parse(r#"<a:tr><a:tc id="a"/><a:tc id="b"/><a:extLst/></a:tr>"#);
        let t = Table {
            rows: vec![TableRow {
                cells: vec![
                    cell(),
                    TableCell {
                        grid_span: 2,
                        ..cell()
                    },
                ],
                ..TableRow::default()
            }],
            ..Table::default()
        };
        let rows = [&tr];
        let (e, c) = cell_at(&rows, &t, 0, 1).unwrap();
        assert_eq!(e.attr("id"), Some("b"));
        assert_eq!(c.grid_span, 2);
        assert!(cell_at(&rows, &t, 0, 2).is_none());
    }

    // ===== Writer を通すもの =====

    #[test]
    fn cell_el_writes_only_what_differs() {
        let (pkg, pres) = load(fixture_bytes());
        let mut w = Writer::new(&pkg, &pres).unwrap();
        let cx = ctx(SLIDE1);
        let fresh = w.cell_el(&cx, None, false, &cell(), false, false).unwrap();
        assert_eq!(
            xml(&fresh),
            concat!(
                "<a:tc><a:txBody>",
                r#"<a:bodyPr wrap="square"><a:noAutofit/></a:bodyPr>"#,
                "<a:lstStyle/><a:p/></a:txBody><a:tcPr/></a:tc>"
            )
        );
        let span = TableCell {
            grid_span: 2,
            row_span: 3,
            ..cell()
        };
        let e = w.cell_el(&cx, None, false, &span, false, false).unwrap();
        assert_eq!(
            e.attrs,
            [
                ("gridSpan".to_owned(), "2".to_owned()),
                ("rowSpan".to_owned(), "3".to_owned())
            ]
        );
        let src = parse(TC);
        let same = w
            .cell_el(&cx, Some((&src, &cell())), true, &cell(), false, false)
            .unwrap();
        assert_eq!(same, src);
    }

    #[test]
    fn write_text_keeps_missing_list_style_missing() {
        let (pkg, pres) = load(fixture_bytes());
        let mut w = Writer::new(&pkg, &pres).unwrap();
        let mut tx = parse("<a:txBody><a:bodyPr/><a:p/></a:txBody>");
        w.write_text(&ctx(SLIDE1), &mut tx, Some(&body()), &body(), false)
            .unwrap();
        assert_eq!(xml(&tx), "<a:txBody><a:bodyPr/><a:p/></a:txBody>");
    }

    fn run(text: &str, props: RunProps) -> Run {
        Run {
            text: text.to_owned(),
            props,
        }
    }

    #[test]
    fn write_text_does_not_copy_format_across_levels() {
        // 深さ0の段落は書式なし（継承で同じ）。深さ1の段落へ足した文字は継承先が違うので写さない
        let (pkg, pres) = load(fixture_bytes());
        let mut w = Writer::new(&pkg, &pres).unwrap();
        let mut tx = parse(
            r#"<p:txBody><a:bodyPr/><a:p/><a:p><a:pPr lvl="1"/><a:endParaRPr sz="1200"/></a:p></p:txBody>"#,
        );
        let props = RunProps {
            size: 1200,
            ..RunProps::default()
        };
        let para = |level| Paragraph {
            level,
            end_props: props.clone(),
            ..Paragraph::default()
        };
        let base = TextBody {
            paragraphs: vec![para(0), para(1)],
            ..default_body()
        };
        let mut now = base.clone();
        now.paragraphs[1].runs.push(Run {
            text: "y".to_owned(),
            props: props.clone(),
        });
        w.write_text(&ctx(SLIDE1), &mut tx, Some(&base), &now, false)
            .unwrap();
        assert!(xml(&tx).contains(r#"<a:r><a:rPr sz="1200"/><a:t>y</a:t></a:r>"#));
    }

    /// 数式（モデルが読まない）とスライド番号・日付を含む段落を直して保存する。
    #[test]
    fn edited_paragraphs_keep_fields_and_unknown_elements() {
        const MATH: &str = r#"<mc:AlternateContent><mc:Choice Requires="a14"><a14:m/></mc:Choice></mc:AlternateContent>"#;
        const NUM: &str = r#"<a:fld id="{1}" type="slidenum"><a:t>3</a:t></a:fld>"#;
        const DATE: &str = r#"<a:fld id="{2}" type="datetime1"><a:rPr lang="ja-JP"/><a:t>2026/12/26</a:t></a:fld>"#;
        let (pkg, pres) = load(fixture_bytes());
        let mut w = Writer::new(&pkg, &pres).unwrap();
        let xml_in = format!(
            "<p:txBody><a:bodyPr/><a:p><a:r><a:t>p.</a:t></a:r>{NUM}{MATH}\
             <a:r><a:t> on </a:t></a:r>{DATE}</a:p><a:p>{MATH}</a:p></p:txBody>"
        );
        let plain = RunProps::default();
        let para = |texts: &[&str]| Paragraph {
            runs: texts.iter().map(|t| run(t, plain.clone())).collect(),
            ..para()
        };
        let base = TextBody {
            paragraphs: vec![para(&["p.", "3", " on ", "2026/12/26"]), para(&[])],
            ..default_body()
        };
        let mut write = |paragraphs: Vec<Paragraph>| {
            let mut tx = parse(&xml_in);
            let now = TextBody {
                paragraphs,
                ..base.clone()
            };
            w.write_text(&ctx(SLIDE1), &mut tx, Some(&base), &now, false)
                .map(|()| xml(&tx))
        };
        // 全部残ったか。順もそのまま
        let check = |out: &str| {
            assert_eq!(out.matches(NUM).count(), 1, "{out}");
            assert_eq!(out.matches(DATE).count(), 1, "{out}");
            assert_eq!(out.matches(MATH).count(), 2, "{out}");
            let at = |s: &str| out.find(s).unwrap();
            assert!(at(NUM) < at(MATH) && at(MATH) < at(DATE), "{out}");
        };
        let [first, second] = [base.paragraphs[0].clone(), base.paragraphs[1].clone()];
        // 文字を足す（編集はラン1つにまとめることもある）
        let typed = para(&["p.3 on 2026/12/26!"]);
        check(&write(vec![typed, second.clone()]).unwrap());
        // 前に段落を足す
        let out = write(vec![para(&["new"]), first.clone(), second.clone()]).unwrap();
        check(&out);
        assert!(
            out.contains(&format!("<a:p>{MATH}</a:p></p:txBody>")),
            "{out}"
        );
        // 途中で Enter
        let out = write(vec![
            para(&["p.3 "]),
            para(&["on 2026/12/26"]),
            second.clone(),
        ])
        .unwrap();
        check(&out);
        // 数式だけの段落を Backspace で消しても数式は残る
        check(&write(vec![first.clone()]).unwrap());
        // フィールドの文字を自分で直したら普通の文字になる
        let out = write(vec![para(&["p.4 on 2026/12/26"]), second.clone()]).unwrap();
        assert!(!out.contains(NUM) && out.contains(DATE), "{out}");
        // フィールドの一部だけ書式を変えても、欄ごと残して保存する
        let mut half = para(&["p.3 on 2026", "/12/26"]);
        half.runs[1].props.bold = true;
        check(&write(vec![half, second]).unwrap());
    }

    #[test]
    fn paragraph_el_copies_format_of_first_run() {
        let (pkg, pres) = load(fixture_bytes());
        let mut w = Writer::new(&pkg, &pres).unwrap();
        let cx = ctx(SLIDE1);
        let raw = parse(
            r#"<a:p><a:r><a:rPr lang="ja-JP"/><a:t>x</a:t></a:r><a:endParaRPr lang="en-US"/></a:p>"#,
        );
        let tp = Paragraph {
            runs: vec![run("x", RunProps::default())],
            ..para()
        };
        let bold = RunProps {
            bold: true,
            ..RunProps::default()
        };
        let p = Paragraph {
            runs: vec![run("y\nz", bold)],
            ..para()
        };
        let out = w
            .paragraph_el(&cx, &p, Some((Some(&raw), &tp)), &[], &Keep::default(), &[])
            .unwrap();
        assert_eq!(
            xml(&out),
            concat!(
                r#"<a:p><a:r><a:rPr lang="ja-JP" b="1"/><a:t>y</a:t></a:r>"#,
                r#"<a:br><a:rPr lang="ja-JP" b="1"/></a:br>"#,
                r#"<a:r><a:rPr lang="ja-JP" b="1"/><a:t>z</a:t></a:r>"#,
                r#"<a:endParaRPr lang="en-US"/></a:p>"#
            )
        );
        // 段落の終わりの書式だけ変えた
        let p = Paragraph {
            end_props: RunProps {
                size: 2400,
                ..RunProps::default()
            },
            ..tp.clone()
        };
        let out = w
            .paragraph_el(&cx, &p, Some((Some(&raw), &tp)), &[], &Keep::default(), &[])
            .unwrap();
        assert_eq!(
            xml(&out),
            concat!(
                r#"<a:p><a:r><a:rPr lang="ja-JP"/><a:t>x</a:t></a:r>"#,
                r#"<a:endParaRPr lang="en-US" sz="2400"/></a:p>"#
            )
        );
    }

    #[test]
    fn paragraph_el_without_raw_compares_with_first_run() {
        let (pkg, pres) = load(fixture_bytes());
        let mut w = Writer::new(&pkg, &pres).unwrap();
        let big = RunProps {
            size: 2400,
            ..RunProps::default()
        };
        let tp = Paragraph {
            runs: vec![run("x", big.clone())],
            ..para()
        };
        let p = Paragraph {
            runs: vec![run("y", RunProps { bold: true, ..big })],
            ..para()
        };
        let out = w
            .paragraph_el(
                &ctx(SLIDE1),
                &p,
                Some((None, &tp)),
                &[],
                &Keep::default(),
                &[],
            )
            .unwrap();
        assert_eq!(
            xml(&out),
            r#"<a:p><a:r><a:rPr b="1"/><a:t>y</a:t></a:r><a:endParaRPr/></a:p>"#
        );
    }

    #[test]
    fn rpr_el_keeps_same_link_and_adds_new_link() {
        let (pkg, pres) = load(fixture_bytes());
        let mut w = Writer::new(&pkg, &pres).unwrap();
        let cx = ctx(SLIDE1);
        let linked = RunProps {
            hyperlink: Some("https://example.com/".to_owned()),
            ..RunProps::default()
        };
        let tpl: RunTpl = (
            Some(parse(
                r#"<a:rPr lang="ja-JP"><a:hlinkClick r:id="rId77"/></a:rPr>"#,
            )),
            Some(linked.clone()),
        );
        let want = RunProps {
            bold: true,
            ..linked.clone()
        };
        let r = w.rpr_el(&cx, "a:rPr", &want, &[], &tpl).unwrap().unwrap();
        assert_eq!(
            xml(&r),
            r#"<a:rPr lang="ja-JP" b="1"><a:hlinkClick r:id="rId77"/></a:rPr>"#
        );
        let r = w
            .rpr_el(&cx, "a:rPr", &linked, &[], &(None, None))
            .unwrap()
            .unwrap();
        let id = r.child("a:hlinkClick").and_then(|h| h.attr("r:id"));
        assert!(id.is_some_and(|id| id.starts_with("rId")));
    }

    fn geometry(w: &mut Writer<'_>, el: &str, b: Option<&Geometry>, n: &Geometry) -> String {
        let mut el = parse(el);
        w.patch_geometry(&ctx(SLIDE1), &mut el, b, n).unwrap();
        xml(&el)
    }

    #[test]
    fn patch_geometry_writes_only_changes() {
        let (pkg, pres) = load(fixture_bytes());
        let mut w = Writer::new(&pkg, &pres).unwrap();
        let rect = Geometry {
            preset: Some("rect".to_owned()),
            ..Geometry::default()
        };
        let base =
            r#"<p:sp><p:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:sp>"#;
        // 新しい図形: 塗り・線・影が無ければ書かない（継承させる）
        assert_eq!(
            geometry(&mut w, "<p:sp><p:spPr/></p:sp>", None, &Geometry::default()),
            base
        );
        let oval = Geometry {
            preset: Some("ellipse".to_owned()),
            ..rect.clone()
        };
        assert_eq!(
            geometry(&mut w, base, Some(&rect), &oval),
            base.replace(r#"prst="rect""#, r#"prst="ellipse""#)
        );
        let adjusted = Geometry {
            adjust: vec![("adj".to_owned(), 5000)],
            ..rect.clone()
        };
        assert_eq!(
            geometry(&mut w, base, Some(&rect), &adjusted),
            base.replace(
                "<a:avLst/>",
                r#"<a:avLst><a:gd name="adj" fmla="val 5000"/></a:avLst>"#
            )
        );
        let shadowed = Geometry {
            shadow: Some(shadow100()),
            ..rect.clone()
        };
        assert_eq!(
            geometry(&mut w, base, Some(&rect), &shadowed),
            base.replace(
                "</p:spPr>",
                &format!("{}</p:spPr>", xml(&effect_el(Some(&shadow100()))))
            )
        );
    }

    fn embed(el: &El) -> Option<String> {
        el.child("p:blipFill")
            .and_then(|b| b.child("a:blip"))
            .and_then(|b| b.attr("r:embed"))
            .map(str::to_owned)
    }

    fn has_effect(el: &El) -> bool {
        el.child("p:spPr")
            .and_then(|s| s.child("a:effectLst"))
            .is_some()
    }

    #[test]
    fn patch_picture_crop_image_and_shadow() {
        let (pkg, pres) = load(fixture_bytes());
        let mut w = Writer::new(&pkg, &pres).unwrap();
        let cx = ctx(SLIDE1);
        let old = pic("/ppt/media/image1.png", b"x");
        // 切り抜きだけ: 画像の関係と影はそのまま
        let mut el = parse(PIC);
        let cropped = Picture {
            shown: None,
            line: None,
            crop: [1000, 0, 2000, 0],
            ..old.clone()
        };
        w.patch_picture(&cx, &mut el, Some(&old), &cropped).unwrap();
        assert_eq!(
            xml(&el),
            PIC.replace(
                "<a:stretch>",
                r#"<a:srcRect l="1000" r="2000"/><a:stretch>"#
            )
        );
        // 画像と影を変えた
        let new = Picture {
            shown: None,
            line: None,
            shadow: Some(shadow100()),
            ..pic("", PNG)
        };
        let mut el = parse(PIC);
        w.patch_picture(&cx, &mut el, Some(&old), &new).unwrap();
        assert!(embed(&el).is_some_and(|id| id != "rId99"));
        assert!(has_effect(&el));
        // 元の無い画像でも影は書く
        let mut el = parse(PIC);
        w.patch_picture(&cx, &mut el, None, &new).unwrap();
        assert!(has_effect(&el));
    }

    #[test]
    fn placeholder_shape_writes_position_only_when_moved() {
        let (pkg, pres) = load(fixture_bytes());
        let mut w = Writer::new(&pkg, &pres).unwrap();
        let cx = ctx(SLIDE1);
        let layout = parse(concat!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="L"/><p:cNvSpPr/>"#,
            r#"<p:nvPr><p:ph type="title" hasCustomPrompt="1"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp>"#
        ));
        let b = shape(
            "S",
            ShapeKind::Geometry(Geometry {
                preset: Some("rect".to_owned()),
                ..Geometry::default()
            }),
        );
        let out = w.placeholder_shape(&cx, &layout, &b, &b).unwrap();
        assert_eq!(
            xml(&out),
            concat!(
                r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="S"/>"#,
                r#"<p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr>"#,
                r#"<p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp>"#
            )
        );
        let moved = Shape {
            transform: Transform {
                rect: Rect {
                    x: Emu(5),
                    ..Rect::default()
                },
                ..Transform::default()
            },
            ..b.clone()
        };
        let out = w.placeholder_shape(&cx, &layout, &b, &moved).unwrap();
        assert_eq!(
            out.child("p:spPr").map(xml).as_deref(),
            Some(r#"<p:spPr><a:xfrm><a:off x="5" y="0"/><a:ext cx="0" cy="0"/></a:xfrm></p:spPr>"#)
        );
    }

    #[test]
    fn patch_shape_group_name_id_and_child_rect() {
        let (pkg, pres) = load(fixture_bytes());
        let mut w = Writer::new(&pkg, &pres).unwrap();
        let src = concat!(
            r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr id="2" name="G"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>"#,
            r#"<p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="10" cy="10"/>"#,
            r#"<a:chOff x="0" y="0"/><a:chExt cx="10" cy="10"/></a:xfrm></p:grpSpPr></p:grpSp>"#
        );
        let r10 = Rect {
            width: Emu(10),
            height: Emu(10),
            ..Rect::default()
        };
        let b = shape(
            "G",
            ShapeKind::Group {
                child_rect: r10,
                children: Vec::new(),
            },
        );
        let s = Shape {
            id: 9,
            name: "G2".to_owned(),
            kind: ShapeKind::Group {
                child_rect: Rect {
                    x: Emu(5),
                    y: Emu(6),
                    width: Emu(7),
                    height: Emu(8),
                },
                children: Vec::new(),
            },
            ..b.clone()
        };
        let mut el = parse(src);
        w.patch_shape(&ctx(SLIDE1), &mut el, &b, &s, false).unwrap();
        assert_eq!(
            xml(&el),
            src.replace(r#"id="2" name="G""#, r#"id="9" name="G2""#)
                .replace(
                    r#"<a:chOff x="0" y="0"/><a:chExt cx="10" cy="10"/>"#,
                    r#"<a:chOff x="5" y="6"/><a:chExt cx="7" cy="8"/>"#
                )
        );
    }

    #[test]
    fn patch_shape_touches_only_what_changed() {
        let (pkg, pres) = load(fixture_bytes());
        let mut w = Writer::new(&pkg, &pres).unwrap();
        let cx = ctx(SLIDE1);
        // 名前だけ変えた図形: 形の要素（p:spPr）が無くても足さない
        let src = r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="S"/></p:nvSpPr></p:sp>"#;
        let b = shape("S", ShapeKind::Geometry(Geometry::default()));
        let s = Shape {
            name: "S2".to_owned(),
            ..b.clone()
        };
        let mut el = parse(src);
        w.patch_shape(&cx, &mut el, &b, &s, false).unwrap();
        assert_eq!(xml(&el), src.replace(r#"name="S""#, r#"name="S2""#));
        // 画像の切り抜き
        let b = shape("P", ShapeKind::Picture(pic("/ppt/media/image1.png", b"x")));
        let s = Shape {
            kind: ShapeKind::Picture(Picture {
                shown: None,
                line: None,
                crop: [1, 0, 0, 0],
                ..pic("/ppt/media/image1.png", b"x")
            }),
            ..b.clone()
        };
        let mut el = parse(PIC);
        w.patch_shape(&cx, &mut el, &b, &s, false).unwrap();
        assert_eq!(
            xml(&el),
            PIC.replace("<a:stretch>", r#"<a:srcRect l="1"/><a:stretch>"#)
        );
        // 表は同じで名前だけ変えた: 表の要素（行の中の空白も）はそのまま
        let b = shape("T", ShapeKind::Table(table(&[100], 1)));
        let s = Shape {
            name: "T2".to_owned(),
            ..b.clone()
        };
        let mut el = frame(&format!(
            "<a:tbl><a:tblGrid><a:gridCol w=\"100\"/></a:tblGrid><a:tr h=\"10\">\n  {TC}\n</a:tr></a:tbl>"
        ));
        let want = xml(&el).replace(r#"name="T""#, r#"name="T2""#);
        w.patch_shape(&cx, &mut el, &b, &s, false).unwrap();
        assert_eq!(xml(&el), want);
    }

    fn frame(tbl: &str) -> El {
        parse(&format!(
            r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="2" name="T"/></p:nvGraphicFramePr><a:graphic><a:graphicData uri="u">{tbl}</a:graphicData></a:graphic></p:graphicFrame>"#
        ))
    }

    fn tbl_of(el: &El) -> Option<&El> {
        el.child("a:graphic")?
            .child("a:graphicData")?
            .child("a:tbl")
    }

    /// 幅 `widths` の列と `rows` 行の表。行・列・セルは元の同じ番号を指す。
    fn table(widths: &[i64], rows: usize) -> Table {
        Table {
            style: None,
            band_row: false,
            first_row: false,
            column_widths: widths.iter().map(|&w| Emu(w)).collect(),
            column_sources: (0..widths.len()).map(|i| u32::try_from(i).ok()).collect(),
            rows: (0..rows)
                .map(|r| TableRow {
                    height: Emu(10),
                    cells: (0..widths.len())
                        .map(|c| TableCell {
                            source: u32::try_from(c).ok(),
                            ..cell()
                        })
                        .collect(),
                    source: u32::try_from(r).ok(),
                })
                .collect(),
        }
    }

    /// 線種だけを変えるときは太さと塗りに触らず、`custDash` は置き換える。
    #[test]
    fn patch_geometry_dash_only_keeps_fill_and_width() {
        let (pkg, pres) = load(fixture_bytes());
        let mut w = Writer::new(&pkg, &pres).unwrap();
        let line = |dash| Geometry {
            line: Some(Line {
                color: Color::BLACK,
                width: Emu(100),
                dash,
            }),
            ..Geometry::default()
        };
        let got = geometry(
            &mut w,
            r#"<p:sp><p:spPr><a:ln><a:gradFill/><a:custDash/><a:round/></a:ln></p:spPr></p:sp>"#,
            Some(&line(Dash::Dash)),
            &line(Dash::Dot),
        );
        assert_eq!(
            got,
            r#"<p:sp><p:spPr><a:ln><a:gradFill/><a:prstDash val="dot"/><a:round/></a:ln></p:spPr></p:sp>"#
        );
    }

    #[test]
    fn patch_table_keeps_unchanged_cells_and_columns() {
        let (pkg, pres) = load(fixture_bytes());
        let mut w = Writer::new(&pkg, &pres).unwrap();
        let tbl = format!(
            r#"<a:tbl><a:tblPr firstRow="1"/><a:tblGrid><a:gridCol w="100"><a:extLst><a:ext uri="c0"/></a:extLst></a:gridCol><a:gridCol w="200"/></a:tblGrid><a:tr h="10">{TC}{TC}</a:tr></a:tbl>"#
        );
        let b = table(&[100, 200], 1);
        let mut n = b.clone();
        n.column_widths[1] = Emu(300);
        n.rows[0].cells[1].fill = Some(Fill::Solid(Color::WHITE));
        let mut el = frame(&tbl);
        w.patch_table(&ctx(SLIDE1), &mut el, Some(&b), &n).unwrap();
        let tc1 = concat!(
            "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p/></a:txBody>",
            r#"<a:tcPr><a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill></a:tcPr></a:tc>"#
        );
        let want = tbl
            .replace(r#"<a:gridCol w="200"/>"#, r#"<a:gridCol w="300"/>"#)
            .replace(&format!("{TC}</a:tr>"), &format!("{tc1}</a:tr>"));
        assert_eq!(tbl_of(&el).map(xml), Some(want));
    }

    #[test]
    fn patch_table_adds_missing_grid_after_tbl_pr() {
        let (pkg, pres) = load(fixture_bytes());
        let mut w = Writer::new(&pkg, &pres).unwrap();
        let t = table(&[100], 1);
        let mut el = frame(&format!(
            r#"<a:tbl><a:tblPr/><a:tr h="10">{TC}</a:tr></a:tbl>"#
        ));
        w.patch_table(&ctx(SLIDE1), &mut el, Some(&t), &t).unwrap();
        assert_eq!(
            tbl_of(&el).map(xml),
            Some(format!(
                r#"<a:tbl><a:tblPr/><a:tblGrid><a:gridCol w="100"/></a:tblGrid><a:tr h="10">{TC}</a:tr></a:tbl>"#
            ))
        );
    }

    #[test]
    fn patch_table_vertical_merge_is_not_horizontal() {
        let (pkg, pres) = load(fixture_bytes());
        let mut w = Writer::new(&pkg, &pres).unwrap();
        let b = table(&[100], 2);
        let mut n = b.clone();
        n.rows[0].cells[0].row_span = 2;
        n.rows[1].cells[0].merged = true;
        let mut el = frame(&format!(
            r#"<a:tbl><a:tblPr/><a:tblGrid><a:gridCol w="100"/></a:tblGrid><a:tr h="10">{TC}</a:tr><a:tr h="10">{TC}</a:tr></a:tbl>"#
        ));
        w.patch_table(&ctx(SLIDE1), &mut el, Some(&b), &n).unwrap();
        let tcs: Vec<&El> = tbl_of(&el)
            .unwrap()
            .els()
            .filter(|e| e.name == "a:tr")
            .filter_map(|r| r.child("a:tc"))
            .collect();
        assert_eq!(tcs.len(), 2);
        assert_eq!(tcs[0].attrs, [("rowSpan".to_owned(), "2".to_owned())]);
        assert_eq!(tcs[1].attrs, [("vMerge".to_owned(), "1".to_owned())]);
    }

    #[test]
    fn patch_table_horizontal_merge_is_not_vertical() {
        let (pkg, pres) = load(fixture_bytes());
        let mut w = Writer::new(&pkg, &pres).unwrap();
        let b = table(&[100, 100], 1);
        let mut n = b.clone();
        n.rows[0].cells[0].grid_span = 2;
        n.rows[0].cells[1].merged = true;
        let mut el = frame(&format!(
            r#"<a:tbl><a:tblPr/><a:tblGrid><a:gridCol w="100"/><a:gridCol w="100"/></a:tblGrid><a:tr h="10">{TC}{TC}</a:tr></a:tbl>"#
        ));
        w.patch_table(&ctx(SLIDE1), &mut el, Some(&b), &n).unwrap();
        let tcs: Vec<&El> = tbl_of(&el)
            .unwrap()
            .child("a:tr")
            .unwrap()
            .els()
            .filter(|e| e.name == "a:tc")
            .collect();
        assert_eq!(tcs.len(), 2);
        assert_eq!(tcs[0].attrs, [("gridSpan".to_owned(), "2".to_owned())]);
        assert_eq!(tcs[1].attrs, [("hMerge".to_owned(), "1".to_owned())]);
    }

    // ===== 図形の並び =====

    fn geo_at(name: &str, part: &str, path: &[u32]) -> Shape {
        Shape {
            source: SourceRef {
                part: part.to_owned(),
                path: path.to_vec(),
            },
            ..shape(name, ShapeKind::Geometry(Geometry::default()))
        }
    }

    fn label(k: &Kid) -> String {
        match k {
            Kid::El(e) => e
                .child("p:nvSpPr")
                .and_then(|n| n.child("p:cNvPr"))
                .and_then(|c| c.attr("name"))
                .unwrap_or(e.name.as_str())
                .to_owned(),
            Kid::Raw(_) => "raw".to_owned(),
        }
    }

    /// slide1 の木に見立てた並びを組み立て直す。`target` が空なら同じ部品へ書く。
    fn tree(target: &str) -> Vec<Kid> {
        let (pkg, pres) = load(fixture_bytes());
        let part = pres.slides[0].source.part.clone();
        let mut w = Writer::new(&pkg, &pres).unwrap();
        let orig = parse(concat!(
            "<p:spTree><p:nvGrpSpPr/><p:grpSpPr/><x:k1/><x:k2/><x:k3/><x:k4/>",
            "<p:sp/><x:k5/><p:sp/><x:k6/></p:spTree>"
        ));
        let shapes = [
            geo_at("O", "/ppt/slides/other.xml", &[0, 0, 9]),
            geo_at("A", &part, &[0, 0, 6]),
            geo_at("B", &part, &[0, 0, 8]),
        ];
        let target = if target.is_empty() {
            part.clone()
        } else {
            target.to_owned()
        };
        w.rebuild_tree(&ctx(&target), &orig, &part, &[0, 0], &shapes)
            .unwrap()
    }

    const TREE: [&str; 11] = [
        "p:nvGrpSpPr",
        "p:grpSpPr",
        "x:k1",
        "x:k2",
        "x:k3",
        "x:k4",
        "O",
        "A",
        "x:k5",
        "B",
        "x:k6",
    ];

    fn kept<'k>(kids: &'k [Kid], name: &str) -> Option<&'k El> {
        kids.iter().find_map(|k| match k {
            Kid::El(e) if e.name == name => Some(e),
            _ => None,
        })
    }

    #[test]
    fn rebuild_tree_keeps_unknown_elements_in_place() {
        let kids = tree("");
        assert_eq!(kids.iter().map(label).collect::<Vec<_>>(), TREE);
        // 同じ部品へ書くときは写さない（名前空間を足さない）
        assert!(kept(&kids, "x:k5").is_some_and(|e| e.attrs.is_empty()));
    }

    #[test]
    fn rebuild_tree_from_another_part_declares_namespaces() {
        let kids = tree("/ppt/slides/slide9.xml");
        assert_eq!(kids.iter().map(label).collect::<Vec<_>>(), TREE);
        assert!(kept(&kids, "x:k5").is_some_and(|e| e.attr("xmlns:a").is_some()));
    }

    fn sp_xml(id: u32, name: &str) -> String {
        format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="{name}"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="10" cy="10"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:sp>"#
        )
    }

    fn alt_xml(id: u32, name: &str) -> String {
        let s = sp_xml(id, name);
        format!(
            r#"<mc:AlternateContent><mc:Choice Requires="a">{s}</mc:Choice><mc:Fallback>{s}</mc:Fallback></mc:AlternateContent>"#
        )
    }

    /// プレースホルダ（p:style つき）と、Fallback に図形のある AlternateContent 2つのスライド。
    fn alt_slide() -> String {
        format!(
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
                r#"<p:sld xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" "#,
                r#"xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" "#,
                r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" "#,
                r#"xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006">"#,
                r#"<p:cSld><p:spTree xmlns:x="urn:ppew-test">"#,
                r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>"#,
                r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="PH"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr>"#,
                r#"<p:spPr><a:xfrm><a:off x="1" y="2"/><a:ext cx="3" cy="4"/></a:xfrm></p:spPr>"#,
                r#"<p:style><a:fontRef idx="minor"/></p:style></p:sp>"#,
                "{}{}",
                "</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"
            ),
            alt_xml(3, "A"),
            alt_xml(4, "B")
        )
    }

    #[test]
    fn shape_el_copies_alternate_content_once() {
        let (pkg, pres) = load(with_slide2(&alt_slide()));
        let slide = pres
            .slides
            .iter()
            .find(|s| s.source.part.ends_with("slide2.xml"))
            .unwrap();
        let by = |n: &str| slide.shapes.iter().find(|s| s.name == n).unwrap();
        for target in [slide.source.part.as_str(), "/ppt/slides/slide9.xml"] {
            let mut w = Writer::new(&pkg, &pres).unwrap();
            let cx = ctx(target);
            let mut done = HashSet::new();
            let a = w.shape_el(&cx, by("A"), &mut done).unwrap().unwrap();
            assert!(w.shape_el(&cx, by("A"), &mut done).unwrap().is_none());
            let b = w.shape_el(&cx, by("B"), &mut done).unwrap().unwrap();
            for (el, id, name) in [(&a, 3, "A"), (&b, 4, "B")] {
                if target == slide.source.part {
                    assert_eq!(*el, parse(&alt_xml(id, name)));
                } else {
                    // 別の部品へ写すときは祖先（p:spTree まで）の名前空間宣言を足す
                    assert_eq!(el.name, "mc:AlternateContent");
                    assert_eq!(el.attr("xmlns:x"), Some("urn:ppew-test"));
                    assert_eq!(el.kids, parse(&alt_xml(id, name)).kids);
                }
            }
        }
    }

    #[test]
    fn shape_el_copies_slide_placeholder_as_is() {
        let (pkg, pres) = load(with_slide2(&alt_slide()));
        let slide = pres
            .slides
            .iter()
            .find(|s| s.source.part.ends_with("slide2.xml"))
            .unwrap();
        let ph = slide.shapes.iter().find(|s| s.name == "PH").unwrap();
        let mut w = Writer::new(&pkg, &pres).unwrap();
        let src = w
            .doc(&slide.source.part)
            .unwrap()
            .root
            .at(&ph.source.path)
            .cloned()
            .unwrap();
        let out = w
            .shape_el(&ctx(&slide.source.part), ph, &mut HashSet::new())
            .unwrap()
            .unwrap();
        assert!(out.child("p:style").is_some());
        assert_eq!(out, src);
    }

    /// 蛍光・上付き・取り消し線・字間・知らない属性と要素は、ランがモデル上で1つにつながっても
    /// 触っていない字に残る。保存して開き直して XML を見る。
    #[test]
    fn unmodeled_run_format_survives_edits() {
        use ppew_core::edit::{Format, History, Op, ShapeAddr, TextPos, TextTarget, format_op};
        const HL: &str = r#"<a:highlight><a:srgbClr val="FFFF00"/></a:highlight>"#;
        let specials = [
            format!("<a:rPr>{HL}</a:rPr>"),
            r#"<a:rPr baseline="30000"/>"#.to_owned(),
            r#"<a:rPr strike="sngStrike"/>"#.to_owned(),
            r#"<a:rPr spc="300" x="1"/>"#.to_owned(),
        ];
        let runs: String = specials
            .iter()
            .zip(["H", "U", "S", "K"])
            .map(|(rpr, c)| format!("<a:r><a:t>a</a:t></a:r><a:r>{rpr}<a:t>{c}</a:t></a:r>"))
            .collect();
        let slide = alt_slide().replacen(
            "</p:spTree>",
            &format!(
                r#"<p:sp><p:nvSpPr><p:cNvPr id="9" name="T"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="10" cy="10"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:p>{runs}</a:p></p:txBody></p:sp></p:spTree>"#
            ),
            1,
        );
        let (pkg, base) = load(with_slide2(&slide));
        let (si, hi) = base
            .slides
            .iter()
            .enumerate()
            .find_map(|(si, s)| Some((si, s.shapes.iter().position(|x| x.name == "T")?)))
            .unwrap();
        let target = TextTarget {
            shape: ShapeAddr::top(si, hi),
            cell: None,
        };
        // "aHaUaSaK"
        let at = |offset| TextPos {
            paragraph: 0,
            offset,
        };
        let save = |pres: &Presentation| {
            let out = crate::save_presentation_to_vec(&pkg, &base, pres).unwrap();
            let (pkg, _) = load(out);
            let xml = pkg.read_part("/ppt/slides/slide2.xml").unwrap();
            String::from_utf8(xml).unwrap()
        };
        let kept = |xml: &str, chars: [&str; 4]| {
            for (rpr, c) in specials.iter().zip(chars) {
                // 後ろに書式（太字・大きさ）が足されてもよい
                let attrs = rpr.trim_start_matches("<a:rPr").split(['/', '>']).next();
                let found = xml.split("<a:r>").any(|r| {
                    r.contains(&format!("<a:t>{c}</a:t>"))
                        && r.contains(attrs.unwrap().trim())
                        && (!rpr.contains(HL) || r.contains(HL))
                });
                assert!(found, "{c} {rpr}: {xml}");
            }
        };
        let edit = |op: Op| {
            let mut pres = base.clone();
            History::new().apply(&mut pres, op).unwrap();
            save(&pres)
        };
        // 特別な字のすぐ後ろに1文字打つ
        for offset in [2, 4, 6, 8] {
            let xml = edit(Op::InsertText {
                target: target.clone(),
                paragraph: 0,
                offset,
                text: "z".to_owned(),
            });
            let mut texts = ["H", "U", "S", "K"].map(str::to_owned);
            texts[offset / 2 - 1].push('z');
            kept(&xml, texts.each_ref().map(String::as_str));
        }
        // 1文字だけ太字
        let bold = format_op(&base, &target, at(0), at(1), &Format::Bold(true)).unwrap();
        let xml = edit(bold);
        kept(&xml, ["H", "U", "S", "K"]);
        assert_eq!(xml.matches(r#"b="1""#).count(), 1, "{xml}");
        // 箱ごと大きくする
        let big = format_op(&base, &target, at(0), at(8), &Format::Size(4000)).unwrap();
        let xml = edit(big);
        kept(&xml, ["H", "U", "S", "K"]);
        assert_eq!(xml.matches(r#"baseline="30000""#).count(), 1, "{xml}");
    }
}

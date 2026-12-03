//! 図形・文字・表の XML（M4-T01）。元の要素を写し、資料モデルの値が元と違う所だけを書き換える。
//! 元の無いもの（新しく足した図形・行・列・段落）は資料モデルから書く。

use std::collections::HashSet;

use ppew_core::edit::cell_owner;
use ppew_core::model::{
    Align, AutoFit, Bullet, Color, Emu, Fill, Geometry, Line, Paragraph, Picture, RunProps, Shadow,
    Shape, ShapeKind, Table, TableCell, TextBody, Transform, VerticalAnchor,
};
use ppew_core::package::part_key;

use super::new_chart::{REL_CHART, chart_frame};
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
const PPR_ORDER: &[&str] = &[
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

fn run_kids(p: &El) -> Vec<&El> {
    p.els()
        .filter(|e| matches!(e.name.as_str(), "a:r" | "a:fld" | "a:br"))
        .collect()
}

fn flag(on: bool) -> Option<String> {
    on.then(|| "1".to_owned())
}

fn c_nv_pr(el: &mut El) -> Option<&mut El> {
    el.els_mut()
        .find(|e| e.name.starts_with("p:nv"))
        .and_then(|nv| nv.child_mut("p:cNvPr"))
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

fn line_el(name: &str, line: Option<&Line>) -> El {
    match line {
        Some(l) => El::new(name).with("w", l.width.0).child_el(solid(l.color)),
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
        line_spacing: 1.0,
        ..Paragraph::default()
    };
    let fresh = tp.is_none();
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
                && s.source.path.len() > n
                && s.source.path.get(..n) == Some(path);
            if same {
                s.source.path.get(n).and_then(|&i| usize::try_from(i).ok())
            } else {
                None
            }
        };
        let cross = part_key(part) != part_key(&ctx.target);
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
            return self.placeholder_shape(ctx, src, b, s).map(Some);
        }
        let ancestors: Vec<&El> = (0..path.len())
            .filter_map(|i| doc.root.at(path.get(..i)?))
            .collect();
        let cross = part_key(&s.source.part) != part_key(&ctx.target);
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
        if std::mem::discriminant(&b.kind) != std::mem::discriminant(&s.kind) {
            return self.fresh_shape(ctx, s).map(Some);
        }
        let mut el = src.clone();
        if cross {
            self.remap(ctx, &s.source.part, &mut el, Some(s), &ancestors)?;
        }
        if s != b {
            self.patch_shape(ctx, &mut el, b, s, cross)?;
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
                let mut el = El::new("p:sp")
                    .child_el(
                        El::new("p:nvSpPr")
                            .child_el(c_nv)
                            .child_el(El::new("p:cNvSpPr"))
                            .child_el(nv_pr),
                    )
                    .child_el(El::new("p:spPr"));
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
                                        .child_el(
                                            El::new("a:tblPr")
                                                .with("firstRow", 1)
                                                .with("bandRow", 1),
                                        )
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
        if b.is_none_or(|b| b.line != n.line) && (b.is_some() || n.line.is_some()) {
            let ln = sp_pr.ensure("a:ln", SPPR_ORDER);
            match &n.line {
                Some(l) => {
                    ln.set("w", Some(l.width.0.to_string()));
                    ln.put(FILLS, Some(solid(l.color)), LN_ORDER);
                }
                None => ln.put(FILLS, Some(El::new("a:noFill")), LN_ORDER),
            }
        }
        if b.is_none_or(|b| b.shadow != n.shadow) && (b.is_some() || n.shadow.is_some()) {
            sp_pr.put(
                &["a:effectLst", "a:effectDag"],
                Some(effect_el(n.shadow.as_ref())),
                SPPR_ORDER,
            );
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
        // 同じ書式の元の `a:rPr` を探すための一覧（同じ文字の中だけ。継承の元が同じなので）
        let mut pool: Vec<(Option<El>, RunProps)> = Vec::new();
        for (j, p) in base.map_or(&[][..], |b| &b.paragraphs).iter().enumerate() {
            match orig_ps.get(j) {
                Some(raw) => {
                    for (r, kid) in p.runs.iter().zip(run_kids(raw)) {
                        pool.push((kid.child("a:rPr").cloned(), r.props.clone()));
                    }
                    pool.push((raw.child("a:endParaRPr").cloned(), p.end_props.clone()));
                }
                None => pool.push((None, p.end_props.clone())),
            }
        }
        let mut new_ps = Vec::new();
        for (j, p) in now.paragraphs.iter().enumerate() {
            let bp = base.and_then(|b| b.paragraphs.get(j));
            if let (Some(bp), Some(raw)) = (bp, orig_ps.get(j))
                && bp == p
            {
                new_ps.push(raw.clone());
                continue;
            }
            let tpl = base.and_then(|b| {
                let t = j.min(b.paragraphs.len().checked_sub(1)?);
                Some((orig_ps.get(t), b.paragraphs.get(t)?))
            });
            new_ps.push(self.paragraph_el(ctx, p, tpl, &pool)?);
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
        let end_tpl: RunTpl = (
            raw.and_then(|r| r.child("a:endParaRPr")).cloned(),
            tp.map(|t| t.end_props.clone()),
        );
        let run_tpl: RunTpl = match (tkids.first(), tp.and_then(|t| t.runs.first())) {
            (Some(k), Some(r)) => (k.child("a:rPr").cloned(), Some(r.props.clone())),
            (None, Some(r)) => (None, Some(r.props.clone())),
            _ => end_tpl.clone(),
        };
        for (k, run) in p.runs.iter().enumerate() {
            if let (Some(tp), Some(kid)) = (tp, tkids.get(k))
                && tp.runs.get(k) == Some(run)
            {
                el.kids.push(Kid::El((*kid).clone()));
                continue;
            }
            let rpr = self.rpr_el(ctx, "a:rPr", &run.props, pool, &run_tpl)?;
            for (i, seg) in run.text.split('\n').enumerate() {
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
        }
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
        if differs(&|t| t.hyperlink == want.hyperlink) && (t.is_some() || want.hyperlink.is_some())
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

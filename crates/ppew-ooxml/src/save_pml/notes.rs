//! ノート（`notesSlide`）の保存（M7-T02・AC-040・AC-043）。
//!
//! - 開いた時と違うスライドのノートだけを書く。元の部品があればその木を写し、本文のプレースホルダの
//!   文字だけを書き換える（理解しない要素・属性は残す）。
//! - ノートの無いスライドに足すときは新しい部品 `/ppt/notesSlides/notesSlideN.xml` を作り、スライド ↔ ノート・
//!   ノート → ノートマスターの関係と `[Content_Types].xml` の Override を足す。複製したスライド（D-013）は
//!   写し元のスライドのノートの部品を写して使う（ノートの部品はスライドごとに1つで、共有できないため）。
//! - ノートマスターが無ければ最小のものを新しい部品として作る（D-020 の TBD-010 = A）。テーマは最初の
//!   スライドマスターのテーマを写し、`presentation.xml` に `p:notesMasterIdLst` を足す。
//! - ノートを `None` にしたら、スライドからノートへの関係を外す。辿れなくなったノートの部品と Override は
//!   `collect_garbage` が消す（スライドを消したときと同じ形。ノートの関係は ECMA-376 で任意で、ノートの無い
//!   スライドは PowerPoint もノートの部品を持たない）。空のノートを残すと、読み直したときに「空のノートが
//!   ある」になり `None` に戻らないため。

use ppew_core::model::{Emu, Slide, TextBody};
use ppew_core::package::part_key;

use super::shape::SP_ORDER;
use super::{
    CSLD_ORDER, Ctx, PRES_ORDER, PROLOG, REL_SLIDE, Writer, ensure_ns, minimal_tree_header,
    same_els, unique_ids,
};
use crate::raw::{Doc, El, Kid};
use crate::{SaveError, pml};

const REL_BASE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const CT_NOTES_SLIDE: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml";
const CT_NOTES_MASTER: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.notesMaster+xml";
const NOTES_ORDER: &[&str] = &["p:cSld", "p:clrMapOvr", "p:extLst"];
const NS_DECL: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
const GRP_HEADER: &str = r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>"#;
/// PowerPoint の既定のノートの大きさ（縦置き 7.5 x 10 インチ）。
const NOTES_SZ: (i64, i64) = (6_858_000, 9_144_000);

fn rel_type(local: &str) -> String {
    format!("{REL_BASE}/{local}")
}

impl<'a> Writer<'a> {
    /// スライド `part` のノートを `now` にする。`base` は同じ部品の開いた時のスライド（新しいスライドは
    /// `None`）、`tpl` は写し元のスライド（複製の元）。
    pub(super) fn write_notes(
        &mut self,
        part: &str,
        now: Option<&TextBody>,
        base: Option<&'a Slide>,
        tpl: Option<&'a Slide>,
    ) -> Result<(), SaveError> {
        let existing = match base {
            Some(b) if b.notes.as_ref() == now => return Ok(()),
            Some(_) => self.notes_rel(part)?,
            None => None,
        };
        let Some(now) = now else {
            if let Some((id, _)) = existing {
                self.rels_doc(part)?.remove(&id);
            }
            return Ok(());
        };
        // (部品名, 元の木, 写す木, 写した木の文字の資料モデル)
        let (target, orig, mut root, mut text_base) = match existing {
            Some((_, np)) => match self.doc_or_none(&np)? {
                // 開いた時に読めなかった（予算切れなど）本文を書き直すと元の段落を全部失う（AC-011）
                Some(d) if base.is_some_and(|b| b.notes.is_none()) && has_body_text(&d.root) => {
                    return Err(SaveError::Unsupported(NOTES_UNREAD));
                }
                Some(d) => {
                    let root = self.clone_root(&d)?;
                    (np, Some(d), root, base.and_then(|b| b.notes.as_ref()))
                }
                // 読めなかったノート（開いた時に None にしたもの）は新しく書き直す
                None => (np, None, minimal_notes()?, None),
            },
            None => {
                let name = self.new_part_name("/ppt/notesSlides/", "notesSlide", ".xml");
                self.add_part(&name, Vec::new(), Some(CT_NOTES_SLIDE))?;
                self.add_internal_rel(part, &rel_type("notesSlide"), &name)?;
                self.add_internal_rel(&name, REL_SLIDE, part)?;
                let master = self.notes_master()?;
                self.add_internal_rel(&name, &rel_type("notesMaster"), &master)?;
                let copied = match tpl.filter(|t| t.notes.is_some()) {
                    Some(t) => self.copy_notes_of(&t.source.part, &name)?,
                    None => None,
                };
                match copied {
                    Some(root) => (name, None, root, tpl.and_then(|t| t.notes.as_ref())),
                    None => (name, None, minimal_notes()?, None),
                }
            }
        };
        ensure_ns(&mut root)?;
        let ctx = Ctx {
            target: target.clone(),
            root_ns: root
                .attrs
                .iter()
                .filter(|(k, _)| k.starts_with("xmlns"))
                .cloned()
                .collect(),
        };
        let tree = root
            .ensure("p:cSld", NOTES_ORDER)
            .ensure("p:spTree", CSLD_ORDER);
        if tree.child("p:nvGrpSpPr").is_none() {
            let mut kids = minimal_tree_header();
            kids.append(&mut tree.kids);
            tree.kids = kids;
        }
        let at = match tree
            .kids
            .iter()
            .position(|k| matches!(k, Kid::El(e) if is_body(e)))
        {
            Some(i) => i,
            None => {
                text_base = None;
                tree.kids.push(Kid::El(body_sp()?));
                unique_ids(tree);
                tree.kids.len() - 1
            }
        };
        let Some(Kid::El(sp)) = tree.kids.get_mut(at) else {
            return Err(SaveError::Broken);
        };
        if sp.child("p:txBody").is_none() {
            text_base = None;
        }
        // 新しく書く本文は、ノートマスターから継承する値と同じ書式を書かない（読み直すと同じ文字に戻る）
        let inherited = match text_base {
            Some(_) => None,
            None => self.notes_inherited(&target)?,
        };
        let text_base = text_base.or(inherited.as_ref());
        let tx = sp.ensure("p:txBody", SP_ORDER);
        self.write_text(&ctx, tx, text_base, now, false)?;
        if let Some(d) = &orig
            && same_els(&d.root, &root)
        {
            return Ok(());
        }
        let prolog = orig
            .as_ref()
            .map_or_else(|| PROLOG.to_vec(), |d| d.prolog.clone());
        self.out.insert(target, Doc { prolog, root }.to_bytes());
        Ok(())
    }

    /// 部品 `part` の関係のうち最初の内部の `ty`（末尾 `/notesSlide` など）の (Id, 部品名)。
    fn internal_rel_of(
        &mut self,
        part: &str,
        suffix: &str,
    ) -> Result<Option<(String, String)>, SaveError> {
        let rels = self.rels_doc(part)?;
        Ok(rels.internal_targets().into_iter().find(|(id, _)| {
            rels.get(id)
                .is_some_and(|r| r.ty.ends_with(suffix) && !r.external)
        }))
    }

    /// スライド `part` のノートの部品（元のパッケージにあるもの）。
    fn notes_rel(&mut self, part: &str) -> Result<Option<(String, String)>, SaveError> {
        let found = self.internal_rel_of(part, "/notesSlide")?;
        Ok(found.filter(|(_, t)| self.pkg.contains(t)))
    }

    /// スライド `src` のノートの部品を、新しいノートの部品 `name` 用に写した木（関係は付け替える）。
    /// 写し元のノートが無い・読めなければ `None`。
    fn copy_notes_of(&mut self, src: &str, name: &str) -> Result<Option<El>, SaveError> {
        let Some((_, np)) = self.notes_rel(src)? else {
            return Ok(None);
        };
        let Some(doc) = self.doc_or_none(&np)? else {
            return Ok(None);
        };
        let mut root = self.clone_root(&doc)?;
        let ctx = Ctx {
            target: name.to_owned(),
            root_ns: Vec::new(),
        };
        self.remap(&ctx, &np, &mut root, None, &[])?;
        Ok(Some(root))
    }

    /// ノートの部品 `notes` の本文が継承する書式（`pml::notes_inherited`）。ノートマスターが読めなければ `None`
    /// （そのときは書式を全部書く）。
    fn notes_inherited(&mut self, notes: &str) -> Result<Option<TextBody>, SaveError> {
        let Some((_, master)) = self.internal_rel_of(notes, "/notesMaster")? else {
            return Ok(None);
        };
        // 木は保存の予算から引き、使い終えたら戻す（関係を引く `&mut self` の後に読む）
        let in_pkg = self.pkg.contains(&master);
        let theme = if in_pkg {
            self.internal_rel_of(&master, "/theme")
        } else {
            // このとき作った最小のノートマスター。テーマは写し元の最初のスライドマスターのもの
            let main = self.main_part()?;
            match self.internal_rel_of(&main, "/slideMaster")? {
                Some((_, m)) => self.internal_rel_of(&m, "/theme"),
                None => Ok(None),
            }
        };
        let root = if in_pkg {
            self.budget.read(self.pkg, &master)
        } else {
            self.budget
                .parse(&minimal_notes_master(self.base.slide_size))
        };
        // 壊れたマスター・テーマなら書式を全部書く（保存は止めない。読み込みの側で警告済み）。
        // 予算切れは保存を断る（黙って書式を全部書くと、読み直した時に違う資料になる）
        let root = match root {
            Ok(r) => r,
            Err(e) => return too_large(e).map(|()| None),
        };
        let (root, _charge) = root.split();
        let Some((_, t)) = theme? else {
            return Ok(None);
        };
        match pml::notes_inherited(self.pkg, &self.budget, root, &t) {
            Ok(body) => Ok(body),
            Err(e) => too_large(e).map(|()| None),
        }
    }

    /// ノートマスターの部品名。無ければ最小のノートマスターを作る（D-020 の TBD-010 = A）。
    fn notes_master(&mut self) -> Result<String, SaveError> {
        let main = self.main_part()?;
        if let Some((_, t)) = self.internal_rel_of(&main, "/notesMaster")?
            && (self.pkg.contains(&t) || self.new_parts.contains(&part_key(&t)))
        {
            return Ok(t);
        }
        // ノートマスターは自分のテーマの関係が要る。最初のスライドマスターのテーマを写す
        let theme = match self.internal_rel_of(&main, "/slideMaster")? {
            Some((_, m)) => self.internal_rel_of(&m, "/theme")?,
            None => None,
        };
        let Some((_, theme)) = theme.filter(|(_, t)| self.pkg.contains(t)) else {
            return Err(SaveError::Unsupported(
                "テーマの無い資料にはノートを足せません",
            ));
        };
        let bytes = self.pkg.read_part(&theme).map_err(|_| SaveError::Broken)?;
        let theme = self.copy_part_with_rels(&theme, bytes)?;
        let name = self.new_part_name("/ppt/notesMasters/", "notesMaster", ".xml");
        let master = minimal_notes_master(self.base.slide_size);
        self.add_part(&name, master, Some(CT_NOTES_MASTER))?;
        self.add_internal_rel(&name, &rel_type("theme"), &theme)?;
        let rid = self.add_internal_rel(&main, &rel_type("notesMaster"), &name)?;
        let mut doc = self.current_doc(&main)?;
        let cost = doc.cost();
        let list =
            El::new("p:notesMasterIdLst").child_el(El::new("p:notesMasterId").with("r:id", &rid));
        doc.root
            .put(&["p:notesMasterIdLst"], Some(list), PRES_ORDER);
        if doc.root.child("p:notesSz").is_none() {
            let sz = El::new("p:notesSz")
                .with("cx", NOTES_SZ.0)
                .with("cy", NOTES_SZ.1);
            doc.root.put(&["p:notesSz"], Some(sz), PRES_ORDER);
        }
        self.out.insert(main, doc.to_bytes());
        self.budget.give(cost);
        Ok(name)
    }
}

/// 開いた時に読めなかったノートの本文は書き直さない（[`Writer::write_notes`]）。
const NOTES_UNREAD: &str =
    "このスライドのノートは開いた時に読めなかったため、ノートを変えて保存できません";

/// 予算切れ（`PartTooLarge`）なら保存を断る `Err`、それ以外の読めない部品は `Ok`（呼び手が代わりを使う）。
fn too_large(e: crate::LoadError) -> Result<(), SaveError> {
    match e {
        crate::LoadError::Open(ppew_core::package::OpenError::PartTooLarge) => {
            Err(SaveError::Unsupported(crate::raw::TOO_LARGE))
        }
        _ => Ok(()),
    }
}

/// ノートの木に、文字を持つ本文のプレースホルダがあるか。
fn has_body_text(root: &El) -> bool {
    root.child("p:cSld")
        .and_then(|c| c.child("p:spTree"))
        .is_some_and(|t| {
            t.kids
                .iter()
                .any(|k| matches!(k, Kid::El(e) if is_body(e) && e.child("p:txBody").is_some()))
        })
}

/// 本文のプレースホルダ（`p:ph type="body"`）の `p:sp` か。
fn is_body(e: &El) -> bool {
    e.name == "p:sp"
        && e.child("p:nvSpPr")
            .and_then(|n| n.child("p:nvPr"))
            .and_then(|n| n.child("p:ph"))
            .is_some_and(|ph| ph.attr("type") == Some("body"))
}

fn parse(xml: &str) -> Result<El, SaveError> {
    Ok(Doc::parse(xml.as_bytes())?.root)
}

/// 新しいノートの部品（PowerPoint が作るものと同じく、スライドの縮小図と本文のプレースホルダ）。
fn minimal_notes() -> Result<El, SaveError> {
    parse(&format!(
        r#"<p:notes {NS_DECL}><p:cSld><p:spTree>{GRP_HEADER}<p:sp><p:nvSpPr><p:cNvPr id="2" name="Slide Image Placeholder 1"/><p:cNvSpPr><a:spLocks noGrp="1" noRot="1" noChangeAspect="1"/></p:cNvSpPr><p:nvPr><p:ph type="sldImg"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>"#
    ))
}

/// 本文のプレースホルダ（位置はノートマスターから継承する）。
fn body_sp() -> Result<El, SaveError> {
    parse(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="3" name="Notes Placeholder 2"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph type="body" idx="1"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp>"#,
    )
}

/// 縮小図の枠（ノートの上の 5486400 x 3429000 の箱に、スライドの縦横比で収めて中央に置く。4:3 は
/// PowerPoint の既定と同じ位置）。(x, y, cx, cy)。
fn slide_image_frame((cx, cy): (Emu, Emu)) -> (i64, i64, i64, i64) {
    const BOX: (i64, i64, i64, i64) = (685_800, 685_800, 5_486_400, 3_429_000);
    let (sw, sh) = (i128::from(cx.0), i128::from(cy.0));
    if sw <= 0 || sh <= 0 {
        return BOX;
    }
    let (bw, bh) = (i128::from(BOX.2), i128::from(BOX.3));
    let (w, h) = if sw * bh >= sh * bw {
        (bw, bw * sh / sw)
    } else {
        (bh * sw / sh, bh)
    };
    // w <= bw・h <= bh なので i64 に収まる
    let (w, h) = (
        i64::try_from(w).unwrap_or(BOX.2),
        i64::try_from(h).unwrap_or(BOX.3),
    );
    (BOX.0 + (BOX.2 - w) / 2, BOX.1 + (BOX.3 - h) / 2, w, h)
}

/// 最小のノートマスター（スライドの縮小図・本文のプレースホルダ・`p:notesStyle`）。縮小図の枠は
/// スライドの大きさ `slide_size` の縦横比に合わせる。
pub(crate) fn minimal_notes_master(slide_size: (Emu, Emu)) -> Vec<u8> {
    let (x, y, w, h) = slide_image_frame(slide_size);
    let levels: String = (1..=9)
        .map(|i| {
            format!(
                r#"<a:lvl{i}pPr marL="{}" algn="l" defTabSz="914400" rtl="0" eaLnBrk="1" latinLnBrk="0" hangingPunct="1"><a:defRPr sz="1200" kern="1200"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/><a:cs typeface="+mn-cs"/></a:defRPr></a:lvl{i}pPr>"#,
                (i - 1) * 457_200
            )
        })
        .collect();
    let body = r#"<a:bodyPr vert="horz" lIns="91440" tIns="45720" rIns="91440" bIns="45720" rtlCol="0"/><a:lstStyle/>"#;
    let mut out = PROLOG.to_vec();
    out.extend(format!(
            r#"<p:notesMaster {NS_DECL}><p:cSld><p:bg><p:bgRef idx="1001"><a:schemeClr val="bg1"/></p:bgRef></p:bg><p:spTree>{GRP_HEADER}<p:sp><p:nvSpPr><p:cNvPr id="2" name="Slide Image Placeholder 1"/><p:cNvSpPr><a:spLocks noGrp="1" noRot="1" noChangeAspect="1"/></p:cNvSpPr><p:nvPr><p:ph type="sldImg" idx="2"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/><a:ln w="12700"><a:solidFill><a:prstClr val="black"/></a:solidFill></a:ln></p:spPr><p:txBody>{body}<a:p><a:endParaRPr lang="en-US"/></a:p></p:txBody></p:sp><p:sp><p:nvSpPr><p:cNvPr id="3" name="Notes Placeholder 2"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph type="body" sz="quarter" idx="3"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="685800" y="4400550"/><a:ext cx="5486400" cy="3600450"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody>{body}<a:p><a:endParaRPr lang="en-US"/></a:p></p:txBody></p:sp></p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:notesStyle>{levels}</p:notesStyle></p:notesMaster>"#
    ).bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_parts_parse() {
        let master =
            Doc::parse(&minimal_notes_master((Emu(12_192_000), Emu(6_858_000)))).map(|d| d.root);
        assert!(
            master
                .as_ref()
                .is_ok_and(|m| m.child("p:notesStyle").is_some())
        );
        let notes = minimal_notes();
        assert!(notes.is_ok_and(|n| n.name == "p:notes"));
        let body = body_sp();
        assert!(body.as_ref().is_ok_and(is_body));
        assert!(body.is_ok_and(|b| b.attrs.is_empty()));
    }

    /// L-2（5s27）: ノートマスター・テーマの木が保存の予算に入らなければ、書式を黙って全部書かずに断る。
    #[test]
    fn notes_inherited_budget_overflow_is_an_error() {
        use crate::xml::Budget;
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/notes.pptx"
        );
        let bytes = std::fs::read(path).unwrap(); // allow-compliance
        let pkg =
            ppew_core::package::open_package_bytes(bytes, &ppew_core::package::Limits::default())
                .unwrap(); // allow-compliance
        let base = crate::load_presentation(&pkg).unwrap(); // allow-compliance
        let notes = "/ppt/notesSlides/notesSlide1.xml";
        let mut w = Writer::new(&pkg, &base).unwrap(); // allow-compliance
        // 関係の表を先に読んでおき、マスター・テーマの木だけが予算に当たるようにする
        assert!(w.notes_inherited(notes).unwrap().is_some()); // allow-compliance
        let master = w.internal_rel_of(notes, "/notesMaster").unwrap().unwrap().1; // allow-compliance
        let master_cost = Budget::default().read(&pkg, &master).unwrap().cost(); // allow-compliance
        let too_large = |r: Result<Option<TextBody>, SaveError>| matches!(r, Err(SaveError::Unsupported(m)) if m == crate::raw::TOO_LARGE);
        for left in [0, master_cost - 1, master_cost] {
            w.budget = Budget::new(left);
            assert!(too_large(w.notes_inherited(notes)), "{left}");
        }
        w.budget = Budget::default();
        assert!(w.notes_inherited(notes).unwrap().is_some()); // allow-compliance
    }

    #[test]
    fn slide_image_frame_keeps_aspect() {
        // 4:3 は PowerPoint の既定の位置
        let f = slide_image_frame((Emu(9_144_000), Emu(6_858_000)));
        assert_eq!(f, (1_143_000, 685_800, 4_572_000, 3_429_000));
        let f = slide_image_frame((Emu(12_192_000), Emu(6_858_000)));
        assert_eq!(f, (685_800, 857_250, 5_486_400, 3_086_100));
        // 縦長・壊れた大きさ
        let f = slide_image_frame((Emu(6_858_000), Emu(9_144_000)));
        assert_eq!(f.3, 3_429_000);
        assert_eq!(f.2, 2_571_750);
        assert_eq!(slide_image_frame((Emu(0), Emu(1))).2, 5_486_400);
    }
}

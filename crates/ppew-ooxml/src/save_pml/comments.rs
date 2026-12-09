//! コメント（新しい形式 `p188`）の保存（M8-T02c・AC-041・AC-043。形は docs/vendor/ooxml-comments 7章、D-118）。
//!
//! - 開いた時と違うコメントの部品だけを書き直す。変えていない `p188:cm`・`p188:reply` は元の要素のまま残し、
//!   変えたコメントも解決の属性と返信の列だけを直す（付け先・`extLst` などは残る）。
//! - コメントの部品が無いスライド（新しいスライドを含む）には `modernComment_<sldId>_<creationId>.xml` を作り、
//!   関係・`p188:commentRel`・`[Content_Types].xml` を足す。作者の部品が無ければ作る。
//! - 従来の形式の部品は触らない（D-024）。
//! - 開いた時に読めなかったコメントは書き直さない（元のコメントを失わないため）。

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use ppew_core::model::{Comment, CommentReply, LoadWarningKind, Slide, TextBody};
use ppew_core::package::{part_key, resolve_target};

use super::{NS_A, PROLOG, Writer, ensure_ns};
use crate::SaveError;
use crate::raw::{Doc, El, Kid};

const NS_P188: &str = "http://schemas.microsoft.com/office/powerpoint/2018/8/main";
const REL_COMMENTS: &str = "http://schemas.microsoft.com/office/2018/10/relationships/comments";
const REL_AUTHORS: &str = "http://schemas.microsoft.com/office/2018/10/relationships/authors";
const NS_PC: &str = "http://schemas.microsoft.com/office/powerpoint/2013/main/command";
const NS_AC: &str = "http://schemas.microsoft.com/office/drawing/2013/main/command";
const NS_P14: &str = "http://schemas.microsoft.com/office/powerpoint/2010/main";
const NS_R: &str = super::NS_R;
const CT_COMMENTS: &str = "application/vnd.ms-powerpoint.comments+xml";
const CT_AUTHORS: &str = "application/vnd.ms-powerpoint.authors+xml";
const URI_COMMENT_REL: &str = "{6950BFC3-D8DA-4A85-94F7-54DA5524770B}";
const URI_CREATION_ID: &str = "{BB962C8B-B14F-4D97-AF65-F5344CB8AC3E}";

const UNREAD: &str =
    "このスライドのコメントは開いた時に読めなかったため、コメントを変えて保存できません";
const ODD: &str = "この形のコメントの部品はまだ保存できません";

/// この保存で書き足す作者の部品。
pub(super) struct Authors {
    part: String,
    doc: Doc,
    dirty: bool,
}

/// `{8-4-4-4-12}` の形の識別子。同じ内容からは同じ値になる（保存のたびに番号が変わらないように）。
/// `used` にある値は避けて、返す値を足す。
fn guid(seed: impl Hash, used: &mut HashSet<String>) -> String {
    let mut n = 0u32;
    loop {
        let half = |salt: u8| {
            let mut h = DefaultHasher::new();
            (&seed, n, salt).hash(&mut h);
            h.finish()
        };
        let (a, b) = (half(0), half(1));
        let id = format!(
            "{{{:08X}-{:04X}-4{:03X}-{:04X}-{:012X}}}",
            a >> 32,
            (a >> 16) & 0xFFFF,
            a & 0xFFF,
            0x8000 | ((b >> 48) & 0x3FFF),
            b & 0xFFFF_FFFF_FFFF
        );
        if used.insert(id.clone()) {
            return id;
        }
        n += 1;
    }
}

fn ids_in(root: &El) -> HashSet<String> {
    let mut used = HashSet::new();
    root.walk(&mut |e| used.extend(e.attr("id").map(str::to_owned)));
    used
}

fn plain_text(b: &TextBody) -> String {
    b.paragraphs
        .iter()
        .flat_map(|p| p.runs.iter().map(|r| r.text.as_str()).chain(["\n"]))
        .collect()
}

// shortcut: 文字の書式は書かない（画面のコメントは文字だけ）。書式のあるコメントを作れるようにしたら write_text を使う
fn tx_body(pre: &str, body: &TextBody) -> El {
    let mut tx = El::new(&format!("{pre}txBody"))
        .child_el(El::new("a:bodyPr"))
        .child_el(El::new("a:lstStyle"));
    for p in &body.paragraphs {
        let mut el = El::new("a:p");
        for run in &p.runs {
            for (i, seg) in run.text.split('\n').enumerate() {
                if i > 0 {
                    el.kids.push(Kid::El(El::new("a:br")));
                }
                if !seg.is_empty() {
                    el.kids
                        .push(Kid::El(El::new("a:r").child_el(El::new("a:t").text(seg))));
                }
            }
        }
        tx.kids.push(Kid::El(el));
    }
    if body.paragraphs.is_empty() {
        tx.kids.push(Kid::El(El::new("a:p")));
    }
    tx
}

/// 要素の接頭辞（`p188:`。既定の名前空間なら空）。
fn prefix(name: &str) -> &str {
    name.find(':').map_or("", |i| &name[..=i])
}

/// スライドからコメントの部品への参照（`p188:commentRel` を持つ `p:ext`）を消す。
pub(super) fn strip_comment_rel(root: &mut El) {
    let Some(list) = root.child_mut("p:extLst") else {
        return;
    };
    list.kids
        .retain(|k| !matches!(k, Kid::El(e) if e.els().any(|c| c.local() == "commentRel")));
    if list.els().next().is_none() {
        root.kids
            .retain(|k| !matches!(k, Kid::El(e) if e.name == "p:extLst"));
    }
}

/// `p:cSld` の `p14:creationId` の値。
fn creation_id(root: &El) -> Option<u32> {
    root.child("p:cSld")?
        .child("p:extLst")?
        .els()
        .flat_map(El::els)
        .find(|e| e.local() == "creationId")?
        .attr("val")?
        .parse()
        .ok()
}

/// 番号 `id` の図形（`p:sp`）の `a16:creationId`。
fn shape_creation_id(root: &El, id: u32) -> Option<String> {
    let id = id.to_string();
    let mut found = None;
    root.walk(&mut |e| {
        if e.name != "p:sp" {
            return;
        }
        let Some(nv) = e.child("p:nvSpPr").and_then(|n| n.child("p:cNvPr")) else {
            return;
        };
        if nv.attr("id") == Some(&id) {
            nv.walk(&mut |x| {
                if x.local() == "creationId" {
                    found = x.attr("id").map(str::to_owned);
                }
            });
        }
    });
    found
}

/// 解決の状態を書く。未解決は `status` と `complete` を両方消す（D-118）。
fn set_resolved(el: &mut El, resolved: bool) {
    el.set("status", resolved.then(|| "resolved".to_owned()));
    el.set("complete", resolved.then(|| "100000".to_owned()));
}

impl Writer<'_> {
    /// スライド `part` のコメントを `slide` のものにする。`base` は同じ部品の開いた時のスライドと番号。
    pub(super) fn write_comments(
        &mut self,
        part: &str,
        slide: &Slide,
        base: Option<(usize, &Slide)>,
    ) -> Result<(), SaveError> {
        let modern = |s: &Slide| -> Vec<Comment> {
            s.comments.iter().filter(|c| !c.legacy).cloned().collect()
        };
        let now = modern(slide);
        let old = base.map(|(_, b)| modern(b)).unwrap_or_default();
        if now == old {
            return Ok(());
        }
        let unread = base.is_some_and(|(i, _)| {
            self.base
                .warnings
                .iter()
                .any(|w| w.kind == LoadWarningKind::BrokenComments && w.slide == Some(i))
        });
        if unread {
            return Err(SaveError::Unsupported(UNREAD));
        }
        // 元の要素に対応するコメント（番号ではなく SourceRef で対応づける）
        let by_source = |list: &'_ [Comment]| -> HashMap<(String, u32), usize> {
            list.iter()
                .enumerate()
                .filter_map(|(i, c)| Some(((part_key(&c.source.part), *c.source.path.first()?), i)))
                .collect()
        };
        let old_at = by_source(&old);
        let now_at = by_source(&now);
        let added: Vec<&Comment> = now
            .iter()
            .filter(|c| {
                c.source
                    .path
                    .first()
                    .is_none_or(|i| !old_at.contains_key(&(part_key(&c.source.part), *i)))
            })
            .collect();
        let parts: Vec<String> = if base.is_some() {
            let pkg = self.pkg;
            let rels = self.rels_doc(part)?;
            rels.internal_targets()
                .into_iter()
                .filter(|(id, _)| rels.get(id).is_some_and(|r| r.ty == REL_COMMENTS))
                .map(|(_, t)| t)
                .filter(|t| pkg.contains(t))
                .collect()
        } else {
            Vec::new()
        };
        if !added.is_empty() && parts.is_empty() {
            self.new_comment_part(part, &added, base.is_none())?;
        }
        for (n, target) in parts.iter().enumerate() {
            let key = part_key(target);
            let append: &[&Comment] = if n == 0 { &added } else { &[] };
            let changed = old_at.iter().any(|((p, i), &o)| {
                *p == key && now_at.get(&(p.clone(), *i)).map(|&x| now.get(x)) != Some(old.get(o))
            });
            if !changed && append.is_empty() {
                continue;
            }
            // 2枚のスライドが同じ部品を指す資料: 片方の変更で上書きしない
            if self.out.contains_key(target) {
                return Err(SaveError::Unsupported(ODD));
            }
            let doc = self.doc(target)?;
            let mut root = self.clone_root(&doc)?;
            let pre = prefix(&root.name).to_owned();
            self.check_comment_root(&mut root, "cmLst")?;
            let mut kids = Vec::new();
            let mut index = 0u32;
            for kid in std::mem::take(&mut root.kids) {
                let Kid::El(mut el) = kid else {
                    kids.push(kid);
                    continue;
                };
                let at = (key.clone(), index);
                index = index.saturating_add(1);
                if let Some(b) = old_at.get(&at).and_then(|&o| old.get(o)) {
                    let Some(c) = now_at.get(&at).and_then(|&x| now.get(x)) else {
                        continue; // 削除
                    };
                    if c != b {
                        self.patch_comment(&mut el, b, c)?;
                    }
                }
                kids.push(Kid::El(el));
            }
            root.kids = kids;
            let mut used = ids_in(&root);
            for c in append {
                let el = self.new_comment(&pre, part, c, &mut used)?;
                // shortcut: 末尾に足すので、末尾以外への挿入は読み直すと順番が変わる（画面は末尾にだけ足す）
                // `extLst` は列の最後
                let at = root
                    .kids
                    .iter()
                    .position(|k| matches!(k, Kid::El(e) if e.local() == "extLst"))
                    .unwrap_or(root.kids.len());
                root.kids.insert(at, Kid::El(el));
            }
            let prolog = doc.prolog.clone();
            self.out
                .insert(target.clone(), Doc { prolog, root }.to_bytes());
        }
        Ok(())
    }

    /// コメントの無いスライド `slide_part` に、コメントの部品と参照を作る。`new_slide` は写し元の
    /// `p14:creationId` を引き継がない。
    fn new_comment_part(
        &mut self,
        slide_part: &str,
        comments: &[&Comment],
        new_slide: bool,
    ) -> Result<(), SaveError> {
        if new_slide {
            self.edit_slide(slide_part, |root| {
                if let Some(list) = root
                    .child_mut("p:cSld")
                    .and_then(|c| c.child_mut("p:extLst"))
                {
                    list.kids.retain(
                        |k| !matches!(k, Kid::El(e) if e.attr("uri") == Some(URI_CREATION_ID)),
                    );
                }
                Ok(())
            })?;
        }
        let mut root = El::new("p188:cmLst")
            .with("xmlns:a", NS_A)
            .with("xmlns:r", NS_R)
            .with("xmlns:p188", NS_P188);
        let mut used = HashSet::new();
        for c in comments {
            let el = self.new_comment("p188:", slide_part, c, &mut used)?;
            root.kids.push(Kid::El(el));
        }
        let sld_id = self.sld_id(slide_part)?;
        let (cid, _) = self.slide_ids(slide_part, None)?;
        let stem = format!("/ppt/comments/modernComment_{sld_id:X}_{cid:08X}");
        let mut name = format!("{stem}.xml");
        if self.pkg.contains(&name) || self.new_parts.contains(&part_key(&name)) {
            name = self.new_part_name("/ppt/comments/", "modernComment", ".xml");
        }
        let prolog = PROLOG.to_vec();
        self.add_part(&name, Doc { prolog, root }.to_bytes(), Some(CT_COMMENTS))?;
        let rid = self.add_internal_rel(slide_part, REL_COMMENTS, &name)?;
        self.edit_slide(slide_part, |root| {
            ensure_ns(root)?;
            strip_comment_rel(root);
            // `p:extLst` は `p:sld` の最後
            if root.child("p:extLst").is_none() {
                root.kids.push(Kid::El(El::new("p:extLst")));
            }
            let list = root.child_mut("p:extLst").ok_or(SaveError::Broken)?;
            list.kids.push(Kid::El(
                El::new("p:ext").with("uri", URI_COMMENT_REL).child_el(
                    El::new("p188:commentRel")
                        .with("xmlns:p188", NS_P188)
                        .with("r:id", rid),
                ),
            ));
            Ok(())
        })
    }

    /// この保存で書くスライドの木を直して出力に入れる。
    fn edit_slide(
        &mut self,
        part: &str,
        f: impl FnOnce(&mut El) -> Result<(), SaveError>,
    ) -> Result<(), SaveError> {
        let mut doc = self.current_doc(part)?;
        let cost = doc.cost();
        f(&mut doc.root)?;
        self.out.insert(part.to_owned(), doc.to_bytes());
        self.budget.give(cost);
        Ok(())
    }

    /// 書き足す要素の接頭辞が使える部品か（根の名前と名前空間）。`a:` の宣言が無ければ足す。
    fn check_comment_root(&self, root: &mut El, local: &str) -> Result<(), SaveError> {
        let pre = prefix(&root.name);
        let decl = match pre.strip_suffix(':') {
            Some(p) => format!("xmlns:{p}"),
            None => "xmlns".to_owned(),
        };
        if root.local() != local || root.attr(&decl) != Some(NS_P188) {
            return Err(SaveError::Unsupported(ODD));
        }
        match root.attr("xmlns:a") {
            Some(v) if v == NS_A => Ok(()),
            Some(_) => Err(SaveError::Unsupported(ODD)),
            None => {
                root.set("xmlns:a", Some(NS_A.to_owned()));
                Ok(())
            }
        }
    }

    /// 元の `cm` の解決の状態と返信の列を直す。他の中身は変える操作が無いので、違えば断る。
    fn patch_comment(
        &mut self,
        el: &mut El,
        base: &Comment,
        now: &Comment,
    ) -> Result<(), SaveError> {
        let same_rest = Comment {
            resolved: base.resolved,
            replies: base.replies.clone(),
            ..now.clone()
        } == *base;
        if !same_rest || el.local() != "cm" {
            return Err(SaveError::Unsupported(ODD));
        }
        if now.resolved != base.resolved {
            set_resolved(el, now.resolved);
        }
        if now.replies == base.replies {
            return Ok(());
        }
        let pre = prefix(&el.name).to_owned();
        let old_list = el.els().find(|e| e.local() == "replyLst").cloned();
        let mut list = old_list
            .clone()
            .unwrap_or_else(|| El::new(&format!("{pre}replyLst")));
        let mut used = ids_in(&list);
        let mut replies = Vec::new();
        for r in &now.replies {
            let kept = base.replies.contains(r).then(|| {
                let i = *r.source.path.get(2)?;
                old_list.as_ref()?.nth(i).cloned()
            });
            replies.push(match kept.flatten() {
                Some(raw) => raw,
                None => self.new_reply(&pre, r, &mut used)?,
            });
        }
        list.kids
            .retain(|k| !matches!(k, Kid::El(e) if e.local() == "reply"));
        let at = list
            .kids
            .iter()
            .position(|k| matches!(k, Kid::El(e) if e.local() == "extLst"))
            .unwrap_or(list.kids.len());
        list.kids.splice(at..at, replies.into_iter().map(Kid::El));
        let empty = list.els().next().is_none();
        // `replyLst` は付け先の指定の後、`txBody` の前（`El::put` は付け先の名前を知らないので自分で探す）
        let found = |e: &El, names: &[&str]| names.contains(&e.local());
        let old_at = el
            .kids
            .iter()
            .position(|k| matches!(k, Kid::El(e) if found(e, &["replyLst"])));
        if let Some(i) = old_at {
            el.kids.remove(i);
        }
        if !empty {
            let at = old_at.unwrap_or_else(|| {
                el.kids
                    .iter()
                    .position(|k| matches!(k, Kid::El(e) if found(e, &["txBody", "extLst"])))
                    .unwrap_or(el.kids.len())
            });
            el.kids.insert(at, Kid::El(list));
        }
        Ok(())
    }

    /// 新しい `cm`。`pos` は書かない（D-118）。
    fn new_comment(
        &mut self,
        pre: &str,
        slide_part: &str,
        c: &Comment,
        used: &mut HashSet<String>,
    ) -> Result<El, SaveError> {
        let author = self.author_id(&c.author.id, &c.author.name)?;
        let id = guid(
            (slide_part, &c.created, &c.author.name, plain_text(&c.body)),
            used,
        );
        let mut el = El::new(&format!("{pre}cm"))
            .with("id", id)
            .with("authorId", author);
        if c.resolved {
            set_resolved(&mut el, true);
        }
        el.set("created", Some(c.created.clone()));
        el.kids
            .push(Kid::El(self.anchor(slide_part, c.anchor_shape)?));
        if !c.replies.is_empty() {
            let mut list = El::new(&format!("{pre}replyLst"));
            for r in &c.replies {
                list.kids.push(Kid::El(self.new_reply(pre, r, used)?));
            }
            el.kids.push(Kid::El(list));
        }
        el.kids.push(Kid::El(tx_body(pre, &c.body)));
        Ok(el)
    }

    fn new_reply(
        &mut self,
        pre: &str,
        r: &CommentReply,
        used: &mut HashSet<String>,
    ) -> Result<El, SaveError> {
        let author = self.author_id(&r.author.id, &r.author.name)?;
        let id = guid((&r.created, &r.author.name, plain_text(&r.body)), used);
        Ok(El::new(&format!("{pre}reply"))
            .with("id", id)
            .with("authorId", author)
            .with("created", &r.created)
            .child_el(tx_body(pre, &r.body)))
    }

    /// コメントの付け先。図形に付けるなら `ac:deMkLst`、それ以外はスライドの `pc:sldMkLst`。
    // shortcut: 図形は `a16:creationId` を持つ `p:sp` だけ。画面が図形を付け先にするようになったら
    // picMk・graphicFrameMk などの出典を調べて足す（今はスライドに付ける）
    fn anchor(&mut self, slide_part: &str, shape: Option<u32>) -> Result<El, SaveError> {
        let sld_id = self.sld_id(slide_part)?;
        let (cid, shape) = self.slide_ids(slide_part, shape)?;
        let pc = |name: &str| El::new(name).with("xmlns:pc", NS_PC);
        let list = match shape {
            Some(_) => El::new("ac:deMkLst").with("xmlns:ac", NS_AC),
            None => pc("pc:sldMkLst"),
        };
        let mut list = list
            .child_el(pc("pc:docMk"))
            .child_el(pc("pc:sldMk").with("cId", cid).with("sldId", sld_id));
        if let Some((id, creation)) = shape {
            list = list.child_el(
                El::new("ac:spMk")
                    .with("id", id)
                    .with("creationId", creation),
            );
        }
        Ok(list)
    }

    /// `presentation.xml` の `p:sldId/@id`（並びを書き直した後の値）。
    fn sld_id(&mut self, slide_part: &str) -> Result<u32, SaveError> {
        let main = self.main_part()?;
        let doc = self.current_doc(&main)?;
        let cost = doc.cost();
        let key = part_key(slide_part);
        let mut found = None;
        let list = doc.root.child("p:sldIdLst");
        for e in list.into_iter().flat_map(El::els) {
            let (Some(rid), Some(id)) = (e.attr("r:id"), e.attr("id")) else {
                continue;
            };
            let target = self
                .rel(&main, rid)?
                .and_then(|r| resolve_target(&main, &r.target).ok());
            if target.is_some_and(|t| part_key(&t) == key) {
                found = id.parse().ok();
                break;
            }
        }
        self.budget.give(cost);
        found.ok_or(SaveError::Broken)
    }

    /// スライドの `p14:creationId`（無ければ作ってスライドに足す）と、付け先の図形の (番号, 識別子)。
    fn slide_ids(
        &mut self,
        part: &str,
        shape: Option<u32>,
    ) -> Result<(u32, Option<(u32, String)>), SaveError> {
        let doc = self.current_doc(part)?;
        let cost = doc.cost();
        let shape = shape.and_then(|id| Some((id, shape_creation_id(&doc.root, id)?)));
        let found = creation_id(&doc.root);
        self.budget.give(cost);
        if let Some(cid) = found {
            return Ok((cid, shape));
        }
        let mut h = DefaultHasher::new();
        part.hash(&mut h);
        // 0 は避ける
        let cid = (h.finish() as u32) | 1;
        self.edit_slide(part, |root| {
            let ext = El::new("p:ext").with("uri", URI_CREATION_ID).child_el(
                El::new("p14:creationId")
                    .with("xmlns:p14", NS_P14)
                    .with("val", cid),
            );
            let csld = root.child_mut("p:cSld").ok_or(SaveError::Broken)?;
            // `p:extLst` は `p:cSld` の最後
            if csld.child("p:extLst").is_none() {
                csld.kids.push(Kid::El(El::new("p:extLst")));
            }
            let list = csld.child_mut("p:extLst").ok_or(SaveError::Broken)?;
            list.kids.push(Kid::El(ext));
            Ok(())
        })?;
        Ok((cid, shape))
    }

    /// 作者の識別子。`id` が作者の部品にあればそれ、無ければ同じ名前の作者、それも無ければ足す
    /// （`providerId="None"`・`userId` は名前。D-118）。
    fn author_id(&mut self, id: &str, name: &str) -> Result<String, SaveError> {
        if self.authors.is_none() {
            self.authors = Some(self.load_authors()?);
        }
        let Some(authors) = self.authors.as_mut() else {
            return Err(SaveError::Broken); // 直前に作ったので起きない
        };
        let root = &mut authors.doc.root;
        let is_author = |e: &&El| e.local() == "author";
        let escaped = crate::raw::escape(name);
        let found = root
            .els()
            .filter(is_author)
            .find(|e| !id.is_empty() && e.attr("id") == Some(id))
            .or_else(|| {
                root.els()
                    .filter(is_author)
                    .find(|e| e.attr("name") == Some(&escaped))
            });
        if let Some(found) = found.and_then(|e| e.attr("id")) {
            return Ok(found.to_owned());
        }
        let new = guid(name, &mut ids_in(root));
        let initials: String = name
            .split_whitespace()
            .filter_map(|w| w.chars().next())
            .collect();
        let el = El::new(&format!("{}author", prefix(&root.name)))
            .with("id", &new)
            .with("name", name)
            .with("initials", initials)
            .with("userId", name)
            .with("providerId", "None");
        root.kids.push(Kid::El(el));
        authors.dirty = true;
        Ok(new)
    }

    /// 作者の部品。無ければ作る。
    fn load_authors(&mut self) -> Result<Authors, SaveError> {
        let main = self.main_part()?;
        let rels = self.rels_doc(&main)?;
        let found = rels
            .internal_targets()
            .into_iter()
            .find(|(id, _)| rels.get(id).is_some_and(|r| r.ty == REL_AUTHORS))
            .map(|(_, t)| t);
        let Some(part) = found else {
            let mut part = "/ppt/authors.xml".to_owned();
            if self.pkg.contains(&part) {
                part = self.new_part_name("/ppt/", "authors", ".xml");
            }
            self.add_part(&part, Vec::new(), Some(CT_AUTHORS))?;
            self.add_internal_rel(&main, REL_AUTHORS, &part)?;
            let root = El::new("p188:authorLst")
                .with("xmlns:a", NS_A)
                .with("xmlns:r", NS_R)
                .with("xmlns:p188", NS_P188);
            let prolog = PROLOG.to_vec();
            return Ok(Authors {
                part,
                doc: Doc { prolog, root },
                dirty: true,
            });
        };
        // 指す先が無い・読めない作者の部品は直さない
        let doc = self.doc(&part).map_err(|_| SaveError::Unsupported(ODD))?;
        let mut root = self.clone_root(&doc)?;
        self.check_comment_root(&mut root, "authorLst")?;
        Ok(Authors {
            part,
            doc: Doc {
                prolog: doc.prolog.clone(),
                root,
            },
            dirty: false,
        })
    }

    /// 書き足した作者の部品を出力に入れる。
    pub(super) fn finish_authors(&mut self) {
        if let Some(a) = self.authors.take()
            && a.dirty
        {
            self.out.insert(a.part, a.doc.to_bytes());
        }
    }
}

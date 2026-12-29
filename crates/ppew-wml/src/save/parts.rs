//! 本文以外の部品の保存（WR-M5-1c〜1e）: 新しい画像・ヘッダーフッター・脚注の部品、rels・Content_Types の追記、
//! 節（ページ設定）の `sectPr`。新しい部品は ppew-ooxml の `save_with_parts_to_vec`（D-058）で足す。
//! 変更履歴・コメント・目次は文書モデルが持つ（WR-M4）。部品の書き換えは変えた所だけ。

use super::body::{blocks_xml, image_rel_id};
use super::raw::{Raw, esc, parse_raw, splice};
use crate::edit::Editor;
use crate::model::*;
use ppew_core::package::Package;
use ppew_ooxml::{PartChanges, SaveError};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const DECL: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
pub(super) const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
pub(super) const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG_R: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const CT_PART: &str = "/[Content_Types].xml";
pub(super) const CT_WML: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";

/// 保存で足す関係・内容の種類・部品を集める。
pub(super) struct Ctx<'a> {
    pkg: Option<&'a Package>,
    main: &'a str,
    /// 関係の持ち主の部品 → 足す `<Relationship>`。
    rels: BTreeMap<String, Vec<(String, String)>>,
    defaults: Vec<(String, String)>,
    overrides: Vec<(String, String)>,
    /// 新しい部品。
    parts: PartChanges,
    /// 元からある部品の書き直し。
    rewritten: PartChanges,
}

pub(super) fn rels_name(owner: &str) -> String {
    let (dir, file) = owner.rsplit_once('/').unwrap_or(("", owner));
    format!("{dir}/_rels/{file}.rels")
}

/// 根の要素の終わりの直前に足す（根が空要素なら開いて足す）。
pub(super) fn append_to_root(xml: &[u8], add: &str) -> Result<Vec<u8>, SaveError> {
    let root = parse_raw(xml)?;
    if root.is_empty_el() {
        let mut t = xml[root.start..root.end - 2].to_vec();
        while t.last().is_some_and(u8::is_ascii_whitespace) {
            t.pop();
        }
        t.push(b'>');
        t.extend_from_slice(add.as_bytes());
        t.extend_from_slice(format!("</{}>", root.qname).as_bytes());
        return Ok([&xml[..root.start], &t, &xml[root.end..]].concat());
    }
    Ok([
        &xml[..root.close_start],
        add.as_bytes(),
        &xml[root.close_start..],
    ]
    .concat())
}

fn content_type_of(ext: &str) -> Option<&'static str> {
    Some(match ext.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "emf" => "image/x-emf",
        "wmf" => "image/x-wmf",
        _ => return None,
    })
}

impl<'a> Ctx<'a> {
    pub fn new(pkg: Option<&'a Package>, main: &'a str) -> Self {
        Ctx {
            pkg,
            main,
            rels: BTreeMap::new(),
            defaults: vec![],
            overrides: vec![],
            parts: PartChanges::new(),
            rewritten: PartChanges::new(),
        }
    }

    pub(super) fn dir(&self) -> &str {
        self.main.rsplit_once('/').map_or("", |(d, _)| d)
    }

    pub(super) fn has(&self, name: &str) -> bool {
        self.pkg.is_some_and(|p| p.contains(name)) || self.parts.contains_key(name)
    }

    /// 本文の部品の中の相対の Target にする。本文と同じ階層の下でなければ断る。
    pub(super) fn target(&self, part: &str) -> Result<String, SaveError> {
        part.strip_prefix(&format!("{}/", self.dir()))
            .filter(|t| !t.contains("..") && !t.is_empty())
            .map(str::to_string)
            .ok_or(SaveError::Unsupported(
                "本文と同じフォルダーの下でない部品名は保存できません",
            ))
    }

    pub(super) fn add_rel(&mut self, owner: &str, id: &str, ty: &str, target: &str) {
        self.add_rel_full(owner, id, &format!("{R}/{ty}"), target);
    }

    /// 関係の型を URL ごと渡す版（Microsoft の拡張の部品用）。
    pub(super) fn add_rel_full(&mut self, owner: &str, id: &str, ty: &str, target: &str) {
        let x = format!(
            "<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\"/>",
            esc(id),
            esc(ty),
            esc(target)
        );
        self.rels
            .entry(owner.to_string())
            .or_default()
            .push((id.to_string(), x));
    }

    /// 新しい部品（部品が無ければ作り、あれば断る。同じ名前を2回足さない）。
    pub(super) fn add_override(&mut self, part: &str, ct: &str) {
        self.overrides.push((part.to_string(), ct.to_string()));
    }

    pub(super) fn add_part(&mut self, name: &str, data: Vec<u8>) -> Result<(), SaveError> {
        if self.has(name) {
            return Err(SaveError::Unsupported("同じ名前の部品が既にあります"));
        }
        self.parts.insert(name.to_string(), data);
        Ok(())
    }

    /// 本文の新しい行内画像を、部品・関係・内容の種類にする。
    pub fn add_images(&mut self, blocks: &[Block]) -> Result<(), SaveError> {
        let mut found: Vec<&NewImage> = vec![];
        collect_images(blocks, &mut found);
        let mut seen: Vec<u32> = vec![];
        for img in found {
            if seen.contains(&img.id) {
                continue;
            }
            seen.push(img.id);
            let ct = content_type_of(&img.ext)
                .ok_or(SaveError::Unsupported("この形式の画像は保存できません"))?;
            let name = format!(
                "{}/media/ppew_image{}.{}",
                self.dir(),
                img.id,
                img.ext.to_ascii_lowercase()
            );
            let target = self.target(&name)?;
            self.add_part(&name, img.bytes.clone())?;
            let main = self.main.to_string();
            self.add_rel(&main, &image_rel_id(img), "image", &target);
            self.defaults
                .push((img.ext.to_ascii_lowercase(), ct.into()));
        }
        Ok(())
    }

    /// 本文から引く定義の部品（`ty` は `styles`・`numbering`。根の要素も同じ名前）を `write` で書き直す。
    /// 部品の無い文書には新しく作る。
    pub fn defs_part(
        &mut self,
        ty: &str,
        write: impl Fn(&[u8]) -> Result<Option<Vec<u8>>, SaveError>,
    ) -> Result<(), SaveError> {
        let main = self.main;
        if let Some(pkg) = self.pkg
            && let Some(part) = super::comments::find_rel(pkg, main, &format!("/{ty}"))
        {
            let xml = pkg.read_xml_part(&part).map_err(|_| SaveError::Broken)?;
            if let Some(x) = write(&xml)? {
                self.parts_replace(&part, x);
            }
            return Ok(());
        }
        let empty = format!("{DECL}<w:{ty} xmlns:w=\"{W}\"></w:{ty}>");
        if let Some(x) = write(empty.as_bytes())? {
            let part = format!("{}/{ty}.xml", self.dir());
            let target = self.target(&part)?;
            self.add_part(&part, x)?;
            self.add_rel(main, &format!("rIdPpew{ty}"), ty, &target);
            self.add_override(&part, &format!("{CT_WML}.{ty}+xml"));
        }
        Ok(())
    }

    /// 関係・内容の種類・新しい部品を `changes` へ。新しい部品を足したら `true`。
    pub fn finish(mut self, changes: &mut PartChanges) -> Result<bool, SaveError> {
        let added = !self.parts.is_empty();
        let owners: Vec<_> = std::mem::take(&mut self.rels).into_iter().collect();
        for (owner, rels) in owners {
            let name = rels_name(&owner);
            let mut xml = match changes
                .get(&name)
                .cloned()
                .or_else(|| self.pkg?.read_xml_part(&name).ok())
            {
                Some(x) => x,
                None => format!("{DECL}<Relationships xmlns=\"{PKG_R}\"/>").into_bytes(),
            };
            let at = String::from_utf8_lossy(&xml).into_owned();
            let mut add = String::new();
            for (id, x) in &rels {
                if at.contains(&format!("Id=\"{}\"", esc(id))) {
                    return Err(SaveError::Unsupported("関係の id が重なります"));
                }
                add.push_str(x);
            }
            xml = append_to_root(&xml, &add)?;
            changes.insert(name, xml);
        }
        changes.append(&mut self.rewritten);
        if self.defaults.is_empty() && self.overrides.is_empty() {
            changes.append(&mut self.parts);
            return Ok(added);
        }
        let base = match changes.get(CT_PART) {
            Some(x) => x.clone(),
            None => self
                .pkg
                .ok_or(SaveError::Broken)?
                .read_xml_part(CT_PART)
                .map_err(|_| SaveError::Broken)?,
        };
        let text = String::from_utf8_lossy(&base).to_ascii_lowercase();
        let mut add = String::new();
        let mut seen: Vec<String> = vec![];
        for (ext, ct) in &self.defaults {
            let k = ext.to_ascii_lowercase();
            if !text.contains(&format!("extension=\"{k}\"")) && !seen.contains(&k) {
                add.push_str(&format!(
                    "<Default Extension=\"{k}\" ContentType=\"{ct}\"/>"
                ));
                seen.push(k);
            }
        }
        for (part, ct) in &self.overrides {
            add.push_str(&format!(
                "<Override PartName=\"{}\" ContentType=\"{ct}\"/>",
                esc(part)
            ));
        }
        if !add.is_empty() {
            changes.insert(CT_PART.into(), append_to_root(&base, &add)?);
        }
        changes.append(&mut self.parts);
        Ok(added)
    }
}

fn collect_images<'a>(blocks: &'a [Block], out: &mut Vec<&'a NewImage>) {
    for b in blocks {
        match b {
            Block::Paragraph(p) => out.extend(p.runs.iter().filter_map(|r| r.new_image.as_ref())),
            Block::Table(t) => t
                .rows
                .iter()
                .flat_map(|r| &r.cells)
                .for_each(|c| collect_images(c, out)),
            Block::Other(_) => {}
        }
    }
}

/// 前の保存で足した画像の部品（`media/ppew_image<番号>`）の最大の番号。
pub(super) fn last_image_id(pkg: &Package) -> u32 {
    pkg.part_names()
        .filter_map(|n| {
            n.rsplit_once("/media/ppew_image")?
                .1
                .split('.')
                .next()?
                .parse()
                .ok()
        })
        .max()
        .unwrap_or(0)
}

/// 新しい画像の番号（部品名と関係の id になる）を `by` だけ後ろへずらす。
pub(super) fn shift_image_ids(blocks: &mut [Block], by: u32) {
    for b in blocks {
        match b {
            Block::Paragraph(p) => p
                .runs
                .iter_mut()
                .filter_map(|r| r.new_image.as_mut())
                .for_each(|i| i.id = i.id.saturating_add(by)),
            Block::Table(t) => t
                .rows
                .iter_mut()
                .flat_map(|r| &mut r.cells)
                .for_each(|c| shift_image_ids(c, by)),
            Block::Other(_) => {}
        }
    }
}

pub(super) fn has_image(blocks: &[Block]) -> bool {
    let mut v = vec![];
    collect_images(blocks, &mut v);
    !v.is_empty()
}

/// 親要素の子として書き直した結果を、元の親要素の中身に差し替える。
fn replace_children(xml: &[u8], parent: &Raw, new: Vec<u8>) -> Vec<u8> {
    match (parent.kids.first(), parent.kids.last()) {
        (Some(a), Some(b)) => [&xml[..a.start], &new, &xml[b.end..]].concat(),
        _ => [&xml[..parent.open_end], &new, &xml[parent.close_start..]].concat(),
    }
}

// ---- ヘッダー・フッター（WR-M5-1d） ----

pub(super) fn headers_footers(cx: &mut Ctx, ed: &Editor, pkg: &Package) -> Result<(), SaveError> {
    let doc = ed.document();
    for hf in &doc.headers_footers {
        if has_image(&hf.blocks) {
            return Err(SaveError::Unsupported(
                "ヘッダー・フッターの新しい画像はまだ保存できません",
            ));
        }
        let part = &hf.source.part;
        if pkg.contains(part) {
            let Some(orig) = ed
                .original_headers_footers()
                .iter()
                .find(|o| o.source.part == *part)
            else {
                return Err(SaveError::Unsupported(
                    "元に無いヘッダー・フッターの部品です",
                ));
            };
            if orig.blocks == hf.blocks {
                continue;
            }
            let xml = pkg.read_xml_part(part).map_err(|_| SaveError::Broken)?;
            let root = parse_raw(&xml)?;
            let new = blocks_xml(
                &xml,
                root.prefix(),
                part,
                &root.kids,
                &orig.blocks,
                &hf.blocks,
                &Default::default(),
                &[],
            )?;
            let out = if root.is_empty_el() {
                append_to_root(&xml, &String::from_utf8_lossy(&new))?
            } else {
                replace_children(&xml, &root, new)
            };
            cx.parts_replace(part, out);
            continue;
        }
        // 新しい部品: 参照する節から関係の id を引く
        let (ty, tag) = match hf.kind {
            HeaderFooterKind::Header => ("header", "hdr"),
            HeaderFooterKind::Footer => ("footer", "ftr"),
        };
        let rel = doc
            .sections
            .iter()
            .flat_map(|s| &s.header_footer_refs)
            .find(|r| r.part.as_deref() == Some(part.as_str()))
            .ok_or(SaveError::Unsupported(
                "新しいヘッダー・フッターを参照する節がありません",
            ))?;
        let target = cx.target(part)?;
        // 新しい部品の根は `w:` で宣言するので、本文の接頭辞は使わない
        let body = blocks_xml(
            b"",
            "w:",
            part,
            &[],
            &[],
            &hf.blocks,
            &Default::default(),
            &[],
        )?;
        let xml = format!(
            "{DECL}<w:{tag} xmlns:w=\"{W}\" xmlns:r=\"{R}\">{}</w:{tag}>",
            String::from_utf8_lossy(&body)
        );
        cx.add_part(part, xml.into_bytes())?;
        let main = cx.main.to_string();
        cx.add_rel(&main, &rel.rel_id, ty, &target);
        cx.overrides
            .push((part.clone(), format!("{CT_WML}.{ty}+xml")));
    }
    Ok(())
}

impl Ctx<'_> {
    /// 元からある部品の書き直し。
    pub(super) fn parts_replace(&mut self, name: &str, data: Vec<u8>) {
        self.rewritten.insert(name.to_string(), data);
    }
}

// ---- 脚注・文末脚注（WR-M5-1e） ----

/// 参照の位置が分からない注の `Source::index`（.doc は注の本文しか読めない）。参照が無くても保存する。
pub(crate) const NOTE_WITHOUT_REF: usize = usize::MAX;

fn note_refs(n: &Raw, tag: &str, out: &mut BTreeSet<i32>) {
    if n.name == tag
        && let Some(id) = n.attr("id").and_then(|v| v.trim().parse().ok())
    {
        out.insert(id);
    }
    n.kids.iter().for_each(|k| note_refs(k, tag, out));
}

fn ref_order(n: &Raw, tag: &str, out: &mut Vec<i32>) {
    if n.name == tag
        && let Some(id) = n.attr("id").and_then(|v| v.trim().parse().ok())
        && !out.contains(&id)
    {
        out.push(id);
    }
    n.kids.iter().for_each(|k| ref_order(k, tag, out));
}

/// 名前が `tag` の要素の `id` を `map` のとおりに付け替える。
fn remap_ids(xml: &[u8], tag: &str, map: &BTreeMap<i32, i32>) -> Result<Vec<u8>, SaveError> {
    fn walk(n: &Raw, tag: &str, map: &BTreeMap<i32, i32>, reps: &mut Vec<Rep>) {
        let id = || n.attr("id")?.trim().parse::<i32>().ok();
        if n.name == tag
            && let Some(new) = id().and_then(|id| map.get(&id))
        {
            let pfx = n.prefix();
            let a: String = n
                .attrs
                .iter()
                .map(|(k, v)| match k.as_str() {
                    "id" => format!(" {pfx}id=\"{new}\""),
                    _ => format!(" {pfx}{k}=\"{}\"", esc(v)),
                })
                .collect();
            let (end, close) = match n.is_empty_el() {
                true => (n.end, "/>"),
                false => (n.open_end, ">"),
            };
            reps.push((n.start..end, format!("<{}{a}{close}", n.qname).into_bytes()));
        }
        n.kids.iter().for_each(|k| walk(k, tag, map, reps));
    }
    let root = parse_raw(xml)?;
    let mut reps = vec![];
    walk(&root, tag, map, &mut reps);
    Ok(splice(xml, reps))
}

/// `main_now` は書き直した本文（変えていなければ `None`）。参照の無くなった注は中身ごと消す。
/// 元から参照の無い注は触らない。
pub(super) fn footnotes(
    cx: &mut Ctx,
    ed: &Editor,
    pkg: &Package,
    main_now: &mut Option<Vec<u8>>,
) -> Result<(), SaveError> {
    let doc = ed.document();
    if doc.footnotes.is_empty() && ed.original_footnotes().is_empty() {
        return Ok(());
    }
    let main_was = pkg.read_xml_part(cx.main).map_err(|_| SaveError::Broken)?;
    let was = parse_raw(&main_was)?;
    for endnote in [false, true] {
        let (ty, file, item, root_tag) = if endnote {
            ("endnotes", "endnotes.xml", "endnote", "endnotes")
        } else {
            ("footnotes", "footnotes.xml", "footnote", "footnotes")
        };
        let tag = format!("{item}Reference");
        let (mut before, mut here) = (BTreeSet::new(), BTreeSet::new());
        note_refs(&was, &tag, &mut before);
        let now = main_now.as_deref().map(parse_raw).transpose()?;
        note_refs(now.as_ref().unwrap_or(&was), &tag, &mut here);
        // LibreOffice は n 番目の参照に n 番目に小さい id の注を出すので、参照の順が変わったら id も順に付け直す。
        let (mut order, mut order_was) = (vec![], vec![]);
        ref_order(now.as_ref().unwrap_or(&was), &tag, &mut order);
        ref_order(&was, &tag, &mut order_was);
        let mut sorted = order.clone();
        sorted.sort_unstable();
        let map: BTreeMap<i32, i32> = match order == order_was {
            true => BTreeMap::new(),
            false => order
                .iter()
                .copied()
                .zip(sorted)
                .filter(|(a, b)| a != b)
                .collect(),
        };
        if !map.is_empty()
            && let Some(main) = main_now.as_mut()
        {
            *main = remap_ids(main, &tag, &map)?;
        }
        let gone: BTreeSet<i32> = before.difference(&here).copied().collect();
        let kind_notes: Vec<&Footnote> = doc
            .footnotes
            .iter()
            .filter(|n| n.endnote == endnote)
            .filter(|n| {
                if n.source.part.is_empty() {
                    here.contains(&n.id) || n.source.index == NOTE_WITHOUT_REF
                } else {
                    !gone.contains(&n.id)
                }
            })
            .collect();
        if kind_notes.is_empty() && gone.is_empty() {
            continue;
        }
        if kind_notes.iter().any(|n| has_image(&n.blocks)) {
            return Err(SaveError::Unsupported(
                "脚注の新しい画像はまだ保存できません",
            ));
        }
        // 既にある部品（読み込んだ脚注の部品。無ければ標準の名前）
        let existing = ed
            .original_footnotes()
            .iter()
            .find(|n| n.endnote == endnote)
            .map(|n| n.source.part.clone())
            .or_else(|| {
                let std = format!("{}/{file}", cx.dir());
                pkg.contains(&std).then_some(std)
            });
        let mut edits: Vec<(std::ops::Range<usize>, Vec<u8>)> = vec![];
        let mut appended = String::new();
        let xml = existing
            .as_ref()
            .map(|p| pkg.read_xml_part(p).map_err(|_| SaveError::Broken))
            .transpose()?;
        let root = xml.as_deref().map(parse_raw).transpose()?;
        for k in root.iter().flat_map(|r| &r.kids).filter(|k| k.name == item) {
            let id = k.attr("id").and_then(|v| v.trim().parse().ok());
            if id.is_some_and(|id| gone.contains(&id)) {
                edits.push((k.start..k.end, vec![]));
            }
        }
        for n in kind_notes {
            if n.source.part.is_empty() {
                let pfx = root.as_ref().map_or("w:", |r| r.prefix());
                let inner = String::from_utf8_lossy(&blocks_xml(
                    b"",
                    pfx,
                    "",
                    &[],
                    &[],
                    &n.blocks,
                    &Default::default(),
                    &[],
                )?)
                .into_owned();
                // 注は段落で終わらないと Word が開けない
                let inner = match n.blocks.last() {
                    Some(Block::Paragraph(_)) => inner,
                    _ => format!("{inner}<{pfx}p></{pfx}p>"),
                };
                // 新しい脚注の最初の段落の頭に、番号の印（`w:footnoteRef`）を足す
                let mark = if endnote { "endnoteRef" } else { "footnoteRef" };
                let open = format!("<{pfx}p>");
                let inner = match inner.strip_prefix(&open) {
                    Some(rest) => {
                        // 印は段落の書式（`pPr`）の後ろ
                        let close = format!("</{pfx}pPr>");
                        let at = if rest.starts_with(&format!("<{pfx}pPr")) {
                            rest.find(&close).map_or(0, |i| i + close.len())
                        } else {
                            0
                        };
                        let (head, tail) = rest.split_at(at);
                        format!(
                            "{open}{head}<{pfx}r><{pfx}rPr><{pfx}vertAlign {pfx}val=\"superscript\"/></{pfx}rPr><{pfx}{mark}/></{pfx}r>{tail}"
                        )
                    }
                    None => inner,
                };
                appended.push_str(&format!(
                    "<{pfx}{item} {pfx}id=\"{}\">{inner}</{pfx}{item}>",
                    n.id
                ));
                continue;
            }
            let (Some(x), Some(r)) = (&xml, &root) else {
                return Err(SaveError::Broken);
            };
            let Some(orig) = ed
                .original_footnotes()
                .iter()
                .find(|o| o.source == n.source)
            else {
                return Err(SaveError::Unsupported("元に無い脚注です"));
            };
            if orig.blocks == n.blocks {
                continue;
            }
            let el = r.kids.get(n.source.index).ok_or(SaveError::Broken)?;
            let new = blocks_xml(
                x,
                r.prefix(),
                &n.source.part,
                &el.kids,
                &orig.blocks,
                &n.blocks,
                &Default::default(),
                &[],
            )?;
            edits.push(if el.is_empty_el() {
                let whole = &x[el.start..el.end];
                let opened = append_to_root(whole, &String::from_utf8_lossy(&new))?;
                (el.start..el.end, opened)
            } else {
                (el.open_end..el.close_start, new)
            });
        }
        match (existing, xml, root) {
            (Some(part), Some(x), Some(r)) => {
                if edits.is_empty() && appended.is_empty() {
                    continue;
                }
                let mut out = splice(&x, edits);
                if r.is_empty_el() {
                    out = append_to_root(&out, &appended)?;
                } else if !appended.is_empty() {
                    // 追記は根の終わりの直前（編集の範囲は根の中なので位置は後ろにずれない）
                    let tail = x.len() - r.close_start;
                    let at = out.len() - tail;
                    out.splice(at..at, appended.bytes());
                }
                if !map.is_empty() {
                    out = remap_ids(&out, item, &map)?;
                }
                cx.parts_replace(&part, out);
            }
            _ if appended.is_empty() => {}
            _ => {
                // 部品が無かった文書への追加: 区切り線の脚注と一緒に新しく作る
                let part = format!("{}/{file}", cx.dir());
                let target = cx.target(&part)?;
                let sep = format!(
                    "<w:{item} w:type=\"separator\" w:id=\"-1\"><w:p><w:r><w:separator/></w:r></w:p></w:{item}><w:{item} w:type=\"continuationSeparator\" w:id=\"0\"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:{item}>"
                );
                let xml = format!(
                    "{DECL}<w:{root_tag} xmlns:w=\"{W}\" xmlns:r=\"{R}\">{sep}{appended}</w:{root_tag}>"
                );
                let mut xml = xml.into_bytes();
                if !map.is_empty() {
                    xml = remap_ids(&xml, item, &map)?;
                }
                cx.add_part(&part, xml)?;
                let main = cx.main.to_string();
                cx.add_rel(&main, &format!("rIdPpew{}", ty), ty, &target);
                cx.overrides.push((part, format!("{CT_WML}.{ty}+xml")));
            }
        }
    }
    Ok(())
}

// ---- 節（ページ設定。WR-M5-1d） ----

const SECT_ORDER: &[&str] = &[
    "headerReference",
    "footerReference",
    "footnotePr",
    "endnotePr",
    "type",
    "pgSz",
    "pgMar",
    "paperSrc",
    "pgBorders",
    "lnNumType",
    "pgNumType",
    "cols",
    "formProt",
    "vAlign",
    "noEndnote",
    "titlePg",
    "textDirection",
    "bidi",
    "rtlGutter",
    "docGrid",
    "printerSettings",
    "sectPrChange",
];

/// `sectPr` を持つ段落・表だけをたどる（読み込み `parse_blocks` と同じ順・同じ範囲）。
fn collect_sect<'a>(n: &'a Raw, out: &mut Vec<&'a Raw>) {
    for k in &n.kids {
        match k.name.as_str() {
            "sectPr" => out.push(k),
            "body" | "p" | "pPr" | "tbl" | "tr" | "tc" => collect_sect(k, out),
            _ => {}
        }
    }
}

type Rep = (std::ops::Range<usize>, Vec<u8>);

/// 空要素の属性をその場で書き換える（他の属性は元のまま。`None` は外す）。
fn retag(el: &Raw, set: &[(&str, Option<String>)]) -> Result<Rep, SaveError> {
    if !el.is_empty_el() {
        return Err(SaveError::Unsupported(
            "中身のあるページ設定の要素は書き換えられません",
        ));
    }
    let pfx = el.prefix();
    let mut attrs = el.attrs.clone();
    for (k, v) in set {
        attrs.retain(|(a, _)| a != k);
        if let Some(v) = v {
            attrs.push((k.to_string(), v.clone()));
        }
    }
    let a: String = attrs
        .iter()
        .map(|(k, v)| format!(" {pfx}{k}=\"{}\"", esc(v)))
        .collect();
    Ok((el.start..el.end, format!("<{}{a}/>", el.qname).into_bytes()))
}

/// `name` の要素を `attrs` で直す。無ければ決まった順の位置に足す。
fn set_el(
    sp: &Raw,
    name: &str,
    attrs: &[(&str, Option<String>)],
    out: &mut Vec<Rep>,
) -> Result<(), SaveError> {
    if let Some(el) = sp.kid(name) {
        out.push(retag(el, attrs)?);
        return Ok(());
    }
    insert_el(sp, name, attrs, out)
}

fn insert_el(
    sp: &Raw,
    name: &str,
    attrs: &[(&str, Option<String>)],
    out: &mut Vec<Rep>,
) -> Result<(), SaveError> {
    if sp.is_empty_el() {
        return Err(SaveError::Unsupported("中身の無い節の設定には足せません"));
    }
    let pfx = sp.prefix();
    let rank = |n: &str| {
        SECT_ORDER
            .iter()
            .position(|o| *o == n)
            .unwrap_or(SECT_ORDER.len())
    };
    let at = sp
        .kids
        .iter()
        // mutants: equivalent — 同じ順位は同じ名前の要素だけで、足すのは無いときだけなので `>` と `>=` は同じ
        .find(|k| rank(&k.name) > rank(name))
        .map_or(sp.close_start, |k| k.start);
    let a: String = attrs
        .iter()
        .filter_map(|(k, v)| v.as_ref().map(|v| format!(" {pfx}{k}=\"{}\"", esc(v))))
        .collect();
    out.push((at..at, format!("<{pfx}{name}{a}/>").into_bytes()));
    Ok(())
}

pub(super) fn sections_xml(
    xml: &[u8],
    orig: &[Section],
    now: &[Section],
) -> Result<Vec<u8>, SaveError> {
    // 段落をつないで区切りが消えた節は、本文の XML からも消えている
    let orig: Vec<&Section> = match orig.len() > now.len() {
        true => now
            .iter()
            .filter_map(|s| orig.iter().find(|o| o.source == s.source))
            .collect(),
        false => orig.iter().collect(),
    };
    if orig.len() != now.len() {
        return Err(SaveError::Unsupported("節の追加はまだ保存できません"));
    }
    let root = parse_raw(xml)?;
    let mut sps = vec![];
    collect_sect(&root, &mut sps);
    if sps.len() != now.len() {
        return Err(SaveError::Broken);
    }
    let n = |v: u32| Some(v.to_string());
    let mut reps: Vec<Rep> = vec![];
    for ((sp, o), s) in sps.iter().zip(orig).zip(now) {
        if o == s {
            continue;
        }
        if (o.page_size, o.landscape) != (s.page_size, s.landscape) {
            let (w, h) = s
                .page_size
                .ok_or(SaveError::Unsupported("用紙の大きさを消すことはできません"))?;
            let orient = s.landscape.then(|| "landscape".to_string());
            set_el(
                sp,
                "pgSz",
                &[("w", n(w)), ("h", n(h)), ("orient", orient)],
                &mut reps,
            )?;
        }
        if o.margins != s.margins {
            let m = s
                .margins
                .ok_or(SaveError::Unsupported("余白を消すことはできません"))?;
            set_el(
                sp,
                "pgMar",
                &[
                    ("top", n(m[0])),
                    ("right", n(m[1])),
                    ("bottom", n(m[2])),
                    ("left", n(m[3])),
                ],
                &mut reps,
            )?;
        }
        if (o.columns, o.column_space) != (s.columns, s.column_space) {
            set_el(
                sp,
                "cols",
                &[("num", n(s.columns.max(1))), ("space", n(s.column_space))],
                &mut reps,
            )?;
        }
        if o.break_kind != s.break_kind {
            let v = match s.break_kind {
                SectionBreak::NextPage => "nextPage",
                SectionBreak::Continuous => "continuous",
                SectionBreak::EvenPage => "evenPage",
                SectionBreak::OddPage => "oddPage",
                SectionBreak::NextColumn => "nextColumn",
            };
            set_el(sp, "type", &[("val", Some(v.into()))], &mut reps)?;
        }
        if o.title_pg != s.title_pg {
            match (s.title_pg, sp.kid("titlePg")) {
                (true, None) => insert_el(sp, "titlePg", &[], &mut reps)?,
                (true, Some(el)) => reps.push(retag(el, &[("val", None)])?),
                (false, Some(el)) => reps.push((el.start..el.end, vec![])),
                (false, None) => {}
            }
        }
        for r in &o.header_footer_refs {
            if !s.header_footer_refs.iter().any(|x| x.rel_id == r.rel_id) {
                return Err(SaveError::Unsupported(
                    "ヘッダー・フッターの参照を外すことはまだ保存できません",
                ));
            }
        }
        for r in s
            .header_footer_refs
            .iter()
            .filter(|r| !o.header_footer_refs.iter().any(|x| x.rel_id == r.rel_id))
        {
            let name = match r.kind {
                HeaderFooterKind::Header => "headerReference",
                HeaderFooterKind::Footer => "footerReference",
            };
            let ty = match r.scope {
                HeaderFooterScope::Default => "default",
                HeaderFooterScope::First => "first",
                HeaderFooterScope::Even => "even",
            };
            let pfx = sp.prefix();
            let at = sp
                .kids
                .iter()
                .find(|k| k.name != "headerReference" && k.name != "footerReference")
                .map_or(sp.close_start, |k| k.start);
            if sp.is_empty_el() {
                return Err(SaveError::Unsupported("中身の無い節の設定には足せません"));
            }
            reps.push((
                at..at,
                format!(
                    "<{pfx}{name} {pfx}type=\"{ty}\" xmlns:r=\"{R}\" r:id=\"{}\"/>",
                    esc(&r.rel_id)
                )
                .into_bytes(),
            ));
        }
    }
    Ok(splice(xml, reps))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn href(kind: HeaderFooterKind, id: &str) -> HeaderFooterRef {
        HeaderFooterRef {
            kind,
            scope: HeaderFooterScope::Default,
            rel_id: id.into(),
            part: None,
        }
    }

    const HEAD: &str = "<w:headerReference w:type=\"default\" r:id=\"h\"/>";
    const FOOT: &str = "<w:footerReference w:type=\"default\" r:id=\"f\"/>";
    const SIZE: &str = "<w:pgSz w:w=\"100\" w:h=\"200\"/>";
    const GRID: &str = "<w:docGrid w:linePitch=\"360\"/>";

    fn doc(inner: &str) -> Vec<u8> {
        format!("<w:document><w:body><w:sectPr>{inner}</w:sectPr></w:body></w:document>")
            .into_bytes()
    }

    fn apply(xml: &[u8], orig: &Section, now: &Section) -> Result<String, SaveError> {
        sections_xml(xml, std::slice::from_ref(orig), std::slice::from_ref(now))
            .map(|v| String::from_utf8_lossy(&v).into_owned())
    }

    /// 足す要素はスキーマの順の位置に入り、ほかは元のまま。
    #[test]
    fn section_elements_are_added_in_schema_order() {
        let xml = doc(&format!("{HEAD}{SIZE}{GRID}"));
        let orig = Section {
            header_footer_refs: vec![href(HeaderFooterKind::Header, "h")],
            ..Default::default()
        };
        let mut now = orig.clone();
        now.columns = 2;
        now.column_space = 720;
        now.title_pg = true;
        now.header_footer_refs
            .push(href(HeaderFooterKind::Footer, "f"));
        let added = format!("<w:footerReference w:type=\"default\" xmlns:r=\"{R}\" r:id=\"f\"/>");
        let out = apply(&xml, &orig, &now).unwrap_or_default();
        let want = doc(&format!(
            "{HEAD}{added}{SIZE}<w:cols w:num=\"2\" w:space=\"720\"/><w:titlePg/>{GRID}"
        ));
        assert_eq!(out.as_bytes(), want);
    }

    /// 参照が2つある節に足すと、参照の並びの後ろに入る。元の参照は外せない。
    #[test]
    fn section_references_are_appended_and_never_dropped() {
        let xml = doc(&format!("{HEAD}{FOOT}{SIZE}"));
        let orig = Section {
            header_footer_refs: vec![
                href(HeaderFooterKind::Header, "h"),
                href(HeaderFooterKind::Footer, "f"),
            ],
            ..Default::default()
        };
        let mut now = orig.clone();
        now.header_footer_refs
            .push(href(HeaderFooterKind::Header, "g"));
        let added = format!("<w:headerReference w:type=\"default\" xmlns:r=\"{R}\" r:id=\"g\"/>");
        let out = apply(&xml, &orig, &now).unwrap_or_default();
        assert_eq!(out.as_bytes(), doc(&format!("{HEAD}{FOOT}{added}{SIZE}")));
        now.header_footer_refs.remove(0);
        assert!(matches!(
            apply(&xml, &orig, &now),
            Err(SaveError::Unsupported(_))
        ));
    }

    #[test]
    fn image_and_part_names_are_checked() {
        let mut cx = Ctx::new(None, "/word/document.xml");
        assert!(cx.target("/word/").is_err());
        assert!(cx.target("/word/../x.xml").is_err());
        assert!(cx.target("/other/x.xml").is_err());
        assert_eq!(cx.target("/word/x.xml").ok().as_deref(), Some("x.xml"));
        assert!(cx.add_part("/word/x.xml", vec![]).is_ok());
        assert!(cx.has("/word/x.xml"));
        assert!(cx.add_part("/word/x.xml", vec![]).is_err());
    }
}

//! コメントの保存（WR-M4-3a の続き）。新しいコメント・返信・解決の切り替え・削除を
//! `comments.xml`・`commentsExtended.xml`（Microsoft の拡張）・本文の範囲の印に書く。
//!
//! 資料に無い所（仮決め）: 拡張の部品の型は MS-DOCX の記述（関係 `…/office/2011/relationships/commentsExtended`、
//! 内容の種類 `…wordprocessingml.commentsExtended+xml`、`w15:commentEx @paraId @paraIdParent @done`）。Word での確認は手動確認待ち。
//!
//! shortcut: 元からあるコメントの本文・作成者の変更は保存できない（`Unsupported`）。

use super::body::open_tag_bytes;
use super::parts::{CT_WML, Ctx, DECL, R, W, append_to_root, rels_name};
use super::raw::{Raw, esc, parse_raw, splice};
use crate::edit::Editor;
use crate::edit::Pos;
use crate::model::{Block, Comment, Paragraph};
use ppew_core::package::Package;
use ppew_ooxml::SaveError;
use std::ops::Range;

const W14: &str = "http://schemas.microsoft.com/office/word/2010/wordml";
const W15: &str = "http://schemas.microsoft.com/office/word/2012/wordml";
const EXT_REL: &str = "http://schemas.microsoft.com/office/2011/relationships/commentsExtended";

type Reps = Vec<(Range<usize>, Vec<u8>)>;

fn no(msg: &'static str) -> SaveError {
    SaveError::Unsupported(msg)
}

/// 本文の rels から、型が `suffix` で終わる部品の名前を引く。
pub(super) fn find_rel(pkg: &Package, main: &str, suffix: &str) -> Option<String> {
    let xml = pkg.read_xml_part(&rels_name(main)).ok()?;
    let root = parse_raw(&xml).ok()?;
    let dir = main.rsplit_once('/').map_or("", |(d, _)| d);
    root.kids
        .iter()
        .filter(|k| k.name == "Relationship" && k.attr("TargetMode") != Some("External"))
        .find(|k| k.attr("Type").is_some_and(|t| t.ends_with(suffix)))
        .and_then(|k| k.attr("Target"))
        .map(|t| match t.strip_prefix('/') {
            Some(abs) => format!("/{abs}"),
            None => format!("{dir}/{t}"),
        })
        .filter(|p| pkg.contains(p))
}

fn comment_xml(pfx: &str, c: &Comment) -> Result<String, SaveError> {
    let mut inner = String::from_utf8_lossy(&super::body::blocks_xml(
        b"",
        pfx,
        "",
        &[],
        &[],
        &c.blocks,
        &Default::default(),
        &[],
    )?)
    .into_owned();
    if !matches!(c.blocks.last(), Some(Block::Paragraph(_))) {
        inner.push_str(&format!("<{pfx}p/>"));
    }
    let open = format!("<{pfx}p>");
    if let (Some(i), false) = (inner.rfind(&open), c.para_id.is_empty()) {
        inner = format!(
            "{}<{pfx}p xmlns:w14=\"{W14}\" w14:paraId=\"{}\">{}",
            &inner[..i],
            esc(&c.para_id),
            &inner[i + open.len()..]
        );
    }
    Ok(format!(
        "<{pfx}comment {pfx}id=\"{}\" {pfx}author=\"{}\" {pfx}date=\"{}\" {pfx}initials=\"{}\">{inner}</{pfx}comment>",
        c.id,
        esc(&c.author),
        esc(&c.date),
        esc(&c.initials)
    ))
}

fn ex_xml(pfx: &str, c: &Comment, all: &[Comment]) -> Result<String, SaveError> {
    let parent = match c.parent {
        Some(p) => {
            let pid = all
                .iter()
                .find(|o| o.id == p)
                .map(|o| o.para_id.as_str())
                .filter(|s| !s.is_empty())
                .ok_or(no("返信の親のコメントに paraId がありません"))?;
            format!(" {pfx}paraIdParent=\"{}\"", esc(pid))
        }
        None => String::new(),
    };
    Ok(format!(
        "<{pfx}commentEx {pfx}paraId=\"{}\"{parent} {pfx}done=\"{}\"/>",
        esc(&c.para_id),
        u8::from(c.resolved)
    ))
}

/// コメントの変更を `changes`・`cx` と本文（`main_xml`）へ反映する。変わっていなければ何もしない。
pub(super) fn save_comments(
    cx: &mut Ctx,
    ed: &Editor,
    pkg: &Package,
    main_xml: &mut Option<Vec<u8>>,
) -> Result<(), SaveError> {
    let doc = ed.document();
    let orig = ed.original_comments();
    if doc.comments == orig {
        return Ok(());
    }
    let main = doc.main_part.clone();
    let new: Vec<&Comment> = doc
        .comments
        .iter()
        .filter(|c| c.source.part.is_empty())
        .collect();
    let kept: Vec<&Comment> = doc
        .comments
        .iter()
        .filter(|c| !c.source.part.is_empty())
        .collect();
    let mut toggled: Vec<&Comment> = vec![];
    for c in &kept {
        let o = orig
            .iter()
            .find(|o| o.source == c.source && o.id == c.id)
            .ok_or(no("元に無いコメントです"))?;
        if (Comment {
            resolved: o.resolved,
            // 読み込んだコメントの印は本文の XML に残るので、編集で動いた範囲は見ない。
            range: o.range,
            ..(*c).clone()
        }) != *o
        {
            return Err(no("元からあるコメントの本文などの変更はまだ保存できません"));
        }
        if c.resolved != o.resolved {
            toggled.push(c);
        }
    }
    let deleted: Vec<&Comment> = orig
        .iter()
        // mutants: equivalent — 残すコメントは元と source・id の両方が一致し、同じ id はまとめて消えるので `&&` と `||` は同じ
        .filter(|o| !kept.iter().any(|c| c.source == o.source && c.id == o.id))
        .collect();
    if new.iter().any(|c| {
        orig.iter()
            .any(|o| o.para_id == c.para_id && !c.para_id.is_empty())
    }) {
        return Err(no("コメントの paraId が重なります"));
    }
    if new.iter().any(|c| c.parent.is_none() && c.range.is_none()) {
        return Err(no("範囲の無い新しいコメントは保存できません"));
    }

    // ---- comments.xml ----
    let existing = orig
        .first()
        .map(|c| c.source.part.clone())
        .filter(|p| pkg.contains(p))
        .or_else(|| find_rel(pkg, &main, "/comments"));
    let main_pfx = {
        let base = match main_xml.as_deref() {
            Some(x) => x.to_vec(),
            None => pkg.read_xml_part(&main).map_err(|_| SaveError::Broken)?,
        };
        parse_raw(&base)?
            .kid("body")
            .map_or("w:", |b| b.prefix())
            .to_string()
    };
    match existing {
        Some(part) => {
            let x = pkg.read_xml_part(&part).map_err(|_| SaveError::Broken)?;
            let r = parse_raw(&x)?;
            let pfx = r.prefix().to_string();
            let mut reps: Reps = vec![];
            for c in &deleted {
                let el = r.kids.get(c.source.index).ok_or(SaveError::Broken)?;
                if el.name != "comment" || el.attr("id") != Some(&c.id.to_string()) {
                    return Err(SaveError::Broken);
                }
                reps.push((el.start..el.end, vec![]));
            }
            let mut add = String::new();
            for c in &new {
                add.push_str(&comment_xml(&pfx, c)?);
            }
            let out = if r.is_empty_el() {
                append_to_root(&x, &add)?
            } else {
                reps.push((r.close_start..r.close_start, add.into_bytes()));
                splice(&x, reps)
            };
            cx.parts_replace(&part, out);
        }
        // mutants: equivalent — 部品が無ければ元のコメントも無く、新しいコメントが無ければ手前の一致で戻るので条件は常に真
        None if !new.is_empty() => {
            let part = format!("{}/comments.xml", cx.dir());
            let target = cx.target(&part)?;
            let mut add = String::new();
            for c in &new {
                add.push_str(&comment_xml("w:", c)?);
            }
            let xml =
                format!("{DECL}<w:comments xmlns:w=\"{W}\" xmlns:r=\"{R}\">{add}</w:comments>");
            cx.add_part(&part, xml.into_bytes())?;
            cx.add_rel(&main, "rIdPpewComments", "comments", &target);
            cx.add_override(&part, &format!("{CT_WML}.comments+xml"));
        }
        None => {}
    }

    // ---- commentsExtended.xml（親子と解決） ----
    let needs_ext = new.iter().any(|c| c.parent.is_some() || c.resolved) || !toggled.is_empty();
    match find_rel(pkg, &main, "/commentsExtended") {
        Some(part) => {
            let x = pkg.read_xml_part(&part).map_err(|_| SaveError::Broken)?;
            let r = parse_raw(&x)?;
            let pfx = r.prefix().to_string();
            let mut reps: Reps = vec![];
            for c in deleted.iter().filter(|c| !c.para_id.is_empty()) {
                for el in r
                    .kids
                    .iter()
                    .filter(|e| e.attr("paraId") == Some(c.para_id.as_str()))
                {
                    reps.push((el.start..el.end, vec![]));
                }
            }
            for c in &toggled {
                let el = r
                    .kids
                    .iter()
                    .find(|e| !c.para_id.is_empty() && e.attr("paraId") == Some(c.para_id.as_str()))
                    .ok_or(no("解決の状態を書く commentEx が元にありません"))?;
                let e = ex_xml(el.prefix(), c, &doc.comments)?;
                reps.push((el.start..el.end, e.into_bytes()));
            }
            let mut add = String::new();
            for c in new.iter().filter(|c| !c.para_id.is_empty()) {
                add.push_str(&ex_xml(&pfx, c, &doc.comments)?);
            }
            let out = if r.is_empty_el() {
                append_to_root(&x, &add)?
            } else {
                reps.push((r.close_start..r.close_start, add.into_bytes()));
                splice(&x, reps)
            };
            cx.parts_replace(&part, out);
        }
        None if needs_ext => {
            if toggled.iter().any(|c| c.para_id.is_empty()) {
                return Err(no("paraId の無いコメントの解決は保存できません"));
            }
            let mut add = String::new();
            for c in doc.comments.iter().filter(|c| !c.para_id.is_empty()) {
                add.push_str(&ex_xml("w15:", c, &doc.comments)?);
            }
            let part = format!("{}/commentsExtended.xml", cx.dir());
            let target = cx.target(&part)?;
            let xml = format!("{DECL}<w15:commentsEx xmlns:w15=\"{W15}\">{add}</w15:commentsEx>");
            cx.add_part(&part, xml.into_bytes())?;
            cx.add_rel_full(&main, "rIdPpewCommentsExt", EXT_REL, &target);
            cx.add_override(&part, &format!("{CT_WML}.commentsExtended+xml"));
        }
        None => {}
    }

    // ---- 本文の範囲の印 ----
    // 本文を書き直すと、段落を消した時などに元からあるコメントの印が無くなる。無くなった物は付け直す。
    let lost: Vec<&Comment> = match main_xml.as_deref() {
        Some(now) => {
            let before = pkg.read_xml_part(&main).map_err(|_| SaveError::Broken)?;
            let (before, now) = (parse_raw(&before)?, parse_raw(now)?);
            kept.iter()
                .filter(|c| c.parent.is_none() && c.range.is_some())
                .filter(|c| mark_count(&now, c.id) < mark_count(&before, c.id))
                .copied()
                .collect()
        }
        None => vec![],
    };
    if new.is_empty() && deleted.is_empty() && lost.is_empty() {
        return Ok(());
    }
    let base = match main_xml.take() {
        Some(x) => x,
        None => pkg.read_xml_part(&main).map_err(|_| SaveError::Broken)?,
    };
    let ids: Vec<i32> = deleted.iter().chain(&lost).map(|c| c.id).collect();
    let marked: Vec<&Comment> = new.iter().chain(&lost).copied().collect();
    *main_xml = Some(body_marks(&base, &main_pfx, &marked, &ids)?);
    Ok(())
}

/// コメント `id` の印（範囲の始まり・終わり・参照）の数。
fn mark_count(n: &Raw, id: i32) -> usize {
    let mark = matches!(
        n.name.as_str(),
        "commentRangeStart" | "commentRangeEnd" | "commentReference"
    );
    let here = usize::from(mark && id_of(n) == Some(id));
    here + n.kids.iter().map(|k| mark_count(k, id)).sum::<usize>()
}

fn id_of(n: &Raw) -> Option<i32> {
    n.attr("id").and_then(|v| v.trim().parse().ok())
}

/// 消したコメントの範囲の印と参照のランを外す。
fn removals(n: &Raw, ids: &[i32], out: &mut Reps) {
    for k in &n.kids {
        let hit = |i: Option<i32>| i.is_some_and(|i| ids.contains(&i));
        let remove = (matches!(k.name.as_str(), "commentRangeStart" | "commentRangeEnd")
            && hit(id_of(k)))
            || (k.name == "r"
                && k.kids
                    .iter()
                    .any(|c| c.name == "commentReference" && hit(id_of(c))));
        if remove {
            out.push((k.start..k.end, vec![]));
        } else {
            removals(k, ids, out);
        }
    }
}

/// `w:r` と、変更履歴の削除（`w:del`）の中か（`raw_runs` と同じ順）。
fn runs_in<'a>(n: &'a Raw, del: bool, out: &mut Vec<(&'a Raw, bool)>) {
    for c in n.kids.iter().filter(|c| c.name != "pPr") {
        if c.name == "r" {
            out.push((c, del))
        } else {
            runs_in(c, del || c.name == "del", out)
        }
    }
}

/// 段落 `para`（本文の `p` 要素 `praw` を読んだもの）の文字の位置に印を足す置き換えを作る。
/// 印は消した文字（`w:del`）の外に置く。
fn para_marks(
    xml: &[u8],
    praw: &Raw,
    para: &Paragraph,
    mut marks: Vec<(usize, String)>,
    out: &mut Reps,
) -> Result<(), SaveError> {
    let mut runs_raw = vec![];
    runs_in(praw, false, &mut runs_raw);
    if runs_raw.len() != para.runs.len() {
        return Err(SaveError::Broken);
    }
    marks.sort_by_key(|m| m.0);
    let total: usize = para.runs.iter().map(|r| r.text.chars().count()).sum();
    // `usize::MAX` は段落の末尾。
    for m in marks.iter_mut().filter(|m| m.0 == usize::MAX) {
        m.0 = total;
    }
    if marks.last().is_some_and(|m| m.0 > total) {
        return Err(no("コメントの範囲が段落の外です"));
    }
    let mut acc = 0usize;
    let live = || runs_raw.iter().zip(&para.runs).filter(|((_, del), _)| !del);
    for ((raw, _), run) in live() {
        let l = run.text.chars().count();
        let (before, rest): (Vec<_>, Vec<_>) = marks.into_iter().partition(|m| m.0 <= acc);
        marks = rest;
        if !before.is_empty() {
            let s: String = before.into_iter().map(|m| m.1).collect();
            out.push((raw.start..raw.start, s.into_bytes()));
        }
        let (inside, rest): (Vec<_>, Vec<_>) = marks.into_iter().partition(|m| m.0 < acc + l);
        marks = rest;
        if !inside.is_empty() {
            out.push((raw.start..raw.end, split_run(xml, raw, l, acc, inside)?));
        }
        acc += l;
    }
    if !marks.is_empty() {
        let s: String = marks.into_iter().map(|m| m.1).collect();
        if praw.is_empty_el() {
            let open = open_tag_bytes(xml, praw);
            let p = [&open, s.as_bytes(), format!("</{}>", praw.qname).as_bytes()].concat();
            out.push((praw.start..praw.end, p));
        } else {
            let at = live()
                .next_back()
                .map_or(praw.close_start, |((r, _), _)| r.end);
            out.push((at..at, s.into_bytes()));
        }
    }
    Ok(())
}

/// ランを印の所で切って印を挟む。`len` はランの文字数（読み込みと同じ数え方）。
fn split_run(
    xml: &[u8],
    raw: &Raw,
    len: usize,
    acc: usize,
    marks: Vec<(usize, String)>,
) -> Result<Vec<u8>, SaveError> {
    let pfx = raw.prefix();
    let rpr = raw.kid("rPr").map(|k| &xml[k.start..k.end]);
    let open = [&xml[raw.start..raw.open_end], rpr.unwrap_or_default()].concat();
    let close = format!("</{}>", raw.qname);
    let mut out = open.clone();
    let mut started = false; // 開いたランに中身があるか
    let mut marks = marks.into_iter().map(|(o, m)| (o - acc, m)).peekable();
    let mut at = 0;
    let mut cut = |at: usize, out: &mut Vec<u8>, started: &mut bool| {
        while let Some((_, m)) = marks.next_if(|m| m.0 <= at) {
            if *started {
                out.extend_from_slice(close.as_bytes());
            } else {
                out.truncate(out.len() - open.len());
            }
            out.extend(m.into_bytes());
            out.extend_from_slice(&open);
            *started = false;
        }
        marks.peek().map(|m| m.0)
    };
    for k in raw.kids.iter().filter(|k| k.name != "rPr") {
        let mut next = cut(at, &mut out, &mut started);
        if k.name != "t" {
            out.extend_from_slice(&xml[k.start..k.end]);
            started = true;
            at += usize::from(matches!(k.name.as_str(), "tab" | "br" | "cr"));
            continue;
        }
        let text = std::str::from_utf8(&xml[k.open_end..k.close_start])
            .ok()
            .and_then(|t| quick_xml::escape::unescape(t).ok())
            .ok_or(SaveError::Broken)?;
        let chars: Vec<char> = text.chars().collect();
        let end = at + chars.len();
        if next.is_none_or(|n| n >= end) {
            out.extend_from_slice(&xml[k.start..k.end]);
            started = true;
            at = end;
            continue;
        }
        let first = at;
        while at < end {
            let to = next.map_or(end, |n| n.min(end));
            let s: String = chars[at - first..to - first].iter().collect();
            out.extend(format!("<{pfx}t xml:space=\"preserve\">{}</{pfx}t>", esc(&s)).into_bytes());
            started = true;
            at = to;
            if at < end {
                next = cut(at, &mut out, &mut started);
            }
        }
    }
    // 数え方が読み込みと合わなければ、印を違う所に置かないように断る
    if at != len || cut(at, &mut out, &mut started).is_some() {
        return Err(SaveError::Broken);
    }
    out.extend_from_slice(close.as_bytes());
    Ok(out)
}

/// 本文に、新しいコメントの範囲の印と参照のランを足し、消したコメントの印を外す。
fn body_marks(
    xml: &[u8],
    pfx: &str,
    new: &[&Comment],
    deleted: &[i32],
) -> Result<Vec<u8>, SaveError> {
    let root = parse_raw(xml)?;
    let body = root.kid("body").ok_or(SaveError::Broken)?;
    // 変更履歴の印や新しいランで分けた後の並びは、書いた XML を読み直して合わせる
    let body_now = crate::docx::parse_document_xml(xml, "", &Default::default())
        .map_err(|_| SaveError::Broken)?
        .body;
    if body.kids.len() != body_now.len() {
        return Err(SaveError::Broken);
    }
    let mut reps: Reps = vec![];
    removals(&root, deleted, &mut reps);
    let mut per: std::collections::BTreeMap<usize, Vec<(usize, String)>> = Default::default();
    for c in new {
        let Some((from, to)) = c.range else {
            // 返信は印が無くても親につながる。
            if c.parent.is_some() {
                continue;
            }
            return Err(no("範囲の無い新しいコメントは保存できません"));
        };
        let id = c.id;
        // 印は段落にしか置けない。表などに当たった分は近くの段落へ寄せる。
        let near = |at: Pos| {
            let is_p = |i: &usize| body.kids.get(*i).is_some_and(|k| k.name == "p");
            if is_p(&at.block) {
                return Ok(at);
            }
            let after = (at.block..body.kids.len()).find(is_p);
            let found = after.map(|block| Pos { block, offset: 0 }).or_else(|| {
                let block = (0..at.block.min(body.kids.len())).rev().find(is_p)?;
                let offset = usize::MAX;
                Some(Pos { block, offset })
            });
            found.ok_or(())
        };
        // 段落が1つも無ければ、保存を止めずに印だけ省く。
        let (Ok(from), Ok(to)) = (near(from), near(to)) else {
            continue;
        };
        let to = to.max(from);
        per.entry(from.block).or_default().push((
            from.offset,
            format!("<{pfx}commentRangeStart {pfx}id=\"{id}\"/>"),
        ));
        per.entry(to.block).or_default().push((
            to.offset,
            format!(
                "<{pfx}commentRangeEnd {pfx}id=\"{id}\"/><{pfx}r><{pfx}commentReference {pfx}id=\"{id}\"/></{pfx}r>"
            ),
        ));
    }
    for (b, marks) in per {
        let (Some(Block::Paragraph(p)), Some(praw)) = (body_now.get(b), body.kids.get(b)) else {
            return Err(no("段落でない所へのコメントの保存はまだできません"));
        };
        if praw.name != "p" {
            return Err(SaveError::Broken);
        }
        para_marks(xml, praw, p, marks, &mut reps)?;
    }
    Ok(splice(xml, reps))
}

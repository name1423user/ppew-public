//! 変更履歴の表示（WR-M4-1a）と記録・承諾・却下（WR-M4-2a）。読み込んだ印（`Paragraph::revisions`）から、
//! 「すべて表示」「変更後のみ」「変更前」の文字列の並びを返す。記録・承諾・却下は下の `impl Editor`。

use crate::clipboard::Clip;
use crate::edit::{
    Edit, EditError, Editor, Pos, Step, char_len, divide_runs, insert_text, remove_range,
    slice_runs, split_runs,
};
use crate::model::{Align, Block, Document, Paragraph, RevisionKind, RevisionMark, Run, VertAlign};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevisionView {
    /// 挿入と削除の両方を印つきで見せる。
    AllMarkup,
    /// 変更後（挿入は残し、削除は消す）。
    Final,
    /// 変更前（挿入は消し、削除は残す）。
    Original,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegKind {
    Normal,
    Inserted,
    Deleted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub text: String,
    pub kind: SegKind,
}

/// 表示に出る文字を1つずつ。`(文字, 種類, 元の文字の番号)`。削除された文字は元の番号を持たない。
pub fn view_chars(p: &Paragraph, view: RevisionView) -> Vec<(char, SegKind, Option<usize>)> {
    let chars: Vec<char> = p.runs.iter().flat_map(|r| r.text.chars()).collect();
    let mut out = vec![];
    let deletes_at = |i: usize| {
        p.revisions
            .iter()
            .filter(move |m| m.kind == RevisionKind::Delete && m.start == i)
    };
    for i in 0..=chars.len() {
        if view != RevisionView::Final {
            for m in deletes_at(i) {
                let kind = if view == RevisionView::AllMarkup {
                    SegKind::Deleted
                } else {
                    SegKind::Normal
                };
                m.text.chars().for_each(|c| out.push((c, kind, None)));
            }
        }
        let Some(&c) = chars.get(i) else { break };
        let inserted = p
            .revisions
            .iter()
            .any(|m| m.kind == RevisionKind::Insert && (m.start..m.end).contains(&i));
        match (inserted, view) {
            (true, RevisionView::Original) => {}
            (true, RevisionView::AllMarkup) => out.push((c, SegKind::Inserted, Some(i))),
            _ => out.push((c, SegKind::Normal, Some(i))),
        }
    }
    out
}

/// 段落の文字列を、表示の種類に応じた断片に分ける（同じ種類は連結）。
pub fn segments(p: &Paragraph, view: RevisionView) -> Vec<Segment> {
    let mut out: Vec<Segment> = vec![];
    for (c, kind, _) in view_chars(p, view) {
        match out.last_mut() {
            Some(l) if l.kind == kind => l.text.push(c),
            _ => out.push(Segment {
                text: c.to_string(),
                kind,
            }),
        }
    }
    out
}

/// 配置用: 表示の文字列のラン（元の太字・斜体を引き継ぐ。削除された文字は書式なし）と、バイトごとの種類。
pub fn view_runs(p: &Paragraph, view: RevisionView) -> (Vec<Run>, Vec<SegKind>) {
    let fmt: Vec<&Run> = p
        .runs
        .iter()
        .flat_map(|r| r.text.chars().map(move |_| r))
        .collect();
    let (mut runs, mut kinds): (Vec<Run>, Vec<SegKind>) = (vec![], vec![]);
    for (c, kind, orig) in view_chars(p, view) {
        let src = orig.and_then(|i| fmt.get(i).copied());
        let same = |r: &Run, s: Option<&Run>| {
            let d = Run::default();
            let s = s.unwrap_or(&d);
            (r.bold, r.italic, &r.font, r.size, &r.color)
                == (s.bold, s.italic, &s.font, s.size, &s.color)
                && (r.underline, r.strike, r.vert_align) == (s.underline, s.strike, s.vert_align)
                && r.field == s.field
                && r.face == s.face
        };
        match runs.last_mut() {
            Some(r) if same(r, src) => r.text.push(c),
            _ => runs.push(Run {
                text: c.to_string(),
                bold: src.is_some_and(|s| s.bold),
                italic: src.is_some_and(|s| s.italic),
                font: src.and_then(|s| s.font.clone()),
                size: src.and_then(|s| s.size),
                color: src.and_then(|s| s.color.clone()),
                underline: src.is_some_and(|s| s.underline),
                strike: src.is_some_and(|s| s.strike),
                vert_align: src.and_then(|s| s.vert_align),
                field: src.and_then(|s| s.field.clone()),
                face: src.map(|s| s.face.clone()).unwrap_or_default(),
                ..Default::default()
            }),
        }
        kinds.extend(std::iter::repeat_n(kind, c.len_utf8()));
    }
    (runs, kinds)
}

pub fn view_text(p: &Paragraph, view: RevisionView) -> String {
    segments(p, view).into_iter().map(|s| s.text).collect()
}

/// 変更履歴の1件と、その本文のブロックの位置（表の中は表のブロックの位置）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionEntry {
    pub block: usize,
    pub mark: RevisionMark,
}

pub fn list(doc: &Document) -> Vec<RevisionEntry> {
    fn walk(blocks: &[Block], top: Option<usize>, out: &mut Vec<RevisionEntry>) {
        for (i, b) in blocks.iter().enumerate() {
            let block = top.unwrap_or(i);
            match b {
                Block::Paragraph(p) => out.extend(p.revisions.iter().map(|m| RevisionEntry {
                    block,
                    mark: m.clone(),
                })),
                Block::Table(t) => t
                    .rows
                    .iter()
                    .flat_map(|r| &r.cells)
                    .for_each(|c| walk(c, Some(block), out)),
                Block::Other(_) => {}
            }
        }
    }
    let mut out = vec![];
    walk(&doc.body, None, &mut out);
    out
}

// ---- 記録・承諾・却下（WR-M4-2a） ----
//
// shortcut: 記録できるのは1つの段落の中の文字の追加・削除、文字の書式の変更、段落の揃えの変更だけ（段落をまたぐ
// 削除は段落ごとの取り消し線で、貼り付けは貼った文字だけ挿入の印にする。段落記号の挿入・削除（Enter・段落の結合）は
// 印のモデルが無いので記録しない）。変更履歴のある段落に新しい記録を足した保存は `Unsupported`。読み込んだ
// `pPrChange` は、揃え以外も変わっていると却下できない（承諾はできる）。

/// 作成者名の初期値（設定で変える。D-xxx 仮決め: 記録を始めるときに呼び出し側が渡す）。
pub const DEFAULT_AUTHOR: &str = "るりあ";

pub(crate) struct Rec {
    author: String,
    date: String,
    next: i32,
}

impl Rec {
    fn id(&mut self) -> i32 {
        let i = self.next;
        self.next = self.next.saturating_add(1);
        i
    }
    pub(crate) fn mark(
        &mut self,
        kind: RevisionKind,
        start: usize,
        end: usize,
        text: String,
    ) -> RevisionMark {
        RevisionMark {
            id: self.id(),
            kind,
            author: self.author.clone(),
            date: self.date.clone(),
            start,
            end,
            text,
            old_format: None,
            old_style: None,
        }
    }
}

/// 文書の中で重ならない次の変更履歴の id。
pub(crate) fn next_revision_id(doc: &Document) -> i32 {
    list(doc)
        .iter()
        .map(|e| e.mark.id)
        .max()
        .map_or(0, |m| m.saturating_add(1))
}

fn text_of(p: &Paragraph, a: usize, b: usize) -> String {
    slice_runs(&p.runs, a, b)
        .iter()
        .map(|r| r.text.as_str())
        .collect()
}

/// 範囲を段落の長さに収め、挿入の `text` を本文から取り直す。
pub(crate) fn refresh_marks(p: &mut Paragraph) {
    let len = char_len(&p.runs);
    let mut marks = std::mem::take(&mut p.revisions);
    for m in &mut marks {
        m.start = m.start.min(len);
        m.end = m.end.min(len).max(m.start);
        if m.kind == RevisionKind::Insert {
            m.text = text_of(p, m.start, m.end);
        }
    }
    p.revisions = marks;
}

/// `at` に `n` 文字を入れた後の印の位置（記録しない普通の入力）。挿入の途中への入力は範囲が伸びる。
pub(crate) fn marks_after_insert(p: &mut Paragraph, at: usize, n: usize) {
    for m in &mut p.revisions {
        if m.kind == RevisionKind::Delete {
            if m.start > at {
                (m.start, m.end) = (m.start + n, m.end + n);
            }
        } else if m.start < m.end {
            if m.start >= at {
                (m.start, m.end) = (m.start + n, m.end + n);
            } else if m.end > at {
                m.end += n;
            }
        }
    }
    refresh_marks(p);
}

/// `a`〜`b` の文字を消した後の印の位置。範囲が空になった挿入・書式の印は捨てる。
pub(crate) fn marks_after_delete(p: &mut Paragraph, a: usize, b: usize) {
    let n = b.saturating_sub(a);
    let map = |x: usize| {
        if x <= a {
            x
        } else if x >= b {
            x - n
        } else {
            a
        }
    };
    // 同じ位置に集まる消した文字は、元の位置の順に並べる（作った順だと逆になる）。
    p.revisions.sort_by_key(|m| m.start);
    p.revisions.retain_mut(|m| {
        let ranged = m.start < m.end;
        (m.start, m.end) = (map(m.start), map(m.end));
        !(ranged && m.start == m.end && m.kind != RevisionKind::Delete)
    });
    refresh_marks(p);
}

/// 段落をまたぐ削除で、後ろの段落の `to` 以降の印を、つなぎ先の `base` から並べ直す。
pub(crate) fn tail_marks(marks: &[RevisionMark], to: usize, base: usize) -> Vec<RevisionMark> {
    marks
        .iter()
        .filter(|m| (m.start >= to || m.end > to) && para_mark_align(m).is_none())
        .map(|m| {
            let mut m = m.clone();
            m.start = base + m.start.saturating_sub(to);
            m.end = base + m.end.saturating_sub(to);
            m
        })
        .collect()
}

/// 段落を `pos` で分けたときの、前と後ろの印。範囲がまたぐ印は両方に分け、後ろ側に新しい id を付ける。
pub(crate) fn split_marks(
    marks: &[RevisionMark],
    pos: usize,
    next: &mut i32,
) -> (Vec<RevisionMark>, Vec<RevisionMark>) {
    let (mut l, mut r) = (vec![], vec![]);
    let shift = |m: &RevisionMark| RevisionMark {
        start: m.start.saturating_sub(pos),
        end: m.end.saturating_sub(pos),
        ..m.clone()
    };
    for m in marks {
        if m.kind == RevisionKind::Delete {
            if m.start <= pos {
                l.push(m.clone());
            } else {
                r.push(shift(m));
            }
        } else if m.start == m.end || m.end <= pos {
            l.push(m.clone());
        } else if m.start >= pos {
            r.push(shift(m));
        } else {
            l.push(RevisionMark {
                end: pos,
                ..m.clone()
            });
            let mut tail = shift(m);
            tail.start = 0;
            tail.id = *next;
            *next = next.saturating_add(1);
            r.push(tail);
        }
    }
    (l, r)
}

fn t_insert(p: &mut Paragraph, at: usize, text: &str, rec: &mut Rec) {
    let n = text.chars().count();
    if n == 0 {
        return;
    }
    insert_text(&mut p.runs, at, text);
    let own = p.revisions.iter().position(|m| {
        m.kind == RevisionKind::Insert && m.start < m.end && m.end == at && m.author == rec.author
    });
    marks_after_insert(p, at, n);
    let inside = p
        .revisions
        .iter()
        // mutants: equivalent — 範囲のある印は at から後ろへずれ、空の印は `at + n <= m.end` で外れるので `<` と `<=` は同じ
        .any(|m| m.kind == RevisionKind::Insert && m.start < at && at + n <= m.end);
    match own {
        Some(i) => p.revisions[i].end += n,
        None if inside => {}
        None => p
            .revisions
            .push(rec.mark(RevisionKind::Insert, at, at + n, String::new())),
    }
    refresh_marks(p);
}

fn remove_chars(p: &mut Paragraph, a: usize, b: usize) {
    p.runs = remove_range(&p.runs, a, b).into();
    marks_after_delete(p, a, b);
}

/// 記録つきの削除。挿入の印の中の文字は印ごと消し、それ以外は削除の印にして本文から外す。
fn t_delete(p: &mut Paragraph, a: usize, b: usize, rec: &mut Rec) {
    if a >= b {
        return;
    }
    let mut ins: Vec<(usize, usize)> = p
        .revisions
        .iter()
        .filter(|m| m.kind == RevisionKind::Insert && m.start < m.end)
        .map(|m| (m.start, m.end))
        .collect();
    ins.sort_unstable();
    let mut pieces: Vec<(usize, usize, bool)> = vec![];
    let mut cur = a;
    for (s, e) in ins {
        if e <= cur {
            continue;
        }
        if s >= b {
            break;
        }
        let ps = s.max(cur);
        if ps > cur {
            pieces.push((cur, ps, false));
        }
        let pe = e.min(b);
        pieces.push((ps, pe, true));
        cur = pe;
    }
    if cur < b {
        pieces.push((cur, b, false));
    }
    // 前に消した所をまたぐ削除は、そこで分ける（消した文字を元の順に並べるため）。
    let old: Vec<usize> = p
        .revisions
        .iter()
        .filter(|m| m.kind == RevisionKind::Delete)
        .map(|m| m.start)
        .collect();
    for (s, e, own_insert) in pieces.into_iter().rev() {
        let mut cuts: Vec<usize> = old.iter().copied().filter(|&c| s < c && c < e).collect();
        cuts.extend([s, e]);
        cuts.sort_unstable();
        cuts.dedup();
        for w in cuts.windows(2).rev() {
            let text = text_of(p, w[0], w[1]);
            // 印を足してから消す（`marks_after_delete` が位置の順に並べる）。
            if !own_insert {
                p.revisions
                    .push(rec.mark(RevisionKind::Delete, w[0], w[0], text));
            }
            remove_chars(p, w[0], w[1]);
        }
    }
}

/// 書式の変更の `RevisionMark::text`。ランの印は変更前の下線・取り消し線・上付き/下付き（`u` `s` `^` `_`）、
/// 段落の印（`pPrChange`、`start == end == 0`）は `¶` と変更前の揃え。
pub(crate) const PARA_MARK: char = '¶';

pub(crate) fn effects_code(r: &Run) -> String {
    let mut s = String::new();
    if r.underline {
        s.push('u');
    }
    if r.strike {
        s.push('s');
    }
    match r.vert_align {
        Some(VertAlign::Superscript) => s.push('^'),
        Some(VertAlign::Subscript) => s.push('_'),
        None => {}
    }
    s
}

const ALIGNS: [(Align, char); 5] = [
    (Align::Left, 'l'),
    (Align::Center, 'c'),
    (Align::Right, 'r'),
    (Align::Justify, 'j'),
    (Align::Distribute, 'd'),
];

pub(crate) fn para_code(align: Option<Align>) -> String {
    let c = ALIGNS.iter().find(|(a, _)| Some(*a) == align);
    std::iter::once(PARA_MARK)
        .chain(c.map(|(_, c)| *c))
        .collect()
}

/// 段落の印なら、変更前の揃え。
pub(crate) fn para_mark_align(m: &RevisionMark) -> Option<Option<Align>> {
    let code = m.text.strip_prefix(PARA_MARK)?;
    Some(
        ALIGNS
            .iter()
            .find(|(_, c)| code.starts_with(*c))
            .map(|(a, _)| *a),
    )
}

/// 書式の印が持つ変更前の書式をランに戻す。
pub(crate) fn restore_format(r: &mut Run, m: &RevisionMark) -> Result<(), EditError> {
    (r.bold, r.italic) = m.old_format.ok_or(EditError::OutOfRange)?;
    if let Some((font, size, color)) = &m.old_style {
        (r.font, r.size, r.color) = (font.clone(), *size, color.clone());
        r.face = Default::default();
    }
    r.underline = m.text.contains('u');
    r.strike = m.text.contains('s');
    r.vert_align = if m.text.contains('^') {
        Some(VertAlign::Superscript)
    } else if m.text.contains('_') {
        Some(VertAlign::Subscript)
    } else {
        None
    };
    Ok(())
}

/// `a`〜`b` の書式を `change` で変え、変えたランに変更前を持つ印を付ける。印がもうある所は最初の状態を残す。
fn t_format(p: &mut Paragraph, a: usize, b: usize, change: &dyn Fn(&mut Run), rec: &mut Rec) {
    let i = split_runs(&mut p.runs, a);
    let j = split_runs(&mut p.runs, b);
    let mut off: usize = p.runs.iter().take(i).map(|r| r.text.chars().count()).sum();
    for k in i..j {
        let Some(r) = p.runs.get_mut(k) else { break };
        let l = r.text.chars().count();
        let before = r.clone();
        change(r);
        let marked = p.revisions.iter().any(|m| {
            // mutants: equivalent — 空の印は `off + l <= m.end` と後の `l > 0` で効かないので `<` と `<=` は同じ
            m.kind == RevisionKind::Format && m.start <= off && off + l <= m.end && m.start < m.end
        });
        if before != *r && l > 0 && !marked {
            let mut m = rec.mark(RevisionKind::Format, off, off + l, effects_code(&before));
            m.old_format = Some((before.bold, before.italic));
            m.old_style = Some((before.font, before.size, before.color));
            p.revisions.push(m);
        }
        off += l;
    }
}

/// 記録中の置換: 該当の範囲を削除の印にして、置き換え後の文字を挿入の印で入れる（後ろの該当から）。
pub(crate) fn tracked_replace(
    para: &Paragraph,
    spans: &[(usize, usize)],
    with: &str,
    rec: &mut Rec,
) -> Paragraph {
    let mut p = para.clone();
    for &(a, b) in spans.iter().rev() {
        t_delete(&mut p, a, b, rec);
        t_insert(&mut p, a, with, rec);
    }
    p
}

impl Editor {
    /// 記録を始める（以後の `apply` が変更履歴になる）。`date` は ISO 8601（呼び出し側が現在時刻を渡す）。
    pub fn set_tracking(&mut self, author: &str, date: &str) {
        let a = if author.trim().is_empty() {
            DEFAULT_AUTHOR
        } else {
            author
        };
        self.tracking = Some((a.to_string(), date.to_string()));
    }

    pub fn stop_tracking(&mut self) {
        self.tracking = None;
    }

    pub fn is_tracking(&self) -> bool {
        self.tracking.is_some()
    }

    pub(crate) fn recorder(&self) -> Option<Rec> {
        let (author, date) = self.tracking.clone()?;
        Some(Rec {
            author,
            date,
            next: next_revision_id(self.document()).max(self.revision_floor),
        })
    }

    /// 記録中の `Edit`。記録の対象でない操作は `None`（普通に適用する）。
    pub(crate) fn tracked_plan(&self, edit: &Edit) -> Result<Option<Step>, EditError> {
        let Some(mut rec) = self.recorder() else {
            return Ok(None);
        };
        Ok(Some(match edit {
            Edit::InsertText { pos, text } => {
                let mut p = self.checked(*pos)?.clone();
                t_insert(&mut p, pos.offset, text, &mut rec);
                Step::Body(pos.block, 1, vec![Block::Paragraph(p)])
            }
            Edit::DeleteRange { from, to } => {
                // 段落をまたぐ削除は、段落ごとに取り消し線にする（段落記号の削除は記録しない: 段落はつながらず残る）
                let spans = self.spans(*from, *to)?;
                let mut with = vec![];
                for (b, s, e) in &spans {
                    let mut p = self.para(*b)?.clone();
                    t_delete(&mut p, *s, *e, &mut rec);
                    with.push(Block::Paragraph(p));
                }
                Step::Body(from.block, spans.len(), with)
            }
            Edit::SetRunFormat {
                from,
                to,
                bold,
                italic,
            } => self.tracked_runs(*from, *to, &mut rec, &|r| {
                r.bold = bold.unwrap_or(r.bold);
                r.italic = italic.unwrap_or(r.italic);
            })?,
            Edit::SetRunStyle {
                from,
                to,
                font,
                size,
                color,
            } => self.tracked_runs(*from, *to, &mut rec, &|r| {
                crate::edit::apply_style(r, font, *size, color)
            })?,
            Edit::SetRunEffects {
                from,
                to,
                underline,
                strike,
                vert_align,
            } => self.tracked_runs(*from, *to, &mut rec, &|r| {
                r.underline = underline.unwrap_or(r.underline);
                r.strike = strike.unwrap_or(r.strike);
                r.vert_align = vert_align.unwrap_or(r.vert_align);
            })?,
            Edit::SetAlign { from, to, align } => {
                let spans = self.spans(*from, *to)?;
                let mut with = vec![];
                for (b, _, _) in &spans {
                    let mut p = self.para(*b)?.clone();
                    let marked = p.revisions.iter().any(|m| para_mark_align(m).is_some());
                    if p.props.align != *align && !marked {
                        let mut m = rec.mark(RevisionKind::Format, 0, 0, para_code(p.props.align));
                        m.old_format = Some((false, false));
                        p.revisions.push(m);
                    }
                    p.props.align = *align;
                    with.push(Block::Paragraph(p));
                }
                Step::Body(from.block, spans.len(), with)
            }
            _ => return Ok(None),
        }))
    }

    fn tracked_runs(
        &self,
        from: Pos,
        to: Pos,
        rec: &mut Rec,
        change: &dyn Fn(&mut Run),
    ) -> Result<Step, EditError> {
        let spans = self.spans(from, to)?;
        let mut with = vec![];
        for (b, s, e) in &spans {
            let mut p = self.para(*b)?.clone();
            t_format(&mut p, *s, *e, change, rec);
            with.push(Block::Paragraph(p));
        }
        Ok(Step::Body(from.block, spans.len(), with))
    }

    /// 記録中の貼り付け。貼った文字を挿入の印にする（段落の分かれ目そのものは記録しない）。記録中でなければ `None`。
    pub(crate) fn tracked_paste(&self, pos: Pos, clip: &Clip) -> Result<Option<Step>, EditError> {
        let Some(mut rec) = self.recorder() else {
            return Ok(None);
        };
        let p = self.checked(pos)?;
        let lens: Vec<usize> = clip.paras.iter().map(|q| char_len(&q.runs)).collect();
        let Some(&last_len) = lens.last() else {
            return Ok(None);
        };
        let (head, mut tail) = divide_runs(&p.runs, pos.offset);
        crate::edit::keep_joined(&mut tail, &p.runs);
        let ins =
            |rec: &mut Rec, a: usize, b: usize| rec.mark(RevisionKind::Insert, a, b, String::new());
        let mut first = p.clone();
        first.runs = head.into();
        first.runs.extend(clip.paras[0].runs.iter().cloned());
        let mut with = vec![];
        if clip.paras.len() == 1 {
            first.runs.extend(tail);
            marks_after_insert(&mut first, pos.offset, last_len);
            let inside = first.revisions.iter().any(|m| {
                m.kind == RevisionKind::Insert
                    // mutants: equivalent — 範囲のある印は貼った分だけ後ろへずれるので、`<` と `<=` は同じ
                    && m.start < pos.offset
                    && pos.offset + last_len <= m.end
            });
            if last_len > 0 && !inside {
                first
                    .revisions
                    .push(ins(&mut rec, pos.offset, pos.offset + last_len));
            }
            refresh_marks(&mut first);
            with.push(Block::Paragraph(first));
        } else {
            let mut next = rec.next;
            let (l, r) = split_marks(&p.revisions, pos.offset, &mut next);
            rec.next = next;
            first.revisions = l;
            if lens[0] > 0 {
                first
                    .revisions
                    .push(ins(&mut rec, pos.offset, pos.offset + lens[0]));
            }
            refresh_marks(&mut first);
            with.push(Block::Paragraph(first));
            let n = clip.paras.len();
            for (i, q) in clip.paras.iter().enumerate().skip(1) {
                let mut q = q.clone();
                q.revisions = vec![];
                if i == n - 1 {
                    q.runs.extend(tail.clone());
                    q.revisions = r
                        .iter()
                        .map(|m| RevisionMark {
                            start: m.start + last_len,
                            end: m.end + last_len,
                            ..m.clone()
                        })
                        .collect();
                }
                if lens[i] > 0 {
                    q.revisions.push(ins(&mut rec, 0, lens[i]));
                }
                refresh_marks(&mut q);
                with.push(Block::Paragraph(q));
            }
            if let [Block::Paragraph(f), .., Block::Paragraph(l)] = &mut with[..] {
                self.divide_source(f, l);
            }
        }
        Ok(Some(Step::Body(pos.block, 1, with)))
    }

    /// 変更履歴 `id` を承諾する（挿入・削除・書式を確定）。
    pub fn accept_revision(&mut self, id: i32) -> Result<(), EditError> {
        self.resolve(Some(id), true)
    }

    /// 変更履歴 `id` を却下する（挿入は消し、削除は戻し、書式は元に戻す）。
    pub fn reject_revision(&mut self, id: i32) -> Result<(), EditError> {
        self.resolve(Some(id), false)
    }

    pub fn accept_all_revisions(&mut self) -> Result<(), EditError> {
        self.resolve(None, true)
    }

    pub fn reject_all_revisions(&mut self) -> Result<(), EditError> {
        self.resolve(None, false)
    }

    /// 本文全体（表のセルの中も）を1歩で書き換える。`only` が `None` なら全部、`Some` なら1件。
    fn resolve(&mut self, only: Option<i32>, accept: bool) -> Result<(), EditError> {
        let mut body = self.document().body.clone();
        let mut hit = 0usize;
        resolve_blocks(&mut body, only, accept, &mut hit)?;
        if only.is_some() && hit == 0 {
            return Err(EditError::OutOfRange);
        }
        if hit == 0 {
            return Ok(());
        }
        let done: Vec<_> = list(self.document())
            .iter()
            .filter(|e| only.is_none_or(|id| e.mark.id == id))
            .map(|e| (mark_key(&e.mark), accept))
            .collect();
        let n = self.document().body.len();
        self.run(Step::Body(0, n, body))?;
        // 保存が承諾と却下を見分ける控え（元に戻した分は印が残るので使われない）
        self.resolved.extend(done);
        Ok(())
    }
}

fn resolve_blocks(
    blocks: &mut [Block],
    only: Option<i32>,
    accept: bool,
    hit: &mut usize,
) -> Result<(), EditError> {
    for b in blocks {
        match b {
            Block::Paragraph(p) => resolve_para(
                p,
                &|m| only.is_none_or(|id| m.id == id).then_some(accept),
                hit,
            )?,
            Block::Table(t) => {
                for c in t.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
                    resolve_blocks(c, only, accept, hit)?;
                }
            }
            Block::Other(_) => {}
        }
    }
    Ok(())
}

/// 承諾か却下か（`true` が承諾）。キーは `mark_key`。
pub(crate) type Decisions = std::collections::BTreeMap<(u8, i32), bool>;

/// 印の種類（挿入 0・削除 1・文字の書式 2・段落の書式 3）と id。
pub(crate) fn mark_key(m: &RevisionMark) -> (u8, i32) {
    let k = match m.kind {
        RevisionKind::Insert => 0,
        RevisionKind::Delete => 1,
        RevisionKind::Format if para_mark_align(m).is_none() => 2,
        RevisionKind::Format => 3,
    };
    (k, m.id)
}

/// `p` の印のうち `pick` が `Some` を返すものを承諾（`true`）か却下する。
pub(crate) fn resolve_para(
    p: &mut Paragraph,
    pick: &dyn Fn(&RevisionMark) -> Option<bool>,
    hit: &mut usize,
) -> Result<(), EditError> {
    while let Some((i, accept)) = p
        .revisions
        .iter()
        .enumerate()
        .find_map(|(i, m)| pick(m).map(|a| (i, a)))
    {
        let m = p.revisions.remove(i);
        *hit += 1;
        if accept {
            continue;
        }
        match m.kind {
            RevisionKind::Insert => remove_chars(p, m.start, m.end),
            RevisionKind::Delete => {
                let n = m.text.chars().count();
                crate::edit::insert_beside_marks(p, m.start, &m.text);
                marks_after_insert(p, m.start, n);
                // 同じ位置で後に並ぶ消した文字は、戻した文字の後ろになる。
                for r in p.revisions.iter_mut().skip(i) {
                    if r.kind == RevisionKind::Delete && r.start == m.start {
                        (r.start, r.end) = (r.start + n, r.end + n);
                    }
                }
            }
            RevisionKind::Format => {
                if let Some(align) = para_mark_align(&m) {
                    m.old_format.ok_or(EditError::OutOfRange)?;
                    p.props.align = align;
                    continue;
                }
                let i = split_runs(&mut p.runs, m.start);
                let j = split_runs(&mut p.runs, m.end);
                for r in p.runs.iter_mut().take(j).skip(i) {
                    restore_format(r, &m)?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docx::{XmlLimits, parse_document_xml};

    fn doc() -> Document {
        let x = b"<w:document xmlns:w=\"w\"><w:body><w:p><w:r><w:t>ab</w:t></w:r><w:ins w:id=\"1\" w:author=\"A\" w:date=\"d\"><w:r><w:t>XY</w:t></w:r></w:ins><w:del w:id=\"2\" w:author=\"B\" w:date=\"d\"><w:r><w:delText>gone</w:delText></w:r></w:del><w:r><w:rPr><w:rPrChange w:id=\"3\" w:author=\"A\"/></w:rPr><w:t>cd</w:t></w:r></w:p></w:body></w:document>";
        parse_document_xml(x, "d", &XmlLimits::default()).unwrap()
    }

    #[test]
    fn views() {
        let d = doc();
        let Block::Paragraph(p) = &d.body[0] else {
            panic!()
        };
        assert_eq!(view_text(p, RevisionView::Final), "abXYcd");
        assert_eq!(view_text(p, RevisionView::Original), "abgonecd");
        let s = segments(p, RevisionView::AllMarkup);
        let kinds: Vec<_> = s.iter().map(|x| (x.text.as_str(), x.kind)).collect();
        assert_eq!(
            kinds,
            vec![
                ("ab", SegKind::Normal),
                ("XY", SegKind::Inserted),
                ("gone", SegKind::Deleted),
                ("cd", SegKind::Normal)
            ]
        );
    }

    #[test]
    fn list_has_authors_and_kinds() {
        let l = list(&doc());
        let k: Vec<_> = l
            .iter()
            .map(|e| (e.mark.kind, e.mark.author.as_str()))
            .collect();
        assert_eq!(
            k,
            vec![
                (RevisionKind::Insert, "A"),
                (RevisionKind::Delete, "B"),
                (RevisionKind::Format, "A")
            ]
        );
        assert_eq!(l[1].mark.text, "gone");
        assert_eq!(l[0].mark.text, "XY");
    }
}

#[cfg(test)]
#[path = "revisions_tests.rs"]
mod gap_tests;

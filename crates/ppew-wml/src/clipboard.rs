//! コピー・切り取り・貼り付けのモデル側（SPEC 114）。画面の OS クリップボードとの受け渡しは UI 側。
//!
//! 他のアプリから貼る文字は D-046 と同じく利用者の入力として扱う（Writer には評価する式が無い）。
//! 改行は段落に分け、タブ以外の制御文字（改ページ U+000C を含む）は落とす。

use crate::edit::{
    Edit, EditError, Editor, PASTE_MAX_CHARS, Pos, Step, char_len, divide_runs, keep_joined,
    split_runs,
};
use crate::model::{
    AbstractNum, Block, Comment, Document, Footnote, MdLink, NewImage, NoteRef, Num, Numbering,
    Paragraph, Run, Style, Table, Wrap,
};
use crate::revisions::{marks_after_insert, next_revision_id, refresh_marks, split_marks};
use std::collections::BTreeMap;

/// 書式つきの断片。1段落以上。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Clip {
    pub paras: Vec<Paragraph>,
    /// 段落が使うスタイル（継承元が先）と番号の定義。別の文書へ貼るときに足す。
    pub styles: Vec<Style>,
    pub numbering: Numbering,
    /// 参照している脚注・文末脚注の本文。
    pub notes: Vec<Footnote>,
    /// 範囲がまるごと入っているコメント。範囲の `block` は `paras` の番号。
    pub comments: Vec<Comment>,
    /// 範囲に節の区切りがある（向き・段組みの区切りは写せない）。
    pub section_break: bool,
}

impl Clip {
    pub fn plain_text(&self) -> String {
        let line = |p: &Paragraph| {
            let shown = p.runs.iter().filter(|r| !r.hidden);
            shown.map(|r| r.text.as_str()).collect::<String>()
        };
        self.paras.iter().map(line).collect::<Vec<_>>().join("\n")
    }
}

fn sanitize(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace(['\r', '\u{2028}', '\u{2029}'], "\n")
        .chars()
        .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
        .collect()
}

/// 読み込んだ画像のランを、貼る先でも保存できる「新しい画像」にする。番号は貼るときに付ける。
/// shortcut: 切り抜き・代わりの文字・効果は写らない。扱えない形式（emf など）の画像は写さない。
fn as_new_image(doc: &Document, r: &mut Run) {
    let Some(img) = r.image.and_then(|i| doc.images.get(i)) else {
        return;
    };
    let edit = r.picture.unwrap_or_default();
    let part = img.part.as_deref();
    let ext = part.and_then(|p| Some(p.rsplit_once('.')?.1.to_ascii_lowercase()));
    let ext = ext.filter(|e| ["png", "jpeg", "jpg", "gif", "bmp"].contains(&e.as_str()));
    let bytes = part.and_then(|p| doc.media.get(p));
    let (Some(ext), Some(bytes), Some((cx, cy))) = (ext, bytes, edit.size.or(img.size)) else {
        return;
    };
    r.new_image = Some(NewImage {
        id: 0,
        ext,
        bytes: bytes.to_vec(),
        cx,
        cy,
        wrap: (img.wrap != Wrap::Inline).then(|| img.wrap.clone()),
    });
    r.picture = Some(crate::model::PictureEdit {
        size: None,
        offset: edit.offset.or(img.offset),
    });
}

fn table_rows(t: &Table) -> impl Iterator<Item = Paragraph> + '_ {
    let cell = |blocks: &Vec<Block>| {
        let paras = blocks.iter().filter_map(|b| match b {
            Block::Paragraph(p) => {
                let shown = p.runs.iter().filter(|r| !r.hidden);
                Some(shown.map(|r| r.text.as_str()).collect())
            }
            _ => None,
        });
        paras.collect::<Vec<String>>().join(" ")
    };
    t.rows.iter().map(move |row| Paragraph {
        runs: vec![Run {
            text: row.cells.iter().map(cell).collect::<Vec<_>>().join("\t"),
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    })
}

impl Editor {
    pub fn copy(&self, from: Pos, to: Pos) -> Result<Clip, EditError> {
        self.clip(from, to, true)
    }

    /// `pictures` が偽なら画像の中身を写さない（書式を調べるだけの呼び出し向け）。
    fn clip(&self, from: Pos, to: Pos, pictures: bool) -> Result<Clip, EditError> {
        let mut paras = Vec::new();
        let mut clip = Clip::default();
        // 本文のブロック → (`paras` の番号, 写し始めの文字)
        let mut starts = BTreeMap::new();
        self.checked(from)?;
        self.checked(to)?;
        if from > to {
            return Err(EditError::OutOfRange);
        }
        for b in from.block..=to.block {
            // 表は、行ごとにセルをタブで区切った段落にする（書式と表の形は写らない）。
            if let Some(Block::Table(t)) = self.document().body.get(b) {
                paras.extend(table_rows(t));
                continue;
            }
            let mut p = self.para(b)?.clone();
            if pictures {
                crate::caption::detach_fields(&mut p);
                if b < to.block {
                    let end = p.break_source();
                    clip.section_break |= self.document().sections.iter().any(|x| {
                        !x.source.part.is_empty() && (x.source.part.as_str(), x.source.index) == end
                    });
                }
            }
            let s = if b == from.block { from.offset } else { 0 };
            let e = if b == to.block {
                to.offset
            } else {
                char_len(&p.runs)
            };
            // 文字の無いランは、削除で消える分（`from`〜`to` の内側）だけ写す。端のものは文書に残るので写さない
            let j = split_runs(&mut p.runs, e);
            if b == to.block && !self.takes_last_pictures(from, to) {
                p.runs.truncate(j);
            }
            let mut i = split_runs(&mut p.runs, s);
            // 行をまるごと選んだときは、行の頭の画像も消える（`DeleteRange`）ので写す
            let whole_lines = from.offset == 0 && to.offset == 0 && to.block > from.block;
            if b == from.block && !whole_lines {
                while p.runs.get(i).is_some_and(|r| r.text.is_empty()) {
                    i += 1;
                }
            }
            p.runs.drain(..i);
            starts.insert(b, (paras.len(), s, e));
            // 読み込んだ画像は元のランが無いと保存できないので、中身を写して新しい画像にする
            if pictures {
                p.runs
                    .iter_mut()
                    .for_each(|r| as_new_image(self.document(), r));
            }
            p.images.clear();
            p.source = Default::default();
            for r in &mut p.runs {
                r.source = Default::default();
                // 新しいリンクは `.md` と同じ形（`HYPERLINK` フィールド）で保存できる。
                // shortcut: 文書の中へのリンク（`url` なし）は写らない。
                if let Some(url) = r.link.take().and_then(|l| l.url) {
                    r.md_link = Some(MdLink { url, image: false });
                }
                r.image = None;
            }
            paras.push(p);
        }
        clip.paras = paras;
        if pictures {
            collect_defs(self.document(), &mut clip);
            collect_comments(self.document(), from, to, &starts, &mut clip);
        }
        Ok(clip)
    }

    /// 書式を調べるための写し（画像の中身は入らない）。
    pub fn copy_formats(&self, from: Pos, to: Pos) -> Result<Clip, EditError> {
        self.clip(from, to, false)
    }

    pub fn cut(&mut self, from: Pos, to: Pos) -> Result<Clip, EditError> {
        let clip = self.copy(from, to)?;
        // 記録中は消した文字が残るので、コメントもそのまま
        let gone: Vec<i32> = match self.tracking {
            Some(_) => vec![],
            None => clip.comments.iter().map(|c| c.id).collect(),
        };
        self.begin_group();
        let done = self.cut_text(from, to, &clip).and_then(|()| {
            if gone.is_empty() {
                return Ok(());
            }
            let mut left = self.document().comments.clone();
            left.retain(|c| !gone.contains(&c.id));
            self.run(Step::Comments(left))
        });
        self.end_group();
        done?;
        Ok(clip)
    }

    fn cut_text(&mut self, from: Pos, to: Pos, clip: &Clip) -> Result<(), EditError> {
        // 画像だけの行を切り取るとき、`DeleteRange` は画像を後ろの段落に残すので先に外す
        let mut first = self.para(from.block)?.clone();
        let moves = self.tracking.is_none()
            && from.offset == 0
            && to.offset == 0
            && to.block > from.block
            && char_len(&first.runs) == 0
            && clip.paras[0].runs.iter().any(|r| r.new_image.is_some());
        if !moves {
            return self.apply(Edit::DeleteRange { from, to });
        }
        first.runs = Vec::new().into();
        first.images.clear();
        self.run(Step::Body(from.block, 1, vec![Block::Paragraph(first)]))
            .and_then(|()| self.apply(Edit::DeleteRange { from, to }))
    }

    /// 書式つきで貼る。
    pub fn paste(&mut self, pos: Pos, clip: &Clip) -> Result<(), EditError> {
        let n = clip.paras.len();
        if n == 0 {
            return Ok(());
        }
        let chars: usize = clip.paras.iter().map(|p| char_len(&p.runs)).sum();
        if chars > PASTE_MAX_CHARS {
            return Err(EditError::TooLarge);
        }
        if pos.offset > char_len(&self.para(pos.block)?.runs) {
            return Err(EditError::OutOfRange);
        }
        let mut clip = clip.clone();
        let mut steps = self.import_defs(&mut clip);
        // 写した画像は、文書の中で重ならない番号にする
        let mut id = crate::image_edit::next_id(self.document());
        for r in clip.paras.iter_mut().flat_map(|p| &mut p.runs) {
            if let Some(img) = &mut r.new_image {
                img.id = id;
                id = id.saturating_add(1);
            }
        }
        let clip = &clip;
        steps.push(self.paste_body(pos, clip)?);
        if let Some(comments) = self.pasted_comments(pos, clip) {
            steps.push(Step::Comments(comments));
        }
        match steps.len() {
            1 => self.run(steps.remove(0)),
            _ => self.run(Step::Many(steps)),
        }
    }

    fn paste_body(&self, pos: Pos, clip: &Clip) -> Result<Step, EditError> {
        let n = clip.paras.len();
        let p = self.para(pos.block)?;
        if let Some(step) = self.tracked_paste(pos, clip)? {
            return Ok(step);
        }
        // 段落の頭に何段落か貼る: 貼る段落はコピー元の書式で前に入れ、いた段落はそのまま残す
        if n > 1 && pos.offset == 0 && char_len(&p.runs) > 0 {
            let mut rest = p.clone();
            let lead = &clip.paras[n - 1].runs;
            rest.runs = lead.iter().chain(&p.runs).cloned().collect();
            marks_after_insert(&mut rest, 0, char_len(lead));
            let mut with: Vec<Block> = clip.paras[..n - 1]
                .iter()
                .cloned()
                .map(Block::Paragraph)
                .collect();
            with.push(Block::Paragraph(rest));
            return Ok(Step::Body(pos.block, 1, with));
        }
        let (head, mut tail) = divide_runs(&p.runs, pos.offset);
        keep_joined(&mut tail, &p.runs);
        let mut first = p.clone();
        first.runs = head.into();
        first.runs.extend(clip.paras[0].runs.iter().cloned());
        // 空の段落へ何段落か貼るときは、1段落目もコピー元のスタイルと一覧にする。
        if n > 1 && char_len(&p.runs) == 0 {
            let from = &clip.paras[0];
            first.style_id.clone_from(&from.style_id);
            first.numbering.clone_from(&from.numbering);
            first.props.clone_from(&from.props);
        }
        let added = char_len(&clip.paras[0].runs);
        let mut with = vec![Block::Paragraph(first)];
        if n == 1 {
            if let Some(Block::Paragraph(f)) = with.first_mut() {
                f.runs.extend(tail);
                marks_after_insert(f, pos.offset, added);
            }
        } else {
            // 変更履歴の印は、付いている文字と一緒に分ける
            let (left, right) = if p.revisions.is_empty() {
                Default::default()
            } else {
                let mut next = next_revision_id(self.document()).max(self.revision_floor);
                split_marks(&p.revisions, pos.offset, &mut next)
            };
            let last = char_len(&clip.paras[n - 1].runs);
            with.extend(clip.paras[1..].iter().cloned().map(Block::Paragraph));
            if let Some(Block::Paragraph(l)) = with.last_mut() {
                // いた段落の後ろ半分は、その段落の書式のまま
                if char_len(&tail) > 0 {
                    l.style_id.clone_from(&p.style_id);
                    l.numbering.clone_from(&p.numbering);
                    l.props.clone_from(&p.props);
                }
                l.runs.extend(tail);
                l.revisions = right
                    .into_iter()
                    .map(|mut m| {
                        (m.start, m.end) = (m.start + last, m.end + last);
                        m
                    })
                    .collect();
                refresh_marks(l);
            }
            if let Some(Block::Paragraph(f)) = with.first_mut() {
                f.revisions = left;
                refresh_marks(f);
            }
            // 後ろの段落へ回る文字は、元の書式と書けない中身をこの段落から引く
            if let [Block::Paragraph(f), .., Block::Paragraph(l)] = &mut with[..] {
                self.divide_source(f, l);
            }
        }
        Ok(Step::Body(pos.block, 1, with))
    }

    /// 貼り付け先に無いスタイル・番号・脚注を用意して、`clip` の参照を合わせる。返すのは本文の前に当てる歩。
    /// 番号の定義は履歴の外で足す（使われない定義が残っても本文は変わらない）。
    fn import_defs(&mut self, clip: &mut Clip) -> Vec<Step> {
        let mut steps = vec![];
        let mut styles = self.document().styles.clone();
        let had = styles.len();
        let mut ids: BTreeMap<String, String> = BTreeMap::new();
        let mut added: BTreeMap<String, Style> = BTreeMap::new();
        for s in &clip.styles {
            let same = |t: &&Style| {
                t.is_paragraph == s.is_paragraph && t.name.eq_ignore_ascii_case(&s.name)
            };
            let found = styles
                .iter()
                .find(|t| t.id == s.id && same(t))
                .or_else(|| styles.iter().find(same));
            if let Some(t) = found {
                ids.insert(s.id.clone(), t.id.clone());
                continue;
            }
            let mut id = s.id.clone();
            while styles.iter().any(|t| t.id.eq_ignore_ascii_case(&id)) {
                id.push('_');
            }
            let new = Style {
                id: id.clone(),
                based_on: s.based_on.as_ref().and_then(|b| ids.get(b).cloned()),
                is_default: false,
                source: Default::default(),
                ..s.clone()
            };
            ids.insert(s.id.clone(), id);
            added.insert(s.id.clone(), s.clone());
            styles.push(new);
        }
        for p in &mut clip.paras {
            let Some(old) = p.style_id.clone() else {
                continue;
            };
            // 足すスタイルの色と書体は定義の保存に入らないので、文字に直接付ける。
            let chain = || {
                std::iter::successors(added.get(&old), |s| added.get(s.based_on.as_ref()?)).take(16)
            };
            let color = chain().find_map(|s| s.color.clone());
            let font = chain().find_map(|s| s.face.east_asia.clone().or(s.face.latin.clone()));
            for r in &mut p.runs {
                r.color = r.color.take().or_else(|| color.clone());
                r.font = r.font.take().or_else(|| font.clone());
            }
            p.style_id = ids.get(&old).cloned().or(Some(old));
        }
        if styles.len() > had {
            steps.push(Step::Styled(0, 0, vec![], styles));
        }
        self.import_numbering(clip);
        if let Some(notes) = self.import_notes(clip) {
            steps.push(Step::Note(0, 0, vec![], notes));
        }
        steps
    }

    fn import_numbering(&mut self, clip: &mut Clip) {
        let mut num = self.document().numbering.clone();
        let mut map: BTreeMap<u32, u32> = BTreeMap::new();
        let levels = |n: &Numbering, id: u32| {
            let a = n.nums.iter().find(|x| x.id == id)?.abstract_id;
            Some(n.abstracts.iter().find(|x| x.id == a)?.levels.clone())
        };
        let mut changed = false;
        for n in &clip.numbering.nums {
            let want = levels(&clip.numbering, n.id);
            if levels(&num, n.id) == want {
                continue;
            }
            let id = num.nums.iter().map(|x| x.id).max().unwrap_or(0) + 1;
            let abs = num
                .abstracts
                .iter()
                .map(|x| x.id)
                .max()
                .map_or(0, |m| m + 1);
            num.abstracts.push(AbstractNum {
                id: abs,
                levels: want.unwrap_or_default(),
            });
            num.nums.push(Num {
                id,
                abstract_id: abs,
            });
            map.insert(n.id, id);
            changed = true;
        }
        for r in clip.paras.iter_mut().filter_map(|p| p.numbering.as_mut()) {
            r.num_id = map.get(&r.num_id).copied().unwrap_or(r.num_id);
        }
        if changed {
            self.set_numbering(num);
        }
    }

    /// 本文にまだ参照がある脚注を写すときは、本文を複製して新しい id にする。
    fn import_notes(&self, clip: &mut Clip) -> Option<Vec<Footnote>> {
        let mut notes = self.document().footnotes.clone();
        let had = notes.len();
        let used = crate::notes::display_numbers(self.document());
        let mut next = notes.iter().map(|n| n.id).max().unwrap_or(0).max(0);
        for r in clip.paras.iter_mut().flat_map(|p| &mut p.runs) {
            let Some(of) = r.note_ref else { continue };
            let is = |n: &&Footnote| (n.id, n.endnote) == (of.id, of.endnote);
            let Some(src) = clip.notes.iter().find(is) else {
                continue;
            };
            let here = notes.iter().find(is);
            if here.is_some_and(|n| n.blocks == src.blocks) && !used.iter().any(|u| u.0 == of) {
                continue;
            }
            next += 1;
            let mut blocks = src.blocks.clone();
            for b in &mut blocks {
                if let Block::Paragraph(p) = b {
                    p.source = Default::default();
                    p.runs
                        .iter_mut()
                        .for_each(|r| r.source = Default::default());
                }
            }
            notes.push(Footnote {
                id: next,
                endnote: of.endnote,
                blocks,
                source: Default::default(),
            });
            r.note_ref = Some(NoteRef { id: next, ..of });
        }
        (notes.len() > had).then_some(notes)
    }

    fn pasted_comments(&self, pos: Pos, clip: &Clip) -> Option<Vec<Comment>> {
        if clip.comments.is_empty() {
            return None;
        }
        let mut all = self.document().comments.clone();
        let mut ids: BTreeMap<i32, i32> = BTreeMap::new();
        let at = |p: Pos| Pos {
            block: pos.block + p.block,
            offset: p.offset + if p.block == 0 { pos.offset } else { 0 },
        };
        for c in &clip.comments {
            let mut new = self.copied_comment(c, &all);
            new.parent = c.parent.and_then(|p| ids.get(&p).copied());
            new.range = c.range.map(|(a, b)| (at(a), at(b)));
            ids.insert(c.id, new.id);
            all.push(new);
        }
        Some(all)
    }

    /// 文字だけを貼る。書式は挿入位置の直前の文字と同じ、段落の書式は貼る先と同じ。
    pub fn paste_text(&mut self, pos: Pos, text: &str) -> Result<(), EditError> {
        if text.chars().count() > PASTE_MAX_CHARS {
            return Err(EditError::TooLarge);
        }
        let p = self.para(pos.block)?;
        let mut like = Run::default();
        let mut acc = 0;
        for r in &p.runs {
            let l = r.text.chars().count();
            if pos.offset > acc {
                like = Run {
                    bold: r.bold,
                    italic: r.italic,
                    underline: r.underline,
                    strike: r.strike,
                    vert_align: r.vert_align,
                    ..Default::default()
                };
            }
            acc += l;
            if pos.offset <= acc {
                break;
            }
        }
        let paras = sanitize(text)
            .split('\n')
            .map(|line| Paragraph {
                style_id: p.style_id.clone(),
                numbering: p.numbering.clone(),
                props: p.props.clone(),
                runs: if line.is_empty() {
                    vec![].into()
                } else {
                    vec![Run {
                        text: line.to_string(),
                        ..like.clone()
                    }]
                    .into()
                },
                ..Default::default()
            })
            .collect();
        self.paste(
            pos,
            &Clip {
                paras,
                ..Default::default()
            },
        )
    }
}

/// 段落が使うスタイル（継承元が先）・番号の定義・脚注の本文を `clip` に添える。
fn collect_defs(doc: &Document, clip: &mut Clip) {
    for p in &clip.paras {
        let mut chain = vec![];
        let mut next = p.style_id.as_deref();
        while let Some(s) = next.and_then(|id| doc.styles.iter().find(|s| s.id == id)) {
            if chain.len() >= 16 {
                break;
            }
            chain.push(s);
            next = s.based_on.as_deref();
        }
        for s in chain.into_iter().rev() {
            if !clip.styles.iter().any(|x| x.id == s.id) {
                clip.styles.push(s.clone());
            }
        }
        if let Some(r) = &p.numbering
            && let Some(n) = doc.numbering.nums.iter().find(|n| n.id == r.num_id)
            && !clip.numbering.nums.contains(n)
        {
            clip.numbering.nums.push(n.clone());
            let a = doc
                .numbering
                .abstracts
                .iter()
                .find(|a| a.id == n.abstract_id);
            clip.numbering.abstracts.extend(a.cloned());
        }
        for of in p.runs.iter().filter_map(|r| r.note_ref) {
            let n = doc
                .footnotes
                .iter()
                .find(|n| (n.id, n.endnote) == (of.id, of.endnote));
            clip.notes.extend(n.cloned());
        }
    }
}

/// 範囲がまるごと `from`〜`to` に入るコメントを、`paras` の中の位置にして添える。
fn collect_comments(
    doc: &Document,
    from: Pos,
    to: Pos,
    starts: &BTreeMap<usize, (usize, usize, usize)>,
    clip: &mut Clip,
) {
    let at = |p: Pos| {
        let &(para, s, e) = starts.get(&p.block)?;
        (s..=e).contains(&p.offset).then(|| Pos {
            block: para,
            offset: p.offset - s,
        })
    };
    for c in &doc.comments {
        let Some((a, b)) = c.range.filter(|&(a, b)| from <= a && b <= to && a < b) else {
            continue;
        };
        if let (Some(a), Some(b)) = (at(a), at(b)) {
            clip.comments.push(Comment {
                range: Some((a, b)),
                ..c.clone()
            });
        }
    }
}

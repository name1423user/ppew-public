//! 編集の操作と元に戻す・やり直す（PLAN writer M3-T01、AC-025。形は Sheets の D-043 と同じ）。
//!
//! すべての編集は「本文の `at` から `remove` 個のブロックを `with` に差し替える」に落とし、
//! 差し替えられた元のブロックを控えて逆操作にする。履歴は 200 回（超えたら古いものを捨てる）。
//! 保存へ伝える変更箇所は開いた時の本文と比べて決める（全部戻せば保存はバイト単位で同じ）。

use crate::cell_edit::CellAt;
use crate::model::{
    Align, Block, Comment, Document, Footnote, FormField, HeaderFooter, Numbering, ParaProps,
    Paragraph, RevisionKind, Run, Section, Source, Style, Table, VertAlign,
};
use crate::revisions::{
    marks_after_delete, marks_after_insert, next_revision_id, refresh_marks, split_marks,
    tail_marks,
};
use std::collections::VecDeque;

pub const UNDO_LIMIT: usize = 200;
/// 貼り付けられる文字数の上限。
pub const PASTE_MAX_CHARS: usize = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    /// 本文（`Document::body`）のブロックの位置。
    pub block: usize,
    /// 段落の中の文字（char）の位置。
    pub offset: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    NoSuchBlock,
    NotParagraph,
    NotTable,
    OutOfRange,
    TooLarge,
    NoSuchStyle,
    NoSuchNumbering,
    StyleName,
    NoEvenOdd,
    NoSuchField,
    Tracking,
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            EditError::NoSuchBlock => "その位置に段落がありません",
            EditError::NotParagraph => "段落でない所は編集できません",
            EditError::NotTable => "表でない所は表として編集できません",
            EditError::OutOfRange => "範囲が正しくありません",
            EditError::TooLarge => "大きすぎて貼り付けられません",
            EditError::NoSuchStyle => "そのスタイルがありません",
            EditError::NoSuchNumbering => "その番号の定義がありません",
            EditError::StyleName => "スタイルの名前が空か長すぎるか、同じ名前があります",
            EditError::NoEvenOdd => "この文書は奇数ページと偶数ページを分ける設定ではありません",
            EditError::NoSuchField => "その入力欄がありません",
            EditError::Tracking => "変更履歴の記録中は、入力欄を記入できません",
        })
    }
}

impl std::error::Error for EditError {}

#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    /// 入力欄（`Document::form_fields` の番号）の文章を置き換える。
    FillField {
        index: usize,
        text: String,
    },
    /// 改行を含めない（段落は `SplitParagraph`）。
    InsertText {
        pos: Pos,
        text: String,
    },
    /// `from`〜`to`（`to` は含めない）を消す。段落をまたぐと前後がつながる。
    DeleteRange {
        from: Pos,
        to: Pos,
    },
    /// ランの書式。`None` は変えない。
    SetRunFormat {
        from: Pos,
        to: Pos,
        bold: Option<bool>,
        italic: Option<bool>,
    },
    /// ランのフォント名・大きさ（半ポイント）・文字色（`RRGGBB`）。外側の `None` は変えない。
    /// 内側の `None`（`Some(None)`）は直接指定を外してスタイルに戻す。
    SetRunStyle {
        from: Pos,
        to: Pos,
        font: Option<Option<String>>,
        size: Option<Option<u32>>,
        color: Option<Option<String>>,
    },
    /// ランの下線・取り消し線・上付き/下付き。外側の `None` は変えない。
    /// `vert_align` の `Some(None)` は直接指定を外す。
    SetRunEffects {
        from: Pos,
        to: Pos,
        underline: Option<bool>,
        strike: Option<bool>,
        vert_align: Option<Option<VertAlign>>,
    },
    /// `from`〜`to` にかかる段落すべての揃え（1歩で戻る。`None` はスタイルに戻す）。
    SetAlign {
        from: Pos,
        to: Pos,
        align: Option<Align>,
    },
    SetParaProps {
        block: usize,
        props: ParaProps,
    },
    SplitParagraph {
        pos: Pos,
    },
    /// ブロックの差し替え（貼り付けと逆操作の土台）。
    Replace {
        at: usize,
        remove: usize,
        with: Vec<Block>,
    },
}

/// 選択の文字すべてに掛かっている飾り（`Editor::run_effects`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RunEffects {
    pub underline: bool,
    pub strike: bool,
    pub vert_align: Option<VertAlign>,
}

/// 履歴の1歩。本文の差し替えのほか、節・ヘッダーフッターの置き換えも1歩で戻せる。
#[derive(Debug, Clone)]
pub(crate) enum Step {
    Body(usize, usize, Vec<Block>),
    /// 表のセルの中身の差し替え（表全体は写さない）。
    Cell(CellAt, Vec<Block>),
    /// 節とヘッダーフッターをまとめて置き換える（新しいヘッダーは節の参照も増えるので一緒に戻す）。
    Layout(Vec<Section>, Vec<HeaderFooter>),
    /// 見開きの余白（`mirrorMargins`）。
    Mirror(bool),
    /// コメントの一覧を置き換える。
    Comments(Vec<Comment>),
    /// 入力欄の番号と文章。
    Fill(usize, String),
    /// 本文の差し替えと脚注の一覧の置き換えをまとめて1歩にする（脚注の追加・削除）。
    Note(usize, usize, Vec<Block>, Vec<Footnote>),
    /// 本文の差し替えとスタイルの定義の置き換えをまとめて1歩にする。
    Styled(usize, usize, Vec<Block>, Vec<Style>),
    /// 本文の差し替えでコメントの範囲も動いた。戻す時は範囲ごと置き換える。
    Anchored(Box<Step>, Vec<Comment>),
    /// まとめて1回で戻す歩（当てる順）。
    Many(Vec<Step>),
}

/// 段落の文字をつないだ並び（段落の間は改行、表は1字）。
fn flat(blocks: &[Block]) -> Vec<char> {
    let mut out = vec![];
    for (i, b) in blocks.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        match b {
            Block::Paragraph(p) => out.extend(p.runs.iter().flat_map(|r| r.text.chars())),
            _ => out.push('\u{1}'),
        }
    }
    out
}

fn map_table(t: &mut Table, f: &mut dyn FnMut(&mut Paragraph, usize, usize)) {
    for b in t
        .rows
        .iter_mut()
        .flat_map(|r| &mut r.cells)
        .flat_map(|c| c.iter_mut())
    {
        match b {
            Block::Paragraph(p) => {
                let len = char_len(&p.runs);
                f(p, 0, len);
            }
            Block::Table(t) => map_table(t, f),
            Block::Other(_) => {}
        }
    }
}

fn block_len(b: &Block) -> usize {
    match b {
        Block::Paragraph(p) => char_len(&p.runs),
        _ => 1,
    }
}

/// `at` から `old` を `new` に差し替えたときの位置の移り先。変わらなかった頭と尻を手がかりにする。
struct Moved<'a> {
    at: usize,
    removed: usize,
    old: &'a [Block],
    new: &'a [Block],
    old_len: usize,
    new_len: usize,
    head: usize,
    tail: usize,
}

impl<'a> Moved<'a> {
    fn new(at: usize, old: &'a [Block], new: &'a [Block]) -> Self {
        let (a, b) = (flat(old), flat(new));
        let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let max = a.len().min(b.len()) - head;
        let tail = a.iter().rev().zip(b.iter().rev());
        let tail = tail.take(max).take_while(|(x, y)| x == y).count();
        Self {
            at,
            removed: old.len(),
            old,
            new,
            old_len: a.len(),
            new_len: b.len(),
            head,
            tail,
        }
    }

    /// `end` は範囲の終わり。境目に打った文字は範囲に入れない。
    fn map(&self, p: Pos, end: bool) -> Pos {
        if p.block < self.at {
            return p;
        }
        if p.block >= self.at + self.removed {
            let block = p.block - self.removed + self.new.len();
            return Pos { block, ..p };
        }
        let before = &self.old[..p.block - self.at];
        let f = before.iter().map(|b| block_len(b) + 1).sum::<usize>() + p.offset;
        let in_head = f <= self.head;
        let in_tail = f + self.tail >= self.old_len;
        let f = if in_head && (end || !in_tail) {
            f
        } else if in_tail {
            f + self.new_len - self.old_len
        } else if end {
            self.new_len - self.tail
        } else {
            self.head
        };
        // 印は段落にしか置けないので、表に当たったら次の段落の頭へ。
        let (mut rest, mut skip) = (f, false);
        for (i, b) in self.new.iter().enumerate() {
            let l = block_len(b);
            if skip || rest <= l {
                if matches!(b, Block::Paragraph(_)) {
                    let offset = if skip { 0 } else { rest };
                    return Pos {
                        block: self.at + i,
                        offset,
                    };
                }
                skip = true;
                continue;
            }
            rest -= l + 1;
        }
        // 差し替えた所に段落が無い
        Pos {
            block: self.at + self.new.len(),
            offset: 0,
        }
    }
}

/// 本文が `old` から `new` に変わった所（元に戻す・やり直すの後にキャレットを置く位置）。
/// `text` が偽なら書式などだけの変化で、`pos` は変わった最初のブロックの頭、`end` はその範囲の終わり。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub cell: Option<CellAt>,
    pub pos: Pos,
    pub text: bool,
    pub end: usize,
}

/// 変わっていなければ `None`。表の中の変化はそのセルを指す。
pub fn changed_at(old: &[Block], new: &[Block]) -> Option<Change> {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    if head == old.len() && head == new.len() {
        return None;
    }
    let max = old.len().min(new.len()) - head;
    let tail = old.iter().rev().zip(new.iter().rev()).take(max);
    let tail = tail.take_while(|(a, b)| a == b).count();
    let (a, b) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    if let ([Block::Table(x)], [Block::Table(y)]) = (a, b) {
        for (row, r) in y.rows.iter().enumerate() {
            for (cell, now) in r.cells.iter().enumerate() {
                let was = x.rows.get(row).and_then(|r| r.cells.get(cell));
                if was == Some(now) {
                    continue;
                }
                let inner = changed_at(was.map_or(&[], |w| &w[..]), now)?;
                let at = CellAt {
                    block: head,
                    row,
                    cell,
                };
                return Some(Change {
                    cell: Some(at),
                    ..inner
                });
            }
        }
        // 残ったセルが同じで行・列が減った（足した行を戻した）ときは、最後のセルへ。
        let cells = |t: &Table| t.rows.iter().map(|r| r.cells.len()).sum::<usize>();
        if cells(y) < cells(x)
            && let Some(last) = y.rows.last().and_then(|r| r.cells.last())
        {
            let pos = crate::cell_edit::cell_range(last).1;
            let row = y.rows.len() - 1;
            return Some(Change {
                cell: Some(CellAt {
                    block: head,
                    row,
                    cell: y.rows[row].cells.len() - 1,
                }),
                pos,
                text: true,
                end: pos.block + 1,
            });
        }
    }
    let moved = Moved::new(head, a, b);
    let text = a.len() != b.len() || flat(a) != flat(b);
    let pos = if b.is_empty() && head > 0 {
        // 段落が無くなった: 前の段落の終わり。
        Pos {
            block: head - 1,
            offset: block_len(&new[head - 1]),
        }
    } else if text {
        // 変わった文字の終わり（打ったものが戻ればその場所、やり直せばその後ろ）。
        let mut rest = moved.new_len - moved.tail;
        let mut at = Pos {
            block: head,
            offset: 0,
        };
        for (i, blk) in b.iter().enumerate() {
            let len = block_len(blk);
            at = Pos {
                block: head + i,
                offset: rest.min(len),
            };
            if rest <= len {
                break;
            }
            rest -= len + 1;
        }
        at
    } else {
        Pos {
            block: head,
            offset: 0,
        }
    };
    Some(Change {
        cell: None,
        pos,
        text,
        end: head + b.len(),
    })
}

#[derive(Debug, Clone)]
pub struct Editor {
    doc: Document,
    pub(crate) original: Vec<Block>,
    /// 段落の無い文書を開いて空の段落を足したときの、開いた直後の本文（`is_modified` の比べ先）。
    padded: Option<Vec<Block>>,
    original_styles: Vec<Style>,
    original_numbering: Numbering,
    original_sections: Vec<Section>,
    original_mirror_margins: bool,
    original_track_revisions: bool,
    original_headers_footers: Vec<HeaderFooter>,
    original_footnotes: Vec<Footnote>,
    original_comments: Vec<Comment>,
    original_fields: Vec<FormField>,
    /// 変更履歴の記録中の `(作成者名, 日時)`（WR-M4-2a。`None` は記録しない）。
    pub(crate) tracking: Option<(String, String)>,
    /// 承諾・却下した印（保存が使う）。
    pub(crate) resolved: crate::revisions::Decisions,
    /// 新しい変更履歴の id の下限（セルの編集で、文書全体と重ならないようにする）。
    pub(crate) revision_floor: i32,
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    /// まとめている最中なら、これまでの歩数。
    group: Option<usize>,
}

/// 本文の終わり。最後が節の設定（本文直下の `sectPr`）なら、その前。
pub(crate) fn end_of_text(doc: &Document) -> usize {
    let sect = matches!(doc.body.last(), Some(Block::Other(s))
        if doc.sections.iter().any(|x| x.source == *s));
    doc.body.len() - usize::from(sect)
}

pub(crate) fn char_len(runs: &[Run]) -> usize {
    runs.iter().map(|r| r.text.chars().count()).sum()
}

fn byte_idx(s: &str, n: usize) -> usize {
    s.char_indices().nth(n).map_or(s.len(), |(i, _)| i)
}

/// `offset` の位置にランの境目を作り、その境目の直後のランの位置を返す。
pub(crate) fn split_runs(runs: &mut Vec<Run>, offset: usize) -> usize {
    let mut acc = 0;
    for i in 0..runs.len() {
        let l = runs[i].text.chars().count();
        if offset == acc {
            return i;
        }
        if offset < acc + l {
            // フィールドは割らない（割ると番号が2つになる）
            if runs[i].new_field.is_some() {
                return i + 1;
            }
            let at = byte_idx(&runs[i].text, offset - acc);
            let mut tail = runs[i].clone();
            tail.text = runs[i].text.split_off(at);
            runs.insert(i + 1, tail);
            return i + 1;
        }
        acc += l;
    }
    runs.len()
}

pub(crate) fn slice_runs(runs: &[Run], a: usize, b: usize) -> Vec<Run> {
    let mut v = runs.to_vec();
    let j = split_runs(&mut v, b);
    v.truncate(j);
    let i = split_runs(&mut v, a);
    v.drain(..i);
    v
}

/// `a` から後ろのラン。`a` の位置と段落の末尾の、文字の無いランも含む。
pub(crate) fn runs_from(runs: &[Run], a: usize) -> Vec<Run> {
    let mut v = runs.to_vec();
    let i = split_runs(&mut v, a);
    v.split_off(i)
}

/// `a`〜`b` を消した残りのラン。文字の無いラン（挿入画像・脚注の参照）は、範囲の内側にある分だけ消える。
pub(crate) fn remove_range(runs: &[Run], a: usize, b: usize) -> Vec<Run> {
    if a >= b {
        return runs.to_vec();
    }
    let mut v = runs.to_vec();
    let mut i = split_runs(&mut v, a);
    while v
        .get(i)
        .is_some_and(|r| r.text.is_empty() && r.source.index != usize::MAX)
    {
        i += 1;
    }
    v.truncate(i);
    v.extend(runs_from(runs, b));
    v
}

/// 段落を `pos` で前後に分ける。文字の無いラン（挿入画像など）はどちらか一方にだけ入る。
/// 末尾で分けるときは前に残す（移し印の空のランは、なくなる段落の節の区切りを引くので後ろ）。
pub(crate) fn divide_runs(runs: &[Run], pos: usize) -> (Vec<Run>, Vec<Run>) {
    if pos < char_len(runs) {
        return (slice_runs(runs, 0, pos), runs_from(runs, pos));
    }
    runs.iter()
        .cloned()
        .partition(|r| r.source.index != usize::MAX)
}

pub(crate) fn insert_text(runs: &mut Vec<Run>, offset: usize, text: &str) {
    let mut acc = 0;
    for (i, r) in runs.iter_mut().enumerate() {
        let l = r.text.chars().count();
        // 文字の無いラン（挿入画像・脚注の参照）には打たない（分けると中身が複製される）
        if l > 0 && offset <= acc + l {
            // フィールドの表示値には打たない（前か後ろに入れる）
            // 隠し文字に打つと見えなくなるので、同じく外に入れる
            if r.new_field.is_some() || r.hidden {
                if offset == acc {
                    runs.insert(i, plain_run(text));
                    return;
                }
                acc += l;
                continue;
            }
            let at = byte_idx(&r.text, offset - acc);
            r.text.insert_str(at, text);
            return;
        }
        acc += l;
    }
    runs.push(plain_run(text));
}

/// 記録していない入力が、変更履歴の印の端に来るとき: 隣のランに混ぜると印の中の文字として保存されるので、
/// 同じ書式の別のランにする。
pub(crate) fn insert_beside_marks(p: &mut Paragraph, at: usize, text: &str) {
    let edge = p.revisions.iter().any(|m| match m.kind {
        RevisionKind::Delete => m.start == at,
        _ => m.start < m.end && (m.start == at || m.end == at),
    });
    if !edge || text.is_empty() {
        return insert_text(&mut p.runs, at, text);
    }
    let i = split_runs(&mut p.runs, at);
    let like = p.runs[..i]
        .iter()
        .rev()
        .find(|r| !r.text.is_empty() && !r.hidden)
        .or_else(|| p.runs[i..].iter().find(|r| !r.text.is_empty() && !r.hidden));
    let run = like.map_or_else(
        || plain_run(text),
        |r| Run {
            text: text.to_string(),
            source: Default::default(),
            note_ref: None,
            new_image: None,
            md_link: None,
            link: None,
            image: None,
            new_field: None,
            picture: None,
            ..r.clone()
        },
    );
    p.runs.insert(i, run);
}

fn plain_run(text: &str) -> Run {
    Run {
        text: text.to_string(),
        ..Default::default()
    }
}

/// `from`〜`to`（文字の位置）に掛かるリンクのランの番号。同じリンクの続きのランも入れる。
/// `from == to` はその位置に触れているリンク。Markdown の画像はリンクに数えない。
pub fn linked_runs(runs: &[Run], from: usize, to: usize) -> Vec<usize> {
    let of = |r: &Run| {
        let md = r.md_link.as_ref().filter(|l| !l.image);
        (md.is_some() || r.link.is_some()).then(|| (md.cloned(), r.link.clone()))
    };
    let mut end = 0;
    let mut hit = vec![false; runs.len()];
    for (i, r) in runs.iter().enumerate() {
        let start = end;
        end += r.text.chars().count();
        let touches = if from == to {
            start <= from && from <= end
        } else {
            start < to && from < end
        };
        hit[i] = touches && of(r).is_some();
    }
    let same = |a: usize, b: usize| of(&runs[a]).is_some() && of(&runs[a]) == of(&runs[b]);
    for i in 1..runs.len() {
        hit[i] |= hit[i - 1] && same(i - 1, i);
    }
    for i in (1..runs.len()).rev() {
        hit[i - 1] |= hit[i] && same(i - 1, i);
    }
    (0..runs.len()).filter(|&i| hit[i]).collect()
}

/// 別の段落へ移すランに、元の段落を書き添える（`Source::part` に `#段落の位置`）。保存は元のランの XML を
/// ここから引き、なくなる段落の中身を確かめる。元の段落が分からないランは、他人の XML を引かないよう外す。
pub(crate) fn mark_moved(runs: &mut [Run], from: &Source) {
    for r in runs.iter_mut().filter(|r| !r.source.part.contains('#')) {
        if from.part.is_empty() {
            r.source = Source::default();
        } else if r.source.part == from.part {
            r.source.part = format!("{}#{}", from.part, from.index);
        }
    }
}

/// つないでなくなった段落を指す空の移し印を引き継ぐ（`slice_runs` は末尾の空のランを落とすため）。
pub(crate) fn keep_joined(dst: &mut Vec<Run>, src: &[Run]) {
    for r in src.iter().filter(|r| r.source.index == usize::MAX) {
        if !dst.contains(r) {
            dst.push(r.clone());
        }
    }
}

/// `SetRunStyle` の指定をランに当てる。
pub(crate) fn apply_style(
    r: &mut Run,
    font: &Option<Option<String>>,
    size: Option<Option<u32>>,
    color: &Option<Option<String>>,
) {
    if let Some(f) = font {
        r.font = f.clone();
        r.face = Default::default();
    }
    if let Some(s) = size {
        r.size = s;
    }
    if let Some(c) = color {
        r.color = c.clone();
    }
}

impl Editor {
    pub fn new(mut doc: Document) -> Self {
        let original = doc.body.clone();
        // 読み込んだ本文に段落が無いと何も打てないので、節の設定（`sectPr`）の前に1つ足す
        let pad =
            !doc.main_part.is_empty() && !doc.body.iter().any(|b| matches!(b, Block::Paragraph(_)));
        if pad {
            let at = end_of_text(&doc);
            doc.body.insert(at, Block::Paragraph(Default::default()));
        }
        Editor {
            padded: pad.then(|| doc.body.clone()),
            original,
            original_styles: doc.styles.clone(),
            original_numbering: doc.numbering.clone(),
            original_sections: doc.sections.clone(),
            original_mirror_margins: doc.mirror_margins,
            original_track_revisions: doc.track_revisions,
            original_headers_footers: doc.headers_footers.clone(),
            original_footnotes: doc.footnotes.clone(),
            original_comments: doc.comments.clone(),
            original_fields: doc.form_fields.clone(),
            tracking: None,
            resolved: Default::default(),
            revision_floor: 0,
            doc,
            undo: VecDeque::new(),
            redo: Vec::new(),
            group: None,
        }
    }

    /// `base` を開いた文書とみなし、いまの中身が `doc` の編集器（元の無い文書を、空の .docx との差として保存する）。
    pub(crate) fn against(base: Document, doc: Document) -> Self {
        Editor {
            doc,
            ..Editor::new(base)
        }
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }

    pub fn into_document(self) -> Document {
        self.doc
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// 開いた時の本文（保存で元の XML と突き合わせる）。
    /// 直前の操作が本文のブロック1つをその場で変えただけなら、その番号。
    pub(crate) fn last_single_change(&self) -> Option<usize> {
        match self.undo.back()? {
            Step::Body(at, 1, old) if old.len() == 1 => Some(*at),
            Step::Cell(cell, _) => Some(cell.block),
            _ => None,
        }
    }

    /// 裏で保存するための写し（元に戻す履歴は写さない）。
    pub fn snapshot(&self) -> Editor {
        Editor {
            doc: self.doc.clone(),
            original: self.original.clone(),
            padded: self.padded.clone(),
            original_styles: self.original_styles.clone(),
            original_numbering: self.original_numbering.clone(),
            original_sections: self.original_sections.clone(),
            original_mirror_margins: self.original_mirror_margins,
            original_track_revisions: self.original_track_revisions,
            original_headers_footers: self.original_headers_footers.clone(),
            original_footnotes: self.original_footnotes.clone(),
            original_comments: self.original_comments.clone(),
            original_fields: self.original_fields.clone(),
            tracking: self.tracking.clone(),
            resolved: self.resolved.clone(),
            revision_floor: self.revision_floor,
            undo: VecDeque::new(),
            redo: Vec::new(),
            group: None,
        }
    }

    pub fn original_body(&self) -> &[Block] {
        &self.original
    }

    pub fn original_styles(&self) -> &[Style] {
        &self.original_styles
    }

    pub fn original_numbering(&self) -> &Numbering {
        &self.original_numbering
    }

    /// スタイルの定義を丸ごと置き換える（元に戻す履歴の対象外。保存で `styles.xml` に反映）。
    pub fn set_styles(&mut self, styles: Vec<Style>) {
        self.doc.styles = styles;
    }

    pub fn original_sections(&self) -> &[Section] {
        &self.original_sections
    }

    /// 段落をつないで消えた節の区切り（その段落の部品名と位置）。
    pub(crate) fn removed_breaks(&self) -> Vec<(&str, usize)> {
        let alive = |s: &Section| self.doc.sections.iter().any(|x| x.source == s.source);
        self.original_sections
            .iter()
            .filter(|s| !s.source.part.is_empty() && !alive(s))
            .map(|s| (s.source.part.as_str(), s.source.index))
            .collect()
    }

    pub fn original_mirror_margins(&self) -> bool {
        self.original_mirror_margins
    }

    pub fn original_headers_footers(&self) -> &[HeaderFooter] {
        &self.original_headers_footers
    }

    pub fn original_comments(&self) -> &[Comment] {
        &self.original_comments
    }

    pub fn original_footnotes(&self) -> &[Footnote] {
        &self.original_footnotes
    }

    /// 節を置き換える操作（1歩で元に戻せる。数は変えられない）。
    pub fn edit_sections(&mut self, sections: Vec<Section>) -> Result<(), EditError> {
        if sections.len() != self.doc.sections.len() {
            return Err(EditError::OutOfRange);
        }
        let hf = self.doc.headers_footers.clone();
        self.run(Step::Layout(sections, hf))
    }

    /// ヘッダー・フッターを置き換える操作（1歩で元に戻せる）。
    pub fn edit_headers_footers(&mut self, hf: Vec<HeaderFooter>) -> Result<(), EditError> {
        let sec = self.doc.sections.clone();
        self.run(Step::Layout(sec, hf))
    }

    /// 節（ページ設定）を置き換える（履歴の対象外。数は変えられない。保存で `sectPr` に反映）。
    pub fn set_sections(&mut self, sections: Vec<Section>) {
        self.doc.sections = sections;
    }

    /// ヘッダー・フッターを置き換える（履歴の対象外。新しい部品は `source.part` が文書に無い名前）。
    pub fn set_headers_footers(&mut self, hf: Vec<HeaderFooter>) {
        self.doc.headers_footers = hf;
    }

    /// 脚注・文末脚注を置き換える（履歴の対象外。新しい脚注は `source.part` が空）。
    pub fn set_footnotes(&mut self, notes: Vec<Footnote>) {
        self.doc.footnotes = notes;
    }

    /// 番号の定義を置き換える（履歴の対象外。保存で `numbering.xml` に反映）。
    pub fn set_numbering(&mut self, numbering: Numbering) {
        self.doc.numbering = numbering;
    }

    pub(crate) fn original_fields(&self) -> &[FormField] {
        &self.original_fields
    }

    /// 開いた時から本文が変わっているか。
    pub fn is_modified(&self) -> bool {
        self.doc.body != *self.padded.as_ref().unwrap_or(&self.original)
            || self.doc.form_fields != self.original_fields
            || self.doc.track_revisions != self.original_track_revisions
    }

    pub(crate) fn original_track_revisions(&self) -> bool {
        self.original_track_revisions
    }

    /// 文書の「変更を記録」の設定（保存で `settings.xml` に反映。元に戻す履歴の対象外）。
    pub fn set_track_revisions(&mut self, on: bool) {
        self.doc.track_revisions = on;
    }

    /// 開いた時と違うブロックの位置。ブロックの数が変わっていれば `None`（構造が変わった）。
    pub fn changed_blocks(&self) -> Option<Vec<usize>> {
        if self.doc.body.len() != self.original.len() {
            return None;
        }
        Some(
            (0..self.original.len())
                .filter(|&i| self.doc.body[i] != self.original[i])
                .collect(),
        )
    }

    /// 段落の画像を、そのランのある側へ振り分ける（ランを引けない画像は前）。
    /// 頭から、画像だけの最後の段落まで選んだ（すべて選択）。段落の中の位置では画像の後ろを
    /// 指せないので、その画像も選んだことにする。
    pub(crate) fn takes_last_pictures(&self, from: Pos, to: Pos) -> bool {
        let body = &self.doc.body;
        let first = body.iter().position(|b| matches!(b, Block::Paragraph(_)));
        from.offset == 0
            && Some(from.block) == first
            && to.block > from.block
            && to.block + 1 == end_of_text(&self.doc)
            && matches!(&body[to.block], Block::Paragraph(p) if char_len(&p.runs) == 0
                && p.runs.iter().any(|r| r.image.is_some() || r.new_image.is_some()))
    }

    pub(crate) fn divide_images(&self, first: &mut Paragraph, last: &mut Paragraph) {
        let mut all = std::mem::take(&mut first.images);
        all.extend(std::mem::take(&mut last.images));
        all.sort_unstable();
        all.dedup();
        for i in all {
            let origin = self.original.iter().find_map(|b| match b {
                Block::Paragraph(p) if p.images.contains(&i) => Some(&p.source),
                _ => None,
            });
            let has = |p: &Paragraph| {
                if p.runs.iter().any(|r| r.image == Some(i)) {
                    return true;
                }
                let (Some(o), Some(img)) = (origin, self.doc.images.get(i)) else {
                    return false;
                };
                let moved = format!("{}#{}", o.part, o.index);
                p.runs.iter().any(|r| {
                    r.source.index == img.source.index
                        && (r.source.part == moved || (p.source == *o && r.source.part == o.part))
                })
            };
            if has(last) {
                last.images.push(i);
            } else {
                first.images.push(i);
            }
        }
    }

    /// `first` と `last` に分けた段落の元と画像を割り振る。`first` は元の段落の写し。
    /// 節の区切りは元の段落の XML にあるので、区切りのある段落は元の位置を後ろへ渡す。
    pub(crate) fn divide_source(&self, first: &mut Paragraph, last: &mut Paragraph) {
        let from = first.source.clone();
        if !from.part.is_empty() && self.doc.sections.iter().any(|s| s.source == from) {
            mark_moved(&mut first.runs, &from);
            last.source = std::mem::take(&mut first.source);
        } else {
            mark_moved(&mut last.runs, &from);
            last.source = Default::default();
        }
        self.divide_images(first, last);
    }

    pub(crate) fn para(&self, block: usize) -> Result<&Paragraph, EditError> {
        match self.doc.body.get(block) {
            Some(Block::Paragraph(p)) => Ok(p),
            Some(_) => Err(EditError::NotParagraph),
            None => Err(EditError::NoSuchBlock),
        }
    }

    pub(crate) fn checked(&self, pos: Pos) -> Result<&Paragraph, EditError> {
        let p = self.para(pos.block)?;
        if pos.offset > char_len(&p.runs) {
            return Err(EditError::OutOfRange);
        }
        Ok(p)
    }

    /// `from`〜`to` の段落ごとの `(ブロック, 始め, 終わり)`。
    pub(crate) fn spans(
        &self,
        from: Pos,
        to: Pos,
    ) -> Result<Vec<(usize, usize, usize)>, EditError> {
        self.checked(from)?;
        self.checked(to)?;
        if from > to {
            return Err(EditError::OutOfRange);
        }
        (from.block..=to.block)
            .map(|b| {
                let len = char_len(&self.para(b)?.runs);
                let s = if b == from.block { from.offset } else { 0 };
                let e = if b == to.block { to.offset } else { len };
                Ok((b, s, e))
            })
            .collect()
    }

    /// 書式の当たる範囲: `from`〜`to` の段落を `f(段落, 始め, 終わり)` に通したブロックの並び。
    /// 間にはさんだ表は全セル（入れ子の表も）の段落を丸ごと通す（選択の色が付く所）。ほかの要素はそのまま。
    pub(crate) fn map_selected(
        &self,
        from: Pos,
        to: Pos,
        f: &mut dyn FnMut(&mut Paragraph, usize, usize),
    ) -> Result<Vec<Block>, EditError> {
        self.checked(from)?;
        self.checked(to)?;
        if from > to {
            return Err(EditError::OutOfRange);
        }
        let mut out = self.doc.body[from.block..=to.block].to_vec();
        for (b, block) in (from.block..).zip(&mut out) {
            match block {
                Block::Paragraph(p) => {
                    let s = if b == from.block { from.offset } else { 0 };
                    let e = if b == to.block {
                        to.offset
                    } else {
                        char_len(&p.runs)
                    };
                    f(p, s, e);
                }
                Block::Table(t) => map_table(t, f),
                Block::Other(_) => {}
            }
        }
        Ok(out)
    }

    /// `map_selected` を1歩の差し替えにする。`from`〜`to` の文字はランを分けて `change` に通す。
    fn format_runs(
        &self,
        from: Pos,
        to: Pos,
        change: &dyn Fn(&mut Run),
    ) -> Result<Step, EditError> {
        let with = self.map_selected(from, to, &mut |p, s, e| {
            let i = split_runs(&mut p.runs, s);
            let j = split_runs(&mut p.runs, e);
            for r in p.runs.iter_mut().take(j).skip(i) {
                change(r);
            }
        })?;
        Ok(Step::Body(from.block, with.len(), with))
    }

    /// ボタンの押下表示用。選択の全部の文字に掛かっている分だけ立てる（文字の無い選択は全部なし）。
    /// ランに直接指定した値を見る（スタイルの下線などは含まない）。
    pub fn run_effects(&self, from: Pos, to: Pos) -> Result<RunEffects, EditError> {
        let mut out: Option<RunEffects> = None;
        self.map_selected(from, to, &mut |p, s, e| {
            for r in slice_runs(&p.runs, s, e) {
                if r.text.is_empty() {
                    continue;
                }
                let o = out.get_or_insert(RunEffects {
                    underline: r.underline,
                    strike: r.strike,
                    vert_align: r.vert_align,
                });
                o.underline &= r.underline;
                o.strike &= r.strike;
                if o.vert_align != r.vert_align {
                    o.vert_align = None;
                }
            }
        })?;
        Ok(out.unwrap_or_default())
    }

    /// 選択にかかる段落の揃え（スタイルを含めた値。指定が無ければ左）。段落ごとに違えば `None`。
    pub fn align(&self, from: Pos, to: Pos) -> Result<Option<Align>, EditError> {
        let (mut out, mut mixed) = (None, false);
        self.map_selected(from, to, &mut |p, _, _| {
            let style = self.doc.resolve_style(p.style_id.as_deref());
            let a = p
                .props
                .align
                .or(style.and_then(|s| s.para.align))
                .unwrap_or_default();
            mixed |= out.is_some_and(|o| o != a);
            out = Some(a);
        })?;
        Ok(if mixed { None } else { out })
    }

    /// `from`〜`to` に掛かるリンクを解除する（文字は残る。1歩で戻る）。
    pub fn unlink(&mut self, from: Pos, to: Pos) -> Result<(), EditError> {
        self.checked(from)?;
        self.checked(to)?;
        if from > to {
            return Err(EditError::OutOfRange);
        }
        let mut with = self.doc.body[from.block..=to.block].to_vec();
        let mut found = false;
        for (b, block) in (from.block..).zip(&mut with) {
            let Block::Paragraph(p) = block else { continue };
            let s = if b == from.block { from.offset } else { 0 };
            let e = if b == to.block {
                to.offset
            } else {
                char_len(&p.runs)
            };
            for i in linked_runs(&p.runs, s, e) {
                found = true;
                p.runs[i].link = None;
                p.runs[i].md_link = None;
            }
        }
        if !found {
            return Err(EditError::OutOfRange);
        }
        self.run(Step::Body(from.block, with.len(), with))
    }

    pub fn apply(&mut self, edit: Edit) -> Result<(), EditError> {
        let step = match self.tracked_plan(&edit)? {
            Some(s) => s,
            None => self.plan(edit)?,
        };
        self.run(step)
    }

    fn plan(&self, edit: Edit) -> Result<Step, EditError> {
        let one = |b: usize, p: Paragraph| Step::Body(b, 1, vec![Block::Paragraph(p)]);
        Ok(match edit {
            Edit::FillField { index, text } => {
                // shortcut: 変更履歴の記録中は断る（記録の付かない書き換えになる）。
                if self.tracking.is_some() {
                    return Err(EditError::Tracking);
                }
                if index >= self.doc.form_fields.len() {
                    return Err(EditError::NoSuchField);
                }
                Step::Fill(index, text)
            }
            Edit::InsertText { pos, text } => {
                let mut p = self.checked(pos)?.clone();
                insert_beside_marks(&mut p, pos.offset, &text);
                marks_after_insert(&mut p, pos.offset, text.chars().count());
                one(pos.block, p)
            }
            Edit::DeleteRange { from, to } => {
                // 両端は段落。間にある表などはまとめて消える。
                self.checked(from)?;
                self.checked(to)?;
                if from > to {
                    return Err(EditError::OutOfRange);
                }
                if self.takes_last_pictures(from, to) {
                    let mut rest = self.para(to.block)?.clone();
                    rest.runs
                        .retain(|r| r.image.is_none() && r.new_image.is_none());
                    rest.images.clear();
                    let remove = to.block - from.block + 1;
                    let body = Step::Body(from.block, remove, vec![Block::Paragraph(rest)]);
                    return Ok(match self.sections_without(from.block, to.block) {
                        Some(sections) => {
                            let hf = self.doc.headers_footers.clone();
                            Step::Many(vec![body, Step::Layout(sections, hf)])
                        }
                        None => body,
                    });
                }
                let mut p = self.para(from.block)?.clone();
                let last = self.para(to.block)?;
                // 段落を丸ごと消すときは、後の段落をそのまま残す（Word と同じく書式は後の段落のもの）。
                // 画像などを持つ文字の無い段落は、つなぐ側で中身を残す。
                let bare = p.images.is_empty()
                    && p.fields.is_empty()
                    && p.revisions.is_empty()
                    && p.runs
                        .iter()
                        .all(|r| r.image.is_none() && r.new_image.is_none());
                if from.offset == 0
                    && to.offset == 0
                    && to.block > from.block
                    && (bare || char_len(&p.runs) > 0)
                {
                    let body = Step::Body(from.block, to.block - from.block, Vec::new());
                    return Ok(match self.sections_without(from.block, to.block) {
                        Some(sections) => {
                            let hf = self.doc.headers_footers.clone();
                            Step::Many(vec![body, Step::Layout(sections, hf)])
                        }
                        None => body,
                    });
                }
                let first_len = char_len(&p.runs);
                if to.block == from.block {
                    p.runs = remove_range(&p.runs, from.offset, to.offset).into();
                } else {
                    p.runs = remove_range(&p.runs, from.offset, usize::MAX).into();
                    let mut tail = runs_from(&last.runs, to.offset);
                    mark_moved(&mut tail, &last.source);
                    // 移した文字を後で消しても保存がなくなる段落を確かめられるように、空のランを置く
                    if !last.source.part.is_empty() {
                        let mut r = Run {
                            source: last.source.clone(),
                            ..Default::default()
                        };
                        r.source.index = usize::MAX;
                        mark_moved(std::slice::from_mut(&mut r), &last.source);
                        tail.push(r);
                    }
                    p.runs.extend(tail);
                }
                keep_joined(&mut p.runs, &self.para(from.block)?.runs);
                keep_joined(&mut p.runs, &last.runs);
                if to.block > from.block {
                    // 消した範囲にあったランの画像は引き継がない
                    for &i in &last.images {
                        // ランで分かる画像は、残ったランにあるかで決める（移した画像は元の番号では引けない）
                        if last.runs.iter().any(|r| r.image == Some(i)) {
                            if p.runs.iter().any(|r| r.image == Some(i)) && !p.images.contains(&i) {
                                p.images.push(i);
                            }
                            continue;
                        }
                        let ran = self.doc.images.get(i).map(|img| img.source.index);
                        let at: usize = last
                            .runs
                            .iter()
                            .take_while(|r| Some(r.source.index) != ran)
                            .map(|r| r.text.chars().count())
                            .sum();
                        if at >= to.offset && !p.images.contains(&i) {
                            p.images.push(i);
                        }
                    }
                    p.fields.extend(last.fields.iter().cloned());
                    marks_after_delete(&mut p, from.offset, first_len);
                    p.revisions
                        .extend(tail_marks(&last.revisions, to.offset, from.offset));
                    refresh_marks(&mut p);
                } else {
                    marks_after_delete(&mut p, from.offset, to.offset);
                }
                // 消した範囲の画像は画面からも消す（保存では元のランが無くなる）
                let kept: Vec<usize> = p.runs.iter().filter_map(|r| r.image).collect();
                let ends = [self.para(from.block)?, last];
                let gone: Vec<usize> = (ends.iter().flat_map(|q| &q.runs))
                    .filter_map(|r| r.image)
                    .filter(|i| !kept.contains(i))
                    .collect();
                p.images.retain(|i| !gone.contains(i));
                let body = Step::Body(
                    from.block,
                    to.block - from.block + 1,
                    vec![Block::Paragraph(p)],
                );
                match self.sections_without(from.block, to.block) {
                    Some(sections) => {
                        let hf = self.doc.headers_footers.clone();
                        Step::Many(vec![body, Step::Layout(sections, hf)])
                    }
                    None => body,
                }
            }
            Edit::SetRunFormat {
                from,
                to,
                bold,
                italic,
            } => self.format_runs(from, to, &|r| {
                r.bold = bold.unwrap_or(r.bold);
                r.italic = italic.unwrap_or(r.italic);
            })?,
            Edit::SetRunStyle {
                from,
                to,
                font,
                size,
                color,
            } => self.format_runs(from, to, &|r| apply_style(r, &font, size, &color))?,
            Edit::SetRunEffects {
                from,
                to,
                underline,
                strike,
                vert_align,
            } => self.format_runs(from, to, &|r| {
                r.underline = underline.unwrap_or(r.underline);
                r.strike = strike.unwrap_or(r.strike);
                r.vert_align = vert_align.unwrap_or(r.vert_align);
            })?,
            Edit::SetAlign { from, to, align } => {
                let with = self.map_selected(from, to, &mut |p, _, _| p.props.align = align)?;
                Step::Body(from.block, with.len(), with)
            }
            Edit::SetParaProps { block, props } => {
                let mut p = self.para(block)?.clone();
                p.props = props;
                one(block, p)
            }
            Edit::SplitParagraph { pos } => {
                let p = self.checked(pos)?;
                let mut left = p.clone();
                let mut right = p.clone();
                let (a, b) = divide_runs(&p.runs, pos.offset);
                (left.runs, right.runs) = (a.into(), b.into());
                // 新しい id が要るのは印を分けるときだけ（文書全体を舐めるので、印が無ければ数えない）
                if !p.revisions.is_empty() {
                    let mut next = next_revision_id(&self.doc).max(self.revision_floor);
                    (left.revisions, right.revisions) =
                        split_marks(&p.revisions, pos.offset, &mut next);
                }
                refresh_marks(&mut left);
                refresh_marks(&mut right);
                keep_joined(&mut right.runs, &p.runs);
                // つないだ印は後ろへ（段落の終わり＝節の区切りは後ろの段落が持つ）
                left.runs
                    .retain(|r| !(r.source.index == usize::MAX && r.text.is_empty()));
                right.fields.clear();
                self.divide_source(&mut left, &mut right);
                Step::Body(
                    pos.block,
                    1,
                    vec![Block::Paragraph(left), Block::Paragraph(right)],
                )
            }
            Edit::Replace { at, remove, with } => Step::Body(at, remove, with),
        })
    }

    /// 差し替えて、逆操作を履歴に積む。
    pub(crate) fn run(&mut self, step: Step) -> Result<(), EditError> {
        let inv = self.splice(step)?;
        if let Some(n) = &mut self.group {
            *n += 1;
        }
        self.redo.clear();
        if self.undo.len() == UNDO_LIMIT {
            self.undo.pop_front();
        }
        self.undo.push_back(inv);
        Ok(())
    }

    /// `from..to` の段落の終わりにある節の区切りを外した節の一覧（外すものが無ければ `None`）。
    /// Word と同じく、つないだ所は後ろの節の設定になる。後ろの節が持たないヘッダー・フッターは引き継ぐ。
    fn sections_without(&self, from: usize, to: usize) -> Option<Vec<Section>> {
        let ends: Vec<(&str, usize)> = self
            .doc
            .body
            .get(from..to)?
            .iter()
            .filter_map(|b| match b {
                Block::Paragraph(p) => Some(p.break_source()),
                _ => None,
            })
            .collect();
        let mut out = self.doc.sections.clone();
        let mut i = 0;
        // 最後の節は本文の終わりで、段落の区切りではない
        while i + 1 < out.len() {
            let s = &out[i].source;
            if s.part.is_empty() || !ends.contains(&(s.part.as_str(), s.index)) {
                i += 1;
                continue;
            }
            let gone = out.remove(i);
            let next = &mut out[i];
            for r in gone.header_footer_refs {
                if !next
                    .header_footer_refs
                    .iter()
                    .any(|x| (&x.kind, &x.scope) == (&r.kind, &r.scope))
                {
                    next.header_footer_refs.push(r);
                }
            }
        }
        (out.len() != self.doc.sections.len()).then_some(out)
    }

    /// 差し替えて逆操作を返す。本文が変われば、コメントの範囲も文字に付いて動かす。
    fn splice(&mut self, step: Step) -> Result<Step, EditError> {
        if let Step::Many(steps) = step {
            let mut inv = steps
                .into_iter()
                .map(|s| self.splice(s))
                .collect::<Result<Vec<_>, _>>()?;
            inv.reverse();
            return Ok(Step::Many(inv));
        }
        if let Step::Anchored(inner, comments) = step {
            let inv = self.splice_raw(*inner)?;
            let old = std::mem::replace(&mut self.doc.comments, comments);
            return Ok(Step::Anchored(Box::new(inv), old));
        }
        let span = match &step {
            Step::Body(a, r, _) | Step::Note(a, r, ..) | Step::Styled(a, r, ..) => Some((*a, *r)),
            _ => None,
        };
        let before = span
            .filter(|_| self.doc.comments.iter().any(|c| c.range.is_some()))
            .and_then(|(a, r)| Some((a, self.doc.body.get(a..a.checked_add(r)?)?.to_vec())));
        let len = self.doc.body.len();
        let inv = self.splice_raw(step)?;
        let Some((at, old)) = before else {
            return Ok(inv);
        };
        let new_len = old.len() + self.doc.body.len() - len;
        let moved = Moved::new(at, &old, &self.doc.body[at..at + new_len]);
        let mut comments = self.doc.comments.clone();
        for c in &mut comments {
            if let Some((from, to)) = c.range {
                let from = moved.map(from, false);
                c.range = Some((from, moved.map(to, true).max(from)));
            }
        }
        if comments == self.doc.comments {
            return Ok(inv);
        }
        let old = std::mem::replace(&mut self.doc.comments, comments);
        Ok(Step::Anchored(Box::new(inv), old))
    }

    fn splice_raw(&mut self, step: Step) -> Result<Step, EditError> {
        let (at, remove, with, notes) = match step {
            Step::Body(a, r, w) => (a, r, w, None),
            Step::Note(a, r, w, n) => (a, r, w, Some(n)),
            Step::Styled(at, remove, with, styles) => {
                return Ok(match self.splice_raw(Step::Body(at, remove, with))? {
                    Step::Body(a, r, w) => {
                        let old = std::mem::replace(&mut self.doc.styles, styles);
                        Step::Styled(a, r, w, old)
                    }
                    other => other,
                });
            }
            Step::Cell(at, now) => {
                let cell = match self.doc.body.get_mut(at.block) {
                    Some(Block::Table(t)) => t.rows.get_mut(at.row),
                    _ => return Err(EditError::NotTable),
                }
                .and_then(|r| r.cells.get_mut(at.cell))
                .ok_or(EditError::OutOfRange)?;
                return Ok(Step::Cell(at, std::mem::replace(cell, now)));
            }
            Step::Fill(i, text) => {
                return Ok(Step::Fill(
                    i,
                    crate::form_fill::set_text(&mut self.doc, i, text)?,
                ));
            }
            Step::Comments(c) => {
                return Ok(Step::Comments(std::mem::replace(&mut self.doc.comments, c)));
            }
            Step::Mirror(on) => {
                return Ok(Step::Mirror(std::mem::replace(
                    &mut self.doc.mirror_margins,
                    on,
                )));
            }
            Step::Anchored(..) | Step::Many(_) => return Err(EditError::OutOfRange),
            Step::Layout(sec, hf) => {
                return Ok(Step::Layout(
                    std::mem::replace(&mut self.doc.sections, sec),
                    std::mem::replace(&mut self.doc.headers_footers, hf),
                ));
            }
        };
        let end = at.checked_add(remove).ok_or(EditError::OutOfRange)?;
        if end > self.doc.body.len() {
            return Err(EditError::OutOfRange);
        }
        let n = with.len();
        let old: Vec<Block> = self.doc.body.splice(at..end, with).collect();
        Ok(match notes {
            Some(nn) => Step::Note(at, n, old, std::mem::replace(&mut self.doc.footnotes, nn)),
            None => Step::Body(at, n, old),
        })
    }

    pub fn undo(&mut self) -> bool {
        let Some(step) = self.undo.pop_back() else {
            return false;
        };
        match self.splice(step) {
            Ok(inv) => {
                self.redo.push(inv);
                true
            }
            Err(_) => false,
        }
    }

    /// ここから `end_group` までの操作を、1回の「元に戻す」にまとめる。
    pub fn begin_group(&mut self) {
        self.group = Some(0);
    }

    pub fn end_group(&mut self) {
        let n = self.group.take().unwrap_or(0).min(self.undo.len());
        if n > 1 {
            let mut steps: Vec<Step> = self.undo.split_off(self.undo.len() - n).into();
            steps.reverse();
            self.undo.push_back(Step::Many(steps));
        }
    }

    /// 直前の1歩を無かったことにする（保存できない操作の取り消し。やり直しに残さない）。
    pub fn cancel_last(&mut self) {
        if self.undo() {
            self.redo.pop();
        }
    }

    pub fn redo(&mut self) -> bool {
        let Some(step) = self.redo.pop() else {
            return false;
        };
        match self.splice(step) {
            Ok(inv) => {
                self.undo.push_back(inv);
                true
            }
            Err(_) => false,
        }
    }
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;

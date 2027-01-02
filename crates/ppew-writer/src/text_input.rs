//! キャレット・選択・入力・削除・書式・クリップボードの決まり（GPUI なし、WR-M3-3a/3b/3d/3f2）。
//! 文書の変更はすべて ppew-wml の `Editor` の操作で行い、ここは「どこに何をするか」だけを決める。
//! 編集の行き先（本文か、表のセルの中か）は `TextInput::cell` だけが決める。位置（`Pos`）は行き先の中の位置で、
//! 選択への操作は `edit_selection`、文書全体の操作は `edit_document`、本文でだけできる操作は `edit_body` を通す。
//! shortcut: 位置は文字（char）単位（カーソルは見た目の1文字の境目にだけ止まる）、↑↓は行ではなく段落単位
//! （行の位置は描画側の配置が要るため。クリックでの位置決めと合わせて WR-M3 の後続で）。

use std::time::{Duration, Instant};
use unicode_segmentation::UnicodeSegmentation;

use ppew_core::clip_table::ClipTable;
use ppew_core::links::Copied;
use ppew_wml::cell_edit::{CellAt, cell_range};
use ppew_wml::clipboard::Clip;
use ppew_wml::edit::{Edit, EditError, Editor, Pos, RunEffects, changed_at};
use ppew_wml::linked::LinkedNumbers;
use ppew_wml::model::{
    Align, Block, Document, LineRule, ParaProps, Paragraph, Protection, ProtectionKind, Run,
    VertAlign,
};
use ppew_wml::save::SaveCheck;
use std::sync::Arc;

use crate::run_style_ui::{self, Choice};
use crate::table_ui::{self, Dir, TableSel};
use crate::{outline, toolbar_state};

pub const VERTICAL_NOTICE: &str = "縦書きの編集にはまだ対応していません";
const CUT_PICTURE: &str = "画像はクリップボードに入りません（元に戻すで戻せます）";
pub const CUT_TABLE: &str = "表を含む選択は切り取れません（コピーか削除はできます）";
/// 向き・段組みの区切りは写せないので、黙って落とさず断る・知らせる。
pub const CUT_SECTION: &str =
    "向き・段組みの区切りを含む選択は切り取れません（区切りは貼れないため）";
pub const SECTION_NOT_COPIED: &str = "向き・段組みの区切りは写りません（貼ると文字だけになります）";

thread_local! {
    /// 書式つきの写し。画面は1本のスレッドなので、どの窓の文書へも貼れる。
    static CLIP: std::cell::RefCell<Option<Clip>> = const { std::cell::RefCell::new(None) };
}

pub const PROTECTED: &str = "この文書は編集が制限されているため、この操作はできません";

/// 本文でだけできる操作を、セルの中で断るときの一言。
pub const IN_CELL: &str = "表のセルの中では使えません";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Backspace,
    Delete,
    Enter,
    SelectAll,
}

/// 単語の切れ目を決める文字の種類（和文は字種の変わり目で切る）。
#[derive(PartialEq, Eq)]
enum Class {
    Space,
    Word,
    Hiragana,
    Katakana,
    Han,
    Other,
}

fn class(c: char) -> Class {
    match c {
        _ if c.is_whitespace() => Class::Space,
        '\u{3041}'..='\u{309f}' => Class::Hiragana,
        '\u{30a0}'..='\u{30ff}' | '\u{ff66}'..='\u{ff9f}' => Class::Katakana,
        '\u{3400}'..='\u{9fff}' | '々' => Class::Han,
        _ if c.is_alphanumeric() || c == '_' || c == '\'' => Class::Word,
        _ => Class::Other,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Para {
    /// 行間（1/240 行。240 = 1行）。
    Line(i32),
    /// 段落の前・後の間隔（twip）。
    Before(u32),
    After(u32),
    /// 左インデントを twip だけ増減（0 未満にはしない）。
    IndentBy(i32),
    /// 1行目の字下げ（twip。負はぶら下げ）。
    FirstLine(i32),
    PageBreakBefore(bool),
}

/// 文字の飾り（下線・取り消し線・上付き・下付き）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Underline,
    Strike,
    Superscript,
    Subscript,
}

/// 飾りと揃えの（ボタンの名前, 値）。道具バーとコマンド検索の並び。
pub const EFFECT_ITEMS: [(&str, Effect); 4] = [
    ("下線", Effect::Underline),
    ("取り消し線", Effect::Strike),
    ("上付き", Effect::Superscript),
    ("下付き", Effect::Subscript),
];
pub const ALIGN_ITEMS: [(&str, Align); 5] = [
    ("左揃え", Align::Left),
    ("中央揃え", Align::Center),
    ("右揃え", Align::Right),
    ("両端揃え", Align::Justify),
    ("均等割り付け", Align::Distribute),
];

/// 段落の書式のボタン（名前, 当てる書式）。行間は 1/240 行、間隔・インデントは twip（12pt = 240、1字 = 210）。
pub const PARA_ITEMS: [(&str, Para); 12] = [
    ("行間 1.0", Para::Line(240)),
    ("行間 1.5", Para::Line(360)),
    ("行間 2.0", Para::Line(480)),
    ("前 0pt", Para::Before(0)),
    ("前 12pt", Para::Before(240)),
    ("後 0pt", Para::After(0)),
    ("後 12pt", Para::After(240)),
    ("インデント +", Para::IndentBy(420)),
    ("インデント -", Para::IndentBy(-420)),
    ("この段落の前で改ページ", Para::PageBreakBefore(true)),
    ("1行目を1字下げる", Para::FirstLine(210)),
    ("1行目の字下げをなくす", Para::FirstLine(0)),
];

/// 続けて打った文字を1回で戻すまとまりの、打鍵の間の上限。
const TYPING_GAP: Duration = Duration::from_secs(1);

/// 続けて打っている文字（元に戻す1歩ぶん）。
struct Typing {
    start: Pos,
    text: String,
    /// 打つ前に選んだ書式。
    like: Option<Run>,
    at: Instant,
}

pub struct TextInput {
    editor: Editor,
    /// 押して選んだ画像のラン番号と、選んだ時のキャレット・版。どれかが動けば選んでいない。
    picture: Option<(usize, Pos, u64)>,
    /// 編集しているセル（`None` は本文）。`anchor`・`head` はこの中の位置。
    cell: Option<CellAt>,
    anchor: Pos,
    head: Pos,
    vertical: bool,
    /// 画面に出す一言（縦書きで編集を断ったときなど）。
    /// 保存できるかを操作の時に調べる（開いた .docx だけ）。
    pub check: Option<Arc<SaveCheck>>,
    pub notice: Option<String>,
    /// 変換中の文字（IME）の範囲 `(始め, 終わり)`。同じ段落の中だけ。
    marked: Option<(Pos, Pos)>,
    /// 複数のセルを選んだときの、もう一方の角 `(行, セル)`。一方の角は `cell`。
    cell_end: Option<(usize, usize)>,
    /// 何も選ばずに選んだ、次に打つ文字の書式。キャレットを動かすと忘れる。
    pending: Option<Run>,
    /// 変換中の文字に付けた書式（`pending` から移す）。
    marked_like: Option<Run>,
    typing: Option<Typing>,
    /// 最後の変更が打った文字の挿入なら、そのときの `rev`（元に戻して入れ直してよい目印）。
    typed_rev: Option<u64>,
    /// 文書が変わるたびに増える（画面の組み直しをいつするかの目印）。
    pub rev: u64,
    /// 変更履歴を記録中なら作成者名（編集のたびに現在時刻で `set_tracking` を呼び直す、WR-M4-2b）。
    track: Option<String>,
    /// 編集の制限（解除するまで効く）。
    locked: Option<Protection>,
    permit: Option<ProtectionKind>,
}

/// `Edit` に無い操作（スタイル・一覧）をセルの中身に行う。1歩で元に戻る。
/// shortcut: 元に戻す履歴に表の写しが1つ入る。`ppew_wml` に同じ入口ができたら置き換える。
fn edit_cell_blocks(
    ed: &mut Editor,
    at: CellAt,
    f: impl FnOnce(&mut Editor) -> Result<(), EditError>,
) -> Result<(), EditError> {
    let doc = ed.document();
    let mut body = at.blocks(doc).ok_or(EditError::OutOfRange)?.clone();
    if !body.iter().any(|b| matches!(b, Block::Paragraph(_))) {
        body.push(Block::Paragraph(Paragraph::default()));
    }
    let mut e = Editor::new(Document {
        body,
        styles: doc.styles.clone(),
        numbering: doc.numbering.clone(),
        default_size: doc.default_size,
        ..Default::default()
    });
    f(&mut e)?;
    let now = e.into_document();
    let Some(Block::Table(t)) = doc.body.get(at.block) else {
        return Err(EditError::NotTable);
    };
    let mut t = t.clone();
    let cell = t
        .rows
        .get_mut(at.row)
        .and_then(|r| r.cells.get_mut(at.cell))
        .ok_or(EditError::OutOfRange)?;
    let changed = *cell != now.body;
    *cell = now.body;
    if now.styles != doc.styles {
        ed.replace_styled(at.block, 1, vec![Block::Table(t)], now.styles)?;
    } else if changed {
        ed.apply(Edit::Replace {
            at: at.block,
            remove: 1,
            with: vec![Block::Table(t)],
        })?;
    }
    ed.set_numbering(now.numbering);
    Ok(())
}

fn norm(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace(['\r', '\u{2028}', '\u{2029}'], "\n")
        .chars()
        .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
        .collect()
}

impl TextInput {
    pub fn new(doc: Document, vertical: bool) -> Self {
        let first = doc
            .body
            .iter()
            .position(|b| matches!(b, Block::Paragraph(_)))
            .unwrap_or(0);
        let p = Pos {
            block: first,
            offset: 0,
        };
        Self {
            editor: Editor::new(doc),
            picture: None,
            cell: None,
            anchor: p,
            head: p,
            vertical,
            check: None,
            notice: vertical.then(|| VERTICAL_NOTICE.to_string()),
            marked: None,
            pending: None,
            marked_like: None,
            cell_end: None,
            typing: None,
            typed_rev: None,
            rev: 0,
            track: None,
            locked: None,
            permit: None,
        }
        .resume_tracking()
    }

    /// 文書の「変更を記録」がオンなら、開いた時から記録する。
    fn resume_tracking(mut self) -> Self {
        self.locked = self.editor.document().protection;
        if self.tracking_forced() {
            // 設定（`trackRevisions`）は書き換えずに、記録だけする。
            self.track = Some(String::new());
            self.stamp();
        } else if self.editor.document().track_revisions {
            self.set_tracking(Some(""));
        }
        self
    }

    /// 変更履歴の記録を始める（`Some(作成者名)`）・止める（`None`）。
    pub fn set_tracking(&mut self, author: Option<&str>) {
        let on = author.is_some();
        if !on && self.refuse_resolve() {
            return;
        }
        if !self.tracking_forced() && self.editor.document().track_revisions != on {
            self.editor.set_track_revisions(on);
            self.rev += 1;
        }
        self.track = author.map(String::from);
        match author {
            Some(_) => self.stamp(),
            None => self.editor.stop_tracking(),
        }
    }

    /// 効いている編集の制限。
    pub fn protection(&self) -> Option<Protection> {
        self.locked
    }

    /// 制限を解除する（Word と同じく、パスワードが無いときだけ。ファイルの設定は変えない）。
    pub fn unprotect(&mut self) {
        self.locked = self.locked.filter(|p| p.password);
    }

    fn tracking_forced(&self) -> bool {
        self.locked.map(|p| p.kind) == Some(ProtectionKind::Tracked)
    }

    /// 変更の承諾・却下と記録の停止は、記録が強制されている間は断る。
    pub fn refuse_resolve(&mut self) -> bool {
        let forced = self.tracking_forced();
        if forced {
            self.notice = Some(PROTECTED.to_string());
        }
        forced
    }

    /// 制限 `kind` の下でも許される操作（コメントを付ける・入力欄を記入する）を `f` で行う。
    pub fn permitting(&mut self, kind: ProtectionKind, f: impl FnOnce(&mut Self)) {
        let before = self.permit.replace(kind);
        f(self);
        self.permit = before;
    }

    pub fn is_tracking(&self) -> bool {
        self.track.is_some()
    }

    /// 記録中なら、いまの時刻で記録の日時を更新する。
    fn stamp(&mut self) {
        if let Some(a) = &self.track {
            self.editor.set_tracking(a, &crate::comments_ui::now());
        }
    }

    /// ⌘N・起動画面の「新しい文書」（WR-M3-3f2）。保存先は無い。
    pub fn new_blank() -> Self {
        Self::new(Document::new_blank(), false)
    }

    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    pub fn head(&self) -> Pos {
        self.head
    }

    pub fn has_selection(&self) -> bool {
        self.anchor != self.head || self.cell_end.is_some()
    }

    /// ドラッグが同じ表の別のセルへ行った（`None` は元のセルへ戻った）。
    pub fn set_cell_end(&mut self, end: Option<(usize, usize)>) {
        self.forget_typing();
        self.marked = None;
        self.cell_end = end.filter(|&e| self.cell.is_some_and(|at| (at.row, at.cell) != e));
    }

    /// 選んでいる複数のセル（1つだけなら空）。角の2つを含む四角の中の、結合で隠れていないセル。
    pub fn picked_cells(&self) -> Vec<CellAt> {
        let (Some(at), Some((row, cell))) = (self.cell, self.cell_end) else {
            return vec![];
        };
        let doc = self.editor.document();
        let Some(Block::Table(t)) = doc.body.get(at.block) else {
            return vec![];
        };
        let (rows, cells) = (
            at.row.min(row)..=at.row.max(row),
            at.cell.min(cell)..=at.cell.max(cell),
        );
        rows.flat_map(|row| {
            cells.clone().map(move |cell| CellAt {
                block: at.block,
                row,
                cell,
            })
        })
        .filter(|c| c.blocks(doc).is_some() && t.merge_head(c.row, c.cell) == (c.row, c.cell))
        .collect()
    }

    /// 選んでいるセルの、全部の中身の範囲。
    fn picked_ranges(&self) -> Vec<(CellAt, Pos, Pos)> {
        let doc = self.editor.document();
        self.picked_cells()
            .into_iter()
            .filter_map(|at| {
                let (from, to) = cell_range(at.blocks(doc)?);
                Some((at, from, to))
            })
            .collect()
    }

    /// 選んでいるセルの1つずつを行き先にして `f` を行う（まとめて1回で戻る）。
    fn each_picked(&mut self, mut f: impl FnMut(&mut Self)) {
        let saved = (self.cell, self.anchor, self.head, self.cell_end.take());
        self.cell_end = saved.3;
        let ranges = self.picked_ranges();
        self.cell_end = None;
        self.editor.begin_group();
        for (at, from, to) in ranges {
            (self.cell, self.anchor, self.head) = (Some(at), from, to);
            f(self);
        }
        self.editor.end_group();
        (self.cell, self.anchor, self.head, self.cell_end) = saved;
    }

    /// 選んでいるセルの中身を消す。
    fn clear_picked(&mut self) {
        self.each_picked(|t| {
            if t.anchor != t.head {
                t.delete_selection();
            }
        });
    }

    /// 選んでいるセルの文字（列はタブ、行は改行。他の表計算と同じ形）。
    fn picked_text(&self) -> String {
        let doc = self.editor.document();
        let mut rows: Vec<(usize, Vec<String>)> = vec![];
        for at in self.picked_cells() {
            let text = |b: &Block| match b {
                Block::Paragraph(p) => Some(p.runs.iter().map(|r| r.text.as_str()).collect()),
                _ => None,
            };
            let paras: Vec<String> = at
                .blocks(doc)
                .into_iter()
                .flatten()
                .filter_map(text)
                .collect();
            match rows.last_mut().filter(|r| r.0 == at.row) {
                Some(r) => r.1.push(paras.join(" ")),
                None => rows.push((at.row, vec![paras.join(" ")])),
            }
        }
        let lines: Vec<String> = rows.iter().map(|r| r.1.join("\t")).collect();
        lines.join("\n")
    }

    pub fn selection(&self) -> (Pos, Pos) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }

    /// 縦書きの文書（読むだけ）。
    pub fn is_vertical(&self) -> bool {
        self.vertical
    }

    pub fn is_composing(&self) -> bool {
        self.marked.is_some()
    }

    /// 編集しているセル（`None` は本文）。
    pub fn cell(&self) -> Option<CellAt> {
        self.cell
    }

    /// 編集の行き先のブロック（`Pos::block` はこの並びの番号）。
    pub fn blocks(&self) -> &[Block] {
        let doc = self.editor.document();
        match self.cell {
            Some(at) => at.blocks(doc).map_or(&[], |b| &b[..]),
            None => &doc.body,
        }
    }

    /// キャレットのある、本文のブロックの番号（セルの中ならその表）。
    pub fn body_block(&self) -> usize {
        self.cell.map_or(self.head.block, |c| c.block)
    }

    /// セルの中へ移る（結合で隠れたセルはその先頭）。`end` は中身の末尾、でなければ先頭に置く。
    pub fn enter_cell(&mut self, block: usize, sel: TableSel, end: bool) -> bool {
        let doc = self.editor.document();
        let TableSel { row, col } = table_ui::clamp(doc, block, sel);
        let at = CellAt {
            block,
            row,
            cell: col,
        };
        let Some(range) = at.blocks(doc).map(|c| cell_range(c)) else {
            return false;
        };
        self.click_in(Some(at), if end { range.1 } else { range.0 });
        true
    }

    /// 表の外へ出る: 前（無ければ後ろ）の段落の端へ。
    pub fn leave_cell(&mut self) {
        let Some(at) = self.cell.take() else { return };
        let to = self.prev_para(at.block).map(|b| Pos {
            block: b,
            offset: self.len(b),
        });
        let to = to.or_else(|| {
            let block = self.next_para(at.block)?;
            Some(Pos { block, offset: 0 })
        });
        // 段落の無い本文では表を指す（打つと断る）。
        let to = to.unwrap_or(Pos {
            block: at.block,
            offset: 0,
        });
        self.select(to, to);
    }

    fn len(&self, block: usize) -> usize {
        match self.blocks().get(block) {
            Some(Block::Paragraph(p)) => p.runs.iter().map(|r| r.text.chars().count()).sum(),
            _ => 0,
        }
    }

    fn is_para(&self, block: usize) -> bool {
        matches!(self.blocks().get(block), Some(Block::Paragraph(_)))
    }

    fn prev_para(&self, block: usize) -> Option<usize> {
        (0..block).rev().find(|&b| self.is_para(b))
    }

    fn next_para(&self, block: usize) -> Option<usize> {
        (block + 1..self.blocks().len()).find(|&b| self.is_para(b))
    }

    /// 編集してよいか。だめなら理由を `notice` に出す。
    fn allowed(&mut self) -> bool {
        if self.vertical {
            self.notice = Some(VERTICAL_NOTICE.to_string());
        }
        !self.vertical
    }

    fn fail(&mut self, e: EditError) {
        self.notice = Some(e.to_string());
    }

    fn put(&mut self, p: Pos) {
        self.anchor = p;
        self.head = p;
    }

    /// 文書を変える唯一の入口。`f` に行き先のセルを渡す。
    fn run(
        &mut self,
        f: impl FnOnce(&mut Editor, Option<CellAt>) -> Result<(), EditError>,
    ) -> bool {
        let kind = self.locked.map(|p| p.kind);
        if kind.is_some_and(|k| k != ProtectionKind::Tracked && self.permit != Some(k)) {
            self.notice = Some(PROTECTED.to_string());
            return false;
        }
        self.stamp();
        match f(&mut self.editor, self.cell) {
            Ok(()) => {
                // 保存できない形になる操作は、その場で取り消して理由を出す
                if let Some(Err(e)) = self.check.as_ref().map(|c| c.check(&self.editor)) {
                    self.editor.cancel_last();
                    self.notice = Some(format!("この操作は取り消しました（{e}）"));
                    return false;
                }
                self.rev += 1;
                true
            }
            Err(e) => {
                self.fail(e);
                false
            }
        }
    }

    fn do_edit(&mut self, e: Edit) -> bool {
        // 複数のセルを選んでいれば、書式は全部のセルの中身に当てる。
        let ranges = self.picked_ranges();
        let format = matches!(
            e,
            Edit::SetRunFormat { .. }
                | Edit::SetRunStyle { .. }
                | Edit::SetRunEffects { .. }
                | Edit::SetAlign { .. }
        );
        if format && !ranges.is_empty() {
            return self.run(|ed, _| {
                ed.begin_group();
                let done = ranges.into_iter().try_for_each(|(at, a, b)| {
                    let mut e = e.clone();
                    if let Edit::SetRunFormat { from, to, .. }
                    | Edit::SetRunStyle { from, to, .. }
                    | Edit::SetRunEffects { from, to, .. }
                    | Edit::SetAlign { from, to, .. } = &mut e
                    {
                        (*from, *to) = (a, b);
                    }
                    ed.apply_in_cell(at, e)
                });
                ed.end_group();
                done
            });
        }
        self.run(|ed, cell| match cell {
            Some(at) => ed.apply_in_cell(at, e),
            None => ed.apply(e),
        })
    }

    /// 選択（無ければキャレット）にかかる段落へ `Editor` の操作を行う（スタイル・一覧。縦書きでは断る）。
    /// セルの中では、`f` にセルの中身だけを本文にした `Editor` を渡す。
    pub fn edit_selection(
        &mut self,
        f: impl FnOnce(&mut Editor, usize, usize) -> Result<(), EditError> + Clone,
    ) -> bool {
        let (from, to) = self.selection();
        let ranges = self.picked_ranges();
        let ok = self.allowed()
            && self.run(|ed, cell| match cell {
                Some(_) if !ranges.is_empty() => {
                    ed.begin_group();
                    let done = ranges.into_iter().try_for_each(|(at, a, b)| {
                        edit_cell_blocks(ed, at, |e| f.clone()(e, a.block, b.block))
                    });
                    ed.end_group();
                    done
                }
                Some(at) => edit_cell_blocks(ed, at, |e| f(e, from.block, to.block)),
                None => f(ed, from.block, to.block),
            });
        if ok {
            self.fix_caret();
        }
        ok
    }

    /// 選択を使わない、文書全体への操作（表の行と列・ページ設定・承諾など）。セルの中でも行える。
    pub fn edit_document(&mut self, f: impl FnOnce(&mut Editor) -> Result<(), EditError>) -> bool {
        let before = self.editor.document().body.len();
        let picked = self.has_selection().then(|| self.selected_texts());
        let ok = self.allowed() && self.run(|ed, _| f(ed));
        if ok {
            self.settle(before);
            // 選んでいた所の文字が変わったら（置換など）、古い番号の選択は残さない（打つと別の字が消える）。
            if picked.is_some_and(|p| p != self.selected_texts()) {
                self.put(self.selection().0);
            }
        }
        ok
    }

    /// 選択にかかる段落の文字（段落でないブロックは空）。
    fn selected_texts(&self) -> Vec<String> {
        let (from, to) = self.selection();
        let text = |b: &Block| match b {
            Block::Paragraph(p) => p.runs.iter().map(|r| r.text.as_str()).collect(),
            _ => String::new(),
        };
        let blocks = self.blocks().get(from.block..=to.block);
        blocks.unwrap_or_default().iter().map(text).collect()
    }

    /// 本文の位置が要る操作（表・画像・脚注・目次を入れるなど）。`f` に選択の本文での範囲を渡す。
    /// セルの中では断る。
    pub fn edit_body(
        &mut self,
        f: impl FnOnce(&mut Editor, Pos, Pos) -> Result<(), EditError>,
    ) -> bool {
        if self.refuse_in_cell() {
            return false;
        }
        let (from, to) = self.selection();
        self.edit_document(|e| f(e, from, to))
    }

    fn refuse_in_cell(&mut self) -> bool {
        let inside = self.cell.is_some();
        if inside {
            self.notice = Some(IN_CELL.to_string());
        }
        inside
    }

    /// 本文のブロックの数が変わったら（`before` は前の数）、セルの番号は当てにならないので表の外へ出る。
    fn settle(&mut self, before: usize) {
        if self.editor.document().body.len() != before {
            self.leave_cell();
        }
        self.fix_caret();
    }

    /// 検索の該当などを選ぶ（文書の中に収める）。
    pub fn select(&mut self, from: Pos, to: Pos) {
        self.forget_typing();
        self.marked = None;
        self.anchor = from;
        self.head = to;
        self.fix_caret();
    }

    /// 押した所（セルの中か本文）へキャレットを移す。
    pub fn click_in(&mut self, cell: Option<CellAt>, pos: Pos) {
        self.cell = cell;
        self.select(pos, pos);
    }

    /// 行き先の中で、クリック・ドラッグした位置へ（`extend` は選択を広げる）。変換中の文字はそのまま確定する。
    pub fn click(&mut self, pos: Pos, extend: bool) {
        let anchor = if extend { self.anchor } else { pos };
        self.select(anchor, pos);
    }

    /// 次に打つ文字の書式と、続けて打っている文字のまとまりを終える。
    fn forget_typing(&mut self) {
        self.cell_end = None;
        self.pending = None;
        self.typing = None;
        self.picture = None;
    }

    /// キャレットの段落の画像を選ぶ（次の Delete・Backspace・切り取りはこの画像）。
    pub fn pick_picture(&mut self, run: usize) {
        self.picture = Some((run, self.head, self.rev));
    }

    /// 選んでいる画像（段落の番号・ランの番号）。
    pub fn picked_picture(&self) -> Option<(usize, usize)> {
        let (run, at, rev) = self.picture?;
        let same = self.cell.is_none() && self.anchor == at && self.head == at && self.rev == rev;
        same.then_some((at.block, run))
    }

    /// 選んでいる画像があれば消す（右クリックの「画像を削除」と同じ操作）。
    fn delete_picked(&mut self) -> bool {
        let Some((block, run)) = self.picked_picture() else {
            return false;
        };
        self.forget_typing();
        self.edit_selection(|e, _, _| e.delete_image(block, run));
        true
    }

    /// 選択を消してキャレットを始めに置く。選択が無ければ何もしない。
    fn delete_selection(&mut self) -> bool {
        if !self.has_selection() {
            return true;
        }
        let (from, to) = self.selection();
        if self.do_edit(Edit::DeleteRange { from, to }) {
            self.put(from);
            true
        } else {
            false
        }
    }

    /// 前の操作の知らせを消す（縦書きの知らせは残す）。
    pub fn clear_notice(&mut self) {
        self.notice = self.vertical.then(|| VERTICAL_NOTICE.to_string());
    }

    pub fn key(&mut self, key: Key, shift: bool) {
        self.clear_notice();
        if self.is_composing() {
            return;
        }
        if matches!(key, Key::Backspace | Key::Delete) && self.delete_picked() {
            return;
        }
        if matches!(key, Key::Backspace | Key::Delete) && self.cell_end.is_some() {
            if self.allowed() {
                self.clear_picked();
            }
            return;
        }
        // Enter は、選んであった書式を次の段落へ持って行く。
        let chosen = self.pending.clone();
        self.forget_typing();
        if key == Key::Enter {
            self.pending = chosen;
        }
        match key {
            Key::Backspace | Key::Delete | Key::Enter => {
                if self.allowed() {
                    self.edit_key(key);
                }
            }
            _ if !shift && self.cross(key) => {}
            _ => self.move_key(key, shift),
        }
    }

    /// 端で矢印を押したときの、セルどうし・セルと本文の行き来。移ったら true。
    fn cross(&mut self, key: Key) -> bool {
        let h = self.head;
        let (dir, at_edge) = match key {
            Key::Left => (
                Dir::Left,
                h.offset == 0 && self.prev_para(h.block).is_none(),
            ),
            Key::Right => (
                Dir::Right,
                h.offset == self.len(h.block) && self.next_para(h.block).is_none(),
            ),
            Key::Up => (Dir::Up, self.prev_para(h.block).is_none()),
            Key::Down => (Dir::Down, self.next_para(h.block).is_none()),
            _ => return false,
        };
        if self.has_selection() {
            return false;
        }
        let forward = matches!(dir, Dir::Right | Dir::Down);
        let Some(at) = self.cell else {
            // 本文からは、すぐ隣が表のときだけ入る（左右は段落の端で）。
            let edge = match dir {
                Dir::Left => h.offset == 0,
                Dir::Right => h.offset == self.len(h.block),
                Dir::Up | Dir::Down => true,
            };
            let next = self.next_block(h.block, forward);
            return edge && next.is_some_and(|b| !self.is_para(b)) && self.go_body(h.block, dir);
        };
        if !at_edge {
            return false;
        }
        let doc = self.editor.document();
        let from = TableSel {
            row: at.row,
            col: at.cell,
        };
        let to = match dir {
            Dir::Left | Dir::Right => table_ui::tab(doc, at.block, from, !forward),
            Dir::Up | Dir::Down => table_ui::step(doc, at.block, from, dir),
        };
        if to == from {
            return self.go_body(at.block, dir);
        }
        self.enter_cell(at.block, to, !forward)
    }

    /// 本文で `from` の隣の、キャレットを置けるブロック（段落か、セルのある表）。
    fn next_block(&self, from: usize, forward: bool) -> Option<usize> {
        let body = &self.editor.document().body;
        let ok = |b: &usize| match body.get(*b) {
            Some(Block::Paragraph(_)) => true,
            Some(Block::Table(t)) => t.rows.iter().any(|r| !r.cells.is_empty()),
            _ => false,
        };
        if forward {
            (from + 1..body.len()).find(ok)
        } else {
            (0..from).rev().find(ok)
        }
    }

    /// 本文の `from` の隣へ移る（表ならその端のセルへ）。隣が無ければ動かず false。
    fn go_body(&mut self, from: usize, dir: Dir) -> bool {
        let forward = matches!(dir, Dir::Right | Dir::Down);
        let Some(block) = self.next_block(from, forward) else {
            return false;
        };
        let Some(Block::Table(t)) = self.editor.document().body.get(block) else {
            self.cell = None;
            let offset = if forward { 0 } else { self.len(block) };
            self.put(Pos { block, offset });
            return true;
        };
        let last = TableSel {
            row: t.rows.len(),
            col: if dir == Dir::Up { 0 } else { usize::MAX },
        };
        let sel = if forward { TableSel::default() } else { last };
        self.enter_cell(block, sel, !forward)
    }

    /// Tab・Shift+Tab（`back`）で次・前のセルへ。最後のセルの Tab は行を足す。
    pub fn tab_cell(&mut self, back: bool) {
        let Some(at) = self.cell else { return };
        let from = TableSel {
            row: at.row,
            col: at.cell,
        };
        let to = table_ui::tab(self.editor.document(), at.block, from, back);
        if to != from {
            self.enter_cell(at.block, to, true);
        } else if !back {
            let rows = table_ui::dims(self.editor.document(), at.block).map_or(0, |d| d.0);
            if self.edit_document(|e| e.insert_row(at.block, rows)) {
                self.enter_cell(at.block, TableSel { row: rows, col: 0 }, false);
            }
        }
    }

    fn para_chars(&self, block: usize) -> Vec<char> {
        match self.blocks().get(block) {
            Some(Block::Paragraph(p)) => p.runs.iter().flat_map(|r| r.text.chars()).collect(),
            _ => Vec::new(),
        }
    }

    /// 段落の中でカーソルが止まれる位置（見た目の1文字の境目。異体字や肌色つきの絵文字は割らない）。
    fn stops(&self, block: usize) -> impl Iterator<Item = usize> {
        let text: String = self.para_chars(block).into_iter().collect();
        let ends: Vec<usize> = text
            .graphemes(true)
            .scan(0, |n, g| {
                *n += g.chars().count();
                Some(*n)
            })
            .collect();
        std::iter::once(0).chain(ends)
    }

    /// `offset` が文字の途中なら、その文字の頭へ。
    fn snap(&self, block: usize, offset: usize) -> usize {
        self.stops(block)
            .take_while(|&i| i <= offset)
            .last()
            .unwrap_or(0)
    }

    /// `offset` の隣の境目。
    fn step(&self, block: usize, offset: usize, forward: bool) -> usize {
        match forward {
            true => self.stops(block).find(|&i| i > offset).unwrap_or(offset),
            false => self
                .stops(block)
                .take_while(|&i| i < offset)
                .last()
                .unwrap_or(0),
        }
    }

    /// 単語ひとつ分の移動先。段落の端では隣の段落へ。
    fn word_pos(&self, from: Pos, forward: bool) -> Pos {
        let c = self.para_chars(from.block);
        let mut i = from.offset.min(c.len());
        let space = |i: usize| class(c[i]) == Class::Space;
        if forward {
            if i == c.len() {
                return self
                    .next_para(from.block)
                    .map_or(from, |block| Pos { block, offset: 0 });
            }
            let first = class(c[i]);
            while i < c.len() && class(c[i]) == first {
                i += 1;
            }
            while i < c.len() && space(i) {
                i += 1;
            }
        } else {
            if i == 0 {
                return self.prev_para(from.block).map_or(from, |block| Pos {
                    block,
                    offset: self.len(block),
                });
            }
            while i > 0 && space(i - 1) {
                i -= 1;
            }
            if i > 0 {
                let first = class(c[i - 1]);
                while i > 0 && class(c[i - 1]) == first {
                    i -= 1;
                }
            }
        }
        // 異体字などの途中は、進む向きの境目へ。
        let mut to = self.snap(from.block, i);
        if forward && to < i {
            to = self.step(from.block, i, true);
        }
        Pos { offset: to, ..from }
    }

    /// Ctrl（Mac は Option）＋左右。
    pub fn move_word(&mut self, forward: bool, shift: bool) {
        let to = self.word_pos(self.head, forward);
        self.click(to, shift);
    }

    /// Ctrl（Mac は Option）＋ Backspace・Delete。選択があれば選択を消す。
    pub fn delete_word(&mut self, forward: bool) {
        let key = if forward { Key::Delete } else { Key::Backspace };
        if self.delete_picked() {
            return;
        }
        if !self.has_selection() && !self.is_composing() {
            let to = self.word_pos(self.head, forward);
            // 段落の端では、1文字の削除と同じ（段落をつなぐ）。
            if to.block == self.head.block {
                self.anchor = to;
            }
        }
        self.key(key, false);
    }

    /// 文書（セルの中からも）の頭か末尾へ。
    pub fn move_doc(&mut self, end: bool, shift: bool) {
        // セルの中からの選択の拡張は、セルの中にとどめる。
        if !shift {
            self.cell = None;
        }
        let n = self.blocks().len();
        let block = if end {
            (0..n).rev().find(|&b| self.is_para(b))
        } else {
            (0..n).find(|&b| self.is_para(b))
        };
        if let Some(block) = block {
            let offset = if end { self.len(block) } else { 0 };
            self.click(Pos { block, offset }, shift);
        }
    }

    /// ダブルクリック: キャレットの所の、同じ種類の文字の並びを選ぶ。
    pub fn select_word(&mut self) {
        let h = self.head;
        let c = self.para_chars(h.block);
        if c.is_empty() {
            return;
        }
        let at = h.offset.min(c.len() - 1);
        let same = |i: &usize| class(c[*i]) == class(c[at]);
        let from = (0..at).rev().take_while(same).last().unwrap_or(at);
        let to = (at..c.len()).take_while(same).last().unwrap_or(at) + 1;
        self.select(Pos { offset: from, ..h }, Pos { offset: to, ..h });
    }

    /// トリプルクリック: 段落を選ぶ。
    pub fn select_paragraph(&mut self) {
        let h = self.head;
        let offset = self.len(h.block);
        self.select(Pos { offset: 0, ..h }, Pos { offset, ..h });
    }

    /// `a` と `b` の間（本文かセルの中）に、表などの段落でない物があるか。
    pub fn crosses_object(&self, a: usize, b: usize) -> bool {
        (a.min(b)..a.max(b)).any(|i| !self.is_para(i))
    }

    fn move_key(&mut self, key: Key, shift: bool) {
        let h = self.head;
        let to = match key {
            Key::Left if !shift && self.has_selection() => self.selection().0,
            Key::Right if !shift && self.has_selection() => self.selection().1,
            Key::Left if h.offset > 0 => Pos {
                offset: self.step(h.block, h.offset, false),
                ..h
            },
            Key::Left => self.prev_para(h.block).map_or(h, |b| Pos {
                block: b,
                offset: self.len(b),
            }),
            Key::Right if h.offset < self.len(h.block) => Pos {
                offset: self.step(h.block, h.offset, true),
                ..h
            },
            Key::Right => self.next_para(h.block).map_or(h, |b| Pos {
                block: b,
                offset: 0,
            }),
            Key::Up => self
                .prev_para(h.block)
                .map_or(Pos { offset: 0, ..h }, |b| Pos {
                    block: b,
                    offset: self.snap(b, h.offset.min(self.len(b))),
                }),
            Key::Down => self.next_para(h.block).map_or(
                Pos {
                    offset: self.len(h.block),
                    ..h
                },
                |b| Pos {
                    block: b,
                    offset: self.snap(b, h.offset.min(self.len(b))),
                },
            ),
            Key::Home => Pos { offset: 0, ..h },
            Key::End => Pos {
                offset: self.len(h.block),
                ..h
            },
            Key::SelectAll => {
                let last = (0..self.blocks().len())
                    .rev()
                    .find(|&b| self.is_para(b))
                    .unwrap_or(0);
                let first = (0..=last).find(|&b| self.is_para(b)).unwrap_or(0);
                self.anchor = Pos {
                    block: first,
                    offset: 0,
                };
                self.head = Pos {
                    block: last,
                    offset: self.len(last),
                };
                return;
            }
            _ => h,
        };
        self.head = to;
        if !shift {
            self.anchor = to;
        }
    }

    fn edit_key(&mut self, key: Key) {
        if self.has_selection() {
            if key == Key::Enter {
                if self.delete_selection() {
                    self.split();
                }
            } else {
                self.delete_selection();
            }
            return;
        }
        let h = self.head;
        // 空の一覧の段落の Enter と、一覧の段落の頭の Backspace は、段を上げるか一覧から外す。
        let leaves_list = match key {
            Key::Enter => self.len(h.block) == 0,
            Key::Backspace => h.offset == 0,
            _ => false,
        };
        if leaves_list && self.shift_list(-1) {
            return;
        }
        match key {
            Key::Enter => self.split(),
            Key::Backspace if h.offset > 0 => {
                let from = Pos {
                    offset: self.step(h.block, h.offset, false),
                    ..h
                };
                if self.do_edit(Edit::DeleteRange { from, to: h }) {
                    self.put(from);
                }
            }
            Key::Backspace => {
                if let Some(b) = self.prev_para(h.block) {
                    let from = Pos {
                        block: b,
                        offset: self.len(b),
                    };
                    // 間に表などがあれば段落どうしは結ばない。
                    if b + 1 == h.block && self.do_edit(Edit::DeleteRange { from, to: h }) {
                        self.put(from);
                    }
                }
            }
            Key::Delete if h.offset < self.len(h.block) => {
                let to = Pos {
                    offset: self.step(h.block, h.offset, true),
                    ..h
                };
                self.do_edit(Edit::DeleteRange { from: h, to });
            }
            Key::Delete => {
                if let Some(b) = self.next_para(h.block)
                    && b == h.block + 1
                {
                    self.do_edit(Edit::DeleteRange {
                        from: h,
                        to: Pos {
                            block: b,
                            offset: 0,
                        },
                    });
                }
            }
            _ => {}
        }
    }

    /// キャレットの段落が一覧なら、段を `delta` だけ変える（一番上の段で上げると一覧から外す）。
    /// 一覧でなければ何もせず false。
    fn shift_list(&mut self, delta: i32) -> bool {
        let doc = self.editor.document();
        let Some(Block::Paragraph(p)) = self.blocks().get(self.head.block) else {
            return false;
        };
        let Some(r) = doc.numbering_of(p).filter(|r| r.num_id != 0) else {
            return false;
        };
        let out = delta < 0 && r.level == 0;
        self.edit_selection(|e, from, to| {
            if out {
                e.remove_list(from, to)
            } else {
                e.shift_list_level(from, to, delta)
            }
        });
        true
    }

    /// 一覧の段落の頭の Tab・Shift+Tab。受け取ったら true。
    pub fn tab_list(&mut self, back: bool) -> bool {
        !self.has_selection()
            && !self.is_composing()
            && self.head.offset == 0
            && self.allowed()
            && self.shift_list(if back { -1 } else { 1 })
    }

    /// 見出しの終わりで改行したか（次は標準の段落にする）。節の区切りを持つ段落は、分け方を `ppew_wml` に任せる。
    /// shortcut: `w:next` は見ない（モデルに無い）。`ppew_wml` の `Style` に入ったら、そのスタイルにする。
    fn ends_heading(&self) -> bool {
        let doc = self.editor.document();
        let Some(Block::Paragraph(p)) = self.blocks().get(self.head.block) else {
            return false;
        };
        let section_end =
            !p.source.part.is_empty() && doc.sections.iter().any(|s| s.source == p.source);
        self.head.offset == self.len(self.head.block)
            && self.head.offset > 0
            && !section_end
            && outline::heading_level(doc, p).is_some()
    }

    fn split(&mut self) {
        let h = self.head;
        let heading = self.ends_heading();
        // 書体・大きさ・色・太字は次の段落へ続ける（見出しの次は標準に戻る）。
        // shortcut: 空の段落の書式は保存されず、キャレットを移すと忘れる。
        let like = (!heading).then(|| self.next_run());
        self.pending = None;
        let done = if heading {
            self.edit_selection(|e, _, b| {
                e.apply(Edit::Replace {
                    at: b + 1,
                    remove: 0,
                    with: vec![Block::Paragraph(Paragraph::default())],
                })
            })
        } else {
            self.do_edit(Edit::SplitParagraph { pos: h })
        };
        if done {
            self.put(Pos {
                block: h.block + 1,
                offset: 0,
            });
            if self.len(h.block + 1) == 0 {
                self.pending = like.filter(|l| *l != Run::default());
            }
        }
    }

    /// 確定した文字の入力（選択があれば置き換える）。画面は `commit` を通る。
    #[cfg(test)]
    pub fn insert(&mut self, text: &str) {
        if !self.allowed() {
            return;
        }
        if !self.delete_selection() {
            return;
        }
        self.insert_at_head(text);
    }

    fn insert_at_head(&mut self, text: &str) {
        let text = norm(text);
        if text.is_empty() {
            return;
        }
        let h = self.head;
        if !text.contains('\n') {
            if self.do_edit(Edit::InsertText {
                pos: h,
                text: text.clone(),
            }) {
                self.put(Pos {
                    offset: h.offset + text.chars().count(),
                    ..h
                });
            }
            return;
        }
        let pasted = self.run(|ed, cell| match cell {
            Some(at) => ed.paste_text_in_cell(at, h, &text),
            None => ed.paste_text(h, &text),
        });
        if pasted {
            let lines: Vec<&str> = text.split('\n').collect();
            let last = lines.last().map_or(0, |l| l.chars().count());
            self.put(Pos {
                block: h.block + lines.len() - 1,
                offset: last,
            });
        }
    }

    /// 打った文字を1歩で入れる（`like` は打つ前に選んだ書式）。
    fn insert_run(&mut self, pos: Pos, text: &str, like: Option<&Run>) -> bool {
        let Some(like) = like else {
            let text = text.to_string();
            return self.do_edit(Edit::InsertText { pos, text });
        };
        let run = Run {
            text: text.to_string(),
            ..like.clone()
        };
        let clip = Clip {
            paras: vec![Paragraph {
                runs: vec![run].into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        self.run(|ed, cell| match cell {
            Some(at) => ed.paste_in_cell(at, pos, &clip),
            None => ed.paste(pos, &clip),
        })
    }

    /// `start` に `text` を入れてキャレットをその後ろへ。
    fn type_at(&mut self, start: Pos, text: &str, like: Option<&Run>) -> bool {
        let ok = self.insert_run(start, text, like);
        if ok {
            self.typed_rev = Some(self.rev);
            self.put(Pos {
                offset: start.offset + text.chars().count(),
                ..start
            });
        }
        ok
    }

    /// 変換中の文字を消し、付けていた書式を返す。入れた1歩を戻すので、元に戻す段は増えない。
    fn drop_marked(&mut self) -> Option<Run> {
        if let Some((from, to)) = self.marked.take() {
            if self.typed_rev == Some(self.rev) && self.editor.undo() {
                self.rev += 1;
                self.put(from);
            } else if self.do_edit(Edit::DeleteRange { from, to }) {
                self.put(from);
            }
        }
        self.marked_like.take()
    }

    /// 変換中の文字（IME）。前の変換中の文字は置き換える。空文字で消す。
    pub fn set_marked(&mut self, text: &str) {
        if !self.allowed() {
            return;
        }
        self.cell_end = None;
        let like = if self.is_composing() {
            self.drop_marked()
        } else {
            let like = self.selected_like();
            if !self.delete_selection() {
                return;
            }
            self.pending.take().or_else(|| self.differing(like))
        };
        self.typing = None;
        let text: String = norm(text).replace('\n', "");
        let from = self.head;
        if text.is_empty() {
            self.pending = like;
        } else if self.type_at(from, &text, like.as_ref()) {
            self.marked = Some((from, self.head));
            self.marked_like = like;
        }
    }

    /// 打った文字・変換の確定（`text` があればそれに置き換える）。続けて打った文字は1歩で戻り、変換の確定は
    /// それだけで1歩。
    pub fn commit(&mut self, text: &str) {
        self.cell_end = None;
        let composed = self.is_composing();
        let like = if composed {
            self.drop_marked()
        } else if self.has_selection() {
            let like = self.selected_like();
            if !self.delete_selection() {
                return;
            }
            self.differing(like)
        } else {
            self.pending.take()
        };
        if !self.allowed() {
            return;
        }
        let text = norm(text);
        if text.is_empty() {
            self.pending = like;
            return;
        }
        let last = self.typing.take();
        if text.contains('\n') {
            self.insert_at_head(&text);
            return;
        }
        let end = |g: &Typing| Pos {
            offset: g.start.offset + g.text.chars().count(),
            ..g.start
        };
        let joined = last.filter(|g| {
            !composed
                && like.is_none()
                && self.typed_rev == Some(self.rev)
                && end(g) == self.head
                && g.at.elapsed() < TYPING_GAP
        });
        // 前の1歩を戻して、つないだ文字で入れ直す。
        let mut prev = None;
        let (start, all, like) = match joined {
            Some(g) if self.editor.undo() => {
                prev = Some(g.text.clone());
                (g.start, g.text + &text, g.like)
            }
            _ => (self.head, text, like),
        };
        let typed = self.type_at(start, &all, like.as_ref());
        // 断られたときは、戻した前の文字を入れ直す。
        if let (false, Some(prev)) = (typed, prev) {
            self.type_at(start, &prev, like.as_ref());
        }
        if typed {
            self.typing = (!composed).then(|| Typing {
                start,
                text: all,
                like,
                at: Instant::now(),
            });
        }
    }

    pub fn undo(&mut self) {
        self.history(Editor::undo);
    }

    pub fn redo(&mut self) {
        self.history(Editor::redo);
    }

    fn history(&mut self, f: impl FnOnce(&mut Editor) -> bool) {
        self.forget_typing();
        let old = self.editor.document().body.clone();
        if !f(&mut self.editor) {
            return;
        }
        self.rev += 1;
        self.settle(old.len());
        // キャレット（と画面）は変わった所へ。本文の外（ヘッダーなど）の変化では動かさない。
        let Some(c) = changed_at(&old, &self.editor.document().body) else {
            return;
        };
        let here = self.cell == c.cell && (c.pos.block..c.end).contains(&self.head.block);
        if c.text || !here {
            self.cell = c.cell;
            self.put(c.pos);
            self.fix_caret();
        }
    }

    /// 元に戻したあとなどに、キャレットが行き先の外に出ないように寄せる。
    /// セルが無くなっていれば表の外へ出る。
    fn fix_caret(&mut self) {
        self.marked = None;
        // 表の形が変わって角のセルが無くなれば、複数の選択は解く。
        if self.cell_end.is_some_and(|(row, cell)| {
            let at = self.cell.map(|c| CellAt { row, cell, ..c });
            at.is_none_or(|c| c.blocks(self.editor.document()).is_none())
        }) {
            self.cell_end = None;
        }
        if let Some(at) = self.cell {
            let doc = self.editor.document();
            let sel = TableSel {
                row: at.row,
                col: at.cell,
            };
            let TableSel { row, col } = table_ui::clamp(doc, at.block, sel);
            let now = CellAt {
                row,
                cell: col,
                ..at
            };
            if now.blocks(doc).is_none() {
                return self.leave_cell();
            }
            self.cell = Some(now);
        }
        let n = self.blocks().len();
        // セルの中の、段落でない所（`tcPr` など）は先頭の段落へ。
        let first = self.cell.map(|_| cell_range(self.blocks()).0);
        let fix = |p: Pos| {
            let block = p.block.min(n.saturating_sub(1));
            match first {
                Some(f) if !self.is_para(block) => f,
                _ => Pos {
                    block,
                    offset: self.snap(block, p.offset.min(self.len(block))),
                },
            }
        };
        (self.anchor, self.head) = (fix(self.anchor), fix(self.head));
    }

    // ---- IME との受け渡し（UTF-16。キャレットのある段落だけを見せる） ----

    fn head_para_text(&self) -> String {
        match self.blocks().get(self.head.block) {
            Some(Block::Paragraph(p)) => p.runs.iter().map(|r| r.text.as_str()).collect(),
            _ => String::new(),
        }
    }

    fn utf16_at(&self, offset: usize) -> usize {
        self.head_para_text()
            .chars()
            .take(offset)
            .map(char::len_utf16)
            .sum()
    }

    /// `utf16_at` の逆: キャレットのある段落の UTF-16 の位置 → 本文の位置。
    pub fn pos_at_utf16(&self, n: usize) -> Pos {
        let mut left = n;
        let offset = self
            .head_para_text()
            .chars()
            .take_while(|c| {
                let fits = left >= c.len_utf16();
                left = left.saturating_sub(c.len_utf16());
                fits
            })
            .count();
        Pos {
            block: self.head.block,
            offset,
        }
    }

    pub fn caret_utf16(&self) -> usize {
        self.utf16_at(self.head.offset)
    }

    pub fn marked_utf16(&self) -> Option<std::ops::Range<usize>> {
        let (a, b) = self.marked?;
        Some(self.utf16_at(a.offset)..self.utf16_at(b.offset))
    }

    /// 段落の文字のうち UTF-16 の範囲の部分。
    pub fn text_utf16(&self, r: std::ops::Range<usize>) -> String {
        let u: Vec<u16> = self.head_para_text().encode_utf16().collect();
        let end = r.end.min(u.len());
        String::from_utf16_lossy(&u[r.start.min(end)..end])
    }

    /// 変換中の文字をそのまま確定する。
    pub fn unmark(&mut self) {
        self.marked = None;
    }

    // ---- 書式（WR-M3-3b。いまのモデルで持てる 太字・斜体・段落の書式だけ） ----

    fn copy_range(&self) -> Result<Clip, EditError> {
        let (from, to) = self.selection();
        match self.cell {
            Some(at) => self.editor.copy_in_cell(at, from, to),
            None => self.editor.copy(from, to),
        }
    }

    fn selected_all(&self, f: impl Fn(&ppew_wml::model::Run) -> bool) -> bool {
        let ranges = self.picked_ranges();
        if !ranges.is_empty() {
            return ranges.into_iter().all(|(at, from, to)| {
                let formats = self.editor.copy_formats_in_cell(at, from, to);
                formats.is_ok_and(|c| c.paras.iter().flat_map(|p| &p.runs).all(&f))
            });
        }
        let (from, to) = self.selection();
        let formats = match self.cell {
            Some(at) => self.editor.copy_formats_in_cell(at, from, to),
            None => self.editor.copy_formats(from, to),
        };
        formats.is_ok_and(|c| c.paras.iter().flat_map(|p| &p.runs).all(f))
    }

    pub fn is_bold(&self) -> bool {
        self.has_selection() && self.selected_all(|r| r.bold)
    }

    pub fn is_italic(&self) -> bool {
        self.has_selection() && self.selected_all(|r| r.italic)
    }

    /// 何も選ばずに選んだ書式（道具バーの作り直しの目印）。
    pub fn pending(&self) -> Option<&Run> {
        self.pending.as_ref()
    }

    /// 次に打つ文字の書式（選んでいなければ直前の文字と同じ）。文字の書式だけを持つ。
    pub fn next_run(&self) -> Run {
        if let Some(r) = &self.pending {
            return r.clone();
        }
        self.format_before(self.head)
    }

    /// `pos` の直前の文字の、文字の書式。
    fn format_before(&self, pos: Pos) -> Run {
        let r = match self.blocks().get(pos.block) {
            Some(Block::Paragraph(p)) => toolbar_state::run_at(&p.runs, pos.offset),
            _ => None,
        };
        r.map_or_else(Run::default, |r| Run {
            bold: r.bold,
            italic: r.italic,
            underline: r.underline,
            strike: r.strike,
            vert_align: r.vert_align,
            font: r.font.clone(),
            size: r.size,
            color: r.color.clone(),
            ..Default::default()
        })
    }

    /// 選択の最初の文字の書式（上から打つ字に引き継ぐ）。段落の末尾から始まる選択は `None`。
    fn selected_like(&self) -> Option<Run> {
        let (from, _) = self.selection();
        (from.offset < self.len(from.block)).then(|| {
            self.format_before(Pos {
                offset: from.offset + 1,
                ..from
            })
        })
    }

    /// 消した後にそのまま打つと付く書式と違うときだけ返す。
    fn differing(&self, like: Option<Run>) -> Option<Run> {
        like.filter(|l| *l != self.format_before(self.head))
    }

    /// 何も選んでいないときの書式: 次に打つ文字の分として覚える（変換中は変えない）。
    fn set_pending(&mut self, f: impl FnOnce(&mut Run)) {
        if self.is_composing() {
            return;
        }
        let mut r = self.next_run();
        f(&mut r);
        self.typing = None;
        self.pending = None;
        // 直前の文字と同じに戻したら、覚えることは無い。
        self.pending = (r != self.next_run()).then_some(r);
    }

    /// 選択範囲の太字・斜体を切り替える（全部そうなら外す、そうでなければ付ける）。選択が無ければ次に打つ文字に。
    pub fn toggle(&mut self, bold: bool) {
        if !self.allowed() {
            return;
        }
        if !self.has_selection() {
            return self.set_pending(|r| {
                let on = if bold { &mut r.bold } else { &mut r.italic };
                *on = !*on;
            });
        }
        let on = !(if bold {
            self.is_bold()
        } else {
            self.is_italic()
        });
        let (from, to) = self.selection();
        self.do_edit(Edit::SetRunFormat {
            from,
            to,
            bold: bold.then_some(on),
            italic: (!bold).then_some(on),
        });
    }

    /// 選択の全部の文字に飾りが掛かっているか（ボタンの押下表示）。
    pub fn has_effect(&self, what: Effect) -> bool {
        let e = self.effects();
        self.has_selection()
            && match what {
                Effect::Underline => e.underline,
                Effect::Strike => e.strike,
                Effect::Superscript => e.vert_align == Some(VertAlign::Superscript),
                Effect::Subscript => e.vert_align == Some(VertAlign::Subscript),
            }
    }

    /// 選択の全部の文字に掛かっている飾り（読めなければ何も無い扱い）。
    pub fn effects(&self) -> RunEffects {
        let ranges = self.picked_ranges();
        let of = |(at, from, to)| {
            let e = self.editor.run_effects_in_cell(at, from, to);
            e.unwrap_or_default()
        };
        if let Some(all) = ranges.into_iter().map(of).reduce(|a, b| RunEffects {
            underline: a.underline && b.underline,
            strike: a.strike && b.strike,
            vert_align: a.vert_align.filter(|_| a.vert_align == b.vert_align),
        }) {
            return all;
        }
        let (from, to) = self.selection();
        match self.cell {
            Some(at) => self.editor.run_effects_in_cell(at, from, to),
            None => self.editor.run_effects(from, to),
        }
        .unwrap_or_default()
    }

    /// 選択範囲の飾りを切り替える（全部そうなら外す、そうでなければ付ける）。
    pub fn toggle_effect(&mut self, what: Effect) {
        if !self.allowed() {
            return;
        }
        if !self.has_selection() {
            return self.set_pending(|r| {
                let flip = |v| (r.vert_align != Some(v)).then_some(v);
                match what {
                    Effect::Underline => r.underline = !r.underline,
                    Effect::Strike => r.strike = !r.strike,
                    Effect::Superscript => r.vert_align = flip(VertAlign::Superscript),
                    Effect::Subscript => r.vert_align = flip(VertAlign::Subscript),
                }
            });
        }
        let on = !self.has_effect(what);
        let (from, to) = self.selection();
        let vert = |v| Some(on.then_some(v));
        let (underline, strike, vert_align) = match what {
            Effect::Underline => (Some(on), None, None),
            Effect::Strike => (None, Some(on), None),
            Effect::Superscript => (None, None, vert(VertAlign::Superscript)),
            Effect::Subscript => (None, None, vert(VertAlign::Subscript)),
        };
        self.do_edit(Edit::SetRunEffects {
            from,
            to,
            underline,
            strike,
            vert_align,
        });
    }

    /// 選択にかかる段落の揃え（そろっていなければ `None`）。
    pub fn align(&self) -> Option<Align> {
        let (from, to) = self.selection();
        match self.cell {
            Some(at) => self.editor.align_in_cell(at, from, to),
            None => self.editor.align(from, to),
        }
        .ok()
        .flatten()
    }

    /// 選択（無ければキャレット）にかかる段落の揃えを変える。
    pub fn set_align(&mut self, align: Align) {
        if !self.allowed() {
            return;
        }
        let (from, to) = self.selection();
        self.do_edit(Edit::SetAlign {
            from,
            to,
            align: Some(align),
        });
    }

    /// 選択範囲のフォント・大きさ・文字色を変える。選択が無ければ次に打つ文字に。
    pub fn set_run_style(&mut self, c: &Choice) {
        if !self.allowed() {
            return;
        }
        if !self.has_selection() {
            return self.set_pending(|r| run_style_ui::apply(c, r));
        }
        let (from, to) = self.selection();
        self.do_edit(run_style_ui::edit(c, from, to));
    }

    /// Ctrl/⌘+Enter。段落を分けて、後ろの段落の前で改ページする。元に戻すのは1回。
    pub fn break_page(&mut self) {
        self.editor.begin_group();
        self.key(Key::Enter, false);
        self.set_para(Para::PageBreakBefore(true));
        self.editor.end_group();
    }

    /// 選択（無ければキャレット）にかかる段落すべてに段落の書式を当てる。
    pub fn set_para(&mut self, what: Para) {
        // セルの中の段落の前では改ページできない。
        if !self.allowed() || (matches!(what, Para::PageBreakBefore(_)) && self.refuse_in_cell()) {
            return;
        }
        if self.cell_end.is_some() {
            return self.each_picked(|t| t.set_para(what));
        }
        let (from, to) = self.selection();
        for b in from.block..=to.block {
            let Some(Block::Paragraph(Paragraph { props, .. })) = self.blocks().get(b) else {
                continue;
            };
            let mut props: ParaProps = props.clone();
            match what {
                // 「行」の倍数で入れる（固定値の行間だった段落も倍数にする）。
                Para::Line(v) => props.line = Some((v, LineRule::Auto)),
                Para::Before(v) => props.before = Some(v),
                Para::After(v) => props.after = Some(v),
                Para::IndentBy(d) => {
                    props.left = Some(props.left.unwrap_or(0).saturating_add(d).max(0));
                }
                Para::FirstLine(v) => props.first_line = Some(v),
                Para::PageBreakBefore(on) => props.page_break_before = Some(on),
            }
            if !self.do_edit(Edit::SetParaProps { block: b, props }) {
                return;
            }
        }
    }

    // ---- クリップボード（WR-M3-3d） ----

    /// コピー。OS に渡す文字を返す（選択が無ければ `None`）。
    pub fn copy(&mut self) -> Option<String> {
        if !self.has_selection() {
            return None;
        }
        if self.cell_end.is_some() {
            CLIP.set(None);
            return Some(self.picked_text());
        }
        match self.copy_range() {
            Ok(c) => {
                let t = c.plain_text();
                if c.section_break {
                    self.notice = Some(SECTION_NOT_COPIED.to_string());
                }
                CLIP.set(Some(c));
                Some(t)
            }
            Err(e) => {
                self.fail(e);
                None
            }
        }
    }

    pub fn cut(&mut self) -> Option<String> {
        if !self.allowed() {
            return None;
        }
        if self.cell_end.is_some() {
            let t = self.copy();
            self.clear_picked();
            return t;
        }
        if self.delete_picked() {
            self.notice = Some(CUT_PICTURE.to_string());
            return None;
        }
        let (from, to) = self.selection();
        // コピーは表を文字にするので、切り取ると貼り戻せない。
        if self.crosses_object(from.block, to.block) {
            self.notice = Some(CUT_TABLE.to_string());
            return None;
        }
        if self.copy_range().is_ok_and(|c| c.section_break) {
            self.notice = Some(CUT_SECTION.to_string());
            return None;
        }
        let t = self.copy()?;
        // `Editor::cut` は、画像だけの行の画像も消す（`DeleteRange` は後ろに残す）。
        if self.run(|ed, cell| match cell {
            Some(at) => ed.cut_in_cell(at, from, to).map(drop),
            None => ed.cut(from, to).map(drop),
        }) {
            self.put(from);
        }
        Some(t)
    }

    /// 貼り付け。`os_text` は OS のクリップボードの文字。自分がコピーした文字と同じなら書式つき、
    /// `plain_only`（⇧⌘V）や他のアプリの文字なら文字だけ。
    pub fn paste(&mut self, os_text: Option<&str>, plain_only: bool) {
        let Some(text) = os_text else { return };
        self.forget_typing();
        if !self.allowed() || !self.delete_selection() {
            return;
        }
        let clip = CLIP
            .with_borrow(Clone::clone)
            .filter(|c| !plain_only && c.plain_text() == text);
        let Some(c) = clip else {
            if !plain_only && self.cell.is_none() && self.paste_table(text) {
                return;
            }
            self.insert_at_head(text);
            return;
        };
        let h = self.head;
        let pasted = self.run(|ed, cell| match cell {
            Some(at) => ed.paste_in_cell(at, h, &c),
            None => ed.paste(h, &c),
        });
        if pasted {
            let n = c.paras.len();
            let last: usize = c
                .paras
                .last()
                .map_or(0, |p| p.runs.iter().map(|r| r.text.chars().count()).sum());
            self.put(Pos {
                block: h.block + n.saturating_sub(1),
                offset: if n == 1 { h.offset + last } else { last },
            });
        }
    }

    /// ⌘V: 添え書きに Sheets の表があれば見た目ごと貼る。`plain_only`・表の中・読めない添え書きは文字として。
    pub fn paste_item(&mut self, text: Option<&str>, meta: Option<&str>, plain_only: bool) {
        let table = meta
            .filter(|_| !plain_only && self.cell.is_none())
            .and_then(ClipTable::decode);
        let Some(t) = table else {
            return self.paste(text, plain_only);
        };
        self.forget_typing();
        if !self.allowed() || !self.delete_selection() {
            return;
        }
        let mut at = 0;
        if self.edit_body(|e, _, to| {
            at = table_ui::insert_copied(e, to.block + 1, &t)?;
            Ok(())
        }) {
            self.put(Pos {
                block: at + 1,
                offset: 0,
            });
        }
    }

    /// クリップボードの画像を入れる（選択があれば置き換える）。入れられなければ理由を知らせる。
    pub fn paste_image(&mut self, data: Vec<u8>) {
        self.forget_typing();
        if !self.allowed() || self.refuse_in_cell() {
            return;
        }
        let img = match ppew_core::image::check_image(data) {
            Ok(img) => img,
            Err(why) => {
                self.notice = Some(why.to_string());
                return;
            }
        };
        if !crate::image_ui::complete(img.ext, &img.data) {
            self.notice = Some(crate::image_ui::MSG_CUT_OFF.to_string());
            return;
        }
        if !self.delete_selection() {
            return;
        }
        let (cx, cy) = crate::image_ui::fit_emu(img.pixels.0, img.pixels.1);
        let at = self.head;
        let list = vec![(img.ext.to_string(), img.data.to_vec(), cx, cy)];
        self.edit_body(|e, _, _| e.insert_images(at, list));
    }

    /// タブ区切りの表の形の文字なら、今の段落の後ろに表として足して `true`。
    fn paste_table(&mut self, text: &str) -> bool {
        let Some(grid) = table_ui::tab_grid(text) else {
            return false;
        };
        let (rows, cols) = (grid.len(), grid[0].len());
        let mut at = 0;
        let made = self.edit_body(|e, _, to| {
            at = table_ui::insert_filled(e, to.block + 1, rows, cols, &grid)?;
            Ok(())
        });
        if made {
            self.put(Pos {
                block: at + 1,
                offset: 0,
            });
        } else {
            // 大きすぎる表などは、文字のまま入れる。
            self.clear_notice();
        }
        made
    }

    /// Sheets の数字をキャレット（選択があれば置き換え）に入れてつなぐ（UX-03）。
    pub fn paste_linked(&mut self, linked: &mut LinkedNumbers, copied: &Copied, file: &str) {
        self.clear_notice();
        self.forget_typing();
        self.marked = None;
        if !self.allowed() || !self.delete_selection() {
            return;
        }
        let h = self.head;
        if self.run(|ed, cell| linked.paste(ed, cell, h, copied, file)) {
            self.put(Pos {
                offset: h.offset + copied.value.trim().chars().count(),
                ..h
            });
        }
    }

    /// 本文の文字（段落ごとに改行）。テスト用。
    #[cfg(test)]
    pub fn text(&self) -> String {
        self.editor
            .document()
            .body
            .iter()
            .filter_map(|b| match b {
                Block::Paragraph(p) => {
                    Some(p.runs.iter().map(|r| r.text.as_str()).collect::<String>())
                }
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank() -> TextInput {
        TextInput::new_blank()
    }

    #[test]
    fn type_move_delete() {
        let mut t = blank();
        t.insert("あいう");
        assert_eq!(t.head().offset, 3);
        t.key(Key::Left, false);
        t.key(Key::Backspace, false);
        assert_eq!(t.text(), "あう");
        assert_eq!(t.head().offset, 1);
        t.key(Key::Delete, false);
        assert_eq!(t.text(), "あ");
        t.key(Key::Home, false);
        t.key(Key::End, true);
        assert!(t.has_selection());
        t.insert("x");
        assert_eq!(t.text(), "x");
    }

    #[test]
    fn typing_is_undone_in_one_step_until_a_pause_a_move_or_another_edit() {
        let mut t = blank();
        let typed = |t: &mut TextInput, s: &str| s.chars().for_each(|c| t.commit(&c.to_string()));
        typed(&mut t, "abc");
        // 間が空いたら別の1歩。
        if let Some(g) = t.typing.as_mut() {
            g.at -= TYPING_GAP;
        }
        typed(&mut t, "de");
        t.key(Key::Left, false);
        t.key(Key::Right, false);
        typed(&mut t, "f");
        // 変換の確定は1つの単位。変換の途中の姿は残らない。
        for s in ["か", "かん", "かんじ"] {
            t.set_marked(s);
        }
        t.commit("漢字");
        typed(&mut t, "gh");
        t.set_align(Align::Center);
        typed(&mut t, "i");
        for want in [
            "abcdef漢字gh",
            "abcdef漢字gh",
            "abcdef漢字",
            "abcdef",
            "abcde",
            "abc",
            "",
        ] {
            t.undo();
            assert_eq!(t.text(), want);
        }
        assert!(!t.editor().can_undo());
        t.redo();
        assert_eq!(t.text(), "abc");
        // 段落の途中なら、キャレットは打つ前・打った後の所へ戻る。
        t.key(Key::Left, false);
        typed(&mut t, "bb");
        t.undo();
        assert_eq!((t.text().as_str(), t.head().offset), ("abc", 2));
        t.redo();
        assert_eq!((t.text().as_str(), t.head().offset), ("abbbc", 4));
        t.undo();
        t.key(Key::End, false);
        // 戻した後に打った文字は、戻した分につながない。
        typed(&mut t, "x");
        t.undo();
        assert_eq!(t.text(), "abc");
    }

    #[test]
    fn undo_and_redo_move_the_caret_to_the_change() {
        let mut t = blank();
        t.commit("one\ntwo\nthree");
        let at = |block, offset| Pos { block, offset };
        t.select(at(0, 3), at(0, 3));
        t.commit("!");
        t.select(at(2, 5), at(2, 5));
        t.undo();
        assert_eq!(t.head(), at(0, 3));
        t.select(at(2, 5), at(2, 5));
        t.redo();
        assert_eq!(t.head(), at(0, 4));
    }

    #[test]
    fn replacing_elsewhere_drops_a_selection_whose_text_moved() {
        let mut t = blank();
        t.commit("abcabc");
        let at = |offset| Pos { block: 0, offset };
        t.select(at(3), at(6));
        assert!(t.edit_document(|e| { e.replace_all("abc", "z", &Default::default()).map(drop) }));
        assert!(!t.has_selection());
    }

    #[test]
    fn a_clipboard_image_is_inserted_or_explained() {
        let mut t = blank();
        t.paste_image(b"not an image".to_vec());
        assert!(t.notice.is_some());
        // 縦長（10x20）の PNG のヘッダ。
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend([0, 0, 0, 10, 0, 0, 0, 20, 8, 2, 0, 0, 0]);
        png.extend(b"\0\0\0\0\0\0\0\0IEND\0\0\0\0");
        t.clear_notice();
        t.paste_image(png);
        let sizes: Vec<_> = t
            .editor()
            .document()
            .body
            .iter()
            .filter_map(|b| match b {
                Block::Paragraph(p) => Some(p),
                _ => None,
            })
            .flat_map(|p| p.runs.iter().filter_map(|r| r.new_image.as_ref()))
            .map(|i| i.cx < i.cy)
            .collect();
        assert_eq!(sizes, [true]);
    }

    #[test]
    fn a_copy_pastes_with_its_format_into_another_document() {
        let (mut a, mut b) = (blank(), blank());
        a.toggle(true);
        a.commit("bold");
        a.key(Key::Home, true);
        let text = a.copy().expect("copy");
        b.paste(Some(&text), false);
        let Block::Paragraph(p) = &b.blocks()[0] else {
            panic!()
        };
        assert!(p.runs.iter().all(|r| r.bold) && b.text() == "bold");
    }

    #[test]
    fn enter_carries_the_format_to_the_next_paragraph() {
        let mut t = blank();
        t.toggle(true);
        t.set_run_style(&Choice::Size(Some(40)));
        t.commit("a");
        t.key(Key::Enter, false);
        t.key(Key::Enter, false);
        t.commit("b");
        let Block::Paragraph(p) = &t.blocks()[2] else {
            panic!()
        };
        assert_eq!((p.runs[0].bold, p.runs[0].size), (true, Some(40)));
    }

    #[test]
    fn typing_over_a_selection_keeps_its_format() {
        let mut t = blank();
        t.commit("a");
        t.toggle(true);
        t.commit("bc");
        let at = |offset| Pos { block: 0, offset };
        for compose in [false, true] {
            t.select(at(1), at(3));
            if compose {
                t.set_marked("か");
            }
            t.commit("de");
            let Block::Paragraph(p) = &t.blocks()[0] else {
                panic!()
            };
            let bold: String = p.runs.iter().filter(|r| r.bold).map(|r| &*r.text).collect();
            assert_eq!(bold, "de");
        }
    }

    #[test]
    fn format_chosen_without_a_selection_applies_to_the_next_typing() {
        let mut t = blank();
        let runs = |t: &TextInput| match &t.editor().document().body[0] {
            Block::Paragraph(p) => p.runs.clone(),
            _ => vec![].into(),
        };
        t.commit("a");
        t.toggle(true);
        t.toggle_effect(Effect::Underline);
        t.set_run_style(&Choice::Size(Some(40)));
        assert!(t.next_run().bold && toolbar_state::compute(&t).bold);
        t.commit("b");
        t.commit("c");
        // 切ってから変換で打つ。
        t.toggle(true);
        t.set_marked("ど");
        t.set_marked("どう");
        t.commit("動");
        let r = runs(&t);
        let look: Vec<_> = r
            .iter()
            .map(|r| (r.text.as_str(), r.bold, r.underline, r.size))
            .collect();
        assert_eq!(
            look,
            [
                ("a", false, false, None),
                ("bc", true, true, Some(40)),
                ("動", false, true, Some(40))
            ]
        );
        // キャレットを動かしたら忘れる。2回押せば元のまま。
        t.toggle(true);
        t.key(Key::Left, false);
        t.key(Key::Right, false);
        assert!(!t.next_run().bold);
        t.toggle(true);
        t.toggle(true);
        assert!(t.pending.is_none());
        t.undo();
        t.undo();
        assert_eq!(t.text(), "a");
    }

    #[test]
    fn enter_at_the_end_of_a_heading_starts_a_normal_paragraph() {
        let mut doc = Document::new_blank();
        let h = |t: &str| {
            Block::Paragraph(Paragraph {
                style_id: Some("Heading1".into()),
                runs: vec![Run {
                    text: t.into(),
                    ..Default::default()
                }]
                .into(),
                ..Default::default()
            })
        };
        doc.body = vec![h("見出し")];
        let mut t = TextInput::new(doc, false);
        let style = |t: &TextInput, b: usize| match &t.editor().document().body[b] {
            Block::Paragraph(p) => p.style_id.clone(),
            _ => None,
        };
        // 途中で分けたときは両方とも見出し。
        t.key(Key::Right, false);
        t.key(Key::Enter, false);
        assert_eq!(
            (t.text().as_str(), style(&t, 1)),
            ("見\n出し", Some("Heading1".into()))
        );
        t.key(Key::End, false);
        t.key(Key::Enter, false);
        t.commit("本文");
        assert_eq!((t.text().as_str(), style(&t, 2)), ("見\n出し\n本文", None));
        t.undo();
        t.undo();
        assert_eq!(t.text(), "見\n出し");
        // 変更の記録中も同じ。
        t.key(Key::End, false);
        t.set_tracking(Some("B"));
        t.key(Key::Enter, false);
        t.commit("本文");
        assert_eq!((t.text().as_str(), style(&t, 2)), ("見\n出し\n本文", None));
        assert!(t.notice.is_none());
    }

    #[test]
    fn undo_puts_the_caret_back_where_the_break_was() {
        let mut t = blank();
        t.insert("あいうえ\n次");
        t.click(
            Pos {
                block: 0,
                offset: 2,
            },
            false,
        );
        let at = |t: &TextInput| (t.head().block, t.head().offset);
        t.key(Key::Enter, false);
        assert_eq!((t.text().as_str(), at(&t)), ("あい\nうえ\n次", (1, 0)));
        t.undo();
        assert_eq!((t.text().as_str(), at(&t)), ("あいうえ\n次", (0, 2)));
        t.redo();
        assert_eq!(at(&t), (1, 0));
        // 段落をつないだのを戻す。
        t.key(Key::Backspace, false);
        assert_eq!(at(&t), (0, 2));
        t.undo();
        assert_eq!(at(&t), (1, 0));
        // 離れた所の変更を戻すと、キャレットはその変わった所へ行く。
        t.click(
            Pos {
                block: 2,
                offset: 1,
            },
            false,
        );
        t.key(Key::Enter, false);
        t.click(
            Pos {
                block: 0,
                offset: 2,
            },
            false,
        );
        t.undo();
        assert_eq!((t.text().as_str(), at(&t)), ("あい\nうえ\n次", (2, 1)));
    }

    #[test]
    fn enter_and_join_paragraphs() {
        let mut t = blank();
        t.insert("ab");
        t.key(Key::Left, false);
        t.key(Key::Enter, false);
        assert_eq!(t.text(), "a\nb");
        assert_eq!(
            t.head(),
            Pos {
                block: 1,
                offset: 0
            }
        );
        t.key(Key::Backspace, false);
        assert_eq!(t.text(), "ab");
        assert_eq!(
            t.head(),
            Pos {
                block: 0,
                offset: 1
            }
        );
        t.key(Key::Enter, false);
        t.key(Key::Left, false);
        t.key(Key::Delete, false);
        assert_eq!(t.text(), "ab");
    }

    #[test]
    fn tracking_records_typing_with_author_and_stops() {
        let mut t = blank();
        t.set_tracking(Some("B"));
        assert!(t.is_tracking());
        t.insert("ab");
        let l = ppew_wml::revisions::list(t.editor().document());
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].mark.author, "B");
        assert!(!l[0].mark.date.is_empty());
        t.set_tracking(None);
        t.insert("c");
        assert_eq!(ppew_wml::revisions::list(t.editor().document()).len(), 1);
    }

    #[test]
    fn select_all_and_undo() {
        let mut t = blank();
        t.insert("a\nbc");
        assert_eq!(t.text(), "a\nbc");
        t.key(Key::SelectAll, false);
        assert_eq!(
            t.selection(),
            (
                Pos {
                    block: 0,
                    offset: 0
                },
                Pos {
                    block: 1,
                    offset: 2
                }
            )
        );
        t.key(Key::Backspace, false);
        assert_eq!(t.text(), "");
        t.undo();
        assert_eq!(t.text(), "a\nbc");
        t.redo();
        assert_eq!(t.text(), "");
    }

    #[test]
    fn up_down_left_right_edges() {
        let mut t = blank();
        t.insert("abc\nd");
        t.key(Key::Up, false);
        assert_eq!(
            t.head(),
            Pos {
                block: 0,
                offset: 1
            }
        );
        t.key(Key::Down, false);
        assert_eq!(
            t.head(),
            Pos {
                block: 1,
                offset: 1
            }
        );
        t.key(Key::Left, false);
        t.key(Key::Left, false);
        assert_eq!(
            t.head(),
            Pos {
                block: 0,
                offset: 3
            }
        );
        t.key(Key::Right, false);
        assert_eq!(
            t.head(),
            Pos {
                block: 1,
                offset: 0
            }
        );
        t.key(Key::Left, true);
        assert!(t.has_selection());
        t.key(Key::Right, false);
        assert!(!t.has_selection());
    }

    #[test]
    fn ime_marked_then_commit() {
        let mut t = blank();
        t.set_marked("か");
        t.set_marked("かん");
        assert_eq!(t.text(), "かん");
        assert!(t.is_composing());
        t.key(Key::Backspace, false); // 変換中はキーで消さない
        assert_eq!(t.text(), "かん");
        t.commit("漢");
        assert_eq!(t.text(), "漢");
        assert!(!t.is_composing());
        assert_eq!(t.head().offset, 1);
    }

    #[test]
    fn utf16_for_ime() {
        let mut t = blank();
        t.insert("a😀");
        assert_eq!(t.caret_utf16(), 3);
        assert_eq!(t.text_utf16(1..3), "😀");
        assert_eq!(t.text_utf16(1..99), "😀");
        t.set_marked("い");
        assert_eq!(t.marked_utf16(), Some(3..4));
        t.unmark();
        assert!(!t.is_composing());
    }

    #[test]
    fn vertical_is_not_editable() {
        let mut t = TextInput::new(Document::new_blank(), true);
        assert_eq!(t.notice.as_deref(), Some(VERTICAL_NOTICE));
        t.insert("a");
        t.key(Key::Enter, false);
        t.paste(Some("x"), false);
        assert_eq!(t.text(), "");
        assert!(!t.editor().is_modified());
    }

    #[test]
    fn bold_italic_and_para_format() {
        let mut t = blank();
        t.insert("abc");
        t.toggle(true); // 選択なしは何もしない
        t.key(Key::Home, false);
        t.key(Key::End, true);
        assert!(!t.is_bold());
        t.toggle(true);
        assert!(t.is_bold() && !t.is_italic());
        t.toggle(true);
        assert!(!t.is_bold());
        t.toggle(false);
        assert!(t.is_italic());
        t.set_para(Para::After(120));
        t.set_para(Para::IndentBy(-50));
        t.set_para(Para::IndentBy(420));
        t.set_para(Para::Line(360));
        t.set_para(Para::PageBreakBefore(true));
        let Some(Block::Paragraph(p)) = t.editor().document().body.first() else {
            panic!("段落");
        };
        assert_eq!(p.props.after, Some(120));
        assert_eq!(p.props.left, Some(420));
        assert_eq!(p.props.line.map(|l| l.0), Some(360));
        assert_eq!(p.props.page_break_before, Some(true));
    }

    #[test]
    fn effects_toggle_and_align() {
        let mut t = blank();
        t.insert("ab\ncd");
        t.toggle_effect(Effect::Underline); // 選択なしは何もしない
        t.key(Key::SelectAll, false);
        for (_, e) in EFFECT_ITEMS {
            t.toggle_effect(e);
            assert!(t.has_effect(e), "{e:?}");
        }
        // 上付きと下付きはどちらか片方。
        assert!(!t.has_effect(Effect::Superscript));
        t.toggle_effect(Effect::Underline);
        assert!(!t.has_effect(Effect::Underline) && t.has_effect(Effect::Strike));
        assert_eq!(t.align(), Some(Align::Left));
        t.set_align(Align::Center);
        assert_eq!(t.align(), Some(Align::Center));
        t.undo();
        assert_eq!(t.align(), Some(Align::Left));
    }

    #[test]
    fn pasting_cells_from_a_sheet_makes_a_table() {
        let mut t = blank();
        t.paste(Some("品名\t数\nりんご\t3\n"), false);
        let doc = t.editor().document();
        assert!(
            matches!(doc.body.get(1), Some(ppew_wml::model::Block::Table(x)) if x.rows.len() == 2)
        );
        let has = |t: &TextInput| format!("{:?}", t.editor().document().body).contains("りんご");
        assert!(has(&t));
        // 1回で戻る。
        t.undo();
        assert!(!has(&t));
        // 1行だけ・数が合わないときは文字のまま。
        t.paste(Some("a\tb"), false);
        assert_eq!(t.text(), "a\tb");
    }

    #[test]
    fn clipboard_copy_cut_paste() {
        let mut t = blank();
        t.insert("abc");
        t.key(Key::Home, false);
        t.key(Key::Right, true);
        t.toggle(true);
        assert_eq!(t.copy().as_deref(), Some("a"));
        t.key(Key::End, false);
        let s = t.copy(); // 選択なし
        assert_eq!(s, None);
        t.paste(Some("a"), false); // 自分のコピー: 書式つき
        assert_eq!(t.text(), "abca");
        t.key(Key::Left, true);
        assert!(t.is_bold());
        t.key(Key::Left, false); // 太字の a の前（直前は c）
        t.paste(Some("a"), true); // 文字だけ: 書式は直前の文字と同じ
        t.key(Key::Left, true);
        assert!(!t.is_bold());
        assert_eq!(t.text(), "abcaa");
        t.key(Key::Home, false);
        t.key(Key::Right, true);
        assert_eq!(t.cut().as_deref(), Some("a"));
        assert_eq!(t.text(), "bcaa");
        t.paste(Some("x\r\ny\u{c}"), false); // 他のアプリ: 改行は段落、制御文字は落とす
        assert_eq!(t.text(), "x\nybcaa");
        assert_eq!(
            t.head(),
            Pos {
                block: 1,
                offset: 1
            }
        );
        t.paste(None, false);
        assert_eq!(t.text(), "x\nybcaa");
    }

    #[test]
    fn new_document_is_blank_a4_and_unmodified() {
        let t = TextInput::new_blank();
        assert_eq!(t.text(), "");
        assert!(!t.editor().is_modified());
        let d = t.editor().document();
        assert_eq!(
            d.sections.first().and_then(|s| s.page_size),
            Some((11906, 16838))
        );
        assert!(t.notice.is_none());
    }

    #[test]
    fn words_split_at_spaces_and_at_japanese_script_changes() {
        let mut t = TextInput::new_blank();
        t.insert("ab cd日本のテスト");
        let at = |offset| Pos { block: 0, offset };
        for (from, want) in [
            (1, (0, 2)),
            (4, (3, 5)),
            (6, (5, 7)),
            (7, (7, 8)),
            (9, (8, 11)),
        ] {
            t.click(at(from), false);
            t.select_word();
            assert_eq!(t.selection(), (at(want.0), at(want.1)), "{from}");
        }
        t.click(at(11), false);
        t.move_word(false, false);
        assert_eq!(t.head(), at(8));
        t.select_paragraph();
        assert_eq!(t.selection(), (at(0), at(11)));
    }

    #[test]
    fn a_selection_over_a_table_copies_as_text_deletes_and_undoes_but_does_not_cut() {
        let mut t = TextInput::new_blank();
        t.insert("ab\ncd");
        t.click(
            Pos {
                block: 0,
                offset: 2,
            },
            false,
        );
        assert!(t.edit_body(|e, from, _| e.insert_table(from.block + 1, 1, 2)));
        let n = t.editor().document().body.len();
        t.key(Key::SelectAll, false);
        assert_eq!(t.cut(), None);
        assert_eq!(t.editor().document().body.len(), n);
        assert_eq!(t.copy().as_deref(), Some("ab\n\t\ncd"));
        t.key(Key::Delete, false);
        assert_eq!(t.text(), "");
        assert_eq!(t.editor().document().body.len(), 1);
        t.undo();
        assert_eq!(t.editor().document().body.len(), n);
    }

    #[test]
    fn enter_backspace_and_tab_move_list_items_between_levels() {
        let mut t = TextInput::new_blank();
        t.insert("one");
        assert!(t.edit_selection(|e, a, b| e.start_list(a, b, false)));
        let level = |t: &TextInput| {
            let doc = t.editor().document();
            match &doc.body[t.head().block] {
                Block::Paragraph(p) => doc.numbering_of(p).filter(|r| r.num_id != 0),
                _ => None,
            }
            .map(|r| r.level)
        };
        t.key(Key::Enter, false);
        assert_eq!(level(&t), Some(0));
        assert!(t.tab_list(false));
        assert_eq!(level(&t), Some(1));
        t.key(Key::Enter, false);
        assert_eq!((level(&t), t.blocks().len()), (Some(0), 2));
        t.key(Key::Enter, false);
        assert_eq!((level(&t), t.blocks().len()), (None, 2));
        assert!(!t.tab_list(false));
        t.undo();
        t.key(Key::Backspace, false);
        assert_eq!((level(&t), t.blocks().len()), (None, 2));
    }

    #[test]
    fn pasting_paragraphs_into_an_empty_one_keeps_the_first_style() {
        let mut t = TextInput::new_blank();
        t.insert("head\nbody");
        t.click(
            Pos {
                block: 0,
                offset: 0,
            },
            false,
        );
        assert!(t.edit_selection(|e, a, b| e.start_list(a, b, false)));
        t.key(Key::SelectAll, false);
        let text = t.copy().expect("copy");
        t.move_doc(true, false);
        t.key(Key::Enter, false);
        t.paste(Some(&text), false);
        let listed =
            |b: usize| matches!(&t.blocks()[b], Block::Paragraph(p) if p.numbering.is_some());
        assert!(listed(2) && !listed(3));
    }

    #[test]
    fn a_protected_document_refuses_edits_until_unprotected() {
        let mut doc = Document::new_blank();
        doc.protection = Some(Protection {
            kind: ProtectionKind::ReadOnly,
            password: false,
        });
        let mut t = TextInput::new(doc, false);
        t.insert("a");
        assert_eq!(t.notice.as_deref(), Some(PROTECTED));
        assert_eq!(t.rev, 0);
        t.unprotect();
        t.insert("a");
        assert_eq!(t.rev, 1);
    }

    #[test]
    fn a_tracked_only_protection_records_without_touching_the_setting() {
        let mut doc = Document::new_blank();
        doc.protection = Some(Protection {
            kind: ProtectionKind::Tracked,
            password: true,
        });
        let mut t = TextInput::new(doc, false);
        assert!(t.is_tracking() && !t.editor().document().track_revisions);
        t.set_tracking(None);
        assert!(t.is_tracking());
        t.unprotect();
        assert!(t.protection().is_some());
    }

    #[test]
    fn the_caret_never_stops_inside_a_character() {
        // 異体字（葛 + U+E0100）と肌色つきの絵文字。
        let mut t = TextInput::new_blank();
        t.insert("葛\u{e0100}👍\u{1f3fd}");
        t.key(Key::Left, false);
        assert_eq!(t.head().offset, 2);
        t.click(
            Pos {
                block: 0,
                offset: 1,
            },
            false,
        );
        assert_eq!(t.head().offset, 0);
        t.key(Key::Right, false);
        t.key(Key::Delete, false);
        assert_eq!(t.blocks().len(), 1);
        assert_eq!(t.len(0), 2);
        t.key(Key::Backspace, false);
        assert_eq!(t.len(0), 0);
    }
}

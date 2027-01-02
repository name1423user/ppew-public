//! 右パネルのページ設定・セクション・ヘッダーフッターの画面の決まり（WR-M3-7b、SPEC:101・119）。GPUI なし。
//! 操作そのものは `ppew_wml` の `sections_edit`（`Editor`）を呼ぶだけ。
//! shortcut: 本文の位置とセクションを結ぶ欄が文書モデルに無い（WR-M3-7a）ので、編集するセクションは
//! 右パネルの番号で選ぶ。ヘッダーフッターの文字の入力欄は既定の種類だけ（先頭別・奇偶別はページ番号の挿入だけ）。

use ppew_ui::line_input::LineInput;
use ppew_wml::edit::{EditError, Editor, Pos};
use ppew_wml::header_text::header_footer_line;
use ppew_wml::model::ProtectionKind;
use ppew_wml::model::{
    Block, Document, HeaderFooterKind, HeaderFooterScope, PageField, SectionBreak,
};
use ppew_wml::new_document::A4_TWIP;
use ppew_wml::sections_edit::shown_part;

use crate::text_input::TextInput;

/// 用紙（縦のときの幅・高さ、twip）。
pub const PAPERS: [(&str, (u32, u32)); 4] = [
    ("A4", A4_TWIP),
    ("A3", (16838, 23811)),
    ("B5", (10318, 14570)),
    ("Letter", (12240, 15840)),
];

/// 余白（上・右・下・左、twip）。
pub const MARGINS: [(&str, [u32; 4]); 3] = [
    ("標準", [1985, 1701, 1701, 1701]),
    ("狭い", [720, 720, 720, 720]),
    ("広い", [2268, 2268, 2268, 2268]),
];

pub const BREAKS: [(&str, SectionBreak); 5] = [
    ("次のページから", SectionBreak::NextPage),
    ("同じページに続ける", SectionBreak::Continuous),
    ("次の偶数ページから", SectionBreak::EvenPage),
    ("次の奇数ページから", SectionBreak::OddPage),
    ("次の段から", SectionBreak::NextColumn),
];

pub const MAX_PANEL_COLUMNS: u32 = 3;
/// 段の間隔（twip。約 1.25 cm）。
pub const COLUMN_SPACE: u32 = 708;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageCmd {
    /// `PAPERS` の番号（いまの向きのまま）。
    Paper(usize),
    /// `MARGINS` の番号。
    Margins(usize),
    ToggleLandscape,
    Columns(u32),
    /// `BREAKS` の番号。
    Break(usize),
    ToggleTitlePage,
    /// 見開きの余白（文書全体）。
    ToggleMirror,
}

/// 右パネルとコマンド検索に並べる操作（名前・操作）。
pub const ITEMS: [(&str, PageCmd); 18] = [
    ("用紙 A4", PageCmd::Paper(0)),
    ("用紙 A3", PageCmd::Paper(1)),
    ("用紙 B5", PageCmd::Paper(2)),
    ("用紙 Letter", PageCmd::Paper(3)),
    ("余白 標準", PageCmd::Margins(0)),
    ("余白 狭い", PageCmd::Margins(1)),
    ("余白 広い", PageCmd::Margins(2)),
    ("用紙の向きを切り替え", PageCmd::ToggleLandscape),
    ("段組み 1段", PageCmd::Columns(1)),
    ("段組み 2段", PageCmd::Columns(2)),
    ("段組み 3段", PageCmd::Columns(3)),
    ("区切り 次のページから", PageCmd::Break(0)),
    ("区切り 同じページに続ける", PageCmd::Break(1)),
    ("区切り 次の偶数ページから", PageCmd::Break(2)),
    ("区切り 次の奇数ページから", PageCmd::Break(3)),
    ("区切り 次の段から", PageCmd::Break(4)),
    (
        "先頭ページだけ別のヘッダーフッター",
        PageCmd::ToggleTitlePage,
    ),
    ("余白を見開きで左右対称にする", PageCmd::ToggleMirror),
];

/// ページ番号・総ページ数を入れる先。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldTarget {
    Body,
    Header,
    Footer,
    /// 先頭ページ用。
    FirstHeader,
    FirstFooter,
    /// 偶数ページ用（文書が奇偶別の設定のときだけ）。
    EvenHeader,
    EvenFooter,
}

/// コマンド検索と右パネルに並べる挿入（名前・先・種類）。
pub const FIELD_ITEMS: [(&str, FieldTarget, PageField); 10] = [
    ("ページ番号を挿入", FieldTarget::Body, PageField::Page),
    ("総ページ数を挿入", FieldTarget::Body, PageField::NumPages),
    (
        "ヘッダーにページ番号を挿入",
        FieldTarget::Header,
        PageField::Page,
    ),
    (
        "ヘッダーに総ページ数を挿入",
        FieldTarget::Header,
        PageField::NumPages,
    ),
    (
        "フッターにページ番号を挿入",
        FieldTarget::Footer,
        PageField::Page,
    ),
    (
        "フッターに総ページ数を挿入",
        FieldTarget::Footer,
        PageField::NumPages,
    ),
    (
        "先頭ページのヘッダーにページ番号を挿入",
        FieldTarget::FirstHeader,
        PageField::Page,
    ),
    (
        "先頭ページのフッターにページ番号を挿入",
        FieldTarget::FirstFooter,
        PageField::Page,
    ),
    (
        "偶数ページのヘッダーにページ番号を挿入",
        FieldTarget::EvenHeader,
        PageField::Page,
    ),
    (
        "偶数ページのフッターにページ番号を挿入",
        FieldTarget::EvenFooter,
        PageField::Page,
    ),
];

/// 本文なら `caret` の位置へ、ヘッダー・フッターなら `section` の最初の段落の末尾へ入れる。
pub fn insert_field(
    ed: &mut Editor,
    section: usize,
    caret: Pos,
    target: FieldTarget,
    field: PageField,
) -> Result<(), EditError> {
    use HeaderFooterScope::{Default, Even, First};
    let (header, scope) = match target {
        FieldTarget::Body => return ed.insert_field(caret, field),
        FieldTarget::Header => (true, Default),
        FieldTarget::Footer => (false, Default),
        FieldTarget::FirstHeader => (true, First),
        FieldTarget::FirstFooter => (false, First),
        FieldTarget::EvenHeader => (true, Even),
        FieldTarget::EvenFooter => (false, Even),
    };
    // 奇偶別でない文書の偶数ページ用は、入れても出ないので断る（切り替えは未対応）。
    if scope == Even && !ed.document().even_odd_headers {
        return Err(EditError::NoEvenOdd);
    }
    let end = hf_blocks(ed.document(), section, header, &scope)
        .iter()
        .find_map(|b| match b {
            Block::Paragraph(p) => Some(p.runs.iter().map(|r| r.text.chars().count()).sum()),
            _ => None,
        })
        .unwrap_or(0);
    ed.insert_header_footer_field(section, hf_kind(header), scope, end, field)
}

/// 画面に出すいまの設定。
#[derive(Debug, Clone, PartialEq)]
pub struct PageInfo {
    pub paper: Option<usize>,
    pub margins: Option<usize>,
    pub landscape: bool,
    pub columns: u32,
    pub break_kind: Option<usize>,
    pub title_pg: bool,
    pub mirror: bool,
}

/// `section` の設定（番号が範囲外なら `None`）。
pub fn info(doc: &Document, section: usize) -> Option<PageInfo> {
    let s = doc.sections.get(section)?;
    let (w, h) = s.page_size.unwrap_or(A4_TWIP);
    let upright = if w > h { (h, w) } else { (w, h) };
    Some(PageInfo {
        paper: PAPERS.iter().position(|p| p.1 == upright),
        margins: s
            .margins
            .and_then(|m| MARGINS.iter().position(|x| x.1 == m)),
        landscape: s.landscape,
        columns: s.columns.max(1),
        break_kind: BREAKS.iter().position(|b| b.1 == s.break_kind),
        title_pg: s.title_pg,
        mirror: doc.mirror_margins,
    })
}

/// そのボタンが、いまの設定と同じか（押された色を付ける）。
pub fn is_on(i: &PageInfo, c: PageCmd) -> bool {
    match c {
        PageCmd::Paper(n) => i.paper == Some(n),
        PageCmd::Margins(n) => i.margins == Some(n),
        PageCmd::ToggleLandscape => i.landscape,
        PageCmd::Columns(n) => i.columns == n,
        PageCmd::Break(n) => i.break_kind == Some(n),
        PageCmd::ToggleTitlePage => i.title_pg,
        PageCmd::ToggleMirror => i.mirror,
    }
}

/// 画面に出す節の番号を範囲に収める。
pub fn clamp_section(doc: &Document, section: usize) -> usize {
    section.min(doc.sections.len().saturating_sub(1))
}

/// 本文の `block` があるセクション。区切りの段落（`sectPr` を持つ段落）までが1つ。
pub fn section_at(doc: &Document, block: usize) -> usize {
    let last = doc.sections.len().saturating_sub(1);
    doc.block_sections().get(block).copied().unwrap_or(last)
}

pub fn apply(ed: &mut Editor, section: usize, cmd: PageCmd) -> Result<(), EditError> {
    if cmd == PageCmd::ToggleMirror {
        return ed.set_mirror_margins(!ed.document().mirror_margins);
    }
    let s = ed
        .document()
        .sections
        .get(section)
        .ok_or(EditError::OutOfRange)?;
    let (w, h) = s.page_size.unwrap_or(A4_TWIP);
    let (w, h) = if w > h { (h, w) } else { (w, h) };
    let margins = s.margins.unwrap_or(MARGINS[0].1);
    let landscape = s.landscape;
    let size = |(w, h): (u32, u32), l: bool| if l { (h, w) } else { (w, h) };
    match cmd {
        PageCmd::Paper(i) => {
            let p = PAPERS.get(i).ok_or(EditError::OutOfRange)?.1;
            ed.set_page_setup(section, size(p, landscape), margins, landscape)
        }
        PageCmd::Margins(i) => {
            let m = MARGINS.get(i).ok_or(EditError::OutOfRange)?.1;
            ed.set_page_setup(section, size((w, h), landscape), m, landscape)
        }
        PageCmd::ToggleLandscape => {
            ed.set_page_setup(section, size((w, h), !landscape), margins, !landscape)
        }
        PageCmd::Columns(n) if (1..=MAX_PANEL_COLUMNS).contains(&n) => {
            ed.set_columns(section, n, COLUMN_SPACE)
        }
        PageCmd::Columns(_) => Err(EditError::OutOfRange),
        PageCmd::Break(i) => {
            let k = BREAKS.get(i).ok_or(EditError::OutOfRange)?.1.clone();
            ed.set_section_break(section, k)
        }
        PageCmd::ToggleTitlePage => ed.set_title_page(section, !s.title_pg),
        PageCmd::ToggleMirror => Ok(()), // 上で済み
    }
}

/// 入力欄つきの編集の対象。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKind {
    Header(usize),
    Footer(usize),
    /// 選んだ範囲へのコメント（範囲の始まりと終わり）。
    NewComment(ppew_wml::edit::Pos, ppew_wml::edit::Pos),
    /// コメント（id）への返信。
    Reply(i32),
    /// その位置の脚注（true は文末脚注）。
    Note(ppew_wml::edit::Pos, bool),
    /// ある脚注（id・文末脚注か）の文字を直す。
    NoteText(i32, bool),
    /// 変更履歴の作成者名（文書は変えない。決定は画面側で受ける）。
    Author,
    /// いまの段落から作る新しいスタイルの名前。
    NewStyle,
    /// 数値の欄（決定は画面側で受ける、`value_ui`）。
    Value(crate::value_ui::Field),
    /// 入力欄（`Document::form_fields` の番号）の文章。
    Field(usize),
}

/// 1行の欄で文字を入れて決める編集（ヘッダー・フッター・脚注・コメント）。
#[derive(Clone, Debug, PartialEq)]
pub struct Prompt {
    pub kind: PromptKind,
    /// 開いたときの文字（数値の欄は、変えていなければ何もしない）。
    pub initial: String,
    pub input: LineInput,
    /// 決定が断られた理由（帯の中に出す）。
    pub why: Option<String>,
}

fn hf_kind(h: bool) -> HeaderFooterKind {
    if h {
        HeaderFooterKind::Header
    } else {
        HeaderFooterKind::Footer
    }
}

/// ヘッダー（フッター）の中身（無ければ空）。
fn hf_blocks<'a>(
    doc: &'a Document,
    section: usize,
    header: bool,
    scope: &HeaderFooterScope,
) -> &'a [Block] {
    let kind = hf_kind(header);
    let part = shown_part(&doc.sections, section, &kind, scope);
    doc.headers_footers
        .iter()
        .find(|h| Some(h.source.part.as_str()) == part)
        .map_or(&[], |h| &h.blocks)
}

/// いまのヘッダー（フッター）の文字（無ければ空）。ページ番号は `{ページ}` のような語になる。
pub fn hf_text(doc: &Document, section: usize, header: bool) -> String {
    header_footer_line(doc, section, &hf_kind(header), &HeaderFooterScope::Default)
}

fn one_line(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

impl Prompt {
    /// いまの文字を入れた欄を開く。
    pub fn open(doc: &Document, kind: PromptKind) -> Self {
        let text = match kind {
            PromptKind::NewComment(..)
            | PromptKind::Reply(_)
            | PromptKind::Note(..)
            | PromptKind::Author
            | PromptKind::NewStyle
            | PromptKind::Value(_) => String::new(),
            PromptKind::NoteText(id, endnote) => crate::footnotes_ui::items(doc)
                .into_iter()
                .find(|i| i.id == id && i.endnote == endnote)
                .map_or_else(String::new, |i| i.text),
            PromptKind::Header(s) => hf_text(doc, s, true),
            PromptKind::Footer(s) => hf_text(doc, s, false),
            PromptKind::Field(i) => doc
                .form_fields
                .get(i)
                .map_or_else(String::new, |f| f.text.clone()),
        };
        let mut p = Self::with(kind, text);
        if matches!(kind, PromptKind::Header(_) | PromptKind::Footer(_)) && p.initial.contains('{')
        {
            p.why = Some("{ページ} や {総ページ} は番号になります（残せばそのまま）".into());
        }
        p
    }

    /// `text` を入れた欄。
    pub fn with(kind: PromptKind, text: String) -> Self {
        let mut input = LineInput::new(text.clone());
        input.end();
        Self {
            kind,
            initial: text,
            input,
            why: None,
        }
    }

    pub fn label(&self) -> &'static str {
        match self.kind {
            PromptKind::Header(_) => "ヘッダーの文字",
            PromptKind::Footer(_) => "フッターの文字",
            PromptKind::NewComment(..) => "コメント",
            PromptKind::Reply(_) => "返信",
            PromptKind::Note(_, false) => "脚注の文字",
            PromptKind::Note(_, true) => "文末脚注の文字",
            PromptKind::NoteText(_, false) => "脚注の文字",
            PromptKind::NoteText(_, true) => "文末脚注の文字",
            PromptKind::Author => "変更履歴の作成者名",
            PromptKind::NewStyle => "新しいスタイルの名前",
            PromptKind::Value(f) => crate::value_ui::label(f),
            PromptKind::Field(_) => "入力欄の文章",
        }
    }

    /// 決定: 欄の文字を文書に入れる。脚注の文字が変わっていなければ何もしない
    /// （保存の印と元に戻すの段を増やさない）。
    pub fn commit_into(&self, t: &mut TextInput, author: &str) {
        if let PromptKind::NoteText(id, endnote) = self.kind {
            let same = crate::footnotes_ui::items(t.editor().document())
                .iter()
                .any(|i| {
                    i.id == id && i.endnote == endnote && i.text == self.input.committed().trim()
                });
            if same {
                return;
            }
        }
        // スタイルは選んでいる段落（セルの中も）が相手なので、選択への操作にする。
        if self.kind == PromptKind::NewStyle {
            let name = one_line(&self.input.committed());
            t.edit_selection(|e, at, _| e.create_style(at, &name).map(|_| ()));
            return;
        }
        let allow = match self.kind {
            PromptKind::NewComment(..) | PromptKind::Reply(_) => Some(ProtectionKind::Comments),
            PromptKind::Field(_) => Some(ProtectionKind::Forms),
            _ => None,
        };
        let run = |t: &mut TextInput| {
            t.edit_document(|e| self.commit(e, author));
        };
        match allow {
            Some(kind) => t.permitting(kind, run),
            None => run(t),
        }
    }

    /// 欄の文字で文書を直す。改行は取り除く（1段落の文字にする）。
    /// `author` はコメント・返信の作成者名。
    pub fn commit(&self, ed: &mut Editor, author: &str) -> Result<(), EditError> {
        let text = one_line(&self.input.committed());
        let scope = HeaderFooterScope::Default;
        match self.kind {
            // 変えていなければ何もしない（欄の中の改行を1行の欄で消さない）。
            PromptKind::Field(_) if self.input.committed() == self.initial => Ok(()),
            PromptKind::Field(index) => ed.apply(ppew_wml::edit::Edit::FillField { index, text }),
            // 変えていなければ何もしない。
            PromptKind::Header(s)
                if text == hf_text(ed.document(), s, true) && !text.is_empty() =>
            {
                Ok(())
            }
            PromptKind::Footer(s)
                if text == hf_text(ed.document(), s, false) && !text.is_empty() =>
            {
                Ok(())
            }
            PromptKind::Header(s) => {
                ed.set_header_footer_text(s, HeaderFooterKind::Header, scope, &text)
            }
            PromptKind::Footer(s) => {
                ed.set_header_footer_text(s, HeaderFooterKind::Footer, scope, &text)
            }
            PromptKind::NewComment(a, b) => {
                let now = crate::comments_ui::now();
                crate::comments_ui::add(ed, a, b, author, &text, &now).map(|_| ())
            }
            PromptKind::Reply(id) => {
                let now = crate::comments_ui::now();
                crate::comments_ui::reply(ed, id, author, &text, &now).map(|_| ())
            }
            PromptKind::Author | PromptKind::NewStyle | PromptKind::Value(_) => Ok(()),
            PromptKind::NoteText(id, endnote) => {
                crate::footnotes_ui::set_text(ed, id, endnote, &text)
            }
            PromptKind::Note(pos, endnote) => {
                crate::footnotes_ui::insert(ed, pos, endnote, &text).map(|_| ())
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::module_inception)]
mod sections_ui {
    use super::*;

    fn ed() -> Editor {
        Editor::new(Document::new_blank())
    }

    #[test]
    fn section_follows_the_body_position() {
        use ppew_wml::model::{Paragraph, Section, Source};
        let from = |index| Source {
            part: "word/document.xml".into(),
            index,
        };
        let para = |source| {
            Block::Paragraph(Paragraph {
                source,
                ..Default::default()
            })
        };
        let doc = Document {
            // 打って増えた段落（元の位置なし）があってもよい。
            body: vec![
                para(from(0)),
                para(Source::default()),
                para(from(1)),
                para(from(2)),
            ],
            sections: [1, 3]
                .map(|i| Section {
                    source: from(i),
                    ..Default::default()
                })
                .into(),
            ..Default::default()
        };
        let at: Vec<_> = (0..4).map(|b| section_at(&doc, b)).collect();
        assert_eq!(at, [0, 0, 0, 1]);
        assert_eq!(section_at(&Document::default(), 0), 0);
    }

    #[test]
    fn paper_margins_and_landscape_keep_each_other() {
        let mut e = ed();
        let i = info(e.document(), 0).unwrap();
        assert_eq!((i.paper, i.margins, i.landscape), (Some(0), Some(0), false));
        apply(&mut e, 0, PageCmd::ToggleLandscape).unwrap();
        apply(&mut e, 0, PageCmd::Paper(3)).unwrap();
        apply(&mut e, 0, PageCmd::Margins(1)).unwrap();
        let s = &e.document().sections[0];
        assert_eq!(s.page_size, Some((15840, 12240)));
        assert!(s.landscape);
        let i = info(e.document(), 0).unwrap();
        assert_eq!((i.paper, i.margins), (Some(3), Some(1)));
        apply(&mut e, 0, PageCmd::ToggleLandscape).unwrap();
        assert_eq!(e.document().sections[0].page_size, Some((12240, 15840)));
        assert!(e.undo());
    }

    #[test]
    fn columns_break_title_page_and_range_errors() {
        let mut e = ed();
        apply(&mut e, 0, PageCmd::Columns(2)).unwrap();
        assert_eq!(info(e.document(), 0).unwrap().columns, 2);
        assert!(apply(&mut e, 0, PageCmd::Columns(4)).is_err());
        assert!(apply(&mut e, 0, PageCmd::Columns(0)).is_err());
        apply(&mut e, 0, PageCmd::Break(1)).unwrap();
        assert_eq!(info(e.document(), 0).unwrap().break_kind, Some(1));
        apply(&mut e, 0, PageCmd::ToggleTitlePage).unwrap();
        assert!(info(e.document(), 0).unwrap().title_pg);
        assert!(apply(&mut e, 5, PageCmd::ToggleTitlePage).is_err());
        apply(&mut e, 0, PageCmd::ToggleMirror).unwrap();
        assert!(info(e.document(), 0).unwrap().mirror);
        assert!(apply(&mut e, 0, PageCmd::Paper(9)).is_err());
        let i = info(e.document(), 0).unwrap();
        assert!(is_on(&i, PageCmd::Columns(2)) && !is_on(&i, PageCmd::Columns(1)));
        assert!(is_on(&i, PageCmd::ToggleTitlePage) && is_on(&i, PageCmd::Paper(0)));
        assert!(info(e.document(), 5).is_none());
        assert_eq!(clamp_section(e.document(), 5), 0);
    }

    #[test]
    fn header_and_footer_prompt_round_trip() {
        let mut e = ed();
        assert_eq!(hf_text(e.document(), 0, true), "");
        let mut p = Prompt::open(e.document(), PromptKind::Header(0));
        p.input.replace(None, "社外秘\n");
        p.commit(&mut e, "A").unwrap();
        assert_eq!(hf_text(e.document(), 0, true), "社外秘");
        assert_eq!(hf_text(e.document(), 0, false), "");
        // 開き直すと今の文字が入っている。
        assert_eq!(
            Prompt::open(e.document(), PromptKind::Header(0))
                .input
                .text(),
            "社外秘"
        );
        let f = Prompt::open(e.document(), PromptKind::Footer(7));
        assert!(f.commit(&mut e, "A").is_err());
        assert!(e.undo());
        assert_eq!(hf_text(e.document(), 0, true), "");
    }

    #[test]
    fn page_fields_go_to_body_header_and_footer() {
        let mut e = ed();
        let start = Pos {
            block: 0,
            offset: 0,
        };
        // 偶数ページ用は奇偶別の文書だけ（下で確かめる）。
        for (_, target, field) in FIELD_ITEMS.into_iter().take(6) {
            insert_field(&mut e, 0, start, target, field).unwrap();
        }
        let d = e.document();
        let Block::Paragraph(p) = &d.body[0] else {
            panic!("段落");
        };
        assert_eq!(p.runs.iter().filter(|r| r.new_field.is_some()).count(), 2);
        // 2つ目は末尾に足す。
        assert_eq!(hf_text(d, 0, true), "{ページ}{総ページ}");
        assert_eq!(hf_text(d, 0, false), "{ページ}{総ページ}");
        let why = |k| Prompt::open(d, k).why.is_some();
        assert!(why(PromptKind::Header(0)) && why(PromptKind::Footer(0)));
        assert!(
            Prompt::open(ed().document(), PromptKind::Footer(0))
                .why
                .is_none()
        );
        // 文字を変えずに決定してもフィールドは残る。
        Prompt::open(e.document(), PromptKind::Footer(0))
            .commit(&mut e, "A")
            .unwrap();
        let fields = hf_blocks(e.document(), 0, false, &HeaderFooterScope::Default)
            .iter()
            .filter_map(|b| match b {
                Block::Paragraph(p) => Some(p),
                _ => None,
            })
            .flat_map(|p| &p.runs)
            .filter(|r| r.new_field.is_some())
            .count();
        assert_eq!(fields, 2);
        assert!(insert_field(&mut e, 9, start, FieldTarget::Header, PageField::Page).is_err());

        // 先頭ページ用は「先頭ページだけ別」も同じ1歩で入る。
        insert_field(&mut e, 0, start, FieldTarget::FirstFooter, PageField::Page).unwrap();
        assert!(e.document().sections[0].title_pg);
        let first = hf_blocks(e.document(), 0, false, &HeaderFooterScope::First);
        assert_eq!(first.len(), 1);
        assert!(e.undo());
        assert!(!e.document().sections[0].title_pg);

        let even =
            |e: &mut Editor| insert_field(e, 0, start, FieldTarget::EvenHeader, PageField::Page);
        assert_eq!(even(&mut e), Err(EditError::NoEvenOdd));
        let mut doc = e.document().clone();
        doc.even_odd_headers = true;
        let mut e = Editor::new(doc);
        even(&mut e).unwrap();
        assert_eq!(
            hf_blocks(e.document(), 0, true, &HeaderFooterScope::Even).len(),
            1
        );
    }
}

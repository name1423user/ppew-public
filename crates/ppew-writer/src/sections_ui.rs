//! 右パネルのページ設定・セクション・ヘッダーフッターの画面の決まり（WR-M3-7b、SPEC:101・119）。GPUI なし。
//! 操作そのものは `ppew_wml` の `sections_edit`（`Editor`）を呼ぶだけ。
//! shortcut: 本文の位置とセクションを結ぶ欄が文書モデルに無い（WR-M3-7a）ので、編集するセクションは
//! 右パネルの番号で選ぶ。ページ番号のフィールドと奇偶別は WR-M5 で。

use ppew_ui::line_input::LineInput;
use ppew_wml::edit::{EditError, Editor};
use ppew_wml::model::{Block, Document, HeaderFooterKind, HeaderFooterScope, SectionBreak};
use ppew_wml::new_document::A4_TWIP;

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
}

/// 右パネルとコマンド検索に並べる操作（名前・操作）。
pub const ITEMS: [(&str, PageCmd); 17] = [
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
];

/// 画面に出すいまの設定。
#[derive(Debug, Clone, PartialEq)]
pub struct PageInfo {
    pub paper: Option<usize>,
    pub margins: Option<usize>,
    pub landscape: bool,
    pub columns: u32,
    pub break_kind: Option<usize>,
    pub title_pg: bool,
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
    }
}

/// 画面に出す節の番号を範囲に収める。
pub fn clamp_section(doc: &Document, section: usize) -> usize {
    section.min(doc.sections.len().saturating_sub(1))
}

pub fn apply(ed: &mut Editor, section: usize, cmd: PageCmd) -> Result<(), EditError> {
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
    }
}

/// 入力欄つきの編集の対象。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKind {
    Header(usize),
    Footer(usize),
    /// 表のセルの文字（表のブロック・行・列）。
    CellText(usize, usize, usize),
    /// 選んだ範囲へのコメント（範囲の始まりと終わり）。
    NewComment(ppew_wml::edit::Pos, ppew_wml::edit::Pos),
    /// コメント（id）への返信。
    Reply(i32),
    /// その位置の脚注（true は文末脚注）。
    Note(ppew_wml::edit::Pos, bool),
    /// 変更履歴の作成者名（文書は変えない。決定は画面側で受ける）。
    Author,
}

/// 1行の欄で文字を入れて決める編集（ヘッダー・フッター・表のセル）。
#[derive(Clone, Debug, PartialEq)]
pub struct Prompt {
    pub kind: PromptKind,
    pub input: LineInput,
}

fn hf_kind(h: bool) -> HeaderFooterKind {
    if h {
        HeaderFooterKind::Header
    } else {
        HeaderFooterKind::Footer
    }
}

/// いまのヘッダー（フッター）の文字（無ければ空）。
pub fn hf_text(doc: &Document, section: usize, header: bool) -> String {
    let kind = hf_kind(header);
    let Some(r) = doc.sections.get(section).and_then(|s| {
        s.header_footer_refs
            .iter()
            .find(|r| r.kind == kind && r.scope == HeaderFooterScope::Default)
    }) else {
        return String::new();
    };
    let Some(part) = &r.part else {
        return String::new();
    };
    doc.headers_footers
        .iter()
        .find(|h| &h.source.part == part)
        .map(|h| {
            h.blocks
                .iter()
                .filter_map(|b| match b {
                    Block::Paragraph(p) => Some(p.runs.iter().map(|r| r.text.as_str()).collect()),
                    _ => None,
                })
                .collect::<Vec<String>>()
                .join(" ")
        })
        .unwrap_or_default()
}

impl Prompt {
    /// いまの文字を入れた欄を開く。
    pub fn open(doc: &Document, kind: PromptKind) -> Self {
        let text = match kind {
            PromptKind::NewComment(..)
            | PromptKind::Reply(_)
            | PromptKind::Note(..)
            | PromptKind::Author => String::new(),
            PromptKind::Header(s) => hf_text(doc, s, true),
            PromptKind::Footer(s) => hf_text(doc, s, false),
            PromptKind::CellText(b, r, c) => {
                crate::table_ui::cell_text(doc, b, crate::table_ui::TableSel { row: r, col: c })
            }
        };
        let mut input = LineInput::new(text);
        input.end();
        Self { kind, input }
    }

    pub fn label(&self) -> &'static str {
        match self.kind {
            PromptKind::Header(_) => "ヘッダーの文字",
            PromptKind::Footer(_) => "フッターの文字",
            PromptKind::CellText(..) => "セルの文字",
            PromptKind::NewComment(..) => "コメント",
            PromptKind::Reply(_) => "返信",
            PromptKind::Note(_, false) => "脚注の文字",
            PromptKind::Note(_, true) => "文末脚注の文字",
            PromptKind::Author => "変更履歴の作成者名",
        }
    }

    /// 欄の文字で文書を直す。改行は取り除く（1段落の文字にする）。
    /// `author` はコメント・返信の作成者名。
    pub fn commit(&self, ed: &mut Editor, author: &str) -> Result<(), EditError> {
        let text: String = self
            .input
            .committed()
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        let scope = HeaderFooterScope::Default;
        match self.kind {
            PromptKind::Header(s) => {
                ed.set_header_footer_text(s, HeaderFooterKind::Header, scope, &text)
            }
            PromptKind::Footer(s) => {
                ed.set_header_footer_text(s, HeaderFooterKind::Footer, scope, &text)
            }
            PromptKind::CellText(b, r, c) => ed.set_cell_text(b, r, c, &text),
            PromptKind::NewComment(a, b) => {
                let now = crate::comments_ui::now();
                crate::comments_ui::add(ed, a, b, author, &text, &now).map(|_| ())
            }
            PromptKind::Reply(id) => {
                let now = crate::comments_ui::now();
                crate::comments_ui::reply(ed, id, author, &text, &now).map(|_| ())
            }
            PromptKind::Author => Ok(()),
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
    fn cell_prompt_sets_text() {
        let mut e = ed();
        e.insert_table(1, 1, 2).unwrap();
        let mut p = Prompt::open(e.document(), PromptKind::CellText(1, 0, 1));
        p.input.replace(None, "あ");
        p.commit(&mut e, "A").unwrap();
        let t = crate::table_ui::TableSel { row: 0, col: 1 };
        assert_eq!(crate::table_ui::cell_text(e.document(), 1, t), "あ");
    }
}

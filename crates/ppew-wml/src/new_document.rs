//! 新しい文書（AC-032）。A4 縦・日本語版 Word の「標準」に近い余白とスタイル。
//!
//! 値（根拠は Word 日本語版の既定の記憶。docs/vendor に数値の資料は無い）:
//! A4 = 11906×16838 twip、余白 上35mm(1985)・下30mm(1701)・左右30mm(1701)、
//! 本文 10.5pt（half-point 21）・行間 1行・段落の前後 0、フォントは游明朝（無ければ Noto Serif JP。
//! 代わりの表は WR-M3-3e2）。見出し 1〜3 は太字・16/14/12pt、前に 12pt・次の段落と離さない。

use crate::model::*;

pub const A4_TWIP: (u32, u32) = (11906, 16838);
pub const MARGINS_TWIP: [u32; 4] = [1985, 1701, 1701, 1701];
pub const BODY_FONT: &str = "游明朝";

impl Document {
    pub fn new_blank() -> Document {
        let style = |id: &str, name: &str, size: Option<u32>, heading: bool| Style {
            id: id.into(),
            name: name.into(),
            is_paragraph: true,
            is_default: id == "Normal",
            based_on: (id != "Normal").then(|| "Normal".to_string()),
            bold: heading.then_some(true),
            size,
            para: if heading {
                ParaProps {
                    before: Some(240),
                    keep_next: Some(true),
                    keep_lines: Some(true),
                    ..Default::default()
                }
            } else {
                ParaProps::default()
            },
            ..Default::default()
        };
        Document {
            body: vec![Block::Paragraph(Paragraph::default())],
            styles: vec![
                style("Normal", "Normal", None, false),
                style("Heading1", "heading 1", Some(32), true),
                style("Heading2", "heading 2", Some(28), true),
                style("Heading3", "heading 3", Some(24), true),
            ],
            sections: vec![Section {
                page_size: Some(A4_TWIP),
                margins: Some(MARGINS_TWIP),
                columns: 1,
                header_distance: Some(851),
                footer_distance: Some(992),
                ..Default::default()
            }],
            default_size: Some(21),
            default_face: Face {
                latin: Some("游明朝".into()),
                east_asia: Some("游明朝".into()),
            },
            main_part: "/word/document.xml".into(),
            fonts: [BODY_FONT.to_string()].into(),
            ..Default::default()
        }
    }
}

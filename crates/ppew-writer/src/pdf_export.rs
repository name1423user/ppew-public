//! PDF 書き出し（WR-M2-9a）。画面と同じページ割り（`PageView`）の描画命令を、ppew-core の `export_pdf` に渡す。
//! 文字は PDF に文字として入る（検索・コピーできる）。しおりは見出しスタイルの段落から作る（WR-M2-9b）。

use ppew_ui::files::Existing;
use std::path::Path;

use ppew_core::pdf::{OutlineEntry, PageLinks, PdfLink, export_pdf_with_links};
use ppew_wml::cell_edit::{CellAt, cell_range};
use ppew_wml::edit::Pos;
use ppew_wml::model::{Block, Document, Run};
use ppew_wml::pagination::CaretMap;
use ppew_wml::revisions::RevisionView;

use crate::outline::headings;
use crate::page_view::PageView;

pub const MSG_FAILED: &str = "PDF に書き出せませんでした";

/// 書き出しの初めの名前（`文書.docx` → `文書.pdf`。無題は `無題.pdf`）。
pub fn default_name(doc_path: Option<&Path>) -> String {
    let stem = doc_path
        .and_then(Path::file_stem)
        .map_or_else(|| "無題".into(), |s| s.to_string_lossy().into_owned());
    format!("{stem}.pdf")
}

/// 全ページを `path` に書く。同じフォルダの一時ファイルに書き切ってから差し替える。
/// 写した文書を自分で組んで書き出す（裏のスレッド用。書き出し中の編集は混ざらない）。
pub fn export_snapshot(
    doc: &Document,
    view: RevisionView,
    path: &Path,
    existing: Existing,
) -> Result<(), String> {
    export(doc, &PageView::new(doc, view), path, existing)
}

pub fn export(
    doc: &Document,
    view: &PageView,
    path: &Path,
    existing: Existing,
) -> Result<(), String> {
    let lists: Vec<_> = (0..view.page_count())
        .filter_map(|i| view.page(i))
        .collect();
    let map = view.caret_map(doc);
    let links = links(doc, view, &map);
    // shortcut: しおりの行き先は見出しのあるページの上端（段落の行の位置までは使わない）。
    let outline: Vec<OutlineEntry> = headings(doc)
        .into_iter()
        .filter_map(|h| {
            Some(OutlineEntry {
                level: h.level,
                title: h.text,
                page: view.page_of_block(h.block)?,
                y: 0.0,
            })
        })
        .collect();
    export_pdf_with_links(&lists, &outline, &links, path, existing)
        .map_err(|e| format!("{MSG_FAILED}（{e}）"))
}

/// 段落のリンクの範囲（文字の位置）と URL。
fn url_spans(runs: &[Run]) -> impl Iterator<Item = (usize, usize, &str)> {
    let mut at = 0;
    runs.iter().filter_map(move |r| {
        let start = at;
        at += r.text.chars().count();
        let md = r.md_link.as_ref().filter(|l| !l.image).map(|l| &l.url);
        let url = md.or(r.link.as_ref().and_then(|l| l.url.as_ref()))?;
        (start < at).then_some((start, at, url.as_str()))
    })
}

fn add(out: &mut [PageLinks], map: &CaretMap, from: Pos, to: Pos, link: &PdfLink) {
    for (page, rect) in map.selection_rects(from, to) {
        if let Some(p) = out.get_mut(page) {
            p.push((rect, link.clone()));
        }
    }
}

/// ページごとの押せる所: 本文と表のリンク、目次の行。
/// shortcut: コンテンツコントロールの中（Word の自動目次）と、ヘッダー・脚注のリンクは付けない。
fn links(doc: &Document, view: &PageView, map: &CaretMap) -> Vec<PageLinks> {
    let mut out = vec![PageLinks::new(); view.page_count()];
    let span =
        |block: usize, a: usize, b: usize| (Pos { block, offset: a }, Pos { block, offset: b });
    for (i, b) in doc.body.iter().enumerate() {
        match b {
            Block::Paragraph(p) => {
                for (a, b, url) in url_spans(&p.runs) {
                    let (from, to) = span(i, a, b);
                    add(&mut out, map, from, to, &PdfLink::Url(url.into()));
                }
            }
            Block::Table(t) => {
                for (row, r) in t.rows.iter().enumerate() {
                    for (cell, blocks) in r.cells.iter().enumerate() {
                        let linked = blocks.iter().any(|b| {
                            matches!(b, Block::Paragraph(p) if url_spans(&p.runs).next().is_some())
                        });
                        let at = CellAt {
                            block: i,
                            row,
                            cell,
                        };
                        let Some(map) = linked.then(|| view.cell_map(doc, at)).flatten() else {
                            continue;
                        };
                        let first = cell_range(blocks).0.block;
                        for (k, b) in blocks.iter().enumerate().skip(first) {
                            let Block::Paragraph(p) = b else { continue };
                            for (a, b, url) in url_spans(&p.runs) {
                                let (from, to) = span(k, a, b);
                                add(&mut out, &map, from, to, &PdfLink::Url(url.into()));
                            }
                        }
                    }
                }
            }
            Block::Other(_) => {}
        }
    }
    for (line, head) in ppew_wml::toc::toc_targets(doc) {
        let (Some(Block::Paragraph(p)), Some((page, at))) = (
            doc.body.get(line),
            map.caret(Pos {
                block: head,
                offset: 0,
            }),
        ) else {
            continue;
        };
        let len = p.runs.iter().map(|r| r.text.chars().count()).sum();
        let (from, to) = span(line, 0, len);
        add(&mut out, map, from, to, &PdfLink::Page(page, at.y));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn names_the_pdf_after_the_document() {
        assert_eq!(
            default_name(Some(Path::new("/a/報告書.docx"))),
            "報告書.pdf"
        );
        assert_eq!(default_name(None), "無題.pdf");
    }

    #[test]
    fn writes_pdf_with_every_page() {
        let d = std::env::temp_dir().join(format!("ppew-writer-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&d).expect("dir");
        let out = d.join("a.pdf");
        let mut t = crate::text_input::TextInput::new_blank();
        t.insert("Hello searchable PDF");
        let view = PageView::new(
            t.editor().document(),
            ppew_wml::revisions::RevisionView::AllMarkup,
        );
        export(t.editor().document(), &view, &out, Existing::Own).expect("export");
        let bytes = std::fs::read(&out).expect("read");
        assert!(bytes.starts_with(b"%PDF"));
        // poppler が無ければここまで。
        let Ok(info) = Command::new("pdfinfo").arg(&out).output() else {
            return;
        };
        let info = String::from_utf8_lossy(&info.stdout).into_owned();
        let pages = info.lines().find_map(|l| l.strip_prefix("Pages:"));
        assert_eq!(
            pages.map(|p| p.trim().parse::<usize>().ok()),
            Some(Some(view.page_count())),
            "{info}"
        );
        let text = Command::new("pdftotext")
            .arg(&out)
            .arg("-")
            .output()
            .expect("pdftotext");
        assert!(String::from_utf8_lossy(&text.stdout).contains("Hello searchable PDF"));
    }

    #[test]
    fn headings_become_bookmarks() {
        use ppew_wml::model::{Block, Paragraph, Run};
        let para = |style: Option<&str>, text: &str| {
            Block::Paragraph(Paragraph {
                style_id: style.map(Into::into),
                runs: vec![Run {
                    text: text.into(),
                    ..Default::default()
                }]
                .into(),
                ..Default::default()
            })
        };
        let mut doc = Document::new_blank();
        doc.body = vec![
            para(Some("Heading1"), "第一章"),
            para(None, "本文"),
            para(Some("Heading2"), "第一節"),
        ];
        let view = PageView::new(&doc, ppew_wml::revisions::RevisionView::AllMarkup);
        let d = std::env::temp_dir().join(format!("ppew-writer-pdf-ol-{}", std::process::id()));
        std::fs::create_dir_all(&d).expect("dir");
        let out = d.join("a.pdf");
        export(&doc, &view, &out, Existing::Own).expect("export");
        let bytes = std::fs::read(&out).expect("read");
        assert!(bytes.windows(9).any(|w| w == b"/Outlines"));
    }

    #[test]
    fn links_and_toc_lines_can_be_clicked() {
        use ppew_wml::model::{Hyperlink, Paragraph};
        let para = |style: Option<&str>, text: &str, link: Option<&str>| {
            Block::Paragraph(Paragraph {
                style_id: style.map(Into::into),
                runs: vec![Run {
                    text: text.into(),
                    link: link.map(|u| Hyperlink {
                        url: Some(u.into()),
                        rel_id: None,
                        style: None,
                    }),
                    ..Default::default()
                }]
                .into(),
                ..Default::default()
            })
        };
        let mut doc = Document::new_blank();
        doc.body = vec![
            para(Some("TOC1"), "第一章\t1", None),
            para(Some("Heading1"), "第一章", None),
            para(None, "例", Some("https://example.com/")),
        ];
        let view = PageView::new(&doc, ppew_wml::revisions::RevisionView::AllMarkup);
        let got = links(&doc, &view, &view.caret_map(&doc));
        let to: Vec<_> = got[0].iter().map(|l| &l.1).collect();
        assert!(matches!(to[0], PdfLink::Url(u) if u == "https://example.com/"));
        assert!(matches!(to[1], PdfLink::Page(0, _)));
        let d = std::env::temp_dir().join(format!("ppew-writer-pdf-ln-{}", std::process::id()));
        std::fs::create_dir_all(&d).expect("dir");
        let out = d.join("a.pdf");
        export(&doc, &view, &out, Existing::Own).expect("export");
        let bytes = std::fs::read(&out).expect("read");
        assert!(bytes.windows(5).any(|w| w == b"/Link"));
    }
}

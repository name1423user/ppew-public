//! PDF 書き出し（WR-M2-9a）。画面と同じページ割り（`PageView`）の描画命令を、ppew-core の `export_pdf` に渡す。
//! 文字は PDF に文字として入る（検索・コピーできる）。しおりは見出しスタイルの段落から作る（WR-M2-9b）。

use ppew_ui::files::Existing;
use std::path::Path;

use ppew_core::pdf::{OutlineEntry, export_pdf_with_outline};
use ppew_wml::model::Document;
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
    // shortcut: 行き先は見出しのあるページの上端（段落の行の位置までは使わない）。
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
    export_pdf_with_outline(&lists, &outline, path, existing)
        .map_err(|e| format!("{MSG_FAILED}（{e}）"))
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
}

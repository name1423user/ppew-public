//! PDF 書き出し（WR-M2-9a）。画面と同じページ割り（`PageView`）の描画命令を、ppew-core の `export_pdf` に渡す。
//! 文字は PDF に文字として入る（検索・コピーできる）。しおり（目次・見出し）は WR-M2-9b。

use std::path::Path;

use ppew_core::pdf::export_pdf;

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
pub fn export(view: &PageView, path: &Path) -> Result<(), String> {
    let lists: Vec<_> = (0..view.page_count())
        .filter_map(|i| view.page(i))
        .collect();
    export_pdf(&lists, path).map_err(|e| format!("{MSG_FAILED}（{e}）"))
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
        export(&view, &out).expect("export");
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
}

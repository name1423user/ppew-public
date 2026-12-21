//! 既定のアプリで開く受け口（WR-M5-2c）。OS から渡された URL から、Writer が開く文書のパスだけを取る。

use std::path::PathBuf;

/// 既定のアプリに登録する拡張子（README の手順）。
pub const EXTENSIONS: [&str; 6] = ["docx", "docm", "doc", "rtf", "txt", "md"];

pub fn is_document(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// `file://` の URL（OS が渡す）から開くパスを取る。文書でないものは捨てる。
pub fn paths_from_urls(urls: &[String]) -> Vec<PathBuf> {
    urls.iter()
        .filter_map(|u| ppew_ui::files::path_from_url(u))
        .filter(|p| is_document(p))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_documents() {
        let urls: Vec<String> = [
            "file:///tmp/a%20b.docx",
            "file:///tmp/c.DOCM",
            "file:///tmp/d.pdf",
            "https://example.com/e.docx",
            "file:///tmp/f.md",
        ]
        .map(String::from)
        .into();
        let got = paths_from_urls(&urls);
        assert_eq!(
            got,
            [
                PathBuf::from("/tmp/a b.docx"),
                PathBuf::from("/tmp/c.DOCM"),
                PathBuf::from("/tmp/f.md")
            ]
        );
        assert!(!is_document(std::path::Path::new("x")));
    }
}

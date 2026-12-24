//! 配布物の形の確認。

/// .reg が regedit の読める形（ASCII・CRLF・見出し行）で、開ける拡張子を `"%1"` 付きで登録すること。
#[test]
fn windows_reg_registers_writer_extensions() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("bundle/windows/register.reg");
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.is_ascii(), "UTF-8 の .reg は regedit で文字化けする");
    assert!(text.starts_with("Windows Registry Editor Version 5.00\r\n"));
    assert!(!text.replace("\r\n", "").contains('\n'), "改行は CRLF");
    for ext in ["docx", "docm", "doc", "rtf", "md", "txt"] {
        assert!(text.contains(&format!(
            "[HKEY_CURRENT_USER\\Software\\Classes\\.{ext}\\OpenWithProgids]\r\n\"PPEWWriter.Document\"=\"\""
        )));
        assert!(text.contains(&format!("\".{ext}\"=\"\"")));
    }
    let exe = r#"@="\"C:\\Program Files\\PPEW Writer\\ppew-writer.exe\" \"%1\"""#;
    assert_eq!(text.matches(exe).count(), 2);
}

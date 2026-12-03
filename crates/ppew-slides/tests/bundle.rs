//! 既定アプリ登録の設定ファイル（AC-022）の自動で確かめられる部分。
//! ダブルクリックで開くことは手動確認（README の手順）。

use std::path::Path;
use std::process::Command;

fn bundle(rel: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("bundle")
        .join(rel)
}

/// Info.plist が plist として読め（plutil -lint 相当）、.pptx / .ppt を登録していること。
#[test]
fn info_plist_registers_pptx_and_ppt() {
    let script = r#"
import plistlib, sys
d = plistlib.load(open(sys.argv[1], "rb"))
assert d["CFBundleExecutable"] == "ppew-slides", d["CFBundleExecutable"]
assert d["CFBundlePackageType"] == "APPL"
assert d["CFBundleShortVersionString"] == "@VERSION@"
types = {t for doc in d["CFBundleDocumentTypes"] for t in doc["LSItemContentTypes"]}
assert types == {"org.openxmlformats.presentationml.presentation", "com.microsoft.powerpoint.ppt"}, types
ext = {u["UTTypeIdentifier"]: u["UTTypeTagSpecification"]["public.filename-extension"]
       for u in d["UTImportedTypeDeclarations"]}
assert ext == {"org.openxmlformats.presentationml.presentation": ["pptx"],
               "com.microsoft.powerpoint.ppt": ["ppt"]}, ext
"#;
    let out = match Command::new("python3")
        .args(["-I", "-c", script])
        .arg(bundle("macos/Info.plist"))
        .output()
    {
        Ok(out) => out,
        // shortcut: python3 の無い環境では確かめない。check.sh は python3 を前提にしている。
        Err(e) => return eprintln!("python3 が無いので飛ばします: {e}"),
    };
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// .reg が regedit の読める形（ASCII・CRLF・見出し行）で、両方の拡張子を `"%1"` 付きで開くこと。
#[test]
fn windows_reg_registers_pptx_and_ppt() {
    let text = std::fs::read_to_string(bundle("windows/register.reg")).unwrap();
    assert!(text.is_ascii(), "UTF-8 の .reg は regedit で文字化けする");
    assert!(text.starts_with("Windows Registry Editor Version 5.00\r\n"));
    assert!(!text.replace("\r\n", "").contains('\n'), "改行は CRLF");
    for ext in ["pptx", "ppt"] {
        assert!(text.contains(&format!(
            "[HKEY_CURRENT_USER\\Software\\Classes\\.{ext}\\OpenWithProgids]\r\n\"PPEWSlides.Presentation\"=\"\""
        )));
        assert!(text.contains(&format!("\".{ext}\"=\"\"")));
    }
    let exe = r#"@="\"C:\\Program Files\\PPEW Slides\\ppew-slides.exe\" \"%1\"""#;
    assert_eq!(text.matches(exe).count(), 2);
}

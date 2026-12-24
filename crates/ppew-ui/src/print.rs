//! 印刷（4アプリ共通）: PDF を利用者だけが読める一時フォルダに書き、OS の閲覧ソフトで開く。
//! 印刷そのものは開いた先の ⌘P / Ctrl+P で行う。
// shortcut: 一時ファイルは消さない（閲覧ソフトが後から読む）。OS の一時フォルダの掃除に任せる。

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const MSG_OPENED: &str = if cfg!(target_os = "macos") {
    "プレビューで開きました。⌘P で印刷できます"
} else {
    "プレビューで開きました。Ctrl+P で印刷できます"
};

/// 新しい一時フォルダ（Unix は 0700）の中の `<name>.pdf`。ファイルはまだ作らない。
pub fn temp_pdf(name: &str) -> Result<PathBuf, String> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "ppew-print-{}-{nanos}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    // recursive にしない: 先に置かれたフォルダ・リンクがあれば失敗する。
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut b = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(&dir)
        .map_err(|e| format!("印刷用の一時フォルダを作れません（理由: {e}）"))?;
    // 区切り・Windows の explorer が引数を切る文字は置き換える。長すぎる名前は切る。
    let stem: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | ',' | '"' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .take(40)
        .collect();
    Ok(dir.join(format!("{stem}.pdf")))
}

/// `path` の PDF を閲覧ソフトで開く。シェルは通さない。数秒待つことがあるので裏のスレッドで呼ぶ。
/// 既定の PDF 閲覧ソフトが PPEW PDF なら開かない（自分を開き直しても印刷できない）。
pub fn open(path: &Path) -> Result<(), String> {
    let os = std::env::consts::OS;
    let fail = |why: String| {
        format!(
            "印刷のために開けませんでした（{why}）。PDF はここにあります: {}",
            path.display()
        )
    };
    if let Some((program, args)) = default_query(os)
        && let Ok(out) = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .output()
        && is_ppew(&out.stdout)
    {
        return Err(fail(
            "既定の PDF 閲覧ソフトが PPEW です。ほかの閲覧ソフトで開いてください".into(),
        ));
    }
    let (program, args) = command(os, path);
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| fail(format!("{program}: {e}")))?;
    // xdg-open は閲覧ソフトが閉じるまで戻らないことがある。3秒たっても動いていれば開けたとみなす。
    for _ in 0..60 {
        match child.try_wait().map_err(|e| fail(e.to_string()))? {
            // explorer は開けても 1 を返す。
            Some(s) if s.success() || os == "windows" => return Ok(()),
            Some(s) => return Err(fail(format!("{program}: {s}"))),
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn command(os: &str, path: &Path) -> (&'static str, Vec<OsString>) {
    let p = path.as_os_str().to_owned();
    match os {
        "macos" => ("/usr/bin/open", vec!["-a".into(), "Preview".into(), p]),
        "windows" => ("explorer.exe", vec![p]),
        _ => ("xdg-open", vec![p]),
    }
}

/// 既定の PDF 閲覧ソフトを調べるコマンド（Mac は Preview を名指しするので要らない）。
fn default_query(os: &str) -> Option<(&'static str, &'static [&'static str])> {
    match os {
        "macos" => None,
        "windows" => Some((
            "reg.exe",
            &[
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.pdf\UserChoice",
                "/v",
                "ProgId",
            ],
        )),
        _ => Some(("xdg-mime", &["query", "default", "application/pdf"])),
    }
}

fn is_ppew(query_output: &[u8]) -> bool {
    String::from_utf8_lossy(query_output)
        .to_ascii_lowercase()
        .contains("ppew")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn print_commands_pass_the_path_as_one_argument() {
        let p = Path::new("x y; $(z).pdf");
        let args = |os| command(os, p);
        assert_eq!(
            args("macos"),
            (
                "/usr/bin/open",
                vec!["-a".into(), "Preview".into(), p.into()]
            )
        );
        assert_eq!(args("linux"), ("xdg-open", vec![p.into()]));
        assert_eq!(args("windows"), ("explorer.exe", vec![p.into()]));
        assert!(default_query("macos").is_none());
        assert!(is_ppew(b"ppew-pdf.desktop\n"));
        assert!(is_ppew(b"ProgId REG_SZ Applications\\PPEW-PDF.exe"));
        assert!(!is_ppew(b"org.gnome.Evince.desktop\n"));
    }

    #[test]
    fn print_temp_pdf_is_private_and_fresh() {
        let a = temp_pdf("a/b,c\n").unwrap();
        let b = temp_pdf(&"あ".repeat(200)).unwrap();
        assert_eq!(a.file_name().unwrap(), "a_b_c_.pdf");
        assert_eq!(b.file_stem().unwrap().to_string_lossy().chars().count(), 40);
        assert_ne!(a.parent(), b.parent());
        assert!(!a.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(a.parent().unwrap()).unwrap();
            assert_eq!(mode.permissions().mode() & 0o777, 0o700);
        }
        for p in [a, b] {
            std::fs::remove_dir(p.parent().unwrap()).unwrap();
        }
    }
}

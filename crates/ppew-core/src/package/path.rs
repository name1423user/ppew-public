//! 部品名と関係先の正規化（AC-025）。パッケージの外を指すものは拒否する。
//!
//! 正規化した部品名は `/` で始まり、`%` エンコードを戻した形（例: `/ppt/slides/slide1.xml`）。
//! 部品名の比較は大文字小文字を区別しない（OPC の決まり）。比較には [`part_key`] を使う。

use super::OpenError;

/// zip の項目名を正規化した部品名にする。
///
/// バックスラッシュは区切りとして扱う。絶対パス（`/` 始まり・`C:` など）、`..`・`.`・空の区切り、
/// `%2F` のような区切り文字のエンコード、制御文字、不正な `%` エンコードは拒否する。
pub fn normalize_part_name(name: &str) -> Result<String, OpenError> {
    let name = name.replace('\\', "/");
    if name.starts_with('/') {
        return Err(OpenError::InvalidPartName);
    }
    let mut out = String::with_capacity(name.len() + 1);
    for seg in name.split('/') {
        out.push('/');
        out.push_str(&decode_segment(seg)?);
    }
    Ok(out)
}

/// 関係の元の部品 `source_part`（正規化済み。パッケージ自体の関係なら `/`）から見た
/// 内部の関係先 `target` を、正規化した部品名に解決する。
///
/// `/` 始まりはパッケージの根からの位置として扱う。`..` で根より上に出るもの、
/// `//host`・`file:`・`C:` のようにパッケージの外を指すものは拒否する。
/// 外部の関係（`TargetMode="External"`）には使わない（辿らない。AC-027）。
pub fn resolve_target(source_part: &str, target: &str) -> Result<String, OpenError> {
    let target = target.replace('\\', "/");
    let mut segs: Vec<String> = Vec::new();
    let rest = if let Some(abs) = target.strip_prefix('/') {
        if abs.starts_with('/') {
            return Err(OpenError::InvalidPartName);
        }
        abs
    } else {
        // 元の部品のフォルダから辿る。source_part は正規化済みなので解読しない。
        let mut base: Vec<&str> = source_part.split('/').filter(|s| !s.is_empty()).collect();
        base.pop();
        segs.extend(base.into_iter().map(str::to_owned));
        target.as_str()
    };
    for seg in rest.split('/') {
        match seg {
            "." => {}
            ".." => {
                if segs.pop().is_none() {
                    return Err(OpenError::InvalidPartName);
                }
            }
            _ => segs.push(decode_segment(seg)?),
        }
    }
    if segs.is_empty() {
        return Err(OpenError::InvalidPartName);
    }
    Ok(format!("/{}", segs.join("/")))
}

/// 部品名の比較用の鍵（大文字小文字を区別しない）。
pub fn part_key(name: &str) -> String {
    name.to_lowercase()
}

/// 区切り1つ分を `%` 解読して検査する。
fn decode_segment(seg: &str) -> Result<String, OpenError> {
    let bytes = seg.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == b'%' {
            let hi = bytes.get(i + 1).and_then(|c| (*c as char).to_digit(16));
            let lo = bytes.get(i + 2).and_then(|c| (*c as char).to_digit(16));
            match (hi, lo) {
                (Some(h), Some(l)) => out.push((h * 16 + l) as u8),
                _ => return Err(OpenError::InvalidPartName),
            }
            i += 3;
        } else {
            out.push(b);
            i += 1;
        }
    }
    let s = String::from_utf8(out).map_err(|_| OpenError::InvalidPartName)?;
    // ':' は `C:`・`file:` のようなパッケージ外の指定を防ぐため拒否する（Office は使わない）。
    let bad_char = |c: char| c.is_control() || matches!(c, '/' | '\\' | ':');
    // mutants: equivalent — `.`・`..` の判定は ends_with('.') と重複する
    if s.is_empty() || s == "." || s == ".." || s.ends_with('.') || s.chars().any(bad_char) {
        return Err(OpenError::InvalidPartName);
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_plain_names() {
        assert_eq!(
            normalize_part_name("ppt/slides/slide1.xml").ok().as_deref(),
            Some("/ppt/slides/slide1.xml")
        );
        assert_eq!(
            normalize_part_name("[Content_Types].xml").ok().as_deref(),
            Some("/[Content_Types].xml")
        );
        assert_eq!(
            normalize_part_name("ppt\\media\\image%201.png")
                .ok()
                .as_deref(),
            Some("/ppt/media/image 1.png")
        );
    }

    #[test]
    fn rejects_bad_names() {
        for bad in [
            "../evil.xml",
            "ppt/../../evil.xml",
            "ppt/./slide.xml",
            "/etc/passwd",
            "\\windows\\evil",
            "C:/evil.xml",
            "ppt//slide.xml",
            "ppt/%2e%2e/%2e%2e/evil",
            "ppt%2F..%2F..%2Fevil",
            "ppt%5C..%5Cevil",
            "ppt/%zz.xml",
            "ppt/%e3.xml",
            "ppt/a\u{0}b.xml",
            "ppt/slides/",
            "",
            "ppt/slide.",
        ] {
            assert!(
                normalize_part_name(bad).is_err(),
                "{bad:?} は拒否されるべき"
            );
        }
    }

    #[test]
    fn resolves_targets() {
        let r = |s, t| resolve_target(s, t).ok();
        assert_eq!(
            r("/ppt/slides/slide1.xml", "../slideLayouts/slideLayout1.xml").as_deref(),
            Some("/ppt/slideLayouts/slideLayout1.xml")
        );
        assert_eq!(
            r("/", "ppt/presentation.xml").as_deref(),
            Some("/ppt/presentation.xml")
        );
        assert_eq!(
            r("/ppt/presentation.xml", "/ppt/media/a%20b.png").as_deref(),
            Some("/ppt/media/a b.png")
        );
        assert_eq!(
            r("/ppt/slides/slide1.xml", "..\\media\\image1.png").as_deref(),
            Some("/ppt/media/image1.png")
        );
        assert_eq!(
            r("/ppt/slides/slide1.xml", "./media/./a.png").as_deref(),
            Some("/ppt/slides/media/a.png")
        );
    }

    #[test]
    fn rejects_targets_outside_package() {
        for bad in [
            "../../../etc/passwd",
            "../../..\\..\\windows\\win.ini",
            "//server/share/x.png",
            "\\\\server\\share\\x.png",
            "file:///etc/passwd",
            "C:\\evil.png",
            "%2e%2e/%2e%2e/%2e%2e/evil",
            "",
        ] {
            assert!(
                resolve_target("/ppt/slides/slide1.xml", bad).is_err(),
                "{bad:?} は拒否されるべき"
            );
        }
    }
}

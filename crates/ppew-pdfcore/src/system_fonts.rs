//! OS にあるフォントから、元のフォントの系統（明朝／ゴシック）に近い物を選ぶ（AC-016・AC-017、D-139）。
//! 読むのは下の決まった名前のファイルだけ（フォルダを走査しない・ネットワークなし）。TrueType（.ttf）だけを使い、
//! OpenType(CFF)・コレクション（.ttc）は埋め込めないので候補に入れない。
//! 限界（shortcut）: 候補は Mac の Times New Roman・Georgia と Windows の游明朝・Times New Roman・Georgia。日本語の明朝は
//! Windows の游明朝だけ（Mac の標準の明朝は .otf/.ttc）。増やすときは `CANDIDATES` に足す。

use std::path::PathBuf;

/// フォントの系統。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// 明朝・セリフ。
    Serif,
    /// ゴシック・サンセリフ。
    Sans,
}

/// 見つかった OS のフォント。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemFont {
    pub label: &'static str,
    pub family: Family,
    /// 通常・太字・斜体・太字斜体のファイル（無い物は `None`）。
    files: [Option<PathBuf>; 4],
}

type Candidate = (&'static str, Family, [&'static str; 4]);

#[cfg(target_os = "macos")]
const CANDIDATES: &[Candidate] = &[
    (
        "Times New Roman",
        Family::Serif,
        [
            "/System/Library/Fonts/Supplemental/Times New Roman.ttf",
            "/System/Library/Fonts/Supplemental/Times New Roman Bold.ttf",
            "/System/Library/Fonts/Supplemental/Times New Roman Italic.ttf",
            "/System/Library/Fonts/Supplemental/Times New Roman Bold Italic.ttf",
        ],
    ),
    (
        "Georgia",
        Family::Serif,
        [
            "/System/Library/Fonts/Supplemental/Georgia.ttf",
            "/System/Library/Fonts/Supplemental/Georgia Bold.ttf",
            "/System/Library/Fonts/Supplemental/Georgia Italic.ttf",
            "/System/Library/Fonts/Supplemental/Georgia Bold Italic.ttf",
        ],
    ),
];

#[cfg(windows)]
const CANDIDATES: &[Candidate] = &[
    (
        "游明朝",
        Family::Serif,
        [
            "C:\\Windows\\Fonts\\yumin.ttf",
            "C:\\Windows\\Fonts\\yumindb.ttf",
            "",
            "",
        ],
    ),
    (
        "Times New Roman",
        Family::Serif,
        [
            "C:\\Windows\\Fonts\\times.ttf",
            "C:\\Windows\\Fonts\\timesbd.ttf",
            "C:\\Windows\\Fonts\\timesi.ttf",
            "C:\\Windows\\Fonts\\timesbi.ttf",
        ],
    ),
    (
        "Georgia",
        Family::Serif,
        [
            "C:\\Windows\\Fonts\\georgia.ttf",
            "C:\\Windows\\Fonts\\georgiab.ttf",
            "C:\\Windows\\Fonts\\georgiai.ttf",
            "C:\\Windows\\Fonts\\georgiaz.ttf",
        ],
    ),
];

#[cfg(not(any(target_os = "macos", windows)))]
const CANDIDATES: &[Candidate] = &[];

/// 1ファイルの大きさの上限。
const MAX_BYTES: u64 = 32 * 1024 * 1024;

fn candidates_found(list: &[Candidate]) -> Vec<SystemFont> {
    list.iter()
        .filter_map(|&(label, family, files)| {
            let files =
                files.map(|f| Some(PathBuf::from(f)).filter(|p| !f.is_empty() && p.is_file()));
            files[0].is_some().then_some(SystemFont {
                label,
                family,
                files,
            })
        })
        .collect()
}

/// この PC で使える OS のフォント（順序は決まっている）。
pub fn available() -> Vec<SystemFont> {
    candidates_found(CANDIDATES)
}

/// 元のフォントの名前（`BaseFont`）と記述子の Flags（Serif は 2 ビット目）から系統を推す。
pub fn family_of(base_font: &str, flags: i64) -> Family {
    let n = base_font.to_lowercase();
    let sans = ["sans", "gothic", "arial", "helvetica", "ゴシック", "gothic"]
        .iter()
        .any(|w| n.contains(w));
    let serif = [
        "mincho", "serif", "times", "georgia", "garamond", "minion", "palatino", "song", "ming",
        "明朝", "roman", "book",
    ]
    .iter()
    .any(|w| n.contains(w));
    if serif && !sans || (!sans && flags & 2 != 0) {
        Family::Serif
    } else {
        Family::Sans
    }
}

impl SystemFont {
    /// 太字・斜体に合うファイルの中身と、そのファイルが本当に太字・斜体かの（太字, 斜体）。
    /// 合うファイルが無ければ通常のファイル（太字・斜体は反映されない）。読めない・大きすぎる・TrueType でないときは `None`。
    pub fn load(&self, bold: bool, italic: bool) -> Option<(Vec<u8>, bool, bool)> {
        let i = usize::from(bold) + 2 * usize::from(italic);
        let (path, real) = match &self.files[i] {
            Some(p) => (p, (bold, italic)),
            None => (self.files[0].as_ref()?, (false, false)),
        };
        if std::fs::metadata(path).ok()?.len() > MAX_BYTES {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        bytes
            .starts_with(&[0, 1, 0, 0])
            .then_some((bytes, real.0, real.1))
    }

    /// PDF の PostScript 名に使える名前（英数字と `-`）。
    pub fn ps_name(&self, bold: bool, italic: bool) -> String {
        let base: String = self
            .label
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect();
        let base = if base.is_empty() {
            "System".to_string()
        } else {
            base
        };
        let suffix = match (bold, italic) {
            (false, false) => "Regular",
            (true, false) => "Bold",
            (false, true) => "Italic",
            (true, true) => "BoldItalic",
        };
        format!("{base}-{suffix}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn family_is_guessed_from_name_and_flags() {
        assert_eq!(family_of("ABCDEF+MS-Mincho", 0), Family::Serif);
        assert_eq!(family_of("TimesNewRomanPS-BoldMT", 0), Family::Serif);
        assert_eq!(family_of("Arial-BoldMT", 2), Family::Sans);
        assert_eq!(family_of("NotoSansCJKjp", 2), Family::Sans);
        assert_eq!(family_of("Unknown", 2), Family::Serif);
        assert_eq!(family_of("Unknown", 32), Family::Sans);
        assert_eq!(family_of("HiraginoSans-W3", 0), Family::Sans);
    }

    #[test]
    fn missing_files_are_not_candidates_and_names_are_safe() {
        let none: &[Candidate] = &[("X", Family::Serif, ["/nonexistent/a.ttf", "", "", ""])];
        assert!(candidates_found(none).is_empty());
        let f = SystemFont {
            label: "Times",
            family: Family::Serif,
            files: [None, None, None, None],
        };
        assert_eq!(f.ps_name(true, true), "Times-BoldItalic");
        assert!(f.load(false, false).is_none());
    }
}

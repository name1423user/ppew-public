//! ファイルを開いて資料モデルにする（package → 読み込み）。開く経路はここ1か所。
//! 画面（`main`）も計測（`bench-open`）もこの関数を使う。

use std::io::Read;
use std::path::{Path, PathBuf};

use ppew_core::display_list::DisplayList;
use ppew_core::layout::{FontSystem, layout_slide};
use ppew_core::model::{LoadWarning, LoadWarningKind, Presentation};
use ppew_core::package::{Limits, OpenError, Package, open_package_bytes};
use ppew_ooxml::LoadError;

/// CFB（複合ファイル）の先頭8バイト。.ppt はこの入れ物。
const CFB_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

fn has_ext(path: &Path, exts: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// .ppt（PowerPoint 97-2003）として読むか。中身が CFB なら .ppt。ただし .pptx 系の名前の CFB は
/// パスワード付きの OOXML なので、.pptx の側で読んで断る。
pub fn is_ppt(path: &Path, bytes: &[u8]) -> bool {
    bytes.starts_with(&CFB_MAGIC)
        && !has_ext(path, &["pptx", "pptm", "potx", "potm", "ppsx", "ppsm"])
}

/// 読み込み時の警告の知らせ（D-022。無ければ `None`）。資料の文字列は出さない。
/// 複数あるときは1件目と「ほか N 件」。
pub fn warnings_message(warnings: &[LoadWarning]) -> Option<String> {
    let first = warnings.first()?;
    let text = match (first.kind, first.slide) {
        (LoadWarningKind::BrokenNotes, Some(i)) => {
            format!(
                "スライド {} のノートが読めませんでした（壊れているか大きすぎます）",
                i + 1
            )
        }
        (LoadWarningKind::ExternalNotes, Some(i)) => format!(
            "スライド {} のノートは資料の外を指しているため読みませんでした",
            i + 1
        ),
        (LoadWarningKind::BrokenComments, Some(i)) => format!(
            "スライド {} のコメントが壊れているため表示できません（保存しても元のコメントはそのまま残ります）",
            i + 1
        ),
        (LoadWarningKind::BrokenComments, None) => {
            "コメントの作者情報が壊れているため表示できません（保存しても元のデータはそのまま残ります）"
                .to_string()
        }
        (LoadWarningKind::AnimationTruncated, Some(i)) => format!(
            "スライド {} のアニメーションが多すぎるため一部しか読めません（保存しても元のアニメーションはそのまま残ります）",
            i + 1
        ),
        (LoadWarningKind::BrokenDiagram, Some(i)) => format!(
            "スライド {} の SmartArt の一部が読めないため、図として表示できません（保存しても元のデータはそのまま残ります）",
            i + 1
        ),
        (LoadWarningKind::BrokenDiagram, None) => {
            "SmartArt の一部が読めないため、図として表示できないものがあります（保存しても元のデータはそのまま残ります）"
                .to_string()
        }
        (LoadWarningKind::TooManyShapes, _) => {
            "図形が多すぎるため一部しか読めませんでした（保存しても元のデータはそのまま残ります）"
                .to_string()
        }
        (LoadWarningKind::DuplicateSlide, _) => {
            "同じスライドを指す項目があるため、2つ目以降は読みませんでした（保存しても元の項目は残ります）"
                .to_string()
        }
        (LoadWarningKind::VerticalText, Some(i)) => format!(
            "スライド {} の縦書きの文字は横書きで表示しています（保存しても縦書きのままです）",
            i + 1
        ),
        _ => "資料の一部が壊れているため読めませんでした".to_string(),
    };
    Some(match warnings.len() - 1 {
        0 => text,
        n => format!("{text}（ほか {n} 件）"),
    })
}

/// パスワード付きの .pptx（SPEC 5章のエッジケース）の文言。
pub const MSG_ENCRYPTED: &str = "パスワード付きのファイルにはまだ対応していません";

/// 開けなかったときの画面の文言。.pptx の名前の CFB は暗号化された OOXML なので、
/// zip として読めない理由ではなく「パスワード付き」と伝える（先頭8バイトだけ読み直す）。
pub fn error_message(path: &Path, e: &LoadError) -> String {
    let mut head = [0u8; 8];
    let cfb = std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && head == CFB_MAGIC;
    if cfb && !is_ppt(path, &head) {
        MSG_ENCRYPTED.to_string()
    } else {
        e.to_string()
    }
}

/// パスから資料モデルを作る。2つ目は開いたパッケージ（保存で使う。.ppt は `None`）、
/// 3つ目は「.ppt として読んだか」（元の名前に上書き保存しない印）。
/// 失敗の `Display` が画面の文言（「このファイルは開けません（理由: …）」）。
pub fn load_presentation(path: &Path) -> Result<(Presentation, Option<Package>, bool), LoadError> {
    let limits = Limits::default();
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| {
            // 大きさを先に取り、読みながら伸ばして写し直さない。取れなければ伸ばしながら読む。
            let len = f
                .metadata()
                .map_or(0, |m| m.len().min(limits.max_total_size));
            let _ = bytes.try_reserve_exact(usize::try_from(len).map_or(0, |n| n + 1));
            f.take(limits.max_total_size.saturating_add(1))
                .read_to_end(&mut bytes)
        })
        .map_err(OpenError::Io)?;
    if is_ppt(path, &bytes) {
        if bytes.len() as u64 > limits.max_total_size {
            return Err(OpenError::TotalTooLarge.into());
        }
        return Ok((ppew_ooxml::load_ppt(&bytes)?, None, true));
    }
    let package = open_package_bytes(bytes, &limits)?;
    // 名前が .ppt の zip（.pptx を改名したもの）も、元の名前には書かない。
    Ok((
        ppew_ooxml::load_presentation(&package)?,
        Some(package),
        has_ext(path, &["ppt"]),
    ))
}

/// 保存先。.ppt を開いたときは上書きせず、.pptx の名前で別名保存を求める（AC-004）。
#[derive(Debug, PartialEq, Eq)]
pub enum SaveTarget {
    /// 開いたファイルにそのまま保存してよい（自動保存も可）。
    Overwrite(PathBuf),
    /// 別名保存の画面を出す。中身は初めに出す名前（拡張子を .pptx にしたもの）。自動保存はしない。
    SaveAs(PathBuf),
}

pub fn save_target(path: &Path, legacy: bool) -> SaveTarget {
    if legacy {
        SaveTarget::SaveAs(path.with_extension("pptx"))
    } else {
        SaveTarget::Overwrite(path.to_path_buf())
    }
}

/// 開いた直後に画面へ渡すもの。1枚目だけ配置済み、残りは後で配置する。
pub struct Opened {
    pub presentation: Presentation,
    /// 開いたパッケージ。保存（`ppew_ooxml::save_presentation`）は開いている間ずっとこれと、
    /// 読み込み直後の資料モデルを使う（D-015）。.ppt から読んだときは `None`。
    pub package: Option<Package>,
    pub fonts: FontSystem,
    /// 1枚目の描画命令。スライドが無ければ `None`。
    pub first: Option<DisplayList>,
    /// .ppt として開いた（保存は `save_target` で .pptx の別名保存になる）。
    pub legacy: bool,
}

/// 開いて1枚目だけ配置する（AC-001: 1枚目を最優先）。
pub fn open_first(path: &Path) -> Result<Opened, LoadError> {
    let (mut presentation, package, legacy) = load_presentation(path)?;
    let mut fonts = FontSystem::new();
    crate::text_editing::fit_table_rows(&mut presentation, &mut fonts);
    let first = presentation
        .shown_slide(0)
        .map(|s| layout_slide(&s, presentation.slide_size, &mut fonts));
    Ok(Opened {
        presentation,
        package,
        fonts,
        first,
        legacy,
    })
}

/// OS から渡された URL をパスにする（Sheets と共用で ppew-ui に移した）。
pub use ppew_ui::files::path_from_url;

/// コマンドライン引数（プログラム名を除く）を、開くパスと「すぐ発表を始めるか」（`--show`）に分ける。
/// Windows の関連づけ（`"ppew-slides.exe" "%1"`）も、Mac でターミナルから渡したパスもここを通る（AC-022）。
pub fn parse_args(args: impl IntoIterator<Item = std::ffi::OsString>) -> (Vec<PathBuf>, bool) {
    let mut present = false;
    let paths = args
        .into_iter()
        .filter(|a| {
            let show = a == "--show";
            present |= show;
            !show
        })
        .map(PathBuf::from)
        .collect();
    (paths, present)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_message() {
        let Err(e) = open_first(Path::new("/nonexistent/ppew/none.pptx")) else {
            panic!("開けてしまった");
        };
        assert_eq!(
            e.to_string(),
            "このファイルは開けません（理由: ファイルを読み込めません）"
        );
    }

    #[test]
    fn not_a_zip_message() {
        let dir = std::env::temp_dir().join(format!("ppew-slides-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("broken.pptx");
        std::fs::write(&p, b"not a zip").unwrap();
        let msg = open_first(&p).err().map(|e| e.to_string());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            msg.as_deref(),
            Some(
                "このファイルは開けません（理由: ファイルが壊れているか、対応していない形式です）"
            )
        );
    }

    #[test]
    fn encrypted_pptx_message() {
        let dir = std::env::temp_dir().join(format!("ppew-slides-enc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("locked.pptx");
        let mut bytes = CFB_MAGIC.to_vec();
        bytes.extend_from_slice(&[0; 504]);
        std::fs::write(&p, &bytes).unwrap();
        let e = open_first(&p).err().unwrap();
        assert_eq!(error_message(&p, &e), MSG_ENCRYPTED);
        // zip でも CFB でもないものは今までどおりの理由。
        let q = dir.join("broken.pptx");
        std::fs::write(&q, b"not a zip").unwrap();
        let e = open_first(&q).err().unwrap();
        assert_eq!(error_message(&q, &e), e.to_string());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name)
    }

    #[test]
    fn ppt_detection() {
        let cfb = [&CFB_MAGIC[..], b"rest"].concat();
        assert!(is_ppt(Path::new("a.ppt"), &cfb));
        assert!(is_ppt(Path::new("a"), &cfb));
        assert!(is_ppt(Path::new("a.PPT"), &cfb));
        assert!(!is_ppt(Path::new("a.pptx"), &cfb)); // パスワード付き .pptx
        assert!(!is_ppt(Path::new("a.ppt"), b"PK\x03\x04"));
    }

    #[test]
    fn ppt_opens_and_saves_as_pptx() {
        for name in ["basic.ppt", "charts.ppt", "fidelity.ppt"] {
            let path = fixture(name);
            let opened = open_first(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(opened.first.is_some(), "{name}");
            assert!(opened.legacy, "{name}");
            assert_eq!(
                save_target(&path, opened.legacy),
                SaveTarget::SaveAs(path.with_extension("pptx"))
            );
        }
        let pptx = fixture("basic.pptx");
        let opened = open_first(&pptx).unwrap();
        assert_eq!(
            save_target(&pptx, opened.legacy),
            SaveTarget::Overwrite(pptx)
        );
    }

    #[test]
    fn broken_ppt_message() {
        let dir = std::env::temp_dir().join(format!("ppew-slides-ppt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("broken.ppt");
        std::fs::write(&p, [&CFB_MAGIC[..], &[0; 100]].concat()).unwrap();
        let msg = open_first(&p).err().map(|e| e.to_string());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            msg.as_deref(),
            Some("このファイルは開けません（理由: PowerPoint 97-2003 の形式として読めません）")
        );
    }

    #[test]
    fn url_to_path() {
        assert_eq!(
            path_from_url("file:///Users/a/%E8%B3%87%E6%96%99%20A.pptx"),
            Some("/Users/a/資料 A.pptx".into())
        );
        assert_eq!(path_from_url("https://example.com/a.pptx"), None);
        assert_eq!(path_from_url("file:///a%2"), Some("/a%2".into()));
    }

    #[test]
    fn args_to_paths() {
        let args = ["C:\\Users\\a\\資料 A.pptx", "--show", "/b.ppt"].map(Into::into);
        assert_eq!(
            parse_args(args),
            (
                vec!["C:\\Users\\a\\資料 A.pptx".into(), "/b.ppt".into()],
                true
            )
        );
        assert_eq!(parse_args([]), (vec![], false));
    }

    #[test]
    fn warnings_message_texts() {
        let w = |kind, slide| LoadWarning { kind, slide };
        assert_eq!(warnings_message(&[]), None);
        assert_eq!(
            warnings_message(&[w(LoadWarningKind::AnimationTruncated, Some(4))]).as_deref(),
            Some(
                "スライド 5 のアニメーションが多すぎるため一部しか読めません（保存しても元のアニメーションはそのまま残ります）"
            )
        );
        assert_eq!(
            warnings_message(&[w(LoadWarningKind::BrokenNotes, Some(2))]).as_deref(),
            Some("スライド 3 のノートが読めませんでした（壊れているか大きすぎます）")
        );
        assert_eq!(
            warnings_message(&[w(LoadWarningKind::ExternalNotes, Some(0))]).as_deref(),
            Some("スライド 1 のノートは資料の外を指しているため読みませんでした")
        );
        assert_eq!(
            warnings_message(&[w(LoadWarningKind::BrokenComments, Some(1))]).as_deref(),
            Some(
                "スライド 2 のコメントが壊れているため表示できません（保存しても元のコメントはそのまま残ります）"
            )
        );
        assert_eq!(
            warnings_message(&[w(LoadWarningKind::BrokenComments, None)]).as_deref(),
            Some(
                "コメントの作者情報が壊れているため表示できません（保存しても元のデータはそのまま残ります）"
            )
        );
        assert_eq!(
            warnings_message(&[w(LoadWarningKind::BrokenNotes, None)]).as_deref(),
            Some("資料の一部が壊れているため読めませんでした")
        );
        assert_eq!(
            warnings_message(&[w(LoadWarningKind::BrokenDiagram, Some(6))]).as_deref(),
            Some(
                "スライド 7 の SmartArt の一部が読めないため、図として表示できません（保存しても元のデータはそのまま残ります）"
            )
        );
        assert_eq!(
            warnings_message(&[w(LoadWarningKind::BrokenDiagram, None)]).as_deref(),
            Some(
                "SmartArt の一部が読めないため、図として表示できないものがあります（保存しても元のデータはそのまま残ります）"
            )
        );
        assert_eq!(
            warnings_message(&[
                w(LoadWarningKind::ExternalNotes, Some(4)),
                w(LoadWarningKind::BrokenNotes, Some(1)),
                w(LoadWarningKind::BrokenNotes, None),
            ])
            .as_deref(),
            Some("スライド 5 のノートは資料の外を指しているため読みませんでした（ほか 2 件）")
        );
    }
}

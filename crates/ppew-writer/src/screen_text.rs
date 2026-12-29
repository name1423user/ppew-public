//! 画面監査の指摘（WR-ui4）の決まり。GPUI なし。開けなかったときの文言・状態欄の数・自動保存の可否・キーの行き先。

use std::path::Path;

use ppew_wml::model::{Align, Block, Document};

pub const MSG_PASSWORD: &str = "パスワード付きのファイルにはまだ対応していません。Word でパスワードを外して保存し直してから開いてください";
pub const MSG_UNSUPPORTED: &str = "この形式のファイルには対応していません。.docx・.docm・.doc・.rtf・.txt・.md のどれかを選んでください";
pub const MSG_BROKEN: &str = "このファイルは開けません（壊れているか、安全でない内容を含んでいます）。控えや別の保存先のファイルを開いてください";
pub const MSG_IO: &str = "ファイルを読み込めません。場所と権限を確かめて、もう一度開いてください";
pub const LOADING: &str = "読み込み中…";

const OLE_HEAD: [u8; 4] = [0xD0, 0xCF, 0x11, 0xE0];

fn ext(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

/// 開けなかったときの利用者向けの文。`head` はファイルの先頭の数バイト、`raw` は読み込みの失敗の文。
/// パスワード付き（暗号化された docx は OLE 形式で届く）・非対応形式・壊れた・読めないを分ける。
pub fn open_error_message(path: &Path, head: &[u8], raw: &str) -> String {
    let e = ext(path);
    let known = ["docx", "docm", "doc", "rtf", "txt", "md"].contains(&e.as_str());
    if matches!(e.as_str(), "docx" | "docm") && head.starts_with(&OLE_HEAD) {
        MSG_PASSWORD.into()
    } else if !known {
        MSG_UNSUPPORTED.into()
    } else if raw.contains("開けません") || raw.contains("壊れ") {
        MSG_BROKEN.into()
    } else {
        MSG_IO.into()
    }
}

/// 本文の文字数（表の中も数える）。
pub fn char_count(doc: &Document) -> usize {
    fn count(b: &Block) -> usize {
        match b {
            Block::Paragraph(p) => p.runs.iter().map(|r| r.text.chars().count()).sum(),
            Block::Table(t) => {
                let cells = t.rows.iter().flat_map(|r| r.cells.iter().flatten());
                cells.map(count).sum()
            }
            Block::Other(_) => 0,
        }
    }
    doc.body.iter().map(count).sum()
}

/// 題名の帯に出すファイル名。長すぎると右のボタンを押し出すので、拡張子の側を残して中を省く。
pub fn short_name(name: &str) -> String {
    const MAX: usize = 60;
    const TAIL: usize = 12;
    let n = name.chars().count();
    if n <= MAX {
        return name.to_string();
    }
    let head: String = name.chars().take(MAX - TAIL - 1).collect();
    let tail: String = name.chars().skip(n - TAIL).collect();
    format!("{head}…{tail}")
}

/// 3桁区切り。
pub fn group(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// 「3 / 12 ページ　4,321 文字」。`page` は 0 始まり。
pub fn page_and_chars(page: usize, total: usize, chars: usize) -> String {
    format!(
        "{} / {} ページ　{} 文字",
        page.min(total.saturating_sub(1)) + 1,
        total.max(1),
        group(chars)
    )
}

/// 自動保存してよいか。閲覧モードでは書かない（AC-033）。
pub fn autosave_allowed(reader_on: bool, md_confirmed: bool) -> bool {
    !reader_on && md_confirmed
}

/// 本文に焦点が無いとき、キーを本文の編集へ渡さない。Esc は本文へ焦点を戻す合図。
#[derive(Debug, PartialEq, Eq)]
pub enum OffBody {
    ReturnFocus,
    Swallow,
}

pub fn off_body_key(key: &str) -> OffBody {
    if key == "escape" {
        OffBody::ReturnFocus
    } else {
        OffBody::Swallow
    }
}

/// 書き出しに成功した時の一言。
pub fn exported(path: &std::path::Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    format!("書き出しました: {name}")
}

/// 1行の欄（検索・入力の帯・機能の検索）に打っている間の、⌘ 付きの編集キー。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineCombo {
    /// クリップボードの文字を欄に入れる。
    Paste,
    /// 欄で選んでいる文字を写す・切り取る。
    Copy,
    Cut,
    /// 欄の直しを戻す。
    Undo,
    /// 欄の文字をすべて選ぶ。
    SelectAll,
    /// 本文に効かせない（欄では何もしない）。
    Swallow,
    /// 保存・検索などはそのまま効く。
    Pass,
}

pub fn line_combo(key: &str) -> LineCombo {
    match key {
        "v" => LineCombo::Paste,
        "a" => LineCombo::SelectAll,
        "c" => LineCombo::Copy,
        "x" => LineCombo::Cut,
        "z" => LineCombo::Undo,
        "b" | "i" | "u" => LineCombo::Swallow,
        _ => LineCombo::Pass,
    }
}

/// Word と同じ揃えのキー（⌘ / Ctrl と一緒に押す）。
pub fn align_combo(key: &str) -> Option<Align> {
    match key {
        "l" => Some(Align::Left),
        "e" => Some(Align::Center),
        "r" => Some(Align::Right),
        "j" => Some(Align::Justify),
        _ => None,
    }
}

/// Tab・F6 の行き先。本文では Tab は文字（Word と同じ）で、F6 がボタンとの行き来（Sheets と同じ）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusKey {
    Next,
    Prev,
    Body,
    InsertTab,
    /// 本文の Shift+Tab は何もしない。
    Ignore,
}

/// `on_body` は本文に焦点がある、`typing` は本文に文字を打てる（起動画面・閲覧モードは false）。
pub fn focus_key(key: &str, shift: bool, on_body: bool, typing: bool) -> Option<FocusKey> {
    let step = if shift {
        FocusKey::Prev
    } else {
        FocusKey::Next
    };
    match key {
        "f6" if on_body => Some(step),
        "f6" => Some(FocusKey::Body),
        "tab" if !(on_body && typing) => Some(step),
        "tab" if shift => Some(FocusKey::Ignore),
        "tab" => Some(FocusKey::InsertTab),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn errors_are_told_apart() {
        let p = PathBuf::from;
        assert_eq!(
            open_error_message(&p("a.docx"), &OLE_HEAD, "x"),
            MSG_PASSWORD
        );
        assert_eq!(
            open_error_message(&p("a.DOCX"), b"PK\x03\x04", "壊れ"),
            MSG_BROKEN
        );
        assert_eq!(
            open_error_message(&p("a.pdf"), b"%PDF", "x"),
            MSG_UNSUPPORTED
        );
        assert_eq!(
            open_error_message(&p("a.docx"), b"PK", "No such file"),
            MSG_IO
        );
    }

    #[test]
    fn long_file_names_are_shortened() {
        assert_eq!(short_name("a.docx"), "a.docx");
        let long = format!("{}.docx", "あ".repeat(80));
        let s = short_name(&long);
        assert_eq!(s.chars().count(), 60);
        assert!(s.ends_with("あ.docx") && s.contains('…'));
    }

    #[test]
    fn counts_and_status() {
        assert_eq!(group(4321), "4,321");
        assert_eq!(group(12), "12");
        assert_eq!(group(1_000_000), "1,000,000");
        assert_eq!(page_and_chars(2, 12, 4321), "3 / 12 ページ　4,321 文字");
        assert_eq!(page_and_chars(99, 3, 0), "3 / 3 ページ　0 文字");
        assert_eq!(char_count(&Document::new_blank()), 0);
        let mut t = crate::text_input::TextInput::new_blank();
        t.insert("本文");
        t.edit_body(|e, _, _| crate::table_ui::insert_at(e, 1, 2, 2).map(|_| ()));
        t.enter_cell(1, crate::table_ui::TableSel { row: 1, col: 1 }, false);
        t.commit("セル");
        assert_eq!(char_count(t.editor().document()), 4);
    }

    #[test]
    fn reader_mode_never_autosaves() {
        assert!(!autosave_allowed(true, true));
        assert!(!autosave_allowed(false, false));
        assert!(autosave_allowed(false, true));
    }

    #[test]
    fn editing_keys_in_a_line_box_never_reach_the_body() {
        assert_eq!(line_combo("v"), LineCombo::Paste);
        assert_eq!(line_combo("a"), LineCombo::SelectAll);
        assert_eq!(line_combo("c"), LineCombo::Copy);
        assert_eq!(line_combo("x"), LineCombo::Cut);
        assert_eq!(line_combo("z"), LineCombo::Undo);
        for k in ["b", "i", "u"] {
            assert_eq!(line_combo(k), LineCombo::Swallow);
        }
        for k in ["s", "f", "h", "k", "o", "n", "r"] {
            assert_eq!(line_combo(k), LineCombo::Pass);
        }
    }

    #[test]
    fn tab_and_f6_move_focus() {
        use FocusKey::*;
        let k = |key, shift, body, typing| focus_key(key, shift, body, typing);
        assert_eq!(k("tab", false, true, true), Some(InsertTab));
        assert_eq!(k("tab", true, true, true), Some(Ignore));
        // ボタンの上・閲覧モード・起動画面では順に移る。
        assert_eq!(k("tab", false, false, true), Some(Next));
        assert_eq!(k("tab", true, false, true), Some(Prev));
        assert_eq!(k("tab", true, true, false), Some(Prev));
        assert_eq!(k("f6", false, true, true), Some(Next));
        assert_eq!(k("f6", true, true, true), Some(Prev));
        assert_eq!(k("f6", false, false, true), Some(Body));
        assert_eq!(k("enter", false, false, true), None);
    }

    #[test]
    fn off_body_keys() {
        assert_eq!(off_body_key("escape"), OffBody::ReturnFocus);
        assert_eq!(off_body_key("enter"), OffBody::Swallow);
    }
}

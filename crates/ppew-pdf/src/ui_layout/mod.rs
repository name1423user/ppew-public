//! 編集画面の配置の決まり（SPEC 9章、AC-029）。ウィンドウなしでテストできるよう純関数にしてある。

pub const LEFT_W: f32 = 232.0;
pub const RIGHT_W: f32 = 273.0;
/// 中央の上下にある帯の高さ（題名 38・道具 47×2・状態 29）。
const BARS_H: f32 = 161.0;
/// 閲覧モード（題名 38・閲覧の帯 43・状態 29）。
const READER_BARS_H: f32 = 110.0;

pub const START_OPEN: &str = "開く";
pub const START_OPEN_OTHER: &str = "別のファイルを開く";
pub const START_MERGE: &str = "結合";
/// 読み込み中の語（起動・しおり・添付で揃える）。
pub const LOADING_TEXT: &str = "読み込んでいます…";
/// ページ画像が来る前の白い矩形に出す印。
pub const PAGE_PLACEHOLDER: &str = "…";

/// どの入力の経路で扱うか（キーの扱い、中-1・中-2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyRoute {
    /// 入力欄のキーとして扱う。
    Field,
    /// ⌘系・矢印などの操作として扱う。
    Shortcut,
    /// 何もしない（打った文字や IME の邪魔をしない）。
    Ignore,
}

/// `ready`＝文書が開いている、`field_focused`＝いま入力欄に焦点がある（ボタンなどに移っていない）、
/// `cmd`＝⌘（Ctrl）が押されている。
pub fn route_key(ready: bool, field_focused: bool, cmd: bool) -> KeyRoute {
    if field_focused && !cmd {
        KeyRoute::Field
    } else if ready {
        KeyRoute::Shortcut
    } else {
        KeyRoute::Ignore
    }
}

/// 入力欄より先に決めるキー（Tab の移動と、ボタンを押すキー）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommonKey {
    /// Tab / Shift+Tab: 次・前へ。
    FocusNext,
    FocusPrev,
    /// ボタンに焦点がある間の Enter / Space（GPUI がボタンを押すので、ほかの操作に渡さない）。
    ButtonPress,
}

pub fn common_key(
    key: &str,
    cmd: bool,
    shift: bool,
    alt: bool,
    composing: bool,
    on_button: bool,
) -> Option<CommonKey> {
    if cmd || alt || composing {
        return None;
    }
    match key {
        "tab" if shift => Some(CommonKey::FocusPrev),
        "tab" => Some(CommonKey::FocusNext),
        "enter" | "space" if on_button => Some(CommonKey::ButtonPress),
        _ => None,
    }
}

/// どの画面でも（読み込み中・失敗でも）効くキー。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowKey {
    Close,
    Open,
}

pub fn window_key(key: &str, cmd: bool, shift: bool, alt: bool) -> Option<WindowKey> {
    if !cmd || shift || alt {
        return None;
    }
    match key {
        "q" | "w" => Some(WindowKey::Close),
        "o" => Some(WindowKey::Open),
        _ => None,
    }
}

/// 貼り付ける文字を欄に合わせる。1行の欄は改行を空白にし、末尾の改行と他の制御文字は落とす。
pub fn paste_text(s: &str, multiline: bool) -> String {
    let s = s.replace("\r\n", "\n").replace('\r', "\n");
    let s = if multiline {
        s
    } else {
        s.trim_end_matches('\n').replace(['\n', '\t'], " ")
    };
    s.chars()
        .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
        .collect()
}

/// 読み込み中・失敗の単純な画面（道具バーもパネルも出さない）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimpleScreen {
    pub text: &'static str,
    pub error: bool,
    pub close_button: bool,
    /// 「別のファイルを開く」（⌘O と同じ）。
    pub open_button: bool,
}

impl SimpleScreen {
    pub fn loading() -> Self {
        Self {
            text: LOADING_TEXT,
            error: false,
            close_button: true,
            open_button: false,
        }
    }
    pub fn failed(text: &'static str) -> Self {
        Self {
            text,
            error: true,
            close_button: true,
            open_button: true,
        }
    }
}

/// しおりと注釈の一覧が一度に出す行数。
pub const LIST_STEP: usize = 500;

/// 一覧の上限を超えた分の案内（超えていなければ None）。
pub fn more_note(total: usize, shown: usize) -> Option<String> {
    (total > shown).then(|| format!("ほかに {} 件あります", total - shown))
}

/// ウィンドウの題。開いているファイル名を出す。
pub fn window_title(path: Option<&std::path::Path>) -> String {
    match path.and_then(|p| p.file_name()) {
        Some(n) => format!("{} - PPEW PDF", n.to_string_lossy()),
        None => "PPEW PDF".to_owned(),
    }
}

/// 左パネルの中身の切り替え。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LeftTab {
    #[default]
    Pages,
    Outline,
    Attachments,
}

impl LeftTab {
    pub const ALL: [Self; 3] = [Self::Pages, Self::Outline, Self::Attachments];
    pub fn label(self) -> &'static str {
        match self {
            Self::Pages => "ページ一覧",
            Self::Outline => "しおり",
            Self::Attachments => "添付",
        }
    }
}

/// 左右の欄の開閉。初めは閉じていて、ボタンで開け閉めする（D-157）。
/// 閲覧モードでは道具バーと右の欄を隠す（SPEC 画面一覧3）。
#[derive(Debug, Default)]
pub struct Panels {
    pub left: bool,
    pub right: bool,
    pub reader: bool,
}

impl Panels {
    pub fn left_visible(&self) -> bool {
        self.left
    }
    pub fn right_visible(&self) -> bool {
        self.right && !self.reader
    }
    /// 窓の大きさから見た、中央の表示領域の大きさ。
    pub fn view(&self, width: f32, height: f32) -> (f32, f32) {
        let side = |on: bool, w: f32| if on { w } else { 0.0 };
        (
            (width - side(self.left_visible(), LEFT_W) - side(self.right_visible(), RIGHT_W))
                .max(100.0),
            (height - if self.reader { READER_BARS_H } else { BARS_H }).max(100.0),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_layout_panels_start_closed_and_reader_hides_right() {
        let mut p = Panels::default();
        assert!(!p.left_visible() && !p.right_visible());
        assert_eq!(p.view(1280.0, 800.0), (1280.0, 639.0));
        (p.left, p.right) = (true, true);
        assert_eq!(p.view(1280.0, 800.0), (775.0, 639.0));
        p.reader = true;
        assert!(p.left_visible() && !p.right_visible());
        assert_eq!(p.view(1280.0, 800.0), (1048.0, 690.0));
        assert_eq!(p.view(100.0, 100.0), (100.0, 100.0));
    }

    #[test]
    fn ui_layout_key_route() {
        // 文書が開いていないときは ⌘ 系を無視（パスワード欄の入力は欄のキー）
        assert_eq!(route_key(false, true, false), KeyRoute::Field);
        assert_eq!(route_key(false, true, true), KeyRoute::Ignore);
        assert_eq!(route_key(false, false, true), KeyRoute::Ignore);
        assert_eq!(route_key(false, false, false), KeyRoute::Ignore);
        // ボタンに焦点が移ったら欄のキーにしない
        assert_eq!(route_key(true, false, false), KeyRoute::Shortcut);
        assert_eq!(route_key(true, true, false), KeyRoute::Field);
        assert_eq!(route_key(true, true, true), KeyRoute::Shortcut);
    }

    #[test]
    fn ui_layout_window_key_and_paste() {
        assert_eq!(window_key("w", true, false, false), Some(WindowKey::Close));
        assert_eq!(window_key("o", true, false, false), Some(WindowKey::Open));
        assert_eq!(window_key("o", false, false, false), None);
        assert_eq!(window_key("w", true, true, false), None);
        assert_eq!(paste_text("a\r\nb\n", false), "a b");
        assert_eq!(paste_text("a\r\nb\u{7}", true), "a\nb");
    }

    #[test]
    fn ui_layout_common_key() {
        let k = |key, cmd, shift, composing, on_button| {
            common_key(key, cmd, shift, false, composing, on_button)
        };
        assert_eq!(
            k("tab", false, false, false, false),
            Some(CommonKey::FocusNext)
        );
        assert_eq!(
            k("tab", false, true, false, true),
            Some(CommonKey::FocusPrev)
        );
        assert_eq!(k("tab", true, false, false, false), None);
        assert_eq!(k("tab", false, false, true, false), None);
        assert_eq!(
            k("enter", false, false, false, true),
            Some(CommonKey::ButtonPress)
        );
        assert_eq!(
            k("space", false, false, false, true),
            Some(CommonKey::ButtonPress)
        );
        assert_eq!(k("enter", false, false, false, false), None);
    }

    #[test]
    fn ui_layout_simple_screens() {
        let l = SimpleScreen::loading();
        assert!(!l.error && l.close_button && !l.open_button);
        assert_eq!(l.text, LOADING_TEXT);
        assert_eq!(
            crate::navigation::OutlineState::Loading.notice(),
            Some(LOADING_TEXT)
        );
        assert!(!PAGE_PLACEHOLDER.is_empty() && START_OPEN_OTHER != START_OPEN);
        let f = SimpleScreen::failed("x");
        assert!(f.error && f.close_button && f.open_button && f.text == "x");
    }

    #[test]
    fn ui_layout_more_note_and_title() {
        assert_eq!(more_note(500, 500), None);
        assert_eq!(more_note(501, 500).as_deref(), Some("ほかに 1 件あります"));
        assert_eq!(window_title(None), "PPEW PDF");
        assert_eq!(
            window_title(Some(std::path::Path::new("/a/b.pdf"))),
            "b.pdf - PPEW PDF"
        );
    }

    #[test]
    fn ui_layout_left_tabs_listed() {
        assert_eq!(LeftTab::ALL[0], LeftTab::default());
        assert_eq!(LeftTab::ALL[2].label(), "添付");
    }
}

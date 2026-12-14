//! 編集画面の配置の決まり（SPEC 9章、AC-029）。ウィンドウなしでテストできるよう純関数にしてある。

/// この幅以上なら3列すべてを出す。未満なら左右のパネルを畳む。
pub const WIDE_MIN: f32 = 1280.0;
pub const TOOLBAR_H: f32 = 40.0;
pub const LEFT_W: f32 = 200.0;
pub const RIGHT_W: f32 = 280.0;

/// 道具バーの並び（SPEC 5章・9章）。
pub const TOOLS: [&str; 7] = ["注釈", "フォーム", "署名", "ページ", "文字", "OCR", "閲覧"];

/// コマンド検索の案内（Mac は ⌘、それ以外は Ctrl）。
pub const SEARCH_HINT: &str = if cfg!(target_os = "macos") {
    "⌘K 機能を検索"
} else {
    "Ctrl+K 機能を検索"
};

pub const START_OPEN: &str = "開く";
pub const START_MERGE: &str = "結合";
pub const RECENT_EMPTY: &str = "最近のファイルはありません";

/// 左パネルの中身の切り替え。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LeftTab {
    #[default]
    Pages,
    Outline,
    Search,
    Attachments,
}

impl LeftTab {
    pub const ALL: [Self; 4] = [Self::Pages, Self::Outline, Self::Search, Self::Attachments];
    pub fn label(self) -> &'static str {
        match self {
            Self::Pages => "ページ一覧",
            Self::Outline => "しおり",
            Self::Search => "検索",
            Self::Attachments => "添付",
        }
    }
}

/// 左右パネルの開閉。広い幅では常に出し、狭い幅では既定で畳んでボタンで開ける。
/// 閲覧モードでは道具バーと右パネルを隠す（SPEC 画面一覧3）。
#[derive(Debug, Default)]
pub struct Panels {
    left_narrow: bool,
    right_narrow: bool,
    pub reader: bool,
}

impl Panels {
    /// 幅 `width` で開閉の状態を整える。広い幅に戻ったら狭いときに開いた状態は忘れる。
    pub fn fit(&mut self, width: f32) {
        if width >= WIDE_MIN {
            self.left_narrow = false;
            self.right_narrow = false;
        }
    }
    pub fn left_visible(&self, width: f32) -> bool {
        width >= WIDE_MIN || self.left_narrow
    }
    pub fn right_visible(&self, width: f32) -> bool {
        !self.reader && (width >= WIDE_MIN || self.right_narrow)
    }
    pub fn toolbar_visible(&self) -> bool {
        !self.reader
    }
    /// 開閉ボタンを出すか（狭い幅のときだけ）。
    pub fn has_toggle(width: f32) -> bool {
        width < WIDE_MIN
    }
    pub fn toggle_left(&mut self) {
        self.left_narrow = !self.left_narrow;
    }
    pub fn toggle_right(&mut self) {
        self.right_narrow = !self.right_narrow;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_layout_wide_shows_three_columns() {
        let p = Panels::default();
        assert!(p.left_visible(1280.0) && p.right_visible(1280.0));
        assert!(!Panels::has_toggle(1280.0));
    }

    #[test]
    fn ui_layout_narrow_collapses_both_sides() {
        let mut p = Panels::default();
        assert!(!p.left_visible(1279.0) && !p.right_visible(1279.0));
        assert!(Panels::has_toggle(1279.0));
        p.toggle_left();
        assert!(p.left_visible(1000.0) && !p.right_visible(1000.0));
        p.toggle_right();
        assert!(p.right_visible(1000.0));
        p.toggle_left();
        assert!(!p.left_visible(1000.0));
    }

    #[test]
    fn ui_layout_widening_resets_narrow_state() {
        let mut p = Panels::default();
        p.toggle_left();
        p.fit(1400.0);
        assert!(!p.left_visible(1000.0));
    }

    #[test]
    fn ui_layout_reader_hides_toolbar_and_right() {
        let p = Panels {
            reader: true,
            ..Default::default()
        };
        assert!(!p.toolbar_visible() && !p.right_visible(1600.0));
        assert!(p.left_visible(1600.0));
    }

    #[test]
    fn ui_layout_left_tabs_listed() {
        assert_eq!(LeftTab::ALL[0], LeftTab::default());
        assert_eq!(LeftTab::ALL[2].label(), "検索");
    }

    #[test]
    fn ui_layout_toolbar_order() {
        assert_eq!(TOOLS[0], "注釈");
        assert_eq!(TOOLS[6], "閲覧");
    }
}

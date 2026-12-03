//! レイアウト A（定番3列）の寸法と、右パネルを畳む決まり（SPEC 9章、AC-031）。

/// この幅以上なら3列すべてを出す。未満なら右パネルを畳む。
pub const WIDE_MIN: f32 = 1280.0;
pub const TOOLBAR_H: f32 = 40.0;
pub const SLIDE_LIST_W: f32 = 200.0;
pub const RIGHT_PANEL_W: f32 = 280.0;
/// スライド一覧の1行の高さ（番号とサムネイル）。
pub const THUMB_ROW_H: f32 = 112.0;

/// 道具バーの左側（作る物）と右側（書き出し・発表）。SPEC 5章の並び。
pub const TOOLS_CREATE: [&str; 5] = [TOOL_TEXT, TOOL_SHAPE, TOOL_IMAGE, TOOL_TABLE, TOOL_CHART];
pub const TOOLS_OUTPUT: [&str; 3] = [TOOL_PDF, TOOL_SHOW, TOOL_READER];

pub const TOOL_TEXT: &str = "文字";
pub const TOOL_SHAPE: &str = "図形";
pub const TOOL_IMAGE: &str = "画像";
pub const TOOL_TABLE: &str = "表";
pub const TOOL_CHART: &str = "グラフ";

/// PDF に書き出す道具。
pub const TOOL_PDF: &str = "PDF";
/// スライドショーを始める道具。
pub const TOOL_SHOW: &str = "発表";
/// 閲覧モードに切り替える道具（AC-032）。
pub const TOOL_READER: &str = "閲覧";

/// スライド一覧の上の操作（M3-T08）。
pub const SLIDE_ADD: &str = "追加";
pub const SLIDE_DUPLICATE: &str = "複製";
pub const SLIDE_DELETE: &str = "削除";

/// コマンド検索の案内（Mac は ⌘、それ以外は Ctrl）。
pub const SEARCH_HINT: &str = if cfg!(target_os = "macos") {
    "⌘K 機能を検索"
} else {
    "Ctrl+K 機能を検索"
};

/// 右パネルの開閉。広い幅では常に出し、狭い幅では既定で畳んでボタンで開ける。
#[derive(Debug, Default)]
pub struct RightPanel {
    opened_narrow: bool,
}

impl RightPanel {
    /// 幅 `width` で右パネルを出すか。広い幅に戻ったら、狭いときに開いた状態は忘れる
    /// （次に狭くなったら畳んだ状態から始める）。
    pub fn visible(&mut self, width: f32) -> bool {
        if width >= WIDE_MIN {
            self.opened_narrow = false;
            true
        } else {
            self.opened_narrow
        }
    }

    /// 開閉ボタンを出すか（狭い幅のときだけ）。
    pub fn has_toggle(width: f32) -> bool {
        width < WIDE_MIN
    }

    pub fn toggle(&mut self) {
        self.opened_narrow = !self.opened_narrow;
    }

    /// 狭い幅でも開く（コマンド検索から右パネルの欄に移るとき）。
    pub fn open(&mut self) {
        self.opened_narrow = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_layout_wide_shows_three_columns() {
        let mut p = RightPanel::default();
        assert!(p.visible(1280.0));
        assert!(p.visible(1600.0));
        assert!(!RightPanel::has_toggle(1280.0));
    }

    #[test]
    fn ui_layout_narrow_collapses_and_button_opens() {
        let mut p = RightPanel::default();
        assert!(!p.visible(1279.0));
        assert!(RightPanel::has_toggle(1279.0));
        p.toggle();
        assert!(p.visible(1200.0));
        p.toggle();
        assert!(!p.visible(1200.0));
        p.open();
        p.open();
        assert!(p.visible(1200.0));
    }

    #[test]
    fn ui_layout_widening_resets_narrow_state() {
        let mut p = RightPanel::default();
        p.toggle();
        assert!(p.visible(1000.0));
        assert!(p.visible(1400.0));
        assert!(!p.visible(1000.0));
    }
}

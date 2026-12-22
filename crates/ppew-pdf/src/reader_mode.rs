//! 閲覧モードの決まり（PD-M2-6、AC-024、SPEC:136, 221）。ウィンドウなしでテストできる純粋な形。
//! 切り替えは状態の反転だけで、ページの再描画・キャッシュの破棄をしない（100ms 以内は実機で計測）。

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// 開いた直後。
    #[default]
    Edit,
    Reader,
    /// 保存している間。編集は受け付けない（保存中の編集は保存した内容に入らず消えるため）。
    Saving,
}

/// コマンド検索に出す名前。
pub const COMMAND_NAME: &str = "閲覧モードの切り替え";

impl Mode {
    pub fn from_reader(reader: bool) -> Self {
        if reader { Self::Reader } else { Self::Edit }
    }
    pub fn toggled(self) -> Self {
        match self {
            Self::Edit => Self::Reader,
            Self::Reader => Self::Edit,
            Self::Saving => Self::Saving,
        }
    }
    pub fn is_reader(self) -> bool {
        self == Self::Reader
    }
    #[allow(dead_code)] // 同上
    /// 編集・注釈・フォーム・署名などの道具を受け付けるか。
    pub fn allows_edit(self) -> bool {
        self == Self::Edit
    }
    #[allow(dead_code)] // 同上
    /// 保存（自動保存を含む）を受け付けるか。閲覧中は変更がないので止める。
    pub fn allows_save(self) -> bool {
        self == Self::Edit
    }
}

/// ⌘⇧R（Mac）/ Ctrl+Shift+R。`cmd` は `modifiers.secondary()`。
pub fn is_toggle_shortcut(cmd: bool, shift: bool, key: &str) -> bool {
    cmd && shift && key.eq_ignore_ascii_case("r")
}

#[cfg(test)]
mod reader_mode_tests {
    use super::*;

    #[test]
    fn reader_mode_starts_in_edit() {
        let m = Mode::default();
        assert!(!m.is_reader() && m.allows_edit() && m.allows_save());
    }

    #[test]
    fn reader_mode_round_trip() {
        let m = Mode::default().toggled();
        assert!(m.is_reader());
        assert_eq!(m.toggled(), Mode::Edit);
    }

    #[test]
    fn reader_mode_refuses_edit_and_save() {
        let m = Mode::Reader;
        assert!(!m.allows_edit() && !m.allows_save());
    }

    #[test]
    fn reader_mode_shortcut() {
        assert!(is_toggle_shortcut(true, true, "r"));
        assert!(is_toggle_shortcut(true, true, "R"));
        assert!(!is_toggle_shortcut(true, false, "r"));
        assert!(!is_toggle_shortcut(false, true, "r"));
        assert!(!is_toggle_shortcut(true, true, "f"));
    }

    #[test]
    fn reader_mode_hides_toolbar_and_right_panel() {
        let p = crate::ui_layout::Panels {
            right: true,
            reader: Mode::Reader.is_reader(),
            ..Default::default()
        };
        assert!(!p.right_visible());
    }
}

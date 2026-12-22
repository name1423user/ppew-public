//! 編集画面の寸法と、左右の欄を畳む決まり（GPUI なし、WR-M2-6a、SPEC 9章）。

/// この幅以上なら見出し一覧と右パネルを常に出す。未満なら畳む。
pub const WIDE_MIN: f32 = 1280.0;
pub const TOOLBAR_H: f32 = 40.0;
pub const STATUS_H: f32 = 24.0;
pub const OUTLINE_W: f32 = 220.0;
pub const RIGHT_W: f32 = 280.0;
/// ページの右の吹き出し（コメント）の余白。
pub const BALLOON_W: f32 = 48.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panes {
    pub outline: bool,
    pub right: bool,
}

/// 幅 `width` での左右の欄。広ければ両方出し、狭ければ利用者が開いた欄（`*_open`）だけ出す。
/// 閲覧モード（`reader`）は幅によらず見出し一覧だけ（AC-033）。
pub fn panes(width: f32, outline_open: bool, right_open: bool, reader: bool) -> Panes {
    if reader {
        Panes {
            outline: true,
            right: false,
        }
    } else if width >= WIDE_MIN {
        Panes {
            outline: true,
            right: true,
        }
    } else {
        Panes {
            outline: outline_open,
            right: right_open,
        }
    }
}

/// 「見出し」「書式」のボタンを出すか（広い幅と閲覧モードでは押しても変わらない）。
pub fn has_pane_toggles(width: f32, reader: bool) -> bool {
    !reader && width < WIDE_MIN
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_below_1280() {
        let all = Panes {
            outline: true,
            right: true,
        };
        assert_eq!(panes(1280.0, false, false, false), all);
        assert_eq!(
            panes(1279.0, false, false, false),
            Panes {
                outline: false,
                right: false
            }
        );
        assert_eq!(
            panes(800.0, true, false, false),
            Panes {
                outline: true,
                right: false
            }
        );
    }

    #[test]
    fn reader_mode_hides_right_pane_at_any_width() {
        for width in [800.0, 1920.0] {
            let p = panes(width, false, true, true);
            assert!(p.outline && !p.right, "{width}");
            assert!(!has_pane_toggles(width, true));
        }
        assert!(has_pane_toggles(1279.0, false));
        assert!(!has_pane_toggles(1280.0, false));
    }
}

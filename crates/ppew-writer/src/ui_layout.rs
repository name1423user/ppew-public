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
pub fn panes(width: f32, outline_open: bool, right_open: bool) -> Panes {
    if width >= WIDE_MIN {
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

#[cfg(test)]
mod ui_layout {
    use super::*;

    #[test]
    fn folds_below_1280() {
        let all = Panes {
            outline: true,
            right: true,
        };
        assert_eq!(panes(1280.0, false, false), all);
        assert_eq!(
            panes(1279.0, false, false),
            Panes {
                outline: false,
                right: false
            }
        );
        assert_eq!(
            panes(800.0, true, false),
            Panes {
                outline: true,
                right: false
            }
        );
    }
}

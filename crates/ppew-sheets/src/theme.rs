//! ダーク固定の配色（SPEC 9章）。共通の色は ppew_ui::theme（D-041）、ここには表にしか無い色だけを置く。

use gpui::Rgba;
pub use ppew_ui::theme::*;

/// 地と文字の色の数値（セルの既定の色。ppew_ui::theme の BACKGROUND・TEXT と同じ値。テストで確かめる）。
pub const BACKGROUND_HEX: u32 = 0x151413;
pub const TEXT_HEX: u32 = 0xefebe6;

/// セルの格子線。
pub const GRID_LINE: Rgba = rgb(0x3a3d41);
/// 選択中のセルの枠。
pub const SELECT_BORDER: Rgba = SHEETS.accent;
/// コピー・切り取りの範囲の点線（選択の枠と同じ色）。
pub const COPY_MARK: u32 = 0x74c493;
/// オートフィルのつまみ（選択の枠と同じ色）。
pub const FILL_HANDLE: u32 = 0x74c493;
/// オートフィルのドラッグ中の埋める範囲の枠（灰色。Excel と同じく選択の枠と分ける）。
pub const FILL_MARK: u32 = 0x9aa0a6;
/// 枠の固定の境目の線（格子線より明るい灰色。Excel と同じく目立たせる）。
pub const FREEZE_LINE: u32 = 0x80868b;
/// 未対応の関数のセルの角の印（橙。地の上で目立ち、選択の色・つまみと分ける）。
pub const UNSUPPORTED_MARK: u32 = 0xe8a33d;
/// 範囲選択の塗り・選んだ見出し。
pub const SELECT_FILL: Rgba = SHEETS.tint;
/// 数式バー・入力欄のカーソルの線（ACCENT は地の上で 2.6:1 と薄い。セルの中は文字の色で描く）。
pub const CARET: Rgba = TEXT;
/// 描けないグラフの枠（白地に灰色の文字。4.5:1 以上をテストで確かめる）。
pub const CHART_FRAME_BG: u32 = 0xffffff;
pub const CHART_FRAME_TEXT: u32 = 0x5f6368;
pub const CHART_FRAME_LINE: u32 = 0xa0a0a0;

/// 選んだ範囲のセルの地: 元の色にアプリの色を 2 割重ねる（塗りのあるセルでも元の色が分かる）。
pub fn selected_bg(base: u32) -> u32 {
    let channel = |shift: u32| {
        let (b, a) = ((base >> shift) & 0xff, (COPY_MARK >> shift) & 0xff);
        ((b * 4 + a) / 5) << shift
    };
    channel(16) | channel(8) | channel(0)
}

// gpui::rgb は const fn ではないので、定数用に同じ変換を持つ。
pub const fn rgb(hex: u32) -> Rgba {
    Rgba {
        r: ((hex >> 16) & 0xff) as f32 / 255.0,
        g: ((hex >> 8) & 0xff) as f32 / 255.0,
        b: (hex & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_splits_channels() {
        let c = rgb(0x4d8fe8);
        assert_eq!(
            (c.r, c.g, c.b, c.a),
            (77.0 / 255.0, 143.0 / 255.0, 232.0 / 255.0, 1.0)
        );
        assert_eq!(rgb(0x4d8fe8), gpui::rgb(0x4d8fe8));
    }

    /// WCAG 2.x のコントラスト比（ppew_ui::theme のテストと同じ式。共通化候補）。
    fn contrast(a: Rgba, b: Rgba) -> f32 {
        let lum = |c: Rgba| {
            let f = |x: f32| {
                if x <= 0.04045 {
                    x / 12.92
                } else {
                    ((x + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
        };
        let (a, b) = (lum(a), lum(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// カーソル・編集中の枠・閲覧モードの印・描けないグラフの文字は 4.5:1 以上（ui-review 指摘14・15）。
    #[test]
    fn theme_caret_and_chart_frame_contrast() {
        for (name, fg, bg) in [
            ("CARET/BACKGROUND", CARET, BACKGROUND),
            ("CARET/PANEL", CARET, PANEL),
            ("SELECT_BORDER/BACKGROUND", SELECT_BORDER, BACKGROUND),
            // 選択中の行・列の見出しの文字。
            ("TEXT/SELECT_FILL", TEXT, SELECT_FILL),
            (
                "CHART_FRAME_TEXT/BG",
                rgb(CHART_FRAME_TEXT),
                rgb(CHART_FRAME_BG),
            ),
        ] {
            let r = contrast(fg, bg);
            assert!(r >= 4.5, "{name}: {r:.2}");
        }
        // 右パネルの入力欄の枠（PANEL の上）は文字でないので 3:1 以上（WCAG 1.4.11）。
        assert!(contrast(SELECT_BORDER, PANEL) >= 3.0);
        // 前の色は足りなかった（式の確かめ）。
        assert!(contrast(ACCENT, BACKGROUND) < 4.5);
        assert!(contrast(rgb(0xa0a0a0), rgb(0xffffff)) < 4.5);
        assert!((contrast(rgb(0xffffff), rgb(0)) - 21.0).abs() < 0.01);
    }

    #[test]
    fn selection_keeps_the_cell_fill_visible() {
        assert_eq!(selected_bg(0x000000), 0x17271d);
        assert_ne!(selected_bg(0xff0000), selected_bg(0x0000ff));
        assert_ne!(selected_bg(0xffffff), 0xffffff);
    }

    #[test]
    fn hex_matches_shared_theme() {
        assert_eq!(rgb(COPY_MARK), SELECT_BORDER);
        assert_eq!(rgb(FILL_HANDLE), SELECT_BORDER);
        assert_eq!(rgb(BACKGROUND_HEX), BACKGROUND);
        assert_eq!(rgb(TEXT_HEX), TEXT);
    }
}

//! ダーク固定の配色（SPEC 9章）。スライド自体の色には使わない。

// gpui::rgb は const fn ではないので、定数用に同じ変換を持つ。
use gpui::Rgba;

pub const BACKGROUND: Rgba = rgb_const(0x1e1f22);
/// 地の色（BACKGROUND・PANEL）の上で 4.5:1 以上（PANEL 上 5.03:1、BACKGROUND 上 6.00:1。テストで確かめる）。
pub const TEXT_MUTED: Rgba = rgb_const(0x9a9ca2);
pub const TEXT: Rgba = rgb_const(0xdfe1e5);
/// 道具バー・スライド一覧・右パネルの地（中央より一段明るい）。
pub const PANEL: Rgba = rgb_const(0x2b2d30);
pub const BORDER: Rgba = rgb_const(0x393b40);
pub const HOVER: Rgba = rgb_const(0x3c3f45);
/// 選択中のスライド・主ボタン。上に TEXT を置いて 4.83:1（テストで確かめる）。
pub const ACCENT: Rgba = rgb_const(0x285bbd);
/// キーボードで選んだボタンの枠。
pub const FOCUS: Rgba = TEXT;
pub const ERROR: Rgba = rgb_const(0xf2777a);

/// 薄い文字の色。地が HOVER（`highlighted`）のときは 4.5:1 に足りないので TEXT。
pub fn muted_on(highlighted: bool) -> Rgba {
    if highlighted { TEXT } else { TEXT_MUTED }
}

const fn rgb_const(hex: u32) -> Rgba {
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

    /// WCAG 2.x の相対輝度。
    fn luminance(c: Rgba) -> f32 {
        let f = |x: f32| {
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
    }

    fn contrast(a: Rgba, b: Rgba) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// 文字と地の組み合わせは 4.5:1 以上（WCAG AA、通常の文字）。
    #[test]
    fn theme_contrast_at_least_4_5() {
        for (name, fg, bg) in [
            ("TEXT/ACCENT", TEXT, ACCENT),
            ("TEXT_MUTED/PANEL", TEXT_MUTED, PANEL),
            ("TEXT_MUTED/BACKGROUND", TEXT_MUTED, BACKGROUND),
            ("TEXT/PANEL", TEXT, PANEL),
            ("TEXT/HOVER", TEXT, HOVER),
            ("ERROR/PANEL", ERROR, PANEL),
        ] {
            let r = contrast(fg, bg);
            assert!(r >= 4.5, "{name}: {r:.2}");
        }
        // 白と黒は 21:1（計算の確かめ）。
        assert!((contrast(rgb_const(0xffffff), rgb_const(0)) - 21.0).abs() < 0.01);
    }

    #[test]
    fn muted_text_stays_readable_on_hover() {
        assert!(contrast(muted_on(false), PANEL) >= 4.5);
        assert!(contrast(muted_on(true), HOVER) >= 4.5);
        // TEXT_MUTED のままだと足りない（約3.8:1）。
        assert!(contrast(TEXT_MUTED, HOVER) < 4.5);
    }

    #[test]
    fn rgb_const_matches_gpui_rgb() {
        assert_eq!(rgb_const(0x1e1f22), gpui::rgb(0x1e1f22));
        assert_eq!(rgb_const(0xffffff), gpui::rgb(0xffffff));
    }
}

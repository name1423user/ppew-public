//! ダーク固定の配色（SPEC 9章）。スライド自体の色には使わない。

// gpui::rgb は const fn ではないので、定数用に同じ変換を持つ。
use gpui::Rgba;

/// 画面の書体。同梱の Noto Sans JP は可変フォントで、GPUI は軸を指定できず既定の Thin だけになるので使わない。
pub const UI_FONT: &str = if cfg!(target_os = "windows") {
    "Yu Gothic UI"
} else {
    "Hiragino Sans"
};

// 値の正は docs/UI-DESIGN.md。
/// 中央の地・入力欄の地（desk）。
pub const BACKGROUND: Rgba = rgb_const(0x151413);
/// 題名の帯・道具バー・左右の欄・状態の帯。
pub const PANEL: Rgba = rgb_const(0x1f1d1c);
/// 浮いた面（メニュー・通知の帯・ふつうのボタン）。
pub const RAISE: Rgba = rgb_const(0x2a2826);
pub const HOVER: Rgba = rgb_const(0x363330);
/// 区切りの線・入力欄の枠（line）。
pub const BORDER: Rgba = rgb_const(0x35322f);
/// 見えないと困る枠（色見本・検索の窓）。
pub const EDGE: Rgba = rgb_const(0x77706a);
pub const TEXT: Rgba = rgb_const(0xefebe6);
pub const TEXT_MUTED: Rgba = rgb_const(0xaaa39b);
pub const ERROR: Rgba = rgb_const(0xff7a80);
pub const WARN: Rgba = rgb_const(0xe9c558);
pub const OK: Rgba = rgb_const(0x8fc7a0);
/// アプリの色の上に置く文字。
pub const INK: Rgba = rgb_const(0x171311);

/// アプリの色（accent）と薄い地（tint、選んだ物）。共通の部品には引数で渡す。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppColor {
    pub accent: Rgba,
    pub tint: Rgba,
}

const fn app_color(accent: u32, tint: u32) -> AppColor {
    AppColor {
        accent: rgb_const(accent),
        tint: rgb_const(tint),
    }
}

pub const SLIDES: AppColor = app_color(0xf29a68, 0x3f2c22);
pub const SHEETS: AppColor = app_color(0x74c493, 0x22372b);
pub const WRITER: AppColor = app_color(0x86b2f5, 0x25324a);
pub const PDF: AppColor = app_color(0xcba0ee, 0x392c46);

/// 古い画面の青。新しい画面では使わない。UI-2〜5 で消す。
pub const ACCENT: Rgba = rgb_const(0x285bbd);
/// キーボードで選んだボタンの枠（アプリの色を渡さない部品）。
pub const FOCUS: Rgba = TEXT;

/// 薄い文字の色。選んだ行・乗った行（`highlighted`）は TEXT で目立たせる。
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
        let mut pairs = vec![("TEXT/ACCENT".to_string(), TEXT, ACCENT)];
        for (bg_name, bg) in [
            ("desk", BACKGROUND),
            ("panel", PANEL),
            ("raise", RAISE),
            ("hover", HOVER),
        ] {
            pairs.push((format!("TEXT/{bg_name}"), TEXT, bg));
            pairs.push((format!("TEXT_MUTED/{bg_name}"), TEXT_MUTED, bg));
        }
        for (app_name, app) in [
            ("slides", SLIDES),
            ("sheets", SHEETS),
            ("writer", WRITER),
            ("pdf", PDF),
        ] {
            pairs.push((format!("TEXT/{app_name} tint"), TEXT, app.tint));
            pairs.push((format!("{app_name}/tint"), app.accent, app.tint));
            pairs.push((format!("{app_name}/panel"), app.accent, PANEL));
            pairs.push((format!("INK/{app_name}"), INK, app.accent));
        }
        for (name, fg) in [("ERROR", ERROR), ("WARN", WARN), ("OK", OK)] {
            pairs.push((format!("{name}/panel"), fg, PANEL));
            pairs.push((format!("{name}/raise"), fg, RAISE));
        }
        for (name, fg, bg) in pairs {
            let r = contrast(fg, bg);
            assert!(r >= 4.5, "{name}: {r:.2}");
        }
        // 白と黒は 21:1（計算の確かめ）。
        assert!((contrast(rgb_const(0xffffff), rgb_const(0)) - 21.0).abs() < 0.01);
    }

    #[test]
    fn muted_on_picks_text_when_highlighted() {
        assert_eq!(muted_on(false), TEXT_MUTED);
        assert_eq!(muted_on(true), TEXT);
    }

    #[test]
    fn rgb_const_matches_gpui_rgb() {
        assert_eq!(rgb_const(0x1e1f22), gpui::rgb(0x1e1f22));
        assert_eq!(rgb_const(0xffffff), gpui::rgb(0xffffff));
    }
}

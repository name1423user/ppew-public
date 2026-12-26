//! 編集画面の紙の倍率と、左右の欄の開け閉めの記録（GPUI なし、SPEC 9章・docs/UI-DESIGN.md）。

use std::path::Path;

/// 紙の左右に空ける幅の合計（px）。
pub const SIDE_GAP: f32 = 96.0;
/// 幅に合わせるときの倍率の下限と上限（1.0 は 96dpi）。
pub const FIT_MIN: f32 = 0.5;
pub const FIT_MAX: f32 = 1.04;
/// 左の見出しの一覧と右の欄の幅（px）。
pub const OUTLINE_W: f32 = 217.0;
/// 表・画像の帯の高さ（px）。
pub const OBJECT_BAR_H: f32 = 40.0;
pub const RIGHT_W: f32 = 273.0;

/// 空いた幅 `room` に `pages` 枚（幅 `page_w` px、間 `gap`）が入る倍率。
pub fn fit_scale(room: f32, page_w: f32, pages: usize, gap: f32) -> f32 {
    let n = pages.max(1) as f32;
    ((room - SIDE_GAP - gap * (n - 1.0)) / (page_w * n)).clamp(FIT_MIN, FIT_MAX)
}

/// 右の欄の見出し。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideTab {
    Para,
    Page,
}

/// 左右の欄の開け閉め。始めは両方閉じ、次に開いたときも覚えている。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Panels {
    pub outline: bool,
    pub side: Option<SideTab>,
}

/// 実際に出す欄。閲覧モードは見出しの一覧だけ（AC-033）。
pub fn visible(p: Panels, reader: bool) -> Panels {
    if reader {
        Panels {
            outline: true,
            side: None,
        }
    } else {
        p
    }
}

const FILE: &str = "panels.txt";

pub fn parse(text: &str) -> Panels {
    let mut p = Panels::default();
    for line in text.lines() {
        match line.trim() {
            "outline" => p.outline = true,
            "para" => p.side = Some(SideTab::Para),
            "page" => p.side = Some(SideTab::Page),
            _ => {}
        }
    }
    p
}

pub fn serialize(p: Panels) -> String {
    let side = match p.side {
        Some(SideTab::Para) => "para\n",
        Some(SideTab::Page) => "page\n",
        None => "",
    };
    format!("{}{side}", if p.outline { "outline\n" } else { "" })
}

// mutants: untested — 本物の設定フォルダを読む入口（parse でテスト済み）
pub fn load() -> Panels {
    dir().map_or_else(Panels::default, |d| load_from(&d))
}

fn load_from(dir: &Path) -> Panels {
    std::fs::read_to_string(dir.join(FILE))
        .map(|t| parse(&t))
        .unwrap_or_default()
}

// mutants: untested — 本物の設定フォルダに書く入口
pub fn save(p: Panels) {
    if let Some(d) = dir()
        && let Err(e) = std::fs::create_dir_all(&d)
            .and_then(|()| ppew_ui::files::replace_file(&d.join(FILE), serialize(p).as_bytes()))
    {
        eprintln!("欄の開け閉めを記録できませんでした: {e}");
    }
}

fn dir() -> Option<std::path::PathBuf> {
    crate::recent::app_dir_with(crate::recent::env)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_scale_fills_the_room_within_limits() {
        assert_eq!(fit_scale(1440.0, 800.0, 1, 16.0), FIT_MAX);
        assert_eq!(fit_scale(896.0, 1000.0, 1, 16.0), 0.8);
        assert_eq!(fit_scale(1112.0, 1000.0, 2, 16.0), 0.5);
        assert_eq!(fit_scale(100.0, 800.0, 1, 16.0), FIT_MIN);
    }

    #[test]
    fn reader_mode_shows_only_the_outline() {
        let open = Panels {
            outline: false,
            side: Some(SideTab::Para),
        };
        let shown = visible(open, true);
        assert!(shown.outline && shown.side.is_none());
        assert_eq!(visible(open, false), open);
    }

    #[test]
    fn panels_start_closed_and_round_trip() {
        assert_eq!(parse(""), Panels::default());
        for p in [
            Panels::default(),
            Panels {
                outline: true,
                side: Some(SideTab::Page),
            },
            Panels {
                outline: false,
                side: Some(SideTab::Para),
            },
        ] {
            assert_eq!(parse(&serialize(p)), p);
        }
    }
}

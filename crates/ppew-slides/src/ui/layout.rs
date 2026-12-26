//! 編集画面の寸法と、左の一覧・右の欄の開け閉め（SPEC 9章、AC-031、docs/UI-DESIGN.md）。

use std::path::Path;

/// この幅以上なら開いた欄をそのまま出す。未満なら右の欄は畳んで始め、ボタンで開ける（AC-031）。
pub const WIDE_MIN: f32 = 1280.0;
pub const SLIDE_LIST_W: f32 = 200.0;
/// `ppew_ui::side::panel` の幅。
pub const RIGHT_PANEL_W: f32 = 273.0;
/// スライド一覧の1行の高さ（番号とサムネイル）。
pub const THUMB_ROW_H: f32 = 112.0;

/// 右の欄の見出し。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideTab {
    Format,
    Motion,
    Comments,
}

/// 欄の開け閉め。スライド一覧は始めから開き、ノートと右の欄は閉じて始める（D-157）。次に開いたときも覚えている。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panels {
    pub list: bool,
    pub side: Option<SideTab>,
    pub notes: bool,
    /// 狭い幅で開いた（記録しない）。
    opened_narrow: bool,
}

impl Default for Panels {
    fn default() -> Self {
        Self {
            list: true,
            side: None,
            notes: false,
            opened_narrow: false,
        }
    }
}

impl Panels {
    /// 幅 `width` で出す右の欄。広い幅に戻ったら、狭いときに開いた状態は忘れる。
    pub fn shown(&mut self, width: f32) -> Option<SideTab> {
        if width >= WIDE_MIN {
            self.opened_narrow = false;
            self.side
        } else {
            self.side.filter(|_| self.opened_narrow)
        }
    }

    /// `tab` を開く（狭い幅でも出す）。
    pub fn open(&mut self, tab: SideTab) {
        self.side = Some(tab);
        self.opened_narrow = true;
    }

    pub fn close(&mut self) {
        self.side = None;
    }

    /// 右の欄のボタン: 出ていれば閉じ、出ていなければ開く。
    pub fn toggle(&mut self, width: f32) {
        if self.shown(width).is_some() {
            self.close();
        } else {
            self.open(self.side.unwrap_or(SideTab::Format));
        }
    }
}

const FILE: &str = "panels.txt";

pub fn parse(text: &str) -> Panels {
    let mut p = Panels::default();
    for line in text.lines() {
        match line.trim() {
            "no-list" => p.list = false,
            "notes" => p.notes = true,
            "format" => p.side = Some(SideTab::Format),
            "motion" => p.side = Some(SideTab::Motion),
            "comments" => p.side = Some(SideTab::Comments),
            _ => {}
        }
    }
    p
}

pub fn serialize(p: Panels) -> String {
    let side = match p.side {
        Some(SideTab::Format) => "format\n",
        Some(SideTab::Motion) => "motion\n",
        Some(SideTab::Comments) => "comments\n",
        None => "",
    };
    let list = if p.list { "" } else { "no-list\n" };
    let notes = if p.notes { "notes\n" } else { "" };
    format!("{list}{notes}{side}")
}

pub fn load_from(dir: &Path) -> Panels {
    std::fs::read_to_string(dir.join(FILE))
        .map(|t| parse(&t))
        .unwrap_or_default()
}

// mutants: untested — 本物の設定フォルダを読む入口（load_from・parse でテスト済み）
pub fn load() -> Panels {
    super::recent::app_dir().map_or_else(Panels::default, |d| load_from(&d))
}

// mutants: untested — 本物の設定フォルダに書く入口
pub fn save(p: Panels) {
    if let Some(d) = super::recent::app_dir()
        && let Err(e) = std::fs::create_dir_all(&d)
            .and_then(|()| ppew_ui::files::replace_file(&d.join(FILE), serialize(p).as_bytes()))
    {
        eprintln!("欄の開け閉めを記録できませんでした: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_layout_side_starts_closed_and_is_remembered() {
        assert_eq!(parse(""), Panels::default());
        let d = Panels::default();
        assert!(d.list && !d.notes && d.side.is_none());
        for side in [
            None,
            Some(SideTab::Format),
            Some(SideTab::Motion),
            Some(SideTab::Comments),
        ] {
            for (list, notes) in [(true, false), (false, true), (true, true), (false, false)] {
                let p = Panels {
                    list,
                    side,
                    notes,
                    ..Panels::default()
                };
                assert_eq!(parse(&serialize(p)), p);
            }
        }
        assert_eq!(load_from(Path::new("/nonexistent")), Panels::default());
    }

    #[test]
    fn ui_layout_narrow_collapses_and_button_opens() {
        let mut p = parse("format\n");
        assert_eq!(p.shown(1280.0), Some(SideTab::Format));
        assert_eq!(p.shown(1279.0), None, "覚えていても狭い幅では畳む");
        p.toggle(1279.0);
        assert_eq!(p.shown(1100.0), Some(SideTab::Format));
        p.toggle(1100.0);
        assert_eq!(p.shown(1100.0), None);
        p.open(SideTab::Motion);
        assert_eq!(p.shown(1100.0), Some(SideTab::Motion));
    }

    #[test]
    fn ui_layout_widening_resets_narrow_state() {
        let mut p = Panels::default();
        p.toggle(1000.0);
        assert_eq!(p.shown(1000.0), Some(SideTab::Format));
        assert_eq!(p.shown(1400.0), Some(SideTab::Format));
        assert_eq!(p.shown(1000.0), None);
    }
}

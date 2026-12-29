//! PPEW の各アプリ（Slides・Sheets・Writer・PDF）で共用する GPUI の画面部品（D-041）。
//!
//! GPUI に依存する部品だけをここに置く。ppew-core・ppew-ooxml は GPUI に依存させない（CLAUDE.md 3章）。
//! 部品は2つ目のアプリが要るときに Slides から移す（SH-M3-0b）。いまは描画命令の描画（canvas）・配色・ボタン・1行の入力・右パネルの小部品・コマンド検索・通知バー、
//! 新しい画面の部品（icon・shell・side・menu・dialog・start、D-156。panel は古い画面用）。
//! 例外として `files`（自動保存の控え・外での変更の見張り・差し替えの保存）は GPUI に依存しないが、
//! 画面のあるアプリだけが使うのでここに置く（SH-M5-3）。
#![cfg_attr(test, allow(clippy::disallowed_methods))]

pub mod a11y;
pub mod about;
pub mod app_menu;
mod backup_store;
pub mod button;
pub mod canvas;
pub mod command_palette;
pub mod crash;
pub mod dialog;
pub mod drafts;
pub mod files;
pub mod icon;
pub mod line_input;
pub mod link;
pub mod menu;
pub mod mirror;
pub mod notice;
pub mod panel;
pub mod print;
pub mod quick;
pub mod shell;
pub mod side;
pub mod start;
pub mod theme;
pub mod versions;

/// 作りかけの新しい画面を出すか（環境変数 `PPEW_UI_PREVIEW=1`）。
pub fn ui_preview() -> bool {
    std::env::var_os("PPEW_UI_PREVIEW").is_some_and(|v| v == "1")
}

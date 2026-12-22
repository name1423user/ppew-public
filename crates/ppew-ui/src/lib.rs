//! PPEW の各アプリ（Slides・Sheets・Writer・PDF）で共用する GPUI の画面部品（D-041）。
//!
//! GPUI に依存する部品だけをここに置く。ppew-core・ppew-ooxml は GPUI に依存させない（CLAUDE.md 3章）。
//! 部品は2つ目のアプリが要るときに Slides から移す（SH-M3-0b）。いまは描画命令の描画（canvas）・配色・ボタン・1行の入力・右パネルの小部品・コマンド検索・通知バー、
//! 新しい画面の部品（icon・shell・side、D-156。panel は古い画面用）。
//! 例外として `files`（自動保存の控え・外での変更の見張り・差し替えの保存）は GPUI に依存しないが、
//! 画面のあるアプリだけが使うのでここに置く（SH-M5-3）。

pub mod button;
pub mod canvas;
pub mod command_palette;
pub mod crash;
pub mod files;
pub mod icon;
pub mod line_input;
pub mod link;
pub mod notice;
pub mod panel;
pub mod shell;
pub mod side;
pub mod theme;

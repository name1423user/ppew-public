//! PPEW 共通部品。パッケージ読み込み・資料モデル・文字配置・描画命令・PDF を持つ（中身は M1 から）。
//! GPUI に依存しない（CLAUDE.md 3章）。
#![cfg_attr(test, allow(clippy::disallowed_methods))]

pub mod chart;
pub mod clip_table;
pub mod display_list;
pub mod edit;
pub mod fsio;
pub mod image;
pub mod layout;
pub mod links;
mod metafile;
pub mod model;
pub mod pdf;
pub mod search;
pub mod table_grid;

pub mod package;

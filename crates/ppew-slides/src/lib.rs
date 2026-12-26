//! PPEW Slides の画面以外でも使う部分（開く・描画命令を描く）。`main` と `bench-open` が共用する。
#![cfg_attr(test, allow(clippy::disallowed_methods))]

pub mod animation_panel;
pub mod autosave;
pub use ppew_ui::canvas;
pub mod command_palette;
pub mod comments_panel;
pub mod connector;
pub mod external;
pub mod find_replace;
pub mod insert;
pub mod inspector;
pub mod link;
pub mod linked;
pub mod media_backend;
pub mod media_playback;
pub mod notes_pane;
pub mod open;
pub mod practice;
pub mod preflight;
pub mod reader;
pub mod selection_transform;
pub mod slide_ops;
pub mod slideshow;
pub mod text_editing;
pub mod tidy;
pub mod ui;

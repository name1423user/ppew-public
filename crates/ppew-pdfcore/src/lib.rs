//! PPEW PDF の読み込み・描画・注釈・フォーム・署名・保存。GPUI に依存しない。
#![cfg_attr(test, allow(clippy::disallowed_methods))]

pub mod actions;
pub mod attachments;
pub mod edit;
pub mod font_embed;
pub mod form;
pub mod link_dest;
pub mod load;
pub mod merge_split;
pub mod model;
pub mod outline;
pub mod pages;
pub mod preflight;
pub mod render;
pub mod save;
pub mod search;
pub mod sign;
pub mod snapshot;
pub mod system_fonts;
pub mod table_source;
pub mod text_edit;
pub mod text_layer;
pub mod text_refs;

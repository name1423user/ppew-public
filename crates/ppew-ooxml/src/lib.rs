//! OOXML の往復保存と .ppt の読み込み。GPUI に依存しない。
//!
//! 人からもらったファイルは必ず `ppew_core::package` で検査してから渡す（AC-023〜025）。
#![cfg_attr(test, allow(clippy::disallowed_methods))]

mod chart;
mod error;
mod pml;
mod ppt;
mod raw;
mod save;
mod save_pml;
mod xml;

pub use chart::{
    SeriesRefs, chart_part_changes, read_chart_part, set_chart_value, set_chart_x_value,
};
pub use error::{ChartEditError, LoadError, SaveError};
pub use pml::load_presentation;
pub use ppt::load_ppt;
pub use save::{
    PartChanges, save_unchanged, save_unchanged_to_vec, save_with_changes,
    save_with_changes_to_vec, save_with_parts_to_vec,
};
pub use save_pml::{
    load_links, save_presentation, save_presentation_linked, save_presentation_new,
    save_presentation_new_to_vec, save_presentation_to_vec, save_presentation_with,
};

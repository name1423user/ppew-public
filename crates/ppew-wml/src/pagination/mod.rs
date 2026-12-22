//! ページ割り（SPEC 4章 POC-001）。段落を parley で行に分け（`lines`）、
//! 行の高さからページに積む（`pages`）。単位はすべて pt。
//! 文書モデルはまだ段落の書式（行間・前後の間隔・インデント等）を持たないので、
//! 書式は `ParaFormat` で渡す。
mod caret;
mod faces;
mod lines;
mod pages;
mod sections;

pub use caret::CaretMap;
pub use faces::{face_data, use_system_fonts};
pub use lines::{
    Float, Fonts, GlyphLayout, GlyphRun, LineGlyphs, LineSpacing, ParaFormat, ParaLines,
    bundled_font_data, layout_glyphs, layout_glyphs_around, layout_runs,
};
pub(crate) use lines::{layout_kept, parse_color};
pub use pages::{
    Block, Note, Page, Placement, RowItem, figure_block, paginate, paginate_from,
    paginate_with_notes,
};
pub use sections::{LaidPage, SectionFlow, paginate_sections};

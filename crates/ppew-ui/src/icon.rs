//! モックアップのアイコン（16×16・線 1.4・端と角は丸、1本のパス）とアプリの印。
//! モックアップの定義から機械的に作った。GPUI の svg は1色で塗るので、色は `text_color` で決める。

use gpui::{Div, Rgba, Svg, div, prelude::*, px, svg};

use crate::theme::{self, AppColor};

macro_rules! line {
    ($d:literal) => {
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d=""##,
            $d,
            r##""/></svg>"##
        )
    };
}

macro_rules! layer {
    ($body:literal) => {
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32" fill="none">"##,
            $body,
            "</svg>"
        )
    };
}

pub const TEXT: &str = line!("M3 4V3h10v1M8 3v10M6 13h4");
pub const SHAPE: &str = line!("M2.5 2.5h7v7h-7zM13.5 10a3.5 3.5 0 1 1-7 0a3.5 3.5 0 0 1 7 0z");
pub const IMAGE: &str = line!("M2 3h12v10H2zM2 11l3.5-3.5L9 11l2-2l3 3M10.7 5.8a.9.9 0 1 0 .01 0");
pub const TABLE: &str = line!("M2 3h12v10H2zM2 6.4h12M2 9.7h12M6.5 3v10");
pub const CHART: &str = line!("M2.5 13.5h11M4.5 11V7.5M8 11V3M11.5 11V5.5");
pub const PDF: &str = line!("M9 2H4v12h8V5zM9 2v3h3M8 7.5v4M6.3 10L8 11.7L9.7 10");
pub const PLAY: &str = line!("M5 3l8 5l-8 5z");
pub const SEARCH: &str = line!("M11.5 7a4.5 4.5 0 1 1-9 0a4.5 4.5 0 0 1 9 0zM10.4 10.4L14 14");
pub const UNDO: &str = line!("M5.5 3L2.5 6l3 3M2.5 6H10a3.5 3.5 0 0 1 0 7H6");
pub const REDO: &str = line!("M10.5 3l3 3l-3 3M13.5 6H6a3.5 3.5 0 0 0 0 7h4");
pub const EYE: &str = line!(
    "M1.5 8S4 3.5 8 3.5S14.5 8 14.5 8S12 12.5 8 12.5S1.5 8 1.5 8zM10 8a2 2 0 1 1-4 0a2 2 0 0 1 4 0z"
);
pub const PEN: &str = line!("M3 13l.6-2.8L11 2.8l2.2 2.2l-7.4 7.4zM9.6 4.2l2.2 2.2");
pub const PLUS: &str = line!("M8 3v10M3 8h10");
pub const MINUS: &str = line!("M3 8h10");
pub const CLOSE: &str = line!("M4 4l8 8M12 4l-8 8");
pub const DOWN: &str = line!("M4.5 6.5L8 10l3.5-3.5");
pub const RIGHT: &str = line!("M6.5 4.5L10 8l-3.5 3.5");
pub const LEFT: &str = line!("M9.5 4.5L6 8l3.5 3.5");
pub const UP: &str = line!("M4.5 9.5L8 6l3.5 3.5");
pub const CHECK: &str = line!("M3 8.5L6.5 12L13 4.5");
pub const BOLD: &str = line!("M5 3h3.7a2.4 2.4 0 0 1 0 4.8H5zM5 7.8h4.3a2.6 2.6 0 0 1 0 5.2H5z");
pub const ITALIC: &str = line!("M7 3h5M4 13h5M9.7 3L6.3 13");
pub const UNDERLINE: &str = line!("M4.5 2.5V7a3.5 3.5 0 0 0 7 0V2.5M3.5 13.5h9");
pub const STRIKE: &str = line!(
    "M2.5 8h11M11 4.7C10.6 3.5 9.5 3 8 3C6.3 3 5 3.8 5 5.2C5 6.5 6 7.2 8 8c2 .7 3.2 1.4 3.2 2.8C11.2 12.2 9.8 13 8 13s-3-.6-3.3-2"
);
pub const BULLETS: &str = line!("M6 4h8M6 8h8M6 12h8M2.5 4h.01M2.5 8h.01M2.5 12h.01");
pub const NUMBERS: &str = line!("M6.5 4h7.5M6.5 8h7.5M6.5 12h7.5M2 3l1-.6V6M2 9.8h1.8L2 12.2h2");
pub const ALIGN_LEFT: &str = line!("M2 3.5h12M2 6.5h8M2 9.5h12M2 12.5h6");
pub const ALIGN_CENTER: &str = line!("M2 3.5h12M4 6.5h8M2 9.5h12M5 12.5h6");
pub const ALIGN_RIGHT: &str = line!("M2 3.5h12M6 6.5h8M2 9.5h12M8 12.5h6");
pub const ALIGN_JUSTIFY: &str = line!("M2 3.5h12M2 6.5h12M2 9.5h12M2 12.5h12");
pub const COMMENT: &str = line!("M2 3h12v8H7.5L4.5 13.5V11H2z");
pub const HISTORY: &str = line!("M3 3.2V6h2.8M3.2 6A5.5 5.5 0 1 1 2.5 8.5M8 5v3.3l2.3 1.4");
pub const TOC: &str = line!("M2 3.5h7M2 8h7M2 12.5h7M12 3.5h2M12 8h2M12 12.5h2");
pub const NOTE: &str = line!("M2 3h12M2 6h7M12 6v5M12 6l1.5 0M2 9h7M2 12h5");
pub const FORMAT: &str = line!("M8 3L4 13M8 3l4 10M5.4 9.5h5.2");
pub const SORT: &str = line!("M5 3v10M5 13l-2.5-2.5M5 13l2.5-2.5M9 4h5M9 8h3.5M9 12h2");
pub const FILTER: &str = line!("M2 3h12L9.5 8.5V13L6.5 11.5V8.5z");
pub const PIVOT: &str = line!("M2 2.5h12v11H2zM2 6h12M6 2.5v11M9 11.5l2.5-2.5M11.5 11V9h-2");
pub const SUM: &str = line!("M12 5V3H4l4 5l-4 5h8v-2");
pub const FREEZE: &str = line!("M2 2.5h12v11H2zM2 6h12M6 2.5v11M2 4.3h4");
pub const BORDER: &str = line!("M2.5 2.5h11v11h-11zM8 2.5v11M2.5 8h11");
pub const FILL: &str = line!(
    "M7.5 2L2.5 7l5 5l5-5zM2.5 7h10M14 10.5c-.8 1.1-1.2 1.7-1.2 2.2a1.2 1.2 0 0 0 2.4 0c0-.5-.4-1.1-1.2-2.2z"
);
pub const MARKER: &str = line!("M3 13.5h10M5 10.5l-.5-2l6-6l2.5 2.5l-6 6z");
pub const HAND: &str = line!("M2 11C4 5 6 4 6.5 6S4 12 6 12s3-6 5-6s0 5 3 4");
pub const STICKY: &str = line!("M2.5 2.5h11v7l-4 4h-7zM13.5 9.5h-4v4");
pub const SQUARE: &str = line!("M3 3h10v10H3z");
pub const CIRCLE: &str = line!("M13.5 8a5.5 5.5 0 1 1-11 0a5.5 5.5 0 0 1 11 0z");
pub const LINE_SEGMENT: &str = line!("M3 13L13 3");
pub const ARROW: &str = line!("M3 13L13 3M7 3h6v6");
pub const STAMP: &str = line!(
    "M3 13.5h10M4 11h8V9.5L9.5 8.5C9 7 10.5 6 10.5 4.5a2.5 2.5 0 0 0-5 0C5.5 6 7 7 6.5 8.5L4 9.5z"
);
pub const FORM: &str = line!("M2 3h12v4H2zM2 10h7M2 13h4M4.5 4.3v1.4");
pub const SIGN: &str = line!("M2 13.5h12M3 10c2-1 5-6 4-7S4.5 6 6 9s3-1 3.5 0s1.5 1 4 0");
pub const PAGES: &str = line!("M5 2h8v10H5zM3 4.5V14h8");
pub const OCR: &str =
    line!("M2 5V2.5h2.5M11.5 2.5H14V5M14 11v2.5h-2.5M4.5 13.5H2V11M5 6V5h6v1M8 5v6M7 11h2");
pub const CURSOR: &str = line!("M4 2.5l8.5 5l-3.8 1l-1.8 3.7z");
pub const ROTATE: &str = line!("M13 3v3.2H9.8M13 6A5.3 5.3 0 1 0 13.3 9");
pub const TRASH: &str = line!("M2.5 4h11M6 4V2.5h4V4M4 4l.700 9.5h6.6L12 4");
pub const COPY: &str = line!("M5.5 5.5h8v8h-8zM3.5 10.5h-1v-8h8v1");
pub const LOCK: &str = line!("M3.5 7h9v6.5h-9zM5.5 7V5a2.5 2.5 0 0 1 5 0v2");
pub const SHIELD: &str = line!("M8 2l5 2v4c0 3-2.2 5-5 6c-2.8-1-5-3-5-6V4zM5.8 8l1.7 1.7L10.5 6.5");
pub const WARNING: &str = line!("M8 2.5L14.5 13.5h-13zM8 6.5v3.5M8 11.8v.01");
pub const ERROR: &str = line!("M14 8A6 6 0 1 1 2 8a6 6 0 0 1 12 0zM6 6l4 4M10 6l-4 4");
pub const INFO: &str = line!("M14 8A6 6 0 1 1 2 8a6 6 0 0 1 12 0zM8 7.3V11M8 5v.01");
pub const CLIP: &str =
    line!("M12.5 7.5L7.5 12.5a2.8 2.8 0 0 1-4-4l5.5-5.5a1.9 1.9 0 0 1 2.7 2.7L6.5 11");
pub const SPARKLE: &str =
    line!("M3 12.5a5 5 0 0 1 5-5a5 5 0 0 0 5-5M3 6h3M4.5 4.5v3M10 12h3M11.5 10.5v3");
pub const SPLIT: &str = line!("M2.5 3h4v10h-4zM9.5 3h4v10h-4z");
pub const MERGE: &str = line!("M3 2.5v3L8 9v4.5M13 2.5v3L8 9M6 11.5l2 2l2-2");
pub const OPEN: &str = line!("M2 12.5V3.5h4L7.5 5H13v2M2 12.5L4 7h10.5L12.5 12.5z");
pub const PANEL_RIGHT: &str = line!("M2 3h12v10H2zM10 3v10");
pub const PANEL_LEFT: &str = line!("M2 3h12v10H2zM6 3v10");
pub const DOTS: &str = line!("M4 8h.01M8 8h.01M12 8h.01");
pub const BOOK: &str = line!(
    "M8 4C6.5 3 4.5 2.7 2 3v9.5c2.5-.3 4.5 0 6 1c1.5-1 3.5-1.3 6-1V3c-2.5-.3-4.5 0-6 1zM8 4v9.5"
);
pub const SCROLL: &str = line!("M3.5 2h9v5h-9zM3.5 9.5h9V14M3.5 9.5V14");
pub const LINK: &str = line!(
    "M6.5 9.5l3-3M7 4.5l1.5-1.5a2.8 2.8 0 0 1 4 4L11 8.5M9 11.5L7.5 13a2.8 2.8 0 0 1-4-4L5 7.5"
);
pub const CLOCK: &str = line!("M14 8A6 6 0 1 1 2 8a6 6 0 0 1 12 0zM8 4.5V8l2.5 1.5");
pub const SAVE: &str = line!("M2.5 2.5h8.5l2.5 2.5v8.5h-11zM5 2.5v3.5h5V2.5M5 13.5V9.5h6v4");
pub const REPLACE: &str = line!("M2.5 5h9M9 2.5L11.5 5L9 7.5M13.5 11h-9M7 8.5L4.5 11L7 13.5");
pub const COLUMN: &str = line!("M2.5 3h4.5v10H2.5zM9 3h4.5v10H9z");
pub const RULE: &str = line!("M2 3h12v4H2zM2 10h12v3H2zM5 3v4");
pub const SCREEN: &str = line!("M2 3h12v8H2zM5.5 13.5h5M8 11v2.5");
pub const TIMER: &str = line!("M8 5.5V9M6 1.8h4M13 9a5 5 0 1 1-10 0a5 5 0 0 1 10 0z");
pub const SAVE_FAILED: &str = line!("M8 3v6M8 12.5v.01");
pub const SAVING: &str = line!("M8 5v3.3l2.3 1.4M14 8A6 6 0 1 1 2 8a6 6 0 0 1 12 0z");

/// `size` px の正方形のアイコン。
pub fn icon(data: &'static str, size: f32, color: Rgba) -> Svg {
    svg()
        .data(data.as_bytes())
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// アプリの印: 角を折った紙（Slides は横長）＋そのアプリの形。
pub struct Mark {
    paper: &'static str,
    fold: &'static str,
    glyph: &'static str,
    color: AppColor,
}

pub const SLIDES_MARK: Mark = Mark {
    paper: layer!(r##"<path d="M2 6h22l6 6v14H2z" fill="#000"/>"##),
    fold: layer!(r##"<path d="M24 6v6h6z" fill="#000"/>"##),
    glyph: layer!(r##"<path d="M8 22v-5M13 22v-9M18 22v-6" stroke="#000" stroke-width="3"/>"##),
    color: theme::SLIDES,
};
pub const SHEETS_MARK: Mark = Mark {
    paper: layer!(r##"<path d="M5 2h16l6 6v22H5z" fill="#000"/>"##),
    fold: layer!(r##"<path d="M21 2v6h6z" fill="#000"/>"##),
    glyph: layer!(
        r##"<path d="M9.5 14h13M9.5 19.5h13M9.5 25h13M16 14v11" stroke="#000" stroke-width="2.2"/>"##
    ),
    color: theme::SHEETS,
};
pub const WRITER_MARK: Mark = Mark {
    paper: layer!(r##"<path d="M5 2h16l6 6v22H5z" fill="#000"/>"##),
    fold: layer!(r##"<path d="M21 2v6h6z" fill="#000"/>"##),
    glyph: layer!(r##"<path d="M10 13h12M10 18.5h12M10 24h7" stroke="#000" stroke-width="2.6"/>"##),
    color: theme::WRITER,
};
pub const PDF_MARK: Mark = Mark {
    paper: layer!(r##"<path d="M5 2h16l6 6v22H5z" fill="#000"/>"##),
    fold: layer!(r##"<path d="M21 2v6h6z" fill="#000"/>"##),
    glyph: layer!(
        r##"<path d="M9.5 23c4-2 7-10 5-11s-3 5 0 8.5s4-1.5 5-.5s1.5 1 3 .5" stroke="#000" stroke-width="2.3" fill="none" stroke-linecap="round"/>"##
    ),
    color: theme::PDF,
};

/// 色の違う3枚を重ねて描く。
pub fn mark(mark: &Mark, size: f32) -> Div {
    let layer =
        |data: &'static str, color: Rgba| icon(data, size, color).absolute().top_0().left_0();
    div()
        .relative()
        .size(px(size))
        .flex_none()
        .child(layer(mark.paper, mark.color.accent))
        .child(layer(
            mark.fold,
            Rgba {
                a: 0.38,
                ..theme::INK
            },
        ))
        .child(layer(mark.glyph, theme::INK))
}

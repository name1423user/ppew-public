//! スナップショット（描画命令の一覧のテキスト要約）の共通部品。layout.rs と chart.rs で使う。

use std::fmt::Write as _;

use ppew_core::display_list::{DisplayItem, DisplayList, Paint, PathEl, Point};

fn r(v: f32) -> String {
    let v = (v * 100.0).round() / 100.0;
    if v == 0.0 { "0".into() } else { format!("{v}") }
}

fn pnt(p: &Point) -> String {
    format!("({},{})", r(p.x), r(p.y))
}

fn paint(p: &Paint) -> String {
    match p {
        Paint::Solid(c) => format!("#{:02x}{:02x}{:02x}{:02x}", c.r, c.g, c.b, c.a),
        Paint::LinearGradient { start, end, stops } => format!(
            "linear {}->{} [{}]",
            pnt(start),
            pnt(end),
            stops
                .iter()
                .map(|(o, c)| format!("{}:#{:02x}{:02x}{:02x}", r(*o), c.r, c.g, c.b))
                .collect::<Vec<_>>()
                .join(" ")
        ),
    }
}

fn path(p: &ppew_core::display_list::Path) -> String {
    p.0.iter()
        .map(|el| match el {
            PathEl::MoveTo(a) => format!("M{}", pnt(a)),
            PathEl::LineTo(a) => format!("L{}", pnt(a)),
            PathEl::QuadTo(a, b) => format!("Q{}{}", pnt(a), pnt(b)),
            PathEl::CubicTo(a, b, c) => format!("C{}{}{}", pnt(a), pnt(b), pnt(c)),
            PathEl::Close => "Z".into(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// DisplayList をテキストの要約にする（グリフは数と最初・最後の位置だけ）。
pub fn summarize(list: &DisplayList) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "size {}x{} fonts={} images={}",
        r(list.size.width),
        r(list.size.height),
        list.fonts.len(),
        list.images.len()
    );
    let mut depth = 0usize;
    for item in &list.items {
        if matches!(item, DisplayItem::Pop) {
            depth = depth.saturating_sub(1);
        }
        let pad = "  ".repeat(depth);
        let line = match item {
            DisplayItem::PushTransform(m) => {
                format!(
                    "transform [{}]",
                    m.0.iter().map(|v| r(*v)).collect::<Vec<_>>().join(" ")
                )
            }
            DisplayItem::PushClip(p) => format!("clip {}", path(p)),
            DisplayItem::Pop => "pop".into(),
            DisplayItem::Fill { path: p, paint: pa } => format!("fill {} {}", paint(pa), path(p)),
            DisplayItem::Stroke {
                path: p,
                paint: pa,
                width,
            } => format!("stroke {} w={} {}", paint(pa), r(*width), path(p)),
            DisplayItem::DashedStroke {
                path: p,
                paint: pa,
                width,
                dash,
            } => format!(
                "dashed {} w={} [{}] {}",
                paint(pa),
                r(*width),
                dash.iter().map(|v| r(*v)).collect::<Vec<_>>().join(" "),
                path(p)
            ),
            DisplayItem::Image {
                image,
                origin,
                size,
            } => format!(
                "image #{} at {} {}x{}",
                image.0,
                pnt(origin),
                r(size.width),
                r(size.height)
            ),
            DisplayItem::Highlight {
                origin,
                size,
                color,
            } => format!(
                "highlight {} {}x{} {}",
                pnt(origin),
                r(size.width),
                r(size.height),
                paint(&Paint::Solid(*color))
            ),
            DisplayItem::Glyphs {
                font,
                size,
                color,
                origin,
                text,
                glyphs,
                ..
            } => {
                let first = glyphs
                    .first()
                    .map(|g| pnt(&Point { x: g.x, y: g.y }))
                    .unwrap_or_default();
                let last = glyphs
                    .last()
                    .map(|g| pnt(&Point { x: g.x, y: g.y }))
                    .unwrap_or_default();
                format!(
                    "glyphs font#{} {}pt {} at {} {:?} n={} first={} last={}",
                    font.0,
                    r(*size),
                    paint(&Paint::Solid(*color)),
                    pnt(origin),
                    text,
                    glyphs.len(),
                    first,
                    last
                )
            }
        };
        let _ = writeln!(s, "{pad}{line}");
        if matches!(
            item,
            DisplayItem::PushTransform(_) | DisplayItem::PushClip(_)
        ) {
            depth += 1;
        }
    }
    s
}

pub fn check_snapshot(name: &str, actual: &str) {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(format!("{name}.txt"));
    if std::env::var_os("PPEW_UPDATE_SNAPSHOTS").is_some() || !file.exists() {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        expected, actual,
        "スナップショット {name} が違います（意図した変更なら PPEW_UPDATE_SNAPSHOTS=1 で作り直す）"
    );
}

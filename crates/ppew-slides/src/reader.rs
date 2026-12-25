//! 閲覧モード（Reader、PLAN M3-T09、AC-032）の決まり: モードの切り替え、キー、ズーム、全文検索。
//!
//! 閲覧モードでは資料を書き換えない（編集の入口 `Viewer::edit` が `Mode::allows_edit` で断る）し、
//! 自動保存もしない（M4-T02 の自動保存は `Mode::allows_autosave` を見る）。ウィンドウなしでテストできる。

use ppew_core::model::{Presentation, Shape, ShapeKind, Slide, TextBody};
use ppew_core::search;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// 開いた直後は編集モード。
    #[default]
    Edit,
    Read,
}

impl Mode {
    pub fn toggled(self) -> Mode {
        match self {
            Mode::Edit => Mode::Read,
            Mode::Read => Mode::Edit,
        }
    }

    pub fn allows_edit(self) -> bool {
        self == Mode::Edit
    }

    pub fn allows_autosave(self) -> bool {
        self == Mode::Edit
    }
}

/// ⌘⇧R / Ctrl+Shift+R か。
pub fn is_toggle_key(key: &str, secondary: bool, shift: bool) -> bool {
    key == "r" && secondary && shift
}

/// ズームの段（倍率）。1 = 中央に収まる大きさ。
pub const ZOOMS: [f32; 8] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];

/// ピンチの分だけ連続で拡大・縮小する。端は `ZOOMS` の両端。
pub fn pinch_zoom(current: f32, delta: f32) -> f32 {
    (current * (1.0 + delta)).clamp(ZOOMS[0], ZOOMS[ZOOMS.len() - 1])
}

/// 1段大きく（`up`）・小さく。端では止まる。段の間の値からは近い次の段へ。
pub fn zoom_step(current: f32, up: bool) -> f32 {
    let next = if up {
        ZOOMS.iter().find(|&&z| z > current + 1e-3)
    } else {
        ZOOMS.iter().rev().find(|&&z| z < current - 1e-3)
    };
    next.copied().unwrap_or(current)
}

/// 閲覧モードのキーの意味。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ReaderKey {
    /// ページ移動のキー（`step` に渡す）。
    Page,
    Zoom(f32),
    /// 文字の検索欄に移る（⌘F / Ctrl+F）。
    Find,
    /// 検索の次・前の当たり（⌘G / ⇧⌘G、Windows は F3 / Shift+F3）。
    FindNext(bool),
    None,
}

pub fn reader_key(key: &str, secondary: bool, shift: bool, zoom: f32) -> ReaderKey {
    match (key, secondary) {
        ("=" | "+", true) => ReaderKey::Zoom(zoom_step(zoom, true)),
        ("-", true) => ReaderKey::Zoom(zoom_step(zoom, false)),
        ("0", true) => ReaderKey::Zoom(1.0),
        ("f", true) => ReaderKey::Find,
        ("g", true) => ReaderKey::FindNext(!shift),
        ("f3", false) => ReaderKey::FindNext(!shift),
        (
            "right" | "left" | "up" | "down" | "pageup" | "pagedown" | "home" | "end" | "space",
            false,
        ) => ReaderKey::Page,
        _ => ReaderKey::None,
    }
}

/// スクロールでページを送る。少しずつ届く量（トラックパッド）を溜め、`PAGE_PX` ごとに1枚。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WheelPager {
    acc: f32,
}

const PAGE_PX: f32 = 120.0;

impl WheelPager {
    /// 下へ（正の `dy` は内容が下がる＝前のページ）。進む枚数（負は戻る）を返す。
    pub fn scroll(&mut self, dy: f32) -> i32 {
        // 向きが変わったら溜めた分を捨てる
        if self.acc * dy < 0.0 {
            self.acc = 0.0;
        }
        self.acc += dy;
        let pages = (self.acc / PAGE_PX).trunc();
        self.acc -= pages * PAGE_PX;
        -(pages as i32)
    }
}

fn push_body(out: &mut String, b: &TextBody) {
    for p in &b.paragraphs {
        for r in &p.runs {
            out.push_str(&r.text);
        }
        out.push('\n');
    }
}

fn push_shape(out: &mut String, s: &Shape) {
    match &s.kind {
        ShapeKind::Geometry(g) => {
            if let Some(b) = &g.text {
                push_body(out, b);
            }
        }
        ShapeKind::Table(t) => {
            for c in t.rows.iter().flat_map(|r| &r.cells) {
                push_body(out, &c.text);
            }
        }
        ShapeKind::Group { children, .. } | ShapeKind::Diagram { children } => {
            children.iter().for_each(|c| push_shape(out, c));
        }
        ShapeKind::Chart(c) => {
            if let Some(t) = c.chart.as_ref().and_then(|c| c.title.as_ref()) {
                out.push_str(t);
                out.push('\n');
            }
        }
        ShapeKind::Picture(_) | ShapeKind::Unsupported { .. } => {}
    }
}

/// 1枚の文字（図形・表・グループ・SmartArt・グラフの題）を段落ごとに改行でつないだもの。
pub fn slide_text(slide: &Slide) -> String {
    let mut out = String::new();
    slide.shapes.iter().for_each(|s| push_shape(&mut out, s));
    out
}

/// 文字の検索の状態。当たりはスライドの番号（1枚に何か所あっても1件）。一致の決まりは `ppew_core::search::find`。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Search {
    pub query: String,
    pub hits: Vec<usize>,
    /// 今見ている当たり（`hits` の番号）。
    pub at: Option<usize>,
}

impl Search {
    /// 検索し直して、`from` 枚目以降の最初の当たりを選ぶ（無ければ先頭）。その枚を返す。
    pub fn run(&mut self, pres: &Presentation, query: &str, from: usize) -> Option<usize> {
        self.query = query.to_string();
        // 当たり方は編集画面の検索と同じ（ppew_core::search、AC-033）。
        self.hits = search::hit_slides(&search::find(pres, query));
        self.at = self
            .hits
            .iter()
            .position(|&i| i >= from)
            .or((!self.hits.is_empty()).then_some(0));
        self.current()
    }

    /// 次（`forward`）・前の当たりへ。端で回る。
    pub fn next(&mut self, forward: bool) -> Option<usize> {
        let n = self.hits.len();
        let at = self.at?;
        self.at = Some(if forward {
            (at + 1) % n
        } else {
            (at + n - 1) % n
        });
        self.current()
    }

    pub fn current(&self) -> Option<usize> {
        self.hits.get(self.at?).copied()
    }

    /// 検索欄の横に出す文言。
    pub fn status(&self) -> String {
        match (self.at, self.query.trim().is_empty()) {
            (_, true) => String::new(),
            (Some(a), _) => format!("{}件中 {}件目", self.hits.len(), a + 1),
            (None, _) => "見つかりません".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::model::{
        Emu, Geometry, Paragraph, Run, SourceRef, Table, TableCell, TableRow, Transform,
    };

    fn body(t: &str) -> TextBody {
        TextBody {
            paragraphs: vec![Paragraph {
                runs: vec![Run {
                    text: t.into(),
                    ..Run::default()
                }],
                ..Paragraph::default()
            }],
            ..TextBody::default()
        }
    }

    fn shape(kind: ShapeKind) -> Shape {
        Shape {
            id: 1,
            name: String::new(),
            transform: Transform::default(),
            kind,
            source: SourceRef::default(),
            inherited: false,
            hyperlink: None,
            placeholder: None,
        }
    }

    fn pres() -> Presentation {
        let text = |t: &str| {
            shape(ShapeKind::Geometry(Geometry {
                text: Some(body(t)),
                ..Geometry::default()
            }))
        };
        let table = shape(ShapeKind::Table(Table {
            style: None,
            band_row: false,
            first_row: false,
            column_widths: vec![Emu(1)],
            column_sources: vec![None],
            rows: vec![TableRow {
                height: Emu(1),
                cells: vec![TableCell {
                    text: body("売上 Ｑ３"),
                    ..TableCell::default()
                }],
                source: None,
            }],
        }));
        let group = shape(ShapeKind::Group {
            child_rect: Default::default(),
            children: vec![text("まとめ")],
        });
        let slide = |shapes| Slide {
            shapes,
            ..Slide::default()
        };
        Presentation {
            slide_size: (Emu(1), Emu(1)),
            slides: vec![
                slide(vec![text("PPEW の紹介")]),
                slide(vec![table]),
                slide(vec![group, text("ppew")]),
            ],
            fonts_used: Vec::new(),
            layouts: Vec::new(),
            ..Presentation::default()
        }
    }

    #[test]
    fn reader_mode_toggle_and_permissions() {
        let m = Mode::default();
        assert_eq!(m, Mode::Edit);
        assert!(m.allows_edit() && m.allows_autosave());
        let r = m.toggled();
        assert_eq!(r, Mode::Read);
        assert!(!r.allows_edit() && !r.allows_autosave());
        assert_eq!(r.toggled(), Mode::Edit);
        assert!(is_toggle_key("r", true, true));
        assert!(!is_toggle_key("r", true, false));
        assert!(!is_toggle_key("r", false, true));
    }

    #[test]
    fn reader_mode_keys_and_zoom() {
        assert_eq!(zoom_step(1.0, true), 1.25);
        assert_eq!(zoom_step(1.0, false), 0.75);
        assert_eq!(zoom_step(4.0, true), 4.0);
        assert_eq!(zoom_step(0.5, false), 0.5);
        assert_eq!(zoom_step(1.1, true), 1.25);
        assert_eq!(reader_key("=", true, false, 1.0), ReaderKey::Zoom(1.25));
        assert_eq!(reader_key("-", true, false, 1.0), ReaderKey::Zoom(0.75));
        assert_eq!(reader_key("0", true, false, 3.0), ReaderKey::Zoom(1.0));
        assert_eq!(reader_key("f", true, false, 1.0), ReaderKey::Find);
        assert_eq!(reader_key("g", true, true, 1.0), ReaderKey::FindNext(false));
        assert_eq!(
            reader_key("f3", false, false, 1.0),
            ReaderKey::FindNext(true)
        );
        assert_eq!(reader_key("right", false, false, 1.0), ReaderKey::Page);
        // 文字のキーは何もしない（内容は変わらない）
        assert_eq!(reader_key("a", false, false, 1.0), ReaderKey::None);
        assert_eq!(reader_key("backspace", false, false, 1.0), ReaderKey::None);
    }

    #[test]
    fn reader_mode_wheel_pages() {
        let mut w = WheelPager::default();
        assert_eq!(w.scroll(-60.0), 0);
        assert_eq!(w.scroll(-60.0), 1);
        assert_eq!(w.scroll(-250.0), 2);
        assert_eq!(w.scroll(30.0), 0); // 向きが変わったら溜めた分を捨てる
        assert_eq!(w.scroll(100.0), -1);
    }

    #[test]
    fn reader_mode_full_text_search() {
        let p = pres();
        assert!(slide_text(&p.slides[2]).contains("まとめ"));
        let mut s = Search::default();
        assert_eq!(s.run(&p, "PPEW", 0), Some(0));
        assert_eq!(s.hits, [0, 2]);
        assert_eq!(s.status(), "2件中 1件目");
        assert_eq!(s.next(true), Some(2));
        assert_eq!(s.next(true), Some(0));
        assert_eq!(s.next(false), Some(2));
        // 今の枚以降から始める・全角も当たる
        assert_eq!(s.run(&p, "ppew", 1), Some(2));
        assert_eq!(s.run(&p, "q3", 0), Some(1));
        assert_eq!(s.run(&p, "まとめ", 0), Some(2));
        assert_eq!(s.run(&p, "無い言葉", 0), None);
        assert_eq!(s.status(), "見つかりません");
        assert_eq!(s.next(true), None);
        assert_eq!(s.run(&p, "  ", 0), None);
        assert_eq!(s.status(), "");
    }
}

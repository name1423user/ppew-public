//! 注釈の道具と作成中の決まり（PD-M3-2e、AC-007・AC-030）。ウィンドウなしでテストできる純粋な形。
//! 座標は「表示の pt」（見た目の向きの左上が原点、`Doc::sizes` と同じ）で持ち、確定のときだけ PDF の用紙の座標に直す。
//! ページの原点と回転は `PageGeom`（ppew-pdfcore の `page_geometry` の値）で扱う。

use ppew_pdfcore::edit::{History, Op};
use ppew_pdfcore::model::{Change, Entry, Model, Page};
use ppew_pdfcore::save::{
    Annotation, AnnotationKind, Geometry, LineEnding, MAX_INK_POINTS, STAMP_NAMES, missing_glyph,
};
use ppew_pdfcore::text_edit::TextLine;
use ppew_ui::line_input::LineInput;

use crate::reader_mode::Mode;
use crate::view_mode::PageBox;

/// 最小の大きさ（pt）。これ未満のドラッグは注釈にしない。
pub const MIN_SIZE: f32 = 4.0;
/// 付箋メモの大きさ（pt）。
pub const NOTE_SIZE: f32 = 24.0;
/// 手書きの点の間引き: 前の点からこの距離（pt）未満なら捨てる。
pub const INK_MIN_DIST: f32 = 0.75;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Marker,
    Underline,
    StrikeOut,
    Ink,
    Note,
    Text,
    Square,
    Circle,
    Line,
    Arrow,
    Stamp,
}

impl Tool {
    pub const ALL: [Tool; 11] = [
        Tool::Marker,
        Tool::Underline,
        Tool::StrikeOut,
        Tool::Ink,
        Tool::Note,
        Tool::Text,
        Tool::Square,
        Tool::Circle,
        Tool::Line,
        Tool::Arrow,
        Tool::Stamp,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tool::Marker => "マーカー",
            Tool::Underline => "下線",
            Tool::StrikeOut => "取り消し線",
            Tool::Ink => "手書き",
            Tool::Note => "付箋",
            Tool::Text => "文字",
            Tool::Square => "四角",
            Tool::Circle => "丸",
            Tool::Line => "線",
            Tool::Arrow => "矢印",
            Tool::Stamp => "スタンプ",
        }
    }

    pub fn kind(self) -> AnnotationKind {
        match self {
            Tool::Marker => AnnotationKind::Highlight,
            Tool::Underline => AnnotationKind::Underline,
            Tool::StrikeOut => AnnotationKind::StrikeOut,
            Tool::Ink => AnnotationKind::Ink,
            Tool::Note => AnnotationKind::Note,
            Tool::Text => AnnotationKind::FreeText,
            Tool::Square => AnnotationKind::Square,
            Tool::Circle => AnnotationKind::Circle,
            Tool::Line | Tool::Arrow => AnnotationKind::Line,
            Tool::Stamp => AnnotationKind::Stamp,
        }
    }

    fn is_markup(self) -> bool {
        matches!(self, Tool::Marker | Tool::Underline | Tool::StrikeOut)
    }

    /// 既定の色（RGB 0〜1）。
    pub fn color(self) -> [f32; 3] {
        if self == Tool::Marker {
            [1.0, 0.9, 0.0]
        } else {
            [0.85, 0.1, 0.1]
        }
    }
}

/// 選んでいる道具。`None` は何も選んでいない（ページを押しても何も起きない）。
pub fn toggle(cur: Option<Tool>, t: Tool) -> Option<Tool> {
    if cur == Some(t) { None } else { Some(t) }
}

/// ページの幾何（PDF の用紙）。`width`・`height` は回転する前の用紙の大きさ（pt）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageGeom {
    pub origin: [f32; 2],
    pub width: f32,
    pub height: f32,
    /// 0・90・180・270（時計回り）。
    pub rotation: i32,
}

impl PageGeom {
    /// 見た目の大きさ（pt）。
    pub fn display_size(&self) -> (f32, f32) {
        if matches!(self.rotation, 90 | 270) {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }

    /// 表示の点（左上原点・下向き）を用紙の座標（左下原点）にする。
    pub fn point_to_user(&self, [dx, dy]: [f32; 2]) -> [f32; 2] {
        let [ox, oy] = self.origin;
        let (w, h) = (self.width, self.height);
        match self.rotation {
            90 => [ox + dy, oy + dx],
            180 => [ox + w - dx, oy + dy],
            270 => [ox + w - dy, oy + h - dx],
            _ => [ox + dx, oy + h - dy],
        }
    }

    /// 用紙の座標の点を表示の点にする（`point_to_user` の逆）。
    pub fn point_to_display(&self, [ux, uy]: [f32; 2]) -> [f32; 2] {
        let [ox, oy] = self.origin;
        let (w, h) = (self.width, self.height);
        match self.rotation {
            90 => [uy - oy, ux - ox],
            180 => [ox + w - ux, uy - oy],
            270 => [oy + h - uy, ox + w - ux],
            _ => [ux - ox, oy + h - uy],
        }
    }

    /// 用紙の座標の矩形 `[左,下,右,上]` を表示の矩形 `[x0,y0,x1,y1]` にする。
    pub fn rect_to_display(&self, r: [f32; 4]) -> [f32; 4] {
        let [ax, ay] = self.point_to_display([r[0], r[1]]);
        let [bx, by] = self.point_to_display([r[2], r[3]]);
        [ax.min(bx), ay.min(by), ax.max(bx), ay.max(by)]
    }

    /// 表示の矩形 `[x0,y0,x1,y1]` を用紙の座標の `[左,下,右,上]` にする。
    pub fn rect_to_user(&self, r: [f32; 4]) -> [f32; 4] {
        let [ax, ay] = self.point_to_user([r[0], r[1]]);
        let [bx, by] = self.point_to_user([r[2], r[3]]);
        [ax.min(bx), ay.min(by), ax.max(bx), ay.max(by)]
    }
}

/// 保存前の注釈の仮の形（表示の pt）。
#[derive(Debug, Clone, PartialEq)]
pub enum Prim {
    /// 塗る矩形 `[x0,y0,x1,y1]`。
    Fill([f32; 4]),
    /// 折れ線。
    Stroke(Vec<[f32; 2]>),
}

/// 保存前の注釈を描いた形で出す。`to` は置き場所（用紙の座標。移動中は動かした先）。
/// 文字とスタンプは `None`（呼ぶ側は枠だけ出す）。
/// shortcut: 点線と矢じりの塗りは出さない。保存後はページの画像に正しく出る。
pub fn preview(a: &Annotation, to: [f32; 4], geom: &PageGeom) -> Option<Vec<Prim>> {
    let from = a.rect;
    let k = |n: f32, o: f32| if o > 0.0 { n / o } else { 1.0 };
    let (sx, sy) = (
        k(to[2] - to[0], from[2] - from[0]),
        k(to[3] - to[1], from[3] - from[1]),
    );
    let at = |p: [f32; 2]| {
        geom.point_to_display([to[0] + (p[0] - from[0]) * sx, to[1] + (p[1] - from[1]) * sy])
    };
    let boxed = |r: [f32; 4]| {
        let (p, q) = (at([r[0], r[1]]), at([r[2], r[3]]));
        norm(p, q)
    };
    let closed =
        |[l, t, r, b]: [f32; 4]| Prim::Stroke(vec![[l, t], [r, t], [r, b], [l, b], [l, t]]);
    let fill = a.style.and_then(|s| s.fill).is_some();
    let r = boxed(from);
    let quads = || match &a.geometry {
        Geometry::Lines(q) => q.clone(),
        _ => vec![from],
    };
    Some(match a.kind {
        AnnotationKind::Note => vec![Prim::Fill(r), closed(r)],
        AnnotationKind::Highlight => quads().into_iter().map(|q| Prim::Fill(boxed(q))).collect(),
        AnnotationKind::Underline | AnnotationKind::StrikeOut => quads()
            .into_iter()
            .map(|q| {
                let [l, t, r, b] = boxed(q);
                let y = if a.kind == AnnotationKind::Underline {
                    b
                } else {
                    (t + b) / 2.0
                };
                Prim::Stroke(vec![[l, y], [r, y]])
            })
            .collect(),
        AnnotationKind::Square => {
            let mut v = vec![closed(r)];
            if fill {
                v.insert(0, Prim::Fill(r));
            }
            v
        }
        AnnotationKind::Circle => {
            let (cx, cy) = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
            let (rx, ry) = ((r[2] - r[0]) / 2.0, (r[3] - r[1]) / 2.0);
            let ring = (0..=48)
                .map(|i| {
                    let (s, c) = (i as f32 / 48.0 * std::f32::consts::TAU).sin_cos();
                    [cx + rx * c, cy + ry * s]
                })
                .collect();
            vec![Prim::Stroke(ring)]
        }
        AnnotationKind::Ink => match &a.geometry {
            Geometry::Strokes(s) => s
                .iter()
                .map(|s| Prim::Stroke(s.iter().map(|&p| at(p)).collect()))
                .collect(),
            _ => return None,
        },
        AnnotationKind::Line => match a.geometry {
            Geometry::Line { from, to, end } => {
                let (p, q) = (at(from), at(to));
                let mut v = vec![Prim::Stroke(vec![p, q])];
                let len = dist(p, q);
                if end != LineEnding::None && len > 0.0 {
                    let (ux, uy) = ((p[0] - q[0]) / len, (p[1] - q[1]) / len);
                    let h = 9.0_f32.min(len);
                    let wing = |side: f32| {
                        [
                            q[0] + h * (0.87 * ux - side * 0.5 * uy),
                            q[1] + h * (0.87 * uy + side * 0.5 * ux),
                        ]
                    };
                    v.push(Prim::Stroke(vec![wing(1.0), q, wing(-1.0)]));
                }
                v
            }
            _ => return None,
        },
        _ => return None,
    })
}

/// ウィンドウの点を、ページの表示の pt にする。ページの外はページ内に丸める。
/// `canvas_pos` は表示領域の左上からの px、`off_x`・`scroll_y` は `page_area` と同じ。
pub fn to_display(
    b: &PageBox,
    display: (f32, f32),
    off_x: f32,
    scroll_y: f32,
    canvas_pos: (f32, f32),
) -> [f32; 2] {
    let scale = if b.w > 0.0 {
        b.w / display.0.max(1.0)
    } else {
        1.0
    };
    let x = (canvas_pos.0 - (off_x + b.x)) / scale;
    let y = (canvas_pos.1 - (b.y - scroll_y)) / scale;
    [x.clamp(0.0, display.0), y.clamp(0.0, display.1)]
}

/// 押した点のあるページ。
pub fn box_at(boxes: &[PageBox], off_x: f32, scroll_y: f32, pos: (f32, f32)) -> Option<&PageBox> {
    boxes.iter().find(|b| {
        let (l, t) = (off_x + b.x, b.y - scroll_y);
        pos.0 >= l && pos.0 <= l + b.w && pos.1 >= t && pos.1 <= t + b.h
    })
}

/// RGB（0〜1）を GPUI の色にする。
pub fn to_rgba(c: [f32; 3]) -> gpui::Rgba {
    gpui::Rgba {
        r: c[0],
        g: c[1],
        b: c[2],
        a: 1.0,
    }
}

/// 点列から近すぎる点を捨てる（最初と最後は残す）。
pub fn thin(points: &[[f32; 2]], min_dist: f32) -> Vec<[f32; 2]> {
    let mut out: Vec<[f32; 2]> = Vec::new();
    for (i, p) in points.iter().enumerate() {
        let last = i + 1 == points.len();
        match out.last() {
            Some(q) if dist(*q, *p) < min_dist && !last => {}
            Some(q) if last && q == p => {}
            _ => out.push(*p),
        }
    }
    out
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// 作った注釈。`annotation` は編集の操作に渡す形。行・点列は追記保存（append_*）の入力で、後の配線が使う。
#[derive(Debug, Clone, PartialEq)]
pub struct Created {
    pub annotation: Annotation,
    /// マーカー系の行（用紙の座標 `[左,下,右,上]`）。
    pub quads: Vec<[f32; 4]>,
    /// 手書きの線（用紙の座標）。
    pub strokes: Vec<Vec<[f32; 2]>>,
    /// 線・矢印の始点と終点（用紙の座標）。
    pub line: Option<([f32; 2], [f32; 2])>,
    pub arrow: bool,
}

impl Created {
    /// 確定の操作。`History::apply(&mut Model, op)` に渡す。
    pub fn op(&self) -> Op {
        Op::AddAnnotation(self.annotation.clone())
    }
}

/// 作成中の注釈（マウスを押してから離すまで）。
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub tool: Tool,
    pub page: usize,
    pub start: [f32; 2],
    pub cur: [f32; 2],
    /// 手書きの点（表示の pt、間引き済み）。
    pub points: Vec<[f32; 2]>,
}

fn norm(a: [f32; 2], b: [f32; 2]) -> [f32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[0].max(b[0]),
        a[1].max(b[1]),
    ]
}

impl Draft {
    /// 押したとき。道具が無い・閲覧モードなら `None`（何もしない）。
    pub fn begin(tool: Option<Tool>, mode: Mode, page: usize, p: [f32; 2]) -> Option<Self> {
        let tool = tool.filter(|_| mode.allows_edit())?;
        Some(Self {
            tool,
            page,
            start: p,
            cur: p,
            points: vec![p],
        })
    }

    /// 動かしたとき。手書きは近すぎる点を足さない（上限もある）。
    pub fn update(&mut self, p: [f32; 2]) {
        self.cur = p;
        if self.tool == Tool::Ink
            && self.points.len() < MAX_INK_POINTS
            && self
                .points
                .last()
                .is_none_or(|q| dist(*q, p) >= INK_MIN_DIST)
        {
            self.points.push(p);
        }
    }

    /// 作成中に画面へ出す矩形 `[x0,y0,x1,y1]`（表示の pt）。
    pub fn preview_rect(&self) -> [f32; 4] {
        norm(self.start, self.cur)
    }

    /// 離したとき。小さすぎる・点が足りないなら `None`。`lines` はそのページの文字の行（検索と同じ `page_text_blocks`）。
    pub fn finish(&self, geom: &PageGeom, lines: &[TextLine]) -> Option<Created> {
        let r = self.preview_rect();
        let (w, h) = (r[2] - r[0], r[3] - r[1]);
        let (mut quads, mut strokes, mut line) = (Vec::new(), Vec::new(), None);
        let rect = match self.tool {
            t if t.is_markup() => {
                let rows = selected_rows(r, lines);
                if rows.is_empty() {
                    // 文字の無い場所は矩形で（幅も高さも要る）。
                    if w < MIN_SIZE || h < MIN_SIZE {
                        return None;
                    }
                    quads.push(geom.rect_to_user(r));
                } else {
                    quads.extend(rows.iter().map(|q| geom.rect_to_user(*q)));
                }
                bounds(&quads)
            }
            Tool::Ink => {
                let pts = thin(&self.points, INK_MIN_DIST);
                if pts.len() < 2 {
                    return None;
                }
                let user: Vec<[f32; 2]> = pts.iter().map(|p| geom.point_to_user(*p)).collect();
                let xs = user.iter().map(|p| p[0]);
                let ys = user.iter().map(|p| p[1]);
                let b = [
                    xs.clone().fold(f32::INFINITY, f32::min),
                    ys.clone().fold(f32::INFINITY, f32::min),
                    xs.fold(f32::NEG_INFINITY, f32::max),
                    ys.fold(f32::NEG_INFINITY, f32::max),
                ];
                strokes.push(user);
                b
            }
            Tool::Line | Tool::Arrow => {
                if dist(self.start, self.cur) < MIN_SIZE {
                    return None;
                }
                let (a, b) = (geom.point_to_user(self.start), geom.point_to_user(self.cur));
                line = Some((a, b));
                norm(a, b)
            }
            Tool::Note => {
                let (dw, dh) = geom.display_size();
                let x = self.start[0].min(dw - NOTE_SIZE).max(0.0);
                let y = self.start[1].min(dh - NOTE_SIZE).max(0.0);
                geom.rect_to_user([x, y, x + NOTE_SIZE, y + NOTE_SIZE])
            }
            _ => {
                if w < MIN_SIZE || h < MIN_SIZE {
                    return None;
                }
                geom.rect_to_user(r)
            }
        };
        let geometry = if !quads.is_empty() {
            Geometry::Lines(quads.clone())
        } else if !strokes.is_empty() {
            Geometry::Strokes(strokes.clone())
        } else if let Some((from, to)) = line {
            let end = if self.tool == Tool::Arrow {
                LineEnding::OpenArrow
            } else {
                LineEnding::None
            };
            Geometry::Line { from, to, end }
        } else {
            Geometry::None
        };
        Some(Created {
            annotation: Annotation {
                geometry,
                style: None,
                author: String::new(),
                modified: String::new(),
                stamp: String::new(),
                kind: self.tool.kind(),
                page: self.page,
                rect,
                contents: String::new(),
                color: self.tool.color(),
            },
            quads,
            strokes,
            line,
            arrow: self.tool == Tool::Arrow,
        })
    }
}

fn bounds(rs: &[[f32; 4]]) -> [f32; 4] {
    rs.iter().fold(
        [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ],
        |a, r| {
            [
                a[0].min(r[0]),
                a[1].min(r[1]),
                a[2].max(r[2]),
                a[3].max(r[3]),
            ]
        },
    )
}

/// ドラッグの矩形に触れた行の矩形（表示の pt）。最初と最後の行は文字の向きの端で切る。
/// 文字の向きに沿って `MIN_SIZE` より短いドラッグは何も選ばない。
pub fn selected_rows(drag: [f32; 4], lines: &[TextLine]) -> Vec<[f32; 4]> {
    let drag = drag.map(f64::from);
    // (行, 行の座標でのドラッグ, 行の座標の矩形)
    let mut hit: Vec<(&TextLine, [f64; 4], [f64; 4])> = lines
        .iter()
        .map(|l| {
            let fs = l.font_size;
            let r = [l.x0, l.baseline - 0.8 * fs, l.x1, l.baseline + 0.2 * fs];
            (l, l.rect_to_line(drag), r)
        })
        .filter(|(_, d, r)| {
            d[2] - d[0] >= f64::from(MIN_SIZE)
                && r[0] < d[2]
                && r[2] > d[0]
                && r[1] < d[3]
                && r[3] > d[1]
        })
        .collect();
    hit.sort_by(|a, b| {
        (a.0.turn.cmp(&b.0.turn))
            .then(a.2[1].total_cmp(&b.2[1]))
            .then(a.2[0].total_cmp(&b.2[0]))
    });
    let n = hit.len();
    hit.into_iter()
        .enumerate()
        .map(|(i, (l, d, mut r))| {
            if i == 0 {
                r[0] = r[0].max(d[0]);
            }
            if i + 1 == n {
                r[2] = r[2].min(d[2]);
            }
            l.display_rect(r).map(|v| v as f32)
        })
        .collect()
}

/// 当たり判定の余白（pt）。細い線・小さな付箋でも押せるように矩形をこれだけ広げる。
pub const HIT_SLOP: f32 = 3.0;
/// これ未満のドラッグ（表示の pt）は移動にしない（クリックは選ぶだけ）。
pub const MIN_MOVE: f32 = 1.0;
pub const WIDTH_MIN: f32 = 0.5;
pub const WIDTH_MAX: f32 = 20.0;
pub const WIDTH_STEP: f32 = 0.5;
pub const OPACITY_MIN: f32 = 0.1;
pub const OPACITY_STEP: f32 = 0.1;
/// 右パネルの色の候補（RGB 0〜1）。
pub const PALETTE: [(&str, [f32; 3]); 8] = [
    ("赤", [0.85, 0.1, 0.1]),
    ("朱", [1.0, 0.616, 0.478]),
    ("黄", [1.0, 0.9, 0.0]),
    ("緑", [0.1, 0.65, 0.2]),
    ("青", [0.1, 0.35, 0.85]),
    ("紺", [0.122, 0.247, 0.561]),
    ("黒", [0.0, 0.0, 0.0]),
    ("白", [1.0, 1.0, 1.0]),
];

/// 押した点（表示の pt）にある注釈（ファイルにある物も）。重なっていたら後に作ったもの（上）。
pub fn hit_test(
    anns: &[Entry<Annotation>],
    geom: &PageGeom,
    page: usize,
    p: [f32; 2],
) -> Option<usize> {
    let [ux, uy] = geom.point_to_user(p);
    anns.iter().rposition(|e| {
        let a = &e.value;
        let r = a.rect;
        if e.change == Change::Deleted || a.page != page {
            return false;
        }
        // 線の /Rect は矢じりの分だけ大きいので、線そのものからの距離で当てる。
        if a.kind == AnnotationKind::Line
            && let Geometry::Line { from, to, end } = a.geometry
        {
            let width = a.style.map_or(1.0, |s| s.width);
            let near = |from, reach: f32| segment_distance([ux, uy], from, to) <= reach + HIT_SLOP;
            // 矢じりは先端から長さ `al`、太さはその半分まで。
            let al = (width * 6.0).max(8.0);
            let len = (to[0] - from[0]).hypot(to[1] - from[1]).max(al);
            let back = [
                to[0] - (to[0] - from[0]) * al / len,
                to[1] - (to[1] - from[1]) * al / len,
            ];
            return near(from, width / 2.0) || (end != LineEnding::None && near(back, al / 2.0));
        }
        ux >= r[0].min(r[2]) - HIT_SLOP
            && ux <= r[0].max(r[2]) + HIT_SLOP
            && uy >= r[1].min(r[3]) - HIT_SLOP
            && uy <= r[1].max(r[3]) + HIT_SLOP
    })
}

/// 点 `p` と線分 `a`-`b` の距離。
fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
}

/// ドラッグ `from`→`to`（表示の pt）で動かした後の矩形（用紙の座標）。ページの外へは出さない
/// （矩形がページより大きいときは左下をページの左下に合わせる）。
pub fn moved_rect(geom: &PageGeom, rect: [f32; 4], from: [f32; 2], to: [f32; 2]) -> [f32; 4] {
    let (a, b) = (geom.point_to_user(from), geom.point_to_user(to));
    let r = [
        rect[0].min(rect[2]),
        rect[1].min(rect[3]),
        rect[0].max(rect[2]),
        rect[1].max(rect[3]),
    ];
    let [ox, oy] = geom.origin;
    let clamp = |d: f32, lo: f32, hi: f32| d.max(lo).min(hi.max(lo));
    let dx = clamp(b[0] - a[0], ox - r[0], ox + geom.width - r[2]);
    let dy = clamp(b[1] - a[1], oy - r[1], oy + geom.height - r[3]);
    [r[0] + dx, r[1] + dy, r[2] + dx, r[3] + dy]
}

/// 拡大縮小のつまみ（枠の右下）の当たりの半径（pt）。
pub const HANDLE_SLOP: f32 = 6.0;

/// 大きさを変えられる注釈。置いた署名（画像・手書き）・スタンプ・手書きは、外観が枠に合わせて伸び縮みする。
pub fn resizable(a: &Annotation) -> bool {
    matches!(a.kind, AnnotationKind::Stamp | AnnotationKind::Ink)
}

/// 右下を `from`→`to`（表示の pt）だけ引いた後の矩形（用紙の座標）。左上は動かず、縦横比は保つ。
/// ページの外へは広げず、短い辺は `MIN_SIZE` まで。
pub fn resized_rect(geom: &PageGeom, rect: [f32; 4], from: [f32; 2], to: [f32; 2]) -> [f32; 4] {
    let [x0, y0, x1, y1] = geom.rect_to_display(rect);
    let (w, h) = (x1 - x0, y1 - y0);
    if !(w > 0.0 && h > 0.0) {
        return rect;
    }
    let (sx, sy) = ((w + to[0] - from[0]) / w, (h + to[1] - from[1]) / h);
    // 大きく引いた方の向きに合わせる。
    let s = if (sx - 1.0).abs() >= (sy - 1.0).abs() {
        sx
    } else {
        sy
    };
    let (pw, ph) = geom.display_size();
    let lo = (MIN_SIZE / w.min(h)).min(1.0);
    let hi = ((pw - x0) / w).min((ph - y0) / h).max(1.0);
    let s = s.clamp(lo, hi);
    geom.rect_to_user([x0, y0, x0 + w * s, y0 + h * s])
}

/// 太さ・透明度を `delta` だけ動かして範囲に収める（小数 2 桁に丸める）。
pub fn stepped(cur: f32, delta: f32, min: f32, max: f32) -> f32 {
    (((cur + delta) * 100.0).round() / 100.0).clamp(min, max)
}

/// 注釈の太さと透明度（`style` が無ければ 1 と不透明）。
pub fn style_of(a: &Annotation) -> (f32, f32) {
    a.style.map_or((1.0, 1.0), |s| (s.width, s.opacity))
}

/// つかんで動かしている最中の注釈。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moving {
    pub index: usize,
    pub page: usize,
    pub from: [f32; 2],
    pub cur: [f32; 2],
    pub rect: [f32; 4],
    /// 右下のつまみを引いている（大きさを変える）。
    pub resize: bool,
}

impl Moving {
    /// いま離したときの矩形（用紙の座標）。
    pub fn target(&self, geom: &PageGeom) -> [f32; 4] {
        let f = if self.resize {
            resized_rect
        } else {
            moved_rect
        };
        f(geom, self.rect, self.from, self.cur)
    }
}

/// 本文の入力を待っている注釈（付箋・文字、または直している注釈）。
pub struct Pending {
    pub created: Created,
    // shortcut: 上下の矢印は効かない（`LineInput` に行の移動が無い）。要るなら足す。
    pub input: LineInput,
    /// 直している注釈の番号。`None` は新しく足す。
    pub edit: Option<usize>,
    /// 文字の枠を打った文に合わせる（左上を表示の pt で持つ）。ドラッグで決めた枠は `None`。
    pub fit: Option<[f32; 2]>,
}

/// 改行を `\n` にそろえる（他の閲覧ソフトの文字注釈は `\r` のことがある）。
fn lf(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

/// 文字が入る枠の大きさ（pt）の見積もり。折り返さない。
// shortcut: 12pt で見積もる（`Annotation` が大きさを持たない）。大きい字は保存のときに枠が広がる。
pub fn text_box(text: &str) -> (f32, f32) {
    let size = ppew_pdfcore::save::FREETEXT_SIZE;
    let widest = text
        .split('\n')
        .map(|l| {
            l.chars()
                .map(|c| if c.is_ascii() { 0.7 } else { 1.0 })
                .sum::<f32>()
        })
        .fold(1.0, f32::max);
    let lines = text.split('\n').count() as f32;
    (widest * size + 4.0, size * (0.4 + 1.2 * lines))
}

/// 右パネルで打ち込む注釈の値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prop {
    Memo,
    Width,
    Opacity,
}

/// 打ち込み中の値。`before` と同じままなら何もしない。
pub struct PropEdit {
    pub prop: Prop,
    pub index: usize,
    pub input: LineInput,
    before: String,
}

pub const MSG_NOT_NUMBER: &str = "数値を入力してください";
pub const MSG_MEMO_LONG: &str = "このメモは長すぎます。短くしてください";
pub const MSG_EMPTY_TEXT: &str = "文字の注釈は空にできません（消すには「削除」）";

/// 一覧・右パネルに出す種類の名前。
pub fn kind_label(a: &Annotation) -> &'static str {
    kind_tool(a).label()
}

/// 注釈の種類を作る道具（アイコンと名前に使う）。
pub fn kind_tool(a: &Annotation) -> Tool {
    let arrow = matches!(a.geometry, Geometry::Line { end, .. } if end != LineEnding::None);
    if arrow {
        return Tool::Arrow;
    }
    Tool::ALL
        .into_iter()
        .find(|t| t.kind() == a.kind)
        .unwrap_or(Tool::Note)
}

/// 一覧の1行の文: メモの1行目、無ければスタンプの文字か種類の名前。
pub fn title_of(a: &Annotation) -> String {
    // 中身は 64KiB まであり、共有した文字列を何千件も持つ PDF もあるので切る。
    const TITLE_CHARS: usize = 200;
    if let Some(line) = a.contents.lines().map(str::trim).find(|l| !l.is_empty()) {
        return line.chars().take(TITLE_CHARS).collect();
    }
    STAMP_NAMES
        .iter()
        .find(|(n, _)| *n == a.stamp)
        .map_or_else(|| kind_label(a).to_string(), |(_, l)| (*l).to_string())
}

/// 作者にする名前。OS のログイン名は本名のことがあるので、指定されたときだけ書く。
fn user_name() -> String {
    std::env::var("PPEW_PDF_AUTHOR")
        .ok()
        .filter(|n| n.len() <= ppew_pdfcore::model::MAX_NAME_LEN)
        .unwrap_or_default()
}

/// UNIX 秒を PDF の日時にする。
// shortcut: 日本時間に固定（標準ライブラリに地方時が無い）。ほかの地域で使うなら OS の localtime を呼ぶ。
pub fn pdf_date(secs: u64) -> String {
    let t = crate::sign_ui::sign_time_from_unix(secs + 9 * 3600);
    format!(
        "D:{:04}{:02}{:02}{:02}{:02}{:02}+09'00'",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

fn pdf_now() -> String {
    pdf_date(crate::sign_ui::unix_now())
}

/// PDF の日時の月日（「12月22日」）。読めなければ `None`。
pub fn date_label(m: &str) -> Option<String> {
    let d = m.strip_prefix("D:").unwrap_or(m);
    let month: u8 = d.get(4..6)?.parse().ok()?;
    let day: u8 = d.get(6..8)?.parse().ok()?;
    ((1..=12).contains(&month) && (1..=31).contains(&day)).then(|| format!("{month}月{day}日"))
}

/// 打った数。全角の数字と単位（pt・%）も受ける。
fn parse_number(s: &str) -> Option<f32> {
    let half: String = s
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
            '．' => '.',
            '％' => '%',
            c => c,
        })
        .collect();
    let half = half.trim().trim_end_matches("pt").trim_end_matches('%');
    half.trim().parse::<f32>().ok().filter(|v| v.is_finite())
}

/// 同梱フォントに無い字があるときの文。
pub const MSG_NO_GLYPH: &str =
    "この本文には同梱のフォントに無い字（絵文字など）があります。その字を消してください";

/// 注釈まわりの画面の状態。確定した注釈は `model` に入り、保存（2d の `save_changes`）は後の手順で配線する。
#[derive(Default)]
pub struct AnnotState {
    pub tool: Option<Tool>,
    pub draft: Option<Draft>,
    /// 選んでいるスタンプの種類（`STAMP_NAMES` の番号）。
    pub stamp: usize,
    pub pending: Option<Pending>,
    /// 作成中のページの文字の行（裏で読み終わったら入る。間に合わなければ矩形になる）。
    pub lines: Option<(usize, Vec<TextLine>)>,
    pub model: Model,
    pub history: History,
    /// 未保存の変更があるか。
    pub dirty: bool,
    /// 編集した回数（自動保存の予約と、表示が追いついたかの判定）。
    pub edits: u64,
    /// 選んでいる注釈（`model.annotations` の番号）。
    pub selected: Option<usize>,
    pub moving: Option<Moving>,
    /// 右パネルで打ち込み中の値。
    pub edit: Option<PropEdit>,
    /// 右パネルに出す保存などの結果。
    pub status: Option<&'static str>,
}

impl AnnotState {
    /// ページの大きさ（表示の pt）をモデルに入れる（開くとき1回）。
    pub fn init_pages(&mut self, sizes: &[(f32, f32)]) {
        self.model.pages = sizes
            .iter()
            .enumerate()
            .filter_map(|(i, s)| Page::new(i, 0, s.0, s.1).ok())
            .collect();
    }

    /// 離したとき。作れたら編集の操作として適用して `true`。付箋・文字は本文の入力待ち（`pending`）にする。
    pub fn commit(&mut self, geom: &PageGeom) -> bool {
        let Some(d) = self.draft.take() else {
            return false;
        };
        // 「文字」は押しただけ（ドラッグしない）でも、その場所から打てる。
        let [x0, y0, x1, y1] = d.preview_rect();
        if d.tool == Tool::Text && (x1 - x0 < MIN_SIZE || y1 - y0 < MIN_SIZE) {
            self.type_at(Tool::Text, geom, d.page, d.start);
            return true;
        }
        let lines = match &self.lines {
            Some((p, l)) if *p == d.page => l.as_slice(),
            _ => &[],
        };
        let Some(mut c) = d.finish(geom, lines) else {
            return false;
        };
        c.annotation.author = user_name();
        c.annotation.modified = pdf_now();
        match d.tool {
            Tool::Note | Tool::Text => {
                self.pending = Some(Pending {
                    created: c,
                    input: LineInput::default(),
                    edit: None,
                    fit: None,
                });
                return true;
            }
            Tool::Stamp => {
                if let Some((name, _)) = STAMP_NAMES.get(self.stamp) {
                    c.annotation.stamp = (*name).to_string();
                }
            }
            _ => {}
        }
        let ok = self.history.apply(&mut self.model, c.op()).is_ok();
        self.changed(ok);
        ok
    }

    /// ページの点 `p`（表示の pt）に、文字か付箋の本文の入力待ちを作る。
    pub fn type_at(&mut self, tool: Tool, geom: &PageGeom, page: usize, p: [f32; 2]) {
        self.draft = Some(Draft {
            tool,
            page,
            start: p,
            cur: [p[0] + 100.0, p[1] + 20.0],
            points: Vec::new(),
        });
        self.commit(geom);
        if let Some(q) = self.pending.as_mut().filter(|_| tool == Tool::Text) {
            q.fit = Some(p);
        }
    }

    /// 注釈 `index` の本文を直し始める。
    pub fn edit_text(&mut self, mode: Mode, index: usize) -> bool {
        let Some(e) = self
            .model
            .annotations
            .get(index)
            .filter(|e| mode.allows_edit() && e.change != Change::Deleted)
        else {
            return false;
        };
        self.pending = Some(Pending {
            input: LineInput::new(lf(&e.value.contents)),
            created: Created {
                annotation: e.value.clone(),
                quads: Vec::new(),
                strokes: Vec::new(),
                line: None,
                arrow: false,
            },
            edit: Some(index),
            fit: None,
        });
        true
    }

    /// 打った文が入るように文字の枠を決める（確定の直前に呼ぶ）。直すときは広げるだけ。
    pub fn fit_pending(&mut self, mode: Mode, geom: &PageGeom) {
        let Some(q) = &mut self.pending else {
            return;
        };
        let text = q.input.committed();
        if q.created.annotation.kind != AnnotationKind::FreeText || text.trim().is_empty() {
            return;
        }
        let (w, h) = text_box(&text);
        let (pw, ph) = geom.display_size();
        let place = |x: f32, y: f32, w: f32, h: f32| {
            let (x, y) = (x.min(pw - w).max(0.0), y.min(ph - h).max(0.0));
            geom.rect_to_user([x, y, (x + w).min(pw), (y + h).min(ph)])
        };
        match (q.edit, q.fit) {
            (None, Some([x, y])) => q.created.annotation.rect = place(x, y, w, h),
            (Some(index), _) if text != lf(&q.created.annotation.contents) => {
                let [x0, y0, x1, y1] = geom.rect_to_display(q.created.annotation.rect);
                let (ow, oh) = (x1 - x0, y1 - y0);
                if w > ow || h > oh {
                    // 枠は透明なので、元に戻す1回目（本文）で見た目は戻る。
                    let rect = place(x0, y0, w.max(ow), h.max(oh));
                    q.created.annotation.rect = rect;
                    self.apply(mode, Op::MoveAnnotation { index, rect });
                }
            }
            _ => {}
        }
    }

    /// 選んだ文字の行（表示の pt の矩形）にマーカー・下線・取り消し線を引く。
    pub fn mark(
        &mut self,
        mode: Mode,
        geom: &PageGeom,
        tool: Tool,
        page: usize,
        rows: &[[f32; 4]],
    ) -> bool {
        if !tool.is_markup() || rows.is_empty() {
            return false;
        }
        let quads: Vec<[f32; 4]> = rows.iter().map(|r| geom.rect_to_user(*r)).collect();
        let a = Annotation {
            rect: bounds(&quads),
            geometry: Geometry::Lines(quads),
            style: None,
            author: user_name(),
            modified: pdf_now(),
            stamp: String::new(),
            kind: tool.kind(),
            page,
            contents: String::new(),
            color: tool.color(),
        };
        self.apply(mode, Op::AddAnnotation(a))
    }

    /// 入力待ちの注釈を本文つきで確定する。空の「文字」は作らない（付箋は空でもよい）。
    /// 適用できなければ `false` で、入力は残る。
    pub fn confirm_text(&mut self, mode: Mode) -> bool {
        let Some(p) = &self.pending else {
            return false;
        };
        let mut a = p.created.annotation.clone();
        let text = p.input.committed();
        if a.kind == AnnotationKind::FreeText && missing_glyph(&text).is_some() {
            self.status = Some(MSG_NO_GLYPH);
            return false;
        }
        if let Some(index) = p.edit {
            let empty = a.kind == AnnotationKind::FreeText && text.trim().is_empty();
            if empty {
                self.status = Some(MSG_EMPTY_TEXT);
            }
            let ok = empty
                || text == lf(&a.contents)
                || self.apply(
                    mode,
                    Op::SetAnnotationContents {
                        index,
                        contents: text,
                    },
                );
            if ok {
                self.pending = None;
            }
            return ok;
        }
        a.contents = text;
        if a.kind == AnnotationKind::FreeText && a.contents.trim().is_empty() {
            self.pending = None;
            return false;
        }
        let ok = self.apply(mode, Op::AddAnnotation(a));
        if ok {
            self.pending = None;
        }
        ok
    }

    fn changed(&mut self, ok: bool) {
        self.dirty |= ok;
        self.edits += u64::from(ok);
    }

    /// 閲覧モードでは拒否し、編集の操作として適用する。
    fn apply(&mut self, mode: Mode, op: Op) -> bool {
        let index = match &op {
            Op::MoveAnnotation { index, .. }
            | Op::SetAnnotationColor { index, .. }
            | Op::SetAnnotationWidth { index, .. }
            | Op::SetAnnotationOpacity { index, .. }
            | Op::SetAnnotationContents { index, .. } => Some(*index),
            _ => None,
        };
        let ok = mode.allows_edit() && self.history.apply(&mut self.model, op).is_ok();
        if let Some(e) = index
            .filter(|_| ok)
            .and_then(|i| self.model.annotations.get_mut(i))
        {
            e.value.modified = pdf_now();
        }
        self.changed(ok);
        ok
    }

    /// 押したとき（道具が無いとき）。注釈に当たれば選んで動かし始めて `true`、当たらなければ選びを外す。
    /// マーカー・下線・取り消し線は動かさない。選ぶだけで `false`（呼んだ側は文字の選択を始める）。
    pub fn select_at(&mut self, mode: Mode, geom: &PageGeom, page: usize, p: [f32; 2]) -> bool {
        if !mode.allows_edit() {
            return false;
        }
        self.moving = None;
        // 選んでいる注釈の右下のつまみは、重なった注釈より先に取る。
        let grip = self.selected.filter(|&i| {
            self.model.annotations.get(i).is_some_and(|e| {
                let [.., x, y] = geom.rect_to_display(e.value.rect);
                e.change != Change::Deleted
                    && e.value.page == page
                    && resizable(&e.value)
                    && dist(p, [x, y]) <= HANDLE_SLOP
            })
        });
        self.selected = grip.or_else(|| hit_test(&self.model.annotations, geom, page, p));
        if let Some(i) = self.selected {
            if matches!(
                self.model.annotations[i].value.kind,
                AnnotationKind::Highlight | AnnotationKind::Underline | AnnotationKind::StrikeOut
            ) {
                return false;
            }
            self.moving = Some(Moving {
                index: i,
                page,
                from: p,
                cur: p,
                rect: self.model.annotations[i].value.rect,
                resize: grip.is_some(),
            });
        }
        self.selected.is_some()
    }

    pub fn drag(&mut self, p: [f32; 2]) {
        if let Some(m) = &mut self.moving {
            m.cur = p;
        }
    }

    /// 離したとき。`MIN_MOVE` 以上動いていれば移動の操作として適用して `true`。
    pub fn drop_move(&mut self, mode: Mode, geom: &PageGeom) -> bool {
        let Some(m) = self.moving.take() else {
            return false;
        };
        if dist(m.from, m.cur) < MIN_MOVE {
            return false;
        }
        let rect = m.target(geom);
        self.apply(
            mode,
            Op::MoveAnnotation {
                index: m.index,
                rect,
            },
        )
    }

    /// 現在のページの注釈を順に選ぶ（キーボードだけで選ぶ道。端は回る）。無ければ false。
    pub fn select_step(&mut self, mode: Mode, page: usize, forward: bool) -> bool {
        if !mode.allows_edit() {
            return false;
        }
        let ids: Vec<usize> = self
            .model
            .annotations
            .iter()
            .enumerate()
            .filter(|(_, e)| e.change != Change::Deleted && e.value.page == page)
            .map(|(i, _)| i)
            .collect();
        let (Some(&first), Some(&last)) = (ids.first(), ids.last()) else {
            return false;
        };
        let pos = self.selected.and_then(|c| ids.iter().position(|&i| i == c));
        self.selected = Some(match (pos, forward) {
            (None, true) => first,
            (None, false) => last,
            (Some(p), true) => ids[(p + 1) % ids.len()],
            (Some(p), false) => ids[(p + ids.len() - 1) % ids.len()],
        });
        self.moving = None;
        true
    }

    /// 選んでいる注釈を表示の向きに `dx`・`dy`（pt。右・下が正）動かす。ページの外へは出さない。
    pub fn nudge_selected(&mut self, mode: Mode, geom: &PageGeom, dx: f32, dy: f32) -> bool {
        let Some(index) = self.selected else {
            return false;
        };
        let rect = self.model.annotations[index].value.rect;
        let moved = moved_rect(geom, rect, [0.0, 0.0], [dx, dy]);
        let norm = [
            rect[0].min(rect[2]),
            rect[1].min(rect[3]),
            rect[0].max(rect[2]),
            rect[1].max(rect[3]),
        ];
        moved != norm && self.apply(mode, Op::MoveAnnotation { index, rect: moved })
    }

    /// 選んでいる署名などの右下を `dx`・`dy`（表示の pt）だけ引いた大きさにする（キーボードの道）。
    pub fn resize_selected(&mut self, mode: Mode, geom: &PageGeom, dx: f32, dy: f32) -> bool {
        let Some((index, a)) = self
            .selected
            .and_then(|i| Some((i, &self.model.annotations.get(i)?.value)))
            .filter(|(_, a)| resizable(a))
        else {
            return false;
        };
        let rect = resized_rect(geom, a.rect, [0.0, 0.0], [dx, dy]);
        let same = rect.iter().zip(a.rect).all(|(a, b)| (a - b).abs() < 0.01);
        !same && self.apply(mode, Op::MoveAnnotation { index, rect })
    }

    pub fn delete_selected(&mut self, mode: Mode) -> bool {
        let Some(i) = self.selected else {
            return false;
        };
        let ok = self.apply(mode, Op::DeleteAnnotation(i));
        if ok {
            self.selected = None;
        }
        ok
    }

    /// 画面に残る注釈の数。
    pub fn live(&self) -> usize {
        let all = self.model.annotations.iter();
        all.filter(|e| e.change != Change::Deleted).count()
    }

    pub fn set_color(&mut self, mode: Mode, color: [f32; 3]) -> bool {
        self.selected
            .is_some_and(|index| self.apply(mode, Op::SetAnnotationColor { index, color }))
    }

    /// 太さを `delta` だけ動かす（`WIDTH_MIN`〜`WIDTH_MAX`）。
    pub fn nudge_width(&mut self, mode: Mode, delta: f32) -> bool {
        let Some(index) = self.selected else {
            return false;
        };
        let width = stepped(
            style_of(&self.model.annotations[index].value).0,
            delta,
            WIDTH_MIN,
            WIDTH_MAX,
        );
        self.apply(mode, Op::SetAnnotationWidth { index, width })
    }

    /// 透明度を `delta` だけ動かす（`OPACITY_MIN`〜1）。
    pub fn nudge_opacity(&mut self, mode: Mode, delta: f32) -> bool {
        let Some(index) = self.selected else {
            return false;
        };
        let opacity = stepped(
            style_of(&self.model.annotations[index].value).1,
            delta,
            OPACITY_MIN,
            1.0,
        );
        self.apply(mode, Op::SetAnnotationOpacity { index, opacity })
    }

    /// 一覧に出す注釈の番号（ページ順。同じページは作った順）。
    pub fn listed(&self) -> Vec<usize> {
        let mut ids: Vec<usize> = (0..self.model.annotations.len())
            .filter(|&i| self.model.annotations[i].change != Change::Deleted)
            .collect();
        ids.sort_by_key(|&i| self.model.annotations[i].value.page);
        ids
    }

    /// 選んでいる注釈の値を打ち込み始める。
    pub fn edit_prop(&mut self, mode: Mode, prop: Prop) -> bool {
        let Some(index) = self.selected.filter(|_| mode.allows_edit()) else {
            return false;
        };
        let a = &self.model.annotations[index].value;
        let (width, opacity) = style_of(a);
        let before = match prop {
            Prop::Memo => a.contents.clone(),
            Prop::Width => format!("{width:.1}"),
            Prop::Opacity => format!("{:.0}", opacity * 100.0),
        };
        self.edit = Some(PropEdit {
            prop,
            index,
            input: LineInput::new(before.clone()),
            before,
        });
        true
    }

    /// 打ち込みを確定する。`Err` は状態に出す文（長すぎるメモだけは打ち込みを残す）。
    pub fn commit_prop(&mut self, mode: Mode) -> Result<(), &'static str> {
        let Some(e) = self.edit.take() else {
            return Ok(());
        };
        let text = e.input.committed();
        let index = e.index;
        if text == e.before {
            return Ok(());
        }
        let op = match e.prop {
            Prop::Memo => {
                if text.len() > ppew_pdfcore::model::MAX_VALUE_LEN {
                    self.edit = Some(e);
                    return Err(MSG_MEMO_LONG);
                }
                let free = self
                    .model
                    .annotations
                    .get(index)
                    .is_some_and(|a| a.value.kind == AnnotationKind::FreeText);
                if free && text.trim().is_empty() {
                    return Err(MSG_EMPTY_TEXT);
                }
                if free && missing_glyph(&text).is_some() {
                    self.edit = Some(e);
                    return Err(MSG_NO_GLYPH);
                }
                Op::SetAnnotationContents {
                    index,
                    contents: text,
                }
            }
            Prop::Width => Op::SetAnnotationWidth {
                index,
                width: parse_number(&text)
                    .ok_or(MSG_NOT_NUMBER)?
                    .clamp(WIDTH_MIN, WIDTH_MAX),
            },
            Prop::Opacity => Op::SetAnnotationOpacity {
                index,
                opacity: (parse_number(&text).ok_or(MSG_NOT_NUMBER)? / 100.0)
                    .clamp(OPACITY_MIN, 1.0),
            },
        };
        self.apply(mode, op);
        Ok(())
    }

    /// フォームの記入を編集の操作として履歴に入れる（注釈と同じ履歴・同じ ⌘Z）。
    /// 欄の値をまとめて1手で変える。
    pub fn set_fields(&mut self, mode: Mode, values: Vec<(usize, String)>) -> bool {
        self.apply(mode, Op::SetFieldValues(values))
    }

    pub fn undo(&mut self, mode: Mode) -> bool {
        let ok = mode.allows_edit() && self.history.undo(&mut self.model).unwrap_or(false);
        self.after_history(ok)
    }

    pub fn redo(&mut self, mode: Mode) -> bool {
        let ok = mode.allows_edit() && self.history.redo(&mut self.model).unwrap_or(false);
        self.after_history(ok)
    }

    fn after_history(&mut self, ok: bool) -> bool {
        self.changed(ok);
        self.moving = None;
        // 番号が無くなった・削除済みになった選びは外す。
        let live = |i: usize| {
            self.model
                .annotations
                .get(i)
                .is_some_and(|e| e.change != Change::Deleted)
        };
        if self.selected.is_some_and(|i| !live(i)) {
            self.selected = None;
        }
        ok
    }

    /// ファイルを開き直した後: 注釈は元の PDF に入ったので、編集の状態を空にする（ページの大きさは残す）。
    pub fn saved(&mut self) {
        self.model.annotations.clear();
        self.history = History::new();
        self.pending = None;
        self.edit = None;
        self.selected = None;
        self.moving = None;
        self.dirty = false;
    }
}

#[cfg(test)]
mod tests;

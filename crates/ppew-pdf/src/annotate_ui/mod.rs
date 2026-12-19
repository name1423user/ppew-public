//! 注釈の道具と作成中の決まり（PD-M3-2e、AC-007・AC-030）。ウィンドウなしでテストできる純粋な形。
//! 座標は「表示の pt」（見た目の向きの左上が原点、`Doc::sizes` と同じ）で持ち、確定のときだけ PDF の用紙の座標に直す。
//! ページの原点と回転は `PageGeom`（ppew-pdfcore の `page_geometry` の値）で扱う。

use ppew_pdfcore::edit::{History, Op};
use ppew_pdfcore::model::{Change, Entry, Model, Page};
use ppew_pdfcore::save::{
    Annotation, AnnotationKind, Geometry, LineEnding, MAX_INK_POINTS, STAMP_NAMES,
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
                if w < MIN_SIZE {
                    return None;
                }
                let rows = selected_rows(r, lines);
                if rows.is_empty() {
                    // 文字の無い場所は矩形で（高さも要る）。
                    if h < MIN_SIZE {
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

/// ドラッグの矩形に触れた行の矩形（表示の pt）。最初と最後の行はドラッグの左右で切る。
pub fn selected_rows(drag: [f32; 4], lines: &[TextLine]) -> Vec<[f32; 4]> {
    let mut hit: Vec<[f32; 4]> = lines
        .iter()
        .map(|l| {
            let fs = l.font_size as f32;
            [
                l.x0 as f32,
                l.baseline as f32 - 0.8 * fs,
                l.x1 as f32,
                l.baseline as f32 + 0.2 * fs,
            ]
        })
        .filter(|r| r[0] < drag[2] && r[2] > drag[0] && r[1] < drag[3] && r[3] > drag[1])
        .collect();
    hit.sort_by(|a, b| a[1].total_cmp(&b[1]).then(a[0].total_cmp(&b[0])));
    let n = hit.len();
    for (i, r) in hit.iter_mut().enumerate() {
        if i == 0 {
            r[0] = r[0].max(drag[0]);
        }
        if i + 1 == n {
            r[2] = r[2].min(drag[2]);
        }
    }
    hit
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
pub const PALETTE: [(&str, [f32; 3]); 6] = [
    ("赤", [0.85, 0.1, 0.1]),
    ("黄", [1.0, 0.9, 0.0]),
    ("緑", [0.1, 0.65, 0.2]),
    ("青", [0.1, 0.35, 0.85]),
    ("黒", [0.0, 0.0, 0.0]),
    ("白", [1.0, 1.0, 1.0]),
];

/// 押した点（表示の pt）にある、この画面で作った新規の注釈。重なっていたら後に作ったもの（上）。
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
        e.change == Change::New
            && a.page == page
            && ux >= r[0].min(r[2]) - HIT_SLOP
            && ux <= r[0].max(r[2]) + HIT_SLOP
            && uy >= r[1].min(r[3]) - HIT_SLOP
            && uy <= r[1].max(r[3]) + HIT_SLOP
    })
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
}

/// 本文の入力を待っている注釈（付箋・文字）。
pub struct Pending {
    pub created: Created,
    // shortcut: 1行だけ（`LineInput` は改行を入れない）。複数行が要るなら段落の入力欄を作る。
    pub input: LineInput,
}

/// 注釈まわりの画面の状態。確定した注釈は `model` に入り、保存（2d の `save_changes`）は後の手順で配線する。
#[derive(Default)]
pub struct AnnotState {
    /// 道具の列を開いているか。
    pub menu: bool,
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
    /// 選んでいる注釈（`model.annotations` の番号）。
    pub selected: Option<usize>,
    pub moving: Option<Moving>,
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
        let lines = match &self.lines {
            Some((p, l)) if *p == d.page => l.as_slice(),
            _ => &[],
        };
        let Some(mut c) = d.finish(geom, lines) else {
            return false;
        };
        match d.tool {
            Tool::Note | Tool::Text => {
                self.pending = Some(Pending {
                    created: c,
                    input: LineInput::default(),
                });
                return true;
            }
            Tool::Stamp => {
                if let Some((name, _)) = STAMP_NAMES.get(self.stamp) {
                    c.annotation.contents = (*name).to_string();
                }
            }
            _ => {}
        }
        let ok = self.history.apply(&mut self.model, c.op()).is_ok();
        self.dirty |= ok;
        ok
    }

    /// 入力待ちの注釈を本文つきで確定する。空の「文字」は作らない（付箋は空でもよい）。
    /// 適用できなければ `false` で、入力は残る。
    pub fn confirm_text(&mut self, mode: Mode) -> bool {
        let Some(p) = &self.pending else {
            return false;
        };
        let mut a = p.created.annotation.clone();
        a.contents = p.input.text().to_string();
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

    /// 閲覧モードでは拒否し、編集の操作として適用する。
    fn apply(&mut self, mode: Mode, op: Op) -> bool {
        let ok = mode.allows_edit() && self.history.apply(&mut self.model, op).is_ok();
        self.dirty |= ok;
        ok
    }

    /// 押したとき（道具が無いとき）。注釈に当たれば選んで動かし始め、当たらなければ選びを外す。
    pub fn select_at(&mut self, mode: Mode, geom: &PageGeom, page: usize, p: [f32; 2]) -> bool {
        if !mode.allows_edit() {
            return false;
        }
        self.moving = None;
        self.selected = hit_test(&self.model.annotations, geom, page, p);
        if let Some(i) = self.selected {
            self.moving = Some(Moving {
                index: i,
                page,
                from: p,
                cur: p,
                rect: self.model.annotations[i].value.rect,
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
        let rect = moved_rect(geom, m.rect, m.from, m.cur);
        self.apply(
            mode,
            Op::MoveAnnotation {
                index: m.index,
                rect,
            },
        )
    }

    /// 現在のページの新規の注釈を順に選ぶ（キーボードだけで選ぶ道。端は回る）。無ければ false。
    pub fn select_step(&mut self, mode: Mode, page: usize, forward: bool) -> bool {
        if !mode.allows_edit() {
            return false;
        }
        let ids: Vec<usize> = self
            .model
            .annotations
            .iter()
            .enumerate()
            .filter(|(_, e)| e.change == Change::New && e.value.page == page)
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

    pub fn undo(&mut self, mode: Mode) -> bool {
        let ok = mode.allows_edit() && self.history.undo(&mut self.model).unwrap_or(false);
        self.after_history(ok)
    }

    pub fn redo(&mut self, mode: Mode) -> bool {
        let ok = mode.allows_edit() && self.history.redo(&mut self.model).unwrap_or(false);
        self.after_history(ok)
    }

    fn after_history(&mut self, ok: bool) -> bool {
        self.dirty |= ok;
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

    /// 保存した後: 注釈は元の PDF に入ったので、編集の状態を空にする（ページの大きさは残す）。
    pub fn saved(&mut self) {
        self.model.annotations.clear();
        self.history = History::new();
        self.pending = None;
        self.selected = None;
        self.moving = None;
        self.dirty = false;
    }
}

/// 保存の前の控え。同じフォルダに `<名前>.bak`、あれば `<名前>.bak.2`、`.bak.3`…（既存の控えは上書きしない）。
/// 控えを作れなければ Err（呼ぶ側は保存しない）。
pub fn make_backup(path: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    for n in 1..1000u32 {
        let suffix = if n == 1 {
            ".bak".to_string()
        } else {
            format!(".bak.{n}")
        };
        let dest = path.with_file_name(format!("{name}{suffix}"));
        let mut out = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&dest)
        {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let copied =
            std::fs::File::open(path).and_then(|mut src| std::io::copy(&mut src, &mut out));
        if let Err(e) = copied.and_then(|_| out.sync_all()) {
            drop(out);
            let _ = std::fs::remove_file(&dest);
            return Err(e);
        }
        return Ok(dest);
    }
    Err(std::io::Error::other("控えの名前が尽きました"))
}

/// 同じフォルダの一時ファイルに書き切ってから `path` と差し替える（元のファイルを書きかけにしない）。
/// シンボリックリンクは指す先を差し替える。一時ファイルは新しく作り、既にあれば失敗する。
pub fn write_replace(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let target = std::fs::canonicalize(path)?;
    let perms = std::fs::metadata(&target)?.permissions();
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let tmp = target.with_file_name(format!(".{name}.{}.{nanos}.tmp", std::process::id()));
    let r = (|| {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.set_permissions(perms)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, &target)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

#[cfg(test)]
mod tests;

//! 文字の編集の状態（M3-T03、AC-005 / AC-006）。カーソル・選択・入力・削除・書式・IME の変換中の文字。
//!
//! ウィンドウに依存しない。キー操作は資料モデルと履歴（`History`）と一覧への影響（`Effects`）に
//! ppew-core::edit の操作として適用し、カーソルを動かす。画面（`viewer`）は結果の影響で描き直すだけ。
//! 位置は段落の番号と段落の中のバイト位置（[`TextPos`]）。IME には段落を `"\n"` でつないだ1つの文字列
//! （変換中の文字を差し込んだもの）を UTF-16 の位置で見せる。

use std::ops::Range;

use ppew_core::display_list::{Affine, Point, Size};
use ppew_core::edit::{
    EditError, Format, History, Op, ShapeAddr, TextPos, TextTarget, TypingGroup, TypingKind,
    bullet_op, delete_range_op, format_op, level_op, merge_paragraph_op, split_paragraph_op,
    text_body,
};
use ppew_core::layout::{
    FontSystem, TextBoxLayout, invert, layout_text_box, mul, shape_affine, table_cell_at,
    table_cell_rect, table_text, transform_point,
};
use ppew_core::model::{
    Align, AutoFit, Bullet, Emu, Paragraph, Presentation, Rect, RunProps, Shape, ShapeKind, Table,
    TextBody, Transform, VerticalAnchor,
};

use crate::slide_ops::{Effect, Effects};

/// 編集を当てる先（資料・履歴・一覧への影響）。
pub struct EditCtx<'a> {
    pub pres: &'a mut Presentation,
    pub history: &'a mut History,
    pub effects: &'a mut Effects,
}

/// カーソルの動かし方。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    Up,
    Down,
    /// 段落の頭・終わり。
    Home,
    End,
    /// 文字全体の頭・終わり。
    Start,
    Finish,
}

/// 切り替える書式（⌘B・⌘I・⌘U）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    Bold,
    Italic,
    Underline,
}

/// IME で変換中の文字（資料には入れず、カーソルの所に重ねて出す）。`selected` は文字の中のバイト範囲。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marked {
    pub text: String,
    pub selected: Range<usize>,
}

/// 文字の編集中の状態。
#[derive(Clone, Debug)]
pub struct TextEditor {
    pub target: TextTarget,
    /// 選択の起点（選択が無ければ `cursor` と同じ）。
    pub anchor: TextPos,
    pub cursor: TextPos,
    /// 上下の移動で保つ横位置（文字の枠の座標）。
    goal_x: Option<f32>,
    pub marked: Option<Marked>,
    /// その場に作ったばかりの枠で、まだ何も打っていない。最初の入力は枠の追加と同じ「元に戻す」に入れる。
    pub fresh: bool,
    typing: TypingGroup,
    /// 何も選ばずに指定した書式。次に打つ文字に当てる（カーソルを動かすと消える）。
    pending: Vec<Format>,
}

/// 手順を1回の元に戻すにまとめて適用する（最初の手順だけ `merge_first` に従う）。
struct Steps<'c, 'a> {
    ctx: &'c mut EditCtx<'a>,
    merge_first: bool,
    started: bool,
    out: Vec<Effect>,
}

impl Steps<'_, '_> {
    fn step(&mut self, op: Op) -> Result<(), EditError> {
        let ops = vec![op];
        if self.started || self.merge_first {
            self.ctx.history.apply_merged(self.ctx.pres, ops.clone())?;
            self.out.extend(self.ctx.effects.merged(&ops));
        } else {
            self.ctx.history.apply_group(self.ctx.pres, ops.clone())?;
            self.out.extend(self.ctx.effects.applied(&ops));
        }
        self.started = true;
        Ok(())
    }
}

fn steps<'c, 'a>(ctx: &'c mut EditCtx<'a>, merge_first: bool) -> Steps<'c, 'a> {
    Steps {
        ctx,
        merge_first,
        started: false,
        out: Vec::new(),
    }
}

/// 段落の文字（ランをつないだもの）。
pub fn paragraph_text(p: &Paragraph) -> String {
    p.runs.iter().map(|r| r.text.as_str()).collect()
}

fn para_len(body: Option<&TextBody>, i: usize) -> usize {
    body.and_then(|b| b.paragraphs.get(i))
        .map_or(0, |p| p.runs.iter().map(|r| r.text.len()).sum())
}

// shortcut: 1文字は char 単位（結合文字・絵文字の連結は分かれる）。困ったら書記素の境目にする。
fn prev_boundary(text: &str, off: usize) -> usize {
    text.get(..off)
        .and_then(|s| s.char_indices().last())
        .map_or(0, |(i, _)| i)
}

fn next_boundary(text: &str, off: usize) -> usize {
    text.get(off..)
        .and_then(|s| s.chars().next())
        .map_or(off, |c| off + c.len_utf8())
}

/// 文字全体の頭と終わり。
pub fn whole_range(body: &TextBody) -> (TextPos, TextPos) {
    let last = body.paragraphs.len().saturating_sub(1);
    (
        TextPos::default(),
        TextPos {
            paragraph: last,
            offset: para_len(Some(body), last),
        },
    )
}

/// 位置の文字の書式（選択の頭の次の文字。段落の終わりなら直前の文字、空の段落なら末尾の書式）。
pub fn props_at(body: &TextBody, pos: TextPos) -> Option<RunProps> {
    let p = body.paragraphs.get(pos.paragraph)?;
    let mut start = 0;
    for r in &p.runs {
        let end = start + r.text.len();
        if pos.offset < end {
            return Some(r.props.clone());
        }
        start = end;
    }
    Some(p.runs.last().map_or(&p.end_props, |r| &r.props).clone())
}

/// 図形を選んだだけ（文字の編集に入っていない）ときの書式: 文字全体に当てる。
pub fn format_whole_op(
    pres: &Presentation,
    target: &TextTarget,
    format: &Format,
) -> Result<Op, EditError> {
    let body = text_body(pres, target).ok_or(EditError::WrongTarget)?;
    let (s, e) = whole_range(body);
    format_op(pres, target, s, e, format)
}

/// 図形を選んだだけのときの切り替え。文字全体の先頭の書式で、付けるか外すかを決める。
pub fn toggle_whole_op(
    pres: &Presentation,
    target: &TextTarget,
    which: Toggle,
) -> Result<Op, EditError> {
    let body = text_body(pres, target).ok_or(EditError::WrongTarget)?;
    let cur = props_at(body, TextPos::default()).unwrap_or_default();
    format_whole_op(pres, target, &toggled(&cur, which))
}

/// 図形を選んだだけのときの箇条書きの切り替え（全段落）。
pub fn bullet_whole_op(pres: &Presentation, target: &TextTarget) -> Result<Op, EditError> {
    let body = text_body(pres, target).ok_or(EditError::WrongTarget)?;
    let on = body.paragraphs.first().is_some_and(|p| p.bullet.is_some());
    bullet_op(pres, target, 0..body.paragraphs.len(), next_bullet(on))
}

/// `paragraphs` の段落のそろえを `align` にする操作（もう同じ段落は触らない）。
pub fn align_ops(
    pres: &Presentation,
    target: &TextTarget,
    paragraphs: Range<usize>,
    align: Align,
) -> Vec<Op> {
    let Some(body) = text_body(pres, target) else {
        return Vec::new();
    };
    body.paragraphs
        .iter()
        .enumerate()
        .filter(|(i, p)| paragraphs.contains(i) && p.align != align)
        .map(|(i, p)| Op::ReplaceParagraph {
            target: target.clone(),
            paragraph: i,
            new: Box::new(Paragraph { align, ..p.clone() }),
        })
        .collect()
}

pub fn toggled(cur: &RunProps, which: Toggle) -> Format {
    match which {
        Toggle::Bold => Format::Bold(!cur.bold),
        Toggle::Italic => Format::Italic(!cur.italic),
        Toggle::Underline => Format::Underline(!cur.underline),
    }
}

fn next_bullet(on: bool) -> Option<Bullet> {
    (!on).then(|| Bullet::Char("•".into()))
}

/// 文字の無い図形・段落の無い文字・ノートの無いスライドに、空の段落を1つ用意する操作（無ければ `None`）。
fn ensure_paragraph_op(pres: &Presentation, target: &TextTarget) -> Result<Option<Op>, EditError> {
    match text_body(pres, target) {
        Some(b) if !b.paragraphs.is_empty() => Ok(None),
        Some(b) => {
            let mut body = b.clone();
            body.paragraphs.push(Paragraph::default());
            Ok(Some(Op::ReplaceTextBody {
                target: target.clone(),
                new: Box::new(body),
            }))
        }
        None if target.is_notes() => {
            // ノートの無いスライドに書き始める（M7-T03）。
            let slide = target.shape.slide;
            pres.slides.get(slide).ok_or(EditError::WrongTarget)?;
            Ok(Some(Op::SetNotes {
                slide,
                notes: Some(crate::notes_pane::new_notes(pres)),
            }))
        }
        None => {
            let shape = shape_at(pres, &target.shape)
                .filter(|_| target.cell.is_none())
                .ok_or(EditError::WrongTarget)?;
            let mut shape = shape.clone();
            if crate::connector::is_connector(&shape) {
                return Err(EditError::WrongTarget); // 線には文字を打てない
            }
            let ShapeKind::Geometry(g) = &mut shape.kind else {
                return Err(EditError::WrongTarget);
            };
            // PowerPoint で図形に文字を打ったときと同じ既定（内側の余白 0.25cm / 0.13cm、上下中央、中央揃え）。
            g.text = Some(TextBody {
                insets: [Emu(91_440), Emu(45_720), Emu(91_440), Emu(45_720)],
                anchor: VerticalAnchor::Middle,
                wrap: true,
                paragraphs: vec![Paragraph {
                    align: Align::Center,
                    line_spacing: 1.0,
                    ..Paragraph::default()
                }],
                ..TextBody::default()
            });
            Ok(Some(Op::ReplaceShape {
                shape: target.shape.clone(),
                new: Box::new(shape),
            }))
        }
    }
}

/// `addr` の図形。グループの中へは降りる（編集の操作と同じく、SmartArt の中へは降りない）。
pub fn shape_at<'a>(pres: &'a Presentation, addr: &ShapeAddr) -> Option<&'a Shape> {
    let (first, rest) = addr.path.split_first()?;
    let mut shape = pres.slides.get(addr.slide)?.shapes.get(*first)?;
    for &i in rest {
        let ShapeKind::Group { children, .. } = &shape.kind else {
            return None;
        };
        shape = children.get(i)?;
    }
    Some(shape)
}

/// グループの中の座標 → 親の座標（ポイント）。描画（ppew-core の非公開の `group_affine`）と同じで、
/// テストで描画命令と突き合わせる。
fn group_affine(t: &Transform, child: &Rect) -> Affine {
    let scale = |to: Emu, from: Emu| {
        if from.0 == 0 {
            1.0
        } else {
            to.0 as f32 / from.0 as f32
        }
    };
    let (sx, sy) = (
        scale(t.rect.width, child.width),
        scale(t.rect.height, child.height),
    );
    let to_child = mul(
        Affine([sx, 0.0, 0.0, sy, 0.0, 0.0]),
        Affine::translate(-child.x.to_points(), -child.y.to_points()),
    );
    mul(shape_affine(t, true), to_child)
}

/// 図形の文字・セルの「枠の座標 → スライドの座標（ポイント）」の変換と、枠の大きさ。描画と同じ。
/// ノートは扱わない。
pub fn text_frame(pres: &Presentation, target: &TextTarget) -> Option<(Affine, Size)> {
    let (first, rest) = target.shape.path.split_first()?;
    let mut shape = pres.slides.get(target.shape.slide)?.shapes.get(*first)?;
    let mut outer = Affine::IDENTITY;
    for &i in rest {
        let ShapeKind::Group {
            child_rect,
            children,
        } = &shape.kind
        else {
            return None;
        };
        outer = mul(outer, group_affine(&shape.transform, child_rect));
        shape = children.get(i)?;
    }
    let t = &shape.transform;
    let base = mul(outer, shape_affine(t, false));
    match (&shape.kind, target.cell) {
        (ShapeKind::Table(table), Some((r, c))) => {
            let rc = table_cell_rect(table, r, c)?;
            let size = Size {
                width: rc.width,
                height: rc.height,
            };
            Some((mul(base, Affine::translate(rc.x, rc.y)), size))
        }
        (kind, _) => {
            let size = Size {
                width: t.rect.width.to_points(),
                height: t.rect.height.to_points(),
            };
            let ShapeKind::Geometry(g) = kind else {
                return Some((base, size));
            };
            let (at, inner) = ppew_core::layout::text_rect(g, size);
            Some((mul(base, Affine::translate(at.x, at.y)), inner))
        }
    }
}

/// 画面の配置に使う文字（表の様式の見出しは白の太字）。
pub fn display_body(pres: &Presentation, target: &TextTarget) -> Option<TextBody> {
    if let (Some((r, c)), Some(ShapeKind::Table(t))) =
        (target.cell, shape_at(pres, &target.shape).map(|s| &s.kind))
    {
        return ppew_core::layout::table_text(t, r, c).map(|b| b.into_owned());
    }
    text_body(pres, target).cloned()
}

/// 図形の文字を配置する大きさ（プリセット形状の文字の枠）。
pub(crate) fn text_box_size(shape: &Shape) -> Size {
    let size = Size {
        width: shape.transform.rect.width.to_points(),
        height: shape.transform.rect.height.to_points(),
    };
    match &shape.kind {
        ShapeKind::Geometry(g) => ppew_core::layout::text_rect(g, size).1,
        _ => size,
    }
}

/// スライドの点（EMU）にある文字の場所。直下の図形は枠（選択の当たりと同じ）、グループの中の図形は
/// 回転・拡大を含めた実際の形で当てる。表ならその点のセル。上の図形が文字を持てなければ `None`。
pub fn text_target_at(pres: &Presentation, slide: usize, p: (i64, i64)) -> Option<TextTarget> {
    let q = Point {
        x: Emu(p.0).to_points(),
        y: Emu(p.1).to_points(),
    };
    let shapes = &pres.slides.get(slide)?.shapes;
    for (i, shape) in shapes.iter().enumerate().rev() {
        if shape.inherited {
            continue;
        }
        let group = matches!(shape.kind, ShapeKind::Group { .. });
        let r = shape.transform.rect;
        let inside =
            p.0 >= r.x.0 && p.1 >= r.y.0 && p.0 <= r.x.0 + r.width.0 && p.1 <= r.y.0 + r.height.0;
        let path = if group {
            child_at(shape, Affine::IDENTITY, q).map(|mut path| {
                path.insert(0, i);
                path
            })
        } else {
            inside.then(|| vec![i])
        };
        match path {
            Some(path) => return target_of(pres, ShapeAddr { slide, path }, q),
            // グループの枠の中で子の無い所は、下の図形に通さない。
            None if inside => return None,
            None => {}
        }
    }
    None
}

/// グループの中で点 `q` にある一番上の図形（グループの中の番号の列）。
fn child_at(group: &Shape, outer: Affine, q: Point) -> Option<Vec<usize>> {
    let ShapeKind::Group {
        child_rect,
        children,
    } = &group.kind
    else {
        return None;
    };
    let outer = mul(outer, group_affine(&group.transform, child_rect));
    for (i, child) in children.iter().enumerate().rev() {
        if child.inherited {
            continue;
        }
        if matches!(child.kind, ShapeKind::Group { .. }) {
            if let Some(mut path) = child_at(child, outer, q) {
                path.insert(0, i);
                return Some(path);
            }
            continue;
        }
        let t = &child.transform;
        let Some(inv) = invert(mul(outer, shape_affine(t, false))) else {
            continue;
        };
        let l = transform_point(inv, q);
        if l.x >= 0.0
            && l.y >= 0.0
            && l.x <= t.rect.width.to_points()
            && l.y <= t.rect.height.to_points()
        {
            return Some(vec![i]);
        }
    }
    None
}

fn target_of(pres: &Presentation, addr: ShapeAddr, q: Point) -> Option<TextTarget> {
    let cell = match &shape_at(pres, &addr)?.kind {
        ShapeKind::Table(table) => {
            let whole = TextTarget {
                shape: addr.clone(),
                cell: None,
            };
            let (to_slide, _) = text_frame(pres, &whole)?;
            Some(table_cell_at(table, transform_point(invert(to_slide)?, q))?)
        }
        _ => None,
    };
    let target = TextTarget { shape: addr, cell };
    editable(pres, &target).then_some(target)
}

/// Tab（`back` なら Shift+Tab）で移る先のセル。結合で隠れたセルは飛ばす。端なら `None`。
pub fn next_cell(table: &Table, at: (usize, usize), back: bool) -> Option<(usize, usize)> {
    let cells: Vec<(usize, usize)> = table
        .rows
        .iter()
        .enumerate()
        .flat_map(|(r, row)| {
            let shown = row.cells.iter().enumerate().filter(|(_, c)| !c.merged);
            shown.map(move |(c, _)| (r, c))
        })
        .collect();
    if back {
        cells.into_iter().rev().find(|&c| c < at)
    } else {
        cells.into_iter().find(|&c| c > at)
    }
}

/// 打った文字が枠からはみ出していれば、下へ伸ばす操作。「図形を文字に合わせる」枠（`spAutoFit`）と
/// 表の行（PowerPoint と同じく高さは下限）が伸びる。「はみ出す場合は縮小」の枠（`normAutofit`）は
/// 縮小率を計算し直す。合わせない指定の枠とノートは変えない。
pub fn grow_ops(pres: &Presentation, fonts: &mut FontSystem, target: &TextTarget) -> Vec<Op> {
    if let Some(cell) = target.cell {
        return grow_row(pres, fonts, &target.shape, cell).unwrap_or_default();
    }
    grow_op(pres, fonts, target)
        .or_else(|| shrink_op(pres, fonts, target))
        .into_iter()
        .collect()
}

/// 文字が枠に収まる一番大きい縮小率にする（PowerPoint と同じく 2.5% きざみ、行間は 20% まで詰める）。
/// 文字が減れば戻る。
fn shrink_op(pres: &Presentation, fonts: &mut FontSystem, target: &TextTarget) -> Option<Op> {
    if target.is_notes() {
        return None;
    }
    let shape = shape_at(pres, &target.shape)?;
    let now = text_body(pres, target)?;
    if !matches!(now.autofit, AutoFit::Shrink { .. }) {
        return None;
    }
    let size = text_box_size(shape);
    let room = size.height * 12_700.0;
    let mut body = now.clone();
    // 100% から 10% まで
    for step in 0u8..=36 {
        // 保存の値（10万分率）と読み直しで同じになる割り方
        let font_scale = f32::from(1000 - 25 * u16::from(step)) / 1000.0;
        body.autofit = if step == 0 {
            AutoFit::Shrink {
                font_scale: 1.0,
                line_spacing_reduction: 0.0,
            }
        } else {
            AutoFit::Shrink {
                font_scale,
                line_spacing_reduction: if step < 4 { 0.1 } else { 0.2 },
            }
        };
        // 丸めの差（0.5pt まで）は収まっているとみなす
        if text_need(fonts, &body, size)? <= room + 6_350.0 {
            break;
        }
    }
    (body.autofit != now.autofit).then(|| Op::ReplaceTextBody {
        target: target.clone(),
        new: Box::new(body),
    })
}

/// 開いた直後に、文字がはみ出す表の行を伸ばす。行の高さは下限（PowerPoint と同じ）で、ほかのソフトが
/// 作ったファイルは文字より低いことがある。開いた時の資料モデルごと直すので、表を編集しない限り
/// ファイルは変わらない。
pub fn fit_table_rows(pres: &mut Presentation, fonts: &mut FontSystem) {
    fn tables(shapes: &[Shape], at: &mut Vec<usize>, out: &mut Vec<(Vec<usize>, usize, usize)>) {
        for (i, s) in shapes.iter().enumerate().filter(|(_, s)| !s.inherited) {
            at.push(i);
            match &s.kind {
                ShapeKind::Group { children, .. } => tables(children, at, out),
                ShapeKind::Table(t) => {
                    for (r, row) in t.rows.iter().enumerate() {
                        for (c, cell) in row.cells.iter().enumerate() {
                            let typed = cell.text.paragraphs.iter().any(|p| !p.runs.is_empty());
                            if typed && !cell.merged {
                                out.push((at.clone(), r, c));
                            }
                        }
                    }
                }
                _ => {}
            }
            at.pop();
        }
    }
    let mut history = History::new();
    for slide in 0..pres.slides.len() {
        let mut cells = Vec::new();
        tables(&pres.slides[slide].shapes, &mut Vec::new(), &mut cells);
        for (path, r, c) in cells {
            let addr = ShapeAddr { slide, path };
            for op in grow_row(pres, fonts, &addr, (r, c)).unwrap_or_default() {
                // 断られる操作は無い（今ある図形の大きさだけを変える）
                let _ = history.apply(pres, op);
            }
        }
    }
}

/// 寸法 `size` の枠に上寄せで置いたときに文字が必要とする高さ（EMU、下の余白まで）。
fn text_need(fonts: &mut FontSystem, body: &TextBody, size: Size) -> Option<f32> {
    let body = TextBody {
        anchor: VerticalAnchor::Top,
        ..body.clone()
    };
    let layout = layout_text_box(fonts, &body, size);
    let last = layout.paragraph_count().checked_sub(1)?;
    let end = layout.caret(TextPos {
        paragraph: last,
        offset: layout.paragraph_len(last),
    });
    Some((end.y + end.height) * 12_700.0 + body.insets[3].0 as f32)
}

/// 文字がセルより高ければ、そのセルの最後の行を高くし、表の枠も同じだけ伸ばす。
fn grow_row(
    pres: &Presentation,
    fonts: &mut FontSystem,
    addr: &ShapeAddr,
    (r, c): (usize, usize),
) -> Option<Vec<Op>> {
    let shape = shape_at(pres, addr)?;
    let ShapeKind::Table(table) = &shape.kind else {
        return None;
    };
    let rc = table_cell_rect(table, r, c)?;
    let body = table_text(table, r, c)?;
    let size = Size {
        width: rc.width,
        height: rc.height,
    };
    let delta = (text_need(fonts, &body, size)? - rc.height * 12_700.0) as i64;
    if delta <= 6_350 {
        return None;
    }
    let span = table.rows.get(r)?.cells.get(c)?.row_span.max(1) as usize;
    let mut new = table.clone();
    let last = (r + span).min(new.rows.len()) - 1;
    new.rows[last].height = Emu(new.rows[last].height.0 + delta);
    let mut transform = shape.transform;
    transform.rect.height = Emu(transform.rect.height.0 + delta);
    Some(vec![
        Op::ReplaceTable {
            shape: addr.clone(),
            new: Box::new(new),
        },
        Op::SetTransform {
            shape: addr.clone(),
            transform,
        },
    ])
}

fn grow_op(pres: &Presentation, fonts: &mut FontSystem, target: &TextTarget) -> Option<Op> {
    if target.is_notes() {
        return None;
    }
    // shortcut: グループの中の枠を伸ばしても、グループの外枠は広げない。外枠の当たりがずれて困ったら直す。
    let shape = shape_at(pres, &target.shape)?;
    let body = text_body(pres, target).filter(|b| b.autofit == AutoFit::ResizeShape)?;
    let size = text_box_size(shape);
    let text_need = text_need(fonts, body, size)?;
    // 文字の枠は図形の高さに比例して小さいので、図形の高さに直す。
    let outer = shape.transform.rect.height.0 as f32;
    let need = (text_need * outer / (size.height * 12_700.0).max(1.0)) as i64;
    // 丸めの差（0.5pt まで）では動かさない。
    (need > shape.transform.rect.height.0 + 6_350).then(|| {
        let mut transform = shape.transform;
        transform.rect.height = Emu(need);
        Op::SetTransform {
            shape: target.shape.clone(),
            transform,
        }
    })
}

/// 文字の編集に入れる図形か（図形の文字か表のセル）。文字が無い図形も、打てば文字ができる。
pub fn editable(pres: &Presentation, target: &TextTarget) -> bool {
    text_body(pres, target).is_some() || matches!(ensure_paragraph_op(pres, target), Ok(Some(_)))
}

impl TextEditor {
    pub fn new(target: TextTarget, pos: TextPos) -> Self {
        Self {
            target,
            anchor: pos,
            cursor: pos,
            goal_x: None,
            marked: None,
            fresh: false,
            typing: TypingGroup::default(),
            pending: Vec::new(),
        }
    }

    /// 選択の頭と終わり（文書の順）。
    pub fn selection(&self) -> (TextPos, TextPos) {
        (self.anchor.min(self.cursor), self.anchor.max(self.cursor))
    }

    pub fn has_selection(&self) -> bool {
        self.anchor != self.cursor
    }

    fn body<'p>(&self, pres: &'p Presentation) -> Option<&'p TextBody> {
        text_body(pres, &self.target)
    }

    /// 位置を文字の範囲に収める（元に戻すなどで文字が変わったとき）。
    pub fn clamp(&mut self, pres: &Presentation) {
        self.pending.clear();
        let body = self.body(pres);
        let n = body.map_or(0, |b| b.paragraphs.len());
        let fix = |p: TextPos| {
            if n == 0 {
                return TextPos::default();
            }
            let paragraph = p.paragraph.min(n - 1);
            let text = body
                .and_then(|b| b.paragraphs.get(paragraph))
                .map(paragraph_text)
                .unwrap_or_default();
            let mut offset = p.offset.min(text.len());
            while !text.is_char_boundary(offset) {
                offset -= 1;
            }
            TextPos { paragraph, offset }
        };
        self.anchor = fix(self.anchor);
        self.cursor = fix(self.cursor);
    }

    /// クリック（Shift なら選択を広げる）。
    pub fn click(&mut self, pos: TextPos, extend: bool) {
        self.pending.clear();
        if !extend {
            self.anchor = pos;
        }
        self.cursor = pos;
        self.goal_x = None;
        self.typing.reset();
    }

    /// ドラッグで選択を広げる。
    pub fn drag_to(&mut self, pos: TextPos) {
        self.pending.clear();
        self.cursor = pos;
        self.goal_x = None;
    }

    pub fn select_all(&mut self, pres: &Presentation) {
        self.pending.clear();
        if let Some(b) = self.body(pres) {
            (self.anchor, self.cursor) = whole_range(b);
        }
        self.goal_x = None;
        self.typing.reset();
    }

    /// 矢印・Home・End。Shift（`extend`）なら選択を広げる。選択があって広げないときの左右は、選択の端へ寄せる。
    pub fn move_cursor(
        &mut self,
        pres: &Presentation,
        layout: &TextBoxLayout,
        mv: Move,
        extend: bool,
    ) {
        self.pending.clear();
        self.typing.reset();
        let body = self.body(pres);
        let n = body.map_or(0, |b| b.paragraphs.len());
        let text = |i: usize| {
            body.and_then(|b| b.paragraphs.get(i))
                .map(paragraph_text)
                .unwrap_or_default()
        };
        let c = self.cursor;
        if !extend && self.has_selection() && matches!(mv, Move::Left | Move::Right) {
            let (s, e) = self.selection();
            let to = if mv == Move::Left { s } else { e };
            self.anchor = to;
            self.cursor = to;
            self.goal_x = None;
            return;
        }
        let mut goal = None;
        let to = match mv {
            Move::Left if c.offset > 0 => TextPos {
                offset: prev_boundary(&text(c.paragraph), c.offset),
                ..c
            },
            Move::Left if c.paragraph > 0 => TextPos {
                paragraph: c.paragraph - 1,
                offset: para_len(body, c.paragraph - 1),
            },
            Move::Right if c.offset < para_len(body, c.paragraph) => TextPos {
                offset: next_boundary(&text(c.paragraph), c.offset),
                ..c
            },
            Move::Right if c.paragraph + 1 < n => TextPos {
                paragraph: c.paragraph + 1,
                offset: 0,
            },
            Move::Left | Move::Right => c,
            Move::Up | Move::Down => {
                let delta = if mv == Move::Up { -1 } else { 1 };
                let (pos, x) = layout.move_lines(c, delta, self.goal_x);
                goal = Some(x);
                pos
            }
            Move::Home => TextPos { offset: 0, ..c },
            Move::End => TextPos {
                offset: para_len(body, c.paragraph),
                ..c
            },
            Move::Start => TextPos::default(),
            Move::Finish => body.map(|b| whole_range(b).1).unwrap_or_default(),
        };
        self.goal_x = goal;
        self.cursor = to;
        if !extend {
            self.anchor = to;
        }
    }

    /// まとめるかを決め、最初の手順を始める。選択の上書きは新しい1回分。
    fn begin<'c, 'a>(
        &mut self,
        ctx: &'c mut EditCtx<'a>,
        kind: TypingKind,
        after: TextPos,
        now_ms: u64,
    ) -> Steps<'c, 'a> {
        let had_selection = self.has_selection();
        let merge = self
            .typing
            .continues(&self.target, kind, self.cursor, after, now_ms);
        let fresh = std::mem::take(&mut self.fresh);
        steps(ctx, fresh || (merge && !had_selection))
    }

    /// 選択を消して、カーソルをその頭にする。
    fn delete_selection(&mut self, st: &mut Steps) -> Result<(), EditError> {
        if self.has_selection() {
            let (s, e) = self.selection();
            let (op, pos) = delete_range_op(st.ctx.pres, &self.target, s, e)?;
            st.step(op)?;
            self.anchor = pos;
            self.cursor = pos;
        }
        Ok(())
    }

    fn ensure_paragraph(&mut self, st: &mut Steps) -> Result<(), EditError> {
        if let Some(op) = ensure_paragraph_op(st.ctx.pres, &self.target)? {
            st.step(op)?;
            self.anchor = TextPos::default();
            self.cursor = TextPos::default();
        }
        Ok(())
    }

    fn finish(&mut self, out: Vec<Effect>) -> Vec<Effect> {
        self.anchor = self.cursor;
        self.goal_x = None;
        out
    }

    /// 文字を打つ（IME の確定・貼り付けを含む）。選択は置き換える。`"\n"` は段落を分ける。
    pub fn insert(
        &mut self,
        ctx: &mut EditCtx,
        text: &str,
        now_ms: u64,
    ) -> Result<Vec<Effect>, EditError> {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if text.is_empty() {
            return Ok(Vec::new());
        }
        let after = if text.contains('\n') {
            // 段落が変わる貼り付けは前の入力とまとめない。
            TextPos {
                paragraph: usize::MAX,
                offset: 0,
            }
        } else {
            TextPos {
                offset: self.cursor.offset + text.len(),
                ..self.cursor
            }
        };
        let mut st = self.begin(ctx, TypingKind::Insert, after, now_ms);
        self.ensure_paragraph(&mut st)?;
        self.delete_selection(&mut st)?;
        let start = self.cursor;
        for (i, seg) in text.split('\n').enumerate() {
            if i > 0 {
                let (op, pos) = split_paragraph_op(st.ctx.pres, &self.target, self.cursor)?;
                st.step(op)?;
                self.cursor = pos;
            }
            if !seg.is_empty() {
                st.step(Op::InsertText {
                    target: self.target.clone(),
                    paragraph: self.cursor.paragraph,
                    offset: self.cursor.offset,
                    text: seg.to_string(),
                })?;
                self.cursor.offset += seg.len();
            }
        }
        if !text.contains('\n') {
            for f in std::mem::take(&mut self.pending) {
                let op = format_op(st.ctx.pres, &self.target, start, self.cursor, &f)?;
                st.step(op)?;
            }
        }
        let out = st.out;
        Ok(self.finish(out))
    }

    /// 段落の中の改行（Shift+Enter。`a:br` として保存される）。
    pub fn line_break(&mut self, ctx: &mut EditCtx, now_ms: u64) -> Result<Vec<Effect>, EditError> {
        let after = TextPos {
            offset: self.cursor.offset + 1,
            ..self.cursor
        };
        let mut st = self.begin(ctx, TypingKind::Insert, after, now_ms);
        self.ensure_paragraph(&mut st)?;
        self.delete_selection(&mut st)?;
        st.step(Op::InsertText {
            target: self.target.clone(),
            paragraph: self.cursor.paragraph,
            offset: self.cursor.offset,
            text: "\n".into(),
        })?;
        self.cursor.offset += 1;
        let out = st.out;
        Ok(self.finish(out))
    }

    /// Enter: 段落を分ける。
    pub fn enter(&mut self, ctx: &mut EditCtx, now_ms: u64) -> Result<Vec<Effect>, EditError> {
        self.insert(ctx, "\n", now_ms)
    }

    /// Backspace: 選択を消す。無ければ前の1文字、段落の頭なら前の段落につなぐ。
    pub fn backspace(&mut self, ctx: &mut EditCtx, now_ms: u64) -> Result<Vec<Effect>, EditError> {
        self.remove(ctx, now_ms, false)
    }

    /// Delete: 選択を消す。無ければ次の1文字、段落の終わりなら次の段落をつなぐ。
    pub fn delete(&mut self, ctx: &mut EditCtx, now_ms: u64) -> Result<Vec<Effect>, EditError> {
        self.remove(ctx, now_ms, true)
    }

    fn remove(
        &mut self,
        ctx: &mut EditCtx,
        now_ms: u64,
        forward: bool,
    ) -> Result<Vec<Effect>, EditError> {
        self.pending.clear();
        let c = self.cursor;
        let body = self.body(ctx.pres);
        let n = body.map_or(0, |b| b.paragraphs.len());
        let text = body
            .and_then(|b| b.paragraphs.get(c.paragraph))
            .map(paragraph_text)
            .unwrap_or_default();
        enum Plan {
            Range(TextPos, TextPos),
            Merge(usize),
            Nothing,
        }
        let plan = if self.has_selection() {
            let (s, e) = self.selection();
            Plan::Range(s, e)
        } else if !forward && c.offset > 0 {
            let to = TextPos {
                offset: prev_boundary(&text, c.offset),
                ..c
            };
            Plan::Range(to, c)
        } else if !forward && c.paragraph > 0 {
            Plan::Merge(c.paragraph)
        } else if forward && c.offset < text.len() {
            let to = TextPos {
                offset: next_boundary(&text, c.offset),
                ..c
            };
            Plan::Range(c, to)
        } else if forward && c.paragraph + 1 < n {
            Plan::Merge(c.paragraph + 1)
        } else {
            Plan::Nothing
        };
        let after = match plan {
            Plan::Range(s, _) => s,
            Plan::Merge(_) if forward => c,
            Plan::Merge(p) => TextPos {
                paragraph: p - 1,
                offset: para_len(body, p - 1),
            },
            Plan::Nothing => return Ok(Vec::new()),
        };
        let mut st = self.begin(ctx, TypingKind::Delete, after, now_ms);
        let pos = match plan {
            Plan::Range(s, e) => {
                let (op, pos) = delete_range_op(st.ctx.pres, &self.target, s, e)?;
                st.step(op)?;
                pos
            }
            Plan::Merge(p) => {
                let (op, pos) = merge_paragraph_op(st.ctx.pres, &self.target, p)?;
                st.step(op)?;
                if forward { c } else { pos }
            }
            Plan::Nothing => c,
        };
        self.cursor = pos;
        let out = st.out;
        Ok(self.finish(out))
    }

    /// 書式を当てる範囲。選択が無く段落の途中なら、カーソルのある単語。
    fn format_range(&self, pres: &Presentation) -> (TextPos, TextPos) {
        if self.has_selection() {
            return self.selection();
        }
        let c = self.cursor;
        let text = self
            .body(pres)
            .and_then(|b| b.paragraphs.get(c.paragraph))
            .map(paragraph_text)
            .unwrap_or_default();
        let word = |ch: char| ch.is_alphanumeric();
        let before = text.get(..c.offset).unwrap_or("");
        let after = text.get(c.offset..).unwrap_or("");
        let start = before
            .char_indices()
            .rev()
            .take_while(|&(_, ch)| word(ch))
            .last()
            .map_or(c.offset, |(i, _)| i);
        let end = c.offset
            + after
                .char_indices()
                .find(|&(_, ch)| !word(ch))
                .map_or(after.len(), |(i, _)| i);
        if start < c.offset && c.offset < end {
            (TextPos { offset: start, ..c }, TextPos { offset: end, ..c })
        } else {
            (c, c)
        }
    }

    /// 書式を変える（1回の元に戻す）。
    pub fn format(&mut self, ctx: &mut EditCtx, format: &Format) -> Result<Vec<Effect>, EditError> {
        self.typing.reset();
        let (s, e) = self.format_range(ctx.pres);
        if s == e {
            let same = std::mem::discriminant(format);
            self.pending.retain(|f| std::mem::discriminant(f) != same);
            self.pending.push(format.clone());
            return Ok(Vec::new());
        }
        let op = format_op(ctx.pres, &self.target, s, e, format)?;
        let mut st = steps(ctx, false);
        st.step(op)?;
        Ok(st.out)
    }

    /// 選択の頭の書式（右パネルの表示と、切り替えの向きに使う）。
    pub fn current_props(&self, pres: &Presentation) -> Option<RunProps> {
        let (s, _) = self.format_range(pres);
        let at = self.body(pres).and_then(|b| props_at(b, s));
        if self.pending.is_empty() {
            return at;
        }
        let mut p = at.unwrap_or_default();
        for f in &self.pending {
            match f {
                Format::Font(n) => {
                    p.latin_font = n.clone();
                    p.east_asian_font = n.clone();
                }
                Format::Size(v) => p.size = *v,
                Format::Color(c) => p.color = *c,
                Format::Bold(v) => p.bold = *v,
                Format::Italic(v) => p.italic = *v,
                Format::Underline(v) => p.underline = *v,
            }
        }
        Some(p)
    }

    /// 太字・斜体・下線を切り替える。
    pub fn toggle(&mut self, ctx: &mut EditCtx, which: Toggle) -> Result<Vec<Effect>, EditError> {
        let cur = self.current_props(ctx.pres).unwrap_or_default();
        self.format(ctx, &toggled(&cur, which))
    }

    /// 選択にかかる段落の箇条書きを切り替える。
    pub fn toggle_bullet(&mut self, ctx: &mut EditCtx) -> Result<Vec<Effect>, EditError> {
        self.typing.reset();
        let (s, e) = self.selection();
        let on = self
            .body(ctx.pres)
            .and_then(|b| b.paragraphs.get(s.paragraph))
            .is_some_and(|p| p.bullet.is_some());
        let op = bullet_op(
            ctx.pres,
            &self.target,
            s.paragraph..e.paragraph + 1,
            next_bullet(on),
        )?;
        let mut st = steps(ctx, false);
        st.step(op)?;
        Ok(st.out)
    }

    /// Tab / Shift+Tab: 箇条書きの段落（か段落の頭）なら階層を下げる・上げる。当てはまらなければ何もしない。
    pub fn indent(&mut self, ctx: &mut EditCtx, delta: i8) -> Result<Vec<Effect>, EditError> {
        let (s, e) = self.selection();
        let listed = self
            .body(ctx.pres)
            .and_then(|b| b.paragraphs.get(s.paragraph))
            .is_some_and(|p| p.bullet.is_some());
        if !listed && s.offset != 0 {
            return Ok(Vec::new());
        }
        self.typing.reset();
        let op = level_op(ctx.pres, &self.target, s.paragraph..e.paragraph + 1, delta)?;
        let mut st = steps(ctx, false);
        st.step(op)?;
        Ok(st.out)
    }

    /// 選択にかかる段落のそろえを変える（1回の元に戻す）。
    pub fn align(&mut self, ctx: &mut EditCtx, align: Align) -> Result<Vec<Effect>, EditError> {
        self.typing.reset();
        let (s, e) = self.selection();
        let ops = align_ops(ctx.pres, &self.target, s.paragraph..e.paragraph + 1, align);
        let mut st = steps(ctx, false);
        for op in ops {
            st.step(op)?;
        }
        Ok(st.out)
    }

    /// 元に戻す・やり直しの後: まとめを切り、位置を収める。
    pub fn after_undo(&mut self, pres: &Presentation) {
        self.typing.reset();
        self.marked = None;
        self.clamp(pres);
    }

    // ---- IME（変換中の文字を差し込んだ「見かけの文字列」を UTF-16 の位置で見せる） ----

    /// 段落を `"\n"` でつないだ文字列でのカーソルのバイト位置など。
    fn flat(&self, pres: &Presentation) -> (String, usize, usize) {
        let mut s = String::new();
        let (mut a, mut c) = (0, 0);
        if let Some(b) = self.body(pres) {
            for (i, p) in b.paragraphs.iter().enumerate() {
                if i > 0 {
                    s.push('\n');
                }
                if i == self.anchor.paragraph {
                    a = s.len() + self.anchor.offset;
                }
                if i == self.cursor.paragraph {
                    c = s.len() + self.cursor.offset;
                }
                s.push_str(&paragraph_text(p));
            }
        }
        let n = s.len();
        (s, a.min(n), c.min(n))
    }

    /// IME に見せる文字列（変換中の文字をカーソルの所に差し込む）と、差し込んだ位置。
    pub fn ime_text(&self, pres: &Presentation) -> (String, usize) {
        let (mut s, _, c) = self.flat(pres);
        if let Some(m) = &self.marked {
            s.insert_str(c, &m.text);
        }
        (s, c)
    }

    /// 見かけの文字列のバイト位置 → 資料の位置。変換中の文字の中はその頭。
    fn to_real(&self, pres: &Presentation, v: usize) -> TextPos {
        let (_, c) = self.ime_text(pres);
        let m = self.marked.as_ref().map_or(0, |m| m.text.len());
        let flat = if v <= c {
            v
        } else if v < c + m {
            c
        } else {
            v - m
        };
        let mut rest = flat;
        let body = self.body(pres);
        let n = body.map_or(0, |b| b.paragraphs.len());
        for i in 0..n {
            let len = para_len(body, i);
            if rest <= len {
                return TextPos {
                    paragraph: i,
                    offset: rest,
                };
            }
            rest -= len + 1;
        }
        body.map(|b| whole_range(b).1).unwrap_or_default()
    }

    /// 選択の範囲（見かけの文字列の UTF-16）と、カーソルが頭の側か。
    pub fn ime_selection(&self, pres: &Presentation) -> (Range<usize>, bool) {
        let (s, c) = self.ime_text(pres);
        if let Some(m) = &self.marked {
            let r = c + m.selected.start..c + m.selected.end;
            return (utf16_range(&s, &r), false);
        }
        let (_, a, c) = self.flat(pres);
        (utf16_range(&s, &(a.min(c)..a.max(c))), c < a)
    }

    /// 変換中の文字の範囲（見かけの文字列の UTF-16）。
    pub fn ime_marked_range(&self, pres: &Presentation) -> Option<Range<usize>> {
        let m = self.marked.as_ref()?;
        let (s, c) = self.ime_text(pres);
        Some(utf16_range(&s, &(c..c + m.text.len())))
    }

    /// 見かけの文字列の一部（UTF-16 の範囲）。
    pub fn ime_text_for(&self, pres: &Presentation, r: &Range<usize>) -> (String, Range<usize>) {
        let (s, _) = self.ime_text(pres);
        let b = byte_range(&s, r);
        (
            s.get(b.clone()).unwrap_or("").to_string(),
            utf16_range(&s, &b),
        )
    }

    /// UTF-16 の範囲を資料の選択にする（IME が置き換える範囲を指したとき）。変換中なら何もしない。
    pub fn ime_select(&mut self, pres: &Presentation, r: &Range<usize>) {
        if self.marked.is_some() {
            return;
        }
        let (s, _) = self.ime_text(pres);
        let b = byte_range(&s, r);
        self.anchor = self.to_real(pres, b.start);
        self.cursor = self.to_real(pres, b.end);
    }

    /// 変換中の文字を変える（空なら変換をやめる）。最初の1回で選択を消す。
    /// `selected` は新しい文字の中の UTF-16 の範囲。
    pub fn set_marked(
        &mut self,
        ctx: &mut EditCtx,
        text: &str,
        selected: Option<Range<usize>>,
    ) -> Result<Vec<Effect>, EditError> {
        let mut out = Vec::new();
        if self.marked.is_none() && self.has_selection() && !text.is_empty() {
            self.typing.reset();
            let mut st = steps(ctx, false);
            self.delete_selection(&mut st)?;
            out = st.out;
        }
        self.marked = (!text.is_empty()).then(|| {
            let sel = selected.map_or(text.len()..text.len(), |r| byte_range(text, &r));
            Marked {
                text: text.to_string(),
                selected: sel,
            }
        });
        Ok(out)
    }

    /// 変換を確定する（`text` が `None` なら変換中の文字のまま）。
    pub fn commit(
        &mut self,
        ctx: &mut EditCtx,
        text: Option<&str>,
        now_ms: u64,
    ) -> Result<Vec<Effect>, EditError> {
        let Some(m) = self.marked.take() else {
            return match text {
                Some(t) => self.insert(ctx, t, now_ms),
                None => Ok(Vec::new()),
            };
        };
        self.insert(ctx, text.unwrap_or(&m.text), now_ms)
    }

    /// 見かけの文字列の UTF-16 の位置 → 資料の位置（IME の当たり判定）。
    pub fn ime_offset_of(&self, pres: &Presentation, pos: TextPos) -> usize {
        let body = self.body(pres);
        let flat: usize = (0..pos.paragraph)
            .map(|i| para_len(body, i) + 1)
            .sum::<usize>()
            + pos.offset;
        let (s, c) = self.ime_text(pres);
        let m = self.marked.as_ref().map_or(0, |m| m.text.len());
        let v = if flat <= c { flat } else { flat + m };
        utf16_len(s.get(..v).unwrap_or(&s))
    }
}

/// 文字の編集中のキー（文字そのものは IME / 入力の経路で届くので含めない）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyCommand {
    /// 動かす（真なら選択を広げる）。
    Move(Move, bool),
    Backspace,
    Delete,
    Enter,
    LineBreak,
    SelectAll,
    Toggle(Toggle),
    /// Esc: 文字の編集を抜ける（図形は選んだまま）。
    Exit,
}

/// キー（GPUI のキー名）→ 編集の命令。`secondary` は Mac の ⌘、それ以外の Ctrl。
/// Mac は ⌘←→ で段落の頭・終わり、⌘↑↓ で全体の頭・終わり。Windows は Home / End、Ctrl+Home / End。
pub fn key_command(key: &str, shift: bool, secondary: bool, mac: bool) -> Option<KeyCommand> {
    use KeyCommand as K;
    let mv = |m| Some(K::Move(m, shift));
    match (key, secondary) {
        ("left", true) if mac => mv(Move::Home),
        ("right", true) if mac => mv(Move::End),
        ("up", true) if mac => mv(Move::Start),
        ("down", true) if mac => mv(Move::Finish),
        ("left", false) => mv(Move::Left),
        ("right", false) => mv(Move::Right),
        ("up", false) => mv(Move::Up),
        ("down", false) => mv(Move::Down),
        ("home", false) => mv(Move::Home),
        ("end", false) => mv(Move::End),
        ("home", true) => mv(Move::Start),
        ("end", true) => mv(Move::Finish),
        ("backspace", false) => Some(K::Backspace),
        ("delete", false) => Some(K::Delete),
        ("enter", false) if shift => Some(K::LineBreak),
        ("enter", false) => Some(K::Enter),
        ("escape", _) => Some(K::Exit),
        ("a", true) if !shift => Some(K::SelectAll),
        ("b", true) if !shift => Some(K::Toggle(Toggle::Bold)),
        ("i", true) if !shift => Some(K::Toggle(Toggle::Italic)),
        ("u", true) if !shift => Some(K::Toggle(Toggle::Underline)),
        _ => None,
    }
}

/// 大きさを 1pt 大きく・小さくする（1〜4000pt。D-157）。
pub fn step_size(cur: u32, up: bool) -> u32 {
    if up {
        cur.saturating_add(100)
    } else {
        cur.saturating_sub(100)
    }
    .clamp(100, 400_000)
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// バイトの範囲 → UTF-16 の範囲。
pub fn utf16_range(s: &str, r: &Range<usize>) -> Range<usize> {
    let at = |b: usize| utf16_len(s.get(..b.min(s.len())).unwrap_or(s));
    at(r.start)..at(r.end)
}

/// UTF-16 の範囲 → バイトの範囲（文字の境目に寄せる）。
pub fn byte_range(s: &str, r: &Range<usize>) -> Range<usize> {
    let at = |u: usize| {
        let mut n = 0;
        for (i, ch) in s.char_indices() {
            if n >= u {
                return i;
            }
            n += ch.len_utf16();
        }
        s.len()
    };
    at(r.start)..at(r.end.max(r.start))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::edit::ShapeAddr;
    use ppew_core::layout::{FontSystem, layout_text_box};
    use ppew_core::model::{Geometry, Run, Shape, Slide, SourceRef, Transform};

    fn pres(paras: &[&str]) -> Presentation {
        let paragraphs = paras
            .iter()
            .map(|t| Paragraph {
                runs: if t.is_empty() {
                    vec![]
                } else {
                    vec![Run {
                        text: (*t).into(),
                        props: RunProps::default(),
                    }]
                },
                ..Paragraph::default()
            })
            .collect();
        Presentation {
            slides: vec![Slide {
                shapes: vec![Shape {
                    id: 1,
                    name: String::new(),
                    transform: Transform::default(),
                    kind: ShapeKind::Geometry(Geometry {
                        text: Some(TextBody {
                            paragraphs,
                            ..TextBody::default()
                        }),
                        ..Geometry::default()
                    }),
                    source: SourceRef::default(),
                    inherited: false,
                    hyperlink: None,
                    placeholder: None,
                }],
                ..Slide::default()
            }],
            ..Presentation::default()
        }
    }

    fn target() -> TextTarget {
        TextTarget {
            shape: ShapeAddr::top(0, 0),
            cell: None,
        }
    }

    fn at(paragraph: usize, offset: usize) -> TextPos {
        TextPos { paragraph, offset }
    }

    struct T {
        pres: Presentation,
        history: History,
        effects: Effects,
        ed: TextEditor,
    }

    impl T {
        fn new(paras: &[&str], pos: TextPos) -> Self {
            Self {
                pres: pres(paras),
                history: History::new(),
                effects: Effects::default(),
                ed: TextEditor::new(target(), pos),
            }
        }
        fn run<R>(&mut self, f: impl FnOnce(&mut TextEditor, &mut EditCtx) -> R) -> R {
            let mut ctx = EditCtx {
                pres: &mut self.pres,
                history: &mut self.history,
                effects: &mut self.effects,
            };
            f(&mut self.ed, &mut ctx)
        }
        fn texts(&self) -> Vec<String> {
            text_body(&self.pres, &target())
                .map(|b| b.paragraphs.iter().map(paragraph_text).collect())
                .unwrap_or_default()
        }
        fn undo(&mut self) {
            assert!(self.history.undo(&mut self.pres).unwrap_or(false));
            self.effects.undone();
            self.ed.after_undo(&self.pres);
        }
        fn layout(&self) -> TextBoxLayout {
            let body = text_body(&self.pres, &target())
                .cloned()
                .unwrap_or_default();
            layout_text_box(
                &mut FontSystem::bundled_only(),
                &body,
                ppew_core::display_list::Size {
                    width: 400.0,
                    height: 200.0,
                },
            )
        }
    }

    #[test]
    fn tab_changes_the_level_of_a_bullet_and_shift_tab_restores_it() {
        let mut t = T::new(&["親", "子"], at(1, 1));
        // 箇条書きでなく段落の途中なら何もしない
        assert!(t.run(|e, c| e.indent(c, 1)).unwrap().is_empty());
        t.run(|e, c| e.toggle_bullet(c)).unwrap();
        let level = |t: &T| {
            let p = &text_body(&t.pres, &target()).unwrap().paragraphs[1];
            (p.level, p.margin_left.0)
        };
        let before = level(&t);
        t.run(|e, c| e.indent(c, 1)).unwrap();
        assert_eq!(level(&t), (1, before.1 * 2));
        t.run(|e, c| e.indent(c, -1)).unwrap();
        assert_eq!(level(&t), before);
    }

    #[test]
    fn typing_merges_into_one_undo_and_moves_cursor() {
        let mut t = T::new(&["ab"], at(0, 2));
        for (i, ch) in ["c", "d", "あ"].iter().enumerate() {
            let fx = t.run(|e, c| e.insert(c, ch, i as u64 * 100)).unwrap();
            assert_eq!(fx, vec![Effect::Dirty(0)]);
        }
        assert_eq!(t.texts(), ["abcdあ"]);
        assert_eq!(t.ed.cursor, at(0, 7));
        t.undo();
        assert_eq!(t.texts(), ["ab"]);
        assert_eq!(t.ed.cursor, at(0, 2));
        assert!(!t.history.can_undo());
    }

    #[test]
    fn pause_or_click_starts_a_new_undo() {
        let mut t = T::new(&["ab"], at(0, 2));
        t.run(|e, c| e.insert(c, "c", 0)).unwrap();
        t.run(|e, c| e.insert(c, "d", 5_000)).unwrap();
        t.ed.click(at(0, 0), false);
        t.run(|e, c| e.insert(c, "x", 5_100)).unwrap();
        assert_eq!(t.texts(), ["xabcd"]);
        t.undo();
        assert_eq!(t.texts(), ["abcd"]);
        t.undo();
        assert_eq!(t.texts(), ["abc"]);
    }

    #[test]
    fn typing_replaces_selection_in_one_undo() {
        let mut t = T::new(&["hello", "world"], at(0, 2));
        t.ed.click(at(1, 3), true);
        t.run(|e, c| e.insert(c, "Y", 0)).unwrap();
        assert_eq!(t.texts(), ["heYld"]);
        assert_eq!(t.ed.cursor, at(0, 3));
        t.undo();
        assert_eq!(t.texts(), ["hello", "world"]);
    }

    #[test]
    fn enter_backspace_delete_across_paragraphs() {
        let mut t = T::new(&["abcd"], at(0, 2));
        t.run(|e, c| e.enter(c, 0)).unwrap();
        assert_eq!(t.texts(), ["ab", "cd"]);
        assert_eq!(t.ed.cursor, at(1, 0));
        t.run(|e, c| e.backspace(c, 5_000)).unwrap();
        assert_eq!(t.texts(), ["abcd"]);
        assert_eq!(t.ed.cursor, at(0, 2));
        t.run(|e, c| e.backspace(c, 5_100)).unwrap();
        assert_eq!(t.texts(), ["acd"]);
        assert_eq!(t.ed.cursor, at(0, 1));
        t.run(|e, c| e.delete(c, 5_200)).unwrap();
        assert_eq!(t.texts(), ["ad"]);
        assert_eq!(t.ed.cursor, at(0, 1));
        // 先頭の Backspace・末尾の Delete は何もしない。
        t.ed.click(at(0, 0), false);
        assert!(t.run(|e, c| e.backspace(c, 9_000)).unwrap().is_empty());
        t.ed.click(at(0, 2), false);
        assert!(t.run(|e, c| e.delete(c, 9_100)).unwrap().is_empty());
    }

    #[test]
    fn delete_at_paragraph_end_joins_next() {
        let mut t = T::new(&["ab", "cd"], at(0, 2));
        t.run(|e, c| e.delete(c, 0)).unwrap();
        assert_eq!(t.texts(), ["abcd"]);
        assert_eq!(t.ed.cursor, at(0, 2));
    }

    #[test]
    fn backspace_removes_whole_multibyte_char() {
        let mut t = T::new(&["日本"], at(0, 6));
        t.run(|e, c| e.backspace(c, 0)).unwrap();
        assert_eq!(t.texts(), ["日"]);
        assert_eq!(t.ed.cursor, at(0, 3));
    }

    #[test]
    fn paste_with_newlines_splits_paragraphs() {
        let mut t = T::new(&["ab"], at(0, 1));
        t.run(|e, c| e.insert(c, "x\r\ny\nz", 0)).unwrap();
        assert_eq!(t.texts(), ["ax", "y", "zb"]);
        assert_eq!(t.ed.cursor, at(2, 1));
        t.undo();
        assert_eq!(t.texts(), ["ab"]);
    }

    #[test]
    fn shift_enter_is_line_break_in_paragraph() {
        let mut t = T::new(&["ab"], at(0, 1));
        t.run(|e, c| e.line_break(c, 0)).unwrap();
        assert_eq!(t.texts(), ["a\nb"]);
        assert_eq!(t.ed.cursor, at(0, 2));
    }

    #[test]
    fn arrows_move_and_extend() {
        let mut t = T::new(&["aあ", "b"], at(0, 0));
        let l = t.layout();
        t.ed.move_cursor(&t.pres, &l, Move::Right, false);
        assert_eq!(t.ed.cursor, at(0, 1));
        t.ed.move_cursor(&t.pres, &l, Move::Right, true);
        assert_eq!(t.ed.cursor, at(0, 4));
        assert_eq!(t.ed.selection(), (at(0, 1), at(0, 4)));
        t.ed.move_cursor(&t.pres, &l, Move::Right, true);
        assert_eq!(t.ed.cursor, at(1, 0));
        // 広げずに左: 選択の頭へ。
        t.ed.move_cursor(&t.pres, &l, Move::Left, false);
        assert_eq!((t.ed.anchor, t.ed.cursor), (at(0, 1), at(0, 1)));
        t.ed.move_cursor(&t.pres, &l, Move::Down, false);
        assert_eq!(t.ed.cursor.paragraph, 1);
        t.ed.move_cursor(&t.pres, &l, Move::Up, false);
        assert_eq!(t.ed.cursor.paragraph, 0);
        t.ed.move_cursor(&t.pres, &l, Move::Finish, true);
        assert_eq!(t.ed.selection(), (at(0, 1), at(1, 1)));
        t.ed.move_cursor(&t.pres, &l, Move::Home, false);
        assert_eq!(t.ed.cursor, at(1, 0));
        t.ed.move_cursor(&t.pres, &l, Move::End, false);
        assert_eq!(t.ed.cursor, at(1, 1));
        t.ed.move_cursor(&t.pres, &l, Move::Start, false);
        assert_eq!(t.ed.cursor, at(0, 0));
    }

    #[test]
    fn toggle_bold_on_selection_and_word() {
        let mut t = T::new(&["one two"], at(0, 0));
        t.ed.click(at(0, 3), true);
        t.run(|e, c| e.toggle(c, Toggle::Bold)).unwrap();
        let b = |t: &T| {
            text_body(&t.pres, &target()).unwrap().paragraphs[0]
                .runs
                .iter()
                .map(|r| (r.text.clone(), r.props.bold))
                .collect::<Vec<_>>()
        };
        assert_eq!(b(&t), [("one".into(), true), (" two".into(), false)]);
        // 選択なしで単語の中: その単語に当たる。
        t.ed.click(at(0, 5), false);
        t.run(|e, c| e.toggle(c, Toggle::Bold)).unwrap();
        assert_eq!(
            b(&t),
            [
                ("one".into(), true),
                (" ".into(), false),
                ("two".into(), true)
            ]
        );
        // もう一度で外れる。
        t.run(|e, c| e.toggle(c, Toggle::Bold)).unwrap();
        assert_eq!(b(&t), [("one".into(), true), (" two".into(), false)]);
        t.undo();
        assert_eq!(b(&t)[2], ("two".into(), true));
    }

    #[test]
    fn format_size_color_font_and_bullet() {
        let mut t = T::new(&["ab", "cd"], at(0, 0));
        t.ed.select_all(&t.pres);
        t.run(|e, c| e.format(c, &Format::Size(3200))).unwrap();
        t.run(|e, c| e.format(c, &Format::Font("メイリオ".into())))
            .unwrap();
        assert_eq!(t.ed.current_props(&t.pres).unwrap().size, 3200);
        assert_eq!(
            t.ed.current_props(&t.pres).unwrap().east_asian_font,
            "メイリオ"
        );
        t.run(|e, c| e.toggle_bullet(c)).unwrap();
        let body = text_body(&t.pres, &target()).unwrap();
        assert!(body.paragraphs.iter().all(|p| p.bullet.is_some()));
        t.run(|e, c| e.toggle_bullet(c)).unwrap();
        let body = text_body(&t.pres, &target()).unwrap();
        assert!(body.paragraphs.iter().all(|p| p.bullet.is_none()));
    }

    #[test]
    fn whole_shape_format_ops() {
        let p = pres(&["ab", "cd"]);
        let mut h = History::new();
        let mut q = p.clone();
        let op = toggle_whole_op(&q, &target(), Toggle::Italic).unwrap();
        h.apply(&mut q, op).unwrap();
        let body = text_body(&q, &target()).unwrap();
        assert!(
            body.paragraphs
                .iter()
                .all(|p| p.runs.iter().all(|r| r.props.italic))
        );
        let op = bullet_whole_op(&q, &target()).unwrap();
        h.apply(&mut q, op).unwrap();
        assert!(
            text_body(&q, &target())
                .unwrap()
                .paragraphs
                .iter()
                .all(|p| p.bullet.is_some())
        );
    }

    #[test]
    fn typing_into_shape_without_text_creates_body() {
        let mut t = T::new(&[], at(0, 0));
        if let ShapeKind::Geometry(g) = &mut t.pres.slides[0].shapes[0].kind {
            g.text = None;
        }
        assert!(editable(&t.pres, &target()));
        t.run(|e, c| e.insert(c, "a", 0)).unwrap();
        assert_eq!(t.texts(), ["a"]);
        t.undo();
        assert!(text_body(&t.pres, &target()).is_none());
    }

    #[test]
    fn ime_marked_text_and_commit() {
        let mut t = T::new(&["ab", "cd"], at(1, 1));
        t.run(|e, c| e.set_marked(c, "にほん", Some(0..3))).unwrap();
        // 資料は変わらない。見かけの文字列に差し込まれる。
        assert_eq!(t.texts(), ["ab", "cd"]);
        assert_eq!(t.ed.ime_text(&t.pres).0, "ab\ncにほんd");
        assert_eq!(t.ed.ime_marked_range(&t.pres), Some(4..7));
        assert_eq!(t.ed.ime_selection(&t.pres).0, 4..7);
        assert_eq!(t.ed.ime_text_for(&t.pres, &(3..5)).0, "cに");
        // カーソルより後ろの位置は変換中の文字の分ずれる。
        assert_eq!(t.ed.ime_offset_of(&t.pres, at(1, 2)), 8);
        assert_eq!(t.ed.ime_offset_of(&t.pres, at(0, 1)), 1);
        t.run(|e, c| e.commit(c, Some("日本"), 0)).unwrap();
        assert_eq!(t.texts(), ["ab", "c日本d"]);
        assert_eq!(t.ed.cursor, at(1, 7));
        assert!(t.ed.marked.is_none());
        // 空にすると変換をやめる（資料は変わらない）。
        t.run(|e, c| e.set_marked(c, "x", None)).unwrap();
        t.run(|e, c| e.set_marked(c, "", None)).unwrap();
        assert!(t.ed.marked.is_none());
        assert_eq!(t.texts(), ["ab", "c日本d"]);
    }

    #[test]
    fn ime_composition_replaces_selection() {
        let mut t = T::new(&["abc"], at(0, 0));
        t.ed.click(at(0, 2), true);
        t.run(|e, c| e.set_marked(c, "か", None)).unwrap();
        assert_eq!(t.texts(), ["c"]);
        t.run(|e, c| e.commit(c, None, 0)).unwrap();
        assert_eq!(t.texts(), ["かc"]);
    }

    #[test]
    fn ime_select_maps_utf16_to_positions() {
        let mut t = T::new(&["😀a", "b"], at(0, 0));
        // 😀 は UTF-16 で2つ。"😀a\nb" の 2..5 は "a\nb"。
        t.ed.ime_select(&t.pres, &(2..5));
        assert_eq!(t.ed.selection(), (at(0, 4), at(1, 1)));
        assert_eq!(t.ed.ime_selection(&t.pres).0, 2..5);
    }

    #[test]
    fn clamp_after_text_shrinks() {
        let mut t = T::new(&["abc"], at(0, 3));
        t.run(|e, c| e.insert(c, "日", 0)).unwrap();
        t.ed.cursor = at(3, 99);
        t.ed.clamp(&t.pres);
        assert_eq!(t.ed.cursor, at(0, 6));
    }

    #[test]
    fn format_with_nothing_selected_applies_to_next_input() {
        let mut p = Presentation {
            slides: vec![Slide {
                shapes: vec![Shape {
                    id: 1,
                    name: String::new(),
                    transform: Default::default(),
                    kind: ShapeKind::Geometry(Geometry {
                        text: Some(TextBody::default()),
                        ..Geometry::default()
                    }),
                    source: Default::default(),
                    inherited: false,
                    hyperlink: None,
                    placeholder: None,
                }],
                ..Slide::default()
            }],
            ..Presentation::default()
        };
        let (mut history, mut effects) = (History::new(), Effects::default());
        let mut c = EditCtx {
            pres: &mut p,
            history: &mut history,
            effects: &mut effects,
        };
        let target = TextTarget {
            shape: ShapeAddr::top(0, 0),
            cell: None,
        };
        let mut ed = TextEditor::new(target.clone(), TextPos::default());
        ed.toggle(&mut c, Toggle::Bold).unwrap();
        assert!(ed.current_props(c.pres).unwrap().bold, "道具に出る");
        ed.insert(&mut c, "太い", 0).unwrap();
        let run = |p: &Presentation| text_body(p, &target).unwrap().paragraphs[0].runs[0].clone();
        assert!(run(c.pres).props.bold && run(c.pres).text == "太い");
        // カーソルを動かすと捨てる。
        ed.toggle(&mut c, Toggle::Italic).unwrap();
        ed.click(TextPos::default(), false);
        assert!(!ed.current_props(c.pres).unwrap().italic);
    }

    #[test]
    fn keys_map_per_platform() {
        use KeyCommand as K;
        assert_eq!(
            key_command("left", true, false, false),
            Some(K::Move(Move::Left, true))
        );
        assert_eq!(
            key_command("left", false, true, true),
            Some(K::Move(Move::Home, false))
        );
        assert_eq!(key_command("left", false, true, false), None);
        assert_eq!(
            key_command("home", false, true, false),
            Some(K::Move(Move::Start, false))
        );
        assert_eq!(key_command("enter", true, false, true), Some(K::LineBreak));
        assert_eq!(key_command("enter", false, false, true), Some(K::Enter));
        assert_eq!(
            key_command("b", false, true, true),
            Some(K::Toggle(Toggle::Bold))
        );
        assert_eq!(
            key_command("u", false, true, false),
            Some(K::Toggle(Toggle::Underline))
        );
        assert_eq!(key_command("b", false, false, true), None);
        assert_eq!(key_command("escape", false, false, true), Some(K::Exit));
        assert_eq!(key_command("a", false, true, false), Some(K::SelectAll));
    }

    #[test]
    fn size_steps() {
        assert_eq!(step_size(1800, true), 1900);
        assert_eq!(step_size(1800, false), 1700);
        assert_eq!(step_size(1050, true), 1150);
        assert_eq!(step_size(100, false), 100);
        assert_eq!(step_size(0, false), 100);
        assert_eq!(step_size(400_000, true), 400_000);
    }

    #[test]
    fn utf16_conversions() {
        assert_eq!(utf16_range("a😀b", &(1..5)), 1..3);
        assert_eq!(byte_range("a😀b", &(1..3)), 1..5);
        assert_eq!(byte_range("ab", &(5..9)), 2..2);
    }
}

#[cfg(test)]
mod group_tests {
    use super::*;
    use ppew_core::display_list::DisplayItem;
    use ppew_core::model::{Geometry, Run, SourceRef};

    fn shape(id: u32, rect: [i64; 4], rotation: i32, kind: ShapeKind) -> Shape {
        let [x, y, width, height] = rect.map(|v| Emu(v * 12_700));
        Shape {
            id,
            name: format!("s{id}"),
            transform: Transform {
                rect: Rect {
                    x,
                    y,
                    width,
                    height,
                },
                rotation,
                ..Transform::default()
            },
            kind,
            source: SourceRef::default(),
            inherited: false,
            hyperlink: None,
            placeholder: None,
        }
    }

    fn group(id: u32, rect: [i64; 4], rotation: i32, child: [i64; 4], c: Vec<Shape>) -> Shape {
        let child_rect = shape(0, child, 0, ShapeKind::Diagram { children: vec![] })
            .transform
            .rect;
        shape(
            id,
            rect,
            rotation,
            ShapeKind::Group {
                child_rect,
                children: c,
            },
        )
    }

    fn boxed(id: u32, rect: [i64; 4], rotation: i32, text: Option<&str>) -> Shape {
        let text = text.map(|t| TextBody {
            paragraphs: vec![Paragraph {
                runs: vec![Run {
                    text: t.into(),
                    props: RunProps::default(),
                }],
                ..Paragraph::default()
            }],
            ..TextBody::default()
        });
        let kind = ShapeKind::Geometry(Geometry {
            text,
            ..Geometry::default()
        });
        shape(id, rect, rotation, kind)
    }

    /// 回転し2倍に拡大したグループの中に、回転した入れ子のグループ。
    fn deck() -> Presentation {
        let inner = group(
            3,
            [0, 0, 100, 60],
            2_700_000,
            [0, 0, 100, 60],
            vec![boxed(4, [10, 10, 80, 40], 0, Some("in"))],
        );
        let outer = group(
            2,
            [100, 100, 400, 200],
            1_800_000,
            [0, 0, 200, 100],
            vec![inner, boxed(5, [120, 20, 60, 30], 600_000, None)],
        );
        let mut pres = crate::slide_ops::blank_deck();
        pres.slides[0].shapes = vec![outer];
        pres
    }

    fn center(pres: &Presentation, path: &[usize]) -> (i64, i64) {
        let target = TextTarget {
            shape: ShapeAddr {
                slide: 0,
                path: path.to_vec(),
            },
            cell: None,
        };
        let (m, size) = text_frame(pres, &target).unwrap();
        let p = transform_point(
            m,
            Point {
                x: size.width / 2.0,
                y: size.height / 2.0,
            },
        );
        ((p.x * 12_700.0) as i64, (p.y * 12_700.0) as i64)
    }

    #[test]
    fn text_frame_matches_what_is_drawn() {
        let pres = deck();
        let list = ppew_core::layout::layout_slide(
            &pres.slides[0],
            pres.slide_size,
            &mut FontSystem::bundled_only(),
        );
        let (mut stack, mut drawn) = (vec![Affine::IDENTITY], Vec::new());
        for item in &list.items {
            match item {
                DisplayItem::PushTransform(a) => {
                    let next = mul(*stack.last().unwrap(), *a);
                    stack.push(next);
                    drawn.push(next);
                }
                DisplayItem::PushClip(_) => stack.push(*stack.last().unwrap()),
                DisplayItem::Pop => {
                    stack.pop();
                }
                _ => {}
            }
        }
        for path in [vec![0, 0, 0], vec![0, 1]] {
            let target = TextTarget {
                shape: ShapeAddr { slide: 0, path },
                cell: None,
            };
            let (m, _) = text_frame(&pres, &target).unwrap();
            assert!(
                drawn
                    .iter()
                    .any(|d| d.0.iter().zip(m.0).all(|(a, b)| (a - b).abs() < 0.01)),
                "{target:?}"
            );
        }
    }

    #[test]
    fn text_in_nested_groups_is_edited_undone_saved_and_reopened() {
        let dir = std::env::temp_dir().join(format!("ppew-group-text-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("group.pptx");
        ppew_ooxml::save_presentation_new(&deck(), &path, ppew_ui::files::Existing::Own).unwrap();
        let load = || {
            let pkg = ppew_core::package::open_package(&path, &Default::default()).unwrap();
            let pres = ppew_ooxml::load_presentation(&pkg).unwrap();
            (pkg, pres)
        };
        let (pkg, base) = load();
        let mut pres = base.clone();
        let (mut history, mut effects) = (History::new(), Effects::default());
        let mut fonts = FontSystem::bundled_only();
        let typed = [(vec![0, 0, 0], "inX"), (vec![0, 1], "X")];
        for (child, _) in &typed {
            let (x, y) = center(&pres, child);
            let target = text_target_at(&pres, 0, (x, y)).unwrap();
            assert_eq!(&target.shape.path, child);
            let mut ed = TextEditor::new(target.clone(), TextPos::default());
            let end = text_body(&pres, &target).map_or(TextPos::default(), |b| whole_range(b).1);
            ed.click(end, false);
            let mut ctx = EditCtx {
                pres: &mut pres,
                history: &mut history,
                effects: &mut effects,
            };
            ed.insert(&mut ctx, "X", 0).unwrap();
            // 伸びる必要があってもなくても、グループの中の道で失敗しない。
            let _ = grow_ops(&pres, &mut fonts, &target);
        }
        // グループの外の点は当たらない。
        assert_eq!(text_target_at(&pres, 0, (0, 0)), None);
        let texts = |pres: &Presentation| {
            typed.clone().map(|(path, _)| {
                let target = TextTarget {
                    shape: ShapeAddr { slide: 0, path },
                    cell: None,
                };
                text_body(pres, &target).map_or(String::new(), |b| {
                    b.paragraphs.iter().map(paragraph_text).collect()
                })
            })
        };
        assert_eq!(texts(&pres), ["inX", "X"]);
        let mut undone = pres.clone();
        while history.undo(&mut undone).unwrap() {}
        assert_eq!(undone, base);
        ppew_ooxml::save_presentation(&pkg, &base, &pres, &path, ppew_ui::files::Existing::Own)
            .unwrap();
        assert_eq!(texts(&load().1), ["inX", "X"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn shrink_to_fit_follows_the_text() {
        let mut pres = deck();
        let target = TextTarget {
            shape: ShapeAddr {
                slide: 0,
                path: vec![0, 0, 0],
            },
            cell: None,
        };
        let mut body = text_body(&pres, &target).unwrap().clone();
        body.autofit = AutoFit::Shrink {
            font_scale: 1.0,
            line_spacing_reduction: 0.0,
        };
        let mut long = body.clone();
        long.paragraphs = vec![long.paragraphs[0].clone(); 30];
        let mut fonts = FontSystem::bundled_only();
        let mut apply = |pres: &mut Presentation, new: TextBody| {
            let op = Op::ReplaceTextBody {
                target: target.clone(),
                new: Box::new(new),
            };
            History::new().apply(pres, op).unwrap();
            for op in grow_ops(pres, &mut fonts, &target) {
                History::new().apply(pres, op).unwrap();
            }
        };
        let scale = |pres: &Presentation| match text_body(pres, &target).unwrap().autofit {
            AutoFit::Shrink { font_scale, .. } => font_scale,
            _ => 0.0,
        };
        apply(&mut pres, long);
        assert!(scale(&pres) < 1.0, "{}", scale(&pres));
        apply(&mut pres, body);
        assert_eq!(scale(&pres), 1.0);
    }

    #[test]
    fn short_table_rows_grow_on_open_without_touching_the_file() {
        let mut pres = crate::slide_ops::blank_deck();
        let what = crate::insert::Insert::Table { rows: 2, cols: 2 };
        let (op, i) = crate::insert::insert_op(&pres, 0, what, |_| false).unwrap();
        History::new().apply(&mut pres, op).unwrap();
        let ShapeKind::Table(t) = &mut pres.slides[0].shapes[i].kind else {
            panic!("表でない");
        };
        t.rows[0].cells[0].text.paragraphs[0]
            .runs
            .push(ppew_core::model::Run {
                text: "長い文章".repeat(80),
                props: RunProps::default(),
            });
        let before = t.rows[0].height;
        let frame = pres.slides[0].shapes[i].transform.rect.height;
        fit_table_rows(&mut pres, &mut FontSystem::bundled_only());
        let shape = &pres.slides[0].shapes[i];
        let ShapeKind::Table(t) = &shape.kind else {
            panic!("表でない");
        };
        assert!(t.rows[0].height > before);
        assert_eq!(
            shape.transform.rect.height.0 - frame.0,
            t.rows[0].height.0 - before.0
        );
    }
}

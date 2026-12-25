//! 画面の操作を無作為に混ぜて当て、保存して開き直しても中身が変わらないかを確かめる。
//! `PPEW_FUZZ_SEEDS=500` で回数を増やせる（`PPEW_FROM` で始める種、`PPEW_EVERY=1` で毎回保存して
//! 原因の操作を絞る）。失敗したら種と操作の並びを出す。

use ppew_core::edit::{
    CellRange, Format, History, Op, ShapeAddr, TextPos, TextTarget, bullet_op, delete_range_op,
    format_op, level_op, merge_paragraph_op, split_paragraph_op, text_body,
};
use ppew_core::layout::FontSystem;
use ppew_core::model::{
    Bullet, Color, Dash, EffectStart, Emu, Paragraph, PathCommand, Presentation, Run, Shape,
    ShapeKind, SourceRef, TextBody,
};
use ppew_core::package::{Limits, Package, open_package, open_package_bytes};
use ppew_ooxml::{load_presentation, save_presentation_to_vec};
use ppew_slides::connector;
use ppew_slides::insert::{self, ChartPreset, Insert, ShapePreset};
use ppew_slides::inspector::{self as ins, Field, TableAction, TransitionChoice};
use ppew_slides::slide_ops;
use ppew_slides::text_editing::grow_ops;

struct Rng(u64);

impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

/// 比べるために、保存で変わってよいもの（元の位置・ランの区切り・付き直す部品名）をそろえる。
fn normalize(p: &Presentation) -> Presentation {
    fn text(t: &mut TextBody) {
        t.paragraphs.iter_mut().for_each(para);
    }
    fn para(p: &mut Paragraph) {
        let mut runs: Vec<Run> = Vec::new();
        for r in p.runs.drain(..) {
            match runs.last_mut() {
                Some(l) if l.props == r.props => l.text.push_str(&r.text),
                _ if r.text.is_empty() => {}
                _ => runs.push(r),
            }
        }
        p.runs = runs;
    }
    fn shape(s: &mut Shape) {
        stretch(s);
        s.source = SourceRef::default();
        match &mut s.kind {
            ShapeKind::Geometry(g) => g.text.iter_mut().for_each(text),
            ShapeKind::Table(t) => {
                t.column_sources.iter_mut().for_each(|c| *c = None);
                for r in &mut t.rows {
                    r.source = None;
                    for c in &mut r.cells {
                        c.source = None;
                        text(&mut c.text);
                    }
                }
            }
            ShapeKind::Group { children, .. } => children.iter_mut().for_each(shape),
            // 図（SmartArt）の中の図形は番号を保存しない
            ShapeKind::Diagram { children } => children.iter_mut().for_each(|c| {
                shape(c);
                c.id = 0;
            }),
            ShapeKind::Chart(c) => c.part.clear(),
            ShapeKind::Picture(p) => p.image.part.clear(),
            _ => {}
        }
    }
    let mut p = p.clone();
    p.fonts_used.clear();
    p.warnings.clear();
    for s in &mut p.slides {
        s.source = SourceRef::default();
        // 消した図形を指す動きは、保存で外れる（画面の上では元に戻せるように残してある）
        let ids: Vec<u32> = s.shapes.iter().map(|x| x.id).collect();
        for step in &mut s.animation {
            step.effects.retain(|e| ids.contains(&e.shape_id));
            if let (true, Some(first)) = (step.on_click, step.effects.first_mut()) {
                first.start = EffectStart::OnClick;
            }
        }
        s.animation.retain(|step| !step.effects.is_empty());
        s.shapes.iter_mut().for_each(shape);
        // 「%」指定の段落の前後の間隔は、保存し直すと文字の大きさに合わせて計算し直す
        s.shapes.iter_mut().for_each(|x| {
            if let ShapeKind::Geometry(g) = &mut x.kind {
                for p in g.text.iter_mut().flat_map(|t| &mut t.paragraphs) {
                    p.space_before = Default::default();
                    p.space_after = Default::default();
                }
            }
        });
        s.notes.iter_mut().for_each(text);
    }
    for l in &mut p.layouts {
        l.decor.iter_mut().for_each(shape);
        l.placeholders
            .iter_mut()
            .for_each(|ph| shape(&mut ph.shape));
    }
    p
}

/// 違いを1か所だけ短く出す。
/// 自由な形は、描くときに伸ばすのと同じく今の大きさに直して比べる（丸めは 100 EMU まで無視）。
fn stretch(s: &mut Shape) {
    let now = s.transform.rect;
    match &mut s.kind {
        ShapeKind::Group { children, .. } | ShapeKind::Diagram { children } => {
            children.iter_mut().for_each(stretch);
        }
        ShapeKind::Geometry(g) => {
            let (w, h) = g.custom_size.take().unwrap_or((now.width, now.height));
            let fit = |v: &mut Emu, now: Emu, then: Emu| {
                if then.0 > 0 {
                    v.0 = (v.0 * now.0 / then.0 + 50) / 100 * 100;
                }
            };
            for c in &mut g.custom_path {
                let pts = match c {
                    PathCommand::MoveTo(x, y) | PathCommand::LineTo(x, y) => vec![(x, y)],
                    PathCommand::CubicTo(a, b, c, d, e, f) => vec![(a, b), (c, d), (e, f)],
                    PathCommand::Close => Vec::new(),
                };
                for (x, y) in pts {
                    fit(x, now.width, w);
                    fit(y, now.height, h);
                }
            }
        }
        _ => {}
    }
}

fn diff(a: &Presentation, b: &Presentation) -> Option<String> {
    let (a, b) = (normalize(a), normalize(b));
    if a == b {
        return None;
    }
    if a.slides.len() != b.slides.len() {
        return Some(format!("枚数 {} != {}", a.slides.len(), b.slides.len()));
    }
    for (i, (x, y)) in a.slides.iter().zip(&b.slides).enumerate() {
        if x.layout != y.layout {
            return Some(format!(
                "slide {i} のレイアウト {:?} != {:?}",
                x.layout, y.layout
            ));
        }
        if x.shapes.len() != y.shapes.len() {
            return Some(format!(
                "slide {i} の図形の数 {} != {}",
                x.shapes.len(),
                y.shapes.len()
            ));
        }
        for (j, (s, t)) in x.shapes.iter().zip(&y.shapes).enumerate() {
            if s != t {
                return Some(first_diff(
                    &format!("slide {i} shape {j}"),
                    &format!("{s:#?}"),
                    &format!("{t:#?}"),
                ));
            }
        }
        if x != y {
            return Some(first_diff(
                &format!("slide {i}"),
                &format!("{x:#?}"),
                &format!("{y:#?}"),
            ));
        }
    }
    Some(first_diff("資料", &format!("{a:#?}"), &format!("{b:#?}")))
}

fn first_diff(at: &str, a: &str, b: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    let n = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let ctx = |v: &[&str]| v[n.saturating_sub(6)..(n + 4).min(v.len())].join("\n");
    format!("{at}\n--- 編集後\n{}\n--- 読み直し\n{}", ctx(&a), ctx(&b))
}

/// 1x1 の PNG。
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

fn pick_shape(r: &mut Rng, p: &Presentation, slide: usize) -> Option<usize> {
    let own: Vec<usize> = p.slides[slide]
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.inherited)
        .map(|(i, _)| i)
        .collect();
    (!own.is_empty()).then(|| own[r.next(own.len())])
}

fn pick_target(r: &mut Rng, p: &Presentation, slide: usize) -> Option<TextTarget> {
    if r.next(8) == 0 {
        return Some(TextTarget::notes(slide));
    }
    let i = pick_shape(r, p, slide)?;
    let shape = ShapeAddr::top(slide, i);
    let cell = match &p.slides[slide].shapes[i].kind {
        ShapeKind::Geometry(_) => None,
        ShapeKind::Table(t) => {
            let row = r.next(t.rows.len());
            let col = r.next(t.column_widths.len());
            Some(ppew_core::edit::cell_owner(t, row, col)?)
        }
        _ => return None,
    };
    Some(TextTarget { shape, cell })
}

/// 文字の中の位置（文字の境目）。
fn pick_pos(r: &mut Rng, body: &TextBody) -> Option<TextPos> {
    if body.paragraphs.is_empty() {
        return None;
    }
    let paragraph = r.next(body.paragraphs.len());
    let s: String = body.paragraphs[paragraph]
        .runs
        .iter()
        .map(|x| x.text.as_str())
        .collect();
    let mut ends: Vec<usize> = s.char_indices().map(|(i, _)| i).collect();
    ends.push(s.len());
    Some(TextPos {
        paragraph,
        offset: ends[r.next(ends.len())],
    })
}

const WORDS: [&str; 7] = ["あ", "資料 ", "A&B<c>", "  ", "1,234", "\"引用\"", "𠮷🎉"];

/// 操作を1つ作る。作れないときは空。
/// `s` と次のスライド（昇順）。
fn two_slides(s: usize, count: usize) -> Vec<usize> {
    let mut v = vec![s];
    if count > 1 {
        v.push((s + 1) % count);
    }
    v.sort_unstable();
    v
}

fn random_ops(r: &mut Rng, p: &Presentation, pkg: &Package, slide: &mut usize) -> Vec<Op> {
    *slide = (*slide).min(p.slides.len().saturating_sub(1));
    if p.slides.is_empty() {
        return slide_ops::add_slide_op(p, 0, slide_ops::default_layout(p, 0))
            .map(|x| vec![x.0])
            .unwrap_or_default();
    }
    if r.next(6) == 0 {
        *slide = r.next(p.slides.len());
    }
    let s = *slide;
    let one = |o: Option<Op>| o.into_iter().collect::<Vec<_>>();
    let color = [
        None,
        Some(Color::rgb(255, 0, 0)),
        Some(Color::rgb(0, 128, 64)),
    ][r.next(3)];
    // 線があれば、ときどき端を図形の接続点へ動かす
    let shapes = &p.slides[*slide].shapes;
    if let Some(i) = shapes
        .iter()
        .position(|x| !x.inherited && connector::is_connector(x))
        && r.next(4) == 0
        && let to = connector::sites(&p.slides[*slide])
        && !to.is_empty()
    {
        let to = to[r.next(to.len())].at;
        let new = connector::moved_end(&p.slides[*slide], &shapes[i], r.next(2), to);
        return vec![Op::ReplaceShape {
            shape: ShapeAddr::top(*slide, i),
            new: Box::new(new),
        }];
    }
    match r.next(20) {
        // 図形を足す
        0 | 1 => {
            let what = match r.next(5) {
                0 => Insert::Text,
                1 => Insert::Shape(ShapePreset::ALL[r.next(ShapePreset::ALL.len())]),
                2 => match insert::check_image(PNG.to_vec()) {
                    Ok(i) => Insert::Image(i),
                    Err(e) => panic!("{e}"),
                },
                3 => Insert::Table {
                    rows: 1 + r.next(4),
                    cols: 1 + r.next(4),
                },
                _ => Insert::Chart(ChartPreset::ALL[r.next(4)]),
            };
            one(insert::insert_op(p, s, what, |n| pkg.contains(n))
                .ok()
                .map(|x| x.0))
        }
        // 文字を打つ
        2 | 3 => {
            let Some(t) = pick_target(r, p, s) else {
                return Vec::new();
            };
            let Some(body) = text_body(p, &t) else {
                return Vec::new();
            };
            let Some(at) = pick_pos(r, body) else {
                return Vec::new();
            };
            vec![Op::InsertText {
                target: t,
                paragraph: at.paragraph,
                offset: at.offset,
                text: WORDS[r.next(WORDS.len())].into(),
            }]
        }
        // 文字の書式・段落
        4 | 5 => {
            let Some(t) = pick_target(r, p, s) else {
                return Vec::new();
            };
            let Some(body) = text_body(p, &t) else {
                return Vec::new();
            };
            let (Some(a), Some(b)) = (pick_pos(r, body), pick_pos(r, body)) else {
                return Vec::new();
            };
            let n = body.paragraphs.len();
            let op = match r.next(6) {
                0 => {
                    let f = match r.next(5) {
                        0 => Format::Bold(r.next(2) == 0),
                        1 => Format::Italic(r.next(2) == 0),
                        2 => Format::Underline(r.next(2) == 0),
                        3 => Format::Size([1200, 2400, 4000][r.next(3)]),
                        _ => Format::Color(Color::rgb(0, 0, 255)),
                    };
                    format_op(p, &t, a, b, &f).ok()
                }
                1 => split_paragraph_op(p, &t, a).ok().map(|x| x.0),
                2 => merge_paragraph_op(p, &t, a.paragraph).ok().map(|x| x.0),
                3 => delete_range_op(p, &t, a, b).ok().map(|x| x.0),
                4 => {
                    let bullet = [None, Some(Bullet::Char("•".into()))][r.next(2)].clone();
                    bullet_op(p, &t, a.paragraph..n, bullet).ok()
                }
                _ => {
                    let delta = if r.next(2) == 0 { 1 } else { -1 };
                    level_op(p, &t, a.paragraph..a.paragraph + 1, delta).ok()
                }
            };
            one(op)
        }
        // 図形の見た目と位置
        6 => {
            let Some(i) = pick_shape(r, p, s) else {
                return Vec::new();
            };
            let op = match r.next(5) {
                0 => ins::fill_op(p, s, i, color),
                1 => ins::line_op(p, s, i, color),
                2 => ins::dash_op(p, s, i, [Dash::Solid, Dash::Dash][r.next(2)]),
                3 => ins::alt_text_op(p, s, i, WORDS[r.next(WORDS.len())]),
                _ => {
                    let f = [Field::X, Field::Y, Field::Width, Field::Height][r.next(4)];
                    let v = ["0", "1.5", "7", "45"][r.next(4)];
                    ins::position_op(p, s, i, f, v).ok().flatten()
                }
            };
            one(op)
        }
        // 図形を消す・重ね順
        7 => {
            let Some(i) = pick_shape(r, p, s) else {
                return Vec::new();
            };
            let shape = ShapeAddr::top(s, i);
            if r.next(2) == 0 {
                vec![Op::DeleteShape { shape }]
            } else {
                match pick_shape(r, p, s) {
                    Some(to) if to != i => vec![Op::MoveShape { shape, to }],
                    _ => Vec::new(),
                }
            }
        }
        // 図形のコピー＆貼り付け（別のスライドへも）
        8 => {
            let Some(i) = pick_shape(r, p, s) else {
                return Vec::new();
            };
            let copy = p.slides[s].shapes[i].clone();
            let to = r.next(p.slides.len());
            insert::paste_ops(p, to, &[copy])
                .map(|x| x.0)
                .unwrap_or_default()
        }
        // 表
        9 | 10 => {
            let Some(i) = pick_shape(r, p, s) else {
                return Vec::new();
            };
            let ShapeKind::Table(t) = &p.slides[s].shapes[i].kind else {
                return Vec::new();
            };
            let addr = ShapeAddr::top(s, i);
            let (rows, cols) = (t.rows.len(), t.column_widths.len());
            let range = CellRange {
                first: (r.next(rows), r.next(cols)),
                last: (r.next(rows), r.next(cols)),
            };
            match r.next(11) {
                0 => ins::table_ops(p, &addr, range, TableAction::InsertRowAbove),
                1 => ins::table_ops(p, &addr, range, TableAction::InsertRowBelow),
                2 => ins::table_ops(p, &addr, range, TableAction::InsertColumnLeft),
                3 => ins::table_ops(p, &addr, range, TableAction::InsertColumnRight),
                4 => ins::table_ops(p, &addr, range, TableAction::Merge),
                5 => ins::table_ops(p, &addr, range, TableAction::Split),
                6 => ins::table_ops(p, &addr, range, TableAction::DeleteRows),
                7 => ins::table_ops(p, &addr, range, TableAction::DeleteColumns),
                8 => {
                    let c = [None, Some(0), Some(1)][r.next(3)];
                    ins::table_ops(p, &addr, range, TableAction::Fill(c))
                }
                9 => {
                    let f = [Field::ColumnWidth, Field::RowHeight][r.next(2)];
                    ins::table_len_ops(p, &addr, range, f, ["1", "3.2"][r.next(2)])
                }
                _ => Ok(one(ins::table_style_op(
                    p,
                    s,
                    i,
                    r.next(2) == 0,
                    r.next(2) == 0,
                ))),
            }
            .unwrap_or_default()
        }
        // グラフ
        11 => {
            let Some(i) = pick_shape(r, p, s) else {
                return Vec::new();
            };
            let addr = ShapeAddr::top(s, i);
            if r.next(2) == 0 {
                one(ins::chart_options_op(
                    p,
                    &addr,
                    r.next(2) == 0,
                    r.next(2) == 0,
                ))
            } else {
                let f = Field::Chart {
                    series: r.next(2),
                    index: r.next(4),
                    x: r.next(5) == 0,
                };
                one(
                    ins::chart_value_op(p, &addr, f, ["0", "12.5", "-3", "1000000"][r.next(4)])
                        .ok()
                        .flatten(),
                )
            }
        }
        // スライドを足す・複製・削除・並べ替え
        12 => one(
            slide_ops::add_slide_op(p, s, slide_ops::default_layout(p, s))
                .ok()
                .map(|x| x.0),
        ),
        // 一覧で2枚選んだのと同じ並び（s と、その次）
        13 => slide_ops::duplicate_ops(&p.slides, &two_slides(s, p.slides.len())).0,
        14 if p.slides.len() > 2 => slide_ops::delete_ops(&two_slides(s, p.slides.len())),
        15 => {
            let set = two_slides(s, p.slides.len());
            let to = r.next(p.slides.len());
            slide_ops::move_many_ops(p.slides.len(), &set, s, to)
                .map(|x| x.0)
                .unwrap_or_default()
        }
        16 => one(ins::background_op(p, s, color)),
        17 => one(ins::layout_op(p, s, r.next(p.layouts.len()))),
        18 => one(ins::transition_op(p, s, TransitionChoice::ALL[r.next(4)])),
        _ => Vec::new(),
    }
}

fn reload(bytes: Vec<u8>) -> Result<(Package, Presentation), String> {
    let pkg = open_package_bytes(bytes, &Limits::default()).map_err(|e| format!("開く: {e:?}"))?;
    let pres = load_presentation(&pkg).map_err(|e| format!("読む: {e:?}"))?;
    Ok((pkg, pres))
}

/// 1つの種を回す。
fn run(seed: u64, fixture: &str, steps: usize) -> Result<(), String> {
    let path = format!(
        "{}/../../tests/fixtures/{fixture}",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut pkg = open_package(path, &Limits::default()).map_err(|e| format!("{e:?}"))?;
    let mut base = load_presentation(&pkg).map_err(|e| format!("{e:?}"))?;
    let mut pres = base.clone();
    let mut history = History::new();
    let mut fonts = FontSystem::bundled_only();
    let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut slide = 0;
    let mut log: Vec<String> = Vec::new();
    for step in 0..steps {
        let fail = |what: String, log: &[String]| {
            let tail = &log[log.len().saturating_sub(12)..];
            Err(format!("step {step}: {what}\n{}", tail.join("\n")))
        };
        match r.next(20) {
            0 | 1 => {
                let done = history.undo(&mut pres).map_err(|e| format!("{e:?}"));
                log.push(format!("undo {done:?}"));
                if let Err(e) = done {
                    return fail(format!("元に戻せない {e}"), &log);
                }
            }
            2 => {
                let done = history.redo(&mut pres).map_err(|e| format!("{e:?}"));
                log.push(format!("redo {done:?}"));
                if let Err(e) = done {
                    return fail(format!("やり直せない {e}"), &log);
                }
            }
            _ => {
                for op in random_ops(&mut r, &pres, &pkg, &mut slide) {
                    let mut name = format!("{op:?}");
                    name.truncate(
                        (0..=200)
                            .rev()
                            .find(|&i| name.is_char_boundary(i))
                            .unwrap_or(0),
                    );
                    log.push(name);
                    let typed = match &op {
                        Op::InsertText { target, .. } | Op::DeleteText { target, .. } => {
                            Some(target.clone())
                        }
                        _ => None,
                    };
                    let touched = connector::touched(&pres.slides, std::slice::from_ref(&op));
                    // 断られる操作（番号が合わないなど）は画面でも断るので続ける
                    if let Err(e) = history.apply(&mut pres, op) {
                        log.push(format!("  -> {e:?}"));
                        continue;
                    }
                    // 画面と同じく、つないだ線を合わせる
                    let follow = connector::follow_touched(&pres.slides, &touched);
                    if !follow.is_empty() {
                        history
                            .apply_merged(&mut pres, follow)
                            .map_err(|e| format!("{e:?}"))?;
                    }
                    if let Some(t) = typed {
                        // 画面と同じく、打った後は枠を伸ばすか縮小率を直す
                        let ops = grow_ops(&pres, &mut fonts, &t);
                        if !ops.is_empty() {
                            history
                                .apply_merged(&mut pres, ops)
                                .map_err(|e| format!("{e:?}"))?;
                        }
                    }
                }
            }
        }
        // ときどき保存して読み直す（自動保存）。さらにときどき、閉じて開き直す。
        if std::env::var_os("PPEW_EVERY").is_some() || step % 17 == 16 || step + 1 == steps {
            let bytes = match save_presentation_to_vec(&pkg, &base, &pres) {
                Ok(b) => b,
                Err(e) => return fail(format!("保存できない: {e:?}"), &log),
            };
            let (after, reloaded) = match reload(bytes) {
                Ok(x) => x,
                Err(e) => return fail(e, &log),
            };
            if let Some(d) = diff(&pres, &reloaded) {
                return fail(d, &log);
            }
            if r.next(3) == 0 {
                log.push("閉じて開き直す".into());
                (pkg, base) = (after, reloaded);
                pres = base.clone();
                history = History::new();
            }
        }
    }
    // 全部元に戻して保存すると、開いたときの中身になる
    while history.undo(&mut pres).map_err(|e| format!("{e:?}"))? {}
    let bytes = save_presentation_to_vec(&pkg, &base, &pres).map_err(|e| format!("{e:?}"))?;
    let (_, reloaded) = reload(bytes)?;
    match diff(&base, &reloaded) {
        Some(d) => Err(format!("全部元に戻した後: {d}")),
        None => Ok(()),
    }
}

#[test]
fn random_operations_survive_save_and_reopen() {
    let seeds: u64 = std::env::var("PPEW_FUZZ_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(48);
    let fixtures = [
        "basic.pptx",
        "charts.pptx",
        "notes.pptx",
        "comments.pptx",
        "animation.pptx",
        "fidelity.pptx",
    ];
    let from: u64 = std::env::var("PPEW_FROM")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()) as u64;
    let mut failures: Vec<(u64, String)> = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..threads)
            .map(|k| {
                scope.spawn(move || {
                    (from + k..seeds)
                        .step_by(threads as usize)
                        .filter_map(|seed| {
                            let f = fixtures[seed as usize % fixtures.len()];
                            run(seed, f, 120)
                                .err()
                                .map(|e| (seed, format!("== seed {seed} {f}\n{e}")))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        jobs.into_iter()
            .flat_map(|j| j.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
            .collect()
    });
    failures.sort();
    let failures: Vec<String> = failures.into_iter().map(|f| f.1).collect();
    assert!(
        failures.is_empty(),
        "{} 件\n{}",
        failures.len(),
        failures[..failures.len().min(
            std::env::var("PPEW_SHOW")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(4)
        )]
            .join("\n")
    );
}

/// 同じスライドに貼ったグラフの写しを変えても、元のグラフは変わらない。
#[test]
fn copied_chart_on_same_slide_is_edited_alone() -> Result<(), String> {
    let path = format!(
        "{}/../../tests/fixtures/charts.pptx",
        env!("CARGO_MANIFEST_DIR")
    );
    let pkg = open_package(path, &Limits::default()).map_err(|e| format!("{e:?}"))?;
    let base = load_presentation(&pkg).map_err(|e| format!("{e:?}"))?;
    let chart = |s: &Shape| matches!(&s.kind, ShapeKind::Chart(c) if c.chart.is_some());
    let slide = base
        .slides
        .iter()
        .position(|s| s.shapes.iter().any(chart))
        .ok_or("グラフが無い")?;
    let i = base.slides[slide]
        .shapes
        .iter()
        .position(chart)
        .ok_or("グラフが無い")?;
    let mut pres = base.clone();
    let mut history = History::new();
    let copy = pres.slides[slide].shapes[i].clone();
    let (ops, picked) = insert::paste_ops(&pres, slide, &[copy]).ok_or("貼れない")?;
    for op in ops {
        history.apply(&mut pres, op).map_err(|e| format!("{e:?}"))?;
    }
    let addr = ShapeAddr::top(slide, picked[0]);
    let op = ins::chart_options_op(&pres, &addr, false, false).ok_or("変わらない")?;
    history.apply(&mut pres, op).map_err(|e| format!("{e:?}"))?;
    let bytes = save_presentation_to_vec(&pkg, &base, &pres).map_err(|e| format!("{e:?}"))?;
    match diff(&pres, &reload(bytes)?.1) {
        Some(d) => Err(d),
        None => Ok(()),
    }
}

/// 足したグラフは、開き直した後も目盛線と凡例を切り替えられる。
#[test]
fn inserted_charts_keep_options_after_reopen() -> Result<(), String> {
    let path = format!(
        "{}/../../tests/fixtures/basic.pptx",
        env!("CARGO_MANIFEST_DIR")
    );
    for preset in ChartPreset::ALL {
        let e = |x: &str| format!("{preset:?} {x}");
        let pkg = open_package(&path, &Limits::default()).map_err(|x| e(&x.to_string()))?;
        let base = load_presentation(&pkg).map_err(|x| e(&x.to_string()))?;
        let mut pres = base.clone();
        let mut history = History::new();
        let (op, i) =
            insert::insert_op(&pres, 0, Insert::Chart(preset), |n| pkg.contains(n)).map_err(e)?;
        history
            .apply(&mut pres, op)
            .map_err(|x| e(&x.to_string()))?;
        let bytes = save_presentation_to_vec(&pkg, &base, &pres).map_err(|x| e(&x.to_string()))?;
        let (pkg, base) = reload(bytes)?;
        let mut pres = base.clone();
        for (legend, grid) in [(false, false), (true, true), (true, false)] {
            let Some(op) = ins::chart_options_op(&pres, &ShapeAddr::top(0, i), legend, grid) else {
                continue;
            };
            history
                .apply(&mut pres, op)
                .map_err(|x| e(&x.to_string()))?;
            let bytes =
                save_presentation_to_vec(&pkg, &base, &pres).map_err(|x| e(&x.to_string()))?;
            if let Some(d) = diff(&pres, &reload(bytes)?.1) {
                return Err(e(&format!("legend={legend} grid={grid}\n{d}")));
            }
        }
    }
    Ok(())
}

/// 無作為の試験で見つかった種（深さの違う段落の書式、別のレイアウトへ写したプレースホルダー）。
#[test]
fn found_seeds_survive_save_and_reopen() {
    for (seed, fixture) in [
        (413, "fidelity.pptx"),
        (582, "basic.pptx"),
        (1161, "comments.pptx"),
        (857, "fidelity.pptx"),
        (1787, "fidelity.pptx"),
    ] {
        assert_eq!(run(seed, fixture, 120), Ok(()), "seed {seed} {fixture}");
    }
}

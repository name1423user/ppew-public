//! 文字の編集（M3-T03、AC-005 / AC-006）: 書式・箇条書き・段落の分割と結合・段落をまたぐ削除、
//! 連続入力を1回の元に戻すにまとめる規則。
//!
//! 操作はすべて既存の [`Op`]（`ReplaceTextBody` / `DeleteText`）として作る。[`History::apply`] で
//! 適用すれば元に戻せ、[`Change`](super::Change) も記録される。

use std::ops::Range;

use super::{EditError, History, Op, TextTarget};
use crate::model::{Bullet, Color, Emu, Paragraph, Presentation, Run, ShapeKind, TextBody};

/// 文字の枠の中の位置（段落の番号と、段落の中のバイト位置）。並びは文書の順。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextPos {
    pub paragraph: usize,
    pub offset: usize,
}

/// 文字の書式の変更（AC-006）。
#[derive(Clone, Debug, PartialEq)]
pub enum Format {
    /// 欧文と和文の両方のフォント名。
    Font(String),
    /// 大きさ（1/100 ポイント）。
    Size(u32),
    Color(Color),
    Bold(bool),
    Italic(bool),
    Underline(bool),
}

impl Format {
    fn apply(&self, p: &mut crate::model::RunProps) {
        match self {
            Format::Font(name) => {
                p.latin_font = name.clone();
                p.east_asian_font = name.clone();
            }
            Format::Size(v) => p.size = *v,
            Format::Color(c) => p.color = *c,
            Format::Bold(v) => p.bold = *v,
            Format::Italic(v) => p.italic = *v,
            Format::Underline(v) => p.underline = *v,
        }
    }
}

/// 箇条書きを付けたときの字下げ（PowerPoint の既定と同じ 0.79cm のぶら下げ）。
pub const BULLET_INDENT: Emu = Emu(285_750);

/// 図形かセル・ノートの文字（読むだけ）。UI が配置（`layout_text_box`）に渡すのに使う。
pub fn text_body<'a>(pres: &'a Presentation, target: &TextTarget) -> Option<&'a TextBody> {
    let slide = pres.slides.get(target.shape.slide)?;
    if target.is_notes() {
        return slide.notes.as_ref().filter(|_| target.cell.is_none());
    }
    let (first, rest) = target.shape.path.split_first()?;
    let mut s = slide.shapes.get(*first)?;
    for &i in rest {
        let ShapeKind::Group { children, .. } = &s.kind else {
            return None;
        };
        s = children.get(i)?;
    }
    match (&s.kind, target.cell) {
        (ShapeKind::Geometry(g), None) => g.text.as_ref(),
        (ShapeKind::Table(t), Some((r, c))) => t.rows.get(r)?.cells.get(c).map(|c| &c.text),
        _ => None,
    }
}

fn body_of<'a>(pres: &'a Presentation, target: &TextTarget) -> Result<&'a TextBody, EditError> {
    text_body(pres, target).ok_or(EditError::WrongTarget)
}

fn replace(target: &TextTarget, body: TextBody) -> Op {
    Op::ReplaceTextBody {
        target: target.clone(),
        new: Box::new(body),
    }
}

/// `start`〜`end`（順不同）の文字の書式を変える。範囲が段落の終わりに届く段落は、
/// 末尾の書式（続けて打つ文字と空の段落の書式）も変える。空の段落にカーソルだけでも効く。
pub fn format_op(
    pres: &Presentation,
    target: &TextTarget,
    start: TextPos,
    end: TextPos,
    format: &Format,
) -> Result<Op, EditError> {
    let (s, e) = (start.min(end), start.max(end));
    let mut body = body_of(pres, target)?.clone();
    if e.paragraph >= body.paragraphs.len() {
        return Err(EditError::WrongTarget);
    }
    for i in s.paragraph..=e.paragraph {
        let p = &mut body.paragraphs[i];
        let len = para_len(p);
        let from = if i == s.paragraph { s.offset } else { 0 };
        let to = if i == e.paragraph { e.offset } else { len };
        // mutants: equivalent — from > to は from が段落の長さを超えるときだけで、to > len と同じく split_runs が BadOffset を返す
        if from > to || to > len {
            return Err(EditError::BadOffset);
        }
        let (head, rest) = split_runs(&p.runs, from)?;
        let (mut mid, tail) = split_runs(&rest, to - from)?;
        for r in &mut mid {
            format.apply(&mut r.props);
        }
        if to == len {
            format.apply(&mut p.end_props);
        }
        p.runs = normalize(head.into_iter().chain(mid).chain(tail));
    }
    Ok(replace(target, body))
}

/// 段落 `paragraphs` の箇条書きを付ける・外す。付けるとき字下げが無ければ [`BULLET_INDENT`] の
/// ぶら下げにし、外すときその既定の字下げなら 0 に戻す。
pub fn bullet_op(
    pres: &Presentation,
    target: &TextTarget,
    paragraphs: Range<usize>,
    bullet: Option<Bullet>,
) -> Result<Op, EditError> {
    let mut body = body_of(pres, target)?.clone();
    let ps = body
        .paragraphs
        .get_mut(paragraphs)
        .ok_or(EditError::WrongTarget)?;
    for p in ps {
        match &bullet {
            Some(_) if p.margin_left == Emu(0) && p.indent == Emu(0) => {
                p.margin_left = BULLET_INDENT;
                p.indent = Emu(-BULLET_INDENT.0);
            }
            None if p.margin_left == BULLET_INDENT && p.indent == Emu(-BULLET_INDENT.0) => {
                p.margin_left = Emu(0);
                p.indent = Emu(0);
            }
            _ => {}
        }
        p.bullet = bullet.clone();
    }
    Ok(replace(target, body))
}

/// 段落 `paragraphs` の階層を `delta` だけ下げる（Tab）・上げる（Shift+Tab）。同じ枠に移り先の階層の
/// 段落があれば、その字下げと文字の大きさに合わせる。無ければ字下げを1段ぶんずらす。
pub fn level_op(
    pres: &Presentation,
    target: &TextTarget,
    paragraphs: Range<usize>,
    delta: i8,
) -> Result<Op, EditError> {
    let mut body = body_of(pres, target)?.clone();
    let others = body.paragraphs.clone();
    let ps = body
        .paragraphs
        .get_mut(paragraphs)
        .ok_or(EditError::WrongTarget)?;
    for p in ps {
        let level = p.level.saturating_add_signed(delta).min(8);
        if level == p.level {
            continue;
        }
        let shift = i64::from(level) - i64::from(p.level);
        p.level = level;
        match others
            .iter()
            .find(|o| o.level == level && o.bullet.is_some() == p.bullet.is_some())
        {
            Some(o) => {
                p.margin_left = o.margin_left;
                p.indent = o.indent;
                p.bullet = o.bullet.clone();
                if let Some(size) = o.runs.first().map(|r| r.props.size) {
                    for r in &mut p.runs {
                        r.props.size = size;
                    }
                    p.end_props.size = size;
                }
            }
            None => p.margin_left = Emu((p.margin_left.0 + shift * BULLET_INDENT.0).max(0)),
        }
    }
    Ok(replace(target, body))
}

/// 段落を `at` で2つに分ける（Enter）。後ろの段落は段落の書式を引き継ぎ、空になるときは
/// カーソルの直前の文字の書式で打ち始める。戻り値の位置は分けた後のカーソル（後ろの段落の頭）。
pub fn split_paragraph_op(
    pres: &Presentation,
    target: &TextTarget,
    at: TextPos,
) -> Result<(Op, TextPos), EditError> {
    let mut body = body_of(pres, target)?.clone();
    let p = body
        .paragraphs
        .get_mut(at.paragraph)
        .ok_or(EditError::WrongTarget)?;
    let (head, tail) = split_runs(&p.runs, at.offset)?;
    let mut second = p.clone();
    if let Some(last) = head.last() {
        second.end_props = last.props.clone();
        second.end_props.slide_number = None;
    }
    if let Some(first) = p.runs.first().filter(|_| head.is_empty()) {
        p.end_props = first.props.clone();
        p.end_props.slide_number = None;
    }
    p.runs = head;
    second.runs = tail;
    body.paragraphs.insert(at.paragraph + 1, second);
    Ok((
        replace(target, body),
        TextPos {
            paragraph: at.paragraph + 1,
            offset: 0,
        },
    ))
}

/// 段落 `paragraph` を前の段落の後ろにつなぐ（段落の頭での Backspace）。段落の書式は前の段落のまま。
/// 戻り値の位置はつないだ所。先頭の段落なら `WrongTarget`（UI は何もしない）。
pub fn merge_paragraph_op(
    pres: &Presentation,
    target: &TextTarget,
    paragraph: usize,
) -> Result<(Op, TextPos), EditError> {
    let mut body = body_of(pres, target)?.clone();
    if paragraph == 0 || paragraph >= body.paragraphs.len() {
        return Err(EditError::WrongTarget);
    }
    let cur = body.paragraphs.remove(paragraph);
    let prev = &mut body.paragraphs[paragraph - 1];
    let pos = TextPos {
        paragraph: paragraph - 1,
        offset: para_len(prev),
    };
    if prev.runs.is_empty() && cur.runs.is_empty() {
        prev.end_props = cur.end_props.clone();
    }
    let runs = std::mem::take(&mut prev.runs);
    prev.runs = normalize(runs.into_iter().chain(cur.runs));
    Ok((replace(target, body), pos))
}

/// `start`〜`end`（順不同）を消す。1つの段落の中なら `DeleteText`、またぐときは前の段落の頭と
/// 後ろの段落の残りをつなぐ（段落の書式は前の段落）。戻り値の位置は消した後のカーソル。
pub fn delete_range_op(
    pres: &Presentation,
    target: &TextTarget,
    start: TextPos,
    end: TextPos,
) -> Result<(Op, TextPos), EditError> {
    let (s, e) = (start.min(end), start.max(end));
    if s.paragraph == e.paragraph {
        return Ok((
            Op::DeleteText {
                target: target.clone(),
                paragraph: s.paragraph,
                range: s.offset..e.offset,
            },
            s,
        ));
    }
    let mut body = body_of(pres, target)?.clone();
    if e.paragraph >= body.paragraphs.len() {
        return Err(EditError::WrongTarget);
    }
    let (_, tail) = split_runs(&body.paragraphs[e.paragraph].runs, e.offset)?;
    let first = &mut body.paragraphs[s.paragraph];
    let (head, _) = split_runs(&first.runs, s.offset)?;
    first.runs = normalize(head.into_iter().chain(tail));
    body.paragraphs.drain(s.paragraph + 1..=e.paragraph);
    Ok((replace(target, body), s))
}

fn para_len(p: &Paragraph) -> usize {
    p.runs.iter().map(|r| r.text.len()).sum()
}

/// ランの並びを `at`（段落の中のバイト位置）で前後に分ける。
fn split_runs(runs: &[Run], at: usize) -> Result<(Vec<Run>, Vec<Run>), EditError> {
    let mut head = Vec::new();
    let mut tail = Vec::new();
    let mut start = 0;
    for run in runs {
        let end = start + run.text.len();
        if end <= at {
            head.push(run.clone());
        } else if start >= at {
            tail.push(run.clone());
        } else {
            let k = at - start;
            let (a, b) = (run.text.get(..k), run.text.get(k..));
            let (Some(a), Some(b)) = (a, b) else {
                return Err(EditError::BadOffset);
            };
            head.push(Run {
                text: a.to_string(),
                props: run.props.clone(),
            });
            tail.push(Run {
                text: b.to_string(),
                props: run.props.clone(),
            });
        }
        start = end;
    }
    if at > start {
        return Err(EditError::BadOffset);
    }
    Ok((head, tail))
}

/// 空のランを除き、同じ書式の隣り合うランをつなぐ。
fn normalize(runs: impl IntoIterator<Item = Run>) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    for r in runs {
        if r.text.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.props == r.props => last.text.push_str(&r.text),
            _ => out.push(r),
        }
    }
    out
}

/// 入力の種類（連続入力をまとめるかの判定に使う）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypingKind {
    /// 文字を打つ（IME の確定を含む）。
    Insert,
    /// Backspace・Delete で1文字消す。
    Delete,
}

/// これより間が空いたら別の「元に戻す」にする（ミリ秒）。
pub const TYPING_PAUSE_MS: u64 = 1000;

/// 1文字ずつの入力を1回の元に戻すにまとめる規則。同じ文字の枠で、同じ種類の入力が、
/// 前回の入力の後のカーソル位置から [`TYPING_PAUSE_MS`] 以内に続くならまとめる。
///
/// 使い方: 入力のたびに [`TypingGroup::continues`] を呼び、真なら [`History::apply_merged`]、
/// 偽なら [`History::apply`]。クリック・矢印キー・書式の変更・元に戻す/やり直しの後は
/// [`TypingGroup::reset`] を呼ぶ。
#[derive(Clone, Debug, Default)]
pub struct TypingGroup {
    last: Option<(TextTarget, TypingKind, TextPos, u64)>,
}

impl TypingGroup {
    /// 今回の入力が前回の続きか。`before` / `after` は入力の前と後のカーソル位置、`now_ms` は今の時刻。
    pub fn continues(
        &mut self,
        target: &TextTarget,
        kind: TypingKind,
        before: TextPos,
        after: TextPos,
        now_ms: u64,
    ) -> bool {
        let merge = self.last.as_ref().is_some_and(|(t, k, pos, at)| {
            t == target
                && *k == kind
                && *pos == before
                && now_ms >= *at
                && now_ms - at <= TYPING_PAUSE_MS
        });
        self.last = Some((target.clone(), kind, after, now_ms));
        merge
    }

    /// まとめを切る（次の入力は新しい元に戻すになる）。
    pub fn reset(&mut self) {
        self.last = None;
    }
}

impl History {
    /// 操作を直前の1回分に足して適用する（連続入力をまとめる）。直前が無い・やり直しが残っている
    /// （元に戻した直後）ときは新しい1回分にする。
    pub fn apply_merged(&mut self, pres: &mut Presentation, ops: Vec<Op>) -> Result<(), EditError> {
        if !self.redo.is_empty() || self.undo.is_empty() {
            return self.apply_group(pres, ops);
        }
        let inverses = self.run(pres, ops)?;
        if let Some(last) = self.undo.back_mut() {
            for inv in inverses {
                if !already_restored(last, &inv) {
                    last.push(inv);
                }
            }
        }
        Ok(())
    }
}

/// 段落の逆操作 `inv` が要らないか。同じ段落のもっと古い逆操作があれば、元に戻すと（後ろから適用するので）
/// そちらが上書きする。打鍵ごとに段落の写しを残すと、長く打つほどメモリが2乗で増える。
/// 間にあってよいのは、段落の番号を変えず、段落の中身も読まない操作だけ。
fn already_restored(group: &[Op], inv: &Op) -> bool {
    let Op::ReplaceParagraph {
        target, paragraph, ..
    } = inv
    else {
        return false;
    };
    group
        .iter()
        .rev()
        .take_while(|o| matches!(o, Op::ReplaceParagraph { .. } | Op::SetTransform { .. }))
        .any(|o| {
            matches!(o, Op::ReplaceParagraph { target: t, paragraph: p, .. } if t == target && p == paragraph)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{Change, ShapeAddr};
    use crate::model::{Geometry, RunProps, Shape, Slide, SourceRef, Transform};

    fn run(text: &str, bold: bool) -> Run {
        Run {
            text: text.into(),
            props: RunProps {
                bold,
                ..RunProps::default()
            },
        }
    }

    fn para(runs: Vec<Run>) -> Paragraph {
        Paragraph {
            runs,
            ..Paragraph::default()
        }
    }

    fn pres(paras: Vec<Paragraph>) -> Presentation {
        Presentation {
            slides: vec![Slide {
                shapes: vec![Shape {
                    id: 1,
                    name: String::new(),
                    transform: Transform::default(),
                    kind: ShapeKind::Geometry(Geometry {
                        text: Some(TextBody {
                            paragraphs: paras,
                            ..TextBody::default()
                        }),
                        ..Geometry::default()
                    }),
                    source: SourceRef {
                        part: "/ppt/slides/slide1.xml".into(),
                        path: vec![2, 0],
                    },
                    inherited: false,
                    hyperlink: None,
                    placeholder: None,
                }],
                source: SourceRef {
                    part: "/ppt/slides/slide1.xml".into(),
                    path: vec![],
                },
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

    fn texts(p: &Presentation) -> Vec<Vec<(String, bool)>> {
        text_body(p, &target())
            .map(|b| {
                b.paragraphs
                    .iter()
                    .map(|p| {
                        p.runs
                            .iter()
                            .map(|r| (r.text.clone(), r.props.bold))
                            .collect()
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn v(items: &[&[(&str, bool)]]) -> Vec<Vec<(String, bool)>> {
        items
            .iter()
            .map(|p| p.iter().map(|&(t, b)| (t.to_string(), b)).collect())
            .collect()
    }

    /// 適用 → 元に戻す → やり直しを通し、変えた場所が記録されることを確かめる。
    fn apply_and_check_undo(p: &mut Presentation, op: Op, expect: Vec<Vec<(String, bool)>>) {
        let before = p.clone();
        let mut h = History::new();
        h.apply(p, op).unwrap();
        assert_eq!(texts(p), expect);
        assert_eq!(
            h.changes(),
            &[Change::Shape {
                slide_part: "/ppt/slides/slide1.xml".into(),
                shape: SourceRef {
                    part: "/ppt/slides/slide1.xml".into(),
                    path: vec![2, 0],
                },
            }]
        );
        let after = p.clone();
        assert!(h.undo(p).unwrap());
        assert_eq!(*p, before);
        assert!(h.redo(p).unwrap());
        assert_eq!(*p, after);
    }

    #[test]
    fn text_edit_format_splits_and_merges_runs() {
        let mut p = pres(vec![
            para(vec![run("あい", false), run("うえ", true)]),
            para(vec![run("おか", false)]),
        ]);
        // 「い」〜「う」を太字に: 前後で分かれ、同じ書式の隣はつながる。
        let op = format_op(&p, &target(), at(0, 3), at(0, 9), &Format::Bold(true)).unwrap();
        apply_and_check_undo(
            &mut p,
            op,
            v(&[&[("あ", false), ("いうえ", true)], &[("おか", false)]]),
        );
        // 段落をまたぐ（逆向きの指定でも同じ）。
        let mut p = pres(vec![
            para(vec![run("あい", false)]),
            para(vec![run("おか", false)]),
        ]);
        let op = format_op(&p, &target(), at(1, 3), at(0, 3), &Format::Bold(true)).unwrap();
        apply_and_check_undo(
            &mut p,
            op,
            v(&[
                &[("あ", false), ("い", true)],
                &[("お", true), ("か", false)],
            ]),
        );
    }

    #[test]
    fn text_edit_format_every_property_and_end_props() {
        let p = pres(vec![para(vec![run("ab", false)]), para(vec![])]);
        let red = Color::rgb(255, 0, 0);
        for f in [
            Format::Font("游ゴシック".into()),
            Format::Size(3200),
            Format::Color(red),
            Format::Bold(true),
            Format::Italic(true),
            Format::Underline(true),
        ] {
            let mut q = p.clone();
            let op = format_op(&q, &target(), at(0, 0), at(1, 0), &f).unwrap();
            History::new().apply(&mut q, op).unwrap();
            let b = text_body(&q, &target()).unwrap();
            let mut expect = RunProps::default();
            f.apply(&mut expect);
            assert_eq!(b.paragraphs[0].runs[0].props, expect, "{f:?}");
            // 範囲が終わりに届いた段落と、カーソルだけの空の段落は末尾の書式も変わる。
            assert_eq!(b.paragraphs[0].end_props, expect, "{f:?}");
            assert_eq!(b.paragraphs[1].end_props, expect, "{f:?}");
        }
        assert_eq!(
            Format::Font("游ゴシック".into()),
            Format::Font("游ゴシック".into())
        );
        // 終わりに届かない段落の末尾の書式は変えない。
        let mut q = p.clone();
        let op = format_op(&q, &target(), at(0, 0), at(0, 1), &Format::Bold(true)).unwrap();
        History::new().apply(&mut q, op).unwrap();
        let b = text_body(&q, &target()).unwrap();
        assert!(!b.paragraphs[0].end_props.bold);
        assert_eq!(texts(&q), v(&[&[("a", true), ("b", false)], &[]]));
    }

    #[test]
    fn text_edit_format_rejects_bad_offsets() {
        let p = pres(vec![para(vec![run("あい", false)])]);
        let t = target();
        let bold = Format::Bold(true);
        assert_eq!(
            format_op(&p, &t, at(0, 1), at(0, 3), &bold),
            Err(EditError::BadOffset)
        );
        assert_eq!(
            format_op(&p, &t, at(0, 0), at(0, 7), &bold),
            Err(EditError::BadOffset)
        );
        // ちょうど末尾は通る。
        assert!(format_op(&p, &t, at(0, 0), at(0, 6), &bold).is_ok());
        assert_eq!(
            format_op(&p, &t, at(0, 0), at(1, 0), &bold),
            Err(EditError::WrongTarget)
        );
        let other = TextTarget {
            shape: ShapeAddr::top(0, 5),
            cell: None,
        };
        assert_eq!(
            format_op(&p, &other, at(0, 0), at(0, 0), &bold),
            Err(EditError::WrongTarget)
        );
    }

    #[test]
    fn text_edit_bullet_on_and_off() {
        let mut p = pres(vec![
            para(vec![run("a", false)]),
            para(vec![run("b", false)]),
        ]);
        let dot = Some(Bullet::Char("•".into()));
        let op = bullet_op(&p, &target(), 0..2, dot.clone()).unwrap();
        let mut h = History::new();
        h.apply(&mut p, op).unwrap();
        for q in &text_body(&p, &target()).unwrap().paragraphs {
            assert_eq!(q.bullet, dot);
            assert_eq!((q.margin_left, q.indent), (Emu(285_750), Emu(-285_750)));
        }
        let op = bullet_op(&p, &target(), 1..2, None).unwrap();
        h.apply(&mut p, op).unwrap();
        let b = text_body(&p, &target()).unwrap();
        assert_eq!(b.paragraphs[0].bullet, dot);
        assert_eq!(b.paragraphs[1].bullet, None);
        assert_eq!(
            (b.paragraphs[1].margin_left, b.paragraphs[1].indent),
            (Emu(0), Emu(0))
        );
        h.undo(&mut p).unwrap();
        h.undo(&mut p).unwrap();
        assert_eq!(
            p,
            pres(vec![
                para(vec![run("a", false)]),
                para(vec![run("b", false)])
            ])
        );
        // 自分で決めた字下げは付け外しで変えない。
        let mut q = para(vec![run("c", false)]);
        q.margin_left = Emu(100);
        let mut p = pres(vec![q]);
        let op = bullet_op(&p, &target(), 0..1, dot.clone()).unwrap();
        h.apply(&mut p, op).unwrap();
        let op = bullet_op(&p, &target(), 0..1, None).unwrap();
        h.apply(&mut p, op).unwrap();
        let b = text_body(&p, &target()).unwrap();
        assert_eq!(
            (b.paragraphs[0].margin_left, b.paragraphs[0].indent),
            (Emu(100), Emu(0))
        );
        assert_eq!(
            bullet_op(&p, &target(), 0..2, None),
            Err(EditError::WrongTarget)
        );
    }

    #[test]
    fn text_edit_split_paragraph() {
        let mut p = pres(vec![para(vec![run("あい", false), run("うえ", true)])]);
        let (op, pos) = split_paragraph_op(&p, &target(), at(0, 9)).unwrap();
        assert_eq!(pos, at(1, 0));
        apply_and_check_undo(
            &mut p,
            op,
            v(&[&[("あい", false), ("う", true)], &[("え", true)]]),
        );
        // 末尾で分けると空の段落ができ、直前の書式（太字）で打ち始める。
        let mut p = pres(vec![para(vec![run("あ", false), run("い", true)])]);
        let (op, _) = split_paragraph_op(&p, &target(), at(0, 6)).unwrap();
        History::new().apply(&mut p, op).unwrap();
        let b = text_body(&p, &target()).unwrap();
        assert!(b.paragraphs[1].runs.is_empty());
        assert!(b.paragraphs[1].end_props.bold);
        // 先頭で分けると前が空の段落になり、先頭の文字の書式を持つ。
        let mut p = pres(vec![para(vec![run("あ", true)])]);
        let (op, _) = split_paragraph_op(&p, &target(), at(0, 0)).unwrap();
        History::new().apply(&mut p, op).unwrap();
        let b = text_body(&p, &target()).unwrap();
        assert!(b.paragraphs[0].runs.is_empty() && b.paragraphs[0].end_props.bold);
        assert_eq!(texts(&p), v(&[&[], &[("あ", true)]]));
        assert_eq!(
            split_paragraph_op(&p, &target(), at(1, 1)).map(|_| ()),
            Err(EditError::BadOffset)
        );
        assert_eq!(
            split_paragraph_op(&p, &target(), at(1, 4)).map(|_| ()),
            Err(EditError::BadOffset)
        );
        assert_eq!(
            split_paragraph_op(&p, &target(), at(2, 0)).map(|_| ()),
            Err(EditError::WrongTarget)
        );
    }

    #[test]
    fn text_edit_merge_paragraph() {
        let mut first = para(vec![run("あ", false)]);
        first.align = crate::model::Align::Center;
        let mut p = pres(vec![first, para(vec![run("い", false), run("う", true)])]);
        let (op, pos) = merge_paragraph_op(&p, &target(), 1).unwrap();
        assert_eq!(pos, at(0, 3));
        apply_and_check_undo(&mut p, op, v(&[&[("あい", false), ("う", true)]]));
        let b = text_body(&p, &target()).unwrap();
        assert_eq!(b.paragraphs[0].align, crate::model::Align::Center);
        assert_eq!(
            merge_paragraph_op(&p, &target(), 0).map(|_| ()),
            Err(EditError::WrongTarget)
        );
        assert_eq!(
            merge_paragraph_op(&p, &target(), 1).map(|_| ()),
            Err(EditError::WrongTarget)
        );
        // 空の段落どうしは後ろの末尾の書式を引き継ぐ。
        let mut e2 = para(vec![]);
        e2.end_props.bold = true;
        let mut p = pres(vec![para(vec![]), e2]);
        let (op, pos) = merge_paragraph_op(&p, &target(), 1).unwrap();
        assert_eq!(pos, at(0, 0));
        History::new().apply(&mut p, op).unwrap();
        let b = text_body(&p, &target()).unwrap();
        assert_eq!(b.paragraphs.len(), 1);
        assert!(b.paragraphs[0].end_props.bold);
    }

    #[test]
    fn text_edit_delete_range() {
        let mut p = pres(vec![
            para(vec![run("あい", false)]),
            para(vec![run("うえ", true)]),
            para(vec![run("おか", false)]),
        ]);
        let (op, pos) = delete_range_op(&p, &target(), at(2, 3), at(0, 3)).unwrap();
        assert_eq!(pos, at(0, 3));
        apply_and_check_undo(&mut p, op, v(&[&[("あか", false)]]));
        // 1つの段落の中は DeleteText。
        let p = pres(vec![para(vec![run("あい", false)])]);
        let (op, pos) = delete_range_op(&p, &target(), at(0, 3), at(0, 0)).unwrap();
        assert_eq!(pos, at(0, 0));
        assert!(matches!(op, Op::DeleteText { range, .. } if range == (0..3)));
        // 隣の段落の頭まで（改行だけ）消すとつながる。
        let mut p = pres(vec![
            para(vec![run("あ", false)]),
            para(vec![run("い", false)]),
        ]);
        let (op, _) = delete_range_op(&p, &target(), at(0, 3), at(1, 0)).unwrap();
        History::new().apply(&mut p, op).unwrap();
        assert_eq!(texts(&p), v(&[&[("あい", false)]]));
        assert_eq!(
            delete_range_op(&p, &target(), at(0, 1), at(1, 0)).map(|_| ()),
            Err(EditError::WrongTarget)
        );
        let p = pres(vec![
            para(vec![run("あ", false)]),
            para(vec![run("い", false)]),
        ]);
        assert_eq!(
            delete_range_op(&p, &target(), at(0, 1), at(1, 0)).map(|_| ()),
            Err(EditError::BadOffset)
        );
    }

    #[test]
    fn text_edit_typing_group_rules() {
        let t = target();
        let other = TextTarget {
            shape: ShapeAddr::top(0, 1),
            cell: None,
        };
        let mut g = TypingGroup::default();
        use TypingKind::*;
        assert!(!g.continues(&t, Insert, at(0, 0), at(0, 3), 0));
        assert!(g.continues(&t, Insert, at(0, 3), at(0, 6), 1000)); // ちょうど上限
        assert!(!g.continues(&t, Insert, at(0, 6), at(0, 9), 2001)); // 1つ超え
        assert!(!g.continues(&t, Insert, at(0, 0), at(0, 3), 2002)); // 位置が飛んだ
        assert!(!g.continues(&t, Delete, at(0, 3), at(0, 0), 2003)); // 種類が変わった
        assert!(g.continues(&t, Delete, at(0, 0), at(0, 0), 2004)); // 前へ消す（Delete キー）
        assert!(!g.continues(&other, Delete, at(0, 0), at(0, 0), 2005)); // 別の枠
        assert!(!g.continues(&other, Delete, at(0, 0), at(0, 0), 1)); // 時刻が戻った
        g.reset();
        assert!(!g.continues(&other, Delete, at(0, 0), at(0, 0), 2));
    }

    #[test]
    fn text_edit_apply_merged_is_one_undo() {
        let mut p = pres(vec![para(vec![])]);
        let before = p.clone();
        let mut h = History::new();
        let mut g = TypingGroup::default();
        for (i, ch) in ["あ", "い", "う"].iter().enumerate() {
            let op = Op::InsertText {
                target: target(),
                paragraph: 0,
                offset: i * 3,
                text: (*ch).into(),
            };
            let merge = g.continues(
                &target(),
                TypingKind::Insert,
                at(0, i * 3),
                at(0, i * 3 + 3),
                i as u64 * 100,
            );
            if merge {
                h.apply_merged(&mut p, vec![op]).unwrap();
            } else {
                h.apply(&mut p, op).unwrap();
            }
        }
        assert_eq!(texts(&p), v(&[&[("あいう", false)]]));
        let typed = p.clone();
        assert!(h.undo(&mut p).unwrap());
        assert_eq!(p, before);
        assert!(!h.can_undo());
        assert!(h.redo(&mut p).unwrap());
        assert_eq!(p, typed);
        // 元に戻した直後のまとめは新しい1回分になる（戻した分に混ぜない）。
        h.undo(&mut p).unwrap();
        let op = Op::InsertText {
            target: target(),
            paragraph: 0,
            offset: 0,
            text: "え".into(),
        };
        h.apply_merged(&mut p, vec![op]).unwrap();
        assert!(!h.can_redo());
        assert!(h.undo(&mut p).unwrap());
        assert_eq!(p, before);
        // 失敗した操作は資料も履歴も変えない。
        let bad = Op::InsertText {
            target: target(),
            paragraph: 9,
            offset: 0,
            text: "x".into(),
        };
        h.apply(
            &mut p,
            Op::InsertText {
                target: target(),
                paragraph: 0,
                offset: 0,
                text: "a".into(),
            },
        )
        .unwrap();
        assert!(h.apply_merged(&mut p, vec![bad]).is_err());
        assert!(h.undo(&mut p).unwrap());
        assert_eq!(p, before);
    }

    #[test]
    fn text_edit_small_boundaries() {
        // 字下げの片方だけが既定の値なら、箇条書きを外しても字下げは変えない。
        let mut q = para(vec![run("a", false)]);
        q.margin_left = BULLET_INDENT;
        q.bullet = Some(Bullet::Char("•".into()));
        let mut p = pres(vec![q]);
        let op = bullet_op(&p, &target(), 0..1, None).unwrap();
        History::new().apply(&mut p, op).unwrap();
        let b = text_body(&p, &target()).unwrap();
        assert_eq!(
            (b.paragraphs[0].margin_left, b.paragraphs[0].indent),
            (BULLET_INDENT, Emu(0))
        );
        // 空の段落に文字のある段落をつなぐときは、前の段落の末尾の書式のまま。
        let mut second = para(vec![run("い", true)]);
        second.end_props.bold = true;
        let mut p = pres(vec![para(vec![]), second]);
        let (op, _) = merge_paragraph_op(&p, &target(), 1).unwrap();
        History::new().apply(&mut p, op).unwrap();
        let b = text_body(&p, &target()).unwrap();
        assert!(!b.paragraphs[0].end_props.bold);
        // 履歴が空のときのまとめは新しい1回分になる。
        let mut p = pres(vec![para(vec![])]);
        let before = p.clone();
        let mut h = History::new();
        let op = Op::InsertText {
            target: target(),
            paragraph: 0,
            offset: 0,
            text: "あ".into(),
        };
        h.apply_merged(&mut p, vec![op]).unwrap();
        assert!(h.can_undo());
        assert!(h.undo(&mut p).unwrap());
        assert_eq!(p, before);
    }

    #[test]
    fn text_edit_merged_typing_keeps_one_copy_per_paragraph() {
        let mut p = pres(vec![para(vec![]), para(vec![])]);
        let before = p.clone();
        let mut h = History::new();
        let ins = |paragraph, offset| Op::InsertText {
            target: target(),
            paragraph,
            offset,
            text: "a".into(),
        };
        let grow = Op::SetTransform {
            shape: target().shape,
            transform: Transform::default(),
        };
        h.apply(&mut p, ins(0, 0)).unwrap();
        for op in [grow, ins(0, 1), ins(1, 0), ins(0, 2), ins(1, 1)] {
            h.apply_merged(&mut p, vec![op]).unwrap();
        }
        // 段落0・移動・段落1 の3つだけ。
        assert_eq!(h.undo.back().map(Vec::len), Some(3));
        // 段落の番号が変わりうる操作をはさんだら、次の逆操作は残す。
        let split = split_paragraph_op(&p, &target(), at(0, 1)).unwrap().0;
        h.apply_merged(&mut p, vec![split]).unwrap();
        h.apply_merged(&mut p, vec![ins(0, 0)]).unwrap();
        assert_eq!(h.undo.back().map(Vec::len), Some(5));
        let after = p.clone();
        assert!(h.undo(&mut p).unwrap());
        assert_eq!(p, before);
        assert!(h.redo(&mut p).unwrap());
        assert_eq!(p, after);
        assert!(h.undo(&mut p).unwrap());
        assert_eq!(p, before);
    }
}

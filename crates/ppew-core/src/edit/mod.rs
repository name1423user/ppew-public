//! 編集操作と元に戻す（M3-T01、AC-021）。
//!
//! - 編集はすべて [`Op`] として資料モデルに適用する。[`apply`] は逆操作を返すので、
//!   元に戻すは逆操作を適用するだけ（逆操作の逆操作がやり直しになる）。
//! - [`History`] が履歴（200回）を持ち、適用のたびに変えた場所を [`Change`] として記録する。
//!   保存（M4-T01）は `ppew_ooxml::save_presentation` が開いた時の資料モデルと今の資料モデルを比べて行う（D-015）。`take_changes` は再描画など向け。
//! - 図形は [`ShapeAddr`]（スライドの番号＋グループの中の番号の列）で指す。番号は適用の時点のもの。

use std::collections::VecDeque;
use std::fmt;
use std::ops::Range;

use crate::model::{
    AnimationStep, Comment, CommentReply, Emu, Fill, Paragraph, Presentation, Run, Shape,
    ShapeKind, Slide, SourceRef, Table, TextBody, Transform, Transition,
};

fn collect_shape_ids(shapes: &[Shape], out: &mut std::collections::HashSet<u32>) {
    for sh in shapes {
        out.insert(sh.id);
        if let ShapeKind::Group { children, .. } = &sh.kind {
            collect_shape_ids(children, out);
        }
    }
}

mod slide_size;
mod table_edit;
mod text_edit;
pub use slide_size::*;
pub use table_edit::*;
pub use text_edit::*;

/// 元に戻せる回数（AC-021）。
pub const UNDO_LIMIT: usize = 200;

/// 図形の場所。`path[0]` がスライドの `shapes` の番号、続きはグループの `children` の番号。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapeAddr {
    pub slide: usize,
    pub path: Vec<usize>,
}

impl ShapeAddr {
    /// スライド直下の図形。
    pub fn top(slide: usize, index: usize) -> Self {
        Self {
            slide,
            path: vec![index],
        }
    }
}

/// 文字の場所。図形の文字か、表のセル（行・列）の文字。
/// `shape.path` が空ならスライドのノート（[`TextTarget::notes`]。`cell` は `None`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextTarget {
    pub shape: ShapeAddr,
    pub cell: Option<(usize, usize)>,
}

impl TextTarget {
    /// `slide` のノート。文字の操作（`InsertText` など）はノートが `Some` のときだけ使える
    /// （`None` なら先に [`Op::SetNotes`] で作る）。変えた場所は [`Change::Notes`]。
    pub fn notes(slide: usize) -> Self {
        Self {
            shape: ShapeAddr {
                slide,
                path: Vec::new(),
            },
            cell: None,
        }
    }

    /// ノートを指すか。
    pub fn is_notes(&self) -> bool {
        self.shape.path.is_empty()
    }
}

/// 編集操作。適用すると逆操作が返る。
///
/// 文字の位置は段落の中のバイト位置（全ランをつないだ文字列で数える。文字の境目であること）。
/// 細かい操作が無い編集（書式・段落の分割と結合・表の行と列）は、後続のタスク（M3-T03・T06）で
/// 種類を足すまで `Replace*` で丸ごと置き換える（逆操作は元の値の置き換え）。
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// 移動・大きさ・回転（M3-T02）。
    SetTransform {
        shape: ShapeAddr,
        transform: Transform,
    },
    /// 図形を丸ごと置き換える（塗り・線など、専用の操作が無い変更）。
    ReplaceShape {
        shape: ShapeAddr,
        new: Box<Shape>,
    },
    /// 図形を足す。`shape.path` の最後の番号の位置に入る。
    InsertShape {
        at: ShapeAddr,
        new: Box<Shape>,
    },
    DeleteShape {
        shape: ShapeAddr,
    },
    /// 重ね順。同じ並びの中で `to` 番目へ移す（後ろほど手前に描く）。
    MoveShape {
        shape: ShapeAddr,
        to: usize,
    },
    /// 文字を入れる。書式は位置の直前のランを引き継ぐ（M3-T03）。
    InsertText {
        target: TextTarget,
        paragraph: usize,
        offset: usize,
        text: String,
    },
    /// 1つの段落の中の範囲を消す。
    DeleteText {
        target: TextTarget,
        paragraph: usize,
        range: Range<usize>,
    },
    /// 段落を丸ごと置き換える（文字の操作の逆操作）。
    ReplaceParagraph {
        target: TextTarget,
        paragraph: usize,
        new: Box<Paragraph>,
    },
    /// 文字全体を置き換える（書式・段落の分割と結合。M3-T03 で細かい種類を足す）。
    ReplaceTextBody {
        target: TextTarget,
        new: Box<TextBody>,
    },
    /// 表を丸ごと置き換える（行と列の追加・削除。M3-T06 で細かい種類を足す）。
    ReplaceTable {
        shape: ShapeAddr,
        new: Box<Table>,
    },
    /// グラフの値を1つ変える（M3-T07）。保存で `c:numCache` と中の Excel の両方を書き換える。
    SetChartValue {
        shape: ShapeAddr,
        series: usize,
        index: usize,
        value: Option<f64>,
    },
    /// グラフの凡例の有無と目盛線の有無（逆操作は元の2つ）。
    SetChartOptions {
        shape: ShapeAddr,
        show_legend: bool,
        hide_gridlines: bool,
    },
    /// 散布図の x の値を1つ変える（M3-T07）。保存は `SetChartValue` と同じく部品の比べ直しで書き換える。
    SetChartXValue {
        shape: ShapeAddr,
        series: usize,
        index: usize,
        value: Option<f64>,
    },
    /// スライドを足す（M3-T08）。
    InsertSlide {
        index: usize,
        slide: Box<Slide>,
    },
    DeleteSlide {
        index: usize,
    },
    /// スライドを `from` から取り出して `to` に入れる。
    MoveSlide {
        from: usize,
        to: usize,
    },
    /// 資料のスライドの大きさ。中身は [`resize_slides`] で新しい大きさに合わせる（D-164）。
    SetSlideSize {
        size: (Emu, Emu),
    },
    /// 資料を丸ごと置き換える（`SetSlideSize` の逆操作。丸めで元の位置がずれないように）。
    ReplacePresentation {
        new: Box<Presentation>,
    },
    /// スライドの背景（`None` は背景なし＝白）。
    SetSlideBackground {
        index: usize,
        fill: Option<Fill>,
    },
    /// スライドのレイアウト（`Presentation::layouts` の番号）を変える。PowerPoint と同じく、飾りを新しい
    /// レイアウトのものに入れ替え、プレースホルダの中身は種類の合う新しい枠へ移す（合わないものは残す。
    /// 新しいレイアウトの余った枠は空で足す）。背景はレイアウトのままなら新しいレイアウトのものにする。
    SetSlideLayout {
        index: usize,
        layout: usize,
    },
    /// スライドを丸ごと置き換える（`SetSlideLayout` の逆操作）。`source` も置き換える。
    ReplaceSlide {
        index: usize,
        slide: Box<Slide>,
    },
    /// スライドに入るときの画面切り替え（`None` は切り替えなし。M6、AC-037）。
    SetTransition {
        slide: usize,
        transition: Option<Transition>,
    },
    /// スライドのアニメーションの手順を丸ごと置き換える（逆操作は元の手順。M9、AC-035・036）。
    SetAnimation {
        slide: usize,
        steps: Vec<AnimationStep>,
    },
    /// スライドのノートを丸ごと置き換える（`None` はノートなし。M7、AC-040）。
    SetNotes {
        slide: usize,
        notes: Option<TextBody>,
    },
    /// コメントを `index` の位置に足す（M8、AC-041）。従来の形式の印（`legacy`）つきは断る。
    InsertComment {
        slide: usize,
        index: usize,
        comment: Box<Comment>,
    },
    /// コメントを返信ごと消す。従来の形式のコメントは断る。
    DeleteComment {
        slide: usize,
        index: usize,
    },
    /// コメントの解決の有無。従来の形式のコメントは断る。
    SetCommentResolved {
        slide: usize,
        index: usize,
        resolved: bool,
    },
    /// コメント `comment` の返信の `index` の位置に返信を足す。
    InsertCommentReply {
        slide: usize,
        comment: usize,
        index: usize,
        reply: Box<CommentReply>,
    },
    /// コメント `comment` の返信 `index` を消す。
    DeleteCommentReply {
        slide: usize,
        comment: usize,
        index: usize,
    },
}

/// 変えた場所。保存はこれを見て、その部品・要素だけを書き換える。
/// 新しく足した図形・スライドは `SourceRef` が空（部品ごと新しく書く）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// 図形の中身（位置・文字・書式・表）。`slide_part` はスライドの部品名。
    Shape {
        slide_part: String,
        shape: SourceRef,
    },
    /// スライドの図形の並び（追加・削除）。
    ShapeList { slide_part: String },
    /// グラフの値（グラフの部品名）。
    Chart { part: String },
    /// スライドの並び・枚数（`presentation.xml`）。
    SlideList,
    /// スライドの大きさ（全部のスライド・レイアウト・マスターと `presentation.xml`）。
    SlideSize,
    /// スライド自体の設定（背景・レイアウトとの関係・画面切り替え）。
    Slide { slide_part: String },
    /// スライドのノート（`slide_part` はスライドの部品名。新しいスライドでは空）。
    Notes { slide_part: String },
    /// スライドのコメント（`slide_part` はスライドの部品名。新しいスライドでは空）。
    Comments { slide_part: String },
}

/// 操作を適用できない。UI のバグで起きる（番号の食い違いなど）。資料は変わらない。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditError {
    NoSlide(usize),
    NoShape(ShapeAddr),
    /// マスター由来・SmartArt の中など、編集できない図形。
    Locked(ShapeAddr),
    /// 文字・表・グラフを持たない図形、または無いセル・段落・系列。
    WrongTarget,
    /// 位置が範囲外か文字の境目でない。
    BadOffset,
    /// 従来の形式で読んだコメント（表示のみ。D-024）。
    CommentLocked,
    /// スライドの大きさが OOXML の範囲の外。
    BadSlideSize,
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let why = match self {
            Self::NoSlide(_) => "スライドが見つかりません",
            Self::NoShape(_) => "図形が見つかりません",
            Self::Locked(_) => "この図形は編集できません",
            Self::WrongTarget => "対象が見つかりません",
            Self::BadOffset => "文字の位置が正しくありません",
            Self::CommentLocked => "古い形式のコメントは編集できません",
            Self::BadSlideSize => "スライドの幅と高さは 2.54〜142.24 cm にしてください",
        };
        write!(f, "編集できません（理由: {why}）")
    }
}

impl std::error::Error for EditError {}

/// 操作を1つ適用し、逆操作を返す。変えた場所を `changes` に足す。失敗したら資料は変わらない。
pub fn apply(pres: &mut Presentation, op: Op, changes: &mut Vec<Change>) -> Result<Op, EditError> {
    match op {
        Op::SetTransform { shape, transform } => {
            let (part, s) = shape_mut(pres, &shape)?;
            let old = std::mem::replace(&mut s.transform, transform);
            changes.push(shape_change(part, s));
            Ok(Op::SetTransform {
                shape,
                transform: old,
            })
        }
        Op::ReplaceShape { shape, new } => {
            let (part, s) = shape_mut(pres, &shape)?;
            let old = std::mem::replace(s, *new);
            changes.push(shape_change(part, s));
            Ok(Op::ReplaceShape {
                shape,
                new: Box::new(old),
            })
        }
        Op::InsertShape { at, new } => {
            let (part, list, i) = parent_list(pres, &at)?;
            if i > list.len() {
                return Err(EditError::NoShape(at));
            }
            list.insert(i, *new);
            changes.push(Change::ShapeList { slide_part: part });
            Ok(Op::DeleteShape { shape: at })
        }
        Op::DeleteShape { shape } => {
            shape_mut(pres, &shape)?; // 編集できる図形か確かめる
            let (part, list, i) = parent_list(pres, &shape)?;
            if i >= list.len() {
                return Err(EditError::NoShape(shape));
            }
            let old = list.remove(i);
            changes.push(Change::ShapeList { slide_part: part });
            Ok(Op::InsertShape {
                at: shape,
                new: Box::new(old),
            })
        }
        Op::MoveShape { shape, to } => {
            shape_mut(pres, &shape)?; // 編集できる図形か確かめる
            let (part, list, i) = parent_list(pres, &shape)?;
            if to >= list.len() {
                return Err(EditError::NoShape(shape));
            }
            let s = list.remove(i);
            list.insert(to, s);
            changes.push(Change::ShapeList { slide_part: part });
            let mut shape = shape;
            if let Some(last) = shape.path.last_mut() {
                *last = to;
            }
            Ok(Op::MoveShape { shape, to: i })
        }
        Op::InsertText {
            target,
            paragraph,
            offset,
            text,
        } => {
            let (change, body) = target_body_mut(pres, &target)?;
            let p = body
                .paragraphs
                .get_mut(paragraph)
                .ok_or(EditError::WrongTarget)?;
            let old = p.clone();
            insert_text(p, offset, &text)?;
            changes.push(change);
            Ok(Op::ReplaceParagraph {
                target,
                paragraph,
                new: Box::new(old),
            })
        }
        Op::DeleteText {
            target,
            paragraph,
            range,
        } => {
            let (change, body) = target_body_mut(pres, &target)?;
            let p = body
                .paragraphs
                .get_mut(paragraph)
                .ok_or(EditError::WrongTarget)?;
            let old = p.clone();
            delete_text(p, range)?;
            changes.push(change);
            Ok(Op::ReplaceParagraph {
                target,
                paragraph,
                new: Box::new(old),
            })
        }
        Op::ReplaceParagraph {
            target,
            paragraph,
            new,
        } => {
            let (change, body) = target_body_mut(pres, &target)?;
            let p = body
                .paragraphs
                .get_mut(paragraph)
                .ok_or(EditError::WrongTarget)?;
            let old = std::mem::replace(p, *new);
            changes.push(change);
            Ok(Op::ReplaceParagraph {
                target,
                paragraph,
                new: Box::new(old),
            })
        }
        Op::ReplaceTextBody { target, new } => {
            let (change, body) = target_body_mut(pres, &target)?;
            let old = std::mem::replace(body, *new);
            changes.push(change);
            Ok(Op::ReplaceTextBody {
                target,
                new: Box::new(old),
            })
        }
        Op::ReplaceTable { shape, new } => {
            let (part, s) = shape_mut(pres, &shape)?;
            let ShapeKind::Table(t) = &mut s.kind else {
                return Err(EditError::WrongTarget);
            };
            let old = std::mem::replace(t, *new);
            changes.push(shape_change(part, s));
            Ok(Op::ReplaceTable {
                shape,
                new: Box::new(old),
            })
        }
        Op::SetChartOptions {
            shape,
            show_legend,
            hide_gridlines,
        } => {
            let (_, s) = shape_mut(pres, &shape)?;
            let ShapeKind::Chart(c) = &mut s.kind else {
                return Err(EditError::WrongTarget);
            };
            let chart = c.chart.as_mut().ok_or(EditError::WrongTarget)?;
            let inverse = Op::SetChartOptions {
                shape,
                show_legend: std::mem::replace(&mut chart.show_legend, show_legend),
                hide_gridlines: std::mem::replace(&mut chart.hide_gridlines, hide_gridlines),
            };
            changes.push(Change::Chart {
                part: c.part.clone(),
            });
            Ok(inverse)
        }
        Op::SetChartValue {
            shape,
            series,
            index,
            value,
        } => {
            let old = set_chart_slot(pres, &shape, series, index, value, false, changes)?;
            Ok(Op::SetChartValue {
                shape,
                series,
                index,
                value: old,
            })
        }
        Op::SetChartXValue {
            shape,
            series,
            index,
            value,
        } => {
            let old = set_chart_slot(pres, &shape, series, index, value, true, changes)?;
            Ok(Op::SetChartXValue {
                shape,
                series,
                index,
                value: old,
            })
        }
        Op::InsertSlide { index, slide } => {
            if index > pres.slides.len() {
                return Err(EditError::NoSlide(index));
            }
            pres.slides.insert(index, *slide);
            changes.push(Change::SlideList);
            Ok(Op::DeleteSlide { index })
        }
        Op::DeleteSlide { index } => {
            if index >= pres.slides.len() {
                return Err(EditError::NoSlide(index));
            }
            let old = pres.slides.remove(index);
            changes.push(Change::SlideList);
            Ok(Op::InsertSlide {
                index,
                slide: Box::new(old),
            })
        }
        Op::MoveSlide { from, to } => {
            let n = pres.slides.len();
            if from >= n || to >= n {
                return Err(EditError::NoSlide(from.max(to)));
            }
            let s = pres.slides.remove(from);
            pres.slides.insert(to, s);
            changes.push(Change::SlideList);
            Ok(Op::MoveSlide { from: to, to: from })
        }
        Op::SetSlideSize { size } => {
            if !slide_size::valid(size) {
                return Err(EditError::BadSlideSize);
            }
            let old = Box::new(pres.clone());
            resize_slides(pres, size);
            changes.push(Change::SlideSize);
            Ok(Op::ReplacePresentation { new: old })
        }
        Op::ReplacePresentation { mut new } => {
            std::mem::swap(pres, &mut new);
            changes.push(Change::SlideSize);
            Ok(Op::ReplacePresentation { new })
        }
        Op::SetSlideBackground { index, fill } => {
            let slide = pres
                .slides
                .get_mut(index)
                .ok_or(EditError::NoSlide(index))?;
            let old = std::mem::replace(&mut slide.background, fill);
            changes.push(Change::Slide {
                slide_part: slide.source.part.clone(),
            });
            Ok(Op::SetSlideBackground { index, fill: old })
        }
        Op::SetSlideLayout { index, layout } => {
            let new = relayout(pres, index, layout)?;
            replace_slide(pres, index, new, changes)
        }
        Op::ReplaceSlide { index, slide } => replace_slide(pres, index, *slide, changes),
        Op::SetTransition { slide, transition } => {
            let s = pres
                .slides
                .get_mut(slide)
                .ok_or(EditError::NoSlide(slide))?;
            let old = std::mem::replace(&mut s.transition, transition);
            changes.push(Change::Slide {
                slide_part: s.source.part.clone(),
            });
            Ok(Op::SetTransition {
                slide,
                transition: old,
            })
        }
        Op::SetAnimation { slide, steps } => {
            let s = pres
                .slides
                .get_mut(slide)
                .ok_or(EditError::NoSlide(slide))?;
            // 無い図形を指すと PowerPoint が修復を求めるので、スライドの図形（グループの中も）だけを許す
            let mut ids = std::collections::HashSet::new();
            collect_shape_ids(&s.shapes, &mut ids);
            let known = |id: &u32| ids.contains(id);
            let ok = steps.iter().all(|st| {
                st.trigger_shape.iter().all(known) && st.effects.iter().all(|e| known(&e.shape_id))
            });
            if !ok {
                return Err(EditError::WrongTarget);
            }
            let old = std::mem::replace(&mut s.animation, steps);
            changes.push(Change::Slide {
                slide_part: s.source.part.clone(),
            });
            Ok(Op::SetAnimation { slide, steps: old })
        }
        Op::SetNotes { slide, notes } => {
            let s = pres
                .slides
                .get_mut(slide)
                .ok_or(EditError::NoSlide(slide))?;
            let old = std::mem::replace(&mut s.notes, notes);
            changes.push(Change::Notes {
                slide_part: s.source.part.clone(),
            });
            Ok(Op::SetNotes { slide, notes: old })
        }
        Op::InsertComment {
            slide,
            index,
            comment,
        } => {
            if comment.legacy {
                return Err(EditError::CommentLocked);
            }
            let (change, list) = comments_mut(pres, slide)?;
            if index > list.len() {
                return Err(EditError::WrongTarget);
            }
            list.insert(index, *comment);
            changes.push(change);
            Ok(Op::DeleteComment { slide, index })
        }
        Op::DeleteComment { slide, index } => {
            let (change, list) = comments_mut(pres, slide)?;
            editable_comment(list, index)?;
            let old = list.remove(index);
            changes.push(change);
            Ok(Op::InsertComment {
                slide,
                index,
                comment: Box::new(old),
            })
        }
        Op::SetCommentResolved {
            slide,
            index,
            resolved,
        } => {
            let (change, list) = comments_mut(pres, slide)?;
            let c = editable_comment(list, index)?;
            let old = std::mem::replace(&mut c.resolved, resolved);
            changes.push(change);
            Ok(Op::SetCommentResolved {
                slide,
                index,
                resolved: old,
            })
        }
        Op::InsertCommentReply {
            slide,
            comment,
            index,
            reply,
        } => {
            let (change, list) = comments_mut(pres, slide)?;
            let replies = &mut editable_comment(list, comment)?.replies;
            if index > replies.len() {
                return Err(EditError::WrongTarget);
            }
            replies.insert(index, *reply);
            changes.push(change);
            Ok(Op::DeleteCommentReply {
                slide,
                comment,
                index,
            })
        }
        Op::DeleteCommentReply {
            slide,
            comment,
            index,
        } => {
            let (change, list) = comments_mut(pres, slide)?;
            let replies = &mut editable_comment(list, comment)?.replies;
            if index >= replies.len() {
                return Err(EditError::WrongTarget);
            }
            let old = replies.remove(index);
            changes.push(change);
            Ok(Op::InsertCommentReply {
                slide,
                comment,
                index,
                reply: Box::new(old),
            })
        }
    }
}

/// スライドのコメントの列と、変えたときの [`Change`]。
fn comments_mut(
    pres: &mut Presentation,
    slide: usize,
) -> Result<(Change, &mut Vec<Comment>), EditError> {
    let s = pres
        .slides
        .get_mut(slide)
        .ok_or(EditError::NoSlide(slide))?;
    let change = Change::Comments {
        slide_part: s.source.part.clone(),
    };
    Ok((change, &mut s.comments))
}

/// 編集できるコメント（範囲内で、従来の形式でない）。
fn editable_comment(list: &mut [Comment], index: usize) -> Result<&mut Comment, EditError> {
    let c = list.get_mut(index).ok_or(EditError::WrongTarget)?;
    if c.legacy {
        return Err(EditError::CommentLocked);
    }
    Ok(c)
}

fn replace_slide(
    pres: &mut Presentation,
    index: usize,
    new: Slide,
    changes: &mut Vec<Change>,
) -> Result<Op, EditError> {
    let slide = pres
        .slides
        .get_mut(index)
        .ok_or(EditError::NoSlide(index))?;
    let old = std::mem::replace(slide, new);
    let part = slide.source.part.clone();
    changes.push(Change::Slide {
        slide_part: part.clone(),
    });
    changes.push(Change::ShapeList { slide_part: part });
    Ok(Op::ReplaceSlide {
        index,
        slide: Box::new(old),
    })
}

/// プレースホルダの種類を、移し先を探すための仲間にまとめる（PowerPoint と同じく
/// 中央タイトルとタイトル、サブタイトル・コンテンツと本文は互いに移る）。
fn placeholder_group(kind: &str) -> &str {
    match kind {
        "ctrTitle" => "title",
        "subTitle" | "obj" => "body",
        k => k,
    }
}

/// `index` のスライドのレイアウトを `layout` に変えたスライドを作る（[`Op::SetSlideLayout`]）。
/// スライドの図形のプレースホルダの種類は `Shape::placeholder`（読み込んだスライド）、無ければ
/// `source` が元のレイアウトの枠を指すか（レイアウトから作ったスライド）で見分ける。
/// 移し先は同じ仲間の空いた枠のうち `idx` が一致するもの、無ければ先頭のもの。
fn relayout(pres: &Presentation, index: usize, layout: usize) -> Result<Slide, EditError> {
    let slide = pres.slides.get(index).ok_or(EditError::NoSlide(index))?;
    let info = pres.layouts.get(layout).ok_or(EditError::WrongTarget)?;
    let old = slide.layout.and_then(|l| pres.layouts.get(l));
    fn ph_of<'a>(
        s: &'a Shape,
        old: Option<&'a crate::model::LayoutInfo>,
    ) -> Option<(&'a str, Option<u32>)> {
        let ph = |kind: &'a str, idx| (placeholder_group(kind), idx);
        s.placeholder
            .as_ref()
            .map(|p| ph(&p.kind, p.idx))
            .or_else(|| {
                old?.placeholders
                    .iter()
                    .find(|p| p.shape.source == s.source)
                    .map(|p| ph(&p.kind, p.idx))
            })
    }
    fn kind_of(s: &Shape, old: Option<&crate::model::LayoutInfo>) -> Option<String> {
        old?.placeholders
            .iter()
            .find(|p| p.shape.source == s.source)
            .map(|p| p.kind.clone())
    }
    let mut free: Vec<Option<&crate::model::LayoutPlaceholder>> =
        info.placeholders.iter().map(Some).collect();
    let mut shapes = info.decor.clone();
    for s in slide.shapes.iter().filter(|s| !s.inherited) {
        let ph = ph_of(s, old);
        let target = ph.and_then(|(g, idx)| {
            let fits = |p: &crate::model::LayoutPlaceholder| placeholder_group(&p.kind) == g;
            let pos = free
                .iter()
                .position(|p| p.is_some_and(|p| fits(p) && idx.is_some() && p.idx == idx))
                .or_else(|| free.iter().position(|p| p.is_some_and(fits)))?;
            free.get_mut(pos).and_then(Option::take)
        });
        let Some(p) = target else {
            let mut kept = s.clone();
            // 移し先の無い枠は、位置や書式の継ぎ元が無くなる。今の見た目のまま全部を書くように、
            // 写し元を外す（外さないと開き直すと別の場所へ動く）
            if let Some((_, idx)) = ph {
                kept.placeholder
                    .get_or_insert_with(|| crate::model::Placeholder {
                        kind: kind_of(s, old).unwrap_or_default(),
                        idx,
                    });
                kept.source = SourceRef::default();
            }
            shapes.push(kept);
            continue;
        };
        let mut n = Shape {
            id: s.id,
            inherited: false,
            ..p.shape.clone()
        };
        if let (ShapeKind::Geometry(ng), ShapeKind::Geometry(og)) = (&mut n.kind, &s.kind)
            && og.text.is_some()
        {
            ng.text = og.text.clone();
        }
        shapes.push(n);
    }
    // 空で足す枠の id はレイアウトのものなので、スライドの図形と重ならない番号にする
    // （重なると保存で番号が変わり、アニメーションなどの指し先がずれる）
    let mut used = std::collections::HashSet::new();
    // レイアウト由来の飾りは保存しないので、番号を避けなくてよい
    for s in slide.shapes.iter().filter(|s| !s.inherited) {
        collect_shape_ids(std::slice::from_ref(s), &mut used);
    }
    let mut next = used.iter().copied().max().unwrap_or(1);
    for p in free.into_iter().flatten() {
        let mut n = Shape {
            inherited: false,
            ..p.shape.clone()
        };
        if !used.insert(n.id) {
            next = next.saturating_add(1);
            n.id = next;
            used.insert(next);
        }
        next = next.max(n.id);
        shapes.push(n);
    }
    let background = if slide.background == old.and_then(|o| o.background.clone()) {
        info.background.clone()
    } else {
        slide.background.clone()
    };
    Ok(Slide {
        background,
        shapes,
        layout: Some(layout),
        ..slide.clone()
    })
}

/// グラフの値（`x` なら散布図の x の値）を1つ置き換えて、元の値を返す。
fn set_chart_slot(
    pres: &mut Presentation,
    shape: &ShapeAddr,
    series: usize,
    index: usize,
    value: Option<f64>,
    x: bool,
    changes: &mut Vec<Change>,
) -> Result<Option<f64>, EditError> {
    let (_, s) = shape_mut(pres, shape)?;
    let ShapeKind::Chart(c) = &mut s.kind else {
        return Err(EditError::WrongTarget);
    };
    let slot = c
        .chart
        .as_mut()
        .and_then(|ch| ch.series.get_mut(series))
        .and_then(|se| {
            if x {
                se.x_values.get_mut(index)
            } else {
                se.values.get_mut(index)
            }
        })
        .ok_or(EditError::WrongTarget)?;
    let old = std::mem::replace(slot, value);
    changes.push(Change::Chart {
        part: c.part.clone(),
    });
    Ok(old)
}

/// レイアウト `layout`（`Presentation::layouts` の番号）から空のスライドを作り、`index` に入れる操作。
/// 飾りと背景はレイアウトのまま、プレースホルダは空の枠として入る。適用すれば元に戻せる（逆操作は削除）。
/// 図形の `source` はレイアウトの `p:sp` を指したまま（保存で `p:ph` を写す手がかり。スライドの `source` は空）。
pub fn new_slide_from_layout_op(
    pres: &Presentation,
    layout: usize,
    index: usize,
) -> Result<Op, EditError> {
    let info = pres.layouts.get(layout).ok_or(EditError::WrongTarget)?;
    if index > pres.slides.len() {
        return Err(EditError::NoSlide(index));
    }
    let shapes = info
        .decor
        .iter()
        .cloned()
        .chain(info.placeholders.iter().map(|p| Shape {
            inherited: false,
            ..p.shape.clone()
        }))
        .collect();
    Ok(Op::InsertSlide {
        index,
        slide: Box::new(Slide {
            background: info.background.clone(),
            shapes,
            layout: Some(layout),
            ..Slide::default()
        }),
    })
}

/// 元に戻す・やり直しの履歴。1回分は複数の操作（整列で複数の図形を動かすなど）でもよい。
/// 保存しても消さない（AC-021）。
#[derive(Debug, Default)]
pub struct History {
    /// 1回分ごとの逆操作（適用した順）。古いものから捨てる。
    undo: VecDeque<Vec<Op>>,
    redo: Vec<Vec<Op>>,
    changes: Vec<Change>,
}

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    /// 操作1つを1回分として適用する。
    pub fn apply(&mut self, pres: &mut Presentation, op: Op) -> Result<(), EditError> {
        self.apply_group(pres, vec![op])
    }

    /// 複数の操作を1回分として順に適用する。途中で失敗したら適用済みを戻し、資料は変わらない。
    pub fn apply_group(&mut self, pres: &mut Presentation, ops: Vec<Op>) -> Result<(), EditError> {
        let inverses = self.run(pres, ops)?;
        if inverses.is_empty() {
            return Ok(());
        }
        self.undo.push_back(inverses);
        if self.undo.len() > UNDO_LIMIT {
            self.undo.pop_front();
        }
        self.redo.clear();
        Ok(())
    }

    /// 1回分を元に戻す。戻すものが無ければ `false`。
    pub fn undo(&mut self, pres: &mut Presentation) -> Result<bool, EditError> {
        let Some(inverses) = self.undo.pop_back() else {
            return Ok(false);
        };
        match self.run(pres, inverses.iter().rev().cloned().collect()) {
            Ok(forward) => {
                self.redo.push(forward);
                Ok(true)
            }
            Err(e) => {
                self.undo.push_back(inverses);
                Err(e)
            }
        }
    }

    /// 1回分をやり直す。やり直すものが無ければ `false`。
    pub fn redo(&mut self, pres: &mut Presentation) -> Result<bool, EditError> {
        let Some(forward) = self.redo.pop() else {
            return Ok(false);
        };
        match self.run(pres, forward.iter().rev().cloned().collect()) {
            Ok(inverses) => {
                self.undo.push_back(inverses);
                Ok(true)
            }
            Err(e) => {
                self.redo.push(forward);
                Err(e)
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// 前回受け取ってから変えた場所（重複なし、変えた順）。元に戻した場所も含む。
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    /// 変えた場所を受け取って空にする（保存が成功した後に呼ぶ）。履歴は消さない。
    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }

    /// 順に適用して逆操作の列を返す。失敗したら適用済みを戻す。
    fn run(&mut self, pres: &mut Presentation, ops: Vec<Op>) -> Result<Vec<Op>, EditError> {
        let mut changes = Vec::new();
        let mut inverses = Vec::with_capacity(ops.len());
        for op in ops {
            match apply(pres, op, &mut changes) {
                Ok(inv) => inverses.push(inv),
                Err(e) => {
                    // 適用できた操作の逆は必ず適用できる（同じ場所を指すため）。
                    let mut ignored = Vec::new();
                    for inv in inverses.into_iter().rev() {
                        let _ = apply(pres, inv, &mut ignored);
                    }
                    return Err(e);
                }
            }
        }
        for c in changes {
            if !self.changes.contains(&c) {
                self.changes.push(c);
            }
        }
        Ok(inverses)
    }
}

fn shape_change(slide_part: String, s: &Shape) -> Change {
    Change::Shape {
        slide_part,
        shape: s.source.clone(),
    }
}

/// 編集できる図形とスライドの部品名。グループの中へは降りるが、SmartArt の中・マスター由来は拒む。
fn shape_mut<'a>(
    pres: &'a mut Presentation,
    addr: &ShapeAddr,
) -> Result<(String, &'a mut Shape), EditError> {
    let slide = pres
        .slides
        .get_mut(addr.slide)
        .ok_or(EditError::NoSlide(addr.slide))?;
    let part = slide.source.part.clone();
    let (first, rest) = addr
        .path
        .split_first()
        .ok_or_else(|| EditError::NoShape(addr.clone()))?;
    let mut s = slide
        .shapes
        .get_mut(*first)
        .ok_or_else(|| EditError::NoShape(addr.clone()))?;
    for &i in rest {
        let ShapeKind::Group { children, .. } = &mut s.kind else {
            return Err(EditError::NoShape(addr.clone()));
        };
        s = children
            .get_mut(i)
            .ok_or_else(|| EditError::NoShape(addr.clone()))?;
    }
    if s.inherited {
        return Err(EditError::Locked(addr.clone()));
    }
    Ok((part, s))
}

/// 図形が入っている並び（スライドの `shapes` かグループの `children`）と、その中の番号。
fn parent_list<'a>(
    pres: &'a mut Presentation,
    addr: &ShapeAddr,
) -> Result<(String, &'a mut Vec<Shape>, usize), EditError> {
    let no_shape = || EditError::NoShape(addr.clone());
    let (&last, parents) = addr.path.split_last().ok_or_else(no_shape)?;
    if parents.is_empty() {
        let slide = pres
            .slides
            .get_mut(addr.slide)
            .ok_or(EditError::NoSlide(addr.slide))?;
        return Ok((slide.source.part.clone(), &mut slide.shapes, last));
    }
    let group = ShapeAddr {
        slide: addr.slide,
        path: parents.to_vec(),
    };
    let (part, g) = shape_mut(pres, &group)?;
    let ShapeKind::Group { children, .. } = &mut g.kind else {
        return Err(no_shape());
    };
    Ok((part, children, last))
}

/// 文字の場所の本文と、変えたときの [`Change`]。
fn target_body_mut<'a>(
    pres: &'a mut Presentation,
    t: &TextTarget,
) -> Result<(Change, &'a mut TextBody), EditError> {
    if t.is_notes() {
        let slide = pres
            .slides
            .get_mut(t.shape.slide)
            .ok_or(EditError::NoSlide(t.shape.slide))?;
        let change = Change::Notes {
            slide_part: slide.source.part.clone(),
        };
        return match (&mut slide.notes, t.cell) {
            (Some(b), None) => Ok((change, b)),
            _ => Err(EditError::WrongTarget),
        };
    }
    let (part, s) = shape_mut(pres, &t.shape)?;
    let change = shape_change(part, s);
    Ok((change, text_body_mut(s, t.cell)?))
}

fn text_body_mut(s: &mut Shape, cell: Option<(usize, usize)>) -> Result<&mut TextBody, EditError> {
    match (&mut s.kind, cell) {
        (ShapeKind::Geometry(g), None) => g.text.as_mut().ok_or(EditError::WrongTarget),
        (ShapeKind::Table(t), Some((r, c))) => t
            .rows
            .get_mut(r)
            .and_then(|row| row.cells.get_mut(c))
            .map(|cell| &mut cell.text)
            .ok_or(EditError::WrongTarget),
        _ => Err(EditError::WrongTarget),
    }
}

/// 段落の `offset` に文字を入れる。境目では直前のランに足す（書式を引き継ぐ）。
fn insert_text(p: &mut Paragraph, offset: usize, text: &str) -> Result<(), EditError> {
    if p.runs.is_empty() {
        if offset != 0 {
            return Err(EditError::BadOffset);
        }
        p.runs.push(Run {
            text: text.to_string(),
            props: p.end_props.clone(),
        });
        return Ok(());
    }
    let mut start = 0;
    for run in &mut p.runs {
        let end = start + run.text.len();
        if offset <= end {
            let at = offset - start;
            if !run.text.is_char_boundary(at) {
                return Err(EditError::BadOffset);
            }
            run.text.insert_str(at, text);
            return Ok(());
        }
        start = end;
    }
    Err(EditError::BadOffset)
}

/// 段落の範囲を消す。中身が全部消えたランは取り除く。
fn delete_text(p: &mut Paragraph, range: Range<usize>) -> Result<(), EditError> {
    let total: usize = p.runs.iter().map(|r| r.text.len()).sum();
    if range.start > range.end || range.end > total {
        return Err(EditError::BadOffset);
    }
    // 先に境目を確かめ、失敗したときに段落を変えない。
    let mut start = 0;
    for run in &p.runs {
        let end = start + run.text.len();
        for b in [range.start, range.end] {
            if b >= start && b <= end && !run.text.is_char_boundary(b - start) {
                return Err(EditError::BadOffset);
            }
        }
        start = end;
    }
    let mut start = 0;
    p.runs.retain_mut(|run| {
        let len = run.text.len();
        let (s, e) = (
            range.start.clamp(start, start + len),
            range.end.clamp(start, start + len),
        );
        start += len;
        if s == e {
            return true;
        }
        run.text
            .replace_range(s - (start - len)..e - (start - len), "");
        !run.text.is_empty()
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        Chart, ChartRef, ChartSeries, Emu, Geometry, Rect, RunProps, Table, TableCell, TableRow,
    };

    fn text_shape(id: u32, runs: &[(&str, bool)]) -> Shape {
        Shape {
            id,
            name: format!("図形 {id}"),
            transform: Transform::default(),
            kind: ShapeKind::Geometry(Geometry {
                preset: Some("rect".into()),
                text: Some(TextBody {
                    paragraphs: vec![Paragraph {
                        runs: runs
                            .iter()
                            .map(|&(t, bold)| Run {
                                text: t.into(),
                                props: RunProps {
                                    bold,
                                    ..RunProps::default()
                                },
                            })
                            .collect(),
                        ..Paragraph::default()
                    }],
                    ..TextBody::default()
                }),
                ..Geometry::default()
            }),
            source: SourceRef {
                part: "/ppt/slides/slide1.xml".into(),
                path: vec![2, id],
            },
            inherited: false,
            hyperlink: None,
            placeholder: None,
        }
    }

    fn sample() -> Presentation {
        let slide = |n: u32| Slide {
            shapes: vec![
                text_shape(1, &[("こんにちは", false), ("世界", true)]),
                text_shape(2, &[]),
                Shape {
                    id: 3,
                    kind: ShapeKind::Chart(ChartRef {
                        part: "/ppt/charts/chart1.xml".into(),
                        chart: Some(Chart {
                            series: vec![ChartSeries {
                                values: vec![Some(1.0), Some(2.0)],
                                x_values: vec![Some(0.5)],
                                ..ChartSeries::default()
                            }],
                            ..Chart::default()
                        }),
                    }),
                    ..text_shape(3, &[])
                },
                Shape {
                    id: 4,
                    kind: ShapeKind::Table(Table {
                        style: None,
                        band_row: false,
                        first_row: false,
                        column_widths: vec![Emu(100)],
                        column_sources: vec![],
                        rows: vec![TableRow {
                            height: Emu(100),
                            source: None,
                            cells: vec![TableCell::default()],
                        }],
                    }),
                    ..text_shape(4, &[])
                },
                Shape {
                    inherited: true,
                    ..text_shape(5, &[("飾り", false)])
                },
            ],
            source: SourceRef {
                part: format!("/ppt/slides/slide{n}.xml"),
                path: vec![],
            },
            ..Slide::default()
        };
        Presentation {
            slide_size: (Emu(12_192_000), Emu(6_858_000)),
            slides: (1..=5).map(slide).collect(),
            fonts_used: vec![],
            layouts: vec![],
            ..Presentation::default()
        }
    }

    fn target(slide: usize, index: usize) -> TextTarget {
        TextTarget {
            shape: ShapeAddr::top(slide, index),
            cell: None,
        }
    }

    fn para_text(pres: &Presentation, slide: usize, index: usize) -> String {
        match &pres.slides[slide].shapes[index].kind {
            ShapeKind::Geometry(Geometry {
                text: Some(body), ..
            }) => body.paragraphs[0]
                .runs
                .iter()
                .map(|r| r.text.as_str())
                .collect(),
            _ => String::new(),
        }
    }

    fn moved(slide: usize, dx: i64) -> Op {
        Op::SetTransform {
            shape: ShapeAddr::top(slide, 0),
            transform: Transform {
                rect: Rect {
                    x: Emu(dx),
                    y: Emu(7),
                    width: Emu(914_400),
                    height: Emu(1),
                },
                ..Transform::default()
            },
        }
    }

    #[test]
    fn edit_new_slide_from_layout() -> Result<(), EditError> {
        use crate::model::{Color, Fill, LayoutInfo, LayoutPlaceholder};
        let mut pres = sample();
        pres.layouts.push(LayoutInfo {
            name: "タイトルのみ".into(),
            part: "/ppt/slideLayouts/slideLayout6.xml".into(),
            background: Some(Fill::Solid(Color::WHITE)),
            decor: vec![Shape {
                inherited: true,
                ..text_shape(9, &[("飾り", false)])
            }],
            placeholders: vec![LayoutPlaceholder {
                kind: "title".into(),
                idx: None,
                shape: Shape {
                    inherited: true,
                    ..text_shape(2, &[])
                },
            }],
        });
        let orig = pres.clone();
        assert_eq!(
            new_slide_from_layout_op(&pres, 1, 0),
            Err(EditError::WrongTarget)
        );
        assert_eq!(
            new_slide_from_layout_op(&pres, 0, 6),
            Err(EditError::NoSlide(6))
        );
        let mut h = History::new();
        let op = new_slide_from_layout_op(&pres, 0, 5)?;
        h.apply(&mut pres, op)?;
        let s = &pres.slides[5];
        assert_eq!((s.layout, s.source.part.as_str()), (Some(0), ""));
        assert_eq!(s.background, Some(Fill::Solid(Color::WHITE)));
        let ids: Vec<(u32, bool)> = s.shapes.iter().map(|x| (x.id, x.inherited)).collect();
        assert_eq!(ids, [(9, true), (2, false)]);
        assert_eq!(h.changes(), &[Change::SlideList]);
        assert!(h.undo(&mut pres)?);
        assert_eq!(pres, orig);
        Ok(())
    }

    fn layout(n: u32, bg: crate::model::Color, kinds: &[&str]) -> crate::model::LayoutInfo {
        let part = format!("/ppt/slideLayouts/slideLayout{n}.xml");
        crate::model::LayoutInfo {
            name: format!("L{n}"),
            part: part.clone(),
            background: Some(Fill::Solid(bg)),
            decor: vec![Shape {
                inherited: true,
                ..text_shape(90 + n, &[("飾り", false)])
            }],
            placeholders: kinds
                .iter()
                .enumerate()
                .map(|(i, k)| crate::model::LayoutPlaceholder {
                    kind: (*k).into(),
                    idx: None,
                    shape: Shape {
                        transform: Transform {
                            rect: Rect {
                                x: Emu(i64::from(n) * 1000),
                                ..Rect::default()
                            },
                            ..Transform::default()
                        },
                        source: SourceRef {
                            part: part.clone(),
                            path: vec![2, i as u32],
                        },
                        // 移した枠・空で足した枠が inherited: false になることを確かめるため
                        inherited: true,
                        ..text_shape(10 + i as u32, &[])
                    },
                })
                .collect(),
        }
    }

    #[test]
    fn edit_set_slide_layout_moves_placeholders() -> Result<(), EditError> {
        use crate::model::Color;
        let mut pres = sample();
        pres.layouts
            .push(layout(1, Color::WHITE, &["ctrTitle", "subTitle"]));
        pres.layouts
            .push(layout(2, Color::rgb(1, 2, 3), &["title", "body", "dt"]));
        pres.layouts.push(layout(3, Color::BLACK, &["pic"]));
        let op = new_slide_from_layout_op(&pres, 0, 5)?;
        let mut h = History::new();
        h.apply(&mut pres, op)?;
        // タイトルに文字を入れ、自分で足した図形も1つ置く。
        h.apply(
            &mut pres,
            Op::InsertText {
                target: target(5, 1),
                paragraph: 0,
                offset: 0,
                text: "題".into(),
            },
        )?;
        h.apply(
            &mut pres,
            Op::InsertShape {
                at: ShapeAddr::top(5, 3),
                new: Box::new(text_shape(50, &[("自分の", false)])),
            },
        )?;
        let before = pres.clone();
        h.take_changes();
        h.apply(
            &mut pres,
            Op::SetSlideLayout {
                index: 5,
                layout: 1,
            },
        )?;
        let s = &pres.slides[5];
        assert_eq!(s.layout, Some(1));
        assert_eq!(s.background, Some(Fill::Solid(Color::rgb(1, 2, 3))));
        let got: Vec<(u32, bool, i64)> = s
            .shapes
            .iter()
            .map(|x| (x.id, x.inherited, x.transform.rect.x.0))
            .collect();
        // 飾りは新しいもの、タイトル・サブタイトルは新しい枠の位置へ（id は元のまま）、
        // 自分の図形は残り、余った日付の枠は空で足す。
        assert_eq!(
            got,
            [
                (92, true, 0),
                (10, false, 2000),
                (11, false, 2000),
                (50, false, 0),
                (12, false, 2000)
            ]
        );
        assert_eq!(para_text(&pres, 5, 1), "題");
        assert_eq!(
            pres.slides[5].shapes[1].source.part,
            "/ppt/slideLayouts/slideLayout2.xml"
        );
        // 元の枠は source で見分ける（タイトルはタイトルの枠へ、サブタイトルは本文の枠へ）。
        assert_eq!(pres.slides[5].shapes[1].source.path, vec![2, 0]);
        assert_eq!(pres.slides[5].shapes[2].source.path, vec![2, 1]);
        assert_eq!(
            h.changes(),
            &[
                Change::Slide {
                    slide_part: String::new()
                },
                Change::ShapeList {
                    slide_part: String::new()
                }
            ]
        );
        // 合う種類が無ければ枠はそのまま残る。自分で変えた背景は変えない。
        h.apply(
            &mut pres,
            Op::SetSlideBackground {
                index: 5,
                fill: None,
            },
        )?;
        h.apply(
            &mut pres,
            Op::SetSlideLayout {
                index: 5,
                layout: 2,
            },
        )?;
        let s = &pres.slides[5];
        assert_eq!(s.background, None);
        let ids: Vec<u32> = s.shapes.iter().map(|x| x.id).collect();
        // 空で足した枠は、重ならない番号にする
        assert_eq!(ids, [93, 10, 11, 50, 12, 51]);
        // 無いレイアウト・スライドは断る
        assert_eq!(
            h.apply(
                &mut pres,
                Op::SetSlideLayout {
                    index: 5,
                    layout: 9
                }
            ),
            Err(EditError::WrongTarget)
        );
        assert_eq!(
            h.apply(
                &mut pres,
                Op::SetSlideLayout {
                    index: 9,
                    layout: 0
                }
            ),
            Err(EditError::NoSlide(9))
        );
        for _ in 0..3 {
            assert!(h.undo(&mut pres)?);
        }
        assert_eq!(pres, before);
        while h.redo(&mut pres)? {}
        assert_eq!(pres.slides[5].layout, Some(2));
        Ok(())
    }

    #[test]
    fn edit_set_slide_layout_moves_loaded_placeholders() -> Result<(), EditError> {
        use crate::model::{Color, Placeholder};
        let mut pres = sample();
        pres.layouts
            .push(layout(1, Color::WHITE, &["title", "body"]));
        let mut two = layout(2, Color::BLACK, &["title", "obj", "body"]);
        for (p, idx) in two.placeholders.iter_mut().zip([None, Some(1), Some(2)]) {
            p.idx = idx;
        }
        pres.layouts.push(two);
        // 読み込んだスライド: 枠の source はスライド自身を指し、種類は placeholder で分かる。
        let ph = |id: u32, kind: &str, idx: Option<u32>, text: &str| Shape {
            placeholder: Some(Placeholder {
                kind: kind.into(),
                idx,
            }),
            ..text_shape(id, &[(text, false)])
        };
        pres.slides[0].layout = Some(0);
        pres.slides[0].shapes = vec![
            ph(1, "ctrTitle", None, "題"),
            ph(2, "body", Some(2), "本文"),
            text_shape(3, &[("自分の", false)]),
        ];
        let mut h = History::new();
        h.apply(
            &mut pres,
            Op::SetSlideLayout {
                index: 0,
                layout: 1,
            },
        )?;
        let s = &pres.slides[0];
        let got: Vec<(u32, i64, Option<&str>)> = s
            .shapes
            .iter()
            .map(|x| {
                (
                    x.id,
                    x.transform.rect.x.0,
                    x.placeholder.as_ref().map(|p| p.kind.as_str()),
                )
            })
            .collect();
        // タイトルは題の枠へ、idx 2 の本文は先頭の obj（idx 1）でなく idx 2 の枠へ。
        // 移した枠は重ねて足さず、余った obj の枠だけ空で足す。
        assert_eq!(
            got,
            [
                (92, 0, None),
                (1, 2000, None),
                (2, 2000, None),
                (3, 0, None),
                (11, 2000, None)
            ]
        );
        assert_eq!(s.shapes[2].source.path, vec![2, 2]);
        assert_eq!(para_text(&pres, 0, 1), "題");
        assert_eq!(para_text(&pres, 0, 2), "本文");
        Ok(())
    }

    #[test]
    fn edit_set_slide_background() -> Result<(), EditError> {
        use crate::model::Color;
        let mut pres = sample();
        let orig = pres.clone();
        let mut h = History::new();
        let fill = Some(Fill::Solid(Color::BLACK));
        h.apply(
            &mut pres,
            Op::SetSlideBackground {
                index: 1,
                fill: fill.clone(),
            },
        )?;
        assert_eq!(pres.slides[1].background, fill);
        assert_eq!(
            h.changes(),
            &[Change::Slide {
                slide_part: "/ppt/slides/slide2.xml".into()
            }]
        );
        let bad = Op::SetSlideBackground {
            index: 5,
            fill: None,
        };
        assert_eq!(h.apply(&mut pres, bad), Err(EditError::NoSlide(5)));
        assert!(h.undo(&mut pres)?);
        assert_eq!(pres, orig);
        Ok(())
    }

    #[test]
    fn edit_undo_set_transition() -> Result<(), EditError> {
        use crate::model::{Direction, TransitionKind};
        let mut pres = sample();
        let orig = pres.clone();
        let mut h = History::new();
        let push = Transition {
            kind: TransitionKind::Push(Direction::Left),
            duration_ms: 700,
        };
        h.apply(
            &mut pres,
            Op::SetTransition {
                slide: 1,
                transition: Some(push.clone()),
            },
        )?;
        assert_eq!(pres.slides[1].transition, Some(push));
        h.apply(
            &mut pres,
            Op::SetTransition {
                slide: 1,
                transition: None,
            },
        )?;
        assert_eq!(pres.slides[1].transition, None);
        assert_eq!(
            h.changes(),
            &[Change::Slide {
                slide_part: "/ppt/slides/slide2.xml".into()
            }]
        );
        // 最後のスライドは通り、1つ先は断って何も変えない。
        let last = pres.slides.len() - 1;
        let set = |slide| Op::SetTransition {
            slide,
            transition: None,
        };
        h.apply(&mut pres, set(last))?;
        let before = pres.clone();
        assert_eq!(
            h.apply(&mut pres, set(last + 1)),
            Err(EditError::NoSlide(last + 1))
        );
        assert_eq!(pres, before);
        while h.undo(&mut pres)? {}
        assert_eq!(pres, orig);
        Ok(())
    }

    #[test]
    fn edit_undo_set_animation() -> Result<(), EditError> {
        let mut pres = sample();
        let orig = pres.clone();
        let mut h = History::new();
        let steps = vec![crate::model::AnimationStep {
            on_click: true,
            trigger_shape: Some(3),
            effects: vec![crate::model::Effect {
                shape_id: 1,
                class: crate::model::EffectClass::Emphasis,
                kind: crate::model::EffectKind::Spin { by: 21_600_000 },
                start: crate::model::EffectStart::OnClick,
                delay_ms: 0,
                duration_ms: 500,
                motion_path: None,
                preset: None,
            }],
        }];
        // 最後のスライド（ちょうど）は通り、1つ超えは NoSlide
        h.apply(
            &mut pres,
            Op::SetAnimation {
                slide: 4,
                steps: steps.clone(),
            },
        )?;
        assert_eq!(pres.slides[4].animation, steps);
        let over = Op::SetAnimation {
            slide: 5,
            steps: steps.clone(),
        };
        assert_eq!(h.apply(&mut pres, over), Err(EditError::NoSlide(5)));
        // 無い図形を指す手順は断る（存在する図形は上で通っている）
        let mut dangling = steps.clone();
        dangling[0].effects[0].shape_id = 9999;
        let bad = Op::SetAnimation {
            slide: 4,
            steps: dangling,
        };
        assert_eq!(h.apply(&mut pres, bad), Err(EditError::WrongTarget));
        let mut bad_trigger = steps.clone();
        bad_trigger[0].trigger_shape = Some(9999);
        let bad = Op::SetAnimation {
            slide: 4,
            steps: bad_trigger,
        };
        assert_eq!(h.apply(&mut pres, bad), Err(EditError::WrongTarget));
        h.undo(&mut pres)?;
        assert_eq!(pres, orig);
        h.redo(&mut pres)?;
        assert_eq!(pres.slides[4].animation, steps);
        Ok(())
    }

    #[test]
    fn edit_undo_set_notes() -> Result<(), EditError> {
        let mut pres = sample();
        let orig = pres.clone();
        let mut h = History::new();
        let notes = || text_shape(1, &[("話すこと", false)]).kind.clone();
        let ShapeKind::Geometry(Geometry {
            text: Some(body), ..
        }) = notes()
        else {
            return Err(EditError::WrongTarget);
        };
        // ノートが無い間は文字の操作はできない
        let ins = |slide| Op::InsertText {
            target: TextTarget::notes(slide),
            paragraph: 0,
            offset: 0,
            text: "まず".into(),
        };
        assert_eq!(h.apply(&mut pres, ins(4)), Err(EditError::WrongTarget));
        // 最後のスライド（ちょうど）は通り、1つ超えは NoSlide
        h.apply(
            &mut pres,
            Op::SetNotes {
                slide: 4,
                notes: Some(body.clone()),
            },
        )?;
        assert_eq!(pres.slides[4].notes, Some(body.clone()));
        let over = Op::SetNotes {
            slide: 5,
            notes: Some(body.clone()),
        };
        assert_eq!(h.apply(&mut pres, over), Err(EditError::NoSlide(5)));
        assert_eq!(h.apply(&mut pres, ins(5)), Err(EditError::NoSlide(5)));
        // ノートの文字は図形と同じ文字の操作で書き換える
        h.apply(&mut pres, ins(4))?;
        assert_eq!(
            text_body(&pres, &TextTarget::notes(4)).map(|b| b.paragraphs[0].runs[0].text.clone()),
            Some("まず話すこと".into())
        );
        let cell = TextTarget {
            cell: Some((0, 0)),
            ..TextTarget::notes(4)
        };
        assert_eq!(text_body(&pres, &cell), None);
        let bad = Op::ReplaceTextBody {
            target: cell,
            new: Box::new(body.clone()),
        };
        assert_eq!(h.apply(&mut pres, bad), Err(EditError::WrongTarget));
        assert_eq!(
            h.changes(),
            &[Change::Notes {
                slide_part: "/ppt/slides/slide5.xml".into()
            }]
        );
        // 新しいスライド（部品なし）は空の部品名
        h.apply(
            &mut pres,
            Op::InsertSlide {
                index: 5,
                slide: Box::default(),
            },
        )?;
        h.apply(
            &mut pres,
            Op::SetNotes {
                slide: 5,
                notes: None,
            },
        )?;
        assert!(h.changes().contains(&Change::Notes {
            slide_part: String::new()
        }));
        for _ in 0..4 {
            assert!(h.undo(&mut pres)?);
        }
        assert_eq!(pres, orig);
        assert!(!h.can_undo());
        Ok(())
    }

    #[test]
    fn edit_undo_comments() -> Result<(), EditError> {
        use crate::model::{Comment, CommentAuthor, CommentReply};
        let mut pres = sample();
        let orig = pres.clone();
        let mut h = History::new();
        let author = CommentAuthor {
            name: "るりあ".into(),
            id: String::new(),
        };
        let comment = |t: &str| Comment {
            author: author.clone(),
            created: "2026-11-22T10:00:00.000".into(),
            body: TextBody {
                paragraphs: vec![Paragraph {
                    runs: vec![Run {
                        text: t.into(),
                        ..Run::default()
                    }],
                    ..Paragraph::default()
                }],
                ..TextBody::default()
            },
            position: Some((Emu(12_700), Emu(25_400))),
            ..Comment::default()
        };
        let reply = CommentReply {
            author: author.clone(),
            created: "2026-11-22T11:00:00.000".into(),
            ..CommentReply::default()
        };
        let ins = |slide, index, t: &str| Op::InsertComment {
            slide,
            index,
            comment: Box::new(comment(t)),
        };
        // 位置: 列の長さちょうどは通り、1つ超えは断る。最後のスライドは通り、1つ超えは NoSlide
        h.apply(&mut pres, ins(4, 0, "一"))?;
        h.apply(&mut pres, ins(4, 1, "三"))?;
        h.apply(&mut pres, ins(4, 1, "二"))?;
        assert_eq!(
            h.apply(&mut pres, ins(4, 4, "x")),
            Err(EditError::WrongTarget)
        );
        assert_eq!(
            h.apply(&mut pres, ins(5, 0, "x")),
            Err(EditError::NoSlide(5))
        );
        let texts = |p: &Presentation| -> Vec<String> {
            p.slides[4]
                .comments
                .iter()
                .map(|c| c.body.paragraphs[0].runs[0].text.clone())
                .collect()
        };
        assert_eq!(texts(&pres), ["一", "二", "三"]);
        // 解決
        let resolve = |index, resolved| Op::SetCommentResolved {
            slide: 4,
            index,
            resolved,
        };
        h.apply(&mut pres, resolve(2, true))?;
        assert!(pres.slides[4].comments[2].resolved);
        assert_eq!(
            h.apply(&mut pres, resolve(3, true)),
            Err(EditError::WrongTarget)
        );
        // 返信: 足す・消す（ちょうど・1つ超え）
        let add_reply = |comment, index| Op::InsertCommentReply {
            slide: 4,
            comment,
            index,
            reply: Box::new(reply.clone()),
        };
        h.apply(&mut pres, add_reply(0, 0))?;
        h.apply(&mut pres, add_reply(0, 1))?;
        assert_eq!(
            h.apply(&mut pres, add_reply(0, 3)),
            Err(EditError::WrongTarget)
        );
        assert_eq!(
            h.apply(&mut pres, add_reply(3, 0)),
            Err(EditError::WrongTarget)
        );
        assert_eq!(pres.slides[4].comments[0].replies.len(), 2);
        let del_reply = |index| Op::DeleteCommentReply {
            slide: 4,
            comment: 0,
            index,
        };
        assert_eq!(
            h.apply(&mut pres, del_reply(2)),
            Err(EditError::WrongTarget)
        );
        h.apply(&mut pres, del_reply(1))?;
        assert_eq!(pres.slides[4].comments[0].replies.len(), 1);
        // 削除（ちょうど・1つ超え）
        let del = |index| Op::DeleteComment { slide: 4, index };
        assert_eq!(h.apply(&mut pres, del(3)), Err(EditError::WrongTarget));
        h.apply(&mut pres, del(1))?;
        assert_eq!(texts(&pres), ["一", "三"]);
        assert!(pres.slides[4].comments[1].resolved);
        assert_eq!(
            h.changes(),
            &[Change::Comments {
                slide_part: "/ppt/slides/slide5.xml".into()
            }]
        );
        // 元に戻すと逆操作で戻り、やり直せる
        let edited = pres.clone();
        for _ in 0..8 {
            assert!(h.undo(&mut pres)?);
        }
        assert_eq!(pres, orig);
        assert!(!h.can_undo());
        for _ in 0..8 {
            assert!(h.redo(&mut pres)?);
        }
        assert_eq!(pres, edited);
        // 従来の形式のコメントは足す・消す・解決・返信のどれも断り、資料は変わらない
        pres.slides[0].comments.push(Comment {
            legacy: true,
            ..comment("古い")
        });
        let before = pres.clone();
        let refused = [
            Op::InsertComment {
                slide: 0,
                index: 0,
                comment: Box::new(Comment {
                    legacy: true,
                    ..comment("x")
                }),
            },
            Op::DeleteComment { slide: 0, index: 0 },
            Op::SetCommentResolved {
                slide: 0,
                index: 0,
                resolved: true,
            },
            Op::InsertCommentReply {
                slide: 0,
                comment: 0,
                index: 0,
                reply: Box::new(reply.clone()),
            },
            Op::DeleteCommentReply {
                slide: 0,
                comment: 0,
                index: 0,
            },
        ];
        for op in refused {
            assert_eq!(h.apply(&mut pres, op), Err(EditError::CommentLocked));
        }
        assert_eq!(pres, before);
        // 新しいスライド（部品なし）は空の部品名
        h.apply(
            &mut pres,
            Op::InsertSlide {
                index: 5,
                slide: Box::default(),
            },
        )?;
        h.apply(&mut pres, ins(5, 0, "新"))?;
        assert!(h.changes().contains(&Change::Comments {
            slide_part: String::new()
        }));
        Ok(())
    }

    #[test]
    fn edit_undo_move_shape() -> Result<(), EditError> {
        let mut pres = sample();
        let orig = pres.clone();
        let mut h = History::new();
        h.apply(&mut pres, moved(0, 1_234_567))?;
        assert_eq!(pres.slides[0].shapes[0].transform.rect.x, Emu(1_234_567));
        assert_eq!(
            h.changes(),
            &[Change::Shape {
                slide_part: "/ppt/slides/slide1.xml".into(),
                shape: SourceRef {
                    part: "/ppt/slides/slide1.xml".into(),
                    path: vec![2, 1],
                },
            }]
        );
        assert!(h.undo(&mut pres)?);
        assert_eq!(pres, orig);
        assert!(h.redo(&mut pres)?);
        assert_eq!(pres.slides[0].shapes[0].transform.rect.x, Emu(1_234_567));
        Ok(())
    }

    #[test]
    fn edit_undo_insert_and_delete_text() -> Result<(), EditError> {
        let mut pres = sample();
        let orig = pres.clone();
        let mut h = History::new();
        // 境目（「は」の後）では直前のラン（太字でない）に入る。
        let at = "こんにちは".len();
        h.apply(
            &mut pres,
            Op::InsertText {
                target: target(0, 0),
                paragraph: 0,
                offset: at,
                text: "、".into(),
            },
        )?;
        assert_eq!(para_text(&pres, 0, 0), "こんにちは、世界");
        // ランをまたいで「、世」を消す。
        h.apply(
            &mut pres,
            Op::DeleteText {
                target: target(0, 0),
                paragraph: 0,
                range: at..at + "、世".len(),
            },
        )?;
        assert_eq!(para_text(&pres, 0, 0), "こんにちは界");
        // 太字のランを全部消すとランごと無くなる。
        h.apply(
            &mut pres,
            Op::DeleteText {
                target: target(0, 0),
                paragraph: 0,
                range: at..at + "界".len(),
            },
        )?;
        let ShapeKind::Geometry(g) = &pres.slides[0].shapes[0].kind else {
            return Err(EditError::WrongTarget);
        };
        assert_eq!(g.text.as_ref().map(|t| t.paragraphs[0].runs.len()), Some(1));
        // 空の段落に入れると段落末尾の書式でランができる。
        h.apply(
            &mut pres,
            Op::InsertText {
                target: target(0, 1),
                paragraph: 0,
                offset: 0,
                text: "新しい".into(),
            },
        )?;
        assert_eq!(para_text(&pres, 0, 1), "新しい");
        while h.undo(&mut pres)? {}
        assert_eq!(pres, orig);
        while h.redo(&mut pres)? {}
        assert_eq!(para_text(&pres, 0, 0), "こんにちは");
        assert_eq!(para_text(&pres, 0, 1), "新しい");
        Ok(())
    }

    #[test]
    fn edit_undo_bad_offsets_change_nothing() {
        let mut pres = sample();
        let orig = pres.clone();
        let mut h = History::new();
        for op in [
            // 文字の途中（「こ」の2バイト目）
            Op::InsertText {
                target: target(0, 0),
                paragraph: 0,
                offset: 1,
                text: "x".into(),
            },
            Op::DeleteText {
                target: target(0, 0),
                paragraph: 0,
                range: 0..1,
            },
            Op::DeleteText {
                target: target(0, 0),
                paragraph: 0,
                range: 0..10_000,
            },
            Op::InsertText {
                target: target(0, 0),
                paragraph: 9,
                offset: 0,
                text: "x".into(),
            },
            // 図形の外の図形・スライド
            moved(9, 0),
            Op::DeleteShape {
                shape: ShapeAddr::top(0, 99),
            },
            Op::MoveSlide { from: 0, to: 5 },
        ] {
            assert!(h.apply(&mut pres, op).is_err());
        }
        // マスター由来の図形は編集できない。
        let locked = Op::SetTransform {
            shape: ShapeAddr::top(0, 4),
            transform: Transform::default(),
        };
        assert_eq!(
            h.apply(&mut pres, locked),
            Err(EditError::Locked(ShapeAddr::top(0, 4)))
        );
        assert_eq!(pres, orig);
        assert!(!h.can_undo());
        assert!(h.changes().is_empty());
    }

    #[test]
    fn edit_undo_group_is_atomic() -> Result<(), EditError> {
        let mut pres = sample();
        let orig = pres.clone();
        let mut h = History::new();
        let bad = Op::DeleteSlide { index: 99 };
        assert!(h.apply_group(&mut pres, vec![moved(0, 5), bad]).is_err());
        assert_eq!(pres, orig);
        // 整列のような複数の操作は1回で戻る。
        h.apply_group(&mut pres, vec![moved(0, 5), moved(1, 5)])?;
        assert!(h.undo(&mut pres)?);
        assert_eq!(pres, orig);
        Ok(())
    }

    #[test]
    fn edit_chart_x_value_and_undo() -> Result<(), EditError> {
        let mut pres = sample();
        let orig = pres.clone();
        let mut h = History::new();
        let set = |index, value| Op::SetChartXValue {
            shape: ShapeAddr::top(0, 2),
            series: 0,
            index,
            value,
        };
        h.apply(&mut pres, set(0, Some(7.0)))?;
        let ShapeKind::Chart(c) = &pres.slides[0].shapes[2].kind else {
            panic!("グラフではない");
        };
        let se = &c
            .chart
            .as_ref()
            .map(|c| c.series[0].clone())
            .unwrap_or_default();
        assert_eq!(se.x_values, [Some(7.0)]);
        assert_eq!(se.values, [Some(1.0), Some(2.0)]);
        assert!(
            matches!(h.changes(), [Change::Chart { part }] if part == "/ppt/charts/chart1.xml")
        );
        // x の値が無い位置・グラフでない図形は断る
        assert_eq!(
            h.apply(&mut pres, set(1, Some(1.0))),
            Err(EditError::WrongTarget)
        );
        let not_chart = Op::SetChartXValue {
            shape: ShapeAddr::top(0, 0),
            series: 0,
            index: 0,
            value: None,
        };
        assert_eq!(h.apply(&mut pres, not_chart), Err(EditError::WrongTarget));
        assert!(h.undo(&mut pres)?);
        assert_eq!(pres, orig);
        Ok(())
    }

    #[test]
    fn edit_undo_200_mixed_edits() -> Result<(), EditError> {
        let mut pres = sample();
        let orig = pres.clone();
        let mut h = History::new();
        for i in 0..UNDO_LIMIT {
            let slide = i % 5;
            let op = match i % 8 {
                0 => moved(slide, i as i64 * 12_700),
                1 => Op::InsertText {
                    target: target(slide, 0),
                    paragraph: 0,
                    offset: 0,
                    text: "あい".into(),
                },
                2 => Op::DeleteText {
                    target: target(slide, 0),
                    paragraph: 0,
                    range: 0.."こ".len(),
                },
                3 => Op::SetChartValue {
                    shape: ShapeAddr::top(slide, 2),
                    series: 0,
                    index: 1,
                    value: Some(i as f64),
                },
                4 => Op::MoveSlide { from: 0, to: 4 },
                5 => Op::InsertShape {
                    at: ShapeAddr::top(slide, 5),
                    new: Box::new(text_shape(100, &[("追加", false)])),
                },
                // 1つ前の手順で足した図形を消す。
                6 => Op::DeleteShape {
                    shape: ShapeAddr::top((i - 1) % 5, 5),
                },
                _ => Op::InsertText {
                    target: TextTarget {
                        shape: ShapeAddr::top(slide, 3),
                        cell: Some((0, 0)),
                    },
                    paragraph: 0,
                    offset: 0,
                    text: "セル".into(),
                },
            };
            // 表のセルは段落が無いので先に段落を足す。
            if i % 8 == 7 {
                let mut body = TextBody::default();
                body.paragraphs.push(Paragraph::default());
                h.apply(
                    &mut pres,
                    Op::ReplaceTextBody {
                        target: TextTarget {
                            shape: ShapeAddr::top(slide, 3),
                            cell: Some((0, 0)),
                        },
                        new: Box::new(body),
                    },
                )?;
            }
            h.apply(&mut pres, op)?;
        }
        // 履歴は 200 回まで。表の前準備の分だけ古い操作が落ちる。
        let mut undone = 0;
        while h.undo(&mut pres)? {
            undone += 1;
        }
        assert_eq!(undone, UNDO_LIMIT);
        assert_ne!(pres, orig);

        // ちょうど 200 回なら開いた直後に戻る。
        let mut pres = sample();
        let mut h = History::new();
        for i in 0..UNDO_LIMIT {
            let op = if i % 2 == 0 {
                moved(i % 5, i as i64)
            } else {
                Op::InsertText {
                    target: target(i % 5, 0),
                    paragraph: 0,
                    offset: 0,
                    text: "あ".into(),
                }
            };
            h.apply(&mut pres, op)?;
        }
        let edited = pres.clone();
        while h.undo(&mut pres)? {}
        assert_eq!(pres, orig);
        while h.redo(&mut pres)? {}
        assert_eq!(pres, edited);
        Ok(())
    }

    #[test]
    fn edit_undo_slides_and_changes() -> Result<(), EditError> {
        let mut pres = sample();
        let orig = pres.clone();
        let mut h = History::new();
        h.apply(&mut pres, Op::MoveSlide { from: 0, to: 3 })?;
        assert_eq!(pres.slides[3].source.part, "/ppt/slides/slide1.xml");
        h.apply(&mut pres, Op::DeleteSlide { index: 1 })?;
        let new_slide = Box::new(Slide::default());
        h.apply(
            &mut pres,
            Op::InsertSlide {
                index: 4,
                slide: new_slide,
            },
        )?;
        assert_eq!(pres.slides.len(), 5);
        h.apply(
            &mut pres,
            Op::SetChartValue {
                shape: ShapeAddr::top(0, 2),
                series: 0,
                index: 0,
                value: None,
            },
        )?;
        assert_eq!(
            h.take_changes(),
            vec![
                Change::SlideList,
                Change::Chart {
                    part: "/ppt/charts/chart1.xml".into()
                }
            ]
        );
        // 保存（take_changes）しても履歴は残る。
        while h.undo(&mut pres)? {}
        assert_eq!(pres, orig);
        assert_eq!(h.changes().len(), 2);
        // 新しい編集をするとやり直しは消える。
        assert!(h.can_redo());
        h.apply(&mut pres, moved(0, 1))?;
        assert!(!h.can_redo());
        Ok(())
    }

    #[test]
    fn edit_error_messages_and_small_boundaries() -> Result<(), EditError> {
        for (e, why) in [
            (EditError::NoSlide(0), "スライドが見つかりません"),
            (
                EditError::NoShape(ShapeAddr::top(0, 0)),
                "図形が見つかりません",
            ),
            (
                EditError::Locked(ShapeAddr::top(0, 0)),
                "この図形は編集できません",
            ),
            (EditError::WrongTarget, "対象が見つかりません"),
            (EditError::BadOffset, "文字の位置が正しくありません"),
        ] {
            assert_eq!(e.to_string(), format!("編集できません（理由: {why}）"));
        }
        let mut pres = sample();
        let mut h = History::new();
        assert!(!h.can_undo());
        // 2つ目のランの途中（「世」と「界」の間）に入れる。
        let at = "こんにちは世".len();
        h.apply(
            &mut pres,
            Op::InsertText {
                target: target(0, 0),
                paragraph: 0,
                offset: at,
                text: "、".into(),
            },
        )?;
        assert!(h.can_undo());
        assert_eq!(para_text(&pres, 0, 0), "こんにちは世、界");
        // 空の範囲は何も消さずに通り、逆向きの範囲は断る。
        let del = |range| Op::DeleteText {
            target: target(0, 0),
            paragraph: 0,
            range,
        };
        h.apply(&mut pres, del(3..3))?;
        assert_eq!(para_text(&pres, 0, 0), "こんにちは世、界");
        assert_eq!(
            h.apply(&mut pres, del(std::ops::Range { start: 6, end: 3 })),
            Err(EditError::BadOffset)
        );
        // 先頭に図形を入れられ、末尾より後ろには入れられない。
        let len = pres.slides[0].shapes.len();
        h.apply(
            &mut pres,
            Op::InsertShape {
                at: ShapeAddr::top(0, 0),
                new: Box::new(text_shape(60, &[])),
            },
        )?;
        assert_eq!(pres.slides[0].shapes[0].id, 60);
        let past = ShapeAddr::top(0, len + 2);
        assert_eq!(
            h.apply(
                &mut pres,
                Op::InsertShape {
                    at: past.clone(),
                    new: Box::new(text_shape(61, &[])),
                },
            ),
            Err(EditError::NoShape(past))
        );
        Ok(())
    }
}

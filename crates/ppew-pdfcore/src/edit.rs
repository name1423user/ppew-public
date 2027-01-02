//! 編集の操作と元に戻す（PD-M3-1b）。操作は `Op`、履歴は `History`（200 回まで）。
//! `Model::changes()` は追記保存が書く要素（新規・変更・削除）の一覧を返す。
//! ページの回転は `Page` に変更の印が無いので、まだ操作に入れていない（後の手順で足す）。

use crate::model::SignatureField;
use crate::model::{
    Change, Entry, FormField, Model, ModelError, check_len, check_rect, check_style,
};
use crate::save::{Annotation, Geometry, ShapeStyle};
use std::collections::VecDeque;

/// 元に戻せる回数の上限。
pub const MAX_HISTORY: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    AddAnnotation(Annotation),
    DeleteAnnotation(usize),
    MoveAnnotation {
        index: usize,
        rect: [f32; 4],
    },
    SetAnnotationColor {
        index: usize,
        color: [f32; 3],
    },
    /// 線の太さ（0 より大きく 1000 まで）。
    SetAnnotationWidth {
        index: usize,
        width: f32,
    },
    /// 透明度（0〜1）。
    SetAnnotationOpacity {
        index: usize,
        opacity: f32,
    },
    SetAnnotationContents {
        index: usize,
        contents: String,
    },
    SetFieldValue {
        index: usize,
        value: String,
    },
    /// 複数の欄を1手で変える（(番号, 値)）。どれか1つでも通らなければ全部変えない。
    SetFieldValues(Vec<(usize, String)>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// 番号の要素が無い。
    NoSuchItem,
    /// 削除済みの要素は編集できない。
    Deleted,
    Model(ModelError),
}

impl From<ModelError> for EditError {
    fn from(e: ModelError) -> Self {
        Self::Model(e)
    }
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoSuchItem => f.write_str("対象がありません"),
            Self::Deleted => f.write_str("削除済みの対象は編集できません"),
            Self::Model(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for EditError {}

/// 逆操作。要素ごと丸ごと戻す（変更の印も戻る）。
#[derive(Debug, Clone, PartialEq)]
enum Inv {
    PopAnnotation,
    SetAnnotation(usize, Entry<Annotation>),
    InsertAnnotation(usize, Entry<Annotation>),
    SetField(usize, Entry<FormField>),
    /// 逆順に戻す（同じ欄が2回あっても最初の値になる）。
    SetFields(Vec<(usize, Entry<FormField>)>),
}

fn live<T>(v: &mut [Entry<T>], i: usize) -> Result<&mut Entry<T>, EditError> {
    let e = v.get_mut(i).ok_or(EditError::NoSuchItem)?;
    if e.change == Change::Deleted {
        return Err(EditError::Deleted);
    }
    Ok(e)
}

fn apply_op(m: &mut Model, op: &Op) -> Result<Inv, EditError> {
    match op {
        Op::AddAnnotation(a) => {
            m.add_annotation(a.clone())?;
            Ok(Inv::PopAnnotation)
        }
        Op::DeleteAnnotation(i) => {
            let e = live(&mut m.annotations, *i)?;
            let old = e.clone();
            if e.mark_deleted() {
                m.annotations.remove(*i);
                Ok(Inv::InsertAnnotation(*i, old))
            } else {
                Ok(Inv::SetAnnotation(*i, old))
            }
        }
        Op::MoveAnnotation { index, rect } => {
            check_rect(rect)?;
            let e = live(&mut m.annotations, *index)?;
            let old = e.clone();
            // 枠の移動・拡大縮小に、行・線・点も合わせる（外観は形から作り直すので）。
            reshape(&mut e.value.geometry, old.value.rect, *rect);
            e.value.rect = *rect;
            e.mark_modified();
            Ok(Inv::SetAnnotation(*index, old))
        }
        Op::SetAnnotationColor { index, color } => {
            if !color.iter().all(|v| v.is_finite()) {
                return Err(ModelError::NotFinite.into());
            }
            let e = live(&mut m.annotations, *index)?;
            let old = e.clone();
            e.value.color = *color;
            e.mark_modified();
            Ok(Inv::SetAnnotation(*index, old))
        }
        Op::SetAnnotationWidth { index, width } => set_style(m, *index, |s| s.width = *width),
        Op::SetAnnotationOpacity { index, opacity } => {
            set_style(m, *index, |s| s.opacity = *opacity)
        }
        Op::SetAnnotationContents { index, contents } => {
            check_len(contents)?;
            let e = live(&mut m.annotations, *index)?;
            let old = e.clone();
            e.value.contents = contents.clone();
            e.mark_modified();
            Ok(Inv::SetAnnotation(*index, old))
        }
        Op::SetFieldValue { index, value } => {
            check_len(value)?;
            let e = live(&mut m.fields, *index)?;
            let old = e.clone();
            e.value.value = value.clone();
            e.mark_modified();
            Ok(Inv::SetField(*index, old))
        }
        Op::SetFieldValues(values) => {
            // 先に全部を確かめてから変える。
            for (i, v) in values {
                check_len(v)?;
                live(&mut m.fields, *i)?;
            }
            let mut old = Vec::with_capacity(values.len());
            for (i, v) in values {
                let e = live(&mut m.fields, *i)?;
                old.push((*i, e.clone()));
                e.value.value = v.clone();
                e.mark_modified();
            }
            Ok(Inv::SetFields(old))
        }
    }
}

/// 枠 `from` の中の座標を、枠 `to` の中の同じ位置へ移す（大きさが変われば比例）。
fn reshape(g: &mut Geometry, from: [f32; 4], to: [f32; 4]) {
    let axis = |a: usize| {
        let (f0, t0) = (from[a].min(from[a + 2]), to[a].min(to[a + 2]));
        let (old, new) = ((from[a + 2] - from[a]).abs(), (to[a + 2] - to[a]).abs());
        let s = if old > 0.0 { new / old } else { 1.0 };
        move |v: f32| t0 + (v - f0) * s
    };
    let (x, y) = (axis(0), axis(1));
    let point = |p: &mut [f32; 2]| *p = [x(p[0]), y(p[1])];
    match g {
        Geometry::None => {}
        Geometry::Lines(l) => l
            .iter_mut()
            .for_each(|q| *q = [x(q[0]), y(q[1]), x(q[2]), y(q[3])]),
        Geometry::Strokes(s) => s.iter_mut().flatten().for_each(point),
        Geometry::Line { from, to, .. } => {
            point(from);
            point(to);
        }
    }
}

/// 太さ・透明度を変える。検査が通らなければモデルは変わらない（`style` が無ければ既定から）。
fn set_style(
    m: &mut Model,
    index: usize,
    f: impl FnOnce(&mut ShapeStyle),
) -> Result<Inv, EditError> {
    let e = live(&mut m.annotations, index)?;
    let old = e.clone();
    let mut s = e.value.style.unwrap_or(ShapeStyle {
        width: 1.0,
        opacity: 1.0,
        fill: None,
        dash: None,
    });
    f(&mut s);
    check_style(&s)?;
    e.value.style = Some(s);
    e.mark_modified();
    Ok(Inv::SetAnnotation(index, old))
}

fn apply_inv(m: &mut Model, inv: Inv) -> Result<(), EditError> {
    match inv {
        Inv::PopAnnotation => m.annotations.pop().map(|_| ()),
        Inv::SetAnnotation(i, e) => m.annotations.get_mut(i).map(|s| *s = e),
        Inv::InsertAnnotation(i, e) if i <= m.annotations.len() => {
            m.annotations.insert(i, e);
            Some(())
        }
        Inv::InsertAnnotation(..) => None,
        Inv::SetField(i, e) => m.fields.get_mut(i).map(|s| *s = e),
        Inv::SetFields(old) => old
            .into_iter()
            .rev()
            .try_for_each(|(i, e)| m.fields.get_mut(i).map(|s| *s = e)),
    }
    .ok_or(EditError::NoSuchItem)
}

/// 元に戻す・やり直す履歴。
#[derive(Debug, Default)]
pub struct History {
    undo: VecDeque<(Op, Inv)>,
    redo: Vec<(Op, Inv)>,
}

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    /// 操作を適用する。失敗したらモデルは変わらず履歴も変わらない。成功で redo は消える。
    pub fn apply(&mut self, m: &mut Model, op: Op) -> Result<(), EditError> {
        let inv = apply_op(m, &op)?;
        self.redo.clear();
        if self.undo.len() == MAX_HISTORY {
            self.undo.pop_front();
        }
        self.undo.push_back((op, inv));
        Ok(())
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// 戻す。戻すものが無ければ `Ok(false)`。
    pub fn undo(&mut self, m: &mut Model) -> Result<bool, EditError> {
        let Some((op, inv)) = self.undo.pop_back() else {
            return Ok(false);
        };
        apply_inv(m, inv.clone())?;
        self.redo.push((op, inv));
        Ok(true)
    }

    /// やり直す。無ければ `Ok(false)`。
    pub fn redo(&mut self, m: &mut Model) -> Result<bool, EditError> {
        let Some((op, _)) = self.redo.pop() else {
            return Ok(false);
        };
        let inv = apply_op(m, &op)?;
        self.undo.push_back((op, inv));
        Ok(true)
    }
}

/// 追記保存が書く要素。
#[derive(Debug, Default, PartialEq)]
pub struct Changes<'a> {
    pub annotations: Vec<&'a Entry<Annotation>>,
    pub fields: Vec<&'a Entry<FormField>>,
    pub signatures: Vec<&'a Entry<SignatureField>>,
}

impl Changes<'_> {
    pub fn is_empty(&self) -> bool {
        self.annotations.is_empty() && self.fields.is_empty() && self.signatures.is_empty()
    }
}

fn dirty<T>(v: &[Entry<T>]) -> Vec<&Entry<T>> {
    v.iter().filter(|e| e.change != Change::Unchanged).collect()
}

impl Model {
    /// 変更のある要素（新規・変更・削除）だけ。未変更は出ない。
    pub fn changes(&self) -> Changes<'_> {
        Changes {
            annotations: dirty(&self.annotations),
            fields: dirty(&self.fields),
            signatures: dirty(&self.signatures),
        }
    }

    /// 記入で値が変わった欄 (完全修飾名, 値)。`save::save_form_values` にそのまま渡す。
    /// 元に戻すと変更の印ごと戻る（`Unchanged`）ので、保存済みの値に戻った欄は含まれない。
    pub fn field_values_to_save(&self) -> Vec<(&str, &str)> {
        self.fields
            .iter()
            .filter(|e| e.change == Change::Modified)
            .map(|e| (e.value.name.as_str(), e.value.value.as_str()))
            .collect()
    }
}

#[cfg(test)]
mod edit_undo {
    use super::*;
    use crate::model::{FieldKind, Page};
    use crate::save::AnnotationKind;

    fn ann(x: f32) -> Annotation {
        Annotation {
            kind: AnnotationKind::Highlight,
            page: 0,
            rect: [x, 0.0, x + 10.0, 10.0],
            contents: String::new(),
            color: [1.0, 1.0, 0.0],
            ..Default::default()
        }
    }

    fn base() -> Model {
        let mut m = Model::empty();
        m.pages.push(Page::new(0, 0, 600.0, 800.0).unwrap());
        m.annotations.push(Entry::existing((5, 0), ann(1.0)));
        m.fields.push(Entry::existing(
            (6, 0),
            FormField {
                kind: FieldKind::Text,
                name: "a".into(),
                value: "x".into(),
                page: 0,
                rect: [0.0; 4],
            },
        ));
        m
    }

    #[test]
    fn each_op_roundtrips() {
        let ops = vec![
            Op::AddAnnotation(ann(2.0)),
            Op::DeleteAnnotation(0),
            Op::MoveAnnotation {
                index: 0,
                rect: [9.0; 4],
            },
            Op::SetAnnotationColor {
                index: 0,
                color: [0.0, 1.0, 0.0],
            },
            Op::SetAnnotationWidth {
                index: 0,
                width: 4.0,
            },
            Op::SetAnnotationOpacity {
                index: 0,
                opacity: 0.5,
            },
            Op::SetAnnotationContents {
                index: 0,
                contents: "memo".into(),
            },
            Op::SetFieldValue {
                index: 0,
                value: "y".into(),
            },
            Op::SetFieldValues(vec![(0, "y".into()), (0, "z".into())]),
        ];
        for op in ops {
            let mut m = base();
            let orig = m.clone();
            let mut h = History::new();
            h.apply(&mut m, op).unwrap();
            let after = m.clone();
            assert_ne!(after, orig);
            assert!(h.undo(&mut m).unwrap());
            assert_eq!(m, orig);
            assert!(h.redo(&mut m).unwrap());
            assert_eq!(m, after);
            assert!(!h.redo(&mut m).unwrap());
        }
    }

    #[test]
    fn resize_scales_geometry() {
        let mut m = base();
        m.annotations[0].value.geometry = Geometry::Strokes(vec![vec![[1.0, 0.0], [11.0, 5.0]]]);
        let op = Op::MoveAnnotation {
            index: 0,
            rect: [2.0, 2.0, 22.0, 22.0],
        };
        History::new().apply(&mut m, op).unwrap();
        assert_eq!(
            m.annotations[0].value.geometry,
            Geometry::Strokes(vec![vec![[2.0, 2.0], [22.0, 12.0]]])
        );
    }

    #[test]
    fn move_shifts_geometry_and_undo_restores() {
        let mut m = base();
        m.annotations[0].value.geometry = Geometry::Lines(vec![[1.0, 0.0, 11.0, 10.0]]);
        let orig = m.clone();
        let mut h = History::new();
        h.apply(
            &mut m,
            Op::MoveAnnotation {
                index: 0,
                rect: [6.0, 5.0, 16.0, 15.0],
            },
        )
        .unwrap();
        assert_eq!(
            m.annotations[0].value.geometry,
            Geometry::Lines(vec![[6.0, 5.0, 16.0, 15.0]])
        );
        h.undo(&mut m).unwrap();
        assert_eq!(m, orig);
    }

    #[test]
    fn limit_200_and_oldest_dropped() {
        let mut m = base();
        let mut h = History::new();
        for i in 0..201 {
            h.apply(
                &mut m,
                Op::MoveAnnotation {
                    index: 0,
                    rect: [i as f32; 4],
                },
            )
            .unwrap();
        }
        let mut n = 0;
        while h.undo(&mut m).unwrap() {
            n += 1;
        }
        assert_eq!(n, 200);
        // 最古（i=0）は捨てられたので、戻りきると i=0 の位置。
        assert_eq!(m.annotations[0].value.rect, [0.0; 4]);
    }

    fn set(v: &str) -> Op {
        Op::SetFieldValue {
            index: 0,
            value: v.into(),
        }
    }

    #[test]
    fn field_edit_is_a_pending_change_and_undo_clears_it() {
        let mut m = base();
        let mut h = History::new();
        h.apply(&mut m, set("y")).unwrap();
        assert_eq!(m.field_values_to_save(), vec![("a", "y")]);
        assert_eq!(m.changes().fields.len(), 1);
        h.undo(&mut m).unwrap();
        assert!(m.field_values_to_save().is_empty());
        assert!(m.changes().is_empty());
        h.redo(&mut m).unwrap();
        assert_eq!(m.field_values_to_save(), vec![("a", "y")]);
    }

    #[test]
    fn field_edits_undo_one_by_one_to_the_saved_value() {
        let mut m = base();
        let mut h = History::new();
        for v in ["1", "2", "3"] {
            h.apply(&mut m, set(v)).unwrap();
        }
        h.undo(&mut m).unwrap();
        assert_eq!(m.fields[0].value.value, "2");
        h.undo(&mut m).unwrap();
        h.undo(&mut m).unwrap();
        assert_eq!(m.fields[0].value.value, "x");
        assert!(!h.undo(&mut m).unwrap());
    }

    #[test]
    fn field_limit_200_exact_and_one_over() {
        for (n, undone) in [(200, 200), (201, 200)] {
            let mut m = base();
            let mut h = History::new();
            for i in 0..n {
                h.apply(&mut m, set(&format!("v{i}"))).unwrap();
            }
            let mut c = 0;
            while h.undo(&mut m).unwrap() {
                c += 1;
            }
            assert_eq!(c, undone);
            // 201 回目で最古を捨てるので、戻りきるのは 200 回前の値 (v0)。ちょうど 200 回なら元の値。
            let want = if n == 200 { "x" } else { "v0" };
            assert_eq!(m.fields[0].value.value, want);
        }
    }

    #[test]
    fn new_op_clears_redo() {
        let mut m = base();
        let mut h = History::new();
        h.apply(&mut m, Op::DeleteAnnotation(0)).unwrap();
        h.undo(&mut m).unwrap();
        assert!(h.can_redo());
        h.apply(
            &mut m,
            Op::SetFieldValue {
                index: 0,
                value: "z".into(),
            },
        )
        .unwrap();
        assert!(!h.can_redo());
    }

    #[test]
    fn changes_lists_only_dirty() {
        let mut m = base();
        assert!(m.changes().is_empty());
        let mut h = History::new();
        h.apply(
            &mut m,
            Op::MoveAnnotation {
                index: 0,
                rect: [3.0; 4],
            },
        )
        .unwrap();
        h.apply(&mut m, Op::AddAnnotation(ann(4.0))).unwrap();
        let c = m.changes();
        assert_eq!(c.annotations.len(), 2);
        assert_eq!(c.annotations[0].change, Change::Modified);
        assert_eq!(c.annotations[1].change, Change::New);
        assert!(c.fields.is_empty());
    }

    #[test]
    fn add_then_delete_leaves_nothing() {
        let mut m = base();
        let mut h = History::new();
        h.apply(&mut m, Op::AddAnnotation(ann(4.0))).unwrap();
        h.apply(&mut m, Op::DeleteAnnotation(1)).unwrap();
        assert!(m.changes().is_empty());
        h.undo(&mut m).unwrap();
        assert_eq!(m.changes().annotations.len(), 1);
    }

    #[test]
    fn delete_existing_is_reported_deleted() {
        let mut m = base();
        let mut h = History::new();
        h.apply(&mut m, Op::DeleteAnnotation(0)).unwrap();
        assert_eq!(m.changes().annotations[0].change, Change::Deleted);
        assert_eq!(
            h.apply(
                &mut m,
                Op::MoveAnnotation {
                    index: 0,
                    rect: [1.0; 4]
                }
            ),
            Err(EditError::Deleted)
        );
    }

    #[test]
    fn invalid_ops_rejected_without_change() {
        let mut m = base();
        let orig = m.clone();
        let mut h = History::new();
        let mut bad = ann(1.0);
        bad.page = 9;
        for op in [
            Op::AddAnnotation(bad),
            Op::MoveAnnotation {
                index: 0,
                rect: [f32::NAN; 4],
            },
            Op::MoveAnnotation {
                index: 7,
                rect: [1.0; 4],
            },
            Op::SetAnnotationColor {
                index: 0,
                color: [f32::INFINITY; 3],
            },
            Op::SetAnnotationWidth {
                index: 0,
                width: 0.0,
            },
            Op::SetAnnotationWidth {
                index: 0,
                width: 1000.5,
            },
            Op::SetAnnotationOpacity {
                index: 0,
                opacity: 1.5,
            },
            Op::SetAnnotationOpacity {
                index: 0,
                opacity: f32::NAN,
            },
            Op::SetAnnotationContents {
                index: 0,
                contents: "a".repeat(crate::model::MAX_VALUE_LEN + 1),
            },
            Op::SetFieldValue {
                index: 0,
                value: "a".repeat(crate::model::MAX_VALUE_LEN + 1),
            },
            Op::SetFieldValue {
                index: 3,
                value: "a".into(),
            },
            Op::SetFieldValues(vec![(0, "ok".into()), (3, "a".into())]),
        ] {
            assert!(h.apply(&mut m, op).is_err());
            assert_eq!(m, orig);
        }
        assert!(!h.can_undo());
    }
}

#[cfg(test)]
mod mutant_pins {
    use super::*;
    use crate::model::{Page, SignatureState};
    use crate::save::LineEnding;

    #[test]
    fn display_text() {
        assert_eq!(EditError::NoSuchItem.to_string(), "対象がありません");
        assert_eq!(
            EditError::Deleted.to_string(),
            "削除済みの対象は編集できません"
        );
        assert_eq!(
            EditError::Model(ModelError::TooLong).to_string(),
            "値が長すぎます"
        );
    }

    #[test]
    fn reshape_moves_every_coordinate() {
        let mut g = Geometry::Lines(vec![[1.0, 2.0, 3.0, 4.0]]);
        reshape(&mut g, [0.0, 0.0, 5.0, 5.0], [10.0, 20.0, 15.0, 25.0]);
        assert_eq!(g, Geometry::Lines(vec![[11.0, 22.0, 13.0, 24.0]]));
        let mut g = Geometry::Strokes(vec![vec![[1.0, 2.0], [3.0, 4.0]]]);
        reshape(&mut g, [0.0, 0.0, 5.0, 5.0], [10.0, 20.0, 15.0, 25.0]);
        assert_eq!(g, Geometry::Strokes(vec![vec![[11.0, 22.0], [13.0, 24.0]]]));
        let mut g = Geometry::Line {
            from: [1.0, 2.0],
            to: [3.0, 4.0],
            end: LineEnding::OpenArrow,
        };
        reshape(&mut g, [0.0, 0.0, 5.0, 5.0], [10.0, 20.0, 15.0, 25.0]);
        assert_eq!(
            g,
            Geometry::Line {
                from: [11.0, 22.0],
                to: [13.0, 24.0],
                end: LineEnding::OpenArrow
            }
        );
    }

    #[test]
    fn insert_inverse_out_of_range_is_error() {
        let mut m = Model::empty();
        let e = Entry::new(Annotation::default());
        assert_eq!(
            apply_inv(&mut m, Inv::InsertAnnotation(1, e.clone())),
            Err(EditError::NoSuchItem)
        );
        assert!(m.annotations.is_empty());
        assert_eq!(apply_inv(&mut m, Inv::InsertAnnotation(0, e)), Ok(()));
        assert_eq!(m.annotations.len(), 1);
    }

    #[test]
    fn can_undo_after_apply() {
        let mut m = Model::empty();
        m.pages.push(Page::new(0, 0, 600.0, 800.0).unwrap());
        let mut h = History::new();
        assert!(!h.can_undo());
        h.apply(&mut m, Op::AddAnnotation(Annotation::default()))
            .unwrap();
        assert!(h.can_undo());
    }

    #[test]
    fn is_empty_needs_all_three_empty() {
        let a = Entry::new(Annotation::default());
        let f = Entry::new(FormField {
            kind: crate::model::FieldKind::Text,
            name: "a".into(),
            value: String::new(),
            page: 0,
            rect: [0.0; 4],
        });
        let s = Entry::new(SignatureField {
            name: "s".into(),
            page: 0,
            rect: [0.0; 4],
            state: SignatureState::Unsigned,
        });
        assert!(Changes::default().is_empty());
        assert!(
            !Changes {
                annotations: vec![&a],
                ..Default::default()
            }
            .is_empty()
        );
        assert!(
            !Changes {
                fields: vec![&f],
                ..Default::default()
            }
            .is_empty()
        );
        assert!(
            !Changes {
                signatures: vec![&s],
                ..Default::default()
            }
            .is_empty()
        );
    }
}

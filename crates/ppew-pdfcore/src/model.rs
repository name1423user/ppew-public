//! 編集用の文書モデル（PD-M3-1a、B-3: ppew-pdfcore が持ち主）。型と不変条件の検査だけ。
//! 読み込み（既存の注釈・フォームを `Model` に読む）は 3a、操作と元に戻すは 1b。
//!
//! 追記保存のため、各要素は元の PDF のオブジェクト番号（新規は `None`）と変更の印を持つ。
//! 注釈の中身は `save::Annotation` をそのまま使う（二重に定義しない）。

use lopdf::ObjectId;

use crate::save::Annotation;

/// 名前の長さの上限（バイト）。
pub const MAX_NAME_LEN: usize = 256;
/// 値・メモの長さの上限（バイト）。
pub const MAX_VALUE_LEN: usize = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelError {
    /// 矩形・サイズに NaN か無限大がある。
    NotFinite,
    /// ページ番号が範囲外（`page` は指定、`count` はページ数）。
    PageOutOfRange { page: usize, count: usize },
    /// 名前が空、または上限超え。
    BadName,
    /// 値が上限超え。
    TooLong,
    /// 回転は 0・90・180・270 のみ。
    BadRotation(i32),
    /// 太さ（0 より大きく 1000 まで）・透明度（0〜1）が範囲外。
    OutOfRange,
}

impl std::fmt::Display for ModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFinite => write!(f, "座標が有限の数ではありません"),
            Self::PageOutOfRange { page, count } => {
                write!(f, "ページ番号 {page} は範囲外です（全 {count} ページ）")
            }
            Self::BadName => write!(f, "名前が空か長すぎます"),
            Self::TooLong => write!(f, "値が長すぎます"),
            Self::BadRotation(r) => write!(f, "回転 {r} は使えません"),
            Self::OutOfRange => write!(f, "太さまたは透明度が範囲外です"),
        }
    }
}

impl std::error::Error for ModelError {}

/// 変更の印。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Unchanged,
    Modified,
    New,
    Deleted,
}

/// 元の PDF のオブジェクト番号と変更の印を持つ要素。
#[derive(Debug, Clone, PartialEq)]
pub struct Entry<T> {
    /// 元の PDF のオブジェクト番号。新規は `None`。
    pub id: Option<ObjectId>,
    pub change: Change,
    pub value: T,
}

impl<T> Entry<T> {
    /// 新規の要素。
    pub fn new(value: T) -> Self {
        Self {
            id: None,
            change: Change::New,
            value,
        }
    }

    /// 元の PDF にある要素（変更なし）。
    pub fn existing(id: ObjectId, value: T) -> Self {
        Self {
            id: Some(id),
            change: Change::Unchanged,
            value,
        }
    }

    /// 変更の印を付ける。新規のままなら新規、削除済みも変えない。
    pub fn mark_modified(&mut self) {
        if self.change == Change::Unchanged {
            self.change = Change::Modified;
        }
    }

    /// 削除の印。新規で保存前なら呼び出し側が取り除く（`discard_now` が true）。
    /// 戻り値: 保存に何も書かなくてよい（元に無い）なら true。
    pub fn mark_deleted(&mut self) -> bool {
        let discard_now = self.id.is_none();
        self.change = Change::Deleted;
        discard_now
    }
}

/// ページ。サイズは 1/72 インチ。
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub index: usize,
    /// 0・90・180・270。
    pub rotation: i32,
    pub width: f32,
    pub height: f32,
}

impl Page {
    pub fn new(index: usize, rotation: i32, width: f32, height: f32) -> Result<Self, ModelError> {
        if !matches!(rotation, 0 | 90 | 180 | 270) {
            return Err(ModelError::BadRotation(rotation));
        }
        if !(width.is_finite() && height.is_finite()) {
            return Err(ModelError::NotFinite);
        }
        Ok(Self {
            index,
            rotation,
            width,
            height,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Check,
    Radio,
    Choice,
    Button,
}

/// フォームの欄（AcroForm の末端の欄）。
#[derive(Debug, Clone, PartialEq)]
pub struct FormField {
    pub kind: FieldKind,
    /// 完全修飾名。
    pub name: String,
    pub value: String,
    pub page: usize,
    /// `[x1, y1, x2, y2]`。
    pub rect: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureState {
    /// 署名の欄だけで、まだ署名していない。
    Unsigned,
    /// 署名済み。
    Signed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SignatureField {
    pub name: String,
    pub page: usize,
    pub rect: [f32; 4],
    pub state: SignatureState,
}

/// 編集用の文書。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Model {
    pub pages: Vec<Page>,
    pub annotations: Vec<Entry<Annotation>>,
    pub fields: Vec<Entry<FormField>>,
    pub signatures: Vec<Entry<SignatureField>>,
}

pub(crate) fn check_rect(rect: &[f32; 4]) -> Result<(), ModelError> {
    if rect.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(ModelError::NotFinite)
    }
}

/// 太さ（0 より大きく 1000 まで）と透明度（0〜1）。NaN は `NotFinite`。
pub(crate) fn check_style(s: &crate::save::ShapeStyle) -> Result<(), ModelError> {
    if !(s.width.is_finite() && s.opacity.is_finite()) {
        return Err(ModelError::NotFinite);
    }
    if s.width > 0.0 && s.width <= 1000.0 && (0.0..=1.0).contains(&s.opacity) {
        Ok(())
    } else {
        Err(ModelError::OutOfRange)
    }
}

pub(crate) fn check_name(name: &str) -> Result<(), ModelError> {
    if name.is_empty() || name.len() > MAX_NAME_LEN {
        Err(ModelError::BadName)
    } else {
        Ok(())
    }
}

pub(crate) fn check_len(s: &str) -> Result<(), ModelError> {
    if s.len() > MAX_VALUE_LEN {
        Err(ModelError::TooLong)
    } else {
        Ok(())
    }
}

impl Model {
    /// ページ数だけ決めた空のモデル（ページは `pages` に入れる）。
    // mutants: equivalent — `empty` は定義が `Self::default()` なので Default::default() への置換と同一
    pub fn empty() -> Self {
        Self::default()
    }

    fn check_page(&self, page: usize) -> Result<(), ModelError> {
        let count = self.pages.len();
        if page < count {
            Ok(())
        } else {
            Err(ModelError::PageOutOfRange { page, count })
        }
    }

    /// 検査して新規の注釈を足す。
    pub fn add_annotation(&mut self, a: Annotation) -> Result<(), ModelError> {
        self.check_page(a.page)?;
        check_rect(&a.rect)?;
        check_len(&a.contents)?;
        if !a.color.iter().all(|v| v.is_finite()) {
            return Err(ModelError::NotFinite);
        }
        if let Some(s) = &a.style {
            check_style(s)?;
        }
        self.annotations.push(Entry::new(a));
        Ok(())
    }

    /// 検査して新規のフォームの欄を足す。
    pub fn add_field(&mut self, f: FormField) -> Result<(), ModelError> {
        self.check_page(f.page)?;
        check_rect(&f.rect)?;
        check_name(&f.name)?;
        check_len(&f.value)?;
        self.fields.push(Entry::new(f));
        Ok(())
    }

    /// 検査して新規の署名欄を足す。
    pub fn add_signature(&mut self, s: SignatureField) -> Result<(), ModelError> {
        self.check_page(s.page)?;
        check_rect(&s.rect)?;
        check_name(&s.name)?;
        self.signatures.push(Entry::new(s));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::save::AnnotationKind;

    fn model(pages: usize) -> Model {
        let mut m = Model::empty();
        for i in 0..pages {
            m.pages.push(Page::new(i, 0, 612.0, 792.0).unwrap());
        }
        m
    }

    fn ann(page: usize) -> Annotation {
        Annotation {
            kind: AnnotationKind::Note,
            page,
            rect: [1.0, 2.0, 3.0, 4.0],
            contents: "x".into(),
            color: [1.0, 1.0, 0.0],
            ..Default::default()
        }
    }

    fn field(name: &str, page: usize) -> FormField {
        FormField {
            kind: FieldKind::Text,
            name: name.into(),
            value: String::new(),
            page,
            rect: [0.0; 4],
        }
    }

    #[test]
    fn page_boundary() {
        let mut m = model(2);
        assert!(m.add_annotation(ann(1)).is_ok());
        assert_eq!(
            m.add_annotation(ann(2)),
            Err(ModelError::PageOutOfRange { page: 2, count: 2 })
        );
        assert!(model(0).add_annotation(ann(0)).is_err());
    }

    #[test]
    fn name_boundary() {
        let mut m = model(1);
        assert!(m.add_field(field(&"a".repeat(MAX_NAME_LEN), 0)).is_ok());
        assert_eq!(
            m.add_field(field(&"a".repeat(MAX_NAME_LEN + 1), 0)),
            Err(ModelError::BadName)
        );
        assert_eq!(m.add_field(field("", 0)), Err(ModelError::BadName));
    }

    #[test]
    fn value_boundary() {
        let mut m = model(1);
        let mut f = field("f", 0);
        f.value = "a".repeat(MAX_VALUE_LEN);
        assert!(m.add_field(f.clone()).is_ok());
        f.value.push('a');
        assert_eq!(m.add_field(f), Err(ModelError::TooLong));
        let mut a = ann(0);
        a.contents = "a".repeat(MAX_VALUE_LEN + 1);
        assert_eq!(m.add_annotation(a), Err(ModelError::TooLong));
    }

    #[test]
    fn rect_must_be_finite() {
        let mut m = model(1);
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut a = ann(0);
            a.rect[3] = bad;
            assert_eq!(m.add_annotation(a), Err(ModelError::NotFinite));
            let mut f = field("f", 0);
            f.rect[0] = bad;
            assert_eq!(m.add_field(f), Err(ModelError::NotFinite));
            let s = SignatureField {
                name: "s".into(),
                page: 0,
                rect: [bad, 0.0, 0.0, 0.0],
                state: SignatureState::Unsigned,
            };
            assert_eq!(m.add_signature(s), Err(ModelError::NotFinite));
        }
        assert!(m.annotations.is_empty() && m.fields.is_empty() && m.signatures.is_empty());
    }

    #[test]
    fn page_rotation_and_size() {
        for r in [0, 90, 180, 270] {
            assert!(Page::new(0, r, 1.0, 1.0).is_ok());
        }
        assert_eq!(Page::new(0, 45, 1.0, 1.0), Err(ModelError::BadRotation(45)));
        assert_eq!(Page::new(0, 0, f32::NAN, 1.0), Err(ModelError::NotFinite));
    }

    #[test]
    fn annotation_roundtrip_and_marks() {
        let mut m = model(1);
        let a = ann(0);
        m.add_annotation(a.clone()).unwrap();
        let e = &m.annotations[0];
        assert_eq!((e.id, e.change), (None, Change::New));
        assert_eq!(e.value, a); // 既存の save::Annotation と同じ値

        let mut ex = Entry::existing((5, 0), a.clone());
        assert_eq!(ex.change, Change::Unchanged);
        ex.mark_modified();
        assert_eq!(ex.change, Change::Modified);
        assert!(!ex.mark_deleted());
        ex.mark_modified();
        assert_eq!(ex.change, Change::Deleted);

        let mut n = Entry::new(a);
        n.mark_modified();
        assert_eq!(n.change, Change::New);
        assert!(n.mark_deleted());
    }

    #[test]
    fn signature_ok() {
        let mut m = model(1);
        let s = SignatureField {
            name: "Sig1".into(),
            page: 0,
            rect: [0.0, 0.0, 10.0, 10.0],
            state: SignatureState::Signed,
        };
        assert!(m.add_signature(s).is_ok());
        assert_eq!(m.signatures.len(), 1);
    }

    #[test]
    fn limits_and_messages_pinned() {
        assert_eq!(MAX_VALUE_LEN, 1_048_576);
        assert!(check_len(&"a".repeat(MAX_VALUE_LEN)).is_ok());
        assert_eq!(
            check_len(&"a".repeat(MAX_VALUE_LEN + 1)),
            Err(ModelError::TooLong)
        );
        assert_eq!(
            ModelError::PageOutOfRange { page: 3, count: 2 }.to_string(),
            "ページ番号 3 は範囲外です（全 2 ページ）"
        );
        assert_eq!(
            ModelError::NotFinite.to_string(),
            "座標が有限の数ではありません"
        );
        assert_eq!(ModelError::BadName.to_string(), "名前が空か長すぎます");
        assert_eq!(ModelError::TooLong.to_string(), "値が長すぎます");
        assert_eq!(
            ModelError::BadRotation(45).to_string(),
            "回転 45 は使えません"
        );
        assert_eq!(
            ModelError::OutOfRange.to_string(),
            "太さまたは透明度が範囲外です"
        );
    }

    #[test]
    fn check_style_nan_either_side() {
        let s = |w: f32, o: f32| crate::save::ShapeStyle {
            width: w,
            opacity: o,
            fill: None,
            dash: None,
        };
        assert_eq!(check_style(&s(f32::NAN, 1.0)), Err(ModelError::NotFinite));
        assert_eq!(check_style(&s(1.0, f32::NAN)), Err(ModelError::NotFinite));
        assert_eq!(check_style(&s(1.0, 1.0)), Ok(()));
    }

    #[test]
    fn empty_model_is_empty() {
        let m = Model::empty();
        assert!(m.pages.is_empty() && m.annotations.is_empty());
        assert!(m.fields.is_empty() && m.signatures.is_empty());
    }
}

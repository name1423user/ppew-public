//! スライドの追加・複製・削除・並べ替え（PLAN M3-T08、AC-010）と、編集のあと描き直す枚の決まり。
//!
//! 資料の変更はすべて `ppew_core::edit::Op` を作って `History` に渡す。ここはウィンドウなしでテストできる。
//! `Effects` は、`History` の1回分ごとに「スライド一覧のどこが変わったか」を同じ順で覚え、
//! 元に戻す・やり直しのあとで配置済みの絵（サムネイル）を同じように並べ替えるのに使う。

use ppew_core::model::{
    Align, AutoFit, Geometry, Placeholder, Rect, RunProps, Shape, ShapeKind, SourceRef, Transform,
    VerticalAnchor,
};
use std::collections::VecDeque;

use ppew_core::edit::{EditError, Op, UNDO_LIMIT, new_slide_from_layout_op};
use ppew_core::model::{Emu, Presentation, Slide};

/// 新しい資料の「タイトルと本文」のレイアウトの名前（ppew-ooxml の新規保存のひな形と同じ）。
const TITLE_AND_BODY: &str = "タイトルと本文";

/// 選ばずに足すときのレイアウト。今のスライドと同じ。今が何も打つ所の無い白紙で、資料に
/// 「タイトルと本文」があれば（新しい資料の1枚目）そちら。
pub fn default_layout(pres: &Presentation, current: usize) -> Option<usize> {
    let base = pres.slides.get(current)?.layout?;
    if !pres.layouts.get(base)?.placeholders.is_empty() {
        return Some(base);
    }
    let body = pres.layouts.iter().position(|l| l.name == TITLE_AND_BODY);
    Some(body.unwrap_or(base))
}

/// 「追加」の操作と、足したスライドの番号。`current` の次（0枚なら先頭）に入れる。
/// `layout` を選べばそのレイアウト、無ければ今のスライドのレイアウト（.ppt などレイアウトの一覧が
/// 無い資料では、今のスライドの飾りだけを写した空のスライド）。
pub fn add_slide_op(
    pres: &Presentation,
    current: usize,
    layout: Option<usize>,
) -> Result<(Op, usize), EditError> {
    let index = if pres.slides.is_empty() {
        0
    } else {
        (current + 1).min(pres.slides.len())
    };
    let base = pres.slides.get(current);
    let valid = |l: &usize| *l < pres.layouts.len();
    let layout = layout
        .filter(valid)
        .or_else(|| default_layout(pres, current))
        .or_else(|| (base.is_none() && !pres.layouts.is_empty()).then_some(0));
    let op = match layout {
        Some(l) => new_slide_from_layout_op(pres, l, index)?,
        None => Op::InsertSlide {
            index,
            slide: Box::new(new_slide_like(base)),
        },
    };
    Ok((op, index))
}

/// `base` と同じ背景とマスター・レイアウトの飾りを持つ、空のスライド（レイアウトの一覧が無い資料用）。
pub fn new_slide_like(base: Option<&Slide>) -> Slide {
    let Some(base) = base else {
        return Slide::default();
    };
    Slide {
        background: base.background.clone(),
        shapes: base
            .shapes
            .iter()
            .filter(|s| s.inherited)
            .cloned()
            .collect(),
        ..Slide::default()
    }
}

/// 複製。新しい部品として保存されるよう、スライドの `source` だけ空にする
/// （図形の `source` は元の XML を写す手がかりとして残す）。
pub fn duplicate(slide: &Slide) -> Slide {
    Slide {
        source: SourceRef::default(),
        // 保存側が複製のコメントを黙って落とすので、持ち越さない（SL-M8-5c）。
        comments: Default::default(),
        ..slide.clone()
    }
}

/// 一覧で `from` を `to` の行に落としたときの操作。動かないなら `None`。
pub fn move_op(from: usize, to: usize, count: usize) -> Option<Op> {
    (from != to && from < count && to < count).then_some(Op::MoveSlide { from, to })
}

/// 一覧で複数選んだスライドをまとめて消す（後ろから消せば番号がずれない）。`at` は昇順。
pub fn delete_ops(at: &[usize]) -> Vec<Op> {
    at.iter()
        .rev()
        .map(|&index| Op::DeleteSlide { index })
        .collect()
}

/// まとめて複製する。写しは選んだ最後のスライドの次に、同じ順で並ぶ。返す番号は写しの位置。
pub fn duplicate_ops(slides: &[Slide], at: &[usize]) -> (Vec<Op>, Vec<usize>) {
    let after = at.last().map_or(0, |&i| i + 1);
    let copies = at.iter().filter_map(|&i| slides.get(i));
    insert_ops(copies, after)
}

/// `copies` の写しを `after` の位置から順に入れる。返す番号は写しの位置。
pub fn insert_ops<'a>(
    copies: impl IntoIterator<Item = &'a Slide>,
    after: usize,
) -> (Vec<Op>, Vec<usize>) {
    copies
        .into_iter()
        .enumerate()
        .map(|(n, s)| {
            let index = after + n;
            let slide = Box::new(duplicate(s));
            (Op::InsertSlide { index, slide }, index)
        })
        .unzip()
}

/// 選んだスライド（昇順）の1枚 `from` をつかんで `to` の行に落とす。選んだ分はまとまって動き、
/// 下へ落とせば `to` の後ろ、上なら前に入る。返す番号は動いた後の位置。動かないなら `None`。
pub fn move_many_ops(
    count: usize,
    at: &[usize],
    from: usize,
    to: usize,
) -> Option<(Vec<Op>, Vec<usize>)> {
    if to >= count || at.contains(&to) || at.iter().any(|&i| i >= count) {
        return None;
    }
    let mut order: Vec<usize> = (0..count).filter(|i| !at.contains(i)).collect();
    let pos = order.iter().position(|&i| i == to)? + usize::from(to > from);
    order.splice(pos..pos, at.iter().copied());
    // 今の並び `now` を前から順に `order` に合わせる
    let mut now: Vec<usize> = (0..count).collect();
    let mut ops = Vec::new();
    for (i, want) in order.iter().enumerate() {
        let j = now.iter().position(|x| x == want)?;
        if j != i {
            let x = now.remove(j);
            now.insert(i, x);
            ops.push(Op::MoveSlide { from: j, to: i });
        }
    }
    (!ops.is_empty()).then(|| (ops, (pos..pos + at.len()).collect()))
}

/// 削除した後に見るスライド（同じ位置、最後を消したら1つ前）。
/// 「新しい資料を作る」の中身: 16:9 の表紙1枚（空のタイトルとサブタイトルの枠）。
pub fn blank_deck() -> Presentation {
    Presentation {
        slide_size: (Emu(12_192_000), Emu(6_858_000)),
        slides: vec![Slide {
            shapes: vec![
                title_box(2, "タイトル", "ctrTitle", None, 1_122_363, 2_387_600, 4400),
                title_box(
                    3,
                    "サブタイトル",
                    "subTitle",
                    Some(1),
                    3_602_038,
                    1_655_762,
                    2400,
                ),
            ],
            ..Slide::default()
        }],
        ..Presentation::default()
    }
}

/// 表紙の空の枠。位置は PowerPoint の 16:9 の表紙と同じ。
fn title_box(
    id: u32,
    name: &str,
    kind: &str,
    idx: Option<u32>,
    y: i64,
    height: i64,
    size: u32,
) -> Shape {
    let props = RunProps {
        size,
        ..RunProps::default()
    };
    let mut text = crate::insert::body(VerticalAnchor::Middle, AutoFit::None, &props);
    for p in &mut text.paragraphs {
        p.align = Align::Center;
    }
    Shape {
        id,
        name: format!("{name} {id}"),
        transform: Transform {
            rect: Rect {
                x: Emu(1_524_000),
                y: Emu(y),
                width: Emu(9_144_000),
                height: Emu(height),
            },
            ..Transform::default()
        },
        kind: ShapeKind::Geometry(Geometry {
            preset: Some("rect".into()),
            text: Some(text),
            ..Geometry::default()
        }),
        source: SourceRef::default(),
        inherited: false,
        hyperlink: None,
        placeholder: Some(Placeholder {
            kind: kind.into(),
            idx,
        }),
    }
}

/// 画面に出すレイアウトの名前。PowerPoint が英語で持つ標準の名前は日本語にする（ファイルは変えない）。
pub fn layout_label(name: &str, index: usize) -> String {
    let ja = match name {
        "" => return format!("レイアウト {}", index + 1),
        "Title Slide" => "タイトル スライド",
        "Title and Content" => "タイトルとコンテンツ",
        "Section Header" => "セクション見出し",
        "Two Content" => "2つのコンテンツ",
        "Comparison" => "比較",
        "Title Only" => "タイトルのみ",
        "Blank" => "白紙",
        "Content with Caption" => "タイトル付きのコンテンツ",
        "Picture with Caption" => "タイトル付きの図",
        other => other,
    };
    ja.to_string()
}

/// 選べるスライドの大きさ（PowerPoint の同じ名前の大きさ。A4 は紙そのものより一回り小さい）。
pub const SLIDE_SIZES: [(&str, (Emu, Emu)); 4] = [
    ("16:9", (Emu(12_192_000), Emu(6_858_000))),
    ("4:3", (Emu(9_144_000), Emu(6_858_000))),
    ("16:10", (Emu(9_144_000), Emu(5_715_000))),
    ("A4", (Emu(9_906_000), Emu(6_858_000))),
];

/// スライドの大きさを `SLIDE_SIZES` の `choice` 番目にする操作。今と同じ・無い番号なら `None`。
pub fn slide_size_op(pres: &Presentation, choice: usize) -> Option<Op> {
    let (_, size) = *SLIDE_SIZES.get(choice)?;
    (pres.slide_size != size).then_some(Op::SetSlideSize { size })
}

pub fn after_delete(index: usize, remaining: usize) -> usize {
    index.min(remaining.saturating_sub(1))
}

/// スライド一覧の右クリックメニューの1行（PLAN M5-T01）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuItem {
    /// 新しいスライド（`None` は今のスライドと同じレイアウト）。
    New(Option<usize>),
    Duplicate,
    Delete,
}

/// 右クリックメニューで押したキーの結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKey {
    /// 選ぶ行が動いた・何もしない。
    Stay,
    Close,
    Run(MenuItem),
}

/// スライド一覧の右クリックメニュー。開いたときの位置（ウィンドウの座標）と、キーで選んでいる行。
#[derive(Clone, Debug, PartialEq)]
pub struct SlideMenu {
    pub at: (f32, f32),
    pub items: Vec<MenuItem>,
    pub selected: usize,
}

impl SlideMenu {
    /// `layouts` 個のレイアウトがある資料で開く。レイアウトが無ければ「新しいスライド」は1行。
    /// スライドが無ければ複製・削除は出さない。
    pub fn new(at: (f32, f32), layouts: usize, slides: usize) -> Self {
        let mut items: Vec<MenuItem> = if layouts == 0 {
            vec![MenuItem::New(None)]
        } else {
            (0..layouts).map(|l| MenuItem::New(Some(l))).collect()
        };
        if slides > 0 {
            items.extend([MenuItem::Duplicate, MenuItem::Delete]);
        }
        Self {
            at,
            items,
            selected: 0,
        }
    }

    /// ↑↓ で選ぶ（端で回る）、Home / End、Enter / Space で実行、Esc で閉じる。
    pub fn key(&mut self, key: &str) -> MenuKey {
        let n = self.items.len();
        match key {
            "escape" => return MenuKey::Close,
            "enter" | "space" => {
                return self
                    .items
                    .get(self.selected)
                    .map_or(MenuKey::Close, |&i| MenuKey::Run(i));
            }
            _ if n == 0 => {}
            "down" => self.selected = (self.selected + 1) % n,
            "up" => self.selected = (self.selected + n - 1) % n,
            "home" => self.selected = 0,
            "end" => self.selected = n - 1,
            _ => {}
        }
        MenuKey::Stay
    }
}

/// スライド一覧への影響（前向き）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Insert(usize),
    Remove(usize),
    Move(usize, usize),
    /// 中身が変わった（描き直す）。
    Dirty(usize),
    /// ノートだけが変わった（スライドの絵は描き直さない。M7-T03）。
    Notes(usize),
    /// 全部の中身が変わった（スライドの大きさ。D-164）。
    All,
}

impl Effect {
    pub fn of(op: &Op) -> Effect {
        match op {
            Op::InsertSlide { index, .. } => Effect::Insert(*index),
            Op::DeleteSlide { index } => Effect::Remove(*index),
            Op::MoveSlide { from, to } => Effect::Move(*from, *to),
            Op::SetSlideSize { .. } | Op::ReplacePresentation { .. } => Effect::All,
            Op::SetSlideBackground { index, .. }
            | Op::SetSlideLayout { index, .. }
            | Op::ReplaceSlide { index, .. }
            | Op::SetTransition { slide: index, .. }
            | Op::SetAnimation { slide: index, .. } => Effect::Dirty(*index),
            Op::SetNotes { slide, .. } => Effect::Notes(*slide),
            // コメントの印はスライド上に出るので描き直す（専用の扱いは M8-T03 で決める）。
            Op::InsertComment { slide, .. }
            | Op::DeleteComment { slide, .. }
            | Op::SetCommentResolved { slide, .. }
            | Op::InsertCommentReply { slide, .. }
            | Op::DeleteCommentReply { slide, .. } => Effect::Dirty(*slide),
            Op::SetTransform { shape, .. }
            | Op::ReplaceShape { shape, .. }
            | Op::DeleteShape { shape }
            | Op::MoveShape { shape, .. }
            | Op::ReplaceTable { shape, .. }
            | Op::SetChartOptions { shape, .. }
            | Op::SetChartValue { shape, .. }
            | Op::SetChartXValue { shape, .. } => Effect::Dirty(shape.slide),
            Op::InsertShape { at, .. } => Effect::Dirty(at.slide),
            Op::InsertText { target, .. }
            | Op::DeleteText { target, .. }
            | Op::ReplaceParagraph { target, .. }
            | Op::ReplaceTextBody { target, .. } => {
                if target.is_notes() {
                    Effect::Notes(target.shape.slide)
                } else {
                    Effect::Dirty(target.shape.slide)
                }
            }
        }
    }

    fn inverse(self) -> Effect {
        match self {
            Effect::Insert(i) => Effect::Remove(i),
            Effect::Remove(i) => Effect::Insert(i),
            Effect::Move(a, b) => Effect::Move(b, a),
            Effect::Dirty(i) => Effect::Dirty(i),
            Effect::Notes(i) => Effect::Notes(i),
            Effect::All => Effect::All,
        }
    }

    /// 一覧 `v` に同じ変化を起こす。足した枠は `new()`、変わった枠には `dirty` を呼ぶ。範囲外は無視する。
    pub fn apply_to<T>(
        self,
        v: &mut Vec<T>,
        new: impl FnOnce() -> T,
        mut dirty: impl FnMut(&mut T),
    ) {
        match self {
            Effect::Insert(i) if i <= v.len() => v.insert(i, new()),
            Effect::Remove(i) if i < v.len() => {
                v.remove(i);
            }
            Effect::Move(a, b) if a < v.len() && b < v.len() => {
                let x = v.remove(a);
                v.insert(b, x);
            }
            Effect::Dirty(i) => {
                if let Some(x) = v.get_mut(i) {
                    dirty(x);
                }
            }
            Effect::All => v.iter_mut().for_each(dirty),
            _ => {}
        }
    }
}

/// `History` と同じ規則（200回・新しい編集でやり直しを捨てる）で、1回分ごとの影響を覚える。
/// 呼び出し側は `History` が成功したときだけ同じ名前の関数を呼ぶ。
#[derive(Debug, Default)]
pub struct Effects {
    undo: VecDeque<Vec<Effect>>,
    redo: Vec<Vec<Effect>>,
}

impl Effects {
    /// 適用した1回分（空なら `History` も記録しないので何もしない）。適用する順の影響を返す。
    pub fn applied(&mut self, ops: &[Op]) -> Vec<Effect> {
        let e: Vec<Effect> = ops.iter().map(Effect::of).collect();
        if !e.is_empty() {
            self.undo.push_back(e.clone());
            if self.undo.len() > UNDO_LIMIT {
                self.undo.pop_front();
            }
            self.redo.clear();
        }
        e
    }

    /// 直前の1回分に足した（`History::apply_merged` と同じ規則。直前が無い・やり直しが残っているなら新しい1回分）。
    pub fn merged(&mut self, ops: &[Op]) -> Vec<Effect> {
        if !self.redo.is_empty() || self.undo.is_empty() {
            return self.applied(ops);
        }
        let e: Vec<Effect> = ops.iter().map(Effect::of).collect();
        if let Some(last) = self.undo.back_mut() {
            last.extend(e.iter().copied());
        }
        e
    }

    /// 元に戻した。起きた影響を順に返す。
    pub fn undone(&mut self) -> Vec<Effect> {
        let Some(e) = self.undo.pop_back() else {
            return Vec::new();
        };
        let out = e.iter().rev().map(|x| x.inverse()).collect();
        self.redo.push(e);
        out
    }

    /// やり直した。
    pub fn redone(&mut self) -> Vec<Effect> {
        let Some(e) = self.redo.pop() else {
            return Vec::new();
        };
        self.undo.push_back(e.clone());
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::edit::{History, ShapeAddr};
    use ppew_core::model::{Color, Emu, Fill, LayoutInfo, Shape, ShapeKind, Transform};

    fn shape(inherited: bool) -> Shape {
        Shape {
            id: 1,
            name: String::new(),
            transform: Transform::default(),
            kind: ShapeKind::Unsupported { fallback: None },
            source: SourceRef {
                part: "/ppt/slides/slide1.xml".into(),
                path: vec![0],
            },
            inherited,
            hyperlink: None,
            placeholder: None,
        }
    }

    fn pres(n: usize) -> Presentation {
        Presentation {
            slide_size: (Emu(100), Emu(100)),
            slides: (0..n)
                .map(|i| Slide {
                    source: SourceRef {
                        part: format!("/ppt/slides/slide{}.xml", i + 1),
                        path: Vec::new(),
                    },
                    shapes: vec![shape(true), shape(false)],
                    background: Some(Fill::Solid(Color::WHITE)),
                    hidden: i == 4,
                    ..Default::default()
                })
                .collect(),
            fonts_used: Vec::new(),
            layouts: Vec::new(),
            ..Presentation::default()
        }
    }

    #[test]
    fn slide_context_menu_items_and_keys() {
        // レイアウトが無い資料: 新しいスライド・複製・削除
        let mut m = SlideMenu::new((10.0, 20.0), 0, 5);
        assert_eq!(
            m.items,
            [MenuItem::New(None), MenuItem::Duplicate, MenuItem::Delete]
        );
        assert_eq!(m.key("enter"), MenuKey::Run(MenuItem::New(None)));
        assert_eq!(m.key("down"), MenuKey::Stay);
        assert_eq!(m.key("space"), MenuKey::Run(MenuItem::Duplicate));
        m.key("down");
        m.key("down");
        assert_eq!(m.selected, 0, "端で回る");
        m.key("up");
        assert_eq!(m.key("enter"), MenuKey::Run(MenuItem::Delete));
        m.key("home");
        assert_eq!(m.selected, 0);
        m.key("end");
        assert_eq!(m.selected, 2);
        assert_eq!(m.key("a"), MenuKey::Stay);
        assert_eq!(m.key("escape"), MenuKey::Close);
        // レイアウトを選んで追加。0枚なら複製・削除は無い
        let m = SlideMenu::new((0.0, 0.0), 2, 0);
        assert_eq!(m.items, [MenuItem::New(Some(0)), MenuItem::New(Some(1))]);
        let mut empty = SlideMenu {
            items: Vec::new(),
            ..m
        };
        assert_eq!(empty.key("down"), MenuKey::Stay);
        assert_eq!(empty.key("enter"), MenuKey::Close);
    }

    /// メニューの項目を実際の操作に通して、5枚の資料で追加・複製・削除が揃うか（AC-010）。
    #[test]
    fn slide_context_menu_runs_slide_ops() -> Result<(), EditError> {
        let mut p = pres(5);
        p.layouts.push(LayoutInfo {
            name: "白紙".into(),
            part: String::new(),
            background: None,
            decor: Vec::new(),
            placeholders: Vec::new(),
        });
        let mut h = History::new();
        let m = SlideMenu::new((0.0, 0.0), p.layouts.len(), p.slides.len());
        for item in m.items {
            let op = match item {
                MenuItem::New(l) => add_slide_op(&p, 1, l)?.0,
                MenuItem::Duplicate => Op::InsertSlide {
                    index: 2,
                    slide: Box::new(duplicate(&p.slides[1])),
                },
                MenuItem::Delete => Op::DeleteSlide { index: 0 },
            };
            h.apply(&mut p, op)?;
        }
        assert_eq!(p.slides.len(), 6);
        assert_eq!(p.slides[0].source.part, "/ppt/slides/slide2.xml");
        assert!(p.slides[1].source.part.is_empty() && p.slides[1].layout.is_none());
        assert_eq!(p.slides[2].layout, Some(0));
        Ok(())
    }

    #[test]
    fn slide_ops_duplicate_drops_comments() {
        let mut s = Slide::default();
        s.comments.push(Default::default());
        assert!(duplicate(&s).comments.is_empty());
    }

    #[test]
    fn slide_ops_new_slide_keeps_layout_decor_only() {
        let p = pres(5);
        let s = new_slide_like(p.slides.get(4));
        assert_eq!(s.shapes.len(), 1);
        assert!(s.shapes[0].inherited);
        assert_eq!(s.background, p.slides[4].background);
        assert!(!s.hidden && s.source.part.is_empty());
        assert_eq!(new_slide_like(None), Slide::default());
        let d = duplicate(&p.slides[1]);
        assert!(d.source.part.is_empty());
        assert_eq!(d.shapes, p.slides[1].shapes);
    }

    #[test]
    fn slide_ops_add_uses_layout() -> Result<(), EditError> {
        let mut p = pres(2);
        // レイアウトが無い資料: 今のスライドの飾りだけ
        let (op, i) = add_slide_op(&p, 1, None)?;
        assert_eq!(i, 2);
        assert!(matches!(&op, Op::InsertSlide { slide, .. } if slide.shapes.len() == 1));
        p.layouts = (0..2)
            .map(|n| LayoutInfo {
                name: format!("L{n}"),
                part: String::new(),
                background: None,
                decor: Vec::new(),
                placeholders: Vec::new(),
            })
            .collect();
        p.slides[0].layout = Some(1);
        // 選ばなければ今のスライドのレイアウト、選べばそれ
        let (op, i) = add_slide_op(&p, 0, None)?;
        assert_eq!(i, 1);
        assert!(matches!(&op, Op::InsertSlide { slide, .. } if slide.layout == Some(1)));
        let (op, _) = add_slide_op(&p, 0, Some(0))?;
        assert!(matches!(&op, Op::InsertSlide { slide, .. } if slide.layout == Some(0)));
        assert!(add_slide_op(&p, 0, Some(9)).is_ok_and(
            |(op, _)| matches!(&op, Op::InsertSlide { slide, .. } if slide.layout == Some(1))
        ));
        // 0枚: 先頭に、最初のレイアウトで
        p.slides.clear();
        let (op, i) = add_slide_op(&p, 0, None)?;
        assert_eq!(i, 0);
        assert!(matches!(&op, Op::InsertSlide { slide, .. } if slide.layout == Some(0)));
        let mut h = History::new();
        h.apply(&mut p, op)?;
        assert_eq!(p.slides.len(), 1);
        Ok(())
    }

    #[test]
    fn slide_ops_move_and_delete_positions() {
        assert_eq!(move_op(0, 3, 5), Some(Op::MoveSlide { from: 0, to: 3 }));
        assert_eq!(move_op(2, 2, 5), None);
        assert_eq!(move_op(0, 5, 5), None);
        assert_eq!(after_delete(4, 4), 3);
        assert_eq!(after_delete(1, 4), 1);
        assert_eq!(after_delete(0, 0), 0);
    }

    /// 5枚で 追加・複製・削除・並べ替え をして、配置済みの一覧が資料と同じ順に揃い続けるか。
    #[test]
    fn slide_ops_effects_follow_history() -> Result<(), EditError> {
        let mut p = pres(5);
        let orig = p.clone();
        let mut h = History::new();
        let mut fx = Effects::default();
        // 配置済みの絵の代わりに部品名を並べる（足した枠は空）。
        let mut thumbs: Vec<String> = p.slides.iter().map(|s| s.source.part.clone()).collect();
        let check = |p: &Presentation, t: &[String]| {
            let parts: Vec<&str> = p.slides.iter().map(|s| s.source.part.as_str()).collect();
            assert_eq!(parts, t.iter().map(String::as_str).collect::<Vec<_>>());
        };
        let run = |ops: Vec<Op>,
                   p: &mut Presentation,
                   h: &mut History,
                   fx: &mut Effects,
                   t: &mut Vec<String>|
         -> Result<(), EditError> {
            h.apply_group(p, ops.clone())?;
            for e in fx.applied(&ops) {
                e.apply_to(t, String::new, |_| {});
            }
            Ok(())
        };
        let added = new_slide_like(p.slides.get(1));
        run(
            vec![Op::InsertSlide {
                index: 2,
                slide: Box::new(added),
            }],
            &mut p,
            &mut h,
            &mut fx,
            &mut thumbs,
        )?;
        let dup = duplicate(&p.slides[0]);
        run(
            vec![Op::InsertSlide {
                index: 1,
                slide: Box::new(dup),
            }],
            &mut p,
            &mut h,
            &mut fx,
            &mut thumbs,
        )?;
        run(
            vec![Op::DeleteSlide { index: 4 }],
            &mut p,
            &mut h,
            &mut fx,
            &mut thumbs,
        )?;
        let mv = move_op(5, 0, p.slides.len()).into_iter().collect();
        run(mv, &mut p, &mut h, &mut fx, &mut thumbs)?;
        let dirty = vec![Op::SetTransform {
            shape: ShapeAddr::top(0, 1),
            transform: Transform::default(),
        }];
        run(dirty, &mut p, &mut h, &mut fx, &mut thumbs)?;
        assert_eq!(p.slides.len(), 6);
        check(&p, &thumbs);
        // 元に戻す（中身を「戻した」印に変える）
        let mut redone = 0;
        while h.undo(&mut p)? {
            for e in fx.undone() {
                e.apply_to(&mut thumbs, || "?".into(), |_| {});
            }
            redone += 1;
        }
        assert_eq!(redone, 5);
        assert_eq!(p, orig);
        // 削除を戻した枠は描き直しが要る（"?"）。部品名で揃うのは消していない枠。
        let mut want = orig_parts(&orig);
        want[2] = "?".into();
        assert_eq!(thumbs, want);
        while h.redo(&mut p)? {
            for e in fx.redone() {
                e.apply_to(&mut thumbs, String::new, |_| {});
            }
        }
        assert_eq!(p.slides.len(), 6);
        assert_eq!(thumbs.len(), 6);
        Ok(())
    }

    fn orig_parts(p: &Presentation) -> Vec<String> {
        p.slides.iter().map(|s| s.source.part.clone()).collect()
    }

    #[test]
    fn slide_ops_effects_limit_and_redo_cleared() {
        let mut fx = Effects::default();
        let op = Op::MoveSlide { from: 0, to: 1 };
        for _ in 0..UNDO_LIMIT + 5 {
            fx.applied(std::slice::from_ref(&op));
        }
        assert!(fx.applied(&[]).is_empty());
        let mut n = 0;
        while !fx.undone().is_empty() {
            n += 1;
        }
        assert_eq!(n, UNDO_LIMIT);
        assert_eq!(fx.redone(), vec![Effect::Move(0, 1)]);
        fx.applied(std::slice::from_ref(&op));
        assert!(fx.redone().is_empty());
        let mut v = vec![1, 2, 3];
        Effect::Dirty(1).apply_to(&mut v, || 0, |x| *x = 9);
        Effect::Remove(7).apply_to(&mut v, || 0, |_| {});
        Effect::Move(0, 2).apply_to(&mut v, || 0, |_| {});
        assert_eq!(v, vec![9, 3, 1]);
    }

    #[test]
    fn slide_size_choice_redraws_every_slide() -> Result<(), EditError> {
        let mut p = pres(3);
        p.slide_size = SLIDE_SIZES[0].1;
        assert_eq!(slide_size_op(&p, 0), None);
        assert_eq!(slide_size_op(&p, SLIDE_SIZES.len()), None);
        let op = slide_size_op(&p, 1).unwrap();
        let (mut h, mut fx) = (History::new(), Effects::default());
        h.apply(&mut p, op.clone())?;
        assert_eq!(p.slide_size, SLIDE_SIZES[1].1);
        let mut dirty = vec![0; 3];
        for e in fx.applied(&[op]) {
            e.apply_to(&mut dirty, || 0, |x| *x += 1);
        }
        h.undo(&mut p)?;
        assert_eq!(p.slide_size, SLIDE_SIZES[0].1);
        for e in fx.undone() {
            e.apply_to(&mut dirty, || 0, |x| *x += 1);
        }
        assert_eq!(dirty, [2, 2, 2]);
        Ok(())
    }

    #[test]
    fn slide_ops_layout_and_background_mark_slide_dirty() -> Result<(), EditError> {
        let mut p = pres(3);
        p.layouts.push(LayoutInfo {
            name: "L".into(),
            part: String::new(),
            background: None,
            decor: Vec::new(),
            placeholders: Vec::new(),
        });
        let ops = [
            Op::SetSlideLayout {
                index: 2,
                layout: 0,
            },
            Op::SetSlideBackground {
                index: 1,
                fill: None,
            },
        ];
        let mut h = History::new();
        let mut fx = Effects::default();
        h.apply_group(&mut p, ops.to_vec())?;
        assert_eq!(fx.applied(&ops), [Effect::Dirty(2), Effect::Dirty(1)]);
        // 逆操作（スライドの置き換え）も同じスライドを描き直す
        assert!(h.undo(&mut p)?);
        assert_eq!(fx.undone(), [Effect::Dirty(1), Effect::Dirty(2)]);
        let back = Op::ReplaceSlide {
            index: 0,
            slide: Box::default(),
        };
        assert_eq!(Effect::of(&back), Effect::Dirty(0));
        Ok(())
    }

    #[test]
    fn many_slides_move_together_and_keep_their_order() {
        // 0..5 の 1 と 3 を選んで、1 をつかんで 4 へ
        let (ops, picked) = move_many_ops(5, &[1, 3], 1, 4).unwrap();
        let mut v = vec![0, 1, 2, 3, 4];
        for op in ops {
            let Op::MoveSlide { from, to } = op else {
                panic!("移動でない");
            };
            let x = v.remove(from);
            v.insert(to, x);
        }
        assert_eq!(v, [0, 2, 4, 1, 3]);
        assert_eq!(picked, [3, 4]);
        // 上へは前に入る。選んだ行の上には落とせない
        assert_eq!(move_many_ops(5, &[1, 3], 3, 0).unwrap().1, [0, 1]);
        assert_eq!(move_many_ops(5, &[1, 3], 1, 3), None);
    }
}

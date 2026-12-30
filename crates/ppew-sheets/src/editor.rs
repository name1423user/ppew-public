//! 編集中の文字の欄（セルと数式の欄）。文字の折り返し・改行・選んだ範囲・カーソルを1つの StyledText で描き、
//! 描いた後の配置（TextLayout）を控えてクリックと IME の点に使う。

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    Bounds, Div, HighlightStyle, Hsla, ParentElement as _, Pixels, Point, Rgba, Styled as _,
    StyledText, TextLayout, canvas, combine_highlights, fill, point, px, size,
};

use crate::sheet_view::EditView;
use crate::theme;

/// 描いた欄の文字の配置と枠（描くまでは None。TextLayout は描く前に読むと落ちるので、描いた後だけ入れる）。
pub(crate) type Slot = Rc<RefCell<Option<(TextLayout, Bounds<Pixels>)>>>;

/// 欄の中身を `el` に足す。`el` は位置の基準（relative か absolute）にすること。
// mutants: untested — GPUI の要素を作るだけ（中身は Book::edit_view でテスト済み）
pub(crate) fn fill_editor(el: Div, v: &EditView, caret: Option<Rgba>, slot: Slot) -> Div {
    let color = |c: Hsla| HighlightStyle {
        color: Some(c),
        ..Default::default()
    };
    let marks = v
        .marks
        .iter()
        .map(|(r, c)| (r.clone(), color(theme::rgb(*c).into())));
    let selection = v.selection.clone().map(|r| {
        let s = HighlightStyle {
            background_color: Some(theme::SELECT_FILL.into()),
            ..Default::default()
        };
        (r, s)
    });
    let text =
        StyledText::new(v.text.clone()).with_highlights(combine_highlights(marks, selection));
    let layout = text.layout().clone();
    let at = v.caret;
    el.child(text).child(
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                if let Some(color) = caret {
                    let origin = layout
                        .position_for_index(at)
                        .unwrap_or_else(|| layout.bounds().origin);
                    window.paint_quad(fill(
                        Bounds::new(origin, size(px(1.), layout.line_height())),
                        color,
                    ));
                }
                slot.replace(Some((layout, bounds)));
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full(),
    )
}

/// 欄の上の点なら Some(その位置に一番近い文字の境目)。
// mutants: untested — GPUI の文字の配置が要る
pub(crate) fn byte_at(slot: &Slot, at: Point<Pixels>) -> Option<usize> {
    let held = slot.borrow();
    let (layout, _) = held.as_ref()?;
    let i = layout.index_for_position(at).unwrap_or_else(|i| i);
    // index_for_position は点を含む文字を返すので、文字の右半分なら次の境目にする。
    let (Some(a), Some(b)) = (layout.position_for_index(i), next(layout, i)) else {
        return Some(i);
    };
    Some(if a.y == b.1.y && at.x > (a.x + b.1.x) / 2. {
        b.0
    } else {
        i
    })
}

// mutants: untested — GPUI の文字の配置が要る
fn next(layout: &TextLayout, i: usize) -> Option<(usize, Point<Pixels>)> {
    let text = layout.text();
    let c = text.get(i..)?.chars().next()?;
    let j = i + c.len_utf8();
    Some((
        j,
        layout
            .position_for_index(j)
            .unwrap_or(point(px(0.), px(0.))),
    ))
}

/// 点が欄の枠の中か。
// mutants: untested — GPUI の文字の配置が要る
pub(crate) fn hit(slot: &Slot, at: Point<Pixels>) -> bool {
    slot.borrow().as_ref().is_some_and(|(_, b)| b.contains(&at))
}

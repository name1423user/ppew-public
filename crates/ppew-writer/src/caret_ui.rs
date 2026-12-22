//! 本文のキャレット・選択の表示とクリックでの位置決め（WR-M3-11b-2b）。位置の計算は `ppew_wml::pagination::CaretMap`。
//! shortcut: ドラッグ中の自動スクロール・ダブルクリックの単語選択・キャレットの点滅は無い。

use gpui::{Context, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Window};
use ppew_core::layout::TextRect;

use crate::page_view::PX_PER_PT;
use crate::{Open, WriterApp};

/// 画面の点（px）→（ページ番号, そのページの左上からの pt）。`pages` は描いたページの [左, 上, 幅, 高さ]。
/// `nearest` はドラッグ中（どのページの上でもなければ一番近いページ）。`scale` は 1pt が何 px か。
pub fn page_point(
    pages: &[[f32; 4]],
    x: f32,
    y: f32,
    scale: f32,
    nearest: bool,
) -> Option<(usize, f32, f32)> {
    let away = |v: f32, from: f32, len: f32| (from - v).max(v - from - len).max(0.0);
    let (i, d, r) = pages
        .iter()
        .enumerate()
        .map(|(i, r)| (i, away(x, r[0], r[2]) + away(y, r[1], r[3]), r))
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    (nearest || d == 0.0).then(|| (i, (x - r[0]) / scale, (y - r[1]) / scale))
}

/// 1ページに重ねる印（単位 pt）。
#[derive(Default, Clone)]
pub struct PageMarks {
    pub selection: Vec<TextRect>,
    pub caret: Option<TextRect>,
}

impl Open {
    /// ページごとの選択の四角とキャレット。組み直しが済んでいないときは何も出さない。
    pub(crate) fn marks(&self) -> Vec<PageMarks> {
        let mut out = vec![PageMarks::default(); self.view.page_count()];
        if self.shown_rev != self.input.rev {
            return out;
        }
        let map = self.view.caret_map(self.input.editor().document());
        if self.input.has_selection() {
            let (from, to) = self.input.selection();
            for (page, r) in map.selection_rects(from, to) {
                if let Some(m) = out.get_mut(page) {
                    m.selection.push(r);
                }
            }
        } else if let Some((page, r)) = map.caret(self.input.head())
            && let Some(m) = out.get_mut(page)
        {
            m.caret = Some(r);
        }
        out
    }

    /// ページの点の位置へキャレットを置く（`extend` は選択を広げる）。置けたら true。
    pub(crate) fn click_at(&mut self, page: usize, x: f32, y: f32, extend: bool) -> bool {
        if self.shown_rev != self.input.rev {
            return false;
        }
        let map = self.view.caret_map(self.input.editor().document());
        let Some(pos) = map.hit(page, x, y) else {
            return false;
        };
        self.input.click(pos, extend);
        true
    }
}

impl WriterApp {
    fn point_in_pages(&self, p: Point<Pixels>, nearest: bool) -> Option<(usize, f32, f32)> {
        let pages: Vec<[f32; 4]> = self
            .page_bounds
            .borrow()
            .iter()
            .map(|b| {
                [
                    f32::from(b.origin.x),
                    f32::from(b.origin.y),
                    f32::from(b.size.width),
                    f32::from(b.size.height),
                ]
            })
            .collect();
        let scale = PX_PER_PT * self.reader.scale();
        page_point(&pages, f32::from(p.x), f32::from(p.y), scale, nearest)
    }

    // mutants: untested — GPUI のマウスの配線（座標は page_point、位置決めは click_at でテスト済み）
    pub(crate) fn body_mouse_down(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 閲覧モードは選べない。入力の帯が開いている間はそちらが優先（Esc・決定で閉じる）。
        if self.reader.on || self.prompt.is_some() {
            return;
        }
        let Some((page, x, y)) = self.point_in_pages(e.position, false) else {
            return;
        };
        window.focus(&self.focus, cx);
        self.palette = None;
        if let Some(b) = self.find.as_mut() {
            b.active = false;
        }
        if let Some(o) = self.open.as_mut() {
            self.dragging = o.click_at(page, x, y, e.modifiers.shift);
        }
        cx.notify();
    }

    // mutants: untested — 同上
    pub(crate) fn body_mouse_move(
        &mut self,
        e: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.dragging {
            return;
        }
        // ウィンドウの外で離したのを取りこぼしたら終える。
        if e.pressed_button != Some(MouseButton::Left) {
            self.dragging = false;
            return;
        }
        let at = self.point_in_pages(e.position, true);
        if let (Some(o), Some((page, x, y))) = (self.open.as_mut(), at)
            && o.click_at(page, x, y, true)
        {
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autosave::Autosave;
    use crate::notices::Notices;
    use crate::text_input::TextInput;
    use ppew_wml::edit::Pos;

    #[test]
    fn page_point_picks_the_page_under_the_pointer() {
        let pages = [[10.0, 20.0, 100.0, 200.0], [10.0, 240.0, 100.0, 200.0]];
        assert_eq!(
            page_point(&pages, 30.0, 260.0, 2.0, false),
            Some((1, 10.0, 10.0))
        );
        // 隙間は押しても何もしない。ドラッグ中は近いページへ。
        assert_eq!(page_point(&pages, 30.0, 225.0, 2.0, false), None);
        assert_eq!(
            page_point(&pages, 30.0, 225.0, 2.0, true).map(|p| p.0),
            Some(0)
        );
        assert_eq!(page_point(&[], 0.0, 0.0, 1.0, true), None);
    }

    #[test]
    fn click_places_caret_and_shift_click_selects() {
        let mut input = TextInput::new_blank();
        input.insert("abcdef\nxyz");
        let mut o = Open::new(Autosave::new_document(), Notices::default(), input);
        let at = |offset| Pos { block: 0, offset };
        let spot = |o: &mut Open, p: Pos| {
            o.input.select(p, p);
            let m = o.marks();
            let r = m[0].caret.expect("キャレット");
            (r.x, r.y + r.height / 2.0)
        };
        let (x2, y2) = spot(&mut o, at(2));
        let (x5, y5) = spot(&mut o, at(5));
        assert!(o.click_at(0, x2, y2, false));
        assert_eq!(o.input.selection(), (at(2), at(2)));
        assert!(o.click_at(0, x5, y5, true));
        assert_eq!(o.input.selection(), (at(2), at(5)));
        let m = o.marks();
        assert!(m[0].caret.is_none());
        assert!((m[0].selection[0].width - (x5 - x2)).abs() < 0.01);
        // 組み直し前は古い配置を使わない。
        o.input.insert("q");
        assert!(o.marks()[0].caret.is_none());
        assert!(!o.click_at(0, x2, y2, false));
    }
}

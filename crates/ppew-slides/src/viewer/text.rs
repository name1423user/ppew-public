//! 文字の編集の画面へのつなぎ込み（M3-T03、AC-005 / AC-006）。
//!
//! 決まり（キー → 操作・カーソル）は `ppew_slides::text_editing` にあり、ここはイベントを渡して
//! カーソル・選択・変換中の文字を描くだけ。文字の配置は ppew-core の `layout_text_box`（描画と同じ）。
//! 日本語入力は GPUI の `EntityInputHandler`。変換中の文字は資料に入れず、カーソルの所に重ねて出す。

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    Bounds, Context, EntityInputHandler, KeyDownEvent, MouseMoveEvent, PathBuilder, Pixels, Rgba,
    UTF16Selection, Window, div, point, prelude::*, px, size,
};
use ppew_core::display_list::{Affine, Point as DPoint};
use ppew_core::edit::{
    EditError, Format, Op, ShapeAddr, TextPos, TextTarget, UNDO_LIMIT, text_body,
};
use ppew_core::layout::{TextBoxLayout, TextRect, invert, layout_text_box, mul, transform_point};
use ppew_core::model::{Align, ShapeKind, TextBody};
use ppew_slides::canvas::paint::{MARGIN, slide_rect};
use ppew_slides::inspector::bounds;
use ppew_slides::slide_ops::Effect;
use ppew_slides::text_editing::{
    self as te, EditCtx, KeyCommand, Move, TextEditor, Toggle, key_command,
};

use super::{Doc, Phase, Viewer};
use crate::theme;

/// カーソルの点滅の間隔（ミリ秒）。
const BLINK_MS: u128 = 530;

/// 配置済みの文字の枠と、枠の座標 → スライドの座標（ポイント）の変換。文字が変わったら作り直す。
pub(super) struct TextGeom {
    pub(super) layout: TextBoxLayout,
    pub(super) to_slide: Affine,
}

/// 中央に重ねて描く、文字の編集の印（枠の座標）。
pub(super) struct TextOverlay {
    /// ノートの文字（ノート欄に描く）。偽なら中央のスライドに描く。
    pub(super) notes: bool,
    to_slide: Affine,
    selection: Vec<TextRect>,
    caret: Option<TextRect>,
}

/// 右パネル・ショートカットからの書式。
#[derive(Clone, Debug)]
pub(super) enum TextAction {
    Set(Format),
    Toggle(Toggle),
    Bullet,
    Align(Align),
    /// 大きさを1pt上げる（真）・下げる。
    Grow(bool),
}

/// 図形を選んでいるときに書式が効く文字: 選んだ図形の本文。表でセルを選んでいれば、その各セル。
pub(super) fn text_targets(doc: &Doc) -> Vec<TextTarget> {
    let shape = |i: usize| ShapeAddr::top(doc.current, i);
    let all: Vec<TextTarget> = match &doc.cells {
        Some((i, r)) if doc.selection.shapes == [*i] => {
            let (r0, c0, r1, c1) = bounds(*r);
            (r0..=r1)
                .flat_map(|r| (c0..=c1).map(move |c| (r, c)))
                .map(|cell| TextTarget {
                    shape: shape(*i),
                    cell: Some(cell),
                })
                .collect()
        }
        _ => doc
            .selection
            .shapes
            .iter()
            .map(|&i| TextTarget {
                shape: shape(i),
                cell: None,
            })
            .collect(),
    };
    all.into_iter()
        .filter(|t| text_body(&doc.presentation, t).is_some_and(|b| !b.paragraphs.is_empty()))
        .collect()
}

/// 図形の文字・セルの枠を配置する（キャッシュがあればそれ）。
fn text_geom(doc: &mut Doc) -> Option<Rc<TextGeom>> {
    if let Some(g) = &doc.text_cache {
        return Some(g.clone());
    }
    let target = doc.text.as_ref()?.target.clone();
    if target.is_notes() {
        let g = super::notes::notes_geom(doc)?;
        doc.text_cache = Some(g.clone());
        return Some(g);
    }
    let (to_slide, size) = te::text_frame(&doc.presentation, &target)?;
    let body = te::display_body(&doc.presentation, &target).unwrap_or_default();
    let layout = {
        let mut fonts = doc.fonts.lock().unwrap_or_else(|e| e.into_inner());
        layout_text_box(&mut fonts, &body, size)
    };
    let g = Rc::new(TextGeom { layout, to_slide });
    doc.text_cache = Some(g.clone());
    Some(g)
}

impl Viewer {
    pub(super) fn now_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    pub(super) fn editing(&self) -> bool {
        matches!(&self.phase, Phase::Ready(doc) if doc.text.is_some())
    }

    /// スライドの座標（ポイント）→ 画面の座標。ノートの編集中はノートの紙の座標 → 画面の座標。
    fn slide_px(&self, doc: &Doc) -> Option<Affine> {
        if doc.text.as_ref().is_some_and(|e| e.target.is_notes()) {
            return self.notes_px(doc);
        }
        let bounds = self.center.get()?;
        let prepared = doc.prepared(doc.current)?;
        slide_rect(&prepared.list, bounds, MARGIN).map(|(a, _)| a)
    }

    /// 画面の点 → 文字の位置。
    pub(super) fn text_hit(&mut self, x: f32, y: f32) -> Option<TextPos> {
        let Phase::Ready(doc) = &self.phase else {
            return None;
        };
        let slide_px = self.slide_px(doc)?;
        let Phase::Ready(doc) = &mut self.phase else {
            return None;
        };
        let g = text_geom(doc)?;
        let inv = invert(mul(slide_px, g.to_slide))?;
        Some(g.layout.hit_test(transform_point(inv, DPoint { x, y })))
    }

    /// 文字の編集に入る。`at`（画面の点）があればそこにカーソル、無ければ全体を選ぶ。
    pub(super) fn enter_text(
        &mut self,
        index: usize,
        target: TextTarget,
        at: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) {
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        doc.selection.shapes = if target.is_notes() {
            Vec::new()
        } else {
            vec![index]
        };
        doc.gesture = None;
        doc.cells = None;
        doc.text = Some(TextEditor::new(target, TextPos::default()));
        doc.text_cache = None;
        let pos = at.and_then(|(x, y)| self.text_hit(x, y));
        if let Phase::Ready(doc) = &mut self.phase
            && let Some(ed) = &mut doc.text
        {
            match pos {
                Some(p) => ed.click(p, false),
                None => ed.select_all(&doc.presentation),
            }
        }
        self.start_blink(cx);
        cx.notify();
    }

    /// 文字の編集を抜ける（変換中の文字は確定する）。図形は選んだまま。
    pub(super) fn exit_text(&mut self, cx: &mut Context<Self>) {
        self.text_do(|e, c, now| e.commit(c, None, now), cx);
        self.drop_fresh_box(cx);
        if let Phase::Ready(doc) = &mut self.phase {
            // 抜けた後の表の操作も、打っていたマスが対象。
            if let Some(ed) = &doc.text
                && let ([i], Some(c)) = (ed.target.shape.path.as_slice(), ed.target.cell)
            {
                doc.cells = Some((*i, ppew_core::edit::CellRange { first: c, last: c }));
            }
            doc.text = None;
            doc.text_cache = None;
            doc.text_drag = false;
        }
        self.blink = None;
        cx.notify();
    }

    /// その場に作って何も打っていない枠を、枠の追加を戻して消す。
    pub(super) fn drop_fresh_box(&mut self, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        let Some(ed) = doc.text.take_if(|e| e.fresh) else {
            return;
        };
        doc.text_cache = None;
        let addr = ed.target.shape;
        // 打つ前に書式を変えていると2回分以上になる。
        for _ in 0..UNDO_LIMIT {
            let there = matches!(&self.phase, Phase::Ready(d)
                if d.presentation.slides.get(addr.slide)
                    .is_some_and(|s| addr.path.first().is_some_and(|&i| i < s.shapes.len())));
            if !there {
                break;
            }
            self.undo_redo(false, cx);
        }
    }

    fn start_blink(&mut self, cx: &mut Context<Self>) {
        self.blink_epoch = Instant::now();
        // 前の点滅の仕事は差し替えで止まる（Task を落とすと取り消される）。
        self.blink = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(BLINK_MS as u64))
                    .await;
                let alive = this
                    .update(cx, |v, cx| {
                        let on = v.editing();
                        if on {
                            cx.notify();
                        }
                        on
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
        }));
    }

    /// 文字の編集の操作を当てて、変わったスライドを描き直す。
    pub(super) fn text_do(
        &mut self,
        f: impl FnOnce(&mut TextEditor, &mut EditCtx, u64) -> Result<Vec<Effect>, EditError>,
        cx: &mut Context<Self>,
    ) {
        let now = self.now_ms();
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        let Some(ed) = doc.text.as_mut() else {
            return;
        };
        let mut ctx = EditCtx {
            pres: Arc::make_mut(&mut doc.presentation),
            history: &mut doc.history,
            effects: &mut doc.effects,
        };
        let result = f(ed, &mut ctx, now);
        let target = ed.target.clone();
        doc.text_cache = None;
        self.blink_epoch = Instant::now();
        match result {
            Ok(fx) if fx.is_empty() => cx.notify(),
            Ok(fx) => {
                self.after_edit(fx, false, cx);
                self.grow_boxes(&[target], cx);
            }
            Err(e) => self.notify(e.to_string(), true, cx),
        }
    }

    /// 文字が増えてはみ出した枠を伸ばす。直前の変更と同じ1回の「元に戻す」に入れる。
    fn grow_boxes(&mut self, targets: &[TextTarget], cx: &mut Context<Self>) {
        if !self.mode.allows_edit() {
            return;
        }
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        let ops: Vec<Op> = {
            let mut fonts = doc.fonts.lock().unwrap_or_else(|e| e.into_inner());
            targets
                .iter()
                .flat_map(|t| te::grow_ops(&doc.presentation, &mut fonts, t))
                .collect()
        };
        if ops.is_empty() {
            return;
        }
        let touched = ppew_slides::connector::touched(&doc.presentation.slides, &ops);
        let pres = Arc::make_mut(&mut doc.presentation);
        match doc.history.apply_merged(pres, ops.clone()) {
            Ok(()) => {
                let effects = doc.effects.merged(&ops);
                doc.text_cache = None;
                self.after_edit(effects, false, cx);
                self.follow_lines(&touched, cx);
            }
            Err(e) => self.notify(e.to_string(), true, cx),
        }
    }

    fn text_move(&mut self, mv: Move, extend: bool, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        let Some(g) = text_geom(doc) else {
            return;
        };
        if let Some(ed) = &mut doc.text {
            ed.move_cursor(&doc.presentation, &g.layout, mv, extend);
        }
        self.blink_epoch = Instant::now();
        cx.notify();
    }

    /// 文字の編集中のキー。扱ったら真（文字そのものは入力の経路で届くので扱わない）。
    pub(super) fn text_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Phase::Ready(doc) = &self.phase else {
            return false;
        };
        let Some(ed) = &doc.text else {
            return false;
        };
        // 変換中のキーは IME に任せる。
        if ed.marked.is_some() {
            return false;
        }
        let ks = &event.keystroke;
        let m = ks.modifiers;
        // 表のセルでは Tab で隣のセルへ。
        if ks.key == "tab"
            && !m.secondary(cx)
            && !m.alt
            && let Some(at) = ed.target.cell
        {
            self.tab_to_cell(at, m.shift, cx);
            return true;
        }
        if ks.key == "tab" && !m.secondary(cx) && !m.alt {
            let delta = if m.shift { -1 } else { 1 };
            self.text_do(move |e, c, _| e.indent(c, delta), cx);
            return true;
        }
        let mac = cx.platform_info().is_mac();
        let Some(cmd) = key_command(&ks.key, m.shift, m.secondary(cx), mac) else {
            return false;
        };
        match cmd {
            KeyCommand::Exit => self.exit_text(cx),
            KeyCommand::Move(mv, extend) => self.text_move(mv, extend, cx),
            KeyCommand::SelectAll => {
                if let Phase::Ready(doc) = &mut self.phase
                    && let Some(ed) = &mut doc.text
                {
                    ed.select_all(&doc.presentation);
                }
                cx.notify();
            }
            KeyCommand::Backspace => self.text_do(|e, c, now| e.backspace(c, now), cx),
            KeyCommand::Delete => self.text_do(|e, c, now| e.delete(c, now), cx),
            KeyCommand::Enter => self.text_do(|e, c, now| e.enter(c, now), cx),
            KeyCommand::LineBreak => self.text_do(|e, c, now| e.line_break(c, now), cx),
            KeyCommand::Toggle(t) => self.text_action(TextAction::Toggle(t), cx),
        }
        true
    }

    fn tab_to_cell(&mut self, at: (usize, usize), back: bool, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let Some(index) = doc.text.as_ref().map(|e| e.target.shape.clone()) else {
            return;
        };
        let Some(&i) = index.path.first() else {
            return;
        };
        let Some(ShapeKind::Table(table)) =
            te::shape_at(&doc.presentation, &index).map(|s| &s.kind)
        else {
            return;
        };
        let cell = te::next_cell(table, at, back);
        let rows = table.rows.len();
        if cell.is_none() && back {
            return;
        }
        self.exit_text(cx);
        let cell = match cell {
            Some(c) => c,
            // 右下のセルの Tab は行を足して、その左端へ（PowerPoint と同じ）。
            None => {
                let Phase::Ready(doc) = &self.phase else {
                    return;
                };
                match ppew_core::edit::insert_row_op(&doc.presentation, &index, rows) {
                    Ok(ops) => self.edit(ops, cx),
                    Err(e) => return self.notify(e.to_string(), true, cx),
                }
                (rows, 0)
            }
        };
        let target = TextTarget {
            shape: index,
            cell: Some(cell),
        };
        self.enter_text(i, target, None, cx);
    }

    /// 1つだけ選んでいる、文字の編集に入れる図形（表は左上のセル）。
    pub(super) fn selected_text_target(&self) -> Option<(usize, TextTarget)> {
        let Phase::Ready(doc) = &self.phase else {
            return None;
        };
        let [index] = doc.selection.shapes[..] else {
            return None;
        };
        let shape = doc.slide()?.shapes.get(index)?;
        let target = TextTarget {
            shape: ShapeAddr::top(doc.current, index),
            cell: matches!(shape.kind, ShapeKind::Table(_)).then_some((0, 0)),
        };
        te::editable(&doc.presentation, &target).then_some((index, target))
    }

    /// 図形を選んでいる（文字の編集の外）ときのキー: Enter で編集に入る、⌘B・⌘I・⌘U は文字全体へ。
    pub(super) fn shape_text_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Phase::Ready(doc) = &self.phase else {
            return false;
        };
        let ks = &event.keystroke;
        let m = ks.modifiers;
        let mac = cx.platform_info().is_mac();
        match key_command(&ks.key, m.shift, m.secondary(cx), mac) {
            Some(KeyCommand::Enter) => {
                let Some((index, target)) = self.selected_text_target() else {
                    return false;
                };
                self.enter_text(index, target, None, cx);
                true
            }
            Some(KeyCommand::Toggle(t)) if !doc.selection.is_empty() => {
                self.text_action(TextAction::Toggle(t), cx);
                true
            }
            _ => false,
        }
    }

    /// 中央でボタンを押した（つまみの上でないとき）。文字の編集で扱ったら真。
    /// 編集中の図形の中ならカーソルを置く（Shift で選択を広げる）。外なら編集を抜けて、ふつうの選択に任せる。
    /// ダブルクリックで図形（表ならセル）の文字の編集に入る。
    pub(super) fn text_mouse_down(
        &mut self,
        p: (i64, i64),
        at: (f32, f32),
        shift: bool,
        clicks: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        let Phase::Ready(doc) = &self.phase else {
            return false;
        };
        let target = te::text_target_at(&doc.presentation, doc.current, p);
        // 選択するのは一番外の図形（グループはまるごと）。
        let hit = target.as_ref().and_then(|t| t.shape.path.first().copied());
        if let Some(ed) = &doc.text {
            if target.as_ref() == Some(&ed.target) {
                self.text_do(|e, c, now| e.commit(c, None, now), cx);
                let pos = self.text_hit(at.0, at.1);
                if let Phase::Ready(doc) = &mut self.phase
                    && let (Some(ed), Some(pos)) = (&mut doc.text, pos)
                {
                    ed.click(pos, shift);
                    doc.text_drag = true;
                }
                self.blink_epoch = Instant::now();
                cx.notify();
                return true;
            }
            let same_shape = target.as_ref().is_some_and(|t| t.shape == ed.target.shape);
            // 同じ表の別のセルを Shift+クリック: セルの範囲を選ぶ（右パネルの結合・塗り・削除の対象）。
            if let (true, true, Some(i), Some(first), Some(last)) = (
                shift,
                // shortcut: グループの中の表はセルの範囲を選べない（範囲の操作が直下の表だけ）。
                same_shape && ed.target.shape.path.len() == 1,
                hit,
                ed.target.cell,
                target.as_ref().and_then(|t| t.cell),
            ) {
                self.exit_text(cx);
                if let Phase::Ready(doc) = &mut self.phase {
                    doc.selection.shapes = vec![i];
                    doc.cells = Some((i, ppew_core::edit::CellRange { first, last }));
                }
                cx.notify();
                return true;
            }
            self.exit_text(cx);
            // 同じ表の別のセル: そのセルの編集に移る。
            if let (true, Some(i), Some(t)) = (same_shape, hit, target) {
                self.enter_text(i, t, Some(at), cx);
                self.set_text_drag();
                return true;
            }
            return false;
        }
        if clicks >= 2
            && let (Some(i), Some(t)) = (hit, target)
        {
            self.enter_text(i, t, Some(at), cx);
            self.set_text_drag();
            return true;
        }
        false
    }

    pub(super) fn set_text_drag(&mut self) {
        if let Phase::Ready(doc) = &mut self.phase {
            doc.text_drag = doc.text.is_some();
        }
    }

    /// 文字をドラッグで選んでいる間。扱ったら真。
    pub(super) fn text_drag_move(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Phase::Ready(doc) = &self.phase else {
            return false;
        };
        if !doc.text_drag {
            return false;
        }
        let pos = self.text_hit(event.position.x.into(), event.position.y.into());
        if let Phase::Ready(doc) = &mut self.phase
            && let (Some(ed), Some(pos)) = (&mut doc.text, pos)
            && ed.cursor != pos
        {
            ed.drag_to(pos);
            self.blink_epoch = Instant::now();
            cx.notify();
        }
        true
    }

    /// 書式（右パネル・⌘B など）。編集中なら選択（無ければカーソルの単語）、図形を選んだだけなら文字全体。
    pub(super) fn text_action(&mut self, action: TextAction, cx: &mut Context<Self>) {
        if self.editing() {
            self.text_do(
                move |e, c, _| match action {
                    TextAction::Set(f) => e.format(c, &f),
                    TextAction::Toggle(t) => e.toggle(c, t),
                    TextAction::Bullet => e.toggle_bullet(c),
                    TextAction::Align(a) => e.align(c, a),
                    TextAction::Grow(up) => {
                        let cur = e.current_props(c.pres).unwrap_or_default().size;
                        e.format(c, &Format::Size(te::step_size(cur, up)))
                    }
                },
                cx,
            );
            return;
        }
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let pres = &doc.presentation;
        // 文字のあるものへ。それぞれ別の文字なので、同じ資料から作ってまとめて当ててよい。
        let targets = text_targets(doc);
        // 切り替えは先頭に合わせる（付いた物と付いていない物が入れ替わらないように）。
        let first = targets.first().and_then(|t| text_body(pres, t));
        let toggled = match (
            &action,
            first.and_then(|b| te::props_at(b, TextPos::default())),
        ) {
            (TextAction::Toggle(w), Some(p)) => Some(te::toggled(&p, *w)),
            _ => None,
        };
        let bulleted = |b: &TextBody| b.paragraphs.first().is_some_and(|p| p.bullet.is_some());
        let bullet_on = first.is_some_and(bulleted);
        let ops: Vec<Op> = targets
            .iter()
            .filter_map(|t| {
                if let TextAction::Align(a) = action {
                    return Some(te::align_ops(pres, t, 0..usize::MAX, a));
                }
                match &action {
                    TextAction::Set(f) => te::format_whole_op(pres, t, f),
                    TextAction::Toggle(_) => te::format_whole_op(pres, t, toggled.as_ref()?),
                    TextAction::Bullet if text_body(pres, t).map(bulleted) != Some(bullet_on) => {
                        return None;
                    }
                    TextAction::Bullet => te::bullet_whole_op(pres, t),
                    TextAction::Align(_) => return None,
                    TextAction::Grow(up) => {
                        let cur = text_body(pres, t)
                            .and_then(|b| te::props_at(b, TextPos::default()))
                            .unwrap_or_default()
                            .size;
                        te::format_whole_op(pres, t, &Format::Size(te::step_size(cur, *up)))
                    }
                }
                .ok()
                .map(|op| vec![op])
            })
            .flatten()
            .collect();
        let changed = !ops.is_empty();
        self.edit(ops, cx);
        if changed {
            self.grow_boxes(&targets, cx);
        }
    }

    /// 元に戻した後: カーソルを収める。編集中の文字が無くなっていたら抜ける。
    pub(super) fn text_after_undo(&mut self) {
        if let Phase::Ready(doc) = &mut self.phase {
            doc.text_cache = None;
            if let Some(ed) = &mut doc.text {
                ed.after_undo(&doc.presentation);
                if !te::editable(&doc.presentation, &ed.target) {
                    doc.text = None;
                }
            }
        }
    }

    /// 描く印（カーソルは点滅の消えている間と、選択がある間は出さない）。
    pub(super) fn text_overlay(&mut self) -> Option<TextOverlay> {
        let Phase::Ready(doc) = &mut self.phase else {
            return None;
        };
        let g = text_geom(doc)?;
        let ed = doc.text.as_ref()?;
        let (s, e) = ed.selection();
        let on = (self.blink_epoch.elapsed().as_millis() / BLINK_MS).is_multiple_of(2);
        Some(TextOverlay {
            notes: ed.target.is_notes(),
            to_slide: g.to_slide,
            selection: if s != e {
                g.layout.selection_rects(s, e)
            } else {
                Vec::new()
            },
            caret: (s == e && (on || ed.marked.is_some())).then(|| g.layout.caret(ed.cursor)),
        })
    }

    /// カーソルの画面の枠（IME の候補の窓の位置に使う）。
    fn caret_bounds(&mut self) -> Option<Bounds<Pixels>> {
        let Phase::Ready(doc) = &self.phase else {
            return None;
        };
        let slide_px = self.slide_px(doc)?;
        let Phase::Ready(doc) = &mut self.phase else {
            return None;
        };
        let g = text_geom(doc)?;
        let c = g.layout.caret(doc.text.as_ref()?.cursor);
        let m = mul(slide_px, g.to_slide);
        let a = transform_point(m, DPoint { x: c.x, y: c.y });
        let b = transform_point(
            m,
            DPoint {
                x: c.x,
                y: c.y + c.height,
            },
        );
        let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
        let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
        Some(Bounds::new(
            point(px(x0), px(y0)),
            size(px((x1 - x0).max(1.0)), px((y1 - y0).max(1.0))),
        ))
    }

    /// 変換中の文字を、カーソルの所に下線つきで重ねる（中央の枠、`notes` ならノートの紙の中の位置）。
    pub(super) fn marked_element(&mut self, notes: bool) -> Option<gpui::Div> {
        let text = match &self.phase {
            Phase::Ready(doc) => {
                let ed = doc.text.as_ref().filter(|e| e.target.is_notes() == notes)?;
                ed.marked.as_ref()?.text.clone()
            }
            _ => return None,
        };
        let origin = if notes {
            self.notes_bounds.get()?.origin
        } else {
            self.center.get()?.origin
        };
        let b = self.caret_bounds()?;
        let h = f32::from(b.size.height).max(12.0);
        Some(
            div()
                .absolute()
                .left(b.origin.x - origin.x)
                .top(b.origin.y - origin.y)
                .h(px(h))
                .px_0p5()
                .bg(if notes {
                    theme::BACKGROUND.into()
                } else {
                    gpui::white()
                })
                .text_color(if notes {
                    theme::TEXT.into()
                } else {
                    gpui::black()
                })
                .text_size(px(h * 0.8))
                .line_height(px(h))
                .underline()
                .child(text),
        )
    }
}

impl TextOverlay {
    /// 選択とカーソルを描く。`slide_px` はスライドの座標 → 画面の座標。
    pub(super) fn paint(&self, slide_px: Affine, window: &mut Window) {
        let m = mul(slide_px, self.to_slide);
        let p = |x: f32, y: f32| {
            let q = transform_point(m, DPoint { x, y });
            point(px(q.x), px(q.y))
        };
        let fill = Rgba {
            a: 0.35,
            ..theme::SLIDES.accent
        };
        for r in &self.selection {
            let mut b = PathBuilder::fill();
            b.move_to(p(r.x, r.y));
            b.line_to(p(r.x + r.width, r.y));
            b.line_to(p(r.x + r.width, r.y + r.height));
            b.line_to(p(r.x, r.y + r.height));
            b.close();
            if let Ok(path) = b.build() {
                window.paint_path(path, fill);
            }
        }
        if let Some(c) = &self.caret {
            let mut b = PathBuilder::stroke(px(1.5));
            b.move_to(p(c.x, c.y));
            b.line_to(p(c.x, c.y + c.height));
            if let Ok(path) = b.build() {
                let ink = if self.notes {
                    theme::TEXT
                } else {
                    gpui::rgb(0x000000)
                };
                window.paint_path(path, ink);
            }
        }
    }
}

impl Viewer {
    /// 入力の経路の資料と編集中の状態（編集中でなければ `None`）。
    fn ime_state(&self) -> Option<(&ppew_core::model::Presentation, &TextEditor)> {
        match &self.phase {
            Phase::Ready(doc) => Some((&doc.presentation, doc.text.as_ref()?)),
            _ => None,
        }
    }

    /// 打ち始めたら文字の編集に入れる図形（文字を持てる図形を1つだけ選んでいるとき）。
    pub(super) fn type_target(&self) -> Option<(usize, TextTarget)> {
        let Phase::Ready(doc) = &self.phase else {
            return None;
        };
        if !self.mode.allows_edit() || doc.text.is_some() || self.line.is_some() {
            return None;
        }
        let &[index] = doc.selection.shapes.as_slice() else {
            return None;
        };
        let shape = doc.slide()?.shapes.get(index)?;
        if !matches!(shape.kind, ShapeKind::Geometry(_)) {
            return None;
        }
        let target = TextTarget {
            shape: ShapeAddr::top(doc.current, index),
            cell: None,
        };
        te::editable(&doc.presentation, &target).then_some((index, target))
    }

    /// 選んだ図形に打ち始めた: 文字の末尾にカーソルを置いて編集に入る（元の文字は残す）。
    fn begin_typing(&mut self, cx: &mut Context<Self>) {
        let Some((index, target)) = self.type_target() else {
            return;
        };
        self.enter_text(index, target.clone(), None, cx);
        if let Phase::Ready(doc) = &mut self.phase
            && let Some(ed) = &mut doc.text
        {
            let end = text_body(&doc.presentation, &target)
                .map_or_else(TextPos::default, |b| te::whole_range(b).1);
            ed.click(end, false);
        }
    }

    /// IME が置き換える範囲を指したとき、資料の選択にする。
    fn ime_select(&mut self, range: Option<&Range<usize>>) {
        if let (Some(r), Phase::Ready(doc)) = (range, &mut self.phase)
            && let Some(ed) = &mut doc.text
        {
            ed.ime_select(&doc.presentation, r);
        }
    }
}

impl EntityInputHandler for Viewer {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        if let Some(l) = &self.line {
            let (text, r) = l.input.text_for_utf16(range);
            *adjusted = Some(r);
            return Some(text);
        }
        let (pres, ed) = self.ime_state()?;
        let (text, r) = ed.ime_text_for(pres, &range);
        *adjusted = Some(r);
        Some(text)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if let Some(l) = &self.line {
            let n = l.input.cursor_utf16();
            return Some(UTF16Selection {
                range: n..n,
                reversed: false,
            });
        }
        if self.type_target().is_some() {
            // 変換を始められるように、空の選択を返す。
            return Some(UTF16Selection {
                range: 0..0,
                reversed: false,
            });
        }
        let (pres, ed) = self.ime_state()?;
        let (range, reversed) = ed.ime_selection(pres);
        Some(UTF16Selection { range, reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        if let Some(l) = &self.line {
            return l.input.marked_utf16();
        }
        let (pres, ed) = self.ime_state()?;
        ed.ime_marked_range(pres)
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(l) = &mut self.line {
            l.input.unmark();
            self.line_changed(cx);
            return;
        }
        self.text_do(|e, c, now| e.commit(c, None, now), cx);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(l) = &mut self.line {
            l.input.replace(range, text);
            self.line_changed(cx);
            return;
        }
        if self.type_target().is_some() {
            self.begin_typing(cx);
        } else {
            self.ime_select(range.as_ref());
        }
        self.text_do(|e, c, now| e.commit(c, Some(text), now), cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(l) = &mut self.line {
            l.input.set_marked(range, new_text);
            self.line_changed(cx);
            return;
        }
        if self.type_target().is_some() {
            self.begin_typing(cx);
        } else {
            self.ime_select(range.as_ref().filter(|r| !r.is_empty()));
        }
        self.text_do(|e, c, _| e.set_marked(c, new_text, new_selected_range), cx);
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        // shortcut: 範囲によらずカーソルの枠（入力欄なら欄の枠）を返す（候補の窓の位置にだけ使われる）。
        if let Some(l) = &self.line {
            return l.bounds.get();
        }
        self.caret_bounds()
    }

    fn character_index_for_point(
        &mut self,
        at: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        // shortcut: 入力欄では点によらずカーソル位置を返す。クリックで動かすときは ShapedLine::closest_index_for_x と LineInput::utf16_of_byte で。
        if let Some(l) = &self.line {
            return Some(l.input.cursor_utf16());
        }
        let pos = self.text_hit(at.x.into(), at.y.into())?;
        let (pres, ed) = self.ime_state()?;
        Some(ed.ime_offset_of(pres, pos))
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.line.is_some() || self.editing() || self.type_target().is_some()
    }
}

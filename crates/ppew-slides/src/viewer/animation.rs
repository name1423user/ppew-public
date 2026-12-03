//! 右パネルのアニメーション欄（PLAN M9-T06-a）。並べる中身と決まりは `ppew_slides::animation_panel`。
//! 編集は `Op::SetAnimation` を `edit` に通す（元に戻せる。閲覧モードでは入口を出さず、`edit` も何もしない）。

use gpui::{Context, div, prelude::*};
use ppew_slides::animation_panel as ap;
use ppew_slides::inspector::PanelKind;

use super::{Doc, Phase, Viewer};
use crate::theme;

/// 選んでいる図形の id（図形・文字・表・グラフ・その他のときだけ）。
fn shape_id_of(slide: Option<&ppew_core::model::Slide>, kind: PanelKind) -> Option<u32> {
    match kind {
        PanelKind::Shape(i)
        | PanelKind::Text(i)
        | PanelKind::Table(i)
        | PanelKind::Chart(i)
        | PanelKind::Object(i) => slide.and_then(|s| s.shapes.get(i)).map(|s| s.id),
        _ => None,
    }
}

/// 一覧の「手順の中の操作」ボタンの識別番号（行 `i` の `n` 番目）。
fn tweak_button_id(i: usize, n: usize) -> usize {
    i * 10 + n
}

/// ⌘K 用: 選んだ図形の最後の効果の `(スライド, 通し番号)`。外側の `None` は図形が選ばれていない、
/// 内側の `None` はその図形に効果が無い。
fn last_effect_target(
    slide: Option<&ppew_core::model::Slide>,
    kind: PanelKind,
    current: usize,
) -> Option<Option<(usize, usize)>> {
    let id = shape_id_of(slide, kind)?;
    Some(ap::last_index_of(slide, id).map(|i| (current, i)))
}

impl Viewer {
    pub(super) fn animation_section(
        &self,
        doc: &Doc,
        kind: PanelKind,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let rows = ap::rows(doc.slide());
        let entry = ap::entry_shown(self.mode);
        let slide = doc.current;
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().pt_2().text_color(theme::TEXT).child(ap::HEADING));
        if rows.is_empty() {
            sec = sec.child(
                div()
                    .text_xs()
                    .text_color(theme::TEXT_MUTED)
                    .child(ap::EMPTY),
            );
        }
        let small = |id: (&'static str, usize), label: &'static str| {
            super::button(id)
                .px_2()
                .rounded_sm()
                .text_xs()
                .text_color(theme::TEXT_MUTED)
                .hover(|s| s.bg(theme::HOVER))
                .child(label)
        };
        for r in rows {
            let i = r.index;
            let mut item = div().flex().flex_col().text_xs().child(format!(
                "{}. {}（{}・{}・遅れ {:.1}秒・長さ {:.1}秒）",
                i + 1,
                r.shape,
                r.kind,
                r.start,
                f64::from(r.delay_ms) / 1000.0,
                f64::from(r.duration_ms) / 1000.0
            ));
            if r.unsupported {
                item = item.child(
                    div()
                        .text_xs()
                        .text_color(theme::TEXT_MUTED)
                        .child(ap::UNSUPPORTED),
                );
            }
            if entry {
                let mut ctl = div().flex().flex_wrap().gap_1();
                if r.can_up {
                    ctl = ctl.child(small(("anim-up", i), "上へ").on_click(
                        cx.listener(move |v, _, _, cx| v.move_animation(slide, i, true, cx)),
                    ));
                }
                if r.can_down {
                    ctl = ctl.child(small(("anim-down", i), "下へ").on_click(
                        cx.listener(move |v, _, _, cx| v.move_animation(slide, i, false, cx)),
                    ));
                }
                for (n, t) in ap::Tweak::ALL.into_iter().enumerate() {
                    let label = match t {
                        ap::Tweak::Start => "開始",
                        ap::Tweak::Kind => "種類",
                        ap::Tweak::Delay(true) => "遅れ+",
                        ap::Tweak::Delay(false) => "遅れ-",
                        ap::Tweak::Duration(true) => "長さ+",
                        ap::Tweak::Duration(false) => "長さ-",
                    };
                    ctl = ctl.child(
                        small(("anim-tweak", tweak_button_id(i, n)), label).on_click(
                            cx.listener(move |v, _, _, cx| v.tweak_animation(slide, i, t, cx)),
                        ),
                    );
                }
                ctl = ctl
                    .child(small(("anim-delete", i), "削除").on_click(
                        cx.listener(move |v, _, _, cx| v.delete_animation(slide, i, cx)),
                    ));
                item = item.child(ctl);
            }
            sec = sec.child(item);
        }
        if entry {
            let shape_id = shape_id_of(doc.slide(), kind);
            match shape_id {
                None => {
                    sec = sec.child(
                        div()
                            .text_xs()
                            .text_color(theme::TEXT_MUTED)
                            .child(ap::ADD_HINT),
                    );
                }
                Some(id) => {
                    let mut add = div().flex().flex_wrap().gap_1();
                    for (n, c) in ap::CHOICES.into_iter().enumerate() {
                        add = add.child(
                            super::button(("anim-add", n))
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .border_color(theme::BORDER)
                                .text_xs()
                                .hover(|s| s.bg(theme::HOVER))
                                .child(c.label)
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    v.add_animation(slide, id, c, cx)
                                })),
                        );
                    }
                    sec = sec.child(add);
                }
            }
        }
        sec
    }

    // mutants: untested — GPUI の Context が要る転送だけ（Op は animation_panel の純関数でテスト済み）
    fn add_animation(&mut self, slide: usize, shape: u32, c: ap::Choice, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        match ap::add_op(&doc.presentation, slide, shape, c) {
            Ok(op) => self.edit(vec![op], cx),
            Err(why) => self.notify(why, true, cx),
        }
    }

    // mutants: untested — GPUI の Context が要る転送だけ（Op は animation_panel の純関数でテスト済み）
    fn delete_animation(&mut self, slide: usize, index: usize, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        match ap::delete_op(&doc.presentation, slide, index) {
            Ok(op) => self.edit(vec![op], cx),
            Err(why) => self.notify(why, true, cx),
        }
    }

    // mutants: untested — GPUI の Context が要る転送だけ（Op は animation_panel の純関数でテスト済み）
    fn move_animation(&mut self, slide: usize, index: usize, up: bool, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        match ap::move_op(&doc.presentation, slide, index, up) {
            Ok(op) => self.edit(op.into_iter().collect(), cx),
            Err(why) => self.notify(why, true, cx),
        }
    }

    // mutants: untested — GPUI の Context が要る転送だけ（Op は animation_panel の純関数でテスト済み）
    fn tweak_animation(
        &mut self,
        slide: usize,
        index: usize,
        t: ap::Tweak,
        cx: &mut Context<Self>,
    ) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        match ap::tweak_op(&doc.presentation, slide, index, t) {
            Ok(op) => self.edit(vec![op], cx),
            Err(why) => self.notify(why, true, cx),
        }
    }

    /// ⌘K 用: 選んだ図形の最後の効果の通し番号（無ければ知らせる）。
    // mutants: untested — GPUI の Context が要る転送だけ（対象の決定は `last_effect_target` でテスト済み）
    fn selected_animation(&mut self, cx: &mut Context<Self>) -> Option<(usize, usize)> {
        let Phase::Ready(doc) = &self.phase else {
            return None;
        };
        let kind = ppew_slides::inspector::panel_kind(doc.slide(), &doc.selection);
        match last_effect_target(doc.slide(), kind, doc.current)? {
            Some(t) => Some(t),
            None => {
                self.notify(ap::NO_EFFECT.to_string(), true, cx);
                None
            }
        }
    }

    // mutants: untested — GPUI の Context が要る転送だけ（Op は animation_panel の純関数でテスト済み）
    pub(super) fn add_animation_selected(&mut self, choice: usize, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let kind = ppew_slides::inspector::panel_kind(doc.slide(), &doc.selection);
        let (Some(id), Some(c)) = (shape_id_of(doc.slide(), kind), ap::CHOICES.get(choice)) else {
            return;
        };
        self.add_animation(doc.current, id, *c, cx);
    }

    // mutants: untested — GPUI の Context が要る転送だけ（Op は animation_panel の純関数でテスト済み）
    pub(super) fn delete_animation_selected(&mut self, cx: &mut Context<Self>) {
        if let Some((slide, i)) = self.selected_animation(cx) {
            self.delete_animation(slide, i, cx);
        }
    }

    // mutants: untested — GPUI の Context が要る転送だけ（Op は animation_panel の純関数でテスト済み）
    pub(super) fn tweak_animation_selected(&mut self, t: ap::Tweak, cx: &mut Context<Self>) {
        if let Some((slide, i)) = self.selected_animation(cx) {
            self.tweak_animation(slide, i, t, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::model::{
        AnimationStep, Effect, EffectClass, EffectKind, EffectStart, Geometry, Shape, ShapeKind,
        Slide, Transform,
    };

    fn shape(id: u32) -> Shape {
        Shape {
            id,
            name: String::new(),
            transform: Transform::default(),
            kind: ShapeKind::Geometry(Geometry::default()),
            source: Default::default(),
            inherited: false,
            hyperlink: None,
            placeholder: None,
        }
    }

    fn slide() -> Slide {
        let eff = |id| Effect {
            shape_id: id,
            class: EffectClass::Entrance,
            kind: EffectKind::Fade,
            delay_ms: 0,
            duration_ms: 500,
            start: EffectStart::OnClick,
            motion_path: None,
            preset: None,
        };
        Slide {
            shapes: vec![shape(7), shape(9)],
            animation: vec![AnimationStep {
                on_click: true,
                trigger_shape: None,
                effects: vec![eff(9), eff(7), eff(9)],
            }],
            ..Slide::default()
        }
    }

    #[test]
    fn animation_selected_shape_id() {
        let s = slide();
        for k in [
            PanelKind::Shape(1),
            PanelKind::Text(1),
            PanelKind::Table(1),
            PanelKind::Chart(1),
            PanelKind::Object(1),
        ] {
            assert_eq!(shape_id_of(Some(&s), k), Some(9));
        }
        assert_eq!(shape_id_of(Some(&s), PanelKind::Shape(0)), Some(7));
        assert_eq!(shape_id_of(Some(&s), PanelKind::Shape(5)), None);
        assert_eq!(shape_id_of(Some(&s), PanelKind::Slide), None);
        assert_eq!(shape_id_of(Some(&s), PanelKind::Multi), None);
        assert_eq!(shape_id_of(None, PanelKind::Shape(0)), None);
    }

    #[test]
    fn animation_last_effect_target() {
        let s = slide();
        assert_eq!(
            last_effect_target(Some(&s), PanelKind::Shape(1), 4),
            Some(Some((4, 2)))
        );
        assert_eq!(
            last_effect_target(Some(&s), PanelKind::Shape(0), 4),
            Some(Some((4, 1)))
        );
        let mut t = slide();
        t.animation.clear();
        assert_eq!(
            last_effect_target(Some(&t), PanelKind::Shape(0), 4),
            Some(None)
        );
        assert_eq!(last_effect_target(Some(&s), PanelKind::Slide, 4), None);
    }

    #[test]
    fn animation_tweak_button_ids() {
        assert_eq!(tweak_button_id(0, 0), 0);
        assert_eq!(tweak_button_id(3, 2), 32);
        assert_eq!(tweak_button_id(1, 5), 15);
    }
}

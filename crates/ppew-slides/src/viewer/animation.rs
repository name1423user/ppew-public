//! アニメーションの操作（PLAN M9-T06-a）。決まりは `ppew_slides::animation_panel`、見た目は `screen/side.rs`。
//! 編集は `Op::SetAnimation` を `edit` に通す（元に戻せる。閲覧モードでは入口を出さず、`edit` も何もしない）。

use gpui::Context;
use ppew_slides::animation_panel as ap;
use ppew_slides::inspector::PanelKind;

use super::{Phase, Viewer};

/// 選んでいる図形の id（図形・文字・表・グラフ・その他のときだけ）。
pub(super) fn shape_id_of(slide: Option<&ppew_core::model::Slide>, kind: PanelKind) -> Option<u32> {
    match kind {
        PanelKind::Shape(i)
        | PanelKind::Text(i)
        | PanelKind::Table(i)
        | PanelKind::Chart(i)
        | PanelKind::Object(i) => slide.and_then(|s| s.shapes.get(i)).map(|s| s.id),
        _ => None,
    }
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
    /// 一覧の行を押した: 開け閉めし、どの図形の動きか分かるようにその図形を選ぶ。
    pub(super) fn press_animation_row(&mut self, index: usize, cx: &mut Context<Self>) {
        self.anim_open = (self.anim_open != Some(index)).then_some(index);
        if self.editing() {
            self.exit_text(cx);
        }
        if let Phase::Ready(doc) = &mut self.phase
            && let Some(at) = doc.slide().and_then(|s| ap::shape_position(s, index))
        {
            doc.selection.shapes = vec![at];
            doc.cells = None;
        }
        cx.notify();
    }

    // mutants: untested — GPUI の Context が要る転送だけ（Op は animation_panel の純関数でテスト済み）
    pub(super) fn add_animation(
        &mut self,
        slide: usize,
        shape: u32,
        c: ap::Choice,
        cx: &mut Context<Self>,
    ) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        match ap::add_op(&doc.presentation, slide, shape, c) {
            Ok(op) => self.edit(vec![op], cx),
            Err(why) => self.notify(why, true, cx),
        }
    }

    // mutants: untested — GPUI の Context が要る転送だけ（Op は animation_panel の純関数でテスト済み）
    pub(super) fn delete_animation(&mut self, slide: usize, index: usize, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        match ap::delete_op(&doc.presentation, slide, index) {
            Ok(op) => self.edit(vec![op], cx),
            Err(why) => self.notify(why, true, cx),
        }
    }

    // mutants: untested — GPUI の Context が要る転送だけ（Op は animation_panel の純関数でテスト済み）
    pub(super) fn move_animation(
        &mut self,
        slide: usize,
        index: usize,
        up: bool,
        cx: &mut Context<Self>,
    ) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        match ap::move_op(&doc.presentation, slide, index, up) {
            Ok(op) => self.edit(op.into_iter().collect(), cx),
            Err(why) => self.notify(why, true, cx),
        }
    }

    // mutants: untested — GPUI の Context が要る転送だけ（Op は animation_panel の純関数でテスト済み）
    pub(super) fn tweak_animation(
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
    fn animation_row_points_at_its_shape() {
        let s = slide();
        assert_eq!(ap::shape_position(&s, 0), Some(1));
        assert_eq!(ap::shape_position(&s, 1), Some(0));
        assert_eq!(ap::shape_position(&s, 3), None);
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
}

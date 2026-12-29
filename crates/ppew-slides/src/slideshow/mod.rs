//! スライドショーの進み方（M2-T04、AC-015）。描画と分けてあり、時刻を渡してウィンドウなしでテストできる。
//!
//! - クリック（→・Space・Enter など）で、アニメーションの手順 → 次のスライドの順に進む。最後の次は「終わり」の画面。
//! - 戻る（←・Backspace など）は1手順ずつ、動かさずに戻す（PowerPoint と同じ）。
//! - 発表しないスライド（`hidden`）は飛ばす。
//! - アニメーションは ppew_core の `anim_state`（入場・退場・強調・軌跡）で再生する。開始は手順の中で
//!   クリック（手順の頭）・直前と同時・直前の終わりから。色の変化などの再生しない種類は、入場なら表示・退場なら終わりで消すだけ。
//! - 画面切り替えは全種類（再生しない `Other` を除く）。厳密でないものは view.rs の `transition_xf` に印がある。

pub mod clock;
pub mod presenter;
pub mod view;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ppew_core::layout::animation::{AnimState, anim_state};
use ppew_core::model::{
    AnimationStep, Effect, EffectClass, EffectKind, EffectStart, Emu, Presentation, Slide,
    TextBody, Transition, TransitionKind,
};

/// 発表者ツールを開くのに2つ目の画面が無い（SPEC 5章のエッジケース、D-020 の TBD-006 は B に落とす）。
pub const NO_SECOND_SCREEN: &str = "2つ目の画面が見つかりません。発表者ツールは画面内に表示します";

/// 観客の画面を出すディスプレイ（今のウィンドウの無い最初のもの）。2つ目が無ければ `None`。
pub fn audience_display<T: PartialEq + Copy>(all: &[T], current: Option<T>) -> Option<T> {
    if all.len() < 2 {
        return None;
    }
    all.iter().copied().find(|d| Some(*d) != current)
}

/// 経過時間の表示（1時間未満は「分:秒」、以上は「時:分:秒」）。
pub fn elapsed_text(d: Duration) -> String {
    let s = d.as_secs();
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// 図形の見え方。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    Hidden,
    Shown,
    /// 動いている途中（入場・退場・強調・軌跡）。
    Anim(AnimState),
}

/// 画面切り替えの途中。`from` は前のスライド（発表の最初は黒い画面なので `None`）。
#[derive(Clone, Debug, PartialEq)]
pub struct InTransition {
    pub from: Option<usize>,
    pub kind: TransitionKind,
    pub progress: f32,
}

pub struct Show {
    pres: Arc<Presentation>,
    /// 発表するスライドの番号（`hidden` を除く）。
    order: Vec<usize>,
    pos: usize,
    /// 始めた手順の数。
    step: usize,
    /// 最後に始めた手順の開始時刻。`None` は動かさずに出す（戻ったとき）。
    step_start: Option<Instant>,
    /// 画面切り替えの前のスライドと開始時刻。
    transition: Option<(Option<usize>, Instant)>,
    ended: bool,
}

impl Show {
    /// 発表するスライドが無ければ `None`。
    pub fn new(pres: Arc<Presentation>, now: Instant) -> Option<Self> {
        Self::new_at(pres, now, 0)
    }

    /// 資料の `slide` 番目から始める（「今のスライドから」）。非表示ならその次の表示するスライド、
    /// 後ろに無ければ最後の表示するスライドから。
    pub fn new_at(pres: Arc<Presentation>, now: Instant, slide: usize) -> Option<Self> {
        let order: Vec<usize> = (0..pres.slides.len())
            .filter(|&i| !pres.slides[i].hidden)
            .collect();
        if order.is_empty() {
            return None;
        }
        let pos = order
            .iter()
            .position(|&i| i >= slide)
            .unwrap_or(order.len() - 1);
        let mut show = Self {
            pres,
            order,
            pos,
            step: 0,
            step_start: None,
            transition: None,
            ended: false,
        };
        show.enter(pos, None, now);
        Some(show)
    }

    pub fn presentation(&self) -> &Arc<Presentation> {
        &self.pres
    }

    /// 今のスライドの番号（資料の中の番号）。
    pub fn slide(&self) -> usize {
        self.order[self.pos]
    }

    /// 前後のスライド（先に配置しておく分）。
    pub fn neighbors(&self) -> impl Iterator<Item = usize> + '_ {
        [self.pos.checked_sub(1), Some(self.pos + 1)]
            .into_iter()
            .flatten()
            .filter_map(|p| self.order.get(p).copied())
    }

    /// 最後のスライドの次（「終わり」の画面）。
    pub fn ended(&self) -> bool {
        self.ended
    }

    /// 発表者ツールの「次のスライド」。次の枚で、アニメーションの途中の手順は含めない（AC-039）。
    /// 最後のスライドと「終わり」の画面では `None`。
    pub fn next_slide(&self) -> Option<usize> {
        if self.ended {
            return None;
        }
        self.order.get(self.pos + 1).copied()
    }

    /// 発表者ツールのノート（今のスライドのもの。「終わり」の画面では `None`）。観客の画面には渡さない。
    pub fn notes(&self) -> Option<&TextBody> {
        if self.ended {
            return None;
        }
        self.current().notes.as_ref()
    }

    /// 何枚目か（1 から）と、発表する枚数。
    pub fn position(&self) -> (usize, usize) {
        (self.pos + 1, self.order.len())
    }

    fn current(&self) -> &Slide {
        &self.pres.slides[self.slide()]
    }

    fn enter(&mut self, pos: usize, from: Option<usize>, now: Instant) {
        self.pos = pos;
        let pres = self.pres.clone();
        let slide = &pres.slides[self.slide()];
        let lead = playable(slide.transition.as_ref());
        let auto = slide.animation.first().is_some_and(|s| !s.on_click);
        self.transition = lead.map(|_| (from, now));
        // クリックを待たない最初の手順は、画面切り替えが終わってから始まる。
        self.step = usize::from(auto);
        self.step_start = auto.then(|| now + lead.map_or(Duration::ZERO, |t| ms(t.duration_ms)));
    }

    /// 進む。「終わり」の画面で進んだら `false`（発表を終える）。
    pub fn advance(&mut self, now: Instant) -> bool {
        if self.ended {
            return false;
        }
        self.transition = None;
        if self.step < self.current().animation.len() {
            self.step += 1;
            self.step_start = Some(now);
        } else if self.pos + 1 < self.order.len() {
            let from = self.slide();
            self.enter(self.pos + 1, Some(from), now);
        } else {
            self.ended = true;
        }
        true
    }

    /// 番号 `slide`（0 始まり）のスライドへ飛ぶ。非表示や範囲の外なら、その次の表示するスライドか最後の枚。
    pub fn jump(&mut self, slide: usize, now: Instant) {
        let pos = self.order.iter().position(|&i| i >= slide);
        self.ended = false;
        self.enter(pos.unwrap_or(self.order.len() - 1), None, now);
        self.transition = None;
    }

    /// 発表の中の移動のリンク（`ppaction:`）をたどる。「発表を終える」なら `false`。
    /// 行き先の分からないものは何もしない。
    pub fn follow(&mut self, link: &str, now: Instant) -> bool {
        if let Some(part) = link.strip_prefix("ppaction://hlinksldjump?part=") {
            let found = self.pres.slides.iter().position(|s| s.source.part == part);
            if let Some(i) = found {
                // shortcut: リンクで開いた非表示のスライドは、発表を終えるまで順番に入ったまま。
                // 離れたら外すには、順番の外の「寄り道」の状態が要る。
                if let Err(at) = self.order.binary_search(&i) {
                    self.order.insert(at, i);
                }
                self.jump(i, now);
            }
            return true;
        }
        match link.strip_prefix("ppaction://hlinkshowjump?jump=") {
            Some("endshow") => return false,
            Some("firstslide") => self.jump(0, now),
            Some("lastslide") => self.jump(usize::MAX, now),
            Some("nextslide") => match self.next_slide() {
                Some(i) => self.jump(i, now),
                None => self.ended = true,
            },
            Some("previousslide") => {
                if let Some(p) = self.pos.checked_sub(1) {
                    self.jump(self.order[p], now);
                }
            }
            _ => {}
        }
        true
    }

    /// 1手順戻る（動かさない）。
    pub fn back(&mut self) {
        self.transition = None;
        self.step_start = None;
        if self.ended {
            self.ended = false;
            return;
        }
        let first = usize::from(
            self.current()
                .animation
                .first()
                .is_some_and(|s| !s.on_click),
        );
        if self.step > first {
            self.step -= 1;
        } else if self.pos > 0 {
            self.pos -= 1;
            self.step = self.current().animation.len();
        }
    }

    /// 画面切り替えの途中なら、その様子。
    pub fn in_transition(&self, now: Instant) -> Option<InTransition> {
        let (from, start) = self.transition?;
        let t = playable(self.current().transition.as_ref())?;
        let p = progress(now, start, t.duration_ms)?;
        (p < 1.0).then(|| InTransition {
            from,
            kind: t.kind.clone(),
            progress: p,
        })
    }

    /// 今のスライドの図形 `id` の見え方。
    pub fn look(&self, id: u32, now: Instant) -> Look {
        look(
            self.current(),
            self.pres.slide_size,
            self.step,
            self.step_start,
            id,
            now,
        )
    }

    /// 動きの途中か（次の描画を頼むか）。
    pub fn busy(&self, now: Instant) -> bool {
        if self.in_transition(now).is_some() {
            return true;
        }
        let Some(start) = self.step_start else {
            return false;
        };
        let Some(step) = self
            .step
            .checked_sub(1)
            .and_then(|i| self.current().animation.get(i))
        else {
            return false;
        };
        let end = step
            .effects
            .iter()
            .zip(effect_bases(step))
            .map(|(e, b)| b + i64::from(e.delay_ms) + i64::from(e.duration_ms))
            .max()
            .unwrap_or(0);
        now < start + ms(end.max(0) as u32)
    }
}

/// 画面切り替えとして動かすもの（`Other` 以外で長さがあるもの）。
fn playable(t: Option<&Transition>) -> Option<&Transition> {
    t.filter(|t| !matches!(t.kind, TransitionKind::Other(_)) && t.duration_ms > 0)
}

fn ms(v: u32) -> Duration {
    Duration::from_millis(u64::from(v))
}

/// `start` から `duration_ms` の間の進み具合。まだ始まっていなければ `None`。
fn progress(now: Instant, start: Instant, duration_ms: u32) -> Option<f32> {
    let t = now.checked_duration_since(start)?;
    Some(if duration_ms == 0 {
        1.0
    } else {
        (t.as_secs_f32() * 1000.0 / duration_ms as f32).min(1.0)
    })
}

/// 手順の中の各効果の開始（手順の開始からの ms）。最初とクリックは頭、直前と同時は直前と同じ、直前の後は直前の終わり。
pub fn effect_bases(step: &AnimationStep) -> Vec<i64> {
    let mut out = Vec::new();
    let (mut prev_base, mut prev_end) = (0i64, 0i64);
    for e in &step.effects {
        let base = match (out.is_empty(), e.start) {
            (false, EffectStart::WithPrevious) => prev_base,
            (false, EffectStart::AfterPrevious) => prev_end,
            _ => 0,
        };
        prev_base = base;
        prev_end = base + i64::from(e.delay_ms) + i64::from(e.duration_ms);
        out.push(base);
    }
    out
}

/// `anim_state` が再生する種類か。それ以外（色の変化・未知）は見た目を変えない。
fn plays(e: &Effect) -> bool {
    matches!(
        (e.class, e.kind),
        (
            EffectClass::Entrance | EffectClass::Exit,
            EffectKind::Appear | EffectKind::Fade | EffectKind::Zoom | EffectKind::FlyIn(_)
        ) | (
            EffectClass::Emphasis,
            EffectKind::Spin { .. } | EffectKind::Scale { .. }
        ) | (EffectClass::Path, EffectKind::Motion)
    )
}

/// スライドの図形 `id` の見え方。`done` 個の手順を始めていて、最後の手順は `start` から動いている
/// （`None` なら終わった状態で出す）。
pub fn look(
    slide: &Slide,
    size: (Emu, Emu),
    done: usize,
    start: Option<Instant>,
    id: u32,
    now: Instant,
) -> Look {
    let rect = slide
        .shapes
        .iter()
        .find(|s| s.id == id)
        .map(|s| s.transform.rect)
        .unwrap_or_default();
    let first = slide
        .animation
        .iter()
        .flat_map(|s| s.effects.iter())
        .find(|e| e.shape_id == id);
    let mut look = match first {
        Some(e) if e.class == EffectClass::Entrance => Look::Hidden,
        _ => Look::Shown,
    };
    let done = done.min(slide.animation.len());
    for (i, step) in slide.animation[..done].iter().enumerate() {
        let start = start.filter(|_| i + 1 == done);
        for (e, base) in step.effects.iter().zip(effect_bases(step)) {
            if e.shape_id != id {
                continue;
            }
            let t = match start {
                None => i64::MAX,
                Some(s) => match now.checked_duration_since(s) {
                    None => continue,
                    Some(d) => d.as_millis() as i64 - base,
                },
            };
            let (delay, end) = (
                i64::from(e.delay_ms),
                i64::from(e.delay_ms) + i64::from(e.duration_ms),
            );
            let st = if plays(e) {
                anim_state(e, rect, size, t)
            } else {
                match e.class {
                    EffectClass::Entrance if t >= delay => AnimState::IDENTITY,
                    // 退場は動かさず、終わったときに消す。
                    EffectClass::Exit if t >= end => AnimState {
                        visible: false,
                        ..AnimState::IDENTITY
                    },
                    _ => continue,
                }
            };
            look = if !st.visible {
                Look::Hidden
            } else if st == AnimState::IDENTITY {
                Look::Shown
            } else {
                Look::Anim(st)
            };
        }
    }
    look
}

/// 発表で描く層。動く図形は1つずつ別の層にし、それ以外は続いている分をまとめる（重なり順は保つ）。
/// 最初の層だけ背景を持つ。`Some(id)` は動く図形の層。観客の画面はこれだけを描く（ノートは入れない、AC-039）。
pub fn layers(slide: &Slide) -> Vec<(Option<u32>, Slide)> {
    let animated: HashSet<u32> = slide
        .animation
        .iter()
        .flat_map(|s| s.effects.iter().map(|e| e.shape_id))
        .collect();
    let mut out: Vec<(Option<u32>, Slide)> = vec![(
        None,
        Slide {
            background: slide.background.clone(),
            ..Slide::default()
        },
    )];
    for shape in &slide.shapes {
        let id = (!shape.inherited && animated.contains(&shape.id)).then_some(shape.id);
        match out.last_mut() {
            Some((None, layer)) if id.is_none() => layer.shapes.push(shape.clone()),
            _ => out.push((
                id,
                Slide {
                    shapes: vec![shape.clone()],
                    ..Slide::default()
                },
            )),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::model::{Direction, Effect, Geometry, Shape, ShapeKind, Transform};

    fn shape(id: u32) -> Shape {
        Shape {
            id,
            name: String::new(),
            transform: Transform {
                rect: ppew_core::model::Rect {
                    width: Emu(1000),
                    height: Emu(1000),
                    ..Default::default()
                },
                ..Transform::default()
            },
            kind: ShapeKind::Geometry(Geometry::default()),
            source: Default::default(),
            inherited: false,
            hyperlink: None,
            placeholder: None,
        }
    }

    /// 「今のスライドから」: 非表示は飛ばし、後ろに無ければ最後の表示するスライド。
    #[test]
    fn slideshow_starts_at_the_given_slide() {
        let slide = |hidden| Slide {
            hidden,
            ..Slide::default()
        };
        let pres = Arc::new(Presentation {
            slides: vec![slide(false), slide(true), slide(false), slide(true)],
            ..Presentation::default()
        });
        let at = |i| Show::new_at(pres.clone(), Instant::now(), i).map(|s| s.slide());
        assert_eq!(at(0), Some(0));
        assert_eq!(at(1), Some(2));
        assert_eq!(at(2), Some(2));
        assert_eq!(at(3), Some(2));
    }

    /// 発表の中の移動のリンクは行き先へ飛び、「終了」は `false`。
    #[test]
    fn slideshow_follows_jump_links() {
        let slide = |n: u32, hidden| Slide {
            hidden,
            source: ppew_core::model::SourceRef {
                part: format!("/s{n}"),
                ..Default::default()
            },
            ..Slide::default()
        };
        let pres = Arc::new(Presentation {
            slides: vec![
                slide(0, false),
                slide(1, false),
                slide(2, true),
                slide(3, false),
            ],
            ..Presentation::default()
        });
        let now = Instant::now();
        let mut show = Show::new(pres, now).unwrap();
        let jump = |to: &str| format!("ppaction://hlinkshowjump?jump={to}");
        for (link, want) in [
            ("ppaction://hlinksldjump?part=/s3".to_owned(), 3),
            (jump("previousslide"), 1),
            (jump("firstslide"), 0),
            (jump("nextslide"), 1),
            (jump("lastslide"), 3),
            ("ppaction://hlinksldjump?part=/gone".to_owned(), 3),
            // 非表示のスライドもリンクなら開く
            ("ppaction://hlinksldjump?part=/s2".to_owned(), 2),
        ] {
            assert!(show.follow(&link, now), "{link}");
            assert_eq!(show.slide(), want, "{link}");
        }
        assert!(!show.follow(&jump("endshow"), now));
    }

    fn effect(id: u32, class: EffectClass, kind: EffectKind, delay_ms: u32) -> Effect {
        Effect {
            shape_id: id,
            class,
            kind,
            delay_ms,
            duration_ms: 500,
            start: ppew_core::model::EffectStart::OnClick,
            motion_path: None,
            preset: None,
        }
    }

    fn sample() -> Arc<Presentation> {
        let s1 = Slide {
            shapes: (1..=4).map(shape).collect(),
            transition: Some(Transition {
                kind: TransitionKind::Fade,
                duration_ms: 1000,
            }),
            animation: vec![
                AnimationStep {
                    on_click: true,
                    trigger_shape: None,
                    effects: vec![
                        effect(2, EffectClass::Entrance, EffectKind::Fade, 0),
                        effect(
                            3,
                            EffectClass::Entrance,
                            EffectKind::FlyIn(Direction::Left),
                            500,
                        ),
                    ],
                },
                AnimationStep {
                    on_click: true,
                    trigger_shape: None,
                    effects: vec![effect(4, EffectClass::Entrance, EffectKind::Other(21), 0)],
                },
                AnimationStep {
                    on_click: true,
                    trigger_shape: None,
                    effects: vec![effect(2, EffectClass::Exit, EffectKind::Other(10), 0)],
                },
            ],
            ..Slide::default()
        };
        let hidden = Slide {
            hidden: true,
            ..Slide::default()
        };
        let s3 = Slide {
            shapes: vec![shape(9)],
            transition: Some(Transition {
                kind: TransitionKind::Push(Direction::Up),
                duration_ms: 750,
            }),
            animation: vec![AnimationStep {
                on_click: false,
                trigger_shape: None,
                effects: vec![effect(9, EffectClass::Entrance, EffectKind::Zoom, 0)],
            }],
            ..Slide::default()
        };
        Arc::new(Presentation {
            slides: vec![s1, hidden, s3],
            slide_size: (Emu(10000), Emu(10000)),
            ..Presentation::default()
        })
    }

    fn at(t0: Instant, ms_: u64) -> Instant {
        t0 + Duration::from_millis(ms_)
    }

    #[test]
    fn slideshow_plays_in_order() {
        let t0 = Instant::now();
        let mut show = Show::new(sample(), t0).unwrap();
        // 最初は黒からフェードで入り、登場する図形は隠れている。
        assert_eq!(show.slide(), 0);
        let tr = show.in_transition(at(t0, 500)).unwrap();
        assert_eq!((tr.from, tr.kind), (None, TransitionKind::Fade));
        assert!(show.in_transition(at(t0, 1000)).is_none());
        assert_eq!(show.look(1, t0), Look::Shown);
        assert_eq!(show.look(2, t0), Look::Hidden);
        assert_eq!(show.look(4, t0), Look::Hidden);

        // クリック1: 2 がフェード、500ms 後に 3 がスライドイン。
        let t1 = at(t0, 2000);
        assert!(show.advance(t1));
        assert_eq!(
            show.look(2, at(t1, 250)),
            Look::Anim(AnimState {
                opacity: 0.5,
                ..AnimState::IDENTITY
            })
        );
        assert_eq!(show.look(3, at(t1, 250)), Look::Hidden);
        assert_eq!(
            show.look(3, at(t1, 750)),
            Look::Anim(AnimState {
                dx: -500,
                ..AnimState::IDENTITY
            })
        );
        assert!(show.busy(at(t1, 999)));
        assert!(!show.busy(at(t1, 1000)));
        assert_eq!(show.look(3, at(t1, 1000)), Look::Shown);

        // クリック2: 再生しない種類は動かさずに出る。クリック3: 退場は終わったら消える。
        let t2 = at(t0, 4000);
        show.advance(t2);
        assert_eq!(show.look(4, t2), Look::Shown);
        show.advance(at(t0, 5000));
        assert_eq!(show.look(2, at(t0, 5250)), Look::Shown);
        assert_eq!(show.look(2, at(t0, 5500)), Look::Hidden);

        // 次は隠したスライドを飛ばして3枚目。プッシュで入り、その後ズームが自動で始まる。
        let t3 = at(t0, 6000);
        show.advance(t3);
        assert_eq!(show.slide(), 2);
        let tr = show.in_transition(at(t3, 100)).unwrap();
        assert_eq!(tr.from, Some(0));
        assert_eq!(show.look(9, at(t3, 100)), Look::Hidden);
        assert_eq!(
            show.look(9, at(t3, 1000)),
            Look::Anim(AnimState {
                scale_x: 0.5,
                scale_y: 0.5,
                opacity: 0.5,
                ..AnimState::IDENTITY
            })
        );

        // 最後の次は「終わり」、そこで進むと終わる。
        assert!(show.advance(at(t0, 8000)));
        assert!(show.ended());
        assert!(!show.advance(at(t0, 8100)));
    }

    fn ef(id: u32, start: EffectStart, class: EffectClass, kind: EffectKind) -> Effect {
        Effect {
            start,
            duration_ms: 400,
            ..effect(id, class, kind, 100)
        }
    }

    #[test]
    fn slideshow_effect_bases() {
        let en = EffectClass::Entrance;
        let step = AnimationStep {
            on_click: true,
            trigger_shape: None,
            effects: vec![
                ef(1, EffectStart::OnClick, en, EffectKind::Fade),
                ef(2, EffectStart::WithPrevious, en, EffectKind::Fade),
                ef(3, EffectStart::AfterPrevious, en, EffectKind::Fade),
                ef(4, EffectStart::AfterPrevious, en, EffectKind::Fade),
                ef(5, EffectStart::WithPrevious, en, EffectKind::Fade),
            ],
        };
        // 各 delay 100 + 長さ 400 = 500。直前の後は直前の終わり。
        assert_eq!(effect_bases(&step), vec![0, 0, 500, 1000, 1000]);
    }

    /// 全種類の効果を、時刻ごとの状態として固定する（開始ちょうど・終了ちょうどを含む）。
    #[test]
    fn slideshow_effects_by_time() {
        let t0 = Instant::now();
        let step = |effects| AnimationStep {
            on_click: true,
            trigger_shape: None,
            effects,
        };
        let mk = |class, kind| Slide {
            shapes: vec![shape(1)],
            animation: vec![step(vec![ef(1, EffectStart::OnClick, class, kind)])],
            ..Slide::default()
        };
        let size = (Emu(10000), Emu(10000));
        let look_at = |s: &Slide, ms_: u64| look(s, size, 1, Some(t0), 1, at(t0, ms_));
        // 強調（回転）: 開始前は元のまま、途中で回り、終了後もそのまま。
        let spin = mk(EffectClass::Emphasis, EffectKind::Spin { by: 360 * 60000 });
        assert_eq!(look_at(&spin, 100), Look::Shown);
        assert_eq!(
            look_at(&spin, 300),
            Look::Anim(AnimState {
                rotation_deg: 180.0,
                ..AnimState::IDENTITY
            })
        );
        assert!(matches!(look_at(&spin, 500), Look::Anim(s) if s.rotation_deg == 360.0));
        // 退場（フェード）: 終了ちょうどで消える。
        let exit = mk(EffectClass::Exit, EffectKind::Fade);
        assert!(matches!(look_at(&exit, 499), Look::Anim(_)));
        assert_eq!(look_at(&exit, 500), Look::Hidden);
        // 色の変化・未知の種類は見た目を変えない。
        let color = mk(EffectClass::Emphasis, EffectKind::ColorChange);
        assert_eq!(look_at(&color, 300), Look::Shown);
        // 軌跡: 終点まで動く（スライド幅 10000 の 0.5）。
        let mut path = mk(EffectClass::Path, EffectKind::Motion);
        path.animation[0].effects[0].motion_path = Some("M 0 0 L 0.5 0 E".into());
        assert!(matches!(look_at(&path, 500), Look::Anim(s) if s.dx == 5000));
        // 退場の前の入場でも、手順を終えた状態（None）は最終の姿。
        assert_eq!(look(&exit, size, 1, None, 1, t0), Look::Hidden);
    }

    /// 動かさない種類の入場は、手順の頭ではなくその効果の開始（直前の後なら直前の終わり＋遅れ）で現れる。
    #[test]
    fn slideshow_look_initial_and_delayed_entrance() {
        let t0 = Instant::now();
        let size = (Emu(10000), Emu(10000));
        let (en, em) = (EffectClass::Entrance, EffectClass::Emphasis);
        let mk = |effects| Slide {
            shapes: vec![shape(1), shape(2)],
            animation: vec![AnimationStep {
                on_click: true,
                trigger_shape: None,
                effects,
            }],
            ..Slide::default()
        };
        // 最初の効果が入場なら、手順の前は隠れている。入場でなければ見えている。
        let a = mk(vec![ef(1, EffectStart::OnClick, en, EffectKind::Fade)]);
        assert_eq!(look(&a, size, 0, None, 1, t0), Look::Hidden);
        let b = mk(vec![ef(1, EffectStart::OnClick, em, EffectKind::Fade)]);
        assert_eq!(look(&b, size, 0, None, 1, t0), Look::Shown);
        // 2つ目（直前の後、色の変化で動かさない）は 500ms（1つ目の終わり）+ 遅れ 100ms で現れる。
        let c = mk(vec![
            ef(1, EffectStart::OnClick, en, EffectKind::Fade),
            ef(2, EffectStart::AfterPrevious, en, EffectKind::ColorChange),
        ]);
        let at2 = |ms_| look(&c, size, 1, Some(t0), 2, at(t0, ms_));
        assert_eq!(at2(550), Look::Hidden);
        assert_eq!(at2(599), Look::Hidden);
        assert_eq!(at2(600), Look::Shown);
    }

    /// 動きの距離は、その図形自身の矩形で決まる（別の図形の矩形ではない）。
    #[test]
    fn slideshow_look_uses_own_rect() {
        let t0 = Instant::now();
        let size = (Emu(10000), Emu(10000));
        let (mut a, mut b) = (shape(1), shape(2));
        b.transform.rect.x = Emu(4000);
        a.transform.rect.x = Emu(0);
        let fly = |shapes: Vec<Shape>| Slide {
            shapes,
            animation: vec![AnimationStep {
                on_click: true,
                trigger_shape: None,
                effects: vec![ef(
                    2,
                    EffectStart::OnClick,
                    EffectClass::Entrance,
                    EffectKind::FlyIn(ppew_core::model::Direction::Left),
                )],
            }],
            ..Slide::default()
        };
        let both = fly(vec![a, b.clone()]);
        let alone = fly(vec![b]);
        let l = |s: &Slide| look(s, size, 1, Some(t0), 2, at(t0, 150));
        assert!(matches!(l(&alone), Look::Anim(st) if st.dx != 0));
        assert_eq!(l(&both), l(&alone));
    }

    #[test]
    fn slideshow_back_steps_without_motion() {
        let t0 = Instant::now();
        let mut show = Show::new(sample(), t0).unwrap();
        for i in 0..5 {
            show.advance(at(t0, 1000 * (i + 1)));
        }
        assert!(show.ended());
        show.back();
        assert!(!show.ended());
        assert_eq!(show.slide(), 2);
        // 自動で始まる手順より前には戻らず、前のスライドの終わった状態へ。
        show.back();
        assert_eq!(show.slide(), 0);
        assert_eq!(show.look(2, t0), Look::Hidden);
        assert!(show.in_transition(t0).is_none());
        show.back();
        assert_eq!(show.look(2, t0), Look::Shown);
        assert_eq!(show.look(4, t0), Look::Shown);
        show.back();
        show.back();
        assert_eq!(show.look(2, t0), Look::Hidden);
        show.back();
        assert_eq!(show.slide(), 0);
    }

    #[test]
    fn jump_goes_to_the_slide_or_the_next_shown_one() {
        let mut p = Presentation {
            slides: vec![Default::default(); 4],
            ..Presentation::default()
        };
        p.slides[2].hidden = true;
        let t0 = Instant::now();
        let mut show = Show::new(Arc::new(p), t0).unwrap();
        show.jump(1, t0);
        assert_eq!(show.slide(), 1);
        show.jump(2, t0);
        assert_eq!(show.slide(), 3);
        show.jump(0, t0);
        assert_eq!(show.slide(), 0);
        show.jump(usize::MAX, t0);
        assert_eq!(show.slide(), 3);
    }

    #[test]
    fn presenter_view_next_slide_and_notes() {
        let t0 = Instant::now();
        let mut p = (*sample()).clone();
        p.slides[0].notes = Some(TextBody::default());
        let mut show = Show::new(Arc::new(p), t0).unwrap();
        // 次の枚は隠したスライドを飛ばし、アニメーションの途中でも変わらない。
        assert_eq!(show.next_slide(), Some(2));
        assert!(show.notes().is_some());
        assert_eq!(show.position(), (1, 2));
        show.advance(at(t0, 1000));
        assert_eq!((show.slide(), show.next_slide()), (0, Some(2)));
        for i in 2..=4 {
            show.advance(at(t0, 1000 * i));
        }
        assert_eq!(show.slide(), 2);
        assert_eq!(show.position(), (2, 2));
        assert_eq!(show.next_slide(), None);
        assert!(show.notes().is_none());
        show.advance(at(t0, 9000));
        assert!(show.ended());
        assert_eq!(show.next_slide(), None);
        assert!(show.notes().is_none());
    }

    /// 観客の画面に描く入力（層）にはノートが入らない。
    #[test]
    fn presenter_view_audience_has_no_notes() {
        let mut slide = sample().slides[0].clone();
        slide.notes = Some(TextBody::default());
        let l = layers(&slide);
        assert!(!l.is_empty());
        assert!(l.iter().all(|(_, s)| s.notes.is_none()));
    }

    #[test]
    fn presenter_view_elapsed_and_display() {
        assert_eq!(elapsed_text(Duration::from_secs(0)), "00:00");
        assert_eq!(elapsed_text(Duration::from_secs(59)), "00:59");
        assert_eq!(elapsed_text(Duration::from_secs(61)), "01:01");
        assert_eq!(elapsed_text(Duration::from_secs(3600 + 125)), "1:02:05");
        assert_eq!(audience_display(&[1], Some(1)), None);
        assert_eq!(audience_display::<u32>(&[], None), None);
        assert_eq!(audience_display(&[1, 2], Some(1)), Some(2));
        assert_eq!(audience_display(&[1, 2], Some(2)), Some(1));
        assert_eq!(audience_display(&[1, 2], None), Some(1));
        assert!(NO_SECOND_SCREEN.contains("2つ目の画面が見つかりません"));
    }

    #[test]
    fn slideshow_layers_keep_order() {
        let p = sample();
        let l = layers(&p.slides[0]);
        let ids: Vec<(Option<u32>, Vec<u32>)> = l
            .iter()
            .map(|(id, s)| (*id, s.shapes.iter().map(|s| s.id).collect()))
            .collect();
        assert_eq!(
            ids,
            vec![
                (None, vec![1]),
                (Some(2), vec![2]),
                (Some(3), vec![3]),
                (Some(4), vec![4]),
            ]
        );
        assert!(Show::new(Arc::new(Presentation::default()), Instant::now()).is_none());
    }
}

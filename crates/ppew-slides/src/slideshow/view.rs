//! スライドショーの画面（全画面・黒地）。進み方は `Show`、ここは層を重ねて描くだけ。
//!
//! 各スライドは `super::layers` の層ごとに裏で配置し、動く図形の層を位置・大きさ・不透明度を変えて重ねる。
//! 描画命令の中身には手を入れない。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gpui::{
    App, Bounds, ContentMask, Context, EventEmitter, FocusHandle, KeyDownEvent, MouseButton,
    MouseDownEvent, Pixels, Window, black, canvas, div, point, prelude::*, px, rgb, size,
};
use ppew_core::layout::{FontSystem, layout_slide};
use ppew_core::model::{
    Direction, EightDirection, Emu, InOut, Orient, Rect as EmuRect, Slide, TransitionKind,
};
use ppew_core::package::Package;

use super::{Look, Show, look};
use crate::canvas::paint::{FontRegistry, PreparedSlide, paint_layer, slide_rect};
use crate::link;
use crate::media_playback::{self, Session};

/// 発表を終えた（Esc、または「終わり」の画面で進んだ）。
pub struct Exit;

struct Layer {
    id: Option<u32>,
    rect: EmuRect,
    slide: Arc<PreparedSlide>,
}

pub struct Slideshow {
    show: Show,
    fonts: Arc<Mutex<FontSystem>>,
    registry: FontRegistry,
    /// 配置済みの層。`None` は配置中。
    layers: HashMap<usize, Option<Arc<Vec<Layer>>>>,
    /// 編集画面で配置済みの絵（番号はスライドと同じ。古い版は `None`）。動きの無いスライドはそのまま使う。
    ready: Vec<Option<Arc<PreparedSlide>>>,
    /// 画像の復号を先に始めたスライド。
    decoded_ahead: HashSet<usize>,
    focus: FocusHandle,
    /// 動画・音声の再生（観客の画面を描くこのビューだけが持つ。D-033）。
    media: Rc<RefCell<Session>>,
    /// 打ちかけのスライド番号。
    typed: Option<usize>,
    black: bool,
}

impl EventEmitter<Exit> for Slideshow {}

/// スライド全体のずれ（スライドの幅・高さに対する割合）と、見せる範囲（割合の x0, y0, x1, y1）。
#[derive(Clone, Copy, Debug, PartialEq)]
struct SlideXf {
    dx: f32,
    dy: f32,
    clip: [f32; 4],
    /// スライドの中心を基準にした拡大率。
    scale: f32,
}

const NO_XF: SlideXf = SlideXf {
    dx: 0.0,
    dy: 0.0,
    clip: [0.0, 0.0, 1.0, 1.0],
    scale: 1.0,
};

impl Slideshow {
    pub fn new(
        show: Show,
        fonts: Arc<Mutex<FontSystem>>,
        package: Option<Arc<Package>>,
        ready: Vec<Option<Arc<PreparedSlide>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut s = Self {
            show,
            fonts,
            registry: FontRegistry::default(),
            layers: HashMap::new(),
            ready,
            decoded_ahead: HashSet::new(),
            focus,
            typed: None,
            black: false,
            media: Rc::new(RefCell::new(Session::new(package))),
        };
        s.prepare(cx);
        s
    }

    /// 今のスライドと前後を裏で配置する（今のスライドを先に）。
    fn prepare(&mut self, cx: &mut Context<Self>) {
        // mutants: untested — 裏の配置の起動（GPUI の Context が要る）。手動確認待ち
        let wanted: Vec<usize> = std::iter::once(self.show.slide())
            .chain(self.show.neighbors())
            .collect();
        for i in wanted {
            self.ensure(i, cx);
        }
    }

    fn ensure(&mut self, i: usize, cx: &mut Context<Self>) {
        // mutants: untested — 裏の配置の起動（GPUI の Context が要る）。手動確認待ち
        if self.layers.contains_key(&i) {
            return;
        }
        // 動きの無いスライドは層が1枚で、編集画面の絵と同じ。配置も画像の写しもせず、すぐ出す。
        if let Some(Some(slide)) = self.ready.get(i)
            && self
                .show
                .presentation()
                .slides
                .get(i)
                .is_some_and(|s| s.animation.iter().all(|a| a.effects.is_empty()))
        {
            let layer = Layer {
                id: None,
                rect: EmuRect::default(),
                slide: slide.clone(),
            };
            self.layers.insert(i, Some(Arc::new(vec![layer])));
            return;
        }
        self.layers.insert(i, None);
        let (pres, fonts) = (self.show.presentation().clone(), self.fonts.clone());
        cx.spawn(async move |this, cx| {
            let lists = cx
                .background_executor()
                .spawn(async move {
                    let mut fonts = fonts.lock().unwrap_or_else(|e| e.into_inner());
                    let slide = pres.shown_slide(i)?;
                    Some(
                        super::layers(&slide)
                            .into_iter()
                            .map(|(id, s)| {
                                let rect = s.shapes.first().map(|s| s.transform.rect);
                                let list = layout_slide(&s, pres.slide_size, &mut fonts);
                                (id, rect.unwrap_or_default(), list)
                            })
                            .collect::<Vec<_>>(),
                    )
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                let Some(lists) = lists else {
                    return;
                };
                let layers = lists
                    .into_iter()
                    .map(|(id, rect, list)| Layer {
                        id,
                        rect,
                        slide: Arc::new(
                            PreparedSlide::new(list, &mut v.registry, cx.text_system()).original(),
                        ),
                    })
                    .collect();
                v.layers.insert(i, Some(Arc::new(layers)));
                cx.notify();
            });
        })
        .detach();
    }

    /// 前後のスライドの画像の復号を先に始める（切り替えた時に画像の欄が空にならないように）。
    fn decode_ahead(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // mutants: untested — GPUI の Window と画像の読み込みが要る。手動確認待ち
        for i in self.show.neighbors() {
            let Some(Some(layers)) = self.layers.get(&i) else {
                continue;
            };
            if !self.decoded_ahead.insert(i) {
                continue;
            }
            for layer in layers.iter() {
                // 読み込みを始めるだけ。同じ中身の画像は GPUI が同じ結果を使う。
                for image in FontRegistry::default()
                    .images(&layer.slide.list)
                    .into_iter()
                    .flatten()
                {
                    let _ = image.get_render_image(window, cx);
                }
            }
        }
    }

    /// 進み方（発表者ツールが読む）。
    pub fn show(&self) -> &Show {
        &self.show
    }

    /// 進む。「終わり」の画面で進んだら発表を終える。
    /// いまの（何枚目, 全部で何枚）。
    pub fn position(&self) -> (usize, usize) {
        self.show.position()
    }

    pub fn advance(&mut self, cx: &mut Context<Self>) {
        // mutants: untested — 進み方は `Show::advance` でテスト済み。GPUI の Context が要る転送だけ。手動確認待ち
        if self.show.advance(Instant::now()) {
            self.prepare(cx);
            cx.notify();
        } else {
            cx.emit(Exit);
        }
    }

    /// クリック: リンクの上なら確認して開く（AC-027）。それ以外は次へ進む。
    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // mutants: untested — GPUI の Window・Context が要る振り分け（座標・リンクは純関数でテスト済み）。手動確認待ち
        if let Some(url) = self.link_at(event, window) {
            if !url.starts_with("ppaction:") {
                link::confirm_open(&url, window, cx);
            } else if self.show.follow(&url, Instant::now()) {
                self.prepare(cx);
                cx.notify();
            } else {
                cx.emit(Exit);
            }
        } else if self
            .slide_point(event, window)
            .is_some_and(|(x, y)| self.media.borrow_mut().click(x, y))
        {
            cx.notify(); // 動画・音声の上のクリックは再生の切り替え（次へは進まない）
        } else {
            self.advance(cx);
        }
    }

    /// 画面の位置（クリックなど）を、今のスライドの位置（EMU）に直す。
    fn slide_point(&self, event: &MouseDownEvent, window: &Window) -> Option<(f64, f64)> {
        // mutants: untested — GPUI の Window が要る（座標の変換は `screen_to_slide`・`stage_still` でテスト済み）。手動確認待ち
        let now = Instant::now();
        // mutants: untested — `Show` と GPUI の Window が要る呼び出し（`stage_still` はテスト済み）。手動確認待ち
        if !stage_still(self.show.ended(), self.show.in_transition(now).is_some()) {
            return None;
        }
        let list = &self
            .layers
            .get(&self.show.slide())?
            .as_ref()?
            .first()?
            .slide
            .list;
        screen_to_slide(
            list,
            window.viewport_size(),
            self.show.presentation().slide_size,
            event.position.x.into(),
            event.position.y.into(),
        )
    }

    fn link_at(&self, event: &MouseDownEvent, window: &Window) -> Option<String> {
        // mutants: untested — GPUI の Window が要る（`link_on` でテスト済み）。手動確認待ち
        let (x, y) = self.slide_point(event, window)?;
        link_on(&self.show.presentation().slides, self.show.slide(), x, y)
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        // mutants: untested — GPUI のイベントを `key` に渡すだけ。手動確認待ち
        self.key(&event.keystroke.key, cx);
    }

    /// 発表のキー（Esc で終わる・進む・戻る）。発表者ツールのウィンドウからも呼ぶ。
    pub fn key(&mut self, key: &str, cx: &mut Context<Self>) {
        // mutants: untested — GPUI の Context が要る振り分け（キーの対応は `key_kind` でテスト済み）。手動確認待ち
        let kind = key_kind(key);
        let typed = self.typed.take();
        // 黒い画面は、終了のほかはどのキーでも戻るだけ。
        if std::mem::take(&mut self.black) && kind != KeyKind::Exit {
            cx.notify();
            return;
        }
        match kind {
            KeyKind::Digit(d) => {
                let n = typed.unwrap_or(0).saturating_mul(10);
                self.typed = Some(n.saturating_add(usize::from(d)));
            }
            KeyKind::Next if key == "enter" && typed.is_some() => {
                self.jump(typed.unwrap_or(1).saturating_sub(1), cx)
            }
            KeyKind::First => self.jump(0, cx),
            KeyKind::Last => self.jump(usize::MAX, cx),
            KeyKind::Black => {
                self.black = true;
                cx.notify();
            }
            KeyKind::Exit => cx.emit(Exit),
            KeyKind::Next => self.advance(cx),
            KeyKind::Back => {
                self.show.back();
                self.prepare(cx);
                cx.notify();
            }
            KeyKind::Restart => {
                self.media.borrow_mut().restart();
                cx.notify();
            }
            KeyKind::TogglePlay => {
                // 動画・音声の無いスライドでは何もしない。
                if self.media.borrow_mut().toggle_active() {
                    cx.notify();
                }
            }
            KeyKind::None => {}
        }
    }

    fn jump(&mut self, slide: usize, cx: &mut Context<Self>) {
        // mutants: untested — 飛び先は `Show::jump` でテスト済み。GPUI の Context が要る
        self.show.jump(slide, Instant::now());
        self.prepare(cx);
        cx.notify();
    }

    /// 今のスライドに合わせて再生を入れ替え、再生の様子を見る。再生中なら `true`。
    fn update_media(&mut self) -> bool {
        // mutants: untested — 再生の管理（`Session`）に渡すだけ。入れ替えの条件は `media_slide` でテスト済み
        let mut m = self.media.borrow_mut();
        let slide = self.show.slide();
        match media_slide(
            slide,
            self.show.presentation().slides.len(),
            self.show.ended(),
        ) {
            Some(i) => m.enter(i, &self.show.presentation().slides[i]),
            None => m.leave(),
        }
        m.poll()
    }

    /// 動画のフレームと「再生できません」・再生のヒントの文言。画面切り替えの途中は出さない。
    fn media_overlay(&self, window: &Window, now: Instant) -> Option<gpui::Div> {
        // mutants: untested — GPUI の Window と動画が要る組み立て（位置は `item_box`・`caption_box` でテスト済み）。手動確認待ち
        // mutants: untested — `Show` と GPUI の Window が要る呼び出し（`stage_still` はテスト済み）。手動確認待ち
        if !stage_still(self.show.ended(), self.show.in_transition(now).is_some()) {
            return None;
        }
        let list = &self
            .layers
            .get(&self.show.slide())?
            .as_ref()?
            .first()?
            .slide
            .list;
        let full = Bounds {
            origin: point(px(0.), px(0.)),
            size: window.viewport_size(),
        };
        let (_, a) = slide_rect(list, full, 0.0)?;
        let boxes: Vec<Box4> = self
            .media
            .borrow()
            .items()
            .iter()
            .map(|it| item_box([a.x0, a.y0, a.x1, a.y1], list.size.width, it.rect))
            .collect();
        let mut root = div().absolute().inset_0();
        for (it, b) in self.media.borrow().items().iter().zip(&boxes) {
            let Some(text) = media_playback::caption(it.kind, it.state) else {
                continue;
            };
            let c = caption_box(*b);
            root = root.child(
                div()
                    .absolute()
                    .left(px(c.x))
                    .top(px(c.y))
                    .w(px(c.w))
                    .h(px(c.h))
                    .flex()
                    .justify_center()
                    .items_center()
                    .bg(gpui::rgba(0x000000a0))
                    .text_color(rgb(0xffffff))
                    .text_size(px(14.0))
                    .child(text),
            );
        }
        let media = self.media.clone();
        Some(
            root.child(
                canvas(
                    |_, _, _| (),
                    move |_, (), window, _| {
                        // mutants: untested — GPUI の canvas の描画コールバック（Window と動画が要る）。手動確認待ち
                        for (it, b) in media.borrow_mut().items_mut().iter_mut().zip(&boxes) {
                            if matches!(
                                it.state,
                                media_playback::State::Playing | media_playback::State::Paused
                            ) && let Some(p) = it.player_mut()
                            {
                                p.paint_frame(b.bounds(), window);
                            }
                        }
                    },
                )
                .size_full(),
            ),
        )
    }

    /// スライド `i` の層を重ねた要素。`final_state` なら全手順が終わった状態で出す（画面切り替えの前のスライド）。
    fn slide(
        &self,
        i: usize,
        final_state: bool,
        xf: SlideXf,
        opacity: f32,
        now: Instant,
    ) -> gpui::Div {
        let mut root = div().absolute().inset_0().opacity(opacity);
        let Some(Some(layers)) = self.layers.get(&i) else {
            return root;
        };
        let slide = &self.show.presentation().slides[i];
        for (n, layer) in layers.iter().enumerate() {
            let lk = layer_look(&self.show, slide, final_state, layer.id, now);
            let alpha = match lk {
                Look::Hidden => continue,
                Look::Anim(st) => st.opacity,
                Look::Shown => 1.0,
            };
            let prepared = layer.slide.clone();
            let rect = layer.rect;
            root = root.child(
                div().absolute().inset_0().opacity(alpha).child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, cx| {
                            // mutants: untested — GPUI の canvas の描画コールバック（Window が要る）。最初の層だけ背景を持つ
                            paint(&prepared, bounds, n == 0, xf, lk, rect, window, cx)
                        },
                    )
                    .size_full(),
                ),
            );
        }
        root
    }
}

/// 層の見え方。動かない層は常に見える。`final_state` なら全手順が終わった状態（画面切り替えの前のスライド）。
fn layer_look(
    show: &Show,
    slide: &Slide,
    final_state: bool,
    id: Option<u32>,
    now: Instant,
) -> Look {
    match id {
        None => Look::Shown,
        Some(id) if final_state => look(
            slide,
            show.presentation().slide_size,
            slide.animation.len(),
            None,
            id,
            now,
        ),
        Some(id) => show.look(id, now),
    }
}

/// 画面上の長方形（x, y, 幅, 高さ。論理ピクセル）。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Box4 {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Box4 {
    fn bounds(self) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(self.x), px(self.y)),
            size: size(px(self.w), px(self.h)),
        }
    }
}

/// 画面切り替えの途中・終わりの画面ではクリックも動画の重ねも出さない。
fn stage_still(ended: bool, in_transition: bool) -> bool {
    !ended && !in_transition
}

/// 描き直しを続けるか（切り替え・アニメーション中、または動画・音声が再生中）。
fn wants_frame(busy: bool, playing: bool) -> bool {
    busy || playing
}

/// 再生の管理に渡すスライド（終わりの画面・範囲外は `None`＝離れる）。
fn media_slide(slide: usize, len: usize, ended: bool) -> Option<usize> {
    (!ended && slide < len).then_some(slide)
}

/// 画面の位置を、スライド（`list` の大きさ）を `viewport` いっぱいに置いたときのスライドの位置（EMU）に直す。
fn screen_to_slide(
    list: &ppew_core::display_list::DisplayList,
    viewport: gpui::Size<Pixels>,
    slide_size: (ppew_core::model::Emu, ppew_core::model::Emu),
    x: f32,
    y: f32,
) -> Option<(f64, f64)> {
    let full = Bounds {
        origin: point(px(0.), px(0.)),
        size: viewport,
    };
    let (_, area) = slide_rect(list, full, 0.0)?;
    link::to_slide(&area, slide_size, x, y)
}

/// スライド `index` の位置（EMU）にあるリンク。
fn link_on(slides: &[ppew_core::model::Slide], index: usize, x: f64, y: f64) -> Option<String> {
    link::link_at(slides.get(index)?, x, y).map(str::to_owned)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyKind {
    Exit,
    Next,
    Back,
    Restart,
    /// 動画・音声の再生 ⇄ 一時停止（`p` は前へなので `k`）。
    TogglePlay,
    First,
    Last,
    /// 続けて打って Enter でそのスライドへ。
    Digit(u8),
    /// 画面を黒くする ⇄ 戻す（PowerPoint の B と `.`）。
    Black,
    None,
}

fn key_kind(key: &str) -> KeyKind {
    match key {
        "escape" => KeyKind::Exit,
        "right" | "down" | "space" | "enter" | "pagedown" | "n" => KeyKind::Next,
        "left" | "up" | "backspace" | "pageup" | "p" => KeyKind::Back,
        "r" => KeyKind::Restart,
        "k" => KeyKind::TogglePlay,
        "home" => KeyKind::First,
        "end" => KeyKind::Last,
        "b" | "." => KeyKind::Black,
        _ => match key.as_bytes() {
            [d @ b'0'..=b'9'] => KeyKind::Digit(d - b'0'),
            _ => KeyKind::None,
        },
    }
}

/// 動画・音声の枠の下端に出す「再生できません」の帯（高さは最大 28）。
fn caption_box(b: Box4) -> Box4 {
    let h = b.h.min(28.0);
    Box4 {
        y: b.y + b.h - h,
        h,
        ..b
    }
}

/// 動画・音声の図形の画面上の長方形。`r` はスライドの白地（x0, y0, x1, y1）、`list_w` はスライドの幅（ポイント）。
fn item_box(r: [f32; 4], list_w: f32, rect: EmuRect) -> Box4 {
    let scale = (r[2] - r[0]) / list_w.max(1.0);
    Box4 {
        x: r[0] + rect.x.to_points() * scale,
        y: r[1] + rect.y.to_points() * scale,
        w: rect.width.to_points() * scale,
        h: rect.height.to_points() * scale,
    }
}

/// 層の「見せる範囲（mask）」と「描く位置・大きさ（area）」。`r` はスライドの白地（x0, y0, x1, y1）、
/// `bounds` は描画領域、`list_w` はスライドの幅（ポイント）、`shape` は動く図形の元の矩形。
fn layer_boxes(
    r: [f32; 4],
    bounds: Box4,
    list_w: f32,
    xf: SlideXf,
    lk: Look,
    shape: EmuRect,
) -> (Box4, Box4) {
    let (w, h) = (r[2] - r[0], r[3] - r[1]);
    let (ox, oy) = (xf.dx * w, xf.dy * h);
    let mut mask = Box4 {
        x: r[0] + ox + xf.clip[0] * w,
        y: r[1] + oy + xf.clip[1] * h,
        w: (xf.clip[2] - xf.clip[0]) * w,
        h: (xf.clip[3] - xf.clip[1]) * h,
    };
    let mut area = Box4 {
        x: bounds.x + ox,
        y: bounds.y + oy,
        ..bounds
    };
    if xf.scale != 1.0 {
        // スライドの中心を基準に拡大縮小（画面切り替えのズーム）。
        let (c, d) = (r[0] + ox + w / 2.0, r[1] + oy + h / 2.0);
        let s = xf.scale;
        let f = |v: f32, c: f32| c + (v - c) * s;
        mask = Box4 {
            x: f(mask.x, c),
            y: f(mask.y, d),
            w: mask.w * s,
            h: mask.h * s,
        };
        area = Box4 {
            x: f(area.x, c),
            y: f(area.y, d),
            w: area.w * s,
            h: area.h * s,
        };
    }
    // 図形の位置（ポイント）→ 画面のピクセル。
    let scale = w / list_w.max(1.0);
    let pt = |v: Emu| v.to_points() * scale;
    if let Look::Anim(st) = lk {
        // 図形の中心を基準に拡大縮小し、ずらす。shortcut: 回転は描かない（paint_layer が回転を持たない）、製品化のとき。
        let cx_ = r[0] + ox + pt(shape.x) + pt(shape.width) / 2.0;
        let cy_ = r[1] + oy + pt(shape.y) + pt(shape.height) / 2.0;
        area = Box4 {
            x: cx_ + (area.x - cx_) * st.scale_x + pt(Emu(st.dx)),
            y: cy_ + (area.y - cy_) * st.scale_y + pt(Emu(st.dy)),
            w: area.w * st.scale_x,
            h: area.h * st.scale_y,
        };
    }
    (mask, area)
}

/// 1つの層を描く。スライドの外（黒地）には出さない。
#[allow(clippy::too_many_arguments)]
fn paint(
    slide: &PreparedSlide,
    bounds: Bounds<Pixels>,
    opaque: bool,
    xf: SlideXf,
    lk: Look,
    shape: EmuRect,
    window: &mut Window,
    cx: &mut App,
) {
    // mutants: untested — GPUI の Window が要る（gpui test-support が dev-deps に無い）。座標は `layer_boxes` でテスト済み
    let Some((_, r)) = slide_rect(&slide.list, bounds, 0.0) else {
        return;
    };
    let b = Box4 {
        x: f32::from(bounds.origin.x),
        y: f32::from(bounds.origin.y),
        w: f32::from(bounds.size.width),
        h: f32::from(bounds.size.height),
    };
    let (mask, area) = layer_boxes(
        [r.x0, r.y0, r.x1, r.y1],
        b,
        slide.list.size.width,
        xf,
        lk,
        shape,
    );
    let (mask, area) = (mask.bounds(), area.bounds());
    window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
        paint_layer(slide, area, 0.0, opaque, window, cx)
    });
}

/// 前のスライドを後のスライドの上に描く種類（引き抜く・ズームアウト・内向きの分割）。
fn old_on_top(kind: &TransitionKind) -> bool {
    matches!(
        kind,
        TransitionKind::Pull(_)
            | TransitionKind::Zoom(InOut::Out)
            | TransitionKind::Split { dir: InOut::In, .. }
    )
}

/// 4 方向の単位ベクトル（左・上が負）。
fn v(d: Direction) -> (f32, f32) {
    match d {
        Direction::Left => (-1.0, 0.0),
        Direction::Right => (1.0, 0.0),
        Direction::Up => (0.0, -1.0),
        Direction::Down => (0.0, 1.0),
    }
}

/// 8 方向の単位ベクトル（左・上が負）。
fn ev(d: EightDirection) -> (f32, f32) {
    match d {
        EightDirection::Left => (-1.0, 0.0),
        EightDirection::Right => (1.0, 0.0),
        EightDirection::Up => (0.0, -1.0),
        EightDirection::Down => (0.0, 1.0),
        EightDirection::LeftUp => (-1.0, -1.0),
        EightDirection::RightUp => (1.0, -1.0),
        EightDirection::LeftDown => (-1.0, 1.0),
        EightDirection::RightDown => (1.0, 1.0),
    }
}

/// 画面切り替えの途中の、前と後のスライドの描き方（ずれ・範囲・不透明度）。時刻（進み具合 `p`）だけで決まる。
///
/// shortcut: PowerPoint の見た目と比較待ち。Cover・Pull・Cut・Dissolve・Zoom・Split は「らしい」動き、
/// Blinds・Checker・Comb・RandomBar・Strips・Circle・Diamond・Plus・Wedge・Wheel・Newsflash・Random は
/// ワイプ・中心から広がる枠・フェードでの近似（模様は描かない）。
fn transition_xf(kind: &TransitionKind, p: f32) -> ((SlideXf, f32), (SlideXf, f32)) {
    let fade = ((NO_XF, 1.0), (NO_XF, p));
    let with_clip = |clip: [f32; 4]| ((NO_XF, 1.0), (SlideXf { clip, ..NO_XF }, 1.0));
    // 後のスライドが中心から広がる枠。
    let grow = || {
        let (a, b) = (0.5 - p / 2.0, 0.5 + p / 2.0);
        with_clip([a, a, b, b])
    };
    // 向き（x, y）の反対側の端から現れる。
    let wipe = |x: f32, y: f32| {
        with_clip(if x < 0.0 {
            [1.0 - p, 0.0, 1.0, 1.0]
        } else if x > 0.0 {
            [0.0, 0.0, p, 1.0]
        // mutants: equivalent — (x, y) は v・ev・bar 由来で (0, 0) にならない（direction_vectors_never_zero）。x == 0 なら y は ±1 なので `<=` でも同じ
        } else if y < 0.0 {
            [0.0, 1.0 - p, 1.0, 1.0]
        } else {
            [0.0, 0.0, 1.0, p]
        })
    };
    let bar = |o: Orient| match o {
        Orient::Horizontal => wipe(0.0, 1.0),
        Orient::Vertical => wipe(1.0, 0.0),
    };
    match kind {
        TransitionKind::Fade | TransitionKind::Dissolve => fade,
        TransitionKind::Push(d) => {
            let (x, y) = v(*d);
            let from = SlideXf {
                dx: x * p,
                dy: y * p,
                ..NO_XF
            };
            let to = SlideXf {
                dx: x * (p - 1.0),
                dy: y * (p - 1.0),
                ..NO_XF
            };
            ((from, 1.0), (to, 1.0))
        }
        TransitionKind::Wipe(d) => {
            let (x, y) = v(*d);
            wipe(x, y)
        }
        TransitionKind::Cover(d) => {
            let (x, y) = ev(*d);
            let to = SlideXf {
                dx: x * (1.0 - p),
                dy: y * (1.0 - p),
                ..NO_XF
            };
            ((NO_XF, 1.0), (to, 1.0))
        }
        TransitionKind::Pull(d) => {
            let (x, y) = ev(*d);
            let from = SlideXf {
                dx: x * p,
                dy: y * p,
                ..NO_XF
            };
            ((from, 1.0), (NO_XF, 1.0))
        }
        // 黒を通すときは前半が前のスライド、後半が後のスライド（間の黒は黒地のまま）。
        TransitionKind::Cut { thru_black: true } => {
            let first = if p < 0.5 { 1.0 } else { 0.0 };
            ((NO_XF, first), (NO_XF, 1.0 - first))
        }
        TransitionKind::Zoom(InOut::In) | TransitionKind::Newsflash => {
            let to = SlideXf { scale: p, ..NO_XF };
            ((NO_XF, 1.0), (to, p))
        }
        TransitionKind::Zoom(InOut::Out) => {
            let from = SlideXf {
                scale: 1.0 + p,
                ..NO_XF
            };
            ((from, 1.0 - p), (NO_XF, 1.0))
        }
        TransitionKind::Split { orient, dir } => {
            let band = |a: f32, b: f32| match orient {
                Orient::Horizontal => [0.0, a, 1.0, b],
                Orient::Vertical => [a, 0.0, b, 1.0],
            };
            match dir {
                // 中心から開く。
                InOut::Out => with_clip(band(0.5 - p / 2.0, 0.5 + p / 2.0)),
                // 前のスライドが中心へ閉じていく。
                InOut::In => {
                    let clip = band(0.5 - (1.0 - p) / 2.0, 0.5 + (1.0 - p) / 2.0);
                    ((SlideXf { clip, ..NO_XF }, 1.0), (NO_XF, 1.0))
                }
            }
        }
        TransitionKind::Blinds(o) | TransitionKind::RandomBar(o) => bar(*o),
        TransitionKind::Strips(d) => {
            let (x, y) = ev(*d);
            wipe(x, y)
        }
        TransitionKind::Circle | TransitionKind::Diamond | TransitionKind::Plus => grow(),
        TransitionKind::Checker(_)
        | TransitionKind::Comb(_)
        | TransitionKind::Wedge
        | TransitionKind::Wheel { .. }
        | TransitionKind::Random => fade,
        // 再生しない種類（`Other` など）は切り替えずにすぐ表示する。
        _ => ((NO_XF, 0.0), (NO_XF, 1.0)),
    }
}

impl Render for Slideshow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // mutants: untested — GPUI の Window・Context が要る（再描画の条件は `wants_frame` でテスト済み）。手動確認待ち
        let now = Instant::now();
        let playing = self.update_media();
        self.decode_ahead(window, cx);
        if wants_frame(self.show.busy(now), playing) {
            window.request_animation_frame();
        }
        let root = div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .size_full()
            .relative()
            .bg(black());
        if self.black {
            return root;
        }
        root.child(self.stage(now))
            .children(self.media_overlay(window, now))
    }
}

impl Slideshow {
    /// 観客に見せる今の画面（画面切り替え・アニメーションの途中を含む）。黒地の上に重ねる。
    pub fn stage(&self, now: Instant) -> gpui::Div {
        let root = div().size_full().relative();
        if self.show.ended() {
            return root.child(
                div()
                    .size_full()
                    .flex()
                    .justify_center()
                    .items_center()
                    .text_color(rgb(0xb0b0b0))
                    .child("スライドショーの最後です。クリックすると終了します。"),
            );
        }
        let current = self.show.slide();
        match self.show.in_transition(now) {
            Some(tr) => {
                let ((fx, fo), (tx, to)) = transition_xf(&tr.kind, tr.progress);
                let old = tr.from.map(|from| self.slide(from, true, fx, fo, now));
                let new = self.slide(current, false, tx, to, now);
                // 前を上に描く種類は順を入れ替える。
                if old_on_top(&tr.kind) {
                    root.child(new).children(old)
                } else {
                    root.children(old).child(new)
                }
            }
            None => root.child(self.slide(current, false, NO_XF, 1.0, now)),
        }
    }

    /// スライド `i` の全手順が終わった状態（発表者ツールの「次のスライド」）。配置中なら空。
    pub fn still(&self, i: usize, now: Instant) -> gpui::Div {
        div()
            .size_full()
            .relative()
            .child(self.slide(i, true, NO_XF, 1.0, now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::layout::animation::AnimState;

    #[test]
    fn stage_helpers_truth_tables() {
        assert!(stage_still(false, false));
        assert!(!stage_still(true, false));
        assert!(!stage_still(false, true));
        assert!(!stage_still(true, true));
        assert!(!wants_frame(false, false));
        assert!(wants_frame(true, false));
        assert!(wants_frame(false, true));
        assert_eq!(media_slide(0, 2, false), Some(0));
        assert_eq!(media_slide(1, 2, false), Some(1));
        assert_eq!(media_slide(2, 2, false), None);
        assert_eq!(media_slide(0, 2, true), None);
    }

    #[test]
    fn key_kinds() {
        for k in ["right", "down", "space", "enter", "pagedown", "n"] {
            assert_eq!(key_kind(k), KeyKind::Next, "{k}");
        }
        for k in ["left", "up", "backspace", "pageup", "p"] {
            assert_eq!(key_kind(k), KeyKind::Back, "{k}");
        }
        assert_eq!(key_kind("escape"), KeyKind::Exit);
        assert_eq!(key_kind("r"), KeyKind::Restart);
        assert_eq!(key_kind("k"), KeyKind::TogglePlay);
        assert_eq!(key_kind("home"), KeyKind::First);
        assert_eq!(key_kind("end"), KeyKind::Last);
        assert_eq!(key_kind("b"), KeyKind::Black);
        assert_eq!(key_kind("7"), KeyKind::Digit(7));
        for k in ["x", "K", "", "tab", "f5", "12"] {
            assert_eq!(key_kind(k), KeyKind::None, "{k}");
        }
    }

    #[test]
    fn caption_box_sticks_to_bottom() {
        let b = Box4 {
            x: 10.0,
            y: 20.0,
            w: 300.0,
            h: 100.0,
        };
        assert_eq!(
            caption_box(b),
            Box4 {
                x: 10.0,
                y: 92.0,
                w: 300.0,
                h: 28.0
            }
        );
        let small = Box4 {
            x: 1.0,
            y: 2.0,
            w: 3.0,
            h: 10.0,
        };
        assert_eq!(caption_box(small), small);
    }

    #[test]
    fn screen_to_slide_maps_viewport_to_emu() {
        use ppew_core::display_list::{DisplayList, Size as DSize};
        use ppew_core::model::Emu;
        let list = DisplayList {
            size: DSize {
                width: 200.0,
                height: 100.0,
            },
            ..DisplayList::default()
        };
        let sz = (Emu(2000), Emu(1000));
        // 400x200 の画面いっぱいに2倍で置かれる。
        let vp = gpui::size(px(400.), px(200.));
        assert_eq!(
            screen_to_slide(&list, vp, sz, 200.0, 50.0),
            Some((1000.0, 250.0))
        );
        assert_eq!(screen_to_slide(&list, vp, sz, 0.0, 0.0), Some((0.0, 0.0)));
        // 縦に余る画面（400x400）では、スライドは中央に帯で置かれる（y 100..300）。
        let tall = gpui::size(px(400.), px(400.));
        assert_eq!(
            screen_to_slide(&list, tall, sz, 200.0, 200.0),
            Some((1000.0, 500.0))
        );
        assert_eq!(screen_to_slide(&list, tall, sz, 200.0, 50.0), None);
        assert_eq!(
            screen_to_slide(&DisplayList::default(), vp, sz, 1.0, 1.0),
            None
        );
    }

    #[test]
    fn link_on_picks_slide_and_position() {
        use ppew_core::model::{Emu, Geometry, Shape, ShapeKind, Transform};
        let shape = Shape {
            id: 1,
            name: String::new(),
            transform: Transform {
                rect: EmuRect {
                    x: Emu(0),
                    y: Emu(0),
                    width: Emu(100),
                    height: Emu(100),
                },
                ..Transform::default()
            },
            kind: ShapeKind::Geometry(Geometry::default()),
            source: Default::default(),
            inherited: false,
            hyperlink: Some("https://example.com/".into()),
            placeholder: None,
        };
        let slides = vec![
            Slide::default(),
            Slide {
                shapes: vec![shape],
                ..Slide::default()
            },
        ];
        assert_eq!(
            link_on(&slides, 1, 50.0, 50.0).as_deref(),
            Some("https://example.com/")
        );
        assert_eq!(link_on(&slides, 1, 500.0, 50.0), None);
        assert_eq!(link_on(&slides, 0, 50.0, 50.0), None);
        assert_eq!(link_on(&slides, 2, 50.0, 50.0), None);
    }

    #[test]
    fn direction_vectors_never_zero() {
        use Direction as D;
        use EightDirection as E;
        for d in [D::Left, D::Right, D::Up, D::Down] {
            assert_ne!(v(d), (0.0, 0.0));
        }
        for d in [
            E::Left,
            E::Right,
            E::Up,
            E::Down,
            E::LeftUp,
            E::RightUp,
            E::LeftDown,
            E::RightDown,
        ] {
            assert_ne!(ev(d), (0.0, 0.0));
        }
        // bar は (0,1) / (1,0) を wipe に渡す。
        let clip = |o| transition_xf(&TransitionKind::Blinds(o), 0.5).1.0.clip;
        assert_eq!(clip(Orient::Horizontal), [0.0, 0.0, 1.0, 0.5]);
        assert_eq!(clip(Orient::Vertical), [0.0, 0.0, 0.5, 1.0]);
    }

    #[test]
    fn slideshow_transition_geometry() {
        // プッシュ（上へ）: 前は上へ出て行き、後は下から入る。
        let ((f, _), (t, _)) = transition_xf(&TransitionKind::Push(Direction::Up), 0.25);
        assert_eq!((f.dx, f.dy), (0.0, -0.25));
        assert_eq!((t.dx, t.dy), (0.0, 0.75));
        // ワイプ（右へ）: 左端から現れる。
        let (_, (t, _)) = transition_xf(&TransitionKind::Wipe(Direction::Right), 0.5);
        assert_eq!(t.clip, [0.0, 0.0, 0.5, 1.0]);
        // フェード: 後のスライドが不透明になっていく。
        let ((_, fo), (_, to)) = transition_xf(&TransitionKind::Fade, 0.3);
        assert_eq!((fo, to), (1.0, 0.3));
    }

    #[test]
    fn slideshow_transition_all_kinds() {
        use EightDirection as E;
        // 覆う（左から）: 後が左から入る。終了ちょうどで元の位置。
        let (_, (t, _)) = transition_xf(&TransitionKind::Cover(E::Left), 0.25);
        assert_eq!((t.dx, t.dy), (-0.75, 0.0));
        let (_, (t, _)) = transition_xf(&TransitionKind::Cover(E::RightDown), 1.0);
        assert_eq!((t.dx, t.dy), (0.0, 0.0));
        // 引き抜く（上へ）: 前が上へ出て行き、上に重なる。
        let ((f, _), (t, _)) = transition_xf(&TransitionKind::Pull(E::Up), 0.5);
        assert_eq!((f.dx, f.dy, t.dy), (0.0, -0.5, 0.0));
        assert!(old_on_top(&TransitionKind::Pull(E::Up)));
        assert!(!old_on_top(&TransitionKind::Cover(E::Up)));
        // カット: 黒を通すときは半分まで前、過ぎたら後。通さないときは即後。
        let k = TransitionKind::Cut { thru_black: true };
        let ((_, fo), (_, to)) = transition_xf(&k, 0.49);
        assert_eq!((fo, to), (1.0, 0.0));
        let ((_, fo), (_, to)) = transition_xf(&k, 0.5);
        assert_eq!((fo, to), (0.0, 1.0));
        let ((_, fo), (_, to)) = transition_xf(&TransitionKind::Cut { thru_black: false }, 0.1);
        assert_eq!((fo, to), (0.0, 1.0));
        // ディゾルブはフェードと同じ。
        let ((_, fo), (_, to)) = transition_xf(&TransitionKind::Dissolve, 0.3);
        assert_eq!((fo, to), (1.0, 0.3));
        // ズーム（内）: 後が拡大しながら現れる。ズーム（外）: 前が拡大しながら消える。
        let (_, (t, o)) = transition_xf(&TransitionKind::Zoom(InOut::In), 0.5);
        assert_eq!((t.scale, o), (0.5, 0.5));
        let ((f, fo), _) = transition_xf(&TransitionKind::Zoom(InOut::Out), 0.5);
        assert_eq!((f.scale, fo), (1.5, 0.5));
        // 分割（縦・外）: 中央の帯が広がる。
        let k = TransitionKind::Split {
            orient: Orient::Vertical,
            dir: InOut::Out,
        };
        assert_eq!(transition_xf(&k, 0.5).1.0.clip, [0.25, 0.0, 0.75, 1.0]);
        // ブラインド（水平）は上から、円は中心から広がる。
        let (_, (t, _)) = transition_xf(&TransitionKind::Blinds(Orient::Horizontal), 0.5);
        assert_eq!(t.clip, [0.0, 0.0, 1.0, 0.5]);
        let (_, (t, _)) = transition_xf(&TransitionKind::Circle, 0.5);
        assert_eq!(t.clip, [0.25, 0.25, 0.75, 0.75]);
        // 模様の種類はフェードで近似。再生しない種類は即表示。
        let ((_, fo), (_, to)) = transition_xf(&TransitionKind::Random, 0.4);
        assert_eq!((fo, to), (1.0, 0.4));
        let ((_, fo), (_, to)) = transition_xf(&TransitionKind::Other("x".into()), 0.4);
        assert_eq!((fo, to), (0.0, 1.0));
    }

    fn xf(dx: f32, dy: f32, clip: [f32; 4], scale: f32) -> SlideXf {
        SlideXf {
            dx,
            dy,
            clip,
            scale,
        }
    }

    #[test]
    fn slideshow_eight_directions() {
        use EightDirection as E;
        assert_eq!(ev(E::Left), (-1.0, 0.0));
        assert_eq!(ev(E::Right), (1.0, 0.0));
        assert_eq!(ev(E::Up), (0.0, -1.0));
        assert_eq!(ev(E::Down), (0.0, 1.0));
        assert_eq!(ev(E::LeftUp), (-1.0, -1.0));
        assert_eq!(ev(E::RightUp), (1.0, -1.0));
        assert_eq!(ev(E::LeftDown), (-1.0, 1.0));
        assert_eq!(ev(E::RightDown), (1.0, 1.0));
    }

    #[test]
    fn slideshow_transition_xf_exact_values() {
        use EightDirection as E;
        let p = 0.25;
        let clip_of = |k: &TransitionKind| transition_xf(k, p).1.0;
        // ワイプ: 向きの反対側の端から現れる。
        assert_eq!(
            clip_of(&TransitionKind::Wipe(Direction::Left)).clip,
            [0.75, 0.0, 1.0, 1.0]
        );
        assert_eq!(
            clip_of(&TransitionKind::Wipe(Direction::Right)).clip,
            [0.0, 0.0, 0.25, 1.0]
        );
        assert_eq!(
            clip_of(&TransitionKind::Wipe(Direction::Up)).clip,
            [0.0, 0.75, 1.0, 1.0]
        );
        assert_eq!(
            clip_of(&TransitionKind::Wipe(Direction::Down)).clip,
            [0.0, 0.0, 1.0, 0.25]
        );
        // ストリップ（8 方向）はワイプと同じ向きの決め方。
        assert_eq!(
            transition_xf(&TransitionKind::Strips(E::Left), p),
            (
                (NO_XF, 1.0),
                (xf(0.0, 0.0, [0.75, 0.0, 1.0, 1.0], 1.0), 1.0)
            )
        );
        assert_eq!(
            clip_of(&TransitionKind::Strips(E::Down)).clip,
            [0.0, 0.0, 1.0, 0.25]
        );
        // プッシュ: 前は向きへ、後は反対側から。
        assert_eq!(
            transition_xf(&TransitionKind::Push(Direction::Left), p),
            (
                (xf(-0.25, 0.0, NO_XF.clip, 1.0), 1.0),
                (xf(0.75, 0.0, NO_XF.clip, 1.0), 1.0)
            )
        );
        assert_eq!(
            transition_xf(&TransitionKind::Push(Direction::Down), p),
            (
                (xf(0.0, 0.25, NO_XF.clip, 1.0), 1.0),
                (xf(0.0, -0.75, NO_XF.clip, 1.0), 1.0)
            )
        );
        // 覆う・引き抜く: dx と dy の両方（斜め）。
        assert_eq!(
            transition_xf(&TransitionKind::Cover(E::RightUp), p).1.0,
            xf(0.75, -0.75, NO_XF.clip, 1.0)
        );
        assert_eq!(
            transition_xf(&TransitionKind::Pull(E::LeftDown), p).0.0,
            xf(-0.25, 0.25, NO_XF.clip, 1.0)
        );
        // 分割（内）: 前が中心へ閉じる。水平は上下、垂直は左右。
        let split = |orient, dir| transition_xf(&TransitionKind::Split { orient, dir }, p);
        assert_eq!(
            split(Orient::Horizontal, InOut::In),
            (
                (xf(0.0, 0.0, [0.0, 0.125, 1.0, 0.875], 1.0), 1.0),
                (NO_XF, 1.0)
            )
        );
        assert_eq!(
            split(Orient::Vertical, InOut::In).0.0.clip,
            [0.125, 0.0, 0.875, 1.0]
        );
        // 分割（外）: 水平は上下に開く。
        assert_eq!(
            split(Orient::Horizontal, InOut::Out).1.0.clip,
            [0.0, 0.375, 1.0, 0.625]
        );
        // 縦のブラインドは左から。
        assert_eq!(
            clip_of(&TransitionKind::Blinds(Orient::Vertical)).clip,
            [0.0, 0.0, 0.25, 1.0]
        );
        // 円: 中心から。
        assert_eq!(
            clip_of(&TransitionKind::Circle).clip,
            [0.375, 0.375, 0.625, 0.625]
        );
    }

    #[test]
    fn media_playback_item_box_exact_values() {
        // 白地は (10,20)-(10+960, 20+540)、スライドの幅 720pt → 倍率 4/3。
        let rect = EmuRect {
            x: Emu(12700 * 72),
            y: Emu(12700 * 36),
            width: Emu(12700 * 144),
            height: Emu(12700 * 90),
        };
        let b = item_box([10.0, 20.0, 970.0, 560.0], 720.0, rect);
        assert_eq!(
            b,
            Box4 {
                x: 106.0,
                y: 68.0,
                w: 192.0,
                h: 120.0
            }
        );
    }

    #[test]
    fn slideshow_layer_boxes_exact_values() {
        let r = [100.0, 50.0, 300.0, 200.0];
        let bounds = Box4 {
            x: 90.0,
            y: 40.0,
            w: 220.0,
            h: 170.0,
        };
        let shape = EmuRect {
            x: Emu(127_000),
            y: Emu(63_500),
            width: Emu(254_000),
            height: Emu(127_000),
        };
        let b4 = |x, y, w, h| Box4 { x, y, w, h };
        // 動かさない: 白地が見える範囲、描く範囲は領域そのまま。
        assert_eq!(
            layer_boxes(r, bounds, 400.0, NO_XF, Look::Shown, shape),
            (b4(100.0, 50.0, 200.0, 150.0), bounds)
        );
        // ずれと範囲。
        let moved = xf(0.1, 0.2, [0.1, 0.2, 0.6, 0.9], 1.0);
        assert_eq!(
            layer_boxes(r, bounds, 400.0, moved, Look::Shown, shape),
            (
                b4(140.0, 110.0, 100.0, 105.0),
                b4(110.0, 70.0, 220.0, 170.0)
            )
        );
        // 拡大縮小はスライドの中心（ずれ後）が基準。
        let zoom = xf(0.1, 0.2, [0.1, 0.2, 0.6, 0.9], 0.5);
        assert_eq!(
            layer_boxes(r, bounds, 400.0, zoom, Look::Shown, shape),
            (b4(180.0, 132.5, 50.0, 52.5), b4(165.0, 112.5, 110.0, 85.0))
        );
        // 動く図形: 図形の中心を基準に拡大縮小してずらす（図形の位置はポイント→ピクセル）。
        let st = AnimState {
            dx: 25_400,
            dy: 50_800,
            scale_x: 2.0,
            scale_y: 0.5,
            ..AnimState::IDENTITY
        };
        assert_eq!(
            layer_boxes(r, bounds, 400.0, NO_XF, Look::Anim(st), shape).1,
            b4(71.0, 49.5, 440.0, 85.0)
        );
        assert_eq!(
            layer_boxes(r, bounds, 400.0, moved, Look::Anim(st), shape).1,
            b4(91.0, 79.5, 440.0, 85.0)
        );
    }

    #[test]
    fn slideshow_layer_look_final_state() {
        use ppew_core::model::{
            AnimationStep, Effect, EffectClass, EffectKind, EffectStart, Geometry, Presentation,
            Shape, ShapeKind, Transform,
        };
        let t0 = Instant::now();
        let slide = Slide {
            shapes: vec![Shape {
                id: 1,
                name: String::new(),
                transform: Transform::default(),
                kind: ShapeKind::Geometry(Geometry::default()),
                source: Default::default(),
                inherited: false,
                hyperlink: None,
                placeholder: None,
            }],
            animation: vec![AnimationStep {
                on_click: true,
                trigger_shape: None,
                effects: vec![Effect {
                    shape_id: 1,
                    class: EffectClass::Entrance,
                    kind: EffectKind::Fade,
                    delay_ms: 0,
                    duration_ms: 500,
                    start: EffectStart::OnClick,
                    motion_path: None,
                    preset: None,
                }],
            }],
            ..Slide::default()
        };
        let pres = Arc::new(Presentation {
            slides: vec![slide.clone()],
            ..Presentation::default()
        });
        let show = Show::new(pres, t0).expect("1 slide");
        // 手順の前: 入場する図形は隠れている。最終の姿なら見えている。動かない層は常に見える。
        assert_eq!(layer_look(&show, &slide, false, Some(1), t0), Look::Hidden);
        assert_eq!(layer_look(&show, &slide, true, Some(1), t0), Look::Shown);
        assert_eq!(layer_look(&show, &slide, false, None, t0), Look::Shown);
    }
}

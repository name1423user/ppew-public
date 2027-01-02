//! 右パネルのアニメーション欄（PLAN M9-T06-a、AC-035〜037・043・044）の決まり。ウィンドウなしでテストできる。
//!
//! - 一覧は手順の順・手順の中の順に、効果を1行ずつ（図形名・種類・開始）。操作は一覧の通し番号で指す。
//! - 追加は選んだ図形への効果を、新しい手順（クリックで開始）の末尾に足す。軌跡は追加の対象外。
//! - 削除・入れ替えは `Op::SetAnimation`（手順の列の全体の置き換え）だけで行い、元に戻せる。
//!   入れ替えは手順の区切りと各枠の「開始」をそのままに、効果の中身だけを入れ替える。
//! - 閲覧モードでは入口を出さない。保存できない効果は保存のときの通知に出る（`SaveError::Unsupported`）。

use ppew_core::edit::Op;
use ppew_core::model::{
    AnimationStep, Direction, Effect, EffectClass, EffectKind, EffectStart, Presentation, Shape,
    ShapeKind, Slide,
};

pub const HEADING: &str = "アニメーション";
pub const EMPTY: &str = "このスライドにアニメーションはありません";
pub const ADD_HINT: &str = "図形を選ぶと効果を追加できます";
pub const NO_SLIDE: &str = "スライドがありません";
pub const NO_SHAPE: &str = "図形が見つかりません";
pub const NO_EFFECT: &str = "効果が見つかりません";
pub const UNKNOWN_SHAPE: &str = "（図形が見つかりません）";

/// 追加で選べる効果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub label: &'static str,
    pub class: EffectClass,
    pub kind: EffectKind,
}

const fn c(label: &'static str, class: EffectClass, kind: EffectKind) -> Choice {
    Choice { label, class, kind }
}

// 「退場: ズーム」は外した: ppew-ooxml が書き戻せず SaveError::Unsupported になる（SL-M9-13 で確認）。
pub const CHOICES: [Choice; 8] = [
    c("入場: フェード", EffectClass::Entrance, EffectKind::Fade),
    c(
        "入場: スライドイン",
        EffectClass::Entrance,
        EffectKind::FlyIn(Direction::Left),
    ),
    c("入場: ズーム", EffectClass::Entrance, EffectKind::Zoom),
    c("入場: 表示", EffectClass::Entrance, EffectKind::Appear),
    c(
        "強調: 回転",
        EffectClass::Emphasis,
        EffectKind::Spin { by: 21_600_000 },
    ),
    c(
        "強調: 拡大",
        EffectClass::Emphasis,
        EffectKind::Scale {
            by_x: 150_000,
            by_y: 150_000,
        },
    ),
    c("退場: フェード", EffectClass::Exit, EffectKind::Fade),
    c("退場: 表示を消す", EffectClass::Exit, EffectKind::Appear),
];

/// 一覧の1行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// 一覧の通し番号（0 始まり）。
    pub index: usize,
    pub shape: String,
    pub kind: String,
    pub start: &'static str,
    pub delay_ms: u32,
    pub duration_ms: u32,
    pub can_up: bool,
    pub can_down: bool,
    /// 未対応の種類（動かさず表示のみ）。説明行を出す。
    pub unsupported: bool,
}

/// 未対応の種類の説明（SPEC 5章）。
pub const UNSUPPORTED: &str = "このアニメーションの種類はまだ再生できません（表示のみ）";

pub fn class_label(c: EffectClass) -> &'static str {
    match c {
        EffectClass::Entrance => "入場",
        EffectClass::Exit => "退場",
        EffectClass::Emphasis => "強調",
        EffectClass::Path => "軌跡",
        _ => "その他",
    }
}

pub fn kind_label(k: EffectKind) -> &'static str {
    match k {
        EffectKind::Fade => "フェード",
        EffectKind::FlyIn(_) => "スライドイン",
        EffectKind::Zoom => "ズーム",
        EffectKind::Appear => "表示",
        EffectKind::Spin { .. } => "回転",
        EffectKind::Scale { .. } => "拡大・縮小",
        EffectKind::ColorChange => "色の変化",
        EffectKind::Motion => "軌跡",
        _ => "その他",
    }
}

pub fn start_label(s: EffectStart) -> &'static str {
    match s {
        EffectStart::OnClick => "クリック時",
        EffectStart::WithPrevious => "直前と同時",
        EffectStart::AfterPrevious => "直前の後",
        _ => "その他",
    }
}

fn find_shape(shapes: &[Shape], id: u32) -> Option<&Shape> {
    shapes.iter().find_map(|s| {
        if s.id == id {
            return Some(s);
        }
        match &s.kind {
            ShapeKind::Group { children, .. } => find_shape(children, id),
            _ => None,
        }
    })
}

fn shape_name(slide: &Slide, id: u32) -> String {
    match find_shape(&slide.shapes, id) {
        Some(s) if !s.name.is_empty() => s.name.clone(),
        Some(s) => format!("図形 {}", s.id),
        None => UNKNOWN_SHAPE.to_string(),
    }
}

/// `index` 番目の効果の図形（グループの子なら一番外のグループ）の、スライドでの位置。
pub fn shape_position(slide: &Slide, index: usize) -> Option<usize> {
    let id = slide
        .animation
        .iter()
        .flat_map(|s| &s.effects)
        .nth(index)?
        .shape_id;
    slide
        .shapes
        .iter()
        .position(|s| find_shape(std::slice::from_ref(s), id).is_some())
}

/// 一覧の行（手順の順・手順の中の順）。
pub fn rows(slide: Option<&Slide>) -> Vec<Row> {
    let Some(slide) = slide else {
        return Vec::new();
    };
    let effects: Vec<&Effect> = slide.animation.iter().flat_map(|s| &s.effects).collect();
    let n = effects.len();
    effects
        .iter()
        .enumerate()
        .map(|(index, e)| Row {
            index,
            shape: shape_name(slide, e.shape_id),
            kind: format!("{}: {}", class_label(e.class), kind_label(e.kind)),
            start: start_label(e.start),
            delay_ms: e.delay_ms,
            duration_ms: e.duration_ms,
            can_up: index > 0,
            can_down: index + 1 < n,
            unsupported: matches!(e.kind, EffectKind::Other(_)) || e.class == EffectClass::Other,
        })
        .collect()
}

fn slide_of(pres: &Presentation, slide: usize) -> Result<&Slide, String> {
    pres.slides.get(slide).ok_or_else(|| NO_SLIDE.to_string())
}

/// 図形 `shape_id` に効果を足す（新しい手順を末尾に。クリックで始まる）。
pub fn add_op(
    pres: &Presentation,
    slide: usize,
    shape_id: u32,
    choice: Choice,
) -> Result<Op, String> {
    let s = slide_of(pres, slide)?;
    if find_shape(&s.shapes, shape_id).is_none() {
        return Err(NO_SHAPE.to_string());
    }
    let mut steps = s.animation.clone();
    steps.push(AnimationStep {
        on_click: true,
        trigger_shape: None,
        effects: vec![Effect {
            shape_id,
            class: choice.class,
            kind: choice.kind,
            start: EffectStart::OnClick,
            delay_ms: 0,
            duration_ms: 500,
            motion_path: None,
            preset: None,
        }],
    });
    Ok(Op::SetAnimation { slide, steps })
}

/// 通し番号 `index` の効果を消す。空になった手順も消す。手順の先頭が無くなったら、次の効果が手順の開始を引き継ぐ。
pub fn delete_op(pres: &Presentation, slide: usize, index: usize) -> Result<Op, String> {
    let mut steps = slide_of(pres, slide)?.animation.clone();
    let (si, ei) = locate(&steps, index).ok_or_else(|| NO_EFFECT.to_string())?;
    let removed = steps[si].effects.remove(ei);
    if steps[si].effects.is_empty() {
        steps.remove(si);
    } else if ei == 0 {
        steps[si].effects[0].start = removed.start;
    }
    Ok(Op::SetAnimation { slide, steps })
}

/// 通し番号 `index` の効果を上（`up`）か下の効果と入れ替える。端では `None`。
pub fn move_op(
    pres: &Presentation,
    slide: usize,
    index: usize,
    up: bool,
) -> Result<Option<Op>, String> {
    let mut steps = slide_of(pres, slide)?.animation.clone();
    let Some(a) = locate(&steps, index) else {
        return Err(NO_EFFECT.to_string());
    };
    let other = if up {
        match index.checked_sub(1) {
            Some(o) => o,
            None => return Ok(None),
        }
    } else {
        index + 1
    };
    let Some(b) = locate(&steps, other) else {
        return Ok(None);
    };
    let (sa, sb) = (steps[a.0].effects[a.1].start, steps[b.0].effects[b.1].start);
    let ea = steps[a.0].effects[a.1].clone();
    let eb = std::mem::replace(&mut steps[b.0].effects[b.1], ea);
    steps[a.0].effects[a.1] = eb;
    steps[a.0].effects[a.1].start = sa;
    steps[b.0].effects[b.1].start = sb;
    Ok(Some(Op::SetAnimation { slide, steps }))
}

/// 遅れ・長さの上限（読み込みの丸めと同じ。ここを超える値は保存して読み直すと変わる）。
pub const DELAY_MAX_MS: u32 = 600_000;
pub const DURATION_MAX_MS: u32 = 60_000;
/// 遅れ・長さのボタン1回の増減。
pub const NUDGE_MS: u32 = 100;

/// 効果の編集の中身。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Start(EffectStart),
    DelayMs(u32),
    DurationMs(u32),
    Kind(Choice),
}

/// `v` を `NUDGE_MS` だけ増減する（0 と `max` で止める）。
pub fn nudge(v: u32, up: bool, max: u32) -> u32 {
    if up {
        v.saturating_add(NUDGE_MS).min(max)
    } else {
        v.saturating_sub(NUDGE_MS)
    }
}

/// 開始の切り替え順（クリック時 → 直前と同時 → 直前の後 → クリック時）。
pub fn next_start(s: EffectStart) -> EffectStart {
    match s {
        EffectStart::OnClick => EffectStart::WithPrevious,
        EffectStart::WithPrevious => EffectStart::AfterPrevious,
        _ => EffectStart::OnClick,
    }
}

/// 種類の切り替え順（`CHOICES` を一巡。今の種類が一覧に無ければ先頭）。
pub fn next_choice(class: EffectClass, kind: EffectKind) -> Choice {
    let at = CHOICES
        .iter()
        .position(|c| c.class == class && kind_label(c.kind) == kind_label(kind));
    CHOICES[at.map_or(0, |i| (i + 1) % CHOICES.len())]
}

/// ボタン・⌘K の1回分の編集（今の値から次の値を決める）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tweak {
    /// 開始を次へ。
    Start,
    /// 種類を `CHOICES` の次へ。
    Kind,
    /// 遅れを増やす（`true`）・減らす。
    Delay(bool),
    /// 長さを増やす・減らす。
    Duration(bool),
}

impl Tweak {
    pub const ALL: [Tweak; 6] = [
        Tweak::Start,
        Tweak::Kind,
        Tweak::Delay(true),
        Tweak::Delay(false),
        Tweak::Duration(true),
        Tweak::Duration(false),
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tweak::Start => "アニメーションの開始を切り替え",
            Tweak::Kind => "アニメーションの種類を切り替え",
            Tweak::Delay(true) => "アニメーションの遅れを増やす",
            Tweak::Delay(false) => "アニメーションの遅れを減らす",
            Tweak::Duration(true) => "アニメーションの長さを増やす",
            Tweak::Duration(false) => "アニメーションの長さを減らす",
        }
    }
}

/// 通し番号 `index` の効果への `Tweak` を `Op` にする。
pub fn tweak_op(pres: &Presentation, slide: usize, index: usize, t: Tweak) -> Result<Op, String> {
    let steps = &slide_of(pres, slide)?.animation;
    let (si, ei) = locate(steps, index).ok_or_else(|| NO_EFFECT.to_string())?;
    let e = &steps[si].effects[ei];
    let edit = match t {
        Tweak::Start => Edit::Start(next_start(e.start)),
        Tweak::Kind => Edit::Kind(next_choice(e.class, e.kind)),
        Tweak::Delay(up) => Edit::DelayMs(nudge(e.delay_ms, up, DELAY_MAX_MS)),
        Tweak::Duration(up) => Edit::DurationMs(nudge(e.duration_ms, up, DURATION_MAX_MS)),
    };
    edit_op(pres, slide, index, edit)
}

/// 通し番号 `index` の効果を編集する。手順の区切り（`on_click`・効果の並び）はそのまま。
/// 保存は主シーケンスの先頭の手順の `on_click` を先頭の効果の「開始」から読み直すので、そこだけ合わせる。
pub fn edit_op(pres: &Presentation, slide: usize, index: usize, edit: Edit) -> Result<Op, String> {
    let mut steps = slide_of(pres, slide)?.animation.clone();
    let (si, ei) = locate(&steps, index).ok_or_else(|| NO_EFFECT.to_string())?;
    let first_main = si == 0 && ei == 0 && steps[0].trigger_shape.is_none();
    let e = &mut steps[si].effects[ei];
    match edit {
        Edit::Start(s) => {
            e.start = s;
            if first_main {
                steps[0].on_click = s == EffectStart::OnClick;
            }
        }
        Edit::DelayMs(v) => e.delay_ms = v.min(DELAY_MAX_MS),
        Edit::DurationMs(v) => e.duration_ms = v.min(DURATION_MAX_MS),
        Edit::Kind(c) => {
            e.class = c.class;
            e.kind = c.kind;
            // 前の種類の書き戻し用の控えと軌跡は持ち越さない
            e.preset = None;
            e.motion_path = None;
        }
    }
    Ok(Op::SetAnimation { slide, steps })
}

/// 図形 `shape_id` の最後の効果の通し番号（⌘K の「削除」用）。
pub fn last_index_of(slide: Option<&Slide>, shape_id: u32) -> Option<usize> {
    let all: Vec<&Effect> = slide?.animation.iter().flat_map(|s| &s.effects).collect();
    all.iter().rposition(|e| e.shape_id == shape_id)
}

fn locate(steps: &[AnimationStep], mut index: usize) -> Option<(usize, usize)> {
    for (si, s) in steps.iter().enumerate() {
        if index < s.effects.len() {
            return Some((si, index));
        }
        index -= s.effects.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::edit::History;
    use ppew_core::model::{Geometry, SourceRef, Transform};

    /// 図形 id 1・2・3 を持つ1枚のスライド。
    fn pres() -> Presentation {
        let mut p = Presentation::default();
        let mut s = Slide::default();
        for id in 1..=3 {
            s.shapes.push(Shape {
                id,
                name: format!("図形{id}"),
                transform: Transform::default(),
                kind: ShapeKind::Geometry(Geometry::default()),
                source: SourceRef::default(),
                inherited: false,
                hyperlink: None,
                placeholder: None,
            });
        }
        p.slides.push(s);
        p
    }

    fn put(
        p: &mut Presentation,
        h: &mut History,
        f: impl FnOnce(&Presentation) -> Result<Op, String>,
    ) -> Result<(), String> {
        let op = f(p)?;
        h.apply(p, op).map_err(|e| e.to_string())
    }

    fn undo(p: &mut Presentation, h: &mut History) -> Result<(), String> {
        h.undo(p).map(|_| ()).map_err(|e| e.to_string())
    }

    fn starts(p: &Presentation) -> Vec<(u32, EffectStart)> {
        p.slides[0]
            .animation
            .iter()
            .flat_map(|s| s.effects.iter().map(|e| (e.shape_id, e.start)))
            .collect()
    }

    fn effect(id: u32, start: EffectStart) -> Effect {
        Effect {
            shape_id: id,
            class: EffectClass::Entrance,
            kind: EffectKind::Fade,
            start,
            delay_ms: 0,
            duration_ms: 500,
            motion_path: None,
            preset: None,
        }
    }

    #[test]
    fn animation_panel_add_list_undo() -> Result<(), String> {
        let mut p = pres();
        let mut h = History::new();
        assert!(rows(p.slides.first()).is_empty());
        put(&mut p, &mut h, |p| add_op(p, 0, 2, CHOICES[0]))?;
        put(&mut p, &mut h, |p| add_op(p, 0, 3, CHOICES[4]))?;
        let r = rows(p.slides.first());
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].shape, "図形2");
        assert_eq!(r[0].kind, "入場: フェード");
        assert_eq!(r[0].start, "クリック時");
        assert_eq!(r[1].kind, "強調: 回転");
        assert!(!r[0].can_up && r[0].can_down && r[1].can_up && !r[1].can_down);
        undo(&mut p, &mut h)?;
        assert_eq!(rows(p.slides.first()).len(), 1);
        undo(&mut p, &mut h)?;
        assert!(p.slides[0].animation.is_empty());
        Ok(())
    }

    #[test]
    fn animation_panel_add_unknown_shape_or_slide() {
        let p = pres();
        assert_eq!(add_op(&p, 0, 99, CHOICES[0]), Err(NO_SHAPE.to_string()));
        assert_eq!(add_op(&p, 5, 1, CHOICES[0]), Err(NO_SLIDE.to_string()));
    }

    #[test]
    fn animation_panel_delete_and_handover() -> Result<(), String> {
        let mut p = pres();
        let mut h = History::new();
        p.slides[0].animation = vec![AnimationStep {
            on_click: true,
            trigger_shape: None,
            effects: vec![
                effect(1, EffectStart::OnClick),
                effect(2, EffectStart::WithPrevious),
                effect(3, EffectStart::AfterPrevious),
            ],
        }];
        put(&mut p, &mut h, |p| delete_op(p, 0, 0))?;
        // 先頭が消えたら次の効果が「クリック時」を引き継ぐ
        assert_eq!(
            starts(&p),
            vec![(2, EffectStart::OnClick), (3, EffectStart::AfterPrevious)]
        );
        put(&mut p, &mut h, |p| delete_op(p, 0, 0))?;
        put(&mut p, &mut h, |p| delete_op(p, 0, 0))?;
        assert!(p.slides[0].animation.is_empty());
        assert_eq!(delete_op(&p, 0, 0), Err(NO_EFFECT.to_string()));
        undo(&mut p, &mut h)?;
        assert_eq!(starts(&p), vec![(3, EffectStart::OnClick)]);
        Ok(())
    }

    #[test]
    fn animation_panel_move_keeps_slots() -> Result<(), String> {
        let mut p = pres();
        let mut h = History::new();
        for id in [1, 2] {
            put(&mut p, &mut h, |p| add_op(p, 0, id, CHOICES[0]))?;
        }
        assert_eq!(move_op(&p, 0, 0, true)?, None);
        assert_eq!(move_op(&p, 0, 1, false)?, None);
        put(&mut p, &mut h, |p| {
            move_op(p, 0, 1, true)?.ok_or("none".to_string())
        })?;
        assert_eq!(
            starts(&p),
            vec![(2, EffectStart::OnClick), (1, EffectStart::OnClick)]
        );
        assert_eq!(p.slides[0].animation.len(), 2);
        undo(&mut p, &mut h)?;
        assert_eq!(starts(&p)[0].0, 1);
        Ok(())
    }

    #[test]
    fn animation_panel_edit_fields_undo() -> Result<(), String> {
        let mut p = pres();
        let mut h = History::new();
        put(&mut p, &mut h, |p| add_op(p, 0, 1, CHOICES[0]))?;
        put(&mut p, &mut h, |p| add_op(p, 0, 2, CHOICES[0]))?;
        let e = |i, ed| move |p: &Presentation| edit_op(p, 0, i, ed);
        put(&mut p, &mut h, e(1, Edit::Start(EffectStart::WithPrevious)))?;
        put(&mut p, &mut h, e(1, Edit::DelayMs(700)))?;
        put(&mut p, &mut h, e(1, Edit::DurationMs(99_999)))?;
        put(&mut p, &mut h, e(1, Edit::Kind(CHOICES[6])))?;
        let x = &p.slides[0].animation[1].effects[0];
        assert_eq!(
            (x.start, x.delay_ms, x.duration_ms, x.class),
            (
                EffectStart::WithPrevious,
                700,
                DURATION_MAX_MS,
                EffectClass::Exit
            )
        );
        // 手順の区切りは変わらない
        assert_eq!(p.slides[0].animation.len(), 2);
        // 先頭の効果の開始は、先頭の手順の on_click に反映される
        put(
            &mut p,
            &mut h,
            e(0, Edit::Start(EffectStart::AfterPrevious)),
        )?;
        assert!(!p.slides[0].animation[0].on_click);
        for _ in 0..5 {
            undo(&mut p, &mut h)?;
        }
        assert!(p.slides[0].animation[0].on_click);
        assert_eq!(p.slides[0].animation[1].effects[0].delay_ms, 0);
        assert_eq!(
            edit_op(&p, 0, 9, Edit::DelayMs(1)),
            Err(NO_EFFECT.to_string())
        );
        Ok(())
    }

    #[test]
    fn animation_panel_tweak_ops() -> Result<(), String> {
        let mut p = pres();
        let mut h = History::new();
        put(&mut p, &mut h, |p| add_op(p, 0, 1, CHOICES[0]))?;
        for t in Tweak::ALL {
            put(&mut p, &mut h, |p| tweak_op(p, 0, 0, t))?;
        }
        let e = &p.slides[0].animation[0].effects[0];
        // 遅れ +100 -100、長さ +100 -100 は元に戻り、開始・種類は次へ進む
        assert_eq!((e.delay_ms, e.duration_ms), (0, 500));
        assert_eq!(e.start, EffectStart::WithPrevious);
        assert_eq!((e.class, e.kind), (CHOICES[1].class, CHOICES[1].kind));
        assert_eq!(tweak_op(&p, 0, 5, Tweak::Start), Err(NO_EFFECT.to_string()));
        Ok(())
    }

    #[test]
    fn animation_panel_cycles_and_nudge() {
        assert_eq!(next_start(EffectStart::AfterPrevious), EffectStart::OnClick);
        assert_eq!(nudge(50, false, 1000), 0);
        assert_eq!(nudge(950, true, 1000), 1000);
        let mut c = CHOICES[0];
        for _ in 0..CHOICES.len() {
            c = next_choice(c.class, c.kind);
        }
        assert_eq!(c, CHOICES[0]);
        assert_eq!(
            next_choice(EffectClass::Entrance, EffectKind::FlyIn(Direction::Up)),
            CHOICES[2]
        );
        assert_eq!(
            next_choice(EffectClass::Path, EffectKind::Motion),
            CHOICES[0]
        );
    }

    #[test]
    fn animation_panel_last_index_of() -> Result<(), String> {
        let mut p = pres();
        let mut h = History::new();
        for id in [1, 2, 1] {
            put(&mut p, &mut h, |p| add_op(p, 0, id, CHOICES[0]))?;
        }
        assert_eq!(last_index_of(p.slides.first(), 1), Some(2));
        assert_eq!(last_index_of(p.slides.first(), 2), Some(1));
        assert_eq!(last_index_of(p.slides.first(), 3), None);
        Ok(())
    }

    /// `CHOICES` の全項目を、開始・遅れ・長さを変えて足して保存し、読み直すと同じ手順の列になる。
    #[test]
    fn animation_panel_save_all_choices() -> Result<(), String> {
        use ppew_core::package::{Limits, open_package_bytes};
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
        let load = |bytes: Vec<u8>| -> Result<_, String> {
            let pkg = open_package_bytes(bytes, &Limits::default()).map_err(|e| e.to_string())?;
            let pres = ppew_ooxml::load_presentation(&pkg).map_err(|e| e.to_string())?;
            Ok((pkg, pres))
        };
        for name in ["animation.pptx", "animation_effects.pptx"] {
            let bytes = std::fs::read(dir.join(name)).map_err(|e| e.to_string())?;
            let (pkg, base) = load(bytes)?;
            let id = base.slides[0].shapes.first().ok_or("no shape")?.id;
            let mut pres = base.clone();
            let mut h = History::new();
            let starts = [
                EffectStart::OnClick,
                EffectStart::WithPrevious,
                EffectStart::AfterPrevious,
            ];
            for (n, c) in CHOICES.into_iter().enumerate() {
                let probe = |ed: &[Edit]| -> Result<(), String> {
                    let (mut p, mut h) = (base.clone(), History::new());
                    put(&mut p, &mut h, |p| add_op(p, 0, id, c))?;
                    for &e in ed {
                        put(&mut p, &mut h, |p| {
                            edit_op(p, 0, rows(p.slides.first()).len() - 1, e)
                        })?;
                    }
                    ppew_ooxml::save_presentation_to_vec(&pkg, &base, &p)
                        .map(|_| ())
                        .map_err(|e| format!("{name} {} {ed:?}: {e}", c.label))
                };
                probe(&[])?;
                probe(&[Edit::DurationMs(300 + 100 * n as u32)])?;
                probe(&[Edit::DelayMs(100 * n as u32)])?;
                probe(&[Edit::Start(starts[n % 3])])?;
                put(&mut pres, &mut h, |p| add_op(p, 0, id, c))?;
                let at = rows(pres.slides.first()).len() - 1;
                for ed in [
                    Edit::Start(starts[n % 3]),
                    Edit::DelayMs(100 * n as u32),
                    Edit::DurationMs(300 + 100 * n as u32),
                ] {
                    put(&mut pres, &mut h, |p| edit_op(p, 0, at, ed))?;
                }
            }
            let out = ppew_ooxml::save_presentation_to_vec(&pkg, &base, &pres)
                .map_err(|e| format!("{name}: {e}"))?;
            let (_, back) = load(out)?;
            let norm = |p: &Presentation| -> Vec<AnimationStep> {
                let mut v = p.slides[0].animation.clone();
                for e in v.iter_mut().flat_map(|s| s.effects.iter_mut()) {
                    e.preset = None;
                }
                v
            };
            assert_eq!(norm(&back), norm(&pres), "{name}");
        }
        Ok(())
    }

    #[test]
    fn animation_panel_labels_are_fixed() {
        assert_eq!(class_label(EffectClass::Entrance), "入場");
        assert_eq!(class_label(EffectClass::Exit), "退場");
        assert_eq!(class_label(EffectClass::Emphasis), "強調");
        assert_eq!(class_label(EffectClass::Path), "軌跡");
        let d = ppew_core::model::Direction::Left;
        for (k, want) in [
            (EffectKind::Fade, "フェード"),
            (EffectKind::FlyIn(d), "スライドイン"),
            (EffectKind::Zoom, "ズーム"),
            (EffectKind::Appear, "表示"),
            (EffectKind::Spin { by: 0 }, "回転"),
            (EffectKind::Scale { by_x: 0, by_y: 0 }, "拡大・縮小"),
            (EffectKind::ColorChange, "色の変化"),
            (EffectKind::Motion, "軌跡"),
            (EffectKind::Other(1), "その他"),
        ] {
            assert_eq!(kind_label(k), want);
        }
        assert_eq!(start_label(EffectStart::OnClick), "クリック時");
        assert_eq!(start_label(EffectStart::WithPrevious), "直前と同時");
        assert_eq!(start_label(EffectStart::AfterPrevious), "直前の後");
    }

    #[test]
    fn animation_panel_flags_unsupported_rows() {
        let mut p = pres();
        let mut o = effect(1, EffectStart::OnClick);
        o.kind = EffectKind::Other(7);
        let mut c = effect(2, EffectStart::OnClick);
        c.class = EffectClass::Other;
        let ok = effect(3, EffectStart::OnClick);
        p.slides[0].animation = vec![AnimationStep {
            effects: vec![o, c, ok],
            on_click: true,
            trigger_shape: None,
        }];
        let flags: Vec<bool> = rows(p.slides.first())
            .iter()
            .map(|r| r.unsupported)
            .collect();
        assert_eq!(flags, [true, true, false]);
    }

    #[test]
    fn animation_panel_next_start_cycles() {
        assert_eq!(next_start(EffectStart::OnClick), EffectStart::WithPrevious);
        assert_eq!(
            next_start(EffectStart::WithPrevious),
            EffectStart::AfterPrevious
        );
        assert_eq!(next_start(EffectStart::AfterPrevious), EffectStart::OnClick);
    }

    #[test]
    fn animation_panel_finds_shapes_in_groups_and_names_them() {
        let p = pres();
        let mut grp = p.slides[0].shapes[0].clone();
        grp.id = 10;
        grp.name = String::new();
        let mut child = p.slides[0].shapes[1].clone();
        child.id = 11;
        child.name = "子".into();
        let mut bare = child.clone();
        bare.id = 12;
        bare.name = String::new();
        grp.kind = ShapeKind::Group {
            child_rect: Default::default(),
            children: vec![child, bare],
        };
        let slide = Slide {
            shapes: vec![grp],
            ..Slide::default()
        };
        assert_eq!(find_shape(&slide.shapes, 11).map(|s| s.id), Some(11));
        assert_eq!(find_shape(&slide.shapes, 10).map(|s| s.id), Some(10));
        assert!(find_shape(&slide.shapes, 99).is_none());
        assert_eq!(shape_name(&slide, 11), "子");
        assert_eq!(shape_name(&slide, 12), "図形 12");
        assert_eq!(shape_name(&slide, 99), UNKNOWN_SHAPE);
    }
}

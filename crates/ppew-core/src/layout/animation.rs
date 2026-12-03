//! 入場・退場の見た目の計算（M9-T02-a）。時刻を渡すだけの純粋な関数。描き方は呼び出し側が決める。
//!
//! 時刻 `t_ms` は効果の開始（手順の開始）からの経過。`delay_ms` より前は開始前、
//! `delay_ms + duration_ms` 以降は終了後（ちょうどは終了後）。
//! 入場は開始前が隠れ・終了後が元の姿、退場は逆。強調は見えたまま回転・拡大が進む。軌跡は経路に沿って動く。未知の種類は変化なし。

use crate::model::{Direction, Effect, EffectClass, EffectKind, Emu, Rect};

/// 図形を元の位置・大きさ・不透明から変える量。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimState {
    /// 元の位置からのずれ（EMU）。
    pub dx: i64,
    pub dy: i64,
    /// 図形の中心を基準にした横・縦の拡大率（1.0 が元）。
    pub scale_x: f32,
    pub scale_y: f32,
    /// 図形の中心まわりの回転（度。時計回りが正、0 が元）。
    pub rotation_deg: f32,
    /// 0.0（透明）〜 1.0（不透明）。
    pub opacity: f32,
    /// 描くか。隠れているときは false（画面外に出た FlyIn も含む）。
    pub visible: bool,
}

impl AnimState {
    pub const IDENTITY: AnimState = AnimState {
        dx: 0,
        dy: 0,
        scale_x: 1.0,
        scale_y: 1.0,
        rotation_deg: 0.0,
        opacity: 1.0,
        visible: true,
    };
}

/// `effect` を `t_ms` の時点で `rect`（元の矩形）に当てた見た目。`slide` はスライドの幅・高さ（FlyIn の移動距離）。
pub fn anim_state(effect: &Effect, rect: Rect, slide: (Emu, Emu), t_ms: i64) -> AnimState {
    let (delay, dur) = (i64::from(effect.delay_ms), i64::from(effect.duration_ms));
    let entrance = match effect.class {
        EffectClass::Entrance => true,
        EffectClass::Exit => false,
        EffectClass::Emphasis => {
            // 見えたまま。開始前は元の姿、終了後は最終状態のまま。shortcut: fill 属性は無視、線形。
            let p = if t_ms < delay {
                0.0
            } else if t_ms >= delay + dur {
                1.0
            } else {
                (t_ms - delay) as f32 / dur as f32
            };
            let mut s = AnimState::IDENTITY;
            match effect.kind {
                EffectKind::Spin { by } => s.rotation_deg = by as f32 / 60000.0 * p,
                EffectKind::Scale { by_x, by_y } => {
                    s.scale_x = 1.0 + by_x as f32 / 100_000.0 * p;
                    s.scale_y = 1.0 + by_y as f32 / 100_000.0 * p;
                }
                _ => {} // ColorChange ほかは変化なし
            }
            return s;
        }
        EffectClass::Path => return motion_state(effect, slide, t_ms),
        _ => return AnimState::IDENTITY,
    };
    // 見えている度合い 0.0（隠れ）〜 1.0（元の姿）。shortcut: 線形、イージングは製品化のとき。
    let progress = if t_ms < delay {
        0.0
    } else if t_ms >= delay + dur {
        1.0
    } else {
        (t_ms - delay) as f32 / dur as f32
    };
    let v = if entrance { progress } else { 1.0 - progress };
    let mut s = AnimState {
        visible: v > 0.0,
        ..AnimState::IDENTITY
    };
    let gap = 1.0 - v;
    match effect.kind {
        EffectKind::Appear => {}
        EffectKind::Fade => s.opacity = v,
        EffectKind::Zoom => {
            s.scale_x = v;
            s.scale_y = v;
            s.opacity = v;
        }
        EffectKind::FlyIn(dir) => {
            // 完全に画面の外（元の矩形がスライドの端の外）から入る。
            let far = match dir {
                Direction::Left => -(rect.x.0 + rect.width.0),
                Direction::Right => slide.0.0 - rect.x.0,
                Direction::Up => -(rect.y.0 + rect.height.0),
                Direction::Down => slide.1.0 - rect.y.0,
            };
            let off = (far as f64 * f64::from(gap)).round() as i64;
            match dir {
                Direction::Left | Direction::Right => s.dx = off,
                Direction::Up | Direction::Down => s.dy = off,
            }
        }
        _ => return AnimState::IDENTITY,
    }
    s
}

/// 軌跡。経路の長さに沿った等速。開始前は元の位置、終了後は経路の終点のまま。
fn motion_state(effect: &Effect, slide: (Emu, Emu), t_ms: i64) -> AnimState {
    let (delay, dur) = (i64::from(effect.delay_ms), i64::from(effect.duration_ms));
    let Some(pts) = effect.motion_path.as_deref().and_then(parse_path) else {
        return AnimState::IDENTITY;
    };
    let p = if t_ms < delay {
        0.0
    } else if t_ms >= delay + dur {
        1.0
    } else {
        (t_ms - delay) as f64 / dur as f64
    };
    let total: f64 = pts.windows(2).map(|w| seg_len(w[0], w[1])).sum();
    let mut want = total * p;
    let mut pos = pts[0];
    for w in pts.windows(2) {
        let l = seg_len(w[0], w[1]);
        if want <= l && l > 0.0 {
            let f = want / l;
            pos = (
                w[0].0 + (w[1].0 - w[0].0) * f,
                w[0].1 + (w[1].1 - w[0].1) * f,
            );
            break;
        }
        want -= l;
        pos = w[1];
    }
    AnimState {
        dx: (pos.0 * slide.0.0 as f64).round() as i64,
        dy: (pos.1 * slide.1.0 as f64).round() as i64,
        ..AnimState::IDENTITY
    }
}

fn seg_len(a: (f64, f64), b: (f64, f64)) -> f64 {
    (b.0 - a.0).hypot(b.1 - a.1)
}

/// path の点数の上限（巨大な文字列でメモリを使い切らせない）。超えたら `None`。
const MAX_PATH_POINTS: usize = 10_000;

/// `p:animMotion/@path` を折れ線にする。shortcut: M・L・C（と小文字の相対）・Z・E だけ。座標の単位は
/// スライド幅・高さに対する割合と仮定（API-NOTES では不明）。C は 16 分割。起点は 0,0 のまま（origin 属性は不明）。
/// 読めない文字列・点が 2 つ未満は `None`（変化なし）。
fn parse_path(s: &str) -> Option<Vec<(f64, f64)>> {
    let mut pts: Vec<(f64, f64)> = Vec::new();
    let mut toks = s.split_whitespace().peekable();
    let (mut cur, mut start) = ((0.0, 0.0), (0.0, 0.0));
    while let Some(cmd) = toks.next() {
        if pts.len() > MAX_PATH_POINTS {
            return None;
        }
        let rel = cmd.chars().all(|c| c.is_ascii_lowercase());
        let n = match cmd.to_ascii_uppercase().as_str() {
            "M" | "L" => 1,
            "C" => 3,
            "Z" => {
                pts.push(start);
                cur = start;
                continue;
            }
            "E" => break,
            _ => return None,
        };
        let mut v = Vec::new();
        for _ in 0..n {
            let x: f64 = toks.next()?.parse().ok()?;
            let y: f64 = toks.next()?.parse().ok()?;
            if !(x.is_finite() && y.is_finite()) {
                return None;
            }
            v.push(if rel { (cur.0 + x, cur.1 + y) } else { (x, y) });
        }
        if cmd.eq_ignore_ascii_case("C") {
            let (p0, p1, p2, p3) = (cur, v[0], v[1], v[2]);
            for i in 1..=16 {
                let t = f64::from(i) / 16.0;
                let u = 1.0 - t;
                let f = |a: f64, b: f64, c: f64, d: f64| {
                    u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
                };
                pts.push((f(p0.0, p1.0, p2.0, p3.0), f(p0.1, p1.1, p2.1, p3.1)));
            }
        } else {
            pts.push(v[0]);
            if cmd.eq_ignore_ascii_case("M") {
                start = v[0];
            }
        }
        cur = v[n - 1];
    }
    (2..=MAX_PATH_POINTS).contains(&pts.len()).then_some(pts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_point_cap() {
        let l = |n: usize| "L 0.1 0.1 ".repeat(n);
        assert!(parse_path(&l(MAX_PATH_POINTS)).is_some());
        assert!(parse_path(&l(MAX_PATH_POINTS + 1)).is_none());
        // 判定は各コマンドの前に行う: ちょうど上限の点数のあとに続く E は受け付ける。
        assert!(parse_path(&(l(MAX_PATH_POINTS) + "E")).is_some());
        assert!(parse_path(&(l(MAX_PATH_POINTS) + "Z")).is_none());
    }
    use crate::model::EffectStart;

    fn eff(class: EffectClass, kind: EffectKind) -> Effect {
        Effect {
            shape_id: 1,
            class,
            kind,
            start: EffectStart::OnClick,
            delay_ms: 100,
            duration_ms: 400,
            motion_path: None,
            preset: None,
        }
    }
    const R: Rect = Rect {
        x: Emu(1000),
        y: Emu(2000),
        width: Emu(3000),
        height: Emu(500),
    };
    const SL: (Emu, Emu) = (Emu(10000), Emu(8000));
    fn st(e: &Effect, t: i64) -> AnimState {
        anim_state(e, R, SL, t)
    }

    #[test]
    fn fade_in_boundaries() {
        let e = eff(EffectClass::Entrance, EffectKind::Fade);
        assert!(!st(&e, 0).visible);
        assert!(!st(&e, 100).visible); // 開始ちょうどはまだ透明
        assert!(st(&e, 101).visible);
        assert_eq!(st(&e, 300).opacity, 0.5);
        assert!(st(&e, 499).opacity < 1.0);
        assert_eq!(st(&e, 500), AnimState::IDENTITY); // 終了ちょうど
        assert_eq!(st(&e, 10_000), AnimState::IDENTITY);
    }

    #[test]
    fn fade_out_is_reverse() {
        let e = eff(EffectClass::Exit, EffectKind::Fade);
        assert_eq!(st(&e, 99), AnimState::IDENTITY);
        assert_eq!(st(&e, 100), AnimState::IDENTITY);
        assert_eq!(st(&e, 300).opacity, 0.5);
        assert!(st(&e, 499).visible);
        assert!(!st(&e, 500).visible);
    }

    #[test]
    fn appear_shows_from_delay() {
        let mut e = eff(EffectClass::Entrance, EffectKind::Appear);
        e.duration_ms = 0;
        assert!(!st(&e, 99).visible);
        assert_eq!(st(&e, 100), AnimState::IDENTITY);
        e.class = EffectClass::Exit;
        assert!(st(&e, 99).visible);
        assert!(!st(&e, 100).visible);
    }

    #[test]
    fn zoom() {
        let e = eff(EffectClass::Entrance, EffectKind::Zoom);
        assert!(!st(&e, 100).visible);
        let s = st(&e, 300);
        assert_eq!((s.scale_x, s.scale_y, s.opacity), (0.5, 0.5, 0.5));
        assert_eq!(st(&e, 500).scale_x, 1.0);
        let x = eff(EffectClass::Exit, EffectKind::Zoom);
        assert_eq!(st(&x, 300).scale_y, 0.5);
        assert!(!st(&x, 500).visible);
    }

    #[test]
    fn fly_in_distances() {
        let d = |dir, t| {
            let s = st(&eff(EffectClass::Entrance, EffectKind::FlyIn(dir)), t);
            (s.dx, s.dy, s.visible, s.opacity)
        };
        assert_eq!(d(Direction::Left, 50), (-4000, 0, false, 1.0));
        assert_eq!(d(Direction::Left, 300), (-2000, 0, true, 1.0));
        assert_eq!(d(Direction::Right, 300), (4500, 0, true, 1.0)); // (10000-1000)/2
        assert_eq!(d(Direction::Up, 300), (0, -1250, true, 1.0));
        assert_eq!(d(Direction::Down, 300), (0, 3000, true, 1.0)); // (8000-2000)/2
        assert_eq!(d(Direction::Down, 500), (0, 0, true, 1.0));
        assert_eq!(d(Direction::Down, 499).1, 15); // 6000 * 0.0025
    }

    #[test]
    fn fly_out_leaves_screen() {
        let e = eff(EffectClass::Exit, EffectKind::FlyIn(Direction::Left));
        assert_eq!(st(&e, 100), AnimState::IDENTITY);
        assert_eq!(st(&e, 300).dx, -2000);
        assert!(!st(&e, 500).visible);
    }

    #[test]
    fn other_classes_and_kinds_unchanged() {
        assert_eq!(
            st(&eff(EffectClass::Other, EffectKind::Fade), 0),
            AnimState::IDENTITY
        );
        assert_eq!(
            st(&eff(EffectClass::Entrance, EffectKind::Motion), 0),
            AnimState::IDENTITY
        );
    }

    #[test]
    fn emphasis_spin() {
        let rot = |by, t| st(&eff(EffectClass::Emphasis, EffectKind::Spin { by }), t);
        assert_eq!(rot(21_600_000, 0), AnimState::IDENTITY);
        assert_eq!(rot(21_600_000, 100), AnimState::IDENTITY); // 開始ちょうど
        assert_eq!(rot(21_600_000, 101).rotation_deg, 0.9);
        assert_eq!(rot(21_600_000, 300).rotation_deg, 180.0);
        assert!(rot(21_600_000, 499).rotation_deg < 360.0);
        assert_eq!(rot(21_600_000, 500).rotation_deg, 360.0); // 終了ちょうど
        assert_eq!(rot(21_600_000, 9999).rotation_deg, 360.0); // 最終状態のまま
        assert_eq!(rot(-5_400_000, 300).rotation_deg, -45.0);
        assert!(rot(21_600_000, 300).visible);
    }

    #[test]
    fn emphasis_scale_and_color() {
        let sc = |bx, by, t| {
            let s = st(
                &eff(
                    EffectClass::Emphasis,
                    EffectKind::Scale { by_x: bx, by_y: by },
                ),
                t,
            );
            (s.scale_x, s.scale_y, s.visible)
        };
        assert_eq!(sc(50_000, -50_000, 99), (1.0, 1.0, true));
        assert_eq!(sc(50_000, -50_000, 100), (1.0, 1.0, true));
        assert_eq!(sc(50_000, -50_000, 300), (1.25, 0.75, true));
        assert_eq!(sc(50_000, -50_000, 500), (1.5, 0.5, true));
        assert_eq!(sc(50_000, -50_000, 9999), (1.5, 0.5, true));
        let c = eff(EffectClass::Emphasis, EffectKind::ColorChange);
        assert_eq!(st(&c, 300), AnimState::IDENTITY);
    }

    fn path(p: &str, t: i64) -> (i64, i64) {
        let mut e = eff(EffectClass::Path, EffectKind::Motion);
        e.motion_path = Some(p.into());
        let s = st(&e, t);
        assert!(s.visible && s.opacity == 1.0);
        (s.dx, s.dy)
    }

    #[test]
    fn motion_polyline() {
        // SL = 10000x8000。M 0 0 L 0.5 0 L 0.5 0.5 E : 長さ 1.0 のうち前半 0.5 が横、後半が縦。
        let p = "M 0 0 L 0.5 0 L 0.5 0.5 E";
        assert_eq!(path(p, 0), (0, 0));
        assert_eq!(path(p, 100), (0, 0)); // 開始ちょうど
        assert_eq!(path(p, 200), (2500, 0)); // 進み 0.25
        assert_eq!(path(p, 300), (5000, 0)); // 折れ点
        assert_eq!(path(p, 400), (5000, 2000)); // 進み 0.75
        assert_eq!(path(p, 499), (5000, 3980)); // 終了の 1ms 前
        assert_eq!(path(p, 500), (5000, 4000)); // 終了ちょうど
        assert_eq!(path(p, 9999), (5000, 4000));
    }

    #[test]
    fn motion_diagonal_distance_uses_y_difference() {
        // 斜め(0.3,0.4)=長さ 0.5、続いて縦 0.4（始点 y が 0 でない区間）。全長 0.9。
        let p = "M 0 0 L 0.3 0.4 L 0.3 0.8 E";
        assert_eq!(path(p, 300), (2700, 2880)); // 進み 0.5 = 0.45、斜め区間の 0.9
        assert_eq!(path(p, 400), (3000, 4600)); // 進み 0.75 = 0.675、縦区間に 0.175
    }

    #[test]
    fn motion_relative_close_and_curve() {
        assert_eq!(path("m 0 0 l 0.2 0 l 0 0.1", 500), (2000, 800));
        assert_eq!(path("M 0 0 L 0.1 0 Z", 500), (0, 0)); // 閉じて始点へ戻る
        // 直線上の制御点の C は直線と同じ（等速）。
        assert_eq!(path("M 0 0 C 0.1 0 0.2 0 0.4 0", 300), (2000, 0));
    }

    #[test]
    fn motion_bad_path_is_unchanged() {
        for p in [
            "",
            "M 0 0",
            "M 0",
            "X 1 2",
            "M a b L 1 1",
            "M 0 0 L 1",
            "M 0 0 L NaN 1",
        ] {
            assert_eq!(path(p, 300), (0, 0), "{p}");
        }
        let e = eff(EffectClass::Path, EffectKind::Motion); // 経路なし
        assert_eq!(st(&e, 300), AnimState::IDENTITY);
    }

    #[test]
    fn zero_duration_boundary_is_end_state() {
        // 長さ 0 では開始ちょうどが終了後（`t < delay` の境界）。
        let mut e = eff(EffectClass::Emphasis, EffectKind::Spin { by: 21_600_000 });
        e.duration_ms = 0;
        assert_eq!(st(&e, 99).rotation_deg, 0.0);
        assert_eq!(st(&e, 100).rotation_deg, 360.0);
        let mut m = eff(EffectClass::Path, EffectKind::Motion);
        m.duration_ms = 0;
        m.motion_path = Some("M 0 0 L 0.5 0".into());
        assert_eq!(st(&m, 99).dx, 0);
        assert_eq!(st(&m, 100).dx, 5000);
    }

    #[test]
    fn motion_offset_segments_and_zero_length() {
        // 始点が 0 でない線分（座標の引き算を固定）。
        assert_eq!(path("M 0 0.1 L 0 0.3", 300), (0, 1600));
        assert_eq!(path("M 0.1 0 L 0.3 0 L 0.3 0.2", 300), (3000, 0));
        // 長さ 0 の線分は飛ばす。
        assert_eq!(path("M 0.3 0 L 0.3 0 L 0.5 0", 100), (3000, 0));
    }

    #[test]
    fn motion_close_and_curve_values() {
        assert_eq!(path("M 0.2 0.1 L 0.4 0.1 Z", 500), (2000, 800));
        // Z の後の相対座標は始点から。
        assert_eq!(path("M 0.2 0 L 0.4 0 Z l 0.1 0", 500), (3000, 0));
        // 左右対称の曲線の中点（t=0.5 の頂点）。
        assert_eq!(
            path("M 0.1 0.1 C 0.1 0.3 0.5 0.3 0.5 0.1", 300),
            (3000, 2000)
        );
    }

    #[test]
    fn motion_zero_delay_runs_over_duration() {
        let mut m = eff(EffectClass::Path, EffectKind::Motion);
        m.delay_ms = 0;
        m.motion_path = Some("M 0 0 L 0.5 0".into());
        assert_eq!(st(&m, 200).dx, 2500);
    }
}

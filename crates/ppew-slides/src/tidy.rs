//! ばらつきをそろえる（UX-05）の「見つける」所。小さなずれ（位置・大きさ・間は 0.25cm 以内、
//! 文字は 2pt 以内）だけを出し、直すのは既存の整列（`selection_transform::align`）と編集操作。
//!
//! shortcut: 見るのはスライド直下の回っていない図形だけ（グループの中・表の中は見ない）。
//! 見出しは、同じ大きさの箱が並ぶときの各箱の1段落目の1つ目のラン。書体の違いは見ない。

use std::collections::{BTreeMap, BTreeSet};

use ppew_core::edit::{Op, ShapeAddr, TextTarget};
use ppew_core::model::{Emu, Presentation, Rect, Shape, TextBody};

use crate::selection_transform::{Align, align};

/// 位置・大きさ・間のずれとみなす幅（0.25cm）。
pub const TOL: i64 = 90_000;
/// 文字の大きさの食い違いとみなす幅（2pt、1/100 pt）。
pub const TEXT_TOL: i64 = 200;
/// これ以下の違いは見えないので同じとみなす（0.001cm）。
const EPS: i64 = 360;

/// スライドと図形の番号。
pub type At = (usize, usize);

#[derive(Clone, Debug, PartialEq)]
pub enum Fix {
    Top(Vec<At>, i64),
    Size(Vec<At>, i64, i64),
    /// 1枚の中の並び（両端は動かさない）。`true` は左右。
    Gap(usize, Vec<usize>, bool),
    /// 1段落目の文字の大きさ。食い違いの幅の中のランだけを変える。
    Text(Vec<At>, u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    /// 何がずれていて、何にそろえるか。
    pub label: String,
    pub fix: Fix,
}

/// 値の近いものをまとめる（まとまりの中の最大と最小の差が `tol` 以内）。
fn clusters<T: Copy>(mut v: Vec<(T, i64)>, tol: i64) -> Vec<Vec<(T, i64)>> {
    v.sort_by_key(|x| x.1);
    let mut out: Vec<Vec<(T, i64)>> = Vec::new();
    for x in v {
        match out.last_mut() {
            Some(c) if x.1 - c[0].1 <= tol => c.push(x),
            _ => out.push(vec![x]),
        }
    }
    out
}

/// まとまりがそろっていなければ、いちばん多い値（同じ数なら小さい方）。
fn target<T>(c: &[(T, i64)], eps: i64) -> Option<i64> {
    let (min, max) = (c.first()?.1, c.last()?.1);
    if max - min <= eps {
        return None;
    }
    let count = |v| c.iter().filter(|x| x.1 == v).count();
    c.iter()
        .map(|x| x.1)
        .reduce(|best, v| if count(v) > count(best) { v } else { best })
}

fn is_title(s: &Shape) -> bool {
    s.placeholder
        .as_ref()
        .is_some_and(|p| p.kind == "title" || p.kind == "ctrTitle")
}

/// そろえる相手になる図形（線は大きさが 0 なので外れる）。
fn movable(s: &Shape) -> bool {
    let r = s.transform.rect;
    !s.inherited && s.transform.rotation == 0 && r.width.0 > 0 && r.height.0 > 0
}

fn body(s: &Shape) -> Option<&TextBody> {
    match &s.kind {
        ppew_core::model::ShapeKind::Geometry(g) => g.text.as_ref(),
        _ => None,
    }
}

fn first_size(s: &Shape) -> Option<i64> {
    let run = body(s)?.paragraphs.first()?.runs.first()?;
    (!run.text.is_empty()).then(|| i64::from(run.props.size))
}

fn cm(v: i64) -> String {
    format!("{:.2}cm", v as f64 / 360_000.0)
}

/// 「2・4枚目」。
fn pages(at: impl IntoIterator<Item = usize>) -> String {
    let set: BTreeSet<usize> = at.into_iter().collect();
    let list: Vec<String> = set.iter().map(|i| (i + 1).to_string()).collect();
    format!("{}枚目", list.join("・"))
}

/// まとまりのうち `to` と違う物を1件にする。
fn off<T: Copy>(c: &[(T, i64)], to: i64) -> usize {
    c.iter().filter(|x| x.1 != to).count()
}

pub fn find(pres: &Presentation) -> Vec<Finding> {
    let mut out = Vec::new();
    title_findings(pres, &mut out);
    for (i, slide) in pres.slides.iter().enumerate() {
        let shapes: Vec<(usize, &Shape)> = slide
            .shapes
            .iter()
            .enumerate()
            .filter(|(_, s)| movable(s))
            .collect();
        let boxes: Vec<(usize, &Shape)> = shapes
            .iter()
            .copied()
            .filter(|(_, s)| !is_title(s))
            .collect();
        let page = i + 1;
        // 上の位置
        let tops = boxes.iter().map(|&(k, s)| (k, s.transform.rect.y.0));
        for c in clusters(tops.collect(), TOL) {
            let Some(to) = target(&c, EPS) else { continue };
            out.push(Finding {
                label: format!(
                    "{page}枚目: 上の位置が少し違う箱が {}個。上から {} にそろえる",
                    off(&c, to),
                    cm(to)
                ),
                fix: Fix::Top(c.iter().map(|&(k, _)| (i, k)).collect(), to),
            });
        }
        // 箱の大きさ（幅と高さがどちらも近いものどうし）
        let widths = boxes.iter().map(|&(k, s)| (k, s.transform.rect.width.0));
        for same_width in clusters(widths.collect(), TOL) {
            let heights = same_width
                .iter()
                .map(|&(k, w)| ((k, w), slide.shapes[k].transform.rect.height.0));
            for c in clusters(heights.collect(), TOL) {
                if c.len() < 2 {
                    continue;
                }
                let mut w: Vec<((), i64)> = c.iter().map(|x| ((), x.0.1)).collect();
                w.sort_by_key(|x| x.1);
                let (to_w, to_h) = (target(&w, EPS), target(&c, EPS));
                if to_w.is_some() || to_h.is_some() {
                    // そろっている方の辺はそのままの値。
                    let (w, h) = (to_w.unwrap_or(w[0].1), to_h.unwrap_or(c[0].1));
                    out.push(Finding {
                        label: format!(
                            "{page}枚目: 大きさが少し違う箱が {}個中にある。{} × {} にそろえる",
                            c.len(),
                            cm(w),
                            cm(h)
                        ),
                        fix: Fix::Size(c.iter().map(|x| (i, x.0.0)).collect(), w, h),
                    });
                }
                // 見出しの文字
                let sizes = c
                    .iter()
                    .filter_map(|x| Some(((i, x.0.0), first_size(&slide.shapes[x.0.0])?)));
                for t in clusters(sizes.collect(), TEXT_TOL) {
                    let Some(to) = target(&t, 0) else { continue };
                    out.push(Finding {
                        label: format!(
                            "{page}枚目: 見出しの文字が少し違う箱が {}個。{}pt にそろえる",
                            off(&t, to),
                            to as f64 / 100.0
                        ),
                        fix: Fix::Text(t.iter().map(|x| x.0).collect(), to as u32),
                    });
                }
            }
        }
        gap_findings(i, &boxes, &mut out);
    }
    out
}

/// 題名の上の位置と大きさは、資料全体で比べる（表紙の題名と本文の題名は別の種類）。
fn title_findings(pres: &Presentation, out: &mut Vec<Finding>) {
    let mut kinds: BTreeMap<&str, Vec<(At, &Shape)>> = BTreeMap::new();
    for (i, slide) in pres.slides.iter().enumerate() {
        for (k, s) in slide.shapes.iter().enumerate() {
            if let Some(p) = s.placeholder.as_ref().filter(|_| is_title(s) && movable(s)) {
                kinds.entry(&p.kind).or_default().push(((i, k), s));
            }
        }
    }
    for titles in kinds.values() {
        let tops = titles.iter().map(|&(at, s)| (at, s.transform.rect.y.0));
        for c in clusters(tops.collect(), TOL) {
            let Some(to) = target(&c, EPS) else { continue };
            out.push(Finding {
                label: format!(
                    "題名の上の位置: {}が少し違う。上から {} にそろえる",
                    pages(c.iter().filter(|x| x.1 != to).map(|x| x.0.0)),
                    cm(to)
                ),
                fix: Fix::Top(c.iter().map(|x| x.0).collect(), to),
            });
        }
        let sizes = titles
            .iter()
            .filter_map(|&(at, s)| Some((at, first_size(s)?)));
        for c in clusters(sizes.collect(), TEXT_TOL) {
            let Some(to) = target(&c, 0) else { continue };
            out.push(Finding {
                label: format!(
                    "題名の大きさ: {}が少し違う。{}pt にそろえる",
                    pages(c.iter().filter(|x| x.1 != to).map(|x| x.0.0)),
                    to as f64 / 100.0
                ),
                fix: Fix::Text(c.iter().map(|x| x.0).collect(), to as u32),
            });
        }
    }
}

/// 横1列・縦1列に3つ以上並んだ箱の間。
fn gap_findings(slide: usize, boxes: &[(usize, &Shape)], out: &mut Vec<Finding>) {
    for horizontal in [true, false] {
        let split = |r: Rect| {
            if horizontal {
                (r.y.0, r.x.0, r.width.0)
            } else {
                (r.x.0, r.y.0, r.height.0)
            }
        };
        let line = boxes.iter().map(|&(k, s)| {
            let (across, start, len) = split(s.transform.rect);
            ((k, start, len), across)
        });
        for c in clusters(line.collect(), TOL) {
            if c.len() < 3 {
                continue;
            }
            let mut row: Vec<(usize, i64, i64)> = c.iter().map(|x| x.0).collect();
            row.sort_by_key(|x| x.1);
            let mut gaps: Vec<((), i64)> = row
                .windows(2)
                .map(|w| ((), w[1].1 - (w[0].1 + w[0].2)))
                .collect();
            gaps.sort_by_key(|x| x.1);
            let (min, max) = (gaps[0].1, gaps[gaps.len() - 1].1);
            // 重なっている並びは列とみなさない。
            if min < 0 || max - min > TOL || max - min <= EPS {
                continue;
            }
            let mean = gaps.iter().map(|x| x.1).sum::<i64>() / gaps.len() as i64;
            out.push(Finding {
                label: format!(
                    "{}枚目: {}に並ぶ {}個の間が少し違う。約 {} の等間隔にそろえる",
                    slide + 1,
                    if horizontal { "横" } else { "縦" },
                    row.len(),
                    cm(mean)
                ),
                fix: Fix::Gap(slide, row.iter().map(|x| x.0).collect(), horizontal),
            });
        }
    }
}

/// 選んだ指摘を直す操作。位置と大きさを先に当て、そのあとで間をそろえる。
pub fn ops(pres: &Presentation, fixes: &[&Fix]) -> Vec<Op> {
    let mut rects: BTreeMap<At, Rect> = BTreeMap::new();
    let mut texts: BTreeMap<At, u32> = BTreeMap::new();
    let shape = |(i, k): At| pres.slides.get(i).and_then(|s| s.shapes.get(k));
    let now = |rects: &BTreeMap<At, Rect>, at: At| {
        rects
            .get(&at)
            .copied()
            .or_else(|| shape(at).map(|s| s.transform.rect))
    };
    for fix in fixes {
        match fix {
            Fix::Top(at, y) => {
                for &at in at {
                    if let Some(mut r) = now(&rects, at) {
                        r.y = Emu(*y);
                        rects.insert(at, r);
                    }
                }
            }
            Fix::Size(at, w, h) => {
                for &at in at {
                    if let Some(mut r) = now(&rects, at) {
                        (r.width, r.height) = (Emu(*w), Emu(*h));
                        rects.insert(at, r);
                    }
                }
            }
            Fix::Text(at, size) => texts.extend(at.iter().map(|&at| (at, *size))),
            Fix::Gap(..) => {}
        }
    }
    for fix in fixes {
        let Fix::Gap(i, shapes, horizontal) = fix else {
            continue;
        };
        let row: Vec<Rect> = shapes
            .iter()
            .filter_map(|&k| now(&rects, (*i, k)))
            .collect();
        if row.len() != shapes.len() {
            continue;
        }
        let how = if *horizontal {
            Align::DistributeH
        } else {
            Align::DistributeV
        };
        let size = (pres.slide_size.0.0, pres.slide_size.1.0);
        for (&k, r) in shapes.iter().zip(align(&row, how, size)) {
            rects.insert((*i, k), r);
        }
    }
    let mut out = Vec::new();
    for (at, rect) in rects {
        let Some(s) = shape(at).filter(|s| s.transform.rect != rect) else {
            continue;
        };
        let mut transform = s.transform;
        transform.rect = rect;
        out.push(Op::SetTransform {
            shape: ShapeAddr::top(at.0, at.1),
            transform,
        });
    }
    for (at, size) in texts {
        let Some(p) = shape(at).and_then(body).and_then(|b| b.paragraphs.first()) else {
            continue;
        };
        let mut new = p.clone();
        for run in &mut new.runs {
            if (i64::from(run.props.size) - i64::from(size)).abs() <= TEXT_TOL {
                run.props.size = size;
            }
        }
        if new != *p {
            out.push(Op::ReplaceParagraph {
                target: TextTarget {
                    shape: ShapeAddr::top(at.0, at.1),
                    cell: None,
                },
                paragraph: 0,
                new: Box::new(new),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::model::{
        Geometry, Paragraph, Placeholder, Run, RunProps, ShapeKind, Slide, Transform,
    };

    const CM: i64 = 360_000;

    fn shape(x: i64, y: i64, w: i64, h: i64, size: u32, title: bool) -> Shape {
        let run = Run {
            text: "あ".into(),
            props: RunProps {
                size,
                ..RunProps::default()
            },
        };
        let text = TextBody {
            paragraphs: vec![Paragraph {
                runs: vec![run],
                ..Paragraph::default()
            }],
            ..TextBody::default()
        };
        Shape {
            id: 1,
            name: String::new(),
            transform: Transform {
                rect: Rect {
                    x: Emu(x),
                    y: Emu(y),
                    width: Emu(w),
                    height: Emu(h),
                },
                ..Transform::default()
            },
            kind: ShapeKind::Geometry(Geometry {
                text: Some(text),
                ..Geometry::default()
            }),
            source: Default::default(),
            inherited: false,
            hyperlink: None,
            placeholder: title.then(|| Placeholder {
                kind: "title".into(),
                idx: None,
            }),
        }
    }

    fn deck(slides: Vec<Vec<Shape>>) -> Presentation {
        Presentation {
            slide_size: (Emu(30 * CM), Emu(20 * CM)),
            slides: slides
                .into_iter()
                .map(|shapes| Slide {
                    shapes,
                    ..Slide::default()
                })
                .collect(),
            ..Presentation::default()
        }
    }

    fn apply(mut pres: Presentation, found: &[Finding]) -> Presentation {
        let fixes: Vec<&Fix> = found.iter().map(|f| &f.fix).collect();
        let mut changes = Vec::new();
        for op in ops(&pres, &fixes) {
            ppew_core::edit::apply(&mut pres, op, &mut changes).unwrap();
        }
        pres
    }

    /// 少しずつ違う3つの箱と題名をそろえると、指摘がなくなる。
    #[test]
    fn tidy_finds_small_differences_and_fixes_them() {
        let card = |x, y, w, size| shape(x, y, w, 4 * CM, size, false);
        let title = |y, size| shape(CM, y, 20 * CM, 2 * CM, size, true);
        let pres = deck(vec![
            vec![
                title(CM, 3200),
                card(CM, 5 * CM, 6 * CM, 2000),
                card(8 * CM, 5 * CM + 36_000, 6 * CM, 2000),
                card(15 * CM + 72_000, 5 * CM, 6 * CM - 36_000, 2100),
            ],
            vec![title(CM, 3200)],
            vec![title(CM + 72_000, 3100)],
        ]);
        let found = find(&pres);
        let kinds: Vec<&str> = found
            .iter()
            .map(|f| match f.fix {
                Fix::Top(..) => "top",
                Fix::Size(..) => "size",
                Fix::Gap(..) => "gap",
                Fix::Text(..) => "text",
            })
            .collect();
        assert_eq!(kinds, ["top", "text", "top", "size", "text", "gap"]);
        assert!(found[0].label.contains("3枚目"), "{}", found[0].label);
        let fixed = apply(pres, &found);
        assert_eq!(find(&fixed), []);
        assert_eq!(fixed.slides[2].shapes[0].transform.rect.y, Emu(CM));
        assert_eq!(first_size(&fixed.slides[0].shapes[3]), Some(2000));
    }

    /// 大きな差（わざと変えた配置）は出さない。ちょうどは出し、1つ超えは出さない。
    #[test]
    fn tidy_ignores_large_differences() {
        let two = |dy, size| {
            deck(vec![
                vec![shape(CM, CM, 20 * CM, 2 * CM, 3200, true)],
                vec![shape(CM, CM + dy, 20 * CM, 2 * CM, size, true)],
            ])
        };
        assert_eq!(find(&two(TOL, 3400)).len(), 2);
        assert_eq!(find(&two(TOL + 1, 3401)), []);
        assert_eq!(find(&two(EPS, 3200)), []);
    }
}

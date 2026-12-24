//! 出す前の点検（UX-02、Slides）。調べるだけで資料は変えない。誤検出を避ける側に倒す。
//! 空いたままの枠・はみ出した文字・返事をしていないコメント・残ったノートを、スライドの順に返す。
//! shortcut: はみ出しは縦だけで、グループの中と表は見ない。必要になったら足す。

use ppew_core::display_list::Size;
use ppew_core::edit::TextPos;
use ppew_core::layout::{FontSystem, layout_text_box};
use ppew_core::model::{AutoFit, Presentation, Shape, ShapeKind, TextBody};

/// 画面が移る先。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// スライド直下の図形の番号。
    Shape(usize),
    Comment,
    Notes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub slide: usize,
    pub place: Place,
    pub message: String,
}

const EMU_PER_PT: f32 = 12_700.0;

fn blank(body: &TextBody) -> bool {
    body.paragraphs
        .iter()
        .all(|p| p.runs.iter().all(|r| r.text.trim().is_empty()))
}

/// 文字が枠の上か下に出ている。
fn overflows(shape: &Shape, body: &TextBody, fonts: &mut FontSystem) -> bool {
    // 図形を文字に合わせる指定は、PowerPoint が枠を広げるので数えない
    if body.autofit == AutoFit::ResizeShape || blank(body) {
        return false;
    }
    let size = Size {
        width: shape.transform.rect.width.0 as f32 / EMU_PER_PT,
        height: shape.transform.rect.height.0 as f32 / EMU_PER_PT,
    };
    let layout = layout_text_box(fonts, body, size);
    let last = layout.paragraph_count().saturating_sub(1);
    let end = layout.caret(TextPos {
        paragraph: last,
        offset: layout.paragraph_len(last),
    });
    let start = layout.caret(TextPos {
        paragraph: 0,
        offset: 0,
    });
    // 1pt は丸めの遊び
    start.y < -1.0 || end.y + end.height > size.height + 1.0
}

pub fn check(pres: &Presentation, fonts: &mut FontSystem) -> Vec<Finding> {
    let mut out = Vec::new();
    for (i, slide) in pres.slides.iter().enumerate() {
        let page = i + 1;
        let mut push = |place, what: &str| {
            out.push(Finding {
                slide: i,
                place,
                message: format!("{page}枚目: {what}"),
            });
        };
        for (k, shape) in slide.shapes.iter().enumerate() {
            let ShapeKind::Geometry(g) = &shape.kind else {
                continue;
            };
            if shape.inherited {
                continue;
            }
            let holder = shape
                .placeholder
                .as_ref()
                .is_some_and(|p| !matches!(p.kind.as_str(), "dt" | "ftr" | "sldNum" | "hdr"));
            if holder && g.text.as_ref().is_none_or(blank) {
                push(Place::Shape(k), "空いたままの枠があります");
            } else if g.text.as_ref().is_some_and(|t| overflows(shape, t, fonts)) {
                push(Place::Shape(k), "文字が枠からはみ出しています");
            }
        }
        let open = slide
            .comments
            .iter()
            .filter(|c| !c.resolved && c.replies.is_empty())
            .count();
        if open > 0 {
            push(
                Place::Comment,
                &format!("返事をしていないコメントが {open}件あります"),
            );
        }
        if slide.notes.as_ref().is_some_and(|n| !blank(n)) {
            push(Place::Notes, "発表者のノートが残っています");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::model::{
        Comment, Emu, Geometry, Paragraph, Placeholder, Rect, Run, RunProps, Slide, Transform,
    };

    fn body(text: &str) -> TextBody {
        TextBody {
            wrap: true,
            paragraphs: vec![Paragraph {
                runs: vec![Run {
                    text: text.into(),
                    props: RunProps {
                        size: 1800,
                        ..RunProps::default()
                    },
                }],
                ..Paragraph::default()
            }],
            ..TextBody::default()
        }
    }

    fn shape(height_pt: i64, text: &str, holder: Option<&str>) -> Shape {
        Shape {
            id: 1,
            name: String::new(),
            transform: Transform {
                rect: Rect {
                    x: Emu(0),
                    y: Emu(0),
                    width: Emu(100 * 12_700),
                    height: Emu(height_pt * 12_700),
                },
                ..Transform::default()
            },
            kind: ShapeKind::Geometry(Geometry {
                text: Some(body(text)),
                ..Geometry::default()
            }),
            source: Default::default(),
            inherited: false,
            hyperlink: None,
            placeholder: holder.map(|k| Placeholder {
                kind: k.into(),
                idx: None,
            }),
        }
    }

    #[test]
    fn preflight_lists_empty_overflow_comments_and_notes() {
        let pres = Presentation {
            slides: vec![
                Slide {
                    shapes: vec![
                        shape(100, "あ", None),
                        shape(100, "", Some("body")),
                        shape(100, "", Some("sldNum")),
                        shape(30, "あいうえおかきくけこさしすせそ", None),
                    ],
                    ..Slide::default()
                },
                Slide {
                    comments: vec![
                        Comment::default(),
                        Comment {
                            resolved: true,
                            ..Comment::default()
                        },
                    ],
                    notes: Some(body("メモ")),
                    ..Slide::default()
                },
            ],
            ..Presentation::default()
        };
        let got: Vec<_> = check(&pres, &mut FontSystem::bundled_only())
            .into_iter()
            .map(|f| (f.slide, f.place))
            .collect();
        assert_eq!(
            got,
            [
                (0, Place::Shape(1)),
                (0, Place::Shape(3)),
                (1, Place::Comment),
                (1, Place::Notes),
            ]
        );
    }
}

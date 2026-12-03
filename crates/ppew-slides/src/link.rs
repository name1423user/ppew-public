//! ハイパーリンク（AC-027）。クリックした所のリンクを探し、開いてよい URL かを決める。
//! 開く前には必ず確認ダイアログを出す（画面の側）。ここは通信も OS の呼び出しもしない。

use ppew_core::model::{Emu, Shape, ShapeKind, Slide};

use gpui::{App, PromptButton, PromptLevel, Window};

use crate::canvas::Rect;

/// リンクをクリックしたとき: 確認してから既定のブラウザで開く。開かない種類のリンクはその旨だけ出す。
pub fn confirm_open(url: &str, window: &mut Window, cx: &mut App) {
    if !openable(url) {
        // 答えは待たない（閉じるだけ）
        drop(window.prompt(
            PromptLevel::Warning,
            "このリンクは開けません",
            Some(&format!(
                "安全のため、http・https・mailto 以外のリンクは開きません。\n{url}"
            )),
            &[PromptButton::ok("閉じる")],
            cx,
        ));
        return;
    }
    let answer = window.prompt(
        PromptLevel::Info,
        "このリンクを既定のブラウザで開きますか？",
        Some(url),
        &[PromptButton::ok("開く"), PromptButton::cancel("キャンセル")],
        cx,
    );
    let url = url.to_owned();
    window
        .spawn(cx, async move |cx| {
            if answer.await == Ok(0) {
                let _ = cx.update(|_, cx| cx.open_url(&url));
            }
        })
        .detach();
}

/// 既定のブラウザに渡してよい URL か。http / https / mailto だけ（file: や javascript: などは開かない）。
pub fn openable(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once(':') else {
        return false;
    };
    let ok_scheme = match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" => rest.starts_with("//") && rest.len() > 2,
        "mailto" => !rest.is_empty(),
        _ => false,
    };
    // 空白・制御文字が混じった URL は OS の側で別の解釈をされうるので開かない
    ok_scheme && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// 画面の位置（論理ピクセル）を、スライドの白地の位置 `area`（`slide_rect` の値）を元に EMU に直す。白地の外は `None`。
pub fn to_slide(area: &Rect, size: (Emu, Emu), x: f32, y: f32) -> Option<(f64, f64)> {
    let (w, h) = (area.x1 - area.x0, area.y1 - area.y0);
    let inside =
        w > 0.0 && h > 0.0 && (area.x0..=area.x1).contains(&x) && (area.y0..=area.y1).contains(&y);
    inside.then(|| {
        (
            f64::from((x - area.x0) / w) * size.0.0 as f64,
            f64::from((y - area.y0) / h) * size.1.0 as f64,
        )
    })
}

/// スライドの位置（EMU）にあるリンク。上に重なっている図形を先に見る。
/// 図形自身のリンクが無ければ、図形の文字に付いた最初のリンク。
pub fn link_at(slide: &Slide, x: f64, y: f64) -> Option<&str> {
    in_shapes(&slide.shapes, x, y)
}

fn in_shapes(shapes: &[Shape], x: f64, y: f64) -> Option<&str> {
    shapes.iter().rev().find_map(|s| in_shape(s, x, y))
}

// shortcut: 回転・反転は無視して枠の四角で判定し、文字のリンクは図形の単位で判定する。
// DisplayList にリンクの範囲が入ったら、文字の範囲で判定する。
fn in_shape(shape: &Shape, x: f64, y: f64) -> Option<&str> {
    let r = shape.transform.rect;
    let (rx, ry, rw, rh) = (
        r.x.0 as f64,
        r.y.0 as f64,
        r.width.0 as f64,
        r.height.0 as f64,
    );
    if x < rx || y < ry || x > rx + rw || y > ry + rh {
        return None;
    }
    if let Some(url) = &shape.hyperlink {
        return Some(url);
    }
    match &shape.kind {
        ShapeKind::Geometry(g) => g
            .text
            .iter()
            .flat_map(|t| &t.paragraphs)
            .flat_map(|p| &p.runs)
            .find_map(|r| r.props.hyperlink.as_deref()),
        ShapeKind::Group {
            child_rect: c,
            children,
        } if rw > 0.0 && rh > 0.0 => {
            let cx = c.x.0 as f64 + (x - rx) * c.width.0 as f64 / rw;
            let cy = c.y.0 as f64 + (y - ry) * c.height.0 as f64 / rh;
            in_shapes(children, cx, cy)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::model::{Geometry, Paragraph, Rect, Run, RunProps, TextBody, Transform};

    #[test]
    fn link_openable_schemes() {
        for ok in [
            "http://example.com",
            "https://example.com/a?b=c#d",
            "HTTPS://EXAMPLE.COM",
            "mailto:a@example.com",
        ] {
            assert!(openable(ok), "{ok}");
        }
        for ng in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "smb://server/share",
            "ftp://example.com",
            "C:\\Windows\\system32\\calc.exe",
            "https:",
            "https://",
            "mailto:",
            "https://example.com/a b",
            "https://example.com/\n",
            "",
        ] {
            assert!(!openable(ng), "{ng:?}");
        }
    }

    fn rect(x: i64, y: i64, w: i64, h: i64) -> Transform {
        Transform {
            rect: Rect {
                x: Emu(x),
                y: Emu(y),
                width: Emu(w),
                height: Emu(h),
            },
            ..Transform::default()
        }
    }

    fn shape(t: Transform, kind: ShapeKind, link: Option<&str>) -> Shape {
        Shape {
            id: 1,
            name: String::new(),
            transform: t,
            kind,
            source: Default::default(),
            inherited: false,
            hyperlink: link.map(Into::into),
            placeholder: None,
        }
    }

    fn text_with_link(url: &str) -> ShapeKind {
        ShapeKind::Geometry(Geometry {
            text: Some(TextBody {
                paragraphs: vec![Paragraph {
                    runs: vec![
                        Run {
                            text: "a".into(),
                            props: RunProps::default(),
                        },
                        Run {
                            text: "b".into(),
                            props: RunProps {
                                hyperlink: Some(url.into()),
                                ..RunProps::default()
                            },
                        },
                    ],
                    ..Paragraph::default()
                }],
                ..TextBody::default()
            }),
            ..Geometry::default()
        })
    }

    #[test]
    fn link_screen_to_slide() {
        let area = crate::canvas::Rect {
            x0: 10.0,
            y0: 20.0,
            x1: 110.0,
            y1: 70.0,
        };
        let size = (Emu(1000), Emu(500));
        assert_eq!(to_slide(&area, size, 60.0, 45.0), Some((500.0, 250.0)));
        assert_eq!(to_slide(&area, size, 10.0, 20.0), Some((0.0, 0.0)));
        assert_eq!(to_slide(&area, size, 5.0, 45.0), None);
        assert_eq!(to_slide(&area, size, 60.0, 71.0), None);
    }

    #[test]
    fn link_hit_test() {
        let plain = ShapeKind::Geometry(Geometry::default());
        let slide = Slide {
            shapes: vec![
                shape(rect(0, 0, 100, 100), plain.clone(), Some("https://under")),
                shape(rect(50, 50, 100, 100), text_with_link("https://text"), None),
                shape(
                    rect(200, 0, 100, 100),
                    ShapeKind::Group {
                        child_rect: Rect {
                            x: Emu(0),
                            y: Emu(0),
                            width: Emu(10),
                            height: Emu(10),
                        },
                        children: vec![shape(rect(5, 5, 5, 5), plain, Some("mailto:g"))],
                    },
                    None,
                ),
            ],
            ..Slide::default()
        };
        assert_eq!(link_at(&slide, 10.0, 10.0), Some("https://under"));
        // 上に重なった図形が先
        assert_eq!(link_at(&slide, 60.0, 60.0), Some("https://text"));
        assert_eq!(link_at(&slide, 140.0, 140.0), Some("https://text"));
        // グループの中は子の座標に直して探す
        assert_eq!(link_at(&slide, 260.0, 60.0), Some("mailto:g"));
        assert_eq!(link_at(&slide, 210.0, 10.0), None);
        assert_eq!(link_at(&slide, 500.0, 500.0), None);
    }
}

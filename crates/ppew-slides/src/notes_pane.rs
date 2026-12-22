//! ノート欄（PLAN M7-T03、AC-040・042）の決まり。ウィンドウなしでテストできる。
//!
//! - 中央のスライドの下に出す（SPEC 9章）。閲覧モードでは隠し、書けない。⌘K の「ノートを表示/隠す」で開け閉めする。
//! - 文字の編集は図形と同じ仕組み（`text_editing`）に `TextTarget::notes(slide)` を渡す。
//! - 描くのは、ノートの文字だけを持つ「紙」を `layout_slide` で配置した描画命令（文字の配置を UI に書かない）。
//!   発表者ツール（M7-T04）も同じ紙を使う。

use ppew_core::display_list::{DisplayList, Size};
use ppew_core::edit::{TextPos, TextTarget};
use ppew_core::layout::{FontSystem, TextBoxLayout, layout_slide, layout_text_box};
use ppew_core::model::{
    Color, Emu, Geometry, LoadWarningKind, Presentation, Rect, Shape, ShapeKind, Slide, TextBody,
    Transform, default_notes_body,
};

use crate::reader::Mode;

/// 欄の高さ（論理ピクセル）。
pub const PANE_H: f32 = 120.0;
/// 欄の中の 1 ポイントの大きさ（論理ピクセル。12pt のノートが 16px で見える）。
pub const PX_PER_PT: f32 = 4.0 / 3.0;
/// 紙の端から文字の枠までの余白（ポイント）。
pub const PAD_PT: f32 = 6.0;
/// ノートが空のときの案内。
pub const HINT: &str = "クリックしてノートを入力";
/// 開いた時にノートが読めなかったスライドの欄の案内（書けない。保存側が断るため。D-098 の追記）。
pub const UNREADABLE: &str = "このスライドのノートは開いた時に読めなかったため、編集できません（元のノートはそのまま残ります）";

/// 欄の開け閉め。始めは閉じている（開閉は `ui::layout::Panels` に覚える）。
#[derive(Debug, Default)]
pub struct NotesPane {
    open: bool,
}

impl NotesPane {
    /// 欄を出すか（閲覧モードでは出さない。AC-042）。
    pub fn shown(&self, mode: Mode) -> bool {
        self.open && mode.allows_edit()
    }

    pub fn new(open: bool) -> Self {
        Self { open }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    /// 出す（検索の当たりがノートにあるとき）。
    pub fn show(&mut self) {
        self.open = true;
    }
}

/// ノートの無いスライドに書き始めるときのノート（ノートマスター由来の既定 `notes_default` を写す。D-022）。
pub fn new_notes(pres: &Presentation) -> TextBody {
    let mut n = pres.notes_default.clone();
    if n.paragraphs.is_empty() {
        n.paragraphs = default_notes_body().paragraphs;
    }
    n
}

/// 開いた時にノートが読めなかった（BrokenNotes）スライドか。`base` は読み込み直後の資料。
/// 警告の番号は開いた時の順なので、並べ替えた後も部品名で追う。
pub fn unreadable(base: &Presentation, slide: &Slide) -> bool {
    !slide.source.part.is_empty()
        && base.warnings.iter().any(|w| {
            w.kind == LoadWarningKind::BrokenNotes
                && w.slide
                    .and_then(|i| base.slides.get(i))
                    .is_some_and(|s| s.source.part == slide.source.part)
        })
}

/// ノートの欄で書き始めてよいか。読めなかったノートには書かせない（`SetNotes` を作らない）。
pub fn writable(base: &Presentation, pres: &Presentation, slide: usize) -> bool {
    pres.slides.get(slide).is_some_and(|s| !unreadable(base, s))
        && crate::text_editing::editable(pres, &TextTarget::notes(slide))
}

/// 文字が空か（ノートが無い・段落が無い・文字の無い段落だけ）。
pub fn is_empty(notes: Option<&TextBody>) -> bool {
    notes.is_none_or(|b| {
        b.paragraphs
            .iter()
            .all(|p| p.runs.iter().all(|r| r.text.is_empty()))
    })
}

/// 配置したノートの紙。紙の座標（ポイント）で、文字の枠は `(PAD_PT, PAD_PT)` から `text_size` の大きさ。
pub struct NotesPage {
    pub list: DisplayList,
    pub text: TextBoxLayout,
    pub text_size: Size,
}

fn emu(v: f32) -> Emu {
    Emu((v * Emu::PER_POINT as f32).round() as i64)
}

/// 暗い欄に出す文字の色（`ppew_ui::theme::TEXT`）。資料の色は変えず、表示だけ置き換える。
pub const INK: Color = Color::rgb(0xef, 0xeb, 0xe6);

/// ノートを幅 `width_pt`・高さ `min_height_pt` 以上の紙に配置する。文字が収まらなければ紙を縦に伸ばす。
pub fn layout_page(
    notes: Option<&TextBody>,
    width_pt: f32,
    min_height_pt: f32,
    fonts: &mut FontSystem,
) -> NotesPage {
    let mut body = notes.cloned().unwrap_or_default();
    for p in &mut body.paragraphs {
        p.end_props.color = INK;
        for r in &mut p.runs {
            r.props.color = INK;
        }
    }
    let w = (width_pt - 2.0 * PAD_PT).max(1.0);
    let min_h = (min_height_pt - 2.0 * PAD_PT).max(1.0);
    let mut text_size = Size {
        width: w,
        height: min_h,
    };
    let mut text = layout_text_box(fonts, &body, text_size);
    // 最後の段落の終わりのカーソルの下端 + 下の余白 = 文字の高さ。
    let last = text.paragraph_count().saturating_sub(1);
    let end = text.caret(TextPos {
        paragraph: last,
        offset: text.paragraph_len(last),
    });
    let needed = end.y + end.height + body.insets[3].to_points();
    if needed > min_h {
        text_size.height = needed.ceil();
        text = layout_text_box(fonts, &body, text_size);
    }
    let slide = Slide {
        shapes: vec![Shape {
            id: 1,
            name: String::new(),
            transform: Transform {
                rect: Rect {
                    x: emu(PAD_PT),
                    y: emu(PAD_PT),
                    width: emu(text_size.width),
                    height: emu(text_size.height),
                },
                ..Transform::default()
            },
            kind: ShapeKind::Geometry(Geometry {
                preset: Some("rect".into()),
                text: Some(body),
                ..Geometry::default()
            }),
            source: Default::default(),
            inherited: false,
            hyperlink: None,
            placeholder: None,
        }],
        ..Slide::default()
    };
    let page = (
        emu(text_size.width + 2.0 * PAD_PT),
        emu(text_size.height + 2.0 * PAD_PT),
    );
    NotesPage {
        list: layout_slide(&slide, page, fonts),
        text,
        text_size,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::display_list::DisplayItem;
    use ppew_core::edit::{History, Op, text_body};
    use ppew_core::model::{LoadWarning, Paragraph, Run, RunProps, SourceRef};

    use crate::slide_ops::{Effect, Effects};
    use crate::text_editing::{EditCtx, TextEditor};

    fn notes(lines: &[&str]) -> TextBody {
        let mut b = default_notes_body();
        b.paragraphs = lines
            .iter()
            .map(|t| Paragraph {
                line_spacing: 1.0,
                runs: vec![Run {
                    text: (*t).into(),
                    props: RunProps {
                        size: 1200,
                        ..RunProps::default()
                    },
                }],
                ..Paragraph::default()
            })
            .collect();
        b
    }

    #[test]
    fn notes_pane_hidden_in_reader_mode() {
        assert!(!NotesPane::default().shown(Mode::Edit), "始めは閉じる");
        let mut p = NotesPane::new(true);
        assert!(p.shown(Mode::Edit));
        assert!(!p.shown(Mode::Read));
        p.toggle();
        assert!(!p.shown(Mode::Edit));
        p.toggle();
        assert!(p.shown(Mode::Edit));
    }

    /// 閲覧モードのテスト名でも走らせる（`cargo test reader_mode`）。
    #[test]
    fn reader_mode_hides_notes_pane() {
        assert!(!NotesPane::new(true).shown(Mode::Read));
    }

    #[test]
    fn notes_pane_empty() {
        assert!(is_empty(None));
        assert!(is_empty(Some(&new_notes(&Presentation::default()))));
        assert!(is_empty(Some(&notes(&["", ""]))));
        assert!(!is_empty(Some(&notes(&["", "話す"]))));
    }

    #[test]
    fn notes_pane_text_is_light_on_dark() {
        let mut fonts = FontSystem::bundled_only();
        let page = layout_page(Some(&notes(&["話す"])), 400.0, 90.0, &mut fonts);
        let colors: Vec<Color> = page
            .list
            .items
            .iter()
            .filter_map(|i| match i {
                DisplayItem::Glyphs { color, .. } => Some(*color),
                _ => None,
            })
            .collect();
        assert!(!colors.is_empty() && colors.iter().all(|c| *c == INK));
    }

    #[test]
    fn notes_pane_page_grows_with_text() {
        let mut fonts = FontSystem::bundled_only();
        let short = layout_page(Some(&notes(&["一行"])), 400.0, 90.0, &mut fonts);
        assert_eq!(short.list.size.width, 400.0);
        assert_eq!(short.list.size.height, 90.0);
        assert_eq!(short.text_size.width, 400.0 - 2.0 * PAD_PT);
        // 文字だけを描く（枠の塗りや線は無い）。
        assert!(
            short
                .list
                .items
                .iter()
                .any(|i| matches!(i, DisplayItem::Glyphs { .. }))
        );
        assert!(
            !short
                .list
                .items
                .iter()
                .any(|i| matches!(i, DisplayItem::Stroke { .. }))
        );
        let lines: Vec<String> = (0..30).map(|i| format!("{i} 行目")).collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let long = layout_page(Some(&notes(&refs)), 400.0, 90.0, &mut fonts);
        assert!(
            long.list.size.height > 90.0 * 3.0,
            "{}",
            long.list.size.height
        );
        assert_eq!(long.text.paragraph_count(), 30);
        // ノートが無くても紙はできる（案内を重ねる）。
        let none = layout_page(None, 400.0, 90.0, &mut fonts);
        assert_eq!(none.list.size.height, 90.0);
    }

    /// ノートの無いスライドに打つと、ノートができて1回の元に戻すで無しに戻る。
    #[test]
    fn notes_pane_typing_creates_notes() {
        let mut pres = Presentation {
            slides: vec![Slide::default()],
            ..Presentation::default()
        };
        let (mut history, mut effects) = (History::default(), Effects::default());
        let target = TextTarget::notes(0);
        assert!(crate::text_editing::editable(&pres, &target));
        let mut ed = TextEditor::new(target.clone(), TextPos::default());
        let mut ctx = EditCtx {
            pres: &mut pres,
            history: &mut history,
            effects: &mut effects,
        };
        let fx = ed.insert(&mut ctx, "話すこと", 0).unwrap();
        // ノートだけが変わる（スライドの絵は描き直さない）。
        assert!(!fx.is_empty() && fx.iter().all(|e| *e == Effect::Notes(0)));
        ed.insert(&mut ctx, "\n次", 10).unwrap();
        let body = text_body(&pres, &target).unwrap();
        assert_eq!(body.paragraphs.len(), 2);
        assert_eq!(body.paragraphs[0].runs[0].text, "話すこと");
        assert_eq!(body.paragraphs[0].runs[0].props.size, 1200);
        while history.undo(&mut pres).unwrap() {}
        assert_eq!(pres.slides[0].notes, None);
        // 無いスライドのノートには書けない。
        assert!(!crate::text_editing::editable(&pres, &TextTarget::notes(1)));
    }

    /// 新しいノートはノートマスターの既定（notes_default）の書式で始まる。
    #[test]
    fn notes_pane_new_notes_use_default() {
        let mut pres = Presentation {
            slides: vec![Slide::default()],
            ..Presentation::default()
        };
        let props = RunProps {
            size: 1800,
            latin_font: "Meiryo".into(),
            color: ppew_core::model::Color::WHITE,
            ..RunProps::default()
        };
        pres.notes_default.paragraphs[0].end_props = props.clone();
        pres.notes_default.insets = [Emu(1); 4];
        let (mut history, mut effects) = (History::default(), Effects::default());
        let target = TextTarget::notes(0);
        let mut ed = TextEditor::new(target.clone(), TextPos::default());
        let mut ctx = EditCtx {
            pres: &mut pres,
            history: &mut history,
            effects: &mut effects,
        };
        ed.insert(&mut ctx, "話す", 0).unwrap();
        let body = text_body(&pres, &target).unwrap();
        assert_eq!(body.insets, [Emu(1); 4]);
        assert_eq!(body.paragraphs[0].runs[0].props, props);
        while history.undo(&mut pres).unwrap() {}
        assert_eq!(pres.slides[0].notes, None);
        // 段落の無い既定でも空の段落1つから始める。
        pres.notes_default.paragraphs.clear();
        assert_eq!(new_notes(&pres).paragraphs.len(), 1);
    }

    #[test]
    fn notes_pane_px_per_pt_and_show() {
        assert!((PX_PER_PT * 3.0 - 4.0).abs() < 1e-6);
        let mut p = NotesPane::default();
        assert!(!p.shown(Mode::Edit));
        p.show();
        assert!(p.shown(Mode::Edit));
    }

    /// 下の余白は文字の高さに足す（紙の高さは「最後のカーソルの下端 + 下の余白」を切り上げた値）。
    #[test]
    fn notes_pane_page_height_includes_bottom_inset() {
        let mut fonts = FontSystem::bundled_only();
        let mut b = notes(&["一行"]);
        b.insets[3] = Emu(100 * Emu::PER_POINT);
        let page = layout_page(Some(&b), 400.0, 90.0, &mut fonts);
        let last = page.text.paragraph_count() - 1;
        let c = page.text.caret(TextPos {
            paragraph: last,
            offset: page.text.paragraph_len(last),
        });
        assert_eq!(page.text_size.height, (c.y + c.height + 100.0).ceil());
        assert!(page.text_size.height > 90.0 - 2.0 * PAD_PT);
        assert_eq!(page.list.size.height, page.text_size.height + 2.0 * PAD_PT);
    }

    /// 文字の高さがちょうど欄の高さのときは伸ばさない（高さに小数があると切り上げで変わる）。
    #[test]
    fn notes_pane_page_not_grown_when_exactly_fits() {
        let mut fonts = FontSystem::bundled_only();
        let b = notes(&["一行"]);
        let probe = layout_page(Some(&b), 400.0, 90.0, &mut fonts);
        let c = probe.text.caret(TextPos {
            paragraph: 0,
            offset: probe.text.paragraph_len(0),
        });
        let n = c.y + c.height + b.insets[3].to_points();
        assert!(n.fract() != 0.0, "{n}");
        // min_h == n になる引数を探す（浮動小数の丸めで 1 ulp ずれることがある）。
        let mut p = n + 2.0 * PAD_PT;
        for _ in 0..8 {
            if p - 2.0 * PAD_PT >= n {
                break;
            }
            p = f32::from_bits(p.to_bits() + 1);
        }
        assert_eq!(p - 2.0 * PAD_PT, n);
        let page = layout_page(Some(&b), 400.0, p, &mut fonts);
        assert_eq!(page.text_size.height, n);
    }

    /// 開いた時にノートが読めなかったスライドでは書き始めない（SetNotes を作らない）。並べ替えても追う。
    #[test]
    fn notes_pane_unreadable_notes_are_read_only() {
        let slide = |part: &str| Slide {
            source: SourceRef {
                part: part.into(),
                path: vec![],
            },
            ..Slide::default()
        };
        let base = Presentation {
            slides: vec![
                slide("ppt/slides/slide1.xml"),
                slide("ppt/slides/slide2.xml"),
            ],
            warnings: vec![LoadWarning {
                kind: LoadWarningKind::BrokenNotes,
                slide: Some(1),
            }],
            ..Presentation::default()
        };
        let mut pres = base.clone();
        assert!(writable(&base, &pres, 0));
        assert!(!writable(&base, &pres, 1));
        // 書かせない側で、ノートを作る操作が作られうることを確かめておく（守りが要る理由）。
        assert!(crate::text_editing::editable(&pres, &TextTarget::notes(1)));
        // 並べ替えた後も部品名で追う。
        let mut history = History::default();
        history
            .apply_group(&mut pres, vec![Op::MoveSlide { from: 1, to: 0 }])
            .unwrap();
        assert!(!writable(&base, &pres, 0));
        assert!(writable(&base, &pres, 1));
        // 新しいスライド（部品名が空）は書ける。番号の無い警告は誰も止めない。
        pres.slides.push(Slide::default());
        assert!(writable(&base, &pres, 2));
        let none = Presentation {
            warnings: vec![LoadWarning {
                kind: LoadWarningKind::BrokenNotes,
                slide: None,
            }],
            ..base.clone()
        };
        assert!(writable(&none, &pres, 0));
        assert!(!writable(&base, &pres, 3));
    }
}

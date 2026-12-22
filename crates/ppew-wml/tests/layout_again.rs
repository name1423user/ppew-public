//! 変わっていない段落を使い回した組み直し（`layout_body_again`）が、最初からの配置と同じになること（AC-029）。
use ppew_wml::docx::load_docx_bytes;
use ppew_wml::edit::{Edit, Editor, Pos};
use ppew_wml::model::{Align, Block, Document};
use ppew_wml::page_display::{
    BodyLayout, layout_body_again, layout_body_view, page_display, paginate_body,
};
use ppew_wml::pagination::Fonts;
use ppew_wml::revisions::RevisionView;

/// 全ページの割り方と描画命令。
fn pages(body: &BodyLayout) -> Vec<String> {
    let laid = paginate_body(body);
    laid.iter()
        .map(|p| {
            let d = page_display(body, p);
            let fonts: Vec<_> = d.fonts.iter().map(|f| (f.data.len(), f.index)).collect();
            format!("{p:?} {:?} {:?} {fonts:?} {:?}", d.size, d.items, d.images)
        })
        .collect()
}

/// 使い回した結果が最初からの配置と同じことを確かめ、その描画命令を返す。
#[track_caller]
fn check(fonts: &mut Fonts, d: &Document, vertical: bool, view: RevisionView) -> Vec<String> {
    let again = layout_body_again(fonts, d, vertical, view);
    let fresh = layout_body_view(d, vertical, view);
    assert!(again.glyphs == fresh.glyphs && again.labels == fresh.labels);
    let out = pages(&again);
    assert!(out == pages(&fresh));
    out
}

#[test]
fn reused_layout_is_the_same_as_a_fresh_one() {
    for name in ["writer_basic.docx", "writer_layout.docx"] {
        let path = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        let doc = load_docx_bytes(std::fs::read(path).unwrap()).unwrap();
        let block = doc
            .body
            .iter()
            .position(|b| matches!(b, Block::Paragraph(p) if p.runs.iter().any(|r| r.text.chars().count() > 3)))
            .unwrap();
        let at = |offset| Pos { block, offset };
        let (from, to) = (at(0), at(2));
        let style = |font: Option<&str>, size, color: Option<&str>| Edit::SetRunStyle {
            from,
            to,
            font: font.map(|f| Some(f.into())),
            size,
            color: color.map(|c| Some(c.into())),
        };
        let edits = [
            Edit::InsertText {
                pos: at(1),
                text: "字a".into(),
            },
            Edit::SetRunFormat {
                from,
                to,
                bold: Some(true),
                italic: None,
            },
            style(None, Some(Some(40)), None),
            style(None, None, Some("FF0000")),
            Edit::SetAlign {
                from,
                to,
                align: Some(Align::Right),
            },
            Edit::SplitParagraph { pos: at(2) },
            Edit::DeleteRange { from, to: at(1) },
        ];
        let fonts = &mut Fonts::default();
        let mut ed = Editor::new(doc);
        let first = check(fonts, ed.document(), false, RevisionView::AllMarkup);
        for e in edits {
            ed.apply(e).unwrap();
            check(fonts, ed.document(), false, RevisionView::AllMarkup);
        }
        while ed.undo() {
            check(fonts, ed.document(), false, RevisionView::AllMarkup);
        }
        let mut d = ed.document().clone();
        assert!(check(fonts, &d, false, RevisionView::AllMarkup) == first);
        check(fonts, &d, false, RevisionView::Original);
        check(fonts, &d, true, RevisionView::Final);
        // 用紙の幅と既定の大きさ。
        for s in &mut d.sections {
            s.page_size = Some((8000, 12000));
        }
        d.default_size = Some(30);
        check(fonts, &d, false, RevisionView::Final);
    }
}

//! 行を貼っても、貼った行と元の段落はそれぞれの書式のまま。
use ppew_wml::edit::{Editor, Pos};
use ppew_wml::model::*;

fn para(style: Option<&str>, num: bool, t: &str) -> Block {
    Block::Paragraph(Paragraph {
        style_id: style.map(Into::into),
        numbering: num.then_some(NumRef {
            num_id: 1,
            level: 0,
        }),
        runs: vec![Run {
            text: t.into(),
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    })
}

fn shape(e: &Editor) -> Vec<(Option<String>, bool, String)> {
    e.document()
        .body
        .iter()
        .filter_map(|b| match b {
            Block::Paragraph(p) => Some((
                p.style_id.clone(),
                p.numbering.is_some(),
                p.runs.iter().map(|r| r.text.as_str()).collect(),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn a_copied_line_pasted_at_a_heading_or_list_head_keeps_both_formats() {
    let at = |block, offset| Pos { block, offset };
    for (style, num) in [(Some("Heading1"), false), (None, true)] {
        let mut d = Document::new_blank();
        d.body = vec![
            para(None, false, "line"),
            para(None, false, "next"),
            para(style, num, "Title"),
        ];
        let mut e = Editor::new(d);
        let c = e.copy(at(0, 0), at(1, 0)).unwrap();
        e.paste(at(2, 0), &c).unwrap();
        let want = [
            (None, false, "line".to_string()),
            (None, false, "next".to_string()),
            (None, false, "line".to_string()),
            (style.map(String::from), num, "Title".to_string()),
        ];
        assert_eq!(shape(&e), want);
        // 段落の途中に貼っても、後ろ半分は元の書式
        e.undo();
        e.paste(at(2, 2), &c).unwrap();
        let tail = (style.map(String::from), num, "tle".to_string());
        assert_eq!(shape(&e)[3], tail);
    }
}

//! スタイルの選択・箇条書き・番号の画面の決まり（WR-M3-4c、SPEC:98・116）。GPUI なし。
//! 操作そのものは `ppew_wml` の `apply_style`・`start_list` などを呼ぶだけ。

use ppew_wml::edit::{EditError, Editor};
use ppew_wml::model::{Block, Document};

/// スタイルの定義を変える・作る操作（AC-008）。どれも1歩で元に戻せる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StyleDef {
    Bold,
    Italic,
    Bigger,
    Smaller,
    /// いまの段落の書式を定義に写す。
    Paragraph,
    /// いまの段落から新しいスタイルを作る（名前は画面で聞く）。
    New,
}

pub const DEF_ITEMS: [(&str, StyleDef); 6] = [
    ("スタイル定義: 太字を切り替え", StyleDef::Bold),
    ("スタイル定義: 斜体を切り替え", StyleDef::Italic),
    ("スタイル定義: 文字を大きく", StyleDef::Bigger),
    ("スタイル定義: 文字を小さく", StyleDef::Smaller),
    ("スタイル定義: この段落の書式を反映", StyleDef::Paragraph),
    ("新しいスタイルを作る…", StyleDef::New),
];

/// `block` の段落のスタイルの定義を変える。そのスタイルの段落すべてに効く。
pub fn redefine(ed: &mut Editor, block: usize, what: StyleDef) -> Result<(), EditError> {
    let doc = ed.document();
    let id = current(doc, &doc.body, block).ok_or(EditError::NoSuchStyle)?;
    let mut style = doc
        .styles
        .iter()
        .find(|s| s.id == id)
        .cloned()
        .ok_or(EditError::NoSuchStyle)?;
    let now = doc.resolve_style(Some(&id)).ok_or(EditError::NoSuchStyle)?;
    let size = now.size.or(doc.default_size);
    match what {
        StyleDef::Bold => style.bold = Some(!now.bold.unwrap_or(false)),
        StyleDef::Italic => style.italic = Some(!now.italic.unwrap_or(false)),
        StyleDef::Bigger => style.size = Some(crate::run_style_ui::step(size, true)),
        StyleDef::Smaller => style.size = Some(crate::run_style_ui::step(size, false)),
        StyleDef::Paragraph => return ed.update_style_from_paragraph(block),
        StyleDef::New => return Ok(()), // 画面が名前を聞いてから `create_style` を呼ぶ
    }
    ed.update_style(style)
}

/// Word が英語で持つ標準のスタイル名は日本語で出す（ファイルは変えない）。
fn ja_name(name: &str) -> String {
    if name == "Normal" {
        return "標準".to_string();
    }
    match name.strip_prefix("heading ") {
        Some(n) => format!("見出し {n}"),
        None => name.to_string(),
    }
}

/// 道具バーに並べるスタイル（段落スタイルだけ。(ID, 表示名)）。
pub fn choices(doc: &Document) -> Vec<(String, String)> {
    doc.styles
        .iter()
        .filter(|s| s.is_paragraph)
        .map(|s| (s.id.clone(), ja_name(&s.name)))
        .collect()
}

/// `block` の段落に実際に効いているスタイルの ID（指定が無ければ既定の段落スタイル）。
/// `blocks` は本文かセルの中身。
pub fn current(doc: &Document, blocks: &[Block], block: usize) -> Option<String> {
    let Some(Block::Paragraph(p)) = blocks.get(block) else {
        return None;
    };
    p.style_id.clone().or_else(|| {
        doc.styles
            .iter()
            .find(|s| s.is_default && s.is_paragraph)
            .map(|s| s.id.clone())
    })
}

/// スタイル名が重なるときだけ ID を添えて見分けられるようにした表示名。
pub fn label(choices: &[(String, String)], i: usize) -> String {
    let (id, name) = &choices[i];
    if choices.iter().filter(|c| &c.1 == name).count() > 1 {
        format!("{name} ({id})")
    } else {
        name.clone()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKind {
    Bullet,
    Number,
}

fn kind_of(doc: &Document, blocks: &[Block], block: usize) -> Option<ListKind> {
    let Some(Block::Paragraph(p)) = blocks.get(block) else {
        return None;
    };
    let r = doc.numbering_of(p)?;
    let l = doc.numbering.level(r.num_id, r.level)?;
    Some(if l.fmt == "bullet" {
        ListKind::Bullet
    } else {
        ListKind::Number
    })
}

/// `from`〜`to` の段落がすべて同じ種類の一覧ならその種類（ボタンの押された表示に使う）。
/// `blocks` は本文かセルの中身。
pub fn list_state(doc: &Document, blocks: &[Block], from: usize, to: usize) -> Option<ListKind> {
    let first = kind_of(doc, blocks, from)?;
    (from..=to)
        .all(|b| match blocks.get(b) {
            Some(Block::Paragraph(_)) => kind_of(doc, blocks, b) == Some(first),
            _ => true, // 表などは飛ばされる
        })
        .then_some(first)
}

/// 箇条書き・番号のボタン。すでにその種類なら外し、そうでなければ新しく始める
/// （別の種類の一覧は置き換える）。
pub fn toggle_list(
    ed: &mut Editor,
    from: usize,
    to: usize,
    want: ListKind,
) -> Result<(), EditError> {
    if list_state(ed.document(), &ed.document().body, from, to) == Some(want) {
        ed.remove_list(from, to)
    } else {
        ed.start_list(from, to, want == ListKind::Number)
    }
}

#[cfg(test)]
#[allow(clippy::module_inception)]
mod styles_ui {
    use super::*;
    use ppew_wml::model::{Paragraph, Run, Style};

    fn doc() -> Document {
        let para = |t: &str| {
            Block::Paragraph(Paragraph {
                runs: vec![Run {
                    text: t.into(),
                    ..Default::default()
                }]
                .into(),
                ..Default::default()
            })
        };
        let style = |id: &str, name: &str, def: bool, para: bool| Style {
            id: id.into(),
            name: name.into(),
            is_default: def,
            is_paragraph: para,
            ..Default::default()
        };
        Document {
            body: vec![para("a"), para("b"), para("c")],
            styles: vec![
                style("Normal", "Normal", true, true),
                style("Heading1", "heading 1", false, true),
                style("Strong", "Strong", false, false),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn choices_are_paragraph_styles_and_current_falls_back_to_default() {
        let d = doc();
        let c = choices(&d);
        assert_eq!(c.len(), 2);
        assert_eq!(current(&d, &d.body, 0).as_deref(), Some("Normal"));
        assert_eq!(current(&d, &d.body, 9), None);
        assert_eq!(label(&c, 1), "見出し 1");
    }

    #[test]
    fn same_names_get_ids() {
        let c = vec![("A".into(), "x".into()), ("B".into(), "x".into())];
        assert_eq!(label(&c, 1), "x (B)");
    }

    #[test]
    fn apply_style_to_range_undoes_in_one_step() {
        let mut ed = Editor::new(doc());
        ed.apply_style(0, 1, Some("Heading1")).expect("apply");
        assert_eq!(
            current(ed.document(), &ed.document().body, 1).as_deref(),
            Some("Heading1")
        );
        assert_eq!(
            current(ed.document(), &ed.document().body, 2).as_deref(),
            Some("Normal")
        );
        assert!(ed.undo());
        assert_eq!(
            current(ed.document(), &ed.document().body, 1).as_deref(),
            Some("Normal")
        );
    }

    #[test]
    fn toggle_list_starts_switches_and_removes() {
        let mut ed = Editor::new(doc());
        toggle_list(&mut ed, 0, 1, ListKind::Bullet).expect("bullet");
        assert_eq!(
            list_state(ed.document(), &ed.document().body, 0, 1),
            Some(ListKind::Bullet)
        );
        assert_eq!(list_state(ed.document(), &ed.document().body, 0, 2), None); // 3つ目は一覧でない
        toggle_list(&mut ed, 0, 1, ListKind::Number).expect("number");
        assert_eq!(
            list_state(ed.document(), &ed.document().body, 0, 1),
            Some(ListKind::Number)
        );
        toggle_list(&mut ed, 0, 1, ListKind::Number).expect("off");
        assert_eq!(list_state(ed.document(), &ed.document().body, 0, 1), None);
    }

    #[test]
    fn redefine_changes_the_style_of_the_block() {
        let mut ed = Editor::new(doc());
        ed.apply_style(0, 1, Some("Heading1")).expect("apply");
        redefine(&mut ed, 0, StyleDef::Bold).expect("bold");
        redefine(&mut ed, 0, StyleDef::Bigger).expect("size");
        let s = ed
            .document()
            .resolve_style(Some("Heading1"))
            .expect("style");
        assert_eq!((s.bold, s.size), (Some(true), Some(24)));
        redefine(&mut ed, 1, StyleDef::Bold).expect("off");
        redefine(&mut ed, 1, StyleDef::Italic).expect("italic");
        redefine(&mut ed, 1, StyleDef::Smaller).expect("small");
        let s = ed
            .document()
            .resolve_style(Some("Heading1"))
            .expect("style");
        assert_eq!(
            (s.bold, s.italic, s.size),
            (Some(false), Some(true), Some(22))
        );
        ed.apply(ppew_wml::edit::Edit::SetParaProps {
            block: 0,
            props: ppew_wml::model::ParaProps {
                before: Some(120),
                ..Default::default()
            },
        })
        .expect("props");
        redefine(&mut ed, 0, StyleDef::Paragraph).expect("para");
        let s = ed
            .document()
            .resolve_style(Some("Heading1"))
            .expect("style");
        assert_eq!(s.para.before, Some(120));
        assert!(redefine(&mut ed, 9, StyleDef::Bold).is_err());
    }

    #[test]
    fn unknown_style_is_refused() {
        let mut ed = Editor::new(doc());
        assert!(ed.apply_style(0, 0, Some("Nope")).is_err());
        assert!(ed.apply_style(0, 0, Some("Strong")).is_err()); // 文字スタイルは当てない
    }
}

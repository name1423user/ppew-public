//! 道具バーと右の欄に出す「いまの選択の状態」（GPUI なし）。毎フレームではなく、文書か選択が変わったときだけ作る。

use ppew_wml::edit::{Pos, RunEffects};
use ppew_wml::model::{Align, Block, ParaProps, Run, VertAlign};

use crate::styles_ui::{self, ListKind};
use crate::text_input::TextInput;

/// 指定が無いときの大きさ（半ポイント。11pt）。
const DEFAULT_HALF: u32 = 22;

/// 選んだ中で値がそろっているか。
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Val<T> {
    #[default]
    None,
    One(T),
    Mixed,
}

impl<T: PartialEq> Val<T> {
    fn add(&mut self, v: T) {
        match self {
            Val::None => *self = Val::One(v),
            Val::One(x) if *x != v => *self = Val::Mixed,
            _ => {}
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SelState {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub sup: bool,
    pub sub: bool,
    /// ランに直接指定した書体（`None` はスタイルのまま）。
    pub font: Val<Option<String>>,
    /// 画面で効いている大きさ（半ポイント。直接指定・スタイル・既定の順）。
    pub size: Val<u32>,
    /// 大きさの −／＋ の起点（混ざっていても最初の文字の大きさ）。
    pub first_size: u32,
    pub color: Val<Option<String>>,
    /// 段落スタイルの ID。
    pub style: Val<Option<String>>,
    pub align: Option<Align>,
    pub list: Option<ListKind>,
    /// 最初の段落の直接の書式（右の欄の選択表示）。
    pub para: ParaProps,
}

pub fn compute(input: &TextInput) -> SelState {
    let doc = input.editor().document();
    let (from, to) = input.selection();
    let selected = input.has_selection();
    let blocks = input.blocks();
    let effects = if selected {
        input.effects()
    } else {
        RunEffects::default()
    };
    let mut s = SelState {
        underline: effects.underline,
        strike: effects.strike,
        sup: effects.vert_align == Some(VertAlign::Superscript),
        sub: effects.vert_align == Some(VertAlign::Subscript),
        align: input.align(),
        list: styles_ui::list_state(doc, blocks, from.block, to.block),
        first_size: DEFAULT_HALF,
        ..SelState::default()
    };
    let (mut any, mut bold, mut italic) = (false, true, true);
    let mut first_para = true;
    for b in from.block..=to.block {
        let Some(Block::Paragraph(p)) = blocks.get(b) else {
            continue;
        };
        if std::mem::take(&mut first_para) {
            s.para = p.props.clone();
        }
        s.style.add(styles_ui::current(doc, blocks, b));
        let base = doc
            .resolve_style(p.style_id.as_deref())
            .and_then(|st| st.size)
            .or(doc.default_size)
            .unwrap_or(DEFAULT_HALF);
        let mut take = |r: &Run| {
            let size = r.size.unwrap_or(base);
            if !any {
                s.first_size = size;
            }
            any = true;
            bold &= r.bold;
            italic &= r.italic;
            s.font.add(r.font.clone());
            s.size.add(size);
            s.color.add(r.color.clone());
        };
        if selected {
            let lo = if b == from.block { from.offset } else { 0 };
            let hi = if b == to.block { to.offset } else { usize::MAX };
            let mut at = 0;
            for r in &p.runs {
                let end = at + r.text.chars().count();
                if end > lo && at < hi && end > at {
                    take(r);
                }
                at = end;
            }
        } else if let Some(r) = run_at(&p.runs, Pos { ..from }.offset) {
            take(r);
        } else {
            s.first_size = base;
            s.size.add(base);
        }
    }
    // 太字・斜体の「効いている」は、文字を選んでいるときだけ（`TextInput::is_bold` と同じ決まり）。
    s.bold = selected && any && bold;
    s.italic = selected && any && italic;
    s
}

/// キャレットの直前の文字のラン（段落の頭では最初の文字）。
fn run_at(runs: &[Run], offset: usize) -> Option<&Run> {
    let mut at = 0;
    for r in runs.iter().filter(|r| !r.text.is_empty()) {
        at += r.text.chars().count();
        if at >= offset {
            return Some(r);
        }
    }
    None
}

/// 半ポイントを「11」「10.5」の形にする。
pub fn points(half: u32) -> String {
    if half.is_multiple_of(2) {
        (half / 2).to_string()
    } else {
        format!("{}.5", half / 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_wml::model::{Document, Paragraph, Style};

    fn input() -> TextInput {
        let run = |text: &str, bold: bool, size: Option<u32>| Run {
            text: text.into(),
            bold,
            size,
            ..Default::default()
        };
        let doc = Document {
            styles: vec![Style {
                id: "H".into(),
                name: "heading 1".into(),
                is_paragraph: true,
                size: Some(32),
                ..Default::default()
            }],
            body: vec![Block::Paragraph(Paragraph {
                style_id: Some("H".into()),
                runs: vec![run("ab", true, None), run("cd", false, Some(21))],
                ..Default::default()
            })],
            ..Default::default()
        };
        TextInput::new(doc, false)
    }

    fn at(offset: usize) -> Pos {
        Pos { block: 0, offset }
    }

    #[test]
    fn size_follows_the_style_and_mixed_is_told_apart() {
        let mut t = input();
        // キャレット: 直前の文字の効いている大きさ（スタイルの 16pt）。
        t.select(at(2), at(2));
        let s = compute(&t);
        assert_eq!((s.size, s.first_size), (Val::One(32), 32));
        assert!(!s.bold);
        t.select(at(0), at(2));
        assert!(compute(&t).bold);
        t.select(at(0), at(4));
        let s = compute(&t);
        assert_eq!((s.size, s.first_size, s.bold), (Val::Mixed, 32, false));
        assert_eq!(s.style, Val::One(Some("H".into())));
        t.select(at(2), at(4));
        assert_eq!(compute(&t).size, Val::One(21));
    }

    #[test]
    fn half_points_are_shown() {
        assert_eq!((points(22), points(21)), ("11".into(), "10.5".into()));
    }
}

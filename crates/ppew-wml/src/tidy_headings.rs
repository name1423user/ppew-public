//! 見出しを整える（UX-11）。太字・大きさ・行の頭の記号から見出しらしい段落を見つけ、
//! 選んだ物だけをまとめて見出しスタイルにする（元に戻す1回で戻る）。
//! shortcut: 見るのは本文の段落だけ（表のセル・テキストボックスの中は見ない）。

use crate::edit::{Edit, EditError, Editor};
use crate::model::*;
use crate::numbering::new_list_def;
use crate::toc::heading_level;

/// これより長い行は見出しとみなさない（文字数）。
const MAX_CHARS: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Title,
    H1,
    H2,
    Body,
}

impl Level {
    pub fn label(self) -> &'static str {
        match self {
            Level::Title => "題名",
            Level::H1 => "見出し1",
            Level::H2 => "見出し2",
            Level::Body => "本文",
        }
    }

    pub fn next(self) -> Level {
        match self {
            Level::Body => Level::Title,
            Level::Title => Level::H1,
            Level::H1 => Level::H2,
            Level::H2 => Level::Body,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub block: usize,
    /// 見分けた段。`Body` は「見出しらしいが、そのままにするのが無難」。
    pub level: Level,
    pub text: String,
    pub reason: String,
}

fn text(p: &Paragraph) -> String {
    p.runs.iter().map(|r| r.text.as_str()).collect()
}

/// 行の頭の記号から `(段, 記号だけで見出しと言えるか)`。
fn marker(t: &str) -> Option<(Level, bool)> {
    let t = t.trim_start();
    let mut c = t.chars();
    let first = c.next()?;
    let digit = |c: char| c.is_ascii_digit() || ('０'..='９').contains(&c);
    let number = |c: char| digit(c) || "一二三四五六七八九十百".contains(c);
    if first == '第' {
        let rest = c.as_str().trim_start_matches(number);
        if rest.len() < c.as_str().len() {
            return match rest.chars().next()? {
                '章' | '部' | '編' => Some((Level::H1, true)),
                '節' | '条' | '項' => Some((Level::H2, true)),
                _ => None,
            };
        }
    }
    if "■□◆◇●▼▶【".contains(first) {
        return Some((Level::H1, false));
    }
    if ('①'..='⑳').contains(&first) {
        return Some((Level::H2, false));
    }
    if matches!(first, '(' | '（') {
        let rest = c.as_str().trim_start_matches(number);
        return (rest.len() < c.as_str().len() && rest.starts_with([')', '）']))
            .then_some((Level::H2, false));
    }
    let roman = |c: char| ('Ⅰ'..='Ⅻ').contains(&c);
    if digit(first) || roman(first) {
        let rest = t.trim_start_matches(|c| digit(c) || roman(c));
        let mut r = rest.chars();
        let sep = r.next()?;
        let after = r.next();
        if matches!(sep, '.' | '．' | '-' | '－') && after.is_some_and(digit) {
            return Some((Level::H2, false));
        }
        // 「2026年」などは記号ではない
        return matches!(sep, '.' | '．' | '、').then_some((Level::H1, false));
    }
    None
}

fn is_title_style(s: &Style) -> bool {
    [&s.id, &s.name]
        .iter()
        .any(|n| n.eq_ignore_ascii_case("title") || n.as_str() == "表題")
}

/// 空白でないランの `(太字か, 大きさ)`。
fn looks(doc: &Document, p: &Paragraph) -> Vec<(bool, u32, usize)> {
    let st = doc.resolve_style(p.style_id.as_deref());
    let (bold, size) = st.map_or((None, None), |s| (s.bold, s.size));
    p.runs
        .iter()
        .filter(|r| !r.text.trim().is_empty())
        .map(|r| {
            (
                r.bold || bold == Some(true),
                r.size.or(size).or(doc.default_size).unwrap_or(21),
                r.text.chars().count(),
            )
        })
        .collect()
}

/// いちばん多くの文字が使っている大きさ（本文の大きさ）。
fn body_size(doc: &Document) -> u32 {
    let mut count = std::collections::BTreeMap::<u32, usize>::new();
    for b in &doc.body {
        if let Block::Paragraph(p) = b {
            for (_, size, n) in looks(doc, p) {
                *count.entry(size).or_default() += n;
            }
        }
    }
    count
        .into_iter()
        .max_by_key(|c| c.1)
        .map_or_else(|| doc.default_size.unwrap_or(21), |c| c.0)
}

/// 見出しらしい段落を本文の順に。
pub fn find(doc: &Document) -> Vec<Candidate> {
    let base = body_size(doc);
    let first = doc.body.iter().position(|b| match b {
        Block::Paragraph(p) => !text(p).trim().is_empty(),
        _ => true,
    });
    // 記号の無い候補は、大きさの順で段を決めるので後で埋める
    let mut unmarked = vec![];
    let mut out: Vec<Candidate> = vec![];
    for (i, b) in doc.body.iter().enumerate() {
        let Block::Paragraph(p) = b else { continue };
        let t = text(p);
        let line = t.trim();
        let styled = doc.resolve_style(p.style_id.as_deref()).is_some_and(|s| {
            is_title_style(&s)
                || [&s.id, &s.name].iter().any(|n| {
                    let n = n.to_lowercase();
                    n.starts_with("toc") || n.starts_with("目次") || n == "caption"
                })
        });
        if line.is_empty()
            || line.chars().count() > MAX_CHARS
            || line.contains('\t')
            || !p.fields.is_empty()
            || p.runs.iter().any(|r| r.new_field.is_some())
            || styled
            || heading_level(doc, p).is_some()
        {
            continue;
        }
        let runs = looks(doc, p);
        let bold = runs.iter().all(|r| r.0);
        let size = runs.iter().map(|r| r.1).min().unwrap_or(base);
        let big = size > base;
        let mark = marker(line);
        if !(bold || big || mark.is_some()) {
            continue;
        }
        let mut why: Vec<String> = vec![];
        if bold {
            why.push("太字".into());
        }
        if big {
            why.push(format!("本文より大きい（{}pt）", f64::from(size) / 2.0));
        }
        if mark.is_some() {
            why.push("行の頭の記号".into());
        }
        let level = if line.ends_with(['。', '.', '．', '！', '!', '？', '?']) {
            why.push("文の形で終わるので本文".into());
            Level::Body
        } else if Some(i) == first && size >= base + 4 && mark.is_none() {
            why.push("最初の行".into());
            Level::Title
        } else if let Some((level, strong)) = mark {
            // 番号や記号だけの行は、箇条書きのことが多い
            if strong || bold || big {
                level
            } else {
                why.push("記号だけなので本文（箇条書きかもしれない）".into());
                Level::Body
            }
        } else {
            unmarked.push((out.len(), size));
            Level::H1
        };
        out.push(Candidate {
            block: i,
            level,
            text: line.to_string(),
            reason: why.join("・"),
        });
    }
    let top = unmarked.iter().map(|u| u.1).max();
    for (k, size) in unmarked {
        if let Some(c) = out.get_mut(k)
            && Some(size) < top
        {
            c.level = Level::H2;
        }
    }
    out
}

/// その段のスタイル。無ければ `styles` に定義を足して ID を返す。
fn style_for(styles: &mut Vec<Style>, level: Level) -> String {
    let (id, name, size) = match level {
        Level::Title => ("Title", "Title", 40),
        Level::H1 => ("Heading1", "heading 1", 32),
        _ => ("Heading2", "heading 2", 28),
    };
    let probe = Document {
        styles: styles.clone(),
        ..Default::default()
    };
    let found = styles.iter().filter(|s| s.is_paragraph).find(|s| {
        if level == Level::Title {
            return is_title_style(s);
        }
        let p = Paragraph {
            style_id: Some(s.id.clone()),
            ..Default::default()
        };
        heading_level(&probe, &p) == Some(if level == Level::H1 { 1 } else { 2 })
    });
    if let Some(s) = found {
        return s.id.clone();
    }
    let taken = |x: &str| styles.iter().any(|s| s.id.eq_ignore_ascii_case(x));
    let mut new_id = id.to_string();
    while taken(&new_id) {
        new_id.insert_str(0, "Ppew");
    }
    let base = styles
        .iter()
        .find(|s| s.is_default && s.is_paragraph)
        .map(|s| s.id.clone());
    styles.push(Style {
        id: new_id.clone(),
        name: name.into(),
        based_on: base,
        is_paragraph: true,
        bold: Some(true),
        size: Some(size),
        para: ParaProps {
            before: Some(240),
            keep_next: Some(true),
            keep_lines: Some(true),
            ..Default::default()
        },
        ..Default::default()
    });
    new_id
}

impl Editor {
    /// `picks`（本文のブロックの位置と段）の段落を見出し・題名のスタイルにし、変えた数を返す。
    /// `Body` は何もしない。文字の直接の書式は変えない。
    /// `number` は見出しに番号の一覧を付ける（行の頭に記号がある段落と題名には付けない）。
    pub fn apply_headings(
        &mut self,
        picks: &[(usize, Level)],
        number: bool,
    ) -> Result<usize, EditError> {
        let doc = self.document();
        let mut picks: Vec<_> = picks.iter().filter(|p| p.1 != Level::Body).collect();
        picks.sort_by_key(|p| p.0);
        let (Some(first), Some(last)) = (picks.first().map(|p| p.0), picks.last().map(|p| p.0))
        else {
            return Ok(0);
        };
        let mut with = doc
            .body
            .get(first..=last)
            .ok_or(EditError::OutOfRange)?
            .to_vec();
        let mut styles = doc.styles.clone();
        let mut numbering = doc.numbering.clone();
        let mut list = None;
        for &&(block, level) in &picks {
            let Some(Block::Paragraph(p)) = with.get_mut(block - first) else {
                return Err(EditError::NotParagraph);
            };
            p.style_id = Some(style_for(&mut styles, level));
            if number && level != Level::Title && marker(&text(p)).is_none() {
                let num_id = *list.get_or_insert_with(|| new_list_def(&mut numbering, true));
                p.numbering = Some(NumRef {
                    num_id,
                    level: u32::from(level == Level::H2),
                });
            }
        }
        let (n, remove) = (picks.len(), with.len());
        if styles == doc.styles {
            self.apply(Edit::Replace {
                at: first,
                remove,
                with,
            })?;
        } else {
            self.replace_styled(first, remove, with, styles)?;
        }
        if list.is_some() {
            // 一覧の定義は元に戻しても残る（使われないだけ。`start_list` と同じ）
            self.set_numbering(numbering);
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn para(t: &str, bold: bool, size: Option<u32>) -> Block {
        Block::Paragraph(Paragraph {
            runs: vec![Run {
                text: t.into(),
                bold,
                size,
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        })
    }

    fn doc() -> Document {
        let body = "これは本文の長い文です。本文の大きさを決めるために、いくつも文字があります。";
        Document {
            body: vec![
                para("会の きまり", false, Some(36)),
                para(body, false, None),
                para("第1章 目的", false, None),
                para("集まる日", true, None),
                para("必ず本人に聞くこと。", true, None),
                para("1. りんご", false, None),
                para("（2）持ち物", true, None),
                para("2026年の予定", false, None),
                para(body, true, None),
            ],
            default_size: Some(21),
            ..Default::default()
        }
    }

    #[test]
    fn finds_candidates_with_levels_and_reasons() {
        let got: Vec<_> = find(&doc()).iter().map(|c| (c.block, c.level)).collect();
        assert_eq!(
            got,
            vec![
                (0, Level::Title),
                (2, Level::H1),
                (3, Level::H1),
                (4, Level::Body),
                (5, Level::Body),
                (6, Level::H2),
                (8, Level::Body),
            ]
        );
        assert!(find(&doc())[3].reason.contains("文の形"));
    }

    #[test]
    fn applies_only_picks_and_one_undo_restores_all() {
        let before = doc();
        let mut e = Editor::new(before.clone());
        assert_eq!(e.apply_headings(&[(4, Level::Body)], false), Ok(0));
        assert!(!e.can_undo());
        let picks = [(3, Level::H2), (0, Level::Title), (2, Level::H1)];
        assert_eq!(e.apply_headings(&picks, true), Ok(3));
        let d = e.document();
        let para = |i: usize| match &d.body[i] {
            Block::Paragraph(p) => p,
            other => panic!("{other:?}"),
        };
        assert_eq!(para(0).style_id.as_deref(), Some("Title"));
        assert_eq!(para(3).style_id.as_deref(), Some("Heading2"));
        assert_eq!(para(4).style_id, None);
        // 記号のある行には番号を重ねない
        assert!(para(2).numbering.is_none() && para(3).numbering.is_some());
        assert_eq!(para(0).runs[0].size, Some(36));
        assert_eq!(crate::toc::entries(d, 3).len(), 2);
        assert!(find(d).iter().all(|c| ![0, 2, 3].contains(&c.block)));
        assert!(e.undo());
        assert_eq!(e.document().body, before.body);
        assert_eq!(e.document().styles, before.styles);
        assert!(!e.can_undo());
    }

    #[test]
    fn saved_document_keeps_the_new_heading_styles() {
        let mut d = Document::new_blank();
        d.styles.retain(|s| s.id == "Normal");
        d.body = vec![para("集まる日", true, None)];
        let mut e = Editor::new(d);
        e.apply_headings(&[(0, Level::H1)], true).expect("apply");
        let out = crate::save::save_new(e.document()).expect("save");
        let back = crate::docx::load_docx_bytes(out).expect("reopen");
        assert_eq!(crate::toc::entries(&back, 3).len(), 1);
    }
}

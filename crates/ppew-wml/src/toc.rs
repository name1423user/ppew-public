//! 目次の作成と更新・フィールドの更新（WR-M4-4a）。
//! shortcut: 目次は見出しの文字＋タブ＋ページ番号の通常の段落（スタイル `TOC1`〜）で作る。Word の目次フィールド
//! （`TOC \o`）は作らない（フィールドを新しく書く保存が未対応）。ページ番号は呼ぶ側が `page_of`（本文のブロックの位置 → ページ）で渡す。

use crate::edit::{EditError, Editor};
use crate::fields::{FieldCtx, eval};
use crate::model::{Block, Document, ParaProps, Paragraph, Run};
use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocEntry {
    pub block: usize,
    pub level: u32,
    pub text: String,
}

fn text(p: &Paragraph) -> String {
    let shown = p.runs.iter().filter(|r| !r.hidden);
    shown.map(|r| r.text.as_str()).collect()
}

/// `Heading 1`・`見出し 1`・`heading1` などの末尾の数字（1〜9）。
fn level_of(name: &str, prefixes: &[&str]) -> Option<u32> {
    let n = name.to_lowercase().replace(' ', "");
    prefixes
        .iter()
        .find_map(|p| n.strip_prefix(p))
        .and_then(|d| d.parse::<u32>().ok())
        .filter(|l| (1..=9).contains(l))
}

fn style_names(doc: &Document, p: &Paragraph) -> Option<(String, String)> {
    let st = doc.resolve_style(p.style_id.as_deref())?;
    Some((st.id, st.name))
}

pub fn heading_level(doc: &Document, p: &Paragraph) -> Option<u32> {
    let (id, name) = style_names(doc, p)?;
    level_of(&id, &["heading", "見出し"]).or_else(|| level_of(&name, &["heading", "見出し"]))
}

/// 目次の段落と、その行き先の見出しの `body` の番号の組（目次に出る順に見出しを探す）。
pub fn toc_targets(doc: &Document) -> Vec<(usize, usize)> {
    let heads = entries(doc, 9);
    let mut from = 0;
    let lines = doc.body.iter().enumerate().filter_map(|(i, b)| match b {
        Block::Paragraph(p) if toc_level(doc, p).is_some() => Some((i, text(p))),
        _ => None,
    });
    lines
        .filter_map(|(i, line)| {
            // 末尾のタブから後ろはページ番号。手前に番号が付くことがある。
            let title = line.rsplit_once('\t').map_or(line.as_str(), |t| t.0);
            let hit = |e: &TocEntry| title.ends_with(e.text.trim());
            // 続きから探し、無ければ頭から
            let found = heads[from..].iter().position(hit).map(|k| from + k);
            let k = found.or_else(|| heads.iter().position(hit))?;
            from = k + 1;
            Some((i, heads[k].block))
        })
        .collect()
}

fn toc_level(doc: &Document, p: &Paragraph) -> Option<u32> {
    if let Some(l) = p
        .style_id
        .as_deref()
        .and_then(|i| level_of(i, &["toc", "目次"]))
    {
        return Some(l);
    }
    let (id, name) = style_names(doc, p)?;
    level_of(&id, &["toc", "目次"]).or_else(|| level_of(&name, &["toc", "目次"]))
}

/// 見出し（`max_level` まで）の一覧。目次の段落自身は含めない。
pub fn entries(doc: &Document, max_level: u32) -> Vec<TocEntry> {
    doc.body
        .iter()
        .enumerate()
        .filter_map(|(i, b)| {
            let Block::Paragraph(p) = b else { return None };
            let level = heading_level(doc, p).filter(|&l| l <= max_level)?;
            let t = text(p);
            (!t.trim().is_empty() && toc_level(doc, p).is_none()).then_some(TocEntry {
                block: i,
                level,
                text: t,
            })
        })
        .collect()
}

fn toc_paragraphs(doc: &Document, es: &[TocEntry], page_of: &dyn Fn(usize) -> u32) -> Vec<Block> {
    es.iter()
        .map(|e| {
            let id = format!("TOC{}", e.level);
            let has = doc.styles.iter().any(|s| s.id == id);
            Block::Paragraph(Paragraph {
                // 定義の無いスタイル名でも、更新で見つけられるよう印として付ける
                style_id: Some(id),
                props: ParaProps {
                    left: (!has).then_some((e.level as i32 - 1) * 440),
                    ..Default::default()
                },
                runs: vec![Run {
                    text: format!("{}\t{}", e.text, page_of(e.block)),
                    ..Default::default()
                }]
                .into(),
                ..Default::default()
            })
        })
        .collect()
}

impl Editor {
    /// `at` に目次を差し込む。差し込んだ段落の数を返す。
    pub fn insert_toc(
        &mut self,
        at: usize,
        max_level: u32,
        page_of: &dyn Fn(usize) -> u32,
    ) -> Result<usize, EditError> {
        if at > self.document().body.len() || !(1..=9).contains(&max_level) {
            return Err(EditError::OutOfRange);
        }
        let with = toc_paragraphs(
            self.document(),
            &entries(self.document(), max_level),
            page_of,
        );
        let n = with.len();
        self.apply(crate::edit::Edit::Replace {
            at,
            remove: 0,
            with,
        })?;
        Ok(n)
    }

    /// 最初の目次（スタイルが `TOC1`〜・`目次 1`〜 の続きの段落）を作り直す。
    /// 返すのは、作り直す前の目次のブロックの範囲と、作った段落の数（目次が無ければ `Ok(None)`）。
    /// shortcut: 先頭の 1 か所だけ。Word の目次フィールド（段落に `fldChar`）を作り直すと保存で断る。
    pub fn update_toc(
        &mut self,
        max_level: u32,
        page_of: &dyn Fn(usize) -> u32,
    ) -> Result<Option<(Range<usize>, usize)>, EditError> {
        let doc = self.document();
        let is_toc = |b: &Block| matches!(b, Block::Paragraph(p) if toc_level(doc, p).is_some());
        let Some(start) = doc.body.iter().position(is_toc) else {
            return Ok(None);
        };
        let n = doc.body[start..].iter().take_while(|b| is_toc(b)).count();
        let with = toc_paragraphs(doc, &entries(doc, max_level), page_of);
        let made = with.len();
        self.apply(crate::edit::Edit::Replace {
            at: start,
            remove: n,
            with,
        })?;
        Ok(Some((start..start + n, made)))
    }

    /// 本文の段落のフィールドの保存値を計算し直す（ページ番号・総ページ数・日付）。更新した数を返す。
    /// 保存は未対応（フィールドの更新結果を書くと `save_edited` が断る）。
    pub fn update_fields(&mut self, cx: &FieldCtx) -> Result<usize, EditError> {
        let mut changed = vec![];
        for (i, b) in self.document().body.iter().enumerate() {
            let Block::Paragraph(p) = b else { continue };
            let mut q = p.clone();
            for f in &mut q.fields {
                f.cached = eval(f, cx);
            }
            if q.fields != p.fields {
                changed.push((i, q));
            }
        }
        let (Some(first), Some(last)) = (changed.first().map(|c| c.0), changed.last().map(|c| c.0))
        else {
            return Ok(0);
        };
        let mut with: Vec<Block> = self.document().body[first..=last].to_vec();
        for (i, q) in &changed {
            with[i - first] = Block::Paragraph(q.clone());
        }
        self.apply(crate::edit::Edit::Replace {
            at: first,
            remove: with.len(),
            with,
        })?;
        Ok(changed.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Field, Style};

    fn para(style: Option<&str>, t: &str) -> Block {
        Block::Paragraph(Paragraph {
            style_id: style.map(Into::into),
            runs: vec![Run {
                text: t.into(),
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        })
    }

    fn editor() -> Editor {
        let st = |id: &str, name: &str| Style {
            id: id.into(),
            name: name.into(),
            is_paragraph: true,
            ..Default::default()
        };
        Editor::new(Document {
            styles: vec![
                st("Heading1", "heading 1"),
                st("Heading2", "heading 2"),
                st("TOC1", "toc 1"),
            ],
            body: vec![
                para(Some("Heading1"), "One"),
                para(None, "body"),
                para(Some("Heading2"), "Two"),
                para(Some("Heading1"), "  "),
            ],
            ..Default::default()
        })
    }

    #[test]
    fn insert_and_update_toc() {
        let mut e = editor();
        let es = entries(e.document(), 2);
        assert_eq!(
            es.iter().map(|x| (x.block, x.level)).collect::<Vec<_>>(),
            vec![(0, 1), (2, 2)]
        );
        assert_eq!(entries(e.document(), 1).len(), 1);
        assert_eq!(e.insert_toc(0, 2, &|b| b as u32 + 1).unwrap(), 2);
        let Block::Paragraph(p) = &e.document().body[0] else {
            panic!()
        };
        assert_eq!(p.style_id.as_deref(), Some("TOC1"));
        assert_eq!(p.runs[0].text, "One\t1");
        let Block::Paragraph(p) = &e.document().body[1] else {
            panic!()
        };
        assert_eq!(
            (p.style_id.as_deref(), p.props.left),
            (Some("TOC2"), Some(440))
        );
        // 見出しが動いてページが変わる → 更新
        let done = e.update_toc(2, &|b| b as u32 * 10).unwrap();
        assert_eq!(done, Some((0..2, 2)));
        let Block::Paragraph(p) = &e.document().body[1] else {
            panic!()
        };
        assert_eq!(p.runs[0].text, "Two\t40");
        assert_eq!(e.document().body.len(), 6);
        assert_eq!(editor().update_toc(2, &|_| 1), Ok(None));
    }

    #[test]
    fn update_fields_recomputes_cached() {
        let mut e = Editor::new(Document {
            body: vec![
                para(None, "x"),
                Block::Paragraph(Paragraph {
                    fields: vec![
                        Field {
                            instr: "PAGE".into(),
                            cached: "1".into(),
                        },
                        Field {
                            instr: "NUMPAGES".into(),
                            cached: "9".into(),
                        },
                    ],
                    ..Default::default()
                }),
            ],
            ..Default::default()
        });
        let cx = FieldCtx {
            page: 3,
            num_pages: 9,
            today: (2026, 1, 2),
        };
        assert_eq!(e.update_fields(&cx).unwrap(), 1);
        let Block::Paragraph(p) = &e.document().body[1] else {
            panic!()
        };
        assert_eq!(p.fields[0].cached, "3");
        assert_eq!(e.update_fields(&cx).unwrap(), 0);
        assert!(e.undo());
    }
}

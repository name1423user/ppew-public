//! コピー・切り取り・貼り付けのモデル側（SPEC 114）。画面の OS クリップボードとの受け渡しは UI 側。
//!
//! 他のアプリから貼る文字は D-046 と同じく利用者の入力として扱う（Writer には評価する式が無い）。
//! 改行は段落に分け、タブ以外の制御文字（改ページ U+000C を含む）は落とす。

use crate::edit::{
    Edit, EditError, Editor, PASTE_MAX_CHARS, Pos, char_len, divide_runs, keep_joined, split_runs,
};
use crate::model::{Block, Paragraph, Run, Table};
use crate::revisions::{marks_after_insert, next_revision_id, refresh_marks, split_marks};

/// 書式つきの断片。1段落以上。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Clip {
    pub paras: Vec<Paragraph>,
}

impl Clip {
    pub fn plain_text(&self) -> String {
        let line = |p: &Paragraph| {
            let shown = p.runs.iter().filter(|r| !r.hidden);
            shown.map(|r| r.text.as_str()).collect::<String>()
        };
        self.paras.iter().map(line).collect::<Vec<_>>().join("\n")
    }
}

fn sanitize(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace(['\r', '\u{2028}', '\u{2029}'], "\n")
        .chars()
        .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
        .collect()
}

fn table_rows(t: &Table) -> impl Iterator<Item = Paragraph> + '_ {
    let cell = |blocks: &Vec<Block>| {
        let paras = blocks.iter().filter_map(|b| match b {
            Block::Paragraph(p) => Some(p.runs.iter().map(|r| r.text.as_str()).collect()),
            _ => None,
        });
        paras.collect::<Vec<String>>().join(" ")
    };
    t.rows.iter().map(move |row| Paragraph {
        runs: vec![Run {
            text: row.cells.iter().map(cell).collect::<Vec<_>>().join("\t"),
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    })
}

impl Editor {
    pub fn copy(&self, from: Pos, to: Pos) -> Result<Clip, EditError> {
        let mut paras = Vec::new();
        self.checked(from)?;
        self.checked(to)?;
        if from > to {
            return Err(EditError::OutOfRange);
        }
        for b in from.block..=to.block {
            // 表は、行ごとにセルをタブで区切った段落にする（書式と表の形は写らない）。
            if let Some(Block::Table(t)) = self.document().body.get(b) {
                paras.extend(table_rows(t));
                continue;
            }
            let mut p = self.para(b)?.clone();
            let s = if b == from.block { from.offset } else { 0 };
            let e = if b == to.block {
                to.offset
            } else {
                char_len(&p.runs)
            };
            // 文字の無いランは、削除で消える分（`from`〜`to` の内側）だけ写す。端のものは文書に残るので写さない
            let j = split_runs(&mut p.runs, e);
            if b == to.block {
                p.runs.truncate(j);
            }
            let mut i = split_runs(&mut p.runs, s);
            if b == from.block {
                while p.runs.get(i).is_some_and(|r| r.text.is_empty()) {
                    i += 1;
                }
            }
            p.runs.drain(..i);
            // 読み込んだ画像は元のランが無いと保存できないので写さない
            p.images.clear();
            p.source = Default::default();
            for r in &mut p.runs {
                r.source = Default::default();
                r.link = None;
                r.image = None;
            }
            paras.push(p);
        }
        Ok(Clip { paras })
    }

    pub fn cut(&mut self, from: Pos, to: Pos) -> Result<Clip, EditError> {
        let clip = self.copy(from, to)?;
        self.apply(Edit::DeleteRange { from, to })?;
        Ok(clip)
    }

    /// 書式つきで貼る。
    pub fn paste(&mut self, pos: Pos, clip: &Clip) -> Result<(), EditError> {
        let n = clip.paras.len();
        if n == 0 {
            return Ok(());
        }
        let chars: usize = clip.paras.iter().map(|p| char_len(&p.runs)).sum();
        if chars > PASTE_MAX_CHARS {
            return Err(EditError::TooLarge);
        }
        let p = self.para(pos.block)?;
        if pos.offset > char_len(&p.runs) {
            return Err(EditError::OutOfRange);
        }
        if let Some(step) = self.tracked_paste(pos, clip)? {
            return self.run(step);
        }
        let (head, mut tail) = divide_runs(&p.runs, pos.offset);
        keep_joined(&mut tail, &p.runs);
        let mut first = p.clone();
        first.runs = head.into();
        first.runs.extend(clip.paras[0].runs.iter().cloned());
        // 空の段落へ何段落か貼るときは、1段落目もコピー元のスタイルと一覧にする。
        if n > 1 && char_len(&p.runs) == 0 {
            let from = &clip.paras[0];
            first.style_id.clone_from(&from.style_id);
            first.numbering.clone_from(&from.numbering);
            first.props.clone_from(&from.props);
        }
        let added = char_len(&clip.paras[0].runs);
        let mut with = vec![Block::Paragraph(first)];
        if n == 1 {
            if let Some(Block::Paragraph(f)) = with.first_mut() {
                f.runs.extend(tail);
                marks_after_insert(f, pos.offset, added);
            }
        } else {
            // 変更履歴の印は、付いている文字と一緒に分ける
            let (left, right) = if p.revisions.is_empty() {
                Default::default()
            } else {
                let mut next = next_revision_id(self.document()).max(self.revision_floor);
                split_marks(&p.revisions, pos.offset, &mut next)
            };
            let last = char_len(&clip.paras[n - 1].runs);
            with.extend(clip.paras[1..].iter().cloned().map(Block::Paragraph));
            if let Some(Block::Paragraph(l)) = with.last_mut() {
                l.runs.extend(tail);
                l.revisions = right
                    .into_iter()
                    .map(|mut m| {
                        (m.start, m.end) = (m.start + last, m.end + last);
                        m
                    })
                    .collect();
                refresh_marks(l);
            }
            if let Some(Block::Paragraph(f)) = with.first_mut() {
                f.revisions = left;
                refresh_marks(f);
            }
            // 後ろの段落へ回る文字は、元の書式と書けない中身をこの段落から引く
            if let [Block::Paragraph(f), .., Block::Paragraph(l)] = &mut with[..] {
                self.divide_source(f, l);
            }
        }
        self.run(crate::edit::Step::Body(pos.block, 1, with))
    }

    /// 文字だけを貼る。書式は挿入位置の直前の文字と同じ、段落の書式は貼る先と同じ。
    pub fn paste_text(&mut self, pos: Pos, text: &str) -> Result<(), EditError> {
        if text.chars().count() > PASTE_MAX_CHARS {
            return Err(EditError::TooLarge);
        }
        let p = self.para(pos.block)?;
        let mut like = Run::default();
        let mut acc = 0;
        for r in &p.runs {
            let l = r.text.chars().count();
            if pos.offset > acc {
                like = Run {
                    bold: r.bold,
                    italic: r.italic,
                    underline: r.underline,
                    strike: r.strike,
                    vert_align: r.vert_align,
                    ..Default::default()
                };
            }
            acc += l;
            if pos.offset <= acc {
                break;
            }
        }
        let paras = sanitize(text)
            .split('\n')
            .map(|line| Paragraph {
                style_id: p.style_id.clone(),
                numbering: p.numbering.clone(),
                props: p.props.clone(),
                runs: if line.is_empty() {
                    vec![].into()
                } else {
                    vec![Run {
                        text: line.to_string(),
                        ..like.clone()
                    }]
                    .into()
                },
                ..Default::default()
            })
            .collect();
        self.paste(pos, &Clip { paras })
    }
}

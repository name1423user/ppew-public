//! 版との違い（UX-01、GPUI なし）。単位は本文の段落（表は1つのブロック）。
//! 元の XML の場所は保存で動くので、比べるときは落とす。

use ppew_wml::model::{Block, Document, Paragraph, Run};

/// 違う1件。`then`・`now` は本文（`Document::body`）の番号。`then` だけ = いまは無い、`now` だけ = この版に無い。
/// `at` は、いまの本文へこの版の段落を足すときの位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Diff {
    pub then: Option<usize>,
    pub now: Option<usize>,
    pub at: usize,
}

pub const NO_HERE: &str = "この段落は画像・脚注・表などを含むため、ここだけは戻せません。「全部この版に戻す」か「写しとして開く」を使ってください";

/// 突き合わせる升目の上限。超えたら、前後の同じ所を除いた残りを順に組にする。
const CELLS_MAX: usize = 4_000_000;

/// 比べるための形（画像は部品の名前にする）。
type Key = (Block, Vec<Option<String>>);

fn plain_run(r: &Run) -> Run {
    let mut r = r.clone();
    r.source = Default::default();
    if let Some(f) = &mut r.field {
        f.id = 0;
    }
    r
}

/// 区切り方だけが違うランは1つにする。
fn plain_runs(runs: &[Run]) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    for r in runs.iter().map(plain_run) {
        let joinable =
            |x: &Run| x.note_ref.is_none() && x.new_image.is_none() && x.new_field.is_none();
        if let Some(last) = out.last_mut()
            && joinable(last)
            && joinable(&r)
            && (Run {
                text: String::new(),
                ..last.clone()
            }) == (Run {
                text: String::new(),
                ..r.clone()
            })
        {
            last.text.push_str(&r.text);
        } else if !r.text.is_empty() || !joinable(&r) {
            out.push(r);
        }
    }
    out
}

fn plain_block(b: &Block, doc: &Document, images: &mut Vec<Option<String>>) -> Block {
    match b {
        Block::Paragraph(p) => {
            images.extend(
                p.images
                    .iter()
                    .map(|&i| doc.images.get(i).and_then(|m| m.part.clone())),
            );
            Block::Paragraph(Paragraph {
                runs: plain_runs(&p.runs).into(),
                images: vec![],
                source: Default::default(),
                ..p.clone()
            })
        }
        Block::Table(t) => {
            let mut t = t.clone();
            t.source = Default::default();
            for row in &mut t.rows {
                row.source = Default::default();
                row.cell_from.clear();
                for b in row.cells.iter_mut().flatten() {
                    *b = plain_block(b, doc, images);
                }
            }
            Block::Table(t)
        }
        Block::Other(_) => Block::Other(Default::default()),
    }
}

fn key(b: &Block, doc: &Document) -> Key {
    let mut images = Vec::new();
    (plain_block(b, doc, &mut images), images)
}

fn keys(doc: &Document) -> Vec<(usize, Key)> {
    doc.body
        .iter()
        .enumerate()
        .filter(|(_, b)| !matches!(b, Block::Other(_)))
        .map(|(i, b)| (i, key(b, doc)))
        .collect()
}

/// 同じ中身の組（古い順の番号の組）。いちばん長い共通の並び。
fn common(a: &[(usize, Key)], b: &[(usize, Key)]) -> Vec<(usize, usize)> {
    let head = a.iter().zip(b).take_while(|(x, y)| x.1 == y.1).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x.1 == y.1)
        .count();
    let (x, y) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let mut out: Vec<(usize, usize)> = (0..head).map(|i| (i, i)).collect();
    // shortcut: 大きく違う長い文書は突き合わせない。要るようになったら Myers にする。
    if x.len().saturating_mul(y.len()) <= CELLS_MAX {
        let w = y.len() + 1;
        let mut t = vec![0u32; (x.len() + 1) * w];
        for i in (0..x.len()).rev() {
            for j in (0..y.len()).rev() {
                t[i * w + j] = if x[i].1 == y[j].1 {
                    t[(i + 1) * w + j + 1] + 1
                } else {
                    t[(i + 1) * w + j].max(t[i * w + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < x.len() && j < y.len() {
            if x[i].1 == y[j].1 {
                out.push((head + i, head + j));
                (i, j) = (i + 1, j + 1);
            } else if t[(i + 1) * w + j] >= t[i * w + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    out.extend((0..tail).map(|k| (a.len() - tail + k, b.len() - tail + k)));
    out
}

/// `then`（版）と `now`（いま）の違う段落。
pub fn diff(then: &Document, now: &Document) -> Vec<Diff> {
    let (a, b) = (keys(then), keys(now));
    let mut anchors = common(&a, &b);
    anchors.push((a.len(), b.len()));
    let mut out = Vec::new();
    let (mut i, mut j, mut at) = (0, 0, 0);
    for (ai, bj) in anchors {
        // 共通の段落に挟まれた区間は、順に組にする。
        while i < ai || j < bj {
            let then = (i < ai).then(|| a[i].0);
            let now = (j < bj).then(|| b[j].0);
            out.push(Diff {
                then,
                now,
                at: now.unwrap_or(at),
            });
            i += usize::from(then.is_some());
            j += usize::from(now.is_some());
            at = now.map_or(at, |n| n + 1);
        }
        at = b.get(bj).map_or(at, |k| k.0 + 1);
        (i, j) = (ai + 1, bj + 1);
    }
    out
}

/// 本文の段落のほかに違う所があるか（この画面では段落にしか印を付けない）。
pub fn other_differs(then: &Document, now: &Document) -> bool {
    let text = |d: &Document| {
        let blocks = d
            .headers_footers
            .iter()
            .flat_map(|h| &h.blocks)
            .chain(d.footnotes.iter().flat_map(|n| &n.blocks))
            .chain(d.comments.iter().flat_map(|c| &c.blocks))
            .map(|b| key(b, d))
            .collect::<Vec<_>>();
        let pages: Vec<_> = d
            .sections
            .iter()
            .map(|s| {
                let mut s = s.clone();
                s.source = Default::default();
                s.header_footer_refs.clear();
                s
            })
            .collect();
        (blocks, pages)
    };
    text(then) != text(now)
}

/// 段落の文字（表はセルを `/` でつなぐ）。
pub fn text_of(b: &Block) -> String {
    match b {
        Block::Paragraph(p) => p.runs.iter().map(|r| r.text.as_str()).collect(),
        Block::Table(t) => t
            .rows
            .iter()
            .flat_map(|r| r.cells.iter().flatten())
            .map(text_of)
            .collect::<Vec<_>>()
            .join(" / "),
        Block::Other(_) => String::new(),
    }
}

/// 文字とランの書式だけの段落（この版の中身を、いまの文書へそのまま持ち込める）。
fn simple(p: &Paragraph, now: &Document) -> bool {
    p.images.is_empty()
        && p.fields.is_empty()
        && p.revisions.is_empty()
        && p.style_id
            .as_ref()
            .is_none_or(|id| now.styles.iter().any(|s| &s.id == id))
        && p.numbering
            .as_ref()
            .is_none_or(|n| now.numbering.level(n.num_id, n.level).is_some())
        && p.runs.iter().all(|r| {
            r.note_ref.is_none()
                && r.new_image.is_none()
                && r.md_link.is_none()
                && r.new_field.is_none()
                && r.field.is_none()
        })
}

/// 「ここだけ前に戻す」で入れるブロック。`original` は開いた時の本文。
///
/// 開いた時の本文に同じ中身があればそれを使う（元の XML のまま保存される）。無ければ、文字と書式だけの段落に
/// 限って写す。shortcut: この写しには、モデルに無い書式（蛍光ペンなど）は付かない。
pub fn block_to_restore(
    then: &Document,
    d: Diff,
    now: &Document,
    original: &[Block],
) -> Result<Option<Block>, &'static str> {
    let Some(old) = d.then.and_then(|i| then.body.get(i)) else {
        return Ok(None);
    };
    let want = key(old, then);
    let in_use = |o: &Block| {
        now.body
            .iter()
            .enumerate()
            .any(|(i, b)| Some(i) != d.now && source(b) == source(o))
    };
    if let Some(o) = original.iter().find(|o| key(o, now) == want && !in_use(o)) {
        return Ok(Some(o.clone()));
    }
    let Block::Paragraph(p) = old else {
        return Err(NO_HERE);
    };
    if !simple(p, then) || !simple(p, now) {
        return Err(NO_HERE);
    }
    let mut p = p.clone();
    p.runs
        .iter_mut()
        .for_each(|r| r.source = Default::default());
    // いまの段落の XML（段落の未知の書式・節の区切り）は引き継ぐ。
    p.source = match d.now.and_then(|i| now.body.get(i)) {
        Some(Block::Paragraph(n)) => n.source.clone(),
        _ => Default::default(),
    };
    Ok(Some(Block::Paragraph(p)))
}

fn source(b: &Block) -> Option<&ppew_wml::model::Source> {
    let s = match b {
        Block::Paragraph(p) => &p.source,
        Block::Table(t) => &t.source,
        Block::Other(s) => s,
    };
    (!s.part.is_empty()).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(texts: &[&str]) -> Document {
        let mut d = Document::new_blank();
        d.body = texts
            .iter()
            .map(|t| {
                Block::Paragraph(Paragraph {
                    runs: vec![Run {
                        text: (*t).to_string(),
                        ..Default::default()
                    }]
                    .into(),
                    ..Default::default()
                })
            })
            .collect();
        d
    }

    fn pairs(a: &[&str], b: &[&str]) -> Vec<(Option<usize>, Option<usize>, usize)> {
        diff(&doc(a), &doc(b))
            .iter()
            .map(|d| (d.then, d.now, d.at))
            .collect()
    }

    #[test]
    fn versions_diff_by_paragraph() {
        assert!(pairs(&["a", "b"], &["a", "b"]).is_empty());
        assert_eq!(
            pairs(&["a", "b", "c"], &["a", "B", "c"]),
            [(Some(1), Some(1), 1)]
        );
        assert_eq!(pairs(&["a", "b", "c"], &["a", "c"]), [(Some(1), None, 1)]);
        assert_eq!(pairs(&["a", "c"], &["a", "x", "c"]), [(None, Some(1), 1)]);
        assert_eq!(pairs(&["a"], &["z", "a"]), [(None, Some(0), 0)]);
        assert_eq!(pairs(&["a", "b"], &["a"]), [(Some(1), None, 1)]);
        assert_eq!(pairs(&["x", "a"], &["a"]), [(Some(0), None, 0)]);
    }

    #[test]
    fn versions_diff_ignores_run_splits_but_not_format() {
        let a = doc(&["abc"]);
        let mut b = a.clone();
        if let Block::Paragraph(p) = &mut b.body[0] {
            p.runs[0].text = "a".into();
            p.runs.push(Run {
                text: "bc".into(),
                ..Default::default()
            });
        }
        assert!(diff(&a, &b).is_empty());
        if let Block::Paragraph(p) = &mut b.body[0] {
            p.runs[1].bold = true;
        }
        assert_eq!(diff(&a, &b).len(), 1);
    }

    #[test]
    fn versions_refuses_paragraph_it_cannot_copy() {
        let mut a = doc(&["a"]);
        if let Block::Paragraph(p) = &mut a.body[0] {
            p.images = vec![0];
        }
        let b = doc(&["b"]);
        let d = diff(&a, &b)[0];
        assert_eq!(block_to_restore(&a, d, &b, &[]), Err(NO_HERE));
    }
}

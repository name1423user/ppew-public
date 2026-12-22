//! 作り直す段落のための、元の XML の引き当て（UI-2k）。段落を割る・つなぐ・中身を消すと、ランは別の段落へ
//! 移る。ここでは元の段落を「ラン」と「ランでない子（ブックマーク・コメントの範囲・フィールドの区切り・
//! 削除の記録など）」に分け、ランは元の入れ物（リンク・挿入・コンテンツコントロールなど）ごと、ランでない子は
//! どの段落のどのランの前後に書くかを、本文全体で一度だけ決める（二重にも欠けもしない）。

use super::body::{moved_from, rewritable};
use super::raw::Raw;
use crate::model::*;
use crate::revisions::{Decisions, mark_key};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// ランでない子、または画面の文字を持たないラン。`at` は元の段落で次に来るランの番号（ランなら自分の番号）。
pub(super) struct Marker<'a> {
    pub at: usize,
    pub node: &'a Raw,
    pub chain: Vec<&'a Raw>,
}

/// 元の段落 1 つを平らにしたもの。
#[derive(Default)]
pub(super) struct Flat<'a> {
    /// ランと、それを包む要素（外側から）。添字は `Run::source.index`。
    pub runs: Vec<(&'a Raw, Vec<&'a Raw>)>,
    pub markers: Vec<Marker<'a>>,
    /// `markers` に移したランの番号。
    structural: BTreeSet<usize>,
}

impl Flat<'_> {
    /// `i` 番目のランを `markers` が書くか。
    pub fn is_marker(&self, i: usize) -> bool {
        self.structural.contains(&i)
    }
}

/// 画面の文字にならず、位置で残すラン（複雑なフィールドの区切り・削除の記録・コメントの参照）。
fn structural(r: &Raw) -> bool {
    let has = |n: &str| r.kid(n).is_some();
    !has("t")
        && [
            "fldChar",
            "instrText",
            "delInstrText",
            "delText",
            "commentReference",
        ]
        .iter()
        .any(|n| has(n))
}

fn walk<'a>(n: &'a Raw, chain: &mut Vec<&'a Raw>, out: &mut Flat<'a>) {
    for c in &n.kids {
        match c.name.as_str() {
            "pPr" | "proofErr" | "sdtPr" | "sdtEndPr" | "smartTagPr" | "customXmlPr" => {}
            "r" => {
                let at = out.runs.len();
                if structural(c) {
                    out.structural.insert(at);
                    out.markers.push(Marker {
                        at,
                        node: c,
                        chain: chain.clone(),
                    });
                }
                out.runs.push((c, chain.clone()));
            }
            // 中の `sdtContent` は入れ物の一部（`sdt` の開きタグと一緒に書く）
            "sdtContent" => walk(c, chain, out),
            _ if has_run(c) => {
                chain.push(c);
                walk(c, chain, out);
                chain.pop();
            }
            _ => out.markers.push(Marker {
                at: out.runs.len(),
                node: c,
                chain: chain.clone(),
            }),
        }
    }
}

fn has_run(n: &Raw) -> bool {
    n.kids.iter().any(|k| k.name == "r" || has_run(k))
}

/// ランが消えても、画面で見えていた物しか失わないか。
fn droppable(r: &Raw) -> bool {
    let picture = |n: &Raw| n.name == "drawing" && find(n, "blip");
    r.kids.iter().all(|k| {
        picture(k) || {
            let one = Raw {
                kids: vec![k.clone()],
                ..Default::default()
            };
            rewritable(&one)
        }
    })
}

fn find(n: &Raw, name: &str) -> bool {
    n.name == name || n.kids.iter().any(|k| find(k, name))
}

/// いまの段落の場所（`now` の添字とランの番号）。
type At = (usize, usize);

/// 本文（または1つのセル）の並び全体の引き当て表。
#[derive(Default)]
pub(super) struct Index<'a> {
    pub flat: HashMap<usize, Flat<'a>>,
    /// このランの前（`false`）・後（`true`）に書く `(元の段落, flat.markers の番号)`。
    pub around: HashMap<(At, bool), Vec<(usize, usize)>>,
    /// ランが1つも残らない段落のマーカー（段落の終わりに書く）。
    pub tail: HashMap<usize, Vec<(usize, usize)>>,
    /// 承諾・却下して、もうどの段落にも無い印。
    pub done: Decisions,
    /// 読み込んだ印のキー。
    pub loaded: BTreeSet<(u8, i32)>,
    pub fields: Vec<&'a Field>,
    /// 画面に出ない中身のあるランが消える（保存を断る）。
    pub loses: bool,
}

/// ランの元の段落の位置。
pub(super) fn source_of(p: &Paragraph, r: &Run) -> Option<(usize, usize)> {
    if let Some((_, j)) = moved_from(r) {
        return Some((j, r.source.index));
    }
    (!p.source.part.is_empty() && r.source.part == p.source.part)
        .then_some((p.source.index, r.source.index))
}

impl<'a> Index<'a> {
    pub fn new(orig: &'a [Block], raw: &'a [Raw], now: &'a [Block], decisions: &Decisions) -> Self {
        let mut x = Index::default();
        let mut present = BTreeSet::new();
        for b in orig {
            if let Block::Paragraph(o) = b {
                x.loaded.extend(o.revisions.iter().map(mark_key));
                x.fields.extend(o.fields.iter());
            }
        }
        x.done = decisions.clone();
        // 残っているラン: (元の段落, ラン) → 最初と最後の場所
        let mut seen: BTreeMap<(usize, usize), (At, At)> = BTreeMap::new();
        let mut holder: HashMap<usize, usize> = HashMap::new();
        for (n, b) in now.iter().enumerate() {
            let Block::Paragraph(p) = b else { continue };
            for m in &p.revisions {
                x.done.remove(&mark_key(m));
            }
            let own = (!p.source.part.is_empty()).then_some(p.source.index);
            if let Some(j) = own {
                present.insert(j);
                holder.entry(j).or_insert(n);
            }
            for (k, r) in p.runs.iter().enumerate() {
                let Some((j, i)) = source_of(p, r) else {
                    continue;
                };
                present.insert(j);
                if i == usize::MAX {
                    holder.entry(j).or_insert(n);
                } else {
                    seen.entry((j, i)).or_insert(((n, k), (n, k))).1 = (n, k);
                }
            }
        }
        for j in present {
            let (Some(Block::Paragraph(_)), Some(node)) = (orig.get(j), raw.get(j)) else {
                continue;
            };
            let mut f = Flat::default();
            walk(node, &mut Vec::new(), &mut f);
            x.loses |= f.runs.iter().enumerate().any(|(i, (r, _))| {
                !f.structural.contains(&i) && !seen.contains_key(&(j, i)) && !droppable(r)
            });
            x.flat.insert(j, f);
        }
        // 画面の文字を持たないランは `markers` が書くので、置き場所の目印にしない
        seen.retain(|(j, i), _| x.flat.get(j).is_none_or(|f| !f.structural.contains(i)));
        // 表示の文字が全部消えた複雑なフィールドは、区切りごと消す
        let dead = dead_fields(&x.flat, &seen);
        let mut around: HashMap<(At, bool), Vec<(usize, usize)>> = HashMap::new();
        let mut order: Vec<usize> = x.flat.keys().copied().collect();
        order.sort_unstable();
        for j in order {
            for (m, mk) in x.flat[&j].markers.iter().enumerate() {
                if dead.contains(&(j, mk.at)) && mk.node.name == "r" {
                    continue;
                }
                let next = seen
                    .range((j, mk.at)..(j, usize::MAX))
                    .next()
                    .map(|(_, v)| (v.0, false));
                let prev = seen
                    .range((j, 0)..(j, mk.at))
                    .next_back()
                    .map(|(_, v)| (v.1, true));
                // 削除の記録は前の文字に付ける（分けた段落の印の置き方と同じ）
                let deleted = mk.node.kid("delText").is_some();
                let place = if deleted {
                    prev.or(next)
                } else {
                    next.or(prev)
                };
                match place {
                    Some(at) => around.entry(at).or_default().push((j, m)),
                    // 同じ段落のランが残っていない: つないだ先では、後ろの段落から来た文字の前
                    None => {
                        let Some(&n) = holder.get(&j) else { continue };
                        let later = match &now[n] {
                            Block::Paragraph(p) => p.runs.iter().position(|r| {
                                r.source.index != usize::MAX
                                    && source_of(p, r).is_some_and(|s| s.0 > j)
                            }),
                            _ => None,
                        };
                        match later {
                            Some(k) => around.entry(((n, k), false)).or_default().push((j, m)),
                            None => x.tail.entry(n).or_default().push((j, m)),
                        }
                    }
                }
            }
        }
        x.around = around;
        x
    }
}

/// 元は表示の文字があったのに1文字も残らないフィールドの、区切りのランの `(元の段落, ラン)`。
fn dead_fields(
    flat: &HashMap<usize, Flat>,
    seen: &BTreeMap<(usize, usize), (At, At)>,
) -> BTreeSet<(usize, usize)> {
    struct Open {
        marks: Vec<(usize, usize)>,
        result: bool,
        had: bool,
        kept: bool,
    }
    let mut order: Vec<usize> = flat.keys().copied().collect();
    order.sort_unstable();
    let (mut stack, mut dead): (Vec<Open>, BTreeSet<_>) = Default::default();
    for j in order {
        let f = &flat[&j];
        for (i, (r, _)) in f.runs.iter().enumerate() {
            let ty = r.kid("fldChar").and_then(|c| c.attr("fldCharType"));
            if ty == Some("begin") {
                stack.push(Open {
                    marks: vec![],
                    result: false,
                    had: false,
                    kept: false,
                });
            }
            let Some(top) = stack.last_mut() else {
                continue;
            };
            if f.structural.contains(&i) {
                top.marks.push((j, i));
                top.result |= ty == Some("separate");
            } else if top.result {
                top.had = true;
                top.kept |= seen.contains_key(&(j, i));
            }
            if ty == Some("end")
                && let Some(done) = stack.pop()
                && done.had
                && !done.kept
            {
                dead.extend(done.marks);
            }
        }
    }
    dead
}

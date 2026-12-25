//! 表を書く（UI-2j）。元の表は、変えた行・セル・設定の所だけを差し替え、ほかは元のバイト列のまま残す。
//!
//! `TableRow::cells` の添字は表の格子の列。横の結合で隠れるセルは `w:tc` を書かない。

use super::body::{blocks_xml, open_tag_bytes, wrap};
use super::raw::{Raw, build_kids, esc, splice};
use crate::model::*;
use crate::revisions::Decisions;
use ppew_ooxml::SaveError;
use std::collections::HashMap;

const TBL_PR_ORDER: &[&str] = &[
    "tblStyle",
    "tblpPr",
    "tblOverlap",
    "bidiVisual",
    "tblStyleRowBandSize",
    "tblStyleColBandSize",
    "tblW",
    "jc",
    "tblCellSpacing",
    "tblInd",
    "tblBorders",
    "shd",
    "tblLayout",
    "tblCellMar",
    "tblLook",
    "tblCaption",
    "tblDescription",
    "tblPrChange",
];

const TR_PR_ORDER: &[&str] = &[
    "cnfStyle",
    "divId",
    "gridBefore",
    "gridAfter",
    "wBefore",
    "wAfter",
    "cantSplit",
    "trHeight",
    "tblHeader",
    "tblCellSpacing",
    "jc",
    "hidden",
    "ins",
    "del",
    "trPrChange",
];

const TC_PR_ORDER: &[&str] = &[
    "cnfStyle",
    "tcW",
    "gridSpan",
    "hMerge",
    "vMerge",
    "tcBorders",
    "shd",
    "noWrap",
    "tcMar",
    "textDirection",
    "tcFitText",
    "vAlign",
    "hideMark",
    "headers",
    "cellIns",
    "cellDel",
    "cellMerge",
    "tcPrChange",
];

/// 幅の指定が無い表の幅（twip）。本文の表は `fill_widths` が先に埋めるので、ヘッダー・入れ子の表だけ。
const FALLBACK_WIDTH: usize = 9000;

#[derive(Clone, Copy, PartialEq)]
enum VMerge {
    None,
    Restart,
    Continue,
}

/// 1つのセルの見た目。
#[derive(PartialEq)]
struct CellLook<'a> {
    span: usize,
    vmerge: VMerge,
    fill: Option<&'a str>,
}

/// 表の見た目を表引きにしたもの。
struct Look<'a> {
    t: &'a Table,
    cols: usize,
    merges: HashMap<(usize, usize), CellMerge>,
    fills: HashMap<(usize, usize), &'a str>,
}

impl<'a> Look<'a> {
    fn new(t: &'a Table) -> Self {
        let fills = t.layout.fills.iter();
        Look {
            t,
            cols: t.cols(),
            merges: t.merge_map(),
            fills: fills.map(|f| ((f.0, f.1), f.2.as_str())).collect(),
        }
    }

    /// `w:tc` を書くセルだけ `Some`。
    fn cell(&self, row: usize, col: usize) -> Option<CellLook<'a>> {
        if col < self.t.rows.get(row)?.grid_before {
            return None;
        }
        let m = self.merges.get(&(row, col));
        if m.is_some_and(|m| m.col != col) {
            return None;
        }
        let head = m.map_or((row, col), |m| (m.row, m.col));
        Some(CellLook {
            span: m.map_or(1, |m| m.col_span),
            vmerge: match m {
                Some(m) if m.row_span > 1 && m.row == row => VMerge::Restart,
                Some(m) if m.row_span > 1 => VMerge::Continue,
                _ => VMerge::None,
            },
            fill: self.fills.get(&head).copied(),
        })
    }

    fn width(&self, cols: std::ops::Range<usize>) -> u64 {
        let one = |c: usize| self.t.layout.col_widths.get(c).copied().flatten();
        let rest = (FALLBACK_WIDTH / self.cols.max(1)) as u32;
        cols.map(|c| u64::from(one(c).unwrap_or(rest))).sum()
    }

    fn grid_after(&self, row: usize) -> usize {
        let len = self.t.rows.get(row).map_or(0, |r| r.cells.len());
        self.cols - len.min(self.cols)
    }
}

/// 元の表。
struct Was<'a> {
    look: Look<'a>,
    trs: Vec<&'a Raw>,
    /// 行ごとの、格子の列 → `w:tc`。
    tcs: Vec<HashMap<usize, &'a Raw>>,
}

struct Writer<'a> {
    xml: &'a [u8],
    pfx: &'a str,
    part: &'a str,
    now: Look<'a>,
    was: Option<Was<'a>>,
    /// 列の幅か数を変えた（新しい表も）。
    widths: bool,
    border: bool,
    decisions: &'a Decisions,
}

type Reps = Vec<(std::ops::Range<usize>, Vec<u8>)>;

/// `parent` の子 `name` を `new` に差し替える（無ければ `at` に足す）。
fn set_kid(parent: &Raw, name: &str, at: usize, new: Vec<u8>, reps: &mut Reps) {
    reps.push((parent.kid(name).map_or(at..at, |k| k.start..k.end), new));
}

pub(super) fn table_xml(
    xml: &[u8],
    pfx: &str,
    part: &str,
    t: &Table,
    orig: Option<(&Table, &Raw)>,
    decisions: &Decisions,
) -> Result<Vec<u8>, SaveError> {
    let was = match orig.filter(|(_, raw)| !raw.is_empty_el()) {
        None => None,
        Some((o, raw)) => {
            let trs: Vec<&Raw> = raw.kids.iter().filter(|k| k.name == "tr").collect();
            if trs.len() != o.rows.len() {
                return Err(SaveError::Broken);
            }
            let mut tcs = vec![];
            for (r, tr) in o.rows.iter().zip(&trs) {
                let cols: Vec<usize> = (0..r.cells.len())
                    .filter(|&c| !r.from(c).is_empty())
                    .collect();
                let cells: Vec<&Raw> = tr.kids.iter().filter(|k| k.name == "tc").collect();
                if cols.len() != cells.len() {
                    return Err(SaveError::Broken);
                }
                tcs.push(cols.into_iter().zip(cells).collect());
            }
            let look = Look::new(o);
            Some(Was { look, trs, tcs })
        }
    };
    let now = Look::new(t);
    let widths = was.as_ref().is_none_or(|w| {
        w.look.cols != now.cols || w.look.t.layout.col_widths != t.layout.col_widths
    });
    let border = was
        .as_ref()
        .is_none_or(|w| w.look.t.layout.border != t.layout.border);
    let w = Writer {
        xml,
        pfx,
        part,
        now,
        was,
        widths,
        border,
        decisions,
    };
    match (&w.was, orig) {
        (Some(was), Some((_, raw))) => w.patched(was, raw),
        _ => w.fresh(),
    }
}

impl Writer<'_> {
    fn grid(&self) -> Vec<u8> {
        let pfx = self.pfx;
        let cols = (0..self.now.cols.max(1))
            .map(|c| format!("<{pfx}gridCol {pfx}w=\"{}\"/>", self.now.width(c..c + 1)));
        format!("<{pfx}tblGrid>{}</{pfx}tblGrid>", cols.collect::<String>()).into_bytes()
    }

    fn borders(&self) -> String {
        let pfx = self.pfx;
        let (width, color) = match &self.now.t.layout.border {
            Some(b) => (b.width, esc(&b.color)),
            // 指定の無い表は、画面と同じ 0.5pt の線
            None => (4, "auto".into()),
        };
        let val = if width > 0 { "single" } else { "none" };
        let sides = ["top", "left", "bottom", "right", "insideH", "insideV"].map(|side| {
            format!("<{pfx}{side} {pfx}val=\"{val}\" {pfx}sz=\"{width}\" {pfx}space=\"0\" {pfx}color=\"{color}\"/>")
        });
        format!("<{pfx}tblBorders>{}</{pfx}tblBorders>", sides.concat())
    }

    /// 新しい表。
    fn fresh(&self) -> Result<Vec<u8>, SaveError> {
        let pfx = self.pfx;
        let total = self.now.width(0..self.now.cols);
        let mut v = format!(
            "<{pfx}tbl><{pfx}tblPr><{pfx}tblW {pfx}w=\"{total}\" {pfx}type=\"dxa\"/>{}<{pfx}tblLayout {pfx}type=\"fixed\"/><{pfx}tblCellMar><{pfx}left {pfx}w=\"108\" {pfx}type=\"dxa\"/><{pfx}right {pfx}w=\"108\" {pfx}type=\"dxa\"/></{pfx}tblCellMar></{pfx}tblPr>",
            self.borders()
        )
        .into_bytes();
        v.extend(self.grid());
        for r in 0..self.now.t.rows.len() {
            v.extend(self.row(r, None)?);
        }
        v.extend(format!("</{pfx}tbl>").into_bytes());
        Ok(v)
    }

    fn patched(&self, was: &Was, raw: &Raw) -> Result<Vec<u8>, SaveError> {
        let (xml, pfx, t) = (self.xml, self.pfx, self.now.t);
        let mut reps: Reps = vec![];
        let pr = raw.kid("tblPr");
        let fixed = |k: &Raw| matches!(k.attr("type"), Some("dxa" | "pct"));
        let wide = self.widths && pr.and_then(|p| p.kid("tblW")).is_some_and(fixed);
        if self.border || wide {
            let total = self.now.width(0..self.now.cols);
            let border = t.layout.border.as_ref().map(|_| self.borders());
            let groups: &[(&[&str], bool, String)] = &[
                (
                    &["tblW"],
                    wide,
                    format!("<{pfx}tblW {pfx}w=\"{total}\" {pfx}type=\"dxa\"/>"),
                ),
                (&["tblBorders"], self.border, border.unwrap_or_default()),
            ];
            let mut v = format!("<{pfx}tblPr>").into_bytes();
            v.extend(build_kids(xml, pr, TBL_PR_ORDER, groups));
            v.extend(format!("</{pfx}tblPr>").into_bytes());
            set_kid(raw, "tblPr", raw.open_end, v, &mut reps);
        }
        if self.widths {
            let at = pr.map_or(raw.open_end, |p| p.end);
            set_kid(raw, "tblGrid", at, self.grid(), &mut reps);
        }
        let mut gone = vec![true; was.trs.len()];
        let mut at = was.trs.first().map_or(raw.close_start, |tr| tr.start);
        for (r, row) in t.rows.iter().enumerate() {
            let rows = &was.look.t.rows;
            // 行は元の順のまま並ぶ
            let from = (!row.source.part.is_empty())
                .then(|| rows.binary_search_by_key(&row.source.index, |o| o.source.index))
                .and_then(Result::ok)
                .filter(|&k| std::mem::take(&mut gone[k]));
            let new = self.row(r, from)?;
            let range = from.map_or(at..at, |k| was.trs[k].start..was.trs[k].end);
            at = range.end;
            reps.push((range, new));
        }
        for (tr, _) in was.trs.iter().zip(&gone).filter(|(_, g)| **g) {
            reps.push((tr.start..tr.end, vec![]));
        }
        reps.sort_by_key(|(r, _)| (r.start, r.end));
        // 順でない並び（同じ行を2度使うなど）は書けない
        if reps.windows(2).any(|w| w[1].0.start < w[0].0.end) {
            return Err(SaveError::Broken);
        }
        let shift =
            |(r, v): (std::ops::Range<usize>, _)| (r.start - raw.start..r.end - raw.start, v);
        let reps = reps.into_iter().map(shift).collect();
        Ok(splice(&xml[raw.start..raw.end], reps))
    }

    /// `r` 行目。`from` は元の行の番号。
    fn row(&self, r: usize, from: Option<usize>) -> Result<Vec<u8>, SaveError> {
        let (xml, pfx, row) = (self.xml, self.pfx, &self.now.t.rows[r]);
        let was = self.was.as_ref().zip(from);
        let raw = was.map(|(w, k)| w.trs[k]);
        let old = was.map(|(w, k)| (&w.look.t.rows[k], w.look.grid_after(k)));
        let mut reps: Reps = vec![];

        // セルがすべてコンテンツコントロール（`w:sdt`）の中の行は、モデルでは空に見える。設定も中身も触らない
        let has_tc = |raw: &Raw| raw.kids.iter().any(|k| k.name == "tc");
        let unseen = raw.is_some_and(|raw| !has_tc(raw));
        let (before, after) = match old {
            Some((o, after)) if unseen => (o.grid_before, after),
            _ => (row.grid_before, self.now.grid_after(r)),
        };
        let count = |name: &str, n: usize| match n {
            0 => String::new(),
            n => format!("<{pfx}{name} {pfx}val=\"{n}\"/>"),
        };
        let space = |name: &str, n: usize, w: u64| match n {
            0 => String::new(),
            _ => format!("<{pfx}{name} {pfx}w=\"{w}\" {pfx}type=\"dxa\"/>"),
        };
        let flag = |name: &str, on: bool| match on {
            true => format!("<{pfx}{name}/>"),
            false => String::new(),
        };
        let new_before = before != old.map_or(0, |o| o.0.grid_before);
        let old_pr = raw.and_then(|raw| raw.kid("trPr"));
        let has_after = old_pr.is_some_and(|p| p.kid("gridAfter").is_some());
        let new_after = after != old.map_or(0, |o| o.1);
        let cols = self.now.cols;
        let groups: &[(&[&str], bool, String)] = &[
            (&["gridBefore"], new_before, count("gridBefore", before)),
            (&["gridAfter"], new_after, count("gridAfter", after)),
            (
                &["wBefore"],
                new_before || (self.widths && before > 0),
                space("wBefore", before, self.now.width(0..before)),
            ),
            (
                &["wAfter"],
                // `gridAfter` を書いていない短い行には足さない
                new_after || (self.widths && has_after),
                space("wAfter", after, self.now.width(cols - after..cols)),
            ),
            (
                &["cantSplit"],
                row.cant_split != old.is_some_and(|o| o.0.cant_split),
                flag("cantSplit", row.cant_split),
            ),
            (
                &["tblHeader"],
                row.is_header != old.is_some_and(|o| o.0.is_header),
                flag("tblHeader", row.is_header),
            ),
        ];
        let mut pr = vec![];
        if groups.iter().any(|g| g.1) {
            pr = wrap(pfx, "trPr", build_kids(xml, old_pr, TR_PR_ORDER, groups));
            if let Some(raw) = raw {
                let at = raw.kid("tblPrEx").map_or(raw.open_end, |k| k.end);
                set_kid(raw, "trPr", at, std::mem::take(&mut pr), &mut reps);
            }
        }

        let mut tcs = was.map(|(w, k)| w.tcs[k].clone()).unwrap_or_default();
        let first = tcs.values().map(|tc| tc.start).min();
        let mut at = first.or(raw.map(|raw| raw.close_start)).unwrap_or(0);
        let mut cells = vec![];
        for c in 0..row.cells.len() {
            let Some(look) = self.now.cell(r, c) else {
                continue;
            };
            let own = row.from(c).first().filter(|o| Some(o.0) == from);
            let here = own.and_then(|o| tcs.remove(&o.1));
            let new = self.cell(r, c, &look)?;
            let range = here.map_or(at..at, |tc| tc.start..tc.end);
            at = range.end;
            cells.push((range, new));
        }
        // `w:tc` の無い行は Word が開けない
        if cells.is_empty() && !unseen {
            cells.push((at..at, format!("<{pfx}tc><{pfx}p/></{pfx}tc>").into_bytes()));
        }
        let Some(raw) = raw else {
            let mut v = format!("<{pfx}tr>").into_bytes();
            v.extend(pr);
            cells.into_iter().for_each(|(_, c)| v.extend(c));
            v.extend(format!("</{pfx}tr>").into_bytes());
            return Ok(v);
        };
        if raw.is_empty_el() {
            return Err(SaveError::Broken);
        }
        reps.extend(cells);
        reps.extend(tcs.values().map(|tc| (tc.start..tc.end, vec![])));
        reps.sort_by_key(|(r, _)| (r.start, r.end));
        if reps.windows(2).any(|w| w[1].0.start < w[0].0.end) {
            return Err(SaveError::Broken);
        }
        let shift =
            |(r, v): (std::ops::Range<usize>, _)| (r.start - raw.start..r.end - raw.start, v);
        let reps = reps.into_iter().map(shift).collect();
        Ok(splice(&xml[raw.start..raw.end], reps))
    }

    fn cell(&self, r: usize, c: usize, look: &CellLook) -> Result<Vec<u8>, SaveError> {
        let (xml, pfx, row) = (self.xml, self.pfx, &self.now.t.rows[r]);
        let (blocks, from) = (&row.cells[c], row.from(c));
        // 中身の元のセル（結合で中身を移したセルは複数）
        let mut parts: Vec<(&Raw, &Vec<Block>)> = vec![];
        if let Some(was) = &self.was {
            for (ri, ci) in from {
                let tc = was.tcs.get(*ri).and_then(|t| t.get(ci));
                let old = was.look.t.rows.get(*ri).and_then(|r| r.cells.get(*ci));
                parts.push(tc.copied().zip(old).ok_or(SaveError::Broken)?);
            }
        }
        let tc = parts.first().map(|p| p.0);
        let old_look = self
            .was
            .as_ref()
            .zip(from.first())
            .and_then(|(w, o)| w.look.cell(o.0, o.1));

        let pr = tc.and_then(|tc| tc.kid("tcPr"));
        let new_span = look.span != old_look.as_ref().map_or(1, |o| o.span);
        let width = self.now.width(c..(c + look.span).min(self.now.cols));
        let borders = pr.and_then(|p| p.kid("tcBorders"));
        // 表の罫線を変えたら、セルごとの辺の指定は外す（斜線は残す）
        let diagonals = borders.filter(|_| self.border).map_or(vec![], |b| {
            let keep = b
                .kids
                .iter()
                .filter(|k| matches!(&*k.name, "tl2br" | "tr2bl"));
            wrap(
                pfx,
                "tcBorders",
                keep.flat_map(|k| &xml[k.start..k.end]).copied().collect(),
            )
        });
        let groups: &[(&[&str], bool, String)] = &[
            (
                &["tcW"],
                self.widths || new_span || tc.is_none(),
                format!("<{pfx}tcW {pfx}w=\"{width}\" {pfx}type=\"dxa\"/>"),
            ),
            (
                &["gridSpan", "hMerge"],
                new_span,
                match look.span {
                    1 => String::new(),
                    n => format!("<{pfx}gridSpan {pfx}val=\"{n}\"/>"),
                },
            ),
            (
                &["vMerge"],
                look.vmerge != old_look.as_ref().map_or(VMerge::None, |o| o.vmerge),
                match look.vmerge {
                    VMerge::None => String::new(),
                    VMerge::Restart => format!("<{pfx}vMerge {pfx}val=\"restart\"/>"),
                    VMerge::Continue => format!("<{pfx}vMerge/>"),
                },
            ),
            (
                &["tcBorders"],
                self.border && borders.is_some(),
                String::from_utf8_lossy(&diagonals).into_owned(),
            ),
            (
                &["shd"],
                look.fill != old_look.as_ref().and_then(|o| o.fill),
                look.fill.map_or(String::new(), |f| {
                    let f = esc(f);
                    format!("<{pfx}shd {pfx}val=\"clear\" {pfx}color=\"auto\" {pfx}fill=\"{f}\"/>")
                }),
            ),
        ];
        let new_pr = groups
            .iter()
            .any(|g| g.1)
            .then(|| wrap(pfx, "tcPr", build_kids(xml, pr, TC_PR_ORDER, groups)));

        if let [(tc, old)] = parts[..]
            && old == blocks
        {
            let at = tc.start;
            let range = pr.map_or(tc.open_end..tc.open_end, |p| p.start..p.end);
            let reps = new_pr.map(|pr| (range.start - at..range.end - at, pr));
            if tc.is_empty_el() && reps.is_some() {
                return Err(SaveError::Broken);
            }
            return Ok(splice(&xml[tc.start..tc.end], reps.into_iter().collect()));
        }

        let mut v = tc.map_or_else(
            || format!("<{pfx}tc>").into_bytes(),
            |tc| open_tag_bytes(xml, tc),
        );
        v.extend(new_pr.unwrap_or_else(|| pr.map_or(vec![], |p| xml[p.start..p.end].to_vec())));
        let kids: Vec<Raw> = parts.iter().flat_map(|p| &p.0.kids).cloned().collect();
        let mut old: Vec<Block> = vec![];
        for (_, cell) in &parts {
            let mut cell = (*cell).clone();
            crate::table_edit::shift_sources(&mut cell, old.len());
            old.extend(cell);
        }
        // `tcPr` は上で書いた。shortcut: 元の表の無いセル（貼り付けた表）の理解しない要素は、
        // 元の XML を引けないので落とす。貼り付けが XML を持ち運ぶようになったら残す
        let now: Vec<Block> = blocks
            .iter()
            .filter(|b| match b {
                Block::Other(s) if s.part == self.part => {
                    kids.get(s.index).is_some_and(|k| k.name != "tcPr")
                }
                Block::Other(_) => false,
                _ => true,
            })
            .cloned()
            .collect();
        v.extend(blocks_xml(
            xml,
            pfx,
            self.part,
            &kids,
            &old,
            &now,
            self.decisions,
            &[],
        )?);
        // セルは段落で終わらないと Word が開けない
        let last = now.iter().rfind(|b| !matches!(b, Block::Other(_)));
        if !matches!(last, Some(Block::Paragraph(_))) {
            v.extend(format!("<{pfx}p/>").into_bytes());
        }
        v.extend(
            format!(
                "</{}>",
                tc.map_or(format!("{pfx}tc"), |tc| tc.qname.clone())
            )
            .into_bytes(),
        );
        Ok(v)
    }
}

/// 新しい表と、幅か列の数を変えた表の、幅の指定の無い列を画面と同じ幅（段の幅の等分）で埋める。
pub(super) fn fill_widths(
    blocks: &mut std::borrow::Cow<[Block]>,
    orig: &[Block],
    main: &str,
    column: f32,
) {
    for i in 0..blocks.len() {
        let Block::Table(t) = &blocks[i] else {
            continue;
        };
        let old = orig.get(t.source.index).filter(|_| t.source.part == main);
        let cols = t.cols();
        if let Some(Block::Table(o)) = old
            && o.cols() == cols
            && o.layout.col_widths == t.layout.col_widths
        {
            continue;
        }
        let each = (column * 20.0 / cols.max(1) as f32).round().max(1.0) as u32;
        let Block::Table(t) = &mut blocks.to_mut()[i] else {
            continue;
        };
        let widths = &mut t.layout.col_widths;
        widths.resize(cols, None);
        widths.iter_mut().for_each(|w| {
            w.get_or_insert(each);
        });
    }
}

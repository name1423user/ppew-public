//! 行・列の挿入削除の保存（SH-M5-1c、D-045）。IronCalc の書き出しは使わず（D-038）、元の XML を
//! 当てた操作の順に同じく動かす。
//!
//! - 全シートの `<f>`: 開き直した元のブックの式と今の式が違うものだけ今の式にする（他のシートからの
//!   参照も）。共有の式（`t="shared"`）は、操作したシートの組と式の変わった組をほどいて1つずつ書く。
//! - 操作したシート: sheetData の行・セルの番号（消えたものは外す）・cols・dimension・mergeCells（モデル
//!   から）・ハイパーリンク・条件付き書式・入力規則・オートフィルター・ignoredErrors・protectedRanges
//!   の範囲、条件付き書式・入力規則の式、配列数式の範囲。そのシートのコメント（legacy の VML の位置）・
//!   スレッドのコメント・テーブル・drawing の位置。
//! - workbook.xml の definedName（印刷範囲など）、グラフの `c:f`。calcChain は外す（Excel が作り直す）。
//!
//! 理解できない要素が動くはずのものは、黙って古い位置に残さず `Unsupported` で断る。

use crate::Workbook;
use crate::chart_save::{El, children, drop_rel, elements, load, rels_name};
use crate::edit::{DisplaceError, Displacer, Structure, map_span};
use crate::save::{SaveError, col_index, col_name, esc};
use crate::sheet_save::{SheetMap, map_sheet_rules, mentions, open_tag, set_attr};
use ppew_core::package::Package;
use ppew_ooxml::PartChanges;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

/// 範囲（上の行, 左の列, 下の行, 右の列。1 始まり）。
type Rect = (i32, i32, i32, i32);
type Pos = (u32, i32, i32);
type Edits = Vec<(Range<usize>, String)>;

const WORKBOOK: &str = "/xl/workbook.xml";
const WORKBOOK_RELS: &str = "/xl/_rels/workbook.xml.rels";

/// worksheet の直下で、行・列の挿入削除に合わせて動かせる（か動かなくてよい）要素。
const SHEET_KIDS: &[&str] = &[
    "sheetPr",
    "dimension",
    "sheetViews",
    "sheetFormatPr",
    "cols",
    "sheetData",
    "sheetCalcPr",
    "sheetProtection",
    "protectedRanges",
    "autoFilter",
    "mergeCells",
    "phoneticPr",
    "conditionalFormatting",
    "dataValidations",
    "hyperlinks",
    "printOptions",
    "pageMargins",
    "pageSetup",
    "headerFooter",
    "ignoredErrors",
    "drawing",
    "legacyDrawing",
    "legacyDrawingHF",
    "picture",
    "tableParts",
    "extLst",
];

/// 動かす式が数式の上限（長さ・入れ子・演算子の数）を超えるとき。解析せずに断る（SH-M5-5s26 H-5）。
const TOO_COMPLEX: &str = "条件付き書式・入力規則・グラフの式が長すぎるか複雑すぎるため、行・列の挿入・削除を保存できません";

fn no(why: &'static str) -> SaveError {
    SaveError::Unsupported(why)
}

fn broken() -> SaveError {
    SaveError::Broken("シートの XML を読めない")
}

/// `A1`・`$B$2` → (行, 列)。
pub(crate) fn parse_cell(s: &str) -> Option<(i32, i32)> {
    let s = s.replace('$', "");
    let n = s.bytes().take_while(u8::is_ascii_alphabetic).count();
    if n == 0 || n > 3 || !s[n..].bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let row: i32 = s[n..].parse().ok()?;
    let col = col_index(&s[..n]);
    (row >= 1 && col >= 1).then_some((row, col))
}

fn parse_range(s: &str) -> Option<Rect> {
    let (a, b) = s.split_once(':').unwrap_or((s, s));
    let ((r0, c0), (r1, c1)) = (parse_cell(a)?, parse_cell(b)?);
    Some((r0.min(r1), c0.min(c1), r0.max(r1), c0.max(c1)))
}

pub(crate) fn fmt_range((r0, c0, r1, c1): Rect) -> String {
    let a = format!("{}{r0}", col_name(c0));
    if (r0, c0) == (r1, c1) {
        a
    } else {
        format!("{a}:{}{r1}", col_name(c1))
    }
}

/// 範囲を動かす（削除は Excel と同じく縮める。全部消えたら `None`）。
fn shift_rect((r0, c0, r1, c1): Rect, st: &Structure) -> Option<Rect> {
    if st.cols {
        map_span(st, c0, c1).map(|(a, b)| (r0, a, r1, b))
    } else {
        map_span(st, r0, r1).map(|(a, b)| (a, c0, b, c1))
    }
}

/// 空白区切りの範囲の並び（sqref）を動かす。全部消えたら `None`。読めない片はそのまま残す。
pub(crate) fn shift_sqref(sqref: &str, st: &Structure) -> Option<String> {
    let parts: Vec<String> = sqref
        .split_whitespace()
        .filter_map(|p| match parse_range(p) {
            Some(r) => shift_rect(r, st).map(fmt_range),
            None => Some(p.to_string()),
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// 位置を当てた操作の順に動かす（消えたら `None`）。
fn compose(ops: &[Structure], pos: Pos) -> Option<Pos> {
    ops.iter().try_fold(pos, |p, st| st.map_pos(p))
}

/// 開始タグから属性 `name` を外す。
pub(crate) fn remove_attr(tag: &str, name: &str) -> String {
    for q in ['"', '\''] {
        let key = format!("{name}={q}");
        let mut from = 0;
        while let Some(i) = tag[from..].find(&key).map(|i| from + i) {
            let lead = tag[..i].len() - tag[..i].trim_end().len();
            if lead > 0 {
                let a = i + key.len();
                if let Some(e) = tag[a..].find(q) {
                    return format!("{}{}", &tag[..i - lead], &tag[a + e + 1..]);
                }
            }
            from = i + key.len();
        }
    }
    tag.to_string()
}

/// 書き換え（範囲 → 中身）を前から当てる。先に当てた範囲の中の書き換えは捨てる（消した要素の中など）。
pub(crate) fn apply(xml: &str, mut edits: Edits) -> String {
    edits.sort_by_key(|e| (e.0.start, std::cmp::Reverse(e.0.end)));
    let mut out = String::with_capacity(xml.len());
    let mut at = 0;
    for (r, s) in edits {
        if r.start < at || r.end > xml.len() {
            continue;
        }
        out.push_str(xml.get(at..r.start).unwrap_or(""));
        out.push_str(&s);
        at = r.end;
    }
    out.push_str(xml.get(at..).unwrap_or(""));
    out
}

fn text(xml: &str, r: Range<usize>) -> String {
    let raw = xml.get(r).unwrap_or("");
    quick_xml::escape::unescape(raw).map_or(raw.to_string(), |t| t.into_owned())
}

fn set(edits: &mut Edits, xml: &str, el: &El, name: &str, value: &str) {
    let r = open_tag(el);
    let tag = xml.get(r.clone()).unwrap_or("");
    edits.push((r, set_attr(tag, name, value)));
}

/// 当てたままの行・列の挿入削除を、開いた時のシートの番号に直したもの。足したシートの分は除く（元の XML が
/// 無く、中身はモデルから書く）。シートの操作は参照の名前だけを、挿入削除は番地だけを変えるので、元の XML には
/// 挿入削除を全部当ててから名前を直せば、どの順で操作しても同じになる。
pub(crate) fn original_ops(wb: &Workbook, map: &SheetMap) -> Vec<Structure> {
    let old = |s: u32| map.orig.get(s as usize).copied().flatten();
    let ops = wb.structures().iter();
    ops.filter_map(|st| {
        old(st.sheet).map(|k| Structure {
            sheet: k as u32,
            ..*st
        })
    })
    .collect()
}

/// 行・列の挿入削除と一緒には保存できない組み合わせを断る。
pub(crate) fn guard(wb: &Workbook, map: &SheetMap) -> Result<(), SaveError> {
    if !wb.structure_changed() {
        return Ok(());
    }
    // シートの並びと名前の変更（`refs`）は数えない
    let empty = Vec::new();
    let edited = map.orig.iter().enumerate().any(|(s, o)| {
        let now = wb.charts.get(s).unwrap_or(&empty);
        // 写した複製は、写した時の控えと比べる
        let was = match map.copies.iter().find(|c| c.sheet == s) {
            Some(c) => wb.sheet_charts_open(c.sheet_id),
            None => o
                .and_then(|k| wb.charts_open().get(k))
                .map_or(&[][..], Vec::as_slice),
        };
        // 写真は chart_save が挿入削除の後に当てるので数えない
        let charts = |c: &&crate::chart::StoredChart| !c.chart.content.is_picture();
        now.iter().filter(charts).count() != was.iter().filter(charts).count()
            || now
                .iter()
                .filter(charts)
                .zip(was.iter().filter(charts))
                .any(|(a, b)| {
                    a.origin != b.origin || a.chart.anchor != b.chart.anchor || a.spec != b.spec
                })
    });
    if edited {
        return Err(no(
            "グラフの変更と行・列の挿入・削除を一緒にはまだ保存できません。どちらかを元に戻すと保存できます",
        ));
    }
    Ok(())
}

/// シートの XML を、行・列の挿入削除に合わせて書き換える（式・位置・範囲）。変えたら true。
/// `orig` は元のバイト列を開き直したブック（式を比べる）。`d` は保存1回で使い回す、`orig` の名前で読む式の器。
/// `ops` は `original_ops`、`old` は開いた時・`sheet` は今のシートの番号。
#[allow(clippy::too_many_arguments)]
pub(crate) fn patch_sheet(
    xml: &mut String,
    wb: &Workbook,
    orig: &Workbook,
    d: &mut Displacer,
    ops: &[Structure],
    (old, sheet): (u32, u32),
    stale: &[String],
) -> Result<bool, SaveError> {
    let mut out = rewrite_formulas(xml, wb, orig, (old, sheet), ops, stale)?;
    for st in ops {
        if st.sheet == old {
            out = shift_sheet(&out, d, old, st)?;
            continue;
        }
        let name = orig.sheet_names().get(st.sheet as usize).cloned();
        let name: Vec<String> = name.into_iter().collect();
        map_sheet_rules(&mut out, |f| {
            if !mentions(f, &name) {
                return Ok(None);
            }
            d.displace(f, (old, 1, 1), *st).map_err(|e| match e {
                DisplaceError::TooComplex => no(TOO_COMPLEX),
                DisplaceError::Unreadable => no(
                    "条件付き書式・入力規則などの読めない式が動いたシートを指しているので、まだ保存できません",
                ),
            })
        })?;
    }
    if ops.iter().any(|st| st.sheet == old) {
        out = fix_merges(&out, wb, sheet)?;
    }
    let changed = out != *xml;
    *xml = out;
    Ok(changed)
}

/// `<f>` のうち、元の式と今の式が違うものを今の式にする。共有の式は組ごとほどく。
fn rewrite_formulas(
    xml: &str,
    wb: &Workbook,
    orig: &Workbook,
    (old_sheet, sheet): (u32, u32),
    ops: &[Structure],
    stale: &[String],
) -> Result<String, SaveError> {
    let structured = ops.iter().any(|st| st.sheet == old_sheet);
    let els = elements(xml.as_bytes()).ok_or_else(broken)?;
    // 関数名の大文字小文字を戻した形で比べて書く（fn_case.rs）
    let formula = |w: &Workbook, (s, r, c): Pos| w.formula_text(s, r, c, true);
    let plain = |el: &El, f: &str, src: &str| {
        let q = &el.qname;
        let f = keep_prefixes(src, f.trim_start_matches('='));
        format!("<{q}>{}</{q}>", esc(&f))
    };
    let mut edits = Edits::new();
    // 共有の式の組（si → ほどくか, 従うセルと位置, 元の式の文字）
    type Group = (bool, Vec<(usize, Pos)>, String);
    let mut groups: BTreeMap<String, Group> = BTreeMap::new();
    let mut cell: Option<(i32, i32)> = None;
    for (i, el) in els.iter().enumerate() {
        if el.depth == 4 && el.name() == "c" {
            cell = el.attr("r").and_then(parse_cell);
            continue;
        }
        if !(el.depth == 5 && el.name() == "f" && el.up(&els).is_some_and(|c| c.name() == "c")) {
            continue;
        }
        let (row, col) = cell.ok_or(no("番地の無いセルの式を動かせません"))?;
        let pos = (old_sheet, row, col);
        let now = compose(ops, pos).map(|(_, r, c)| (sheet, r, c));
        let t = el.attr("t").unwrap_or("normal");
        if t == "shared" {
            let si = el.attr("si").unwrap_or("").to_string();
            let g = groups.entry(si).or_default();
            if el.attr("ref").is_some() {
                g.2 = text(xml, el.inner.clone());
            }
            match now {
                // 元の式を置いたセルが消えた・書き換わるなら、従うセルが元を失う
                // mutants: equivalent — 消える（None）のは操作したシートだけで、そのとき残る従うセルは structured で必ず g.0 を真にする（残らなければほどく物が無い）
                None => g.0 |= el.attr("ref").is_some(),
                Some(n) if wb.dirty.contains(&n) => g.0 = true,
                Some(n) => {
                    g.0 |= structured || formula(orig, pos) != formula(wb, n);
                    g.1.push((i, n));
                }
            }
            continue;
        }
        let Some(n) = now.filter(|n| !wb.dirty.contains(n)) else {
            continue;
        };
        if t == "dataTable" && structured {
            return Err(no(
                "データテーブルのあるシートの行・列の挿入・削除はまだ保存できません",
            ));
        }
        let (old, new) = (formula(orig, pos), formula(wb, n));
        if old == new && (new.is_some() || !mentions(&text(xml, el.inner.clone()), stale)) {
            continue;
        }
        let Some(f) = new else {
            return Err(no("行・列の挿入・削除で動いた式を書き直せません"));
        };
        if t != "normal" {
            return Err(no(
                "配列数式の参照が行・列の挿入・削除で変わるので、まだ保存できません",
            ));
        }
        if matches!(wb.frozen.get(&n), Some((_, crate::FrozenKind::External))) {
            return Err(no(
                "外部参照の式が行・列の挿入・削除で変わるので、まだ保存できません",
            ));
        }
        edits.push((el.span.clone(), plain(el, &f, &text(xml, el.inner.clone()))));
    }
    for (expand, members, src) in groups.into_values() {
        if !expand {
            continue;
        }
        for (i, n) in members {
            let f = formula(wb, n).ok_or(no("共有の式をほどけません"))?;
            let el = &els[i];
            edits.push((el.span.clone(), plain(el, &f, &src)));
        }
    }
    Ok(apply(xml, edits))
}

/// 元の式 `src` にあった `_xlfn.`・`_xlws.` の付いた関数名を、IronCalc の式 `f` でも付けて書く
/// （付けないと Excel は新しい関数を #NAME? にする）。
fn keep_prefixes(src: &str, f: &str) -> String {
    let mut out = f.to_string();
    // `_xlfn._xlws.SORT` のような連なりは内側（_xlws.）から付け直す
    for pre in ["_xlws.", "_xlfn."] {
        let mut names: Vec<String> = src
            .match_indices(pre)
            .map(|(i, _)| {
                src[i + pre.len()..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_')
                    .collect::<String>()
                    .to_ascii_uppercase()
            })
            .filter(|n| !n.is_empty())
            .collect();
        names.sort();
        names.dedup();
        for name in names {
            let key = format!("{name}(");
            let mut res = String::with_capacity(out.len());
            let mut rest = out.as_str();
            while let Some(i) = rest.to_ascii_uppercase().find(&key) {
                let before = rest[..i].chars().next_back();
                res.push_str(&rest[..i]);
                if !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_') {
                    res.push_str(pre);
                }
                res.push_str(&rest[i..i + key.len()]);
                rest = &rest[i + key.len()..];
            }
            res.push_str(rest);
            out = res;
        }
    }
    out
}

/// 操作した1つのシートの XML を、操作 `st` の分だけ動かす。
fn shift_sheet(
    xml: &str,
    d: &mut Displacer,
    sheet: u32,
    st: &Structure,
) -> Result<String, SaveError> {
    let els = elements(xml.as_bytes()).ok_or_else(broken)?;
    let root = els.first().ok_or_else(broken)?;
    for k in children(&els, root) {
        match k.name() {
            "rowBreaks" if !st.cols => {
                return Err(no(
                    "改ページのあるシートの行の挿入・削除はまだ保存できません",
                ));
            }
            "colBreaks" if st.cols => {
                return Err(no(
                    "改ページのあるシートの列の挿入・削除はまだ保存できません",
                ));
            }
            "rowBreaks" | "colBreaks" => {}
            "extLst" => {
                let t = xml.get(k.span.clone()).unwrap_or("");
                if t.contains("sqref") || t.contains(":f>") {
                    return Err(no(
                        "拡張の条件付き書式・入力規則・スパークラインのあるシートの行・列の挿入・削除はまだ保存できません",
                    ));
                }
            }
            n if SHEET_KIDS.contains(&n) => {}
            _ => {
                return Err(no(
                    "このシートには行・列の挿入・削除で動かせない要素があり、まだ保存できません",
                ));
            }
        }
    }
    let mut edits = Edits::new();
    // 中身を全部外したら親ごと外す要素（親の位置 → (子の数, 外した数)）
    let mut kids: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
    let mut parent_of = |el: &El, removed: bool| {
        if let Some(i) = el.parent {
            let e = kids.entry(i).or_default();
            e.0 += 1;
            e.1 += usize::from(removed);
        }
    };
    let drop_el = |edits: &mut Edits, el: &El| edits.push((el.span.clone(), String::new()));
    let anchor = |sqref: &str| {
        sqref
            .split_whitespace()
            .next()
            .and_then(parse_range)
            .map_or((1, 1), |r| (r.0, r.1))
    };
    let mut displace = |f: &str, (r, c): (i32, i32)| {
        d.displace(f, (sheet, r, c), *st).map_err(|e| match e {
            DisplaceError::TooComplex => no(TOO_COMPLEX),
            DisplaceError::Unreadable => {
                no("条件付き書式・入力規則の式を読めないので、まだ保存できません")
            }
        })
    };
    for el in &els {
        // どの腕も深さ 5 まで（それより深い要素の名前の列は組まない）
        if el.depth > 5 {
            continue;
        }
        let path = el.path(&els);
        match path.as_slice() {
            [_, "sheetData", "row"] => {
                let r: i32 = el.attr("r").and_then(|v| v.trim().parse().ok()).ok_or(no(
                    "番号の無い行のあるシートの行・列の挿入・削除はまだ保存できません",
                ))?;
                if st.cols {
                    if el.attr("spans").is_some() {
                        let range = open_tag(el);
                        let tag = remove_attr(xml.get(range.clone()).unwrap_or(""), "spans");
                        edits.push((range, tag));
                    }
                } else {
                    match st.map_in_grid(r) {
                        None => drop_el(&mut edits, el),
                        Some(n) if n != r => set(&mut edits, xml, el, "r", &n.to_string()),
                        Some(_) => {}
                    }
                }
            }
            [_, "sheetData", "row", "c"] => {
                let (r, c) = el.attr("r").and_then(parse_cell).ok_or(no(
                    "番地の無いセルのあるシートの行・列の挿入・削除はまだ保存できません",
                ))?;
                let to = if st.cols {
                    st.map_in_grid(c).map(|c| (r, c))
                } else {
                    st.map_in_grid(r).map(|r| (r, c))
                };
                match to {
                    None => drop_el(&mut edits, el),
                    Some((nr, nc)) if (nr, nc) != (r, c) => {
                        set(&mut edits, xml, el, "r", &format!("{}{nr}", col_name(nc)));
                    }
                    Some(_) => {}
                }
            }
            [_, "sheetData", "row", "c", "f"] => {
                if let Some(r) = el.attr("ref").and_then(parse_range)
                    && let Some(n) = shift_rect(r, st)
                    && n != r
                {
                    set(&mut edits, xml, el, "ref", &fmt_range(n));
                }
            }
            [_, "cols", "col"] if st.cols => {
                let int = |k| el.attr(k).and_then(|v| v.trim().parse::<i32>().ok());
                let (min, max) = int("min").zip(int("max")).ok_or_else(broken)?;
                let gone = match map_span(st, min, max) {
                    None => true,
                    Some((a, b)) => {
                        if (a, b) != (min, max) {
                            let range = open_tag(el);
                            let tag = xml.get(range.clone()).unwrap_or("");
                            let tag = set_attr(
                                &set_attr(tag, "min", &a.to_string()),
                                "max",
                                &b.to_string(),
                            );
                            edits.push((range, tag));
                        }
                        false
                    }
                };
                if gone {
                    drop_el(&mut edits, el);
                }
                parent_of(el, gone);
            }
            [_, "dimension"] => {
                if let Some(r) = el.attr("ref").and_then(parse_range) {
                    let n = shift_rect(r, st).map_or("A1".to_string(), fmt_range);
                    if n != el.attr("ref").unwrap_or("") {
                        set(&mut edits, xml, el, "ref", &n);
                    }
                }
            }
            [_, "hyperlinks", "hyperlink"] => {
                let r = el.attr("ref").unwrap_or("");
                let gone = match shift_sqref(r, st) {
                    None => true,
                    Some(n) => {
                        if n != r {
                            set(&mut edits, xml, el, "ref", &n);
                        }
                        false
                    }
                };
                if gone {
                    drop_el(&mut edits, el);
                }
                parent_of(el, gone);
            }
            [_, "conditionalFormatting"] | [_, "dataValidations", "dataValidation"] => {
                let r = el.attr("sqref").unwrap_or("");
                let Some(n) = shift_sqref(r, st) else {
                    drop_el(&mut edits, el);
                    if path.len() == 3 {
                        parent_of(el, true);
                    }
                    continue;
                };
                if path.len() == 3 {
                    parent_of(el, false);
                }
                if n != r {
                    set(&mut edits, xml, el, "sqref", &n);
                }
                let at = anchor(r);
                for f in el
                    .descendants(&els)
                    .iter()
                    .filter(|f| matches!(f.name(), "formula" | "formula1" | "formula2"))
                {
                    let t = text(xml, f.inner.clone());
                    if let Some(g) = displace(&t, at)? {
                        edits.push((f.inner.clone(), esc(&g)));
                    }
                }
                for v in el
                    .descendants(&els)
                    .iter()
                    .filter(|f| f.name() == "cfvo" && f.attr("type") == Some("formula"))
                {
                    if let Some(g) = displace(v.attr("val").unwrap_or(""), at)? {
                        set(&mut edits, xml, v, "val", &g);
                    }
                }
            }
            [_, "autoFilter"] => {
                let Some(r) = el.attr("ref").and_then(parse_range) else {
                    continue;
                };
                let Some(n) = shift_rect(r, st) else {
                    drop_el(&mut edits, el);
                    continue;
                };
                if n != r {
                    set(&mut edits, xml, el, "ref", &fmt_range(n));
                }
                if st.cols {
                    for fc in children(&els, el).filter(|e| e.name() == "filterColumn") {
                        let id: i32 = fc
                            .attr("colId")
                            .and_then(|v| v.trim().parse().ok())
                            .ok_or_else(broken)?;
                        match st.map(r.1 + id) {
                            None => drop_el(&mut edits, fc),
                            Some(c) if c - n.1 != id => {
                                set(&mut edits, xml, fc, "colId", &(c - n.1).to_string());
                            }
                            Some(_) => {}
                        }
                    }
                }
            }
            [_, "autoFilter", "sortState"] | [_, "autoFilter", "sortState", "sortCondition"] => {
                if let Some(r) = el.attr("ref").and_then(parse_range) {
                    match shift_rect(r, st) {
                        None => drop_el(&mut edits, el),
                        Some(n) if n != r => set(&mut edits, xml, el, "ref", &fmt_range(n)),
                        Some(_) => {}
                    }
                }
            }
            [_, "ignoredErrors", "ignoredError"] | [_, "protectedRanges", "protectedRange"] => {
                let r = el.attr("sqref").unwrap_or("");
                let gone = match shift_sqref(r, st) {
                    None => true,
                    Some(n) => {
                        if n != r {
                            set(&mut edits, xml, el, "sqref", &n);
                        }
                        false
                    }
                };
                if gone {
                    drop_el(&mut edits, el);
                }
                parent_of(el, gone);
            }
            _ => {}
        }
    }
    for (i, (all, removed)) in kids {
        let Some(p) = els.get(i) else { continue };
        if removed == all {
            drop_el(&mut edits, p);
        } else if removed > 0 && p.name() == "dataValidations" && p.attr("count").is_some() {
            set(&mut edits, xml, p, "count", &(all - removed).to_string());
        }
    }
    Ok(apply(xml, edits))
}

/// CT_Worksheet で mergeCells より後に来る要素（無い mergeCells はこのうち最初のものの前に入れる）。
pub(crate) const AFTER_MERGES: &[&str] = &[
    "phoneticPr",
    "conditionalFormatting",
    "dataValidations",
    "hyperlinks",
    "printOptions",
    "pageMargins",
    "pageSetup",
    "headerFooter",
    "rowBreaks",
    "colBreaks",
    "customProperties",
    "cellWatches",
    "ignoredErrors",
    "smartTags",
    "drawing",
    "legacyDrawing",
    "legacyDrawingHF",
    "drawingHF",
    "picture",
    "oleObjects",
    "controls",
    "webPublishItems",
    "tableParts",
    "extLst",
];

/// `<mergeCells>` をモデルの結合に合わせる（違うときだけ。無ければ仕様の位置に足す）。
pub(crate) fn fix_merges(xml: &str, wb: &Workbook, sheet: u32) -> Result<String, SaveError> {
    let model: Vec<Rect> = wb
        .merges(sheet)
        .into_iter()
        .map(|(r0, c0, r1, c1)| (r0 as i32 + 1, c0 as i32 + 1, r1 as i32 + 1, c1 as i32 + 1))
        .collect();
    let els = elements(xml.as_bytes()).ok_or_else(broken)?;
    let Some(m) = els
        .iter()
        .find(|e| e.depth == 2 && e.name() == "mergeCells")
    else {
        if model.is_empty() {
            return Ok(xml.to_string());
        }
        let root = els.first().ok_or_else(broken)?;
        let p = root.prefix();
        let at = children(&els, root)
            .find(|e| AFTER_MERGES.contains(&e.name()))
            .map_or(root.inner.end, |e| e.span.start);
        let list: String = model
            .iter()
            .map(|r| format!("<{p}mergeCell ref=\"{}\"/>", fmt_range(*r)))
            .collect();
        let rep = format!(
            "<{p}mergeCells count=\"{}\">{list}</{p}mergeCells>",
            model.len()
        );
        return Ok(apply(xml, vec![(at..at, rep)]));
    };
    let now: BTreeSet<Rect> = children(&els, m)
        .filter_map(|e| e.attr("ref").and_then(parse_range))
        .collect();
    if now == model.iter().copied().collect() {
        return Ok(xml.to_string());
    }
    let rep = if model.is_empty() {
        String::new()
    } else {
        let p = m.prefix();
        let list: String = model
            .iter()
            .map(|r| format!("<{p}mergeCell ref=\"{}\"/>", fmt_range(*r)))
            .collect();
        format!(
            "<{p}mergeCells count=\"{}\">{list}</{p}mergeCells>",
            model.len()
        )
    };
    Ok(apply(xml, vec![(m.span.clone(), rep)]))
}

/// シート以外の部品: workbook.xml の名前の定義、グラフの `c:f`、操作したシートのコメント・VML・
/// テーブル・drawing、calcChain。
#[allow(clippy::too_many_arguments)]
pub(crate) fn patch_parts(
    pkg: &Package,
    wb: &Workbook,
    orig: &Workbook,
    d: &mut Displacer,
    changes: &mut PartChanges,
    removed: &mut Vec<String>,
    map: &SheetMap,
    ops: &[Structure],
) -> Result<(), SaveError> {
    let sheets = orig.sheet_names();
    let mut names: Vec<String> = (0u32..)
        .zip(&sheets)
        .filter(|(i, _)| ops.iter().any(|st| st.sheet == *i))
        .map(|(_, n)| n.clone())
        .collect();
    let copies: Vec<_> = map.copies.iter().map(|c| (c, c.own_ops(wb))).collect();
    patch_charts(pkg, d, changes, removed, &names, ops, &copies)?;
    // workbook.xml はシートの操作で今の名前に直してあることがある
    let new = map.renames.iter().filter(|r| names.contains(&r.0));
    let new: Vec<String> = new.map(|r| r.1.clone()).collect();
    names.extend(new);
    patch_names(pkg, wb, orig, changes, &names)?;
    crate::struct_pivot::patch_sources(pkg, orig, changes, ops)?;
    let mut done = BTreeSet::new();
    for st in ops {
        let now = map.orig.iter().position(|o| *o == Some(st.sheet as usize));
        let Some(part) = now.and_then(|i| map.parts.get(i)) else {
            continue;
        };
        if !done.insert(st.sheet) {
            continue;
        }
        for (_, target, ty) in crate::chart::rels(pkg, part) {
            let kind = ty.rsplit('/').next().unwrap_or("");
            let shift = match shifter(kind) {
                Some(f) => f,
                None if matches!(kind, "hyperlink" | "printerSettings" | "image") => continue,
                None => {
                    return Err(no(
                        "このシートには行・列の挿入・削除で動かせない部品があり、まだ保存できません",
                    ));
                }
            };
            let Some(mut x) = load(pkg, changes, &target)? else {
                continue;
            };
            let before = x.clone();
            for op in ops.iter().filter(|o| o.sheet == st.sheet) {
                x = shift(&x, op)?;
            }
            if x != before {
                changes.insert(target, x.into_bytes());
            }
        }
    }
    // 複製で写した部品は、写し先のシートに当てた分だけ動かす
    for c in &map.copies {
        let own = c.own_ops(wb);
        for (_, target, ty) in crate::chart::rels(pkg, &c.source) {
            let shift = shifter(ty.rsplit('/').next().unwrap_or(""));
            let (Some(new), Some(shift)) = (c.parts.get(&target), shift) else {
                continue;
            };
            let Some(mut x) = load(pkg, changes, new)? else {
                continue;
            };
            for op in &own {
                x = shift(&x, op)?;
            }
            changes.insert(new.clone(), x.into_bytes());
        }
    }
    // calcChain はセルの位置で計算の順を控える。古い位置のままだと Excel が修復するので外す
    for (id, part, ty) in crate::chart::rels(pkg, WORKBOOK) {
        // シートの削除で外してあれば触らない（空いた関係の Id を、足したシートが使っている）
        if ty.ends_with("/calcChain") && !removed.contains(&part) {
            let rels = load(pkg, changes, WORKBOOK_RELS)?.ok_or_else(broken)?;
            changes.insert(
                WORKBOOK_RELS.to_string(),
                drop_rel(&rels, &id)?.into_bytes(),
            );
            for q in [part.clone(), rels_name(&part)] {
                if pkg.contains(&q) && !removed.contains(&q) {
                    removed.push(q);
                }
            }
        }
    }
    Ok(())
}

type Shift = fn(&str, &Structure) -> Result<String, SaveError>;

/// シートの関係の種類ごとの、部品の中身の動かし方。
fn shifter(kind: &str) -> Option<Shift> {
    Some(match kind {
        "comments" => |x, st| shift_refs(x, st, "comment"),
        "threadedComment" => |x, st| shift_refs(x, st, "threadedComment"),
        "vmlDrawing" => shift_vml,
        "table" => shift_table,
        "drawing" => shift_drawing,
        "pivotTable" => crate::struct_pivot::shift_pivot_table,
        _ => return None,
    })
}

/// workbook.xml の definedName のうち、元のブックと今で式が違うものを今の式にする。
fn patch_names(
    pkg: &Package,
    wb: &Workbook,
    orig: &Workbook,
    changes: &mut PartChanges,
    names: &[String],
) -> Result<(), SaveError> {
    let xml = load(pkg, changes, WORKBOOK)?.ok_or_else(broken)?;
    let els = elements(xml.as_bytes()).ok_or_else(broken)?;
    // localSheetId は全 `<sheet>`（グラフシートも）の並びの番号。IronCalc はその sheetId を名前に持つ
    // （ironcalc-0.9.1 import/workbook.rs の `sheets[index].sheet_id`）
    let sheet_ids: Vec<Option<u32>> = els
        .iter()
        .filter(|e| e.name() == "sheet")
        .map(|e| e.attr("sheetId").and_then(|s| s.trim().parse().ok()))
        .collect();
    let find = |w: &Workbook, name: &str, sid: Option<u32>| {
        w.model
            .workbook
            .defined_names
            .iter()
            .find(|d| d.sheet_id == sid && d.name.eq_ignore_ascii_case(name))
            .map(|d| d.formula.trim_start_matches('=').to_string())
    };
    let mut edits = Edits::new();
    for el in els.iter().filter(|e| e.name() == "definedName") {
        let sid = match el.attr("localSheetId") {
            Some(l) => match l
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|i| sheet_ids.get(i))
            {
                Some(Some(id)) => Some(*id),
                _ => continue,
            },
            None => None,
        };
        let name = el.attr("name").unwrap_or("");
        match (find(orig, name, sid), find(wb, name, sid)) {
            (Some(a), Some(b)) if a != b => edits.push((el.inner.clone(), esc(&b))),
            (Some(_), Some(_)) => {}
            _ if mentions(&text(&xml, el.inner.clone()), names) => {
                return Err(no(
                    "読めない名前の定義が動いたシートを指しているので、まだ保存できません",
                ));
            }
            _ => {}
        }
    }
    if !edits.is_empty() {
        changes.insert(WORKBOOK.to_string(), apply(&xml, edits).into_bytes());
    }
    Ok(())
}

/// グラフの部品の `c:f` を動かす。
fn patch_charts(
    pkg: &Package,
    d: &mut Displacer,
    changes: &mut PartChanges,
    removed: &[String],
    names: &[String],
    ops: &[Structure],
    copies: &[(&crate::dup_copy::Copied, Vec<Structure>)],
) -> Result<(), SaveError> {
    let made = copies.iter().flat_map(|c| c.0.parts.values());
    let charts: Vec<String> = pkg
        .part_names()
        .chain(made.map(String::as_str))
        .filter(|p| p.starts_with("/xl/charts/chart") && p.ends_with(".xml"))
        .filter(|p| !removed.iter().any(|r| r == p))
        .map(str::to_string)
        .collect();
    for part in charts {
        let Some(xml) = load(pkg, changes, &part)? else {
            continue;
        };
        let Some(els) = elements(xml.as_bytes()) else {
            continue;
        };
        // 写したグラフの元のシートを指す参照は写しのシートになるので、元のシートの操作の代わりに
        // 写しのシートの操作で動かす
        let copy = copies
            .iter()
            .find(|c| c.0.parts.values().any(|p| *p == part));
        let ops: Vec<Structure> = match copy {
            Some((c, own)) => {
                let others = ops.iter().filter(|st| st.sheet as usize != c.from);
                others.chain(own).copied().collect()
            }
            None => ops.to_vec(),
        };
        let mut edits = Edits::new();
        for el in els.iter().filter(|e| e.name() == "f") {
            let first = text(&xml, el.inner.clone());
            let mut f = first.clone();
            for st in &ops {
                match d.displace(&f, (0, 1, 1), *st) {
                    Ok(Some(g)) => f = g,
                    Ok(None) => {}
                    Err(DisplaceError::TooComplex) => return Err(no(TOO_COMPLEX)),
                    Err(DisplaceError::Unreadable) if mentions(&f, names) => {
                        return Err(no(
                            "グラフの読めない参照が動いたシートを指しているので、まだ保存できません",
                        ));
                    }
                    Err(DisplaceError::Unreadable) => break,
                }
            }
            if f != first {
                edits.push((el.inner.clone(), esc(&f)));
            }
        }
        if !edits.is_empty() {
            changes.insert(part, apply(&xml, edits).into_bytes());
        }
    }
    Ok(())
}

/// コメント・スレッドのコメントの `ref` を動かす。コメントのあるセルを消すのは断る。
fn shift_refs(xml: &str, st: &Structure, name: &str) -> Result<String, SaveError> {
    let els = elements(xml.as_bytes()).ok_or_else(broken)?;
    let mut edits = Edits::new();
    for el in els.iter().filter(|e| e.name() == name) {
        let Some((r, c)) = el.attr("ref").and_then(parse_cell) else {
            continue;
        };
        let to = if st.cols {
            st.map_in_grid(c).map(|c| (r, c))
        } else {
            st.map_in_grid(r).map(|r| (r, c))
        };
        match to {
            None => {
                return Err(no(
                    "コメントのあるセルの行・列の削除はまだ保存できません。元に戻すと保存できます",
                ));
            }
            Some((nr, nc)) if (nr, nc) != (r, c) => {
                set(&mut edits, xml, el, "ref", &format!("{}{nr}", col_name(nc)));
            }
            Some(_) => {}
        }
    }
    Ok(apply(xml, edits))
}

/// legacy のコメントの VML（`x:Row`・`x:Column` と `x:Anchor`、どちらも 0 始まり）を動かす。
/// VML は XML として読めないことがあるので文字で探す。
fn shift_vml(xml: &str, st: &Structure) -> Result<String, SaveError> {
    if xml.contains("ClientData") && !xml.contains("<x:ClientData") {
        return Err(no(
            "コメントの図形（VML）を読めないので、行・列の挿入・削除をまだ保存できません",
        ));
    }
    let (one, idx) = if st.cols {
        ("x:Column", [0, 4])
    } else {
        ("x:Row", [2, 6])
    };
    let out = replace_inner(xml, one, |v| {
        let n: i32 = v.trim().parse().ok()?;
        st.map(n + 1).map(|m| (m - 1).to_string())
    })?;
    replace_inner(&out, "x:Anchor", |v| {
        let mut parts: Vec<String> = v.split(',').map(|p| p.trim().to_string()).collect();
        if parts.len() != 8 {
            return None;
        }
        for i in idx {
            let n: i32 = parts[i].parse().ok()?;
            parts[i] = (st.map(n + 1).unwrap_or(st.at) - 1).max(0).to_string();
        }
        Some(parts.join(", "))
    })
}

fn replace_inner(
    xml: &str,
    tag: &str,
    f: impl Fn(&str) -> Option<String>,
) -> Result<String, SaveError> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut out = String::with_capacity(xml.len());
    let mut pos = 0;
    while let Some(i) = xml[pos..].find(&open) {
        let a = pos + i + open.len();
        let b = a + xml[a..].find(&close).ok_or_else(broken)?;
        let v = &xml[a..b];
        let n = f(v).ok_or(no(
            "コメントの図形（VML）の位置を動かせないので、まだ保存できません",
        ))?;
        out.push_str(&xml[pos..a]);
        out.push_str(if v.trim() == n { v } else { &n });
        pos = b;
    }
    out.push_str(&xml[pos..]);
    Ok(out)
}

/// テーブルの範囲を動かす。列の操作がテーブルの中に掛かる・見出しの行を消すのは断る。
fn shift_table(xml: &str, st: &Structure) -> Result<String, SaveError> {
    const CANT: &str = "テーブルの列・見出しに掛かる行・列の挿入・削除はまだ保存できません";
    let els = elements(xml.as_bytes()).ok_or_else(broken)?;
    let mut edits = Edits::new();
    for el in els.iter().filter(|e| {
        matches!(
            e.name(),
            "table" | "autoFilter" | "sortState" | "sortCondition"
        )
    }) {
        let Some(r) = el.attr("ref").and_then(parse_range) else {
            continue;
        };
        if el.name() == "table" {
            let (lo, hi) = if st.cols { (r.1, r.3) } else { (r.0, r.2) };
            let inside = if st.insert {
                st.at > lo && st.at <= hi
            } else {
                st.at <= hi && st.at + st.count > lo
            };
            if (st.cols && inside) || (!st.cols && st.map(r.0).is_none()) {
                return Err(no(CANT));
            }
        }
        match shift_rect(r, st) {
            None => return Err(no(CANT)),
            Some(n) if n != r => set(&mut edits, xml, el, "ref", &fmt_range(n)),
            Some(_) => {}
        }
    }
    Ok(apply(xml, edits))
}

/// drawing の `xdr:from`・`xdr:to` の行・列（0 始まり）を動かす。
fn shift_drawing(xml: &str, st: &Structure) -> Result<String, SaveError> {
    let els = elements(xml.as_bytes()).ok_or_else(broken)?;
    let want = if st.cols { "col" } else { "row" };
    let mut edits = Edits::new();
    for el in els.iter().filter(|e| {
        e.name() == want
            && e.up(&els)
                .is_some_and(|p| matches!(p.name(), "from" | "to"))
    }) {
        let v: i32 = text(xml, el.inner.clone())
            .trim()
            .parse()
            .map_err(|_| broken())?;
        // 消える行・列に掛かる端は、消えた所のすぐ後へ寄せる（図は縮む。Excel の「セルに合わせて移動や
        // サイズ変更をする」と同じ向き）
        let n = st.map(v + 1).unwrap_or(st.at) - 1;
        if n != v {
            edits.push((el.inner.clone(), n.to_string()));
        }
    }
    Ok(apply(xml, edits))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SmlLimits;

    fn st(cols: bool, insert: bool, at: i32, count: i32) -> Structure {
        Structure {
            sheet: 0,
            cols,
            insert,
            at,
            count,
        }
    }

    #[test]
    fn insert_delete_sqref_shift_and_shrink() {
        let ins = st(false, true, 3, 2);
        assert_eq!(
            shift_sqref("A1:B2 C3 D5:D9", &ins).as_deref(),
            Some("A1:B2 C5 D7:D11")
        );
        assert_eq!(shift_sqref("A2:A4", &ins).as_deref(), Some("A2:A6"));
        let del = st(false, false, 3, 2);
        assert_eq!(
            shift_sqref("A1:A5 B3:B4 C6", &del).as_deref(),
            Some("A1:A3 C4")
        );
        assert_eq!(shift_sqref("B3:C4", &del), None);
        assert_eq!(shift_sqref("A3:A9", &del).as_deref(), Some("A3:A7"));
        let dc = st(true, false, 2, 1);
        assert_eq!(shift_sqref("A1:C1 B2", &dc).as_deref(), Some("A1:B1"));
        // 最後の行を超えるものは最後の行で止める
        let edge = st(false, true, 1_048_576, 1);
        assert_eq!(
            shift_sqref("A1048575:A1048576", &edge).as_deref(),
            Some("A1048575:A1048576")
        );
    }

    /// SH-M5-5s26 H-5: 上限を超える式は IronCalc に渡さず保存を断る（テストのスレッド 2MB でも落ちない）。
    /// 上限ちょうどの式は動かす。
    #[test]
    fn struct_too_complex_formula_refuses_save_without_parsing() {
        let wb = crate::new_workbook().unwrap();
        let mut d = Displacer::new(&wb.model).unwrap();
        let ins = st(false, true, 1, 1);
        let depth = SmlLimits::default().max_formula_depth;
        let nest = |n: usize| format!("{}A1{}", "(".repeat(n), ")".repeat(n));
        // IronCalc は余分な括弧を外して書く
        assert_eq!(
            d.displace(&nest(depth), (0, 1, 1), ins),
            Ok(Some("A2".to_string()))
        );
        assert_eq!(
            d.displace(&nest(depth + 1), (0, 1, 1), ins),
            Err(DisplaceError::TooComplex)
        );
        // 4,000 段（長さの上限 8,192 字の内側）。解析すればスタックを使い切る深さ
        let deep = nest(4_000);
        assert_eq!(
            d.displace(&deep, (0, 1, 1), ins),
            Err(DisplaceError::TooComplex)
        );
        assert_eq!(
            d.displace("SUM(", (0, 1, 1), ins),
            Err(DisplaceError::Unreadable)
        );
        for f in ["formula1", "formula2"] {
            let xml = format!(
                r#"<worksheet><sheetData/><dataValidations count="1"><dataValidation type="list" sqref="B1:B3"><{f}>{deep}</{f}></dataValidation></dataValidations></worksheet>"#
            );
            assert!(
                matches!(shift_sheet(&xml, &mut d, 0, &ins), Err(SaveError::Unsupported(m)) if m == TOO_COMPLEX),
                "{f}"
            );
        }
    }

    #[test]
    fn insert_delete_keeps_future_function_prefixes() {
        assert_eq!(
            keep_prefixes(
                "_xlfn.CONCAT(A1,\"x\")+_xlfn.concat(B1)",
                "CONCAT(A2,\"x\")+CONCAT(B2)"
            ),
            "_xlfn.CONCAT(A2,\"x\")+_xlfn.CONCAT(B2)"
        );
        // すでに付いている・別の名前の一部は付け足さない
        assert_eq!(
            keep_prefixes("_xlfn.CONCAT(A1)", "_xlfn.CONCAT(A2)+XCONCAT(A3)"),
            "_xlfn.CONCAT(A2)+XCONCAT(A3)"
        );
        assert_eq!(keep_prefixes("SUM(A1)", "SUM(A2)"), "SUM(A2)");
        assert_eq!(
            keep_prefixes("_xlfn._xlws.SORT(A1:A5)", "SORT(A2:A6)"),
            "_xlfn._xlws.SORT(A2:A6)"
        );
        assert_eq!(
            keep_prefixes("_xlfn._xlws.SORT(A1:A5)", "_xlfn._xlws.SORT(A2:A6)"),
            "_xlfn._xlws.SORT(A2:A6)"
        );
    }

    #[test]
    fn insert_delete_attr_remove_only_whole_name() {
        assert_eq!(
            remove_attr(r#"<row r="1" spans="1:3" x14ac:spans='2'>"#, "spans"),
            r#"<row r="1" x14ac:spans='2'>"#
        );
        assert_eq!(remove_attr(r#"<row r="1">"#, "spans"), r#"<row r="1">"#);
    }

    #[test]
    fn insert_delete_vml_rows_and_anchor() {
        let x = "<x:ClientData ObjectType=\"Note\"><x:Anchor>\n 2, 15, 0, 2, 4, 15, 3, 16</x:Anchor><x:Row>0</x:Row><x:Column>1</x:Column></x:ClientData>";
        let out = shift_vml(x, &st(false, true, 1, 2)).unwrap();
        assert_eq!(
            out,
            "<x:ClientData ObjectType=\"Note\"><x:Anchor>2, 15, 2, 2, 4, 15, 5, 16</x:Anchor><x:Row>2</x:Row><x:Column>1</x:Column></x:ClientData>"
        );
        assert!(
            shift_vml(x, &st(true, false, 2, 1)).is_err(),
            "コメントの列を消すのは断る"
        );
        assert!(shift_vml("<ClientData/>", &st(true, false, 2, 1)).is_err());
    }

    // ---- SH-M5-1m-f: mutants の missed を値で捕まえる ----

    fn sheet(xml: &str, s: Structure) -> Result<String, SaveError> {
        let wb = crate::new_workbook().unwrap();
        let mut d = Displacer::new(&wb.model).unwrap();
        shift_sheet(xml, &mut d, 0, &s)
    }

    #[test]
    fn mut_parse_cell_bounds() {
        assert_eq!(parse_cell("ABC1"), Some((1, 731)));
        assert_eq!(parse_cell("$B$2"), Some((2, 2)));
        // 列の文字は3つまで（ちょうど 3 は読む、4 は読まない）
        assert_eq!(parse_cell("ABCD1"), None);
        // 数字以外（`+1` は parse で読めてしまう）・0 行
        assert_eq!(parse_cell("A+1"), None);
        assert_eq!(parse_cell("A0"), None);
    }

    #[test]
    fn mut_remove_attr_and_apply() {
        // 前の空白は全部外す
        assert_eq!(remove_attr(r#"<row  spans="1:3">"#, "spans"), "<row>");
        // 前が空白でない（接頭辞つきの）同じ名前は飛ばして次を外す
        assert_eq!(
            remove_attr(r#"<row x14ac:spans="2" spans="1">"#, "spans"),
            r#"<row x14ac:spans="2">"#
        );
        // 末尾ちょうどまでの書き換えも当てる
        assert_eq!(apply("abc", vec![(2..3, "X".to_string())]), "abX");
    }

    #[test]
    fn mut_shift_sheet_kids_guard() {
        let (rows, cols) = (st(false, true, 1, 1), st(true, true, 1, 1));
        let w = |k: &str| format!("<worksheet><sheetData/>{k}</worksheet>");
        assert!(sheet(&w("<colBreaks/>"), cols).is_err());
        assert_eq!(sheet(&w("<colBreaks/>"), rows).unwrap(), w("<colBreaks/>"));
        // 拡張の式（`:f>`）だけでも断る。中身の無い extLst は通す
        let ext = w(r#"<extLst><ext uri="u"><x14:f>A1</x14:f></ext></extLst>"#);
        assert!(sheet(&ext, rows).is_err());
        let plain = w(r#"<extLst><ext uri="u"/></extLst>"#);
        assert_eq!(sheet(&plain, rows).unwrap(), plain);
        assert!(sheet(&w("<oleObjects/>"), rows).is_err());
    }

    #[test]
    fn mut_shift_sheet_rows_cells_and_shared_ref() {
        // 動かない行・セルの番号は触らない（' のまま）。共有の式の ref は動かす。何も消えない親は残す
        let xml = concat!(
            r#"<worksheet><sheetData><row r='1'><c r='A1'><f t="shared" ref="A1:A3" si="0">B1</f></c></row>"#,
            r#"<row r="2"><c r="A2"/></row></sheetData>"#,
            r#"<hyperlinks><hyperlink ref="A1"/><hyperlink ref="B1"/></hyperlinks></worksheet>"#
        );
        assert_eq!(
            sheet(xml, st(false, true, 2, 1)).unwrap(),
            concat!(
                r#"<worksheet><sheetData><row r='1'><c r='A1'><f t="shared" ref="A1:A4" si="0">B1</f></c></row>"#,
                r#"<row r="3"><c r="A3"/></row></sheetData>"#,
                r#"<hyperlinks><hyperlink ref="A1"/><hyperlink ref="B1"/></hyperlinks></worksheet>"#
            )
        );
    }

    #[test]
    fn mut_shift_sheet_counts_after_removal() {
        // 入力規則の count だけを残りの数にする（ほかの親の count は触らない）
        let xml = concat!(
            r#"<worksheet><sheetData/><dataValidations count="2"><dataValidation sqref="A1"/>"#,
            r#"<dataValidation sqref="B3"/></dataValidations>"#,
            r#"<hyperlinks count="9"><hyperlink ref="A1"/><hyperlink ref="C3"/></hyperlinks></worksheet>"#
        );
        assert_eq!(
            sheet(xml, st(false, false, 1, 1)).unwrap(),
            concat!(
                r#"<worksheet><sheetData/><dataValidations count="1"><dataValidation sqref="B2"/></dataValidations>"#,
                r#"<hyperlinks count="9"><hyperlink ref="C2"/></hyperlinks></worksheet>"#
            )
        );
        // 何も消えなければ count は元のまま（合っていなくても）
        let xml = r#"<worksheet><sheetData/><dataValidations count="5"><dataValidation sqref="A1"/></dataValidations></worksheet>"#;
        assert_eq!(sheet(xml, st(false, false, 9, 1)).unwrap(), xml);
    }

    #[test]
    fn mut_shift_sheet_cfvo_filter_and_errors() {
        let xml = concat!(
            r#"<worksheet><sheetData/><conditionalFormatting sqref="A5"><cfRule type="colorScale" priority="1">"#,
            r#"<colorScale><cfvo type="formula" val="$A$1"/><cfvo type="max"/></colorScale></cfRule></conditionalFormatting>"#,
            r#"<ignoredErrors><ignoredError sqref="A1:B2" numberStoredAsText="1"/></ignoredErrors></worksheet>"#
        );
        assert_eq!(
            sheet(xml, st(false, true, 1, 1)).unwrap(),
            concat!(
                r#"<worksheet><sheetData/><conditionalFormatting sqref="A6"><cfRule type="colorScale" priority="1">"#,
                r#"<colorScale><cfvo type="formula" val="$A$2"/><cfvo type="max"/></colorScale></cfRule></conditionalFormatting>"#,
                r#"<ignoredErrors><ignoredError sqref="A2:B3" numberStoredAsText="1"/></ignoredErrors></worksheet>"#
            )
        );
        // オートフィルターと並べ替え。動かない並べ替えの条件（逆順の範囲）は書き直さない
        let xml = r#"<worksheet><sheetData/><autoFilter ref="A1:B3"><sortState ref="A2:B3"><sortCondition ref="A2:A1"/></sortState></autoFilter></worksheet>"#;
        assert_eq!(
            sheet(xml, st(false, true, 3, 1)).unwrap(),
            r#"<worksheet><sheetData/><autoFilter ref="A1:B4"><sortState ref="A2:B4"><sortCondition ref="A2:A1"/></sortState></autoFilter></worksheet>"#
        );
        // 列の削除: 消えた列の filterColumn を外し、残りの colId を新しい左端から数え直す。
        // 変わらない colId（"00"）は書き直さない
        let xml = r#"<worksheet><sheetData/><autoFilter ref="C1:G5"><filterColumn colId="00"/><filterColumn colId="1"/><filterColumn colId="3"/></autoFilter></worksheet>"#;
        assert_eq!(
            sheet(xml, st(true, false, 4, 1)).unwrap(),
            r#"<worksheet><sheetData/><autoFilter ref="C1:F5"><filterColumn colId="00"/><filterColumn colId="2"/></autoFilter></worksheet>"#
        );
    }

    #[test]
    fn mut_shift_refs_and_table() {
        let c = "<comments><comment ref='A1'/></comments>";
        assert_eq!(shift_refs(c, &st(false, true, 5, 1), "comment").unwrap(), c);
        // 表の中への列の挿入は断る（autoFilter が無くても）
        assert!(shift_table(r#"<table ref="A1:C5"/>"#, &st(true, true, 2, 1)).is_err());
        // 列の削除が表の左端に掛かるのは断る。1つ手前で終わる削除は表ごと動く
        assert!(shift_table(r#"<table ref="B1:D5"/>"#, &st(true, false, 1, 2)).is_err());
        assert_eq!(
            shift_table(r#"<table ref="B1:D5"/>"#, &st(true, false, 1, 1)).unwrap(),
            r#"<table ref="A1:C5"/>"#
        );
        let t = "<table ref='A1:C5'/>";
        assert_eq!(shift_table(t, &st(false, true, 10, 1)).unwrap(), t);
    }

    fn formulas(inputs: &[(i32, i32, &str)]) -> Workbook {
        let mut wb = crate::new_workbook().unwrap();
        for &(r, c, t) in inputs {
            wb.set_input(0, r, c, t).unwrap();
        }
        wb.dirty.clear();
        wb
    }

    #[test]
    fn mut_rewrite_formulas_shared_groups() {
        let xml = concat!(
            r#"<worksheet><sheetData><row r="1"><c r="A1"><f t="shared" ref="A1:A2" si="0">B1</f></c></row>"#,
            r#"<row r="2"><c r="A2"><f t="shared" si="0"/></c></row></sheetData></worksheet>"#
        );
        let orig = formulas(&[(1, 1, "=B1"), (2, 1, "=B2")]);
        // 式が同じなら組をほどかない
        let same = formulas(&[(1, 1, "=B1"), (2, 1, "=B2")]);
        assert_eq!(
            rewrite_formulas(xml, &same, &orig, (0, 0), &[], &[]).unwrap(),
            xml
        );
        // 書き換えたセルは従うセルに数えず（式でなくても断らず）、残りをほどく
        let mut wb = formulas(&[(1, 1, "=B1"), (2, 1, "5")]);
        wb.dirty.insert((0, 2, 1));
        assert_eq!(
            rewrite_formulas(xml, &wb, &orig, (0, 0), &[], &[]).unwrap(),
            concat!(
                r#"<worksheet><sheetData><row r="1"><c r="A1"><f>B1</f></c></row>"#,
                r#"<row r="2"><c r="A2"><f t="shared" si="0"/></c></row></sheetData></worksheet>"#
            )
        );
        // 番地は深さ 4 の c から取る（中の c は見ない）
        let xml = r#"<worksheet><sheetData><row r="1"><c r="A1"><is><c r="Z9"/></is><f>C1</f></c></row></sheetData></worksheet>"#;
        let wb = formulas(&[(1, 1, "=B1")]);
        assert_eq!(
            rewrite_formulas(xml, &wb, &crate::new_workbook().unwrap(), (0, 0), &[], &[]).unwrap(),
            xml.replace("<f>C1</f>", "<f>B1</f>")
        );
    }

    fn fixture() -> (Vec<u8>, Package) {
        let p = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/struct_save.xlsx"
        );
        let b = std::fs::read(p).unwrap();
        let pkg = ppew_core::package::open_package_bytes(
            b.clone(),
            &ppew_core::package::Limits::default(),
        )
        .unwrap();
        (b, pkg)
    }

    fn inserted(b: &[u8]) -> Workbook {
        let mut wb = crate::open_xlsx_bytes(b).unwrap();
        wb.apply(crate::Edit::InsertRows {
            sheet: 0,
            at: 3,
            count: 1,
        })
        .unwrap();
        wb
    }

    const CHART: &str = "/xl/charts/chart1.xml";

    fn chart_with(pkg: &Package, f: &str) -> PartChanges {
        let x = String::from_utf8(pkg.read_part(CHART).unwrap()).unwrap();
        let mut changes = PartChanges::new();
        changes.insert(
            CHART.to_string(),
            x.replace("Data!$A$1:$A$5", f).into_bytes(),
        );
        changes
    }

    #[test]
    fn mut_patch_parts_unreadable_chart_refs() {
        let (b, pkg) = fixture();
        let wb = inserted(&b);
        let orig = crate::open_xlsx_bytes(&b).unwrap();
        let map = crate::sheet_save::plan(&pkg, &wb, &mut PartChanges::new(), &mut Vec::new());
        let map = map.unwrap();
        let ops = original_ops(&wb, &map);
        // 読めない参照が動いたシート（Data）を指すなら断る
        let mut d = Displacer::new(&wb.model).unwrap();
        let mut changes = chart_with(&pkg, "SUM(Data!A1");
        let r = patch_parts(
            &pkg,
            &wb,
            &orig,
            &mut d,
            &mut changes,
            &mut Vec::new(),
            &map,
            &ops,
        );
        assert!(
            matches!(r, Err(SaveError::Unsupported(m)) if m.contains("グラフの読めない参照")),
            "{r:?}"
        );
        // 動いたシートを指さない読めない参照はそのまま残す
        let mut changes = chart_with(&pkg, "SUM(A1");
        let names = ["Data".to_string()];
        patch_charts(&pkg, &mut d, &mut changes, &[], &names, &ops, &[]).unwrap();
        assert!(
            String::from_utf8(changes[CHART].clone())
                .unwrap()
                .contains("<c:f>SUM(A1</c:f>")
        );
    }

    #[test]
    fn mut_patch_names_compares_by_scope_and_name() {
        let (b, pkg) = fixture();
        let wb = crate::open_xlsx_bytes(&b).unwrap();
        let orig = crate::open_xlsx_bytes(&b).unwrap();
        // 元と同じなら workbook.xml を書かない
        let mut changes = PartChanges::new();
        patch_names(&pkg, &wb, &orig, &mut changes, &["Data".to_string()]).unwrap();
        assert!(changes.is_empty());
        // 元のブックで読めない名前は、動いたシートを指すときだけ断る
        let blank = crate::new_workbook().unwrap();
        let r = patch_names(&pkg, &wb, &blank, &mut changes, &["Data".to_string()]);
        assert!(matches!(r, Err(SaveError::Unsupported(_))), "{r:?}");
        patch_names(&pkg, &wb, &blank, &mut changes, &["Zzz".to_string()]).unwrap();
        assert!(changes.is_empty());
        // 名前は範囲（シート）と名前の両方で引く（先頭の別の名前に当てない）
        let extra = || ironcalc::base::types::DefinedName {
            name: "Aaa".to_string(),
            formula: "Data!$A$1".to_string(),
            sheet_id: None,
        };
        let (mut wb, mut orig) = (wb, orig);
        wb.model.workbook.defined_names.insert(0, extra());
        orig.model.workbook.defined_names.insert(0, extra());
        for dn in &mut wb.model.workbook.defined_names {
            if dn.name == "Total" {
                dn.formula = "Data!$A$9".to_string();
            }
        }
        patch_names(&pkg, &wb, &orig, &mut changes, &["Data".to_string()]).unwrap();
        let x = String::from_utf8(changes[WORKBOOK].clone()).unwrap();
        assert!(
            x.contains(r#"<definedName name="Total">Data!$A$9</definedName>"#),
            "{x}"
        );
    }
}

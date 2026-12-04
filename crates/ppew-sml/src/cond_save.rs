//! 条件付き書式の保存（SH-M5-1e3）。規則が開いた時と違うシートだけ、シート直下の
//! `<conditionalFormatting>` を書き直す。
//!
//! - 元の XML を IronCalc が読む順（本体の `<cfRule>`、次に extLst の x14 の iconSet・expression。
//!   ironcalc-0.9.1 import/conditional_formatting.rs:419-725）に歩き、開いた時の規則（`cf_open`）に当てる。
//!   IronCalc が飛ばす規則は「読めない規則」として元の文字のまま残す。
//! - 今の規則のうち開いた時と同じ（範囲と中身）ものは元の XML のまま（priority だけ付け直す）。
//!   変えた・消した規則は外し、新しい・変えた規則は後ろに足す。x14 の規則と x14 の id でつながった
//!   データバーを変えた・消したときは断る（extLst の相方を直せないため）。
//! - priority は IronCalc の番号（大きいほど先。D-050）の大きい順に 1 から付け直す。x14 の規則も同じ並び。
//! - 新しい規則の dxf は styles.xml の `<dxfs>` の末尾に足す（元の dxf は残し count を合わせる）。
//!   IronCalc は x14 の `<x14:dxf>` もモデルの dxfs の末尾に積むので、モデルの番号は使わず付け直す。

use crate::Workbook;
use crate::chart_save::{El, children, elements, load};
use crate::save::{SaveError, esc};
use crate::sheet_save::{open_tag, set_attr};
use crate::struct_save::{AFTER_MERGES, apply};
use crate::style_save::{STYLES, color_xml};
use ironcalc::base::cf_types::{
    CfRule, Cfvo, ConditionalFormatting, ValueOperator, icon_set_icons,
};
use ironcalc::base::types::{Color, Dxf};
use ppew_core::package::Package;
use ppew_ooxml::PartChanges;
use std::collections::{BTreeMap, BTreeSet};

fn broken() -> SaveError {
    SaveError::Broken("シートの XML を読めない")
}

const MISREAD: SaveError = SaveError::Unsupported(
    "条件付き書式の読み方がずれているので、条件付き書式の変更を保存できません",
);
const X14: SaveError = SaveError::Unsupported(
    "拡張の形（x14）の条件付き書式（別のシートを指す数式・新しい形のデータバーなど）の変更・削除はまだ保存できません。元に戻すと保存できます",
);

/// 今の規則ごとに、範囲と中身が同じ開いた時の規則の番号（1つずつ使い済みにする）。priority は比べない。
fn matching(open: &[ConditionalFormatting], now: &[ConditionalFormatting]) -> Vec<Option<usize>> {
    let mut used = vec![false; open.len()];
    now.iter()
        .map(|c| {
            let i = (0..open.len())
                .find(|&i| !used[i] && open[i].range == c.range && open[i].cf_rule == c.cf_rule)?;
            used[i] = true;
            Some(i)
        })
        .collect()
}

fn dxf_id(rule: &CfRule) -> Option<u32> {
    match rule {
        CfRule::CellIs { dxf_id, .. }
        | CfRule::Text { dxf_id, .. }
        | CfRule::TimePeriod { dxf_id, .. }
        | CfRule::DuplicateValues { dxf_id, .. }
        | CfRule::UniqueValues { dxf_id, .. }
        | CfRule::Blanks { dxf_id, .. }
        | CfRule::NotBlanks { dxf_id, .. }
        | CfRule::Errors { dxf_id, .. }
        | CfRule::NoErrors { dxf_id, .. }
        | CfRule::AboveAverage { dxf_id, .. }
        | CfRule::BelowAverage { dxf_id, .. }
        | CfRule::Top10 { dxf_id, .. }
        | CfRule::Bottom10 { dxf_id, .. }
        | CfRule::Formula { dxf_id, .. } => Some(*dxf_id),
        _ => None,
    }
}

/// 規則を変えたシートで行・列の挿入削除もしたときは断る。
// shortcut: 挿入削除で今の規則の範囲・式は動くが、開いた時の控え（cf_open）は動かないので、変えていない
// 規則も「変えた」に見える。両方あるシートは断る（1e2 と同じ。控えも動かすようになったら外す）
fn refuse_structure(wb: &Workbook, sheet: u32) -> Result<(), SaveError> {
    match wb.structures().iter().any(|st| st.sheet == sheet) {
        true => Err(SaveError::Unsupported(
            "条件付き書式の変更と行・列の挿入・削除を一緒にはまだ保存できません。どちらかを元に戻すと保存できます",
        )),
        false => Ok(()),
    }
}

/// 規則を変えたシートの新しい規則の dxf を styles.xml の `<dxfs>` に足し、モデルの dxf の番号 → 書く番号を返す。
pub(crate) fn plan_dxfs(
    pkg: &Package,
    wb: &Workbook,
    changes: &mut PartChanges,
    sheets: &BTreeSet<u32>,
) -> Result<BTreeMap<u32, u32>, SaveError> {
    let model = &wb.model.workbook;
    let mut ids = BTreeSet::new();
    for &s in sheets {
        refuse_structure(wb, s)?;
        let Ok(ws) = model.worksheet(s) else { continue };
        let open = wb.cond_open(s);
        let now = &ws.conditional_formatting;
        for (c, m) in now.iter().zip(matching(&open, now)) {
            if let (None, Some(id)) = (m, dxf_id(&c.cf_rule)) {
                ids.insert(id);
            }
        }
    }
    if ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let xml = load(pkg, changes, STYLES)?.ok_or(SaveError::Broken("styles.xml が無い"))?;
    let bad = || SaveError::Broken("styles.xml を読めない");
    let els = elements(xml.as_bytes()).ok_or_else(bad)?;
    let root = els.first().ok_or_else(bad)?;
    let p = root.prefix();
    let pool = children(&els, root).find(|e| e.name() == "dxfs");
    let n_file = pool.map_or(0, |d| children(&els, d).count()) as u32;
    let mut map = BTreeMap::new();
    // 足す dxf の XML（同じものは1つにまとめる）
    let mut new: Vec<String> = Vec::new();
    for id in ids {
        // 足した規則の dxf はいつもモデルの末尾に作られる（ironcalc_base-0.9.1 conditional_formatting.rs:1223）
        if id < n_file {
            return Err(MISREAD);
        }
        let d = dxf_xml(p, model.styles.dxfs.get(id as usize).ok_or(MISREAD)?)?;
        let at = new.iter().position(|x| *x == d).unwrap_or_else(|| {
            new.push(d);
            new.len() - 1
        });
        map.insert(id, n_file + at as u32);
    }
    let add = new.concat();
    let total = n_file as usize + new.len();
    let edit = match pool {
        Some(d) => {
            let mut tag = xml.get(open_tag(d)).ok_or_else(bad)?.to_string();
            if d.attr("count").is_some() {
                tag = set_attr(&tag, "count", &total.to_string());
            }
            if d.inner.start == d.span.end {
                let open = tag.trim_end_matches("/>").trim_end();
                (d.span.clone(), format!("{open}>{add}</{}>", d.qname))
            } else {
                (
                    d.span.start..d.inner.end,
                    format!("{tag}{}{add}", xml.get(d.inner.clone()).ok_or_else(bad)?),
                )
            }
        }
        None => {
            // CT_Stylesheet では dxfs は cellStyles の後、tableStyles・colors・extLst の前
            let at = children(&els, root)
                .find(|e| matches!(e.name(), "tableStyles" | "colors" | "extLst"))
                .map_or(root.inner.end, |e| e.span.start);
            (
                at..at,
                format!("<{p}dxfs count=\"{total}\">{add}</{p}dxfs>"),
            )
        }
    };
    changes.insert(STYLES.to_string(), apply(&xml, vec![edit]).into_bytes());
    Ok(map)
}

/// 新しい `<dxf>`（CT_Dxf の順: font, numFmt, fill, alignment, protection, border）。PPEW が作る dxf は
/// 文字と塗りだけなので、それ以外を持つものは断る。
fn dxf_xml(p: &str, d: &Dxf) -> Result<String, SaveError> {
    if d.border.is_some() || d.num_fmt.is_some() || d.alignment.is_some() {
        return Err(SaveError::Unsupported(
            "罫線・表示形式・配置のある条件付き書式の変更はまだ保存できません",
        ));
    }
    let mut s = format!("<{p}dxf>");
    if let Some(f) = &d.font {
        let flag = |n: &str, v: Option<bool>| match v {
            Some(true) => format!("<{p}{n}/>"),
            Some(false) => format!("<{p}{n} val=\"0\"/>"),
            None => String::new(),
        };
        s.push_str(&format!("<{p}font>"));
        for (n, v) in [("b", f.b), ("i", f.i), ("strike", f.strike), ("u", f.u)] {
            s.push_str(&flag(n, v));
        }
        if let Some(sz) = f.sz {
            s.push_str(&format!("<{p}sz val=\"{sz}\"/>"));
        }
        s.push_str(&color_xml(p, "color", &f.color));
        s.push_str(&format!("</{p}font>"));
    }
    if let Some(f) = &d.fill
        && f.color != Color::None
    {
        // Excel は dxf の塗りを bgColor で、IronCalc は fgColor を先に読むので両方に書く
        s.push_str(&format!(
            "<{p}fill><{p}patternFill patternType=\"solid\">{}{}</{p}patternFill></{p}fill>",
            color_xml(p, "fgColor", &f.color),
            color_xml(p, "bgColor", &f.color)
        ));
    }
    s.push_str(&format!("</{p}dxf>"));
    Ok(s)
}

/// 本体の `<cfRule>` を IronCalc が読むか（読まないものは飛ばされ、モデルに入らない）。
fn ic_reads(els: &[El], r: &El) -> bool {
    let child = |n: &str| children(els, r).find(|c| c.name() == n);
    match r.attr("type") {
        Some("colorScale") => child("colorScale").is_some(),
        Some("dataBar") => child("dataBar").is_some(),
        Some("iconSet") => child("iconSet").is_some_and(|i| {
            let name = i.attr("iconSet").unwrap_or("3TrafficLights1");
            matches!(
                name,
                "3Stars" | "3Rating" | "4Rating" | "4Boxes" | "5Quarters" | "5Boxes" | "5Rating"
            ) || icon_set_icons(name).is_some()
        }),
        Some("timePeriod") => matches!(
            r.attr("timePeriod").unwrap_or(""),
            "yesterday"
                | "today"
                | "tomorrow"
                | "last7Days"
                | "next7Days"
                | "lastWeek"
                | "thisWeek"
                | "nextWeek"
                | "lastMonth"
                | "thisMonth"
                | "nextMonth"
                | "lastYear"
                | "thisYear"
                | "nextYear"
        ),
        Some(t) => matches!(
            t,
            "cellIs"
                | "duplicateValues"
                | "expression"
                | "aboveAverage"
                | "top10"
                | "containsBlanks"
                | "notContainsBlanks"
                | "containsErrors"
                | "notContainsErrors"
                | "containsText"
                | "notContainsText"
                | "beginsWith"
                | "endsWith"
                | "uniqueValues"
        ),
        None => false,
    }
}

/// 規則の種類が `type` の値と合うか（当て方のずれを見つける）。
fn fits(rule: &CfRule, t: &str) -> bool {
    let want: &[&str] = match rule {
        CfRule::CellIs { .. } => &["cellIs"],
        CfRule::Formula { .. } => &["expression"],
        CfRule::DuplicateValues { .. } => &["duplicateValues"],
        CfRule::UniqueValues { .. } => &["uniqueValues"],
        CfRule::AboveAverage { .. } | CfRule::BelowAverage { .. } => &["aboveAverage"],
        CfRule::Top10 { .. } | CfRule::Bottom10 { .. } => &["top10"],
        CfRule::DataBar { .. } => &["dataBar"],
        CfRule::ColorScale { .. } => &["colorScale"],
        CfRule::IconSet { .. } | CfRule::IconRating { .. } => &["iconSet"],
        CfRule::Blanks { .. } => &["containsBlanks"],
        CfRule::NotBlanks { .. } => &["notContainsBlanks"],
        CfRule::Errors { .. } => &["containsErrors"],
        CfRule::NoErrors { .. } => &["notContainsErrors"],
        CfRule::Text { .. } => &["containsText", "notContainsText", "beginsWith", "endsWith"],
        CfRule::TimePeriod { .. } => &["timePeriod"],
    };
    want.contains(&t)
}

/// 元の `<cfRule>` 1つ。
struct Src<'a> {
    el: &'a El,
    /// 当たる開いた時の規則の番号（読めない規則は `None`）。
    open: Option<usize>,
    /// 元の priority（IronCalc と同じく読めなければ 0）。
    q: u32,
    /// 外せない（x14 の規則、x14 の id でつながったデータバー）。
    linked: bool,
}

/// シート直下の `<conditionalFormatting>` を今の規則にする。
pub(crate) fn fix_cond(
    xml: &str,
    wb: &Workbook,
    sheet: u32,
    dxfs: &BTreeMap<u32, u32>,
) -> Result<String, SaveError> {
    refuse_structure(wb, sheet)?;
    let ws = wb.model.workbook.worksheet(sheet).map_err(|_| broken())?;
    let now = &ws.conditional_formatting;
    let open = wb.cond_open(sheet);
    let els = elements(xml.as_bytes()).ok_or_else(broken)?;
    let root = els.first().ok_or_else(broken)?;
    let p = root.prefix();
    let prio = |e: &El| {
        e.attr("priority")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0u32)
    };
    let mut k = 0;
    let mut next = |range: &str, t: &str| -> Result<usize, SaveError> {
        let o = open.get(k).ok_or(MISREAD)?;
        if o.range != range || !fits(&o.cf_rule, t) {
            return Err(MISREAD);
        }
        k += 1;
        Ok(k - 1)
    };
    let groups: Vec<&El> = els
        .iter()
        .filter(|e| e.depth == 2 && e.name() == "conditionalFormatting")
        .collect();
    let mut srcs: Vec<Vec<Src>> = Vec::new();
    for g in &groups {
        let range = g.attr("sqref").unwrap_or("");
        let mut list = Vec::new();
        for r in children(&els, g).filter(|c| c.name() == "cfRule") {
            let read = ic_reads(&els, r);
            let open = match read {
                true => Some(next(range, r.attr("type").unwrap_or(""))?),
                false => None,
            };
            // 新しい形のデータバーは cfRule の extLst の x14:id で extLst の x14:dataBar とつながる
            let linked = read && r.attr("type") == Some("dataBar") && in_ext_lst(&els, r, "id");
            list.push(Src {
                el: r,
                open,
                q: prio(r),
                linked,
            });
        }
        srcs.push(list);
    }
    let mut x14 = Vec::new();
    for g in els.iter().filter(|e| {
        e.depth == 5
            && e.name() == "conditionalFormatting"
            && e.path(&els).get(1) == Some(&"extLst")
    }) {
        let Some(sq) = children(&els, g).find(|c| c.name() == "sqref") else {
            continue;
        };
        let range = xml.get(sq.inner.clone()).ok_or_else(broken)?;
        for r in children(&els, g).filter(|c| c.name() == "cfRule") {
            let t = r.attr("type").unwrap_or("");
            if matches!(t, "expression" | "iconSet") {
                x14.push(Src {
                    el: r,
                    open: Some(next(range, t)?),
                    q: prio(r),
                    linked: true,
                });
            } else if r.attr("priority").is_some() {
                // IronCalc が x14 で読まない種類（別シートを指す cellIs など）も同じ priority の並びにいる。
                // x14 の dataBar は本体の規則の相方で priority を持たない
                x14.push(Src {
                    el: r,
                    open: None,
                    q: prio(r),
                    linked: false,
                });
            }
        }
    }
    if k != open.len() {
        return Err(MISREAD);
    }
    let m = matching(&open, now);
    let mut taken = vec![false; open.len()];
    for i in m.iter().flatten() {
        taken[*i] = true;
    }
    let all = srcs.iter().flatten().chain(&x14);
    if all
        .clone()
        .any(|s| s.linked && s.open.is_some_and(|o| !taken[o]))
    {
        return Err(X14);
    }
    // IronCalc の向きの番号（読めない規則は読み込みと同じく max+1-q に直して混ぜる）
    let max_read = all
        .clone()
        .filter(|s| s.open.is_some())
        .map(|s| s.q)
        .max()
        .unwrap_or(0);
    let unread: Vec<&Src> = all.filter(|s| s.open.is_none()).collect();
    let mut order: Vec<(i64, Option<usize>, usize)> = now
        .iter()
        .enumerate()
        .map(|(i, c)| (i64::from(c.priority), Some(i), 0))
        .chain(
            unread
                .iter()
                .enumerate()
                .map(|(j, s)| (i64::from(max_read) + 1 - i64::from(s.q), None, j)),
        )
        .collect();
    order.sort_by_key(|o| std::cmp::Reverse(o.0));
    let mut now_prio = vec![0; now.len()];
    let mut unread_prio = vec![0; unread.len()];
    for (n, (_, i, j)) in order.iter().enumerate() {
        match i {
            Some(i) => now_prio[*i] = n + 1,
            None => unread_prio[*j] = n + 1,
        }
    }
    // 開いた時の規則の番号 → 今の priority
    let mut open_prio = vec![0; open.len()];
    for (i, o) in m.iter().enumerate() {
        if let Some(o) = o {
            open_prio[*o] = now_prio[i];
        }
    }
    let set_prio = |el: &El, n: usize| -> Result<(std::ops::Range<usize>, String), SaveError> {
        let tag = xml.get(open_tag(el)).ok_or_else(broken)?;
        Ok((open_tag(el), set_attr(tag, "priority", &n.to_string())))
    };
    let mut edits = Vec::new();
    let mut u = 0;
    for (g, list) in groups.iter().zip(&srcs) {
        let mut keep = 0;
        let mut inner = Vec::new();
        for s in list {
            match s.open {
                Some(o) if !taken[o] => inner.push((s.el.span.clone(), String::new())),
                Some(o) => {
                    keep += 1;
                    inner.push(set_prio(s.el, open_prio[o])?);
                }
                None => {
                    keep += 1;
                    inner.push(set_prio(s.el, unread_prio[u])?);
                    u += 1;
                }
            }
        }
        if keep == 0 {
            edits.push((g.span.clone(), String::new()));
        } else {
            edits.extend(inner);
        }
    }
    for s in &x14 {
        let n = match s.open {
            Some(o) => open_prio[o],
            None => {
                u += 1;
                unread_prio[u - 1]
            }
        };
        edits.push(set_prio(s.el, n)?);
    }
    let mut added: Vec<(usize, String)> = Vec::new();
    for (i, c) in now.iter().enumerate() {
        if m[i].is_none() {
            let rule = rule_xml(p, c, now_prio[i], dxfs)?;
            let sqref = esc(&c.range.replace('$', "")).replace('"', "&quot;");
            added.push((
                now_prio[i],
                format!(
                    "<{p}conditionalFormatting sqref=\"{sqref}\">{rule}</{p}conditionalFormatting>"
                ),
            ));
        }
    }
    added.sort();
    let add: String = added.into_iter().map(|a| a.1).collect();
    if !add.is_empty() {
        let at = match groups.last() {
            Some(g) => g.span.end,
            None => {
                // CT_Worksheet では conditionalFormatting は phoneticPr の後、dataValidations などの前
                let after: Vec<&str> = AFTER_MERGES
                    .iter()
                    // mutants: equivalent — `==` にすると after に conditionalFormatting が混ざるだけで、ここはその子が無いときだけ通る
                    .skip_while(|n| **n != "conditionalFormatting")
                    .skip(1)
                    .copied()
                    .collect();
                children(&els, root)
                    .find(|e| after.contains(&e.name()))
                    .map_or(root.inner.end, |e| e.span.start)
            }
        };
        edits.push((at..at, add));
    }
    Ok(apply(xml, edits))
}

fn op_name(op: &ValueOperator) -> &'static str {
    match op {
        ValueOperator::Equal => "equal",
        ValueOperator::NotEqual => "notEqual",
        ValueOperator::GreaterThan => "greaterThan",
        ValueOperator::GreaterThanOrEqual => "greaterThanOrEqual",
        ValueOperator::LessThan => "lessThan",
        ValueOperator::LessThanOrEqual => "lessThanOrEqual",
        ValueOperator::Between => "between",
        ValueOperator::NotBetween => "notBetween",
    }
}

fn cfvo_xml(p: &str, c: &Cfvo) -> String {
    let (t, v) = match c {
        Cfvo::Min => ("min", None),
        Cfvo::Max => ("max", None),
        Cfvo::Number(n) => ("num", Some(n.to_string())),
        Cfvo::Percent(n) => ("percent", Some(n.to_string())),
        Cfvo::Percentile(n) => ("percentile", Some(n.to_string())),
        Cfvo::Formula(f) => ("formula", Some(f.trim_start_matches('=').to_string())),
    };
    match v {
        Some(v) => format!(
            "<{p}cfvo type=\"{t}\" val=\"{}\"/>",
            esc(&v).replace('"', "&quot;")
        ),
        None => format!("<{p}cfvo type=\"{t}\"/>"),
    }
}

/// 新しい・変えた規則1つの `<cfRule>`。PPEW で作れる種類（セルの値・上位下位・データバー・カラースケール・
/// 数式）だけ書く。データバーは x14 の拡張なしで書く（負の値の色・軸は Excel 2007 の形）。
fn rule_xml(
    p: &str,
    cf: &ConditionalFormatting,
    prio: usize,
    dxfs: &BTreeMap<u32, u32>,
) -> Result<String, SaveError> {
    let dxf = |id: &u32| dxfs.get(id).ok_or(MISREAD);
    let stop = |s: &bool| if *s { " stopIfTrue=\"1\"" } else { "" };
    let f = |s: &str| {
        let t = s.trim();
        format!(
            "<{p}formula>{}</{p}formula>",
            esc(t.strip_prefix('=').unwrap_or(t))
        )
    };
    Ok(match &cf.cf_rule {
        CfRule::CellIs {
            operator,
            formula,
            formula2,
            dxf_id,
            stop_if_true,
        } => format!(
            "<{p}cfRule type=\"cellIs\" dxfId=\"{}\" priority=\"{prio}\"{} operator=\"{}\">{}{}</{p}cfRule>",
            dxf(dxf_id)?,
            stop(stop_if_true),
            op_name(operator),
            f(formula),
            formula2.as_deref().map(f).unwrap_or_default()
        ),
        CfRule::Formula {
            formula,
            dxf_id,
            stop_if_true,
        } => format!(
            "<{p}cfRule type=\"expression\" dxfId=\"{}\" priority=\"{prio}\"{}>{}</{p}cfRule>",
            dxf(dxf_id)?,
            stop(stop_if_true),
            f(formula)
        ),
        CfRule::Top10 {
            rank,
            percent,
            dxf_id,
            stop_if_true,
        }
        | CfRule::Bottom10 {
            rank,
            percent,
            dxf_id,
            stop_if_true,
        } => format!(
            "<{p}cfRule type=\"top10\" dxfId=\"{}\" priority=\"{prio}\"{}{}{} rank=\"{rank}\"/>",
            dxf(dxf_id)?,
            stop(stop_if_true),
            if *percent { " percent=\"1\"" } else { "" },
            if matches!(cf.cf_rule, CfRule::Bottom10 { .. }) {
                " bottom=\"1\""
            } else {
                ""
            }
        ),
        CfRule::ColorScale { thresholds } => {
            let cfvos: String = thresholds.iter().map(|t| cfvo_xml(p, &t.cfvo)).collect();
            let colors: String = thresholds
                .iter()
                .map(|t| color_xml(p, "color", &t.color))
                .collect();
            format!(
                "<{p}cfRule type=\"colorScale\" priority=\"{prio}\"><{p}colorScale>{cfvos}{colors}</{p}colorScale></{p}cfRule>"
            )
        }
        CfRule::DataBar {
            min,
            max,
            positive_color,
            show_value,
            ..
        } => format!(
            "<{p}cfRule type=\"dataBar\" priority=\"{prio}\"><{p}dataBar{}>{}{}{}</{p}dataBar></{p}cfRule>",
            if *show_value { "" } else { " showValue=\"0\"" },
            cfvo_xml(p, min.as_ref().unwrap_or(&Cfvo::Min)),
            cfvo_xml(p, max.as_ref().unwrap_or(&Cfvo::Max)),
            color_xml(p, "color", positive_color)
        ),
        _ => {
            return Err(SaveError::Unsupported(
                "この種類の条件付き書式（文字列・日付・アイコンなど）の変更はまだ保存できません。元に戻すと保存できます",
            ));
        }
    })
}

/// `r` の中の `extLst` の中に `name` の要素があるか（子孫を1回だけ流す）。
fn in_ext_lst(els: &[El], r: &El, name: &str) -> bool {
    let mut ext_end = 0;
    for e in r.descendants(els) {
        if e.idx < ext_end && e.name() == name {
            return true;
        }
        if e.name() == "extLst" && e.idx >= ext_end {
            ext_end = e.end;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use ironcalc::base::cf_types::ColorScaleThreshold;
    use ironcalc::base::types::{DxfFont, Fill};

    #[test]
    fn in_ext_lst_only_inside_rule_ext_lst() {
        let x = r#"<w><extLst><id/></extLst><r1><x><id/></x><extLst><y><id/></y></extLst></r1><r2><id/><extLst/><id/></r2></w>"#;
        let els = crate::chart_save::elements(x.as_bytes()).unwrap();
        let at = |n: &str| els.iter().find(|e| e.name() == n).unwrap();
        assert!(in_ext_lst(&els, at("r1"), "id"));
        // 外の extLst・extLst の外の id・閉じた extLst の後の id は数えない
        assert!(!in_ext_lst(&els, at("r2"), "id"));
        assert!(!in_ext_lst(&els, at("r1"), "z"));
    }

    fn cf(rule: CfRule) -> ConditionalFormatting {
        ConditionalFormatting {
            range: "$A$1:B2".into(),
            cf_rule: rule,
            priority: 1,
        }
    }

    #[test]
    fn cond_save_rule_xml_by_kind() {
        let dxfs = BTreeMap::from([(7, 3)]);
        let r = |rule| rule_xml("x:", &cf(rule), 2, &dxfs).unwrap();
        assert_eq!(
            r(CfRule::CellIs {
                operator: ValueOperator::Between,
                formula: "1".into(),
                formula2: Some("\"a<b\"".into()),
                dxf_id: 7,
                stop_if_true: true,
            }),
            r#"<x:cfRule type="cellIs" dxfId="3" priority="2" stopIfTrue="1" operator="between"><x:formula>1</x:formula><x:formula>"a&lt;b"</x:formula></x:cfRule>"#
        );
        assert_eq!(
            r(CfRule::Formula {
                formula: "=A1>0".into(),
                dxf_id: 7,
                stop_if_true: false,
            }),
            r#"<x:cfRule type="expression" dxfId="3" priority="2"><x:formula>A1&gt;0</x:formula></x:cfRule>"#
        );
        assert_eq!(
            r(CfRule::Bottom10 {
                rank: 5,
                percent: true,
                dxf_id: 7,
                stop_if_true: false,
            }),
            r#"<x:cfRule type="top10" dxfId="3" priority="2" percent="1" bottom="1" rank="5"/>"#
        );
        assert_eq!(
            r(CfRule::Top10 {
                rank: 10,
                percent: false,
                dxf_id: 7,
                stop_if_true: false,
            }),
            r#"<x:cfRule type="top10" dxfId="3" priority="2" rank="10"/>"#
        );
        let c = |s: &str| Color::Rgb(s.into());
        assert_eq!(
            r(CfRule::ColorScale {
                thresholds: vec![
                    ColorScaleThreshold {
                        cfvo: Cfvo::Min,
                        color: c("#FFFFFF"),
                    },
                    ColorScaleThreshold {
                        cfvo: Cfvo::Percentile(50.0),
                        color: c("#00ff00"),
                    },
                    ColorScaleThreshold {
                        cfvo: Cfvo::Max,
                        color: c("#FF0000"),
                    },
                ],
            }),
            r#"<x:cfRule type="colorScale" priority="2"><x:colorScale><x:cfvo type="min"/><x:cfvo type="percentile" val="50"/><x:cfvo type="max"/><x:color rgb="FFFFFFFF"/><x:color rgb="FF00FF00"/><x:color rgb="FFFF0000"/></x:colorScale></x:cfRule>"#
        );
        assert_eq!(
            r(CfRule::DataBar {
                min: None,
                max: Some(Cfvo::Number(9.5)),
                positive_color: c("#638EC6"),
                negative_color: c("#FF0000"),
                is_gradient: true,
                show_value: false,
            }),
            r#"<x:cfRule type="dataBar" priority="2"><x:dataBar showValue="0"><x:cfvo type="min"/><x:cfvo type="num" val="9.5"/><x:color rgb="FF638EC6"/></x:dataBar></x:cfRule>"#
        );
        // dxf の対応が無い番号・書けない種類は断る
        assert!(
            rule_xml(
                "",
                &cf(CfRule::Formula {
                    formula: "1".into(),
                    dxf_id: 8,
                    stop_if_true: false
                }),
                1,
                &dxfs
            )
            .is_err()
        );
        assert!(
            rule_xml(
                "",
                &cf(CfRule::DuplicateValues {
                    dxf_id: 7,
                    stop_if_true: false
                }),
                1,
                &dxfs
            )
            .is_err()
        );
    }

    #[test]
    fn cond_save_dxf_xml_follows_ct_dxf() {
        let d = Dxf {
            font: Some(DxfFont {
                b: Some(true),
                i: Some(false),
                u: Some(true),
                color: Color::Rgb("#0000ff".into()),
                ..Default::default()
            }),
            fill: Some(Fill {
                color: Color::Rgb("#FFC7CE".into()),
            }),
            ..Default::default()
        };
        assert_eq!(
            dxf_xml("", &d).unwrap(),
            r#"<dxf><font><b/><i val="0"/><u/><color rgb="FF0000FF"/></font><fill><patternFill patternType="solid"><fgColor rgb="FFFFC7CE"/><bgColor rgb="FFFFC7CE"/></patternFill></fill></dxf>"#
        );
        assert_eq!(dxf_xml("", &Dxf::default()).unwrap(), "<dxf></dxf>");
    }

    #[test]
    fn cond_save_matching_takes_each_once() {
        let a = cf(CfRule::DuplicateValues {
            dxf_id: 0,
            stop_if_true: false,
        });
        let mut b = a.clone();
        b.range = "C1".into();
        let mut a2 = a.clone();
        a2.priority = 9;
        assert_eq!(
            matching(&[a.clone(), b.clone()], &[b, a2.clone(), a2]),
            [Some(1), Some(0), None]
        );
    }

    #[test]
    fn cond_save_in_ext_lst_ignores_other_wrappers() {
        let x = r#"<w><r3><x><id/></x></r3></w>"#;
        let els = crate::chart_save::elements(x.as_bytes()).unwrap();
        let r3 = els.iter().find(|e| e.name() == "r3").unwrap();
        assert!(!in_ext_lst(&els, r3, "id"));
    }

    #[test]
    fn cond_save_dxf_xml_refuses_each_unsupported_part() {
        use ironcalc::base::types::{Alignment, Border, NumFmt};
        let only = [
            Dxf {
                border: Some(Border::default()),
                ..Default::default()
            },
            Dxf {
                num_fmt: Some(NumFmt::default()),
                ..Default::default()
            },
            Dxf {
                alignment: Some(Alignment::default()),
                ..Default::default()
            },
        ];
        for d in only {
            assert!(
                matches!(dxf_xml("", &d), Err(SaveError::Unsupported(_))),
                "{d:?}"
            );
        }
    }

    #[test]
    fn cond_save_ic_reads_icon_sets_by_name() {
        let reads = |x: &str| {
            let els = crate::chart_save::elements(x.as_bytes()).unwrap();
            ic_reads(&els, &els[0])
        };
        // 3Arrows は星・評価の一覧に無く、アイコンの表で読む
        assert!(reads(
            r#"<cfRule type="iconSet"><iconSet iconSet="3Arrows"/></cfRule>"#
        ));
        assert!(!reads(
            r#"<cfRule type="iconSet"><iconSet iconSet="9None"/></cfRule>"#
        ));
    }

    #[test]
    fn cond_save_fits_checks_the_type() {
        let f = CfRule::Formula {
            formula: "1".into(),
            dxf_id: 0,
            stop_if_true: false,
        };
        assert!(fits(&f, "expression"));
        assert!(!fits(&f, "cellIs"));
    }
}

//! 枠の固定・オートフィルター・入力規則の保存（SH-M5-1e）。開いた時と違うシートだけ、シート直下の
//! `<sheetViews>` の `<pane>`・`<autoFilter>`・`<dataValidations>` を書き換える。ほかの要素・属性は元のまま。
//! フィルターで隠した行の `hidden` は layout_save が書く（`patch_layout` で手の非表示と合わせる）。

use crate::Workbook;
use crate::chart_save::{El, children, elements};
use crate::edit::{
    AutoFilter, ErrorStyle, FilterCond, NumberFilter, TextFilter, Validation, ValidationKind,
    ValidationOp, formula_of, parse_auto_filter, parse_validations,
};
use crate::save::{SaveError, col_name, esc};
use crate::sheet_save::{open_tag, set_attr};
use crate::struct_save::{AFTER_MERGES, apply, fmt_range};

fn broken() -> SaveError {
    SaveError::Broken("シートの XML を読めない")
}

/// 属性値に入れる文字（`"` と、読むときに空白に変わる改行・タブも逃がす）。
fn q(s: &str) -> String {
    esc(s)
        .replace('"', "&quot;")
        .replace('\n', "&#10;")
        .replace('\r', "&#13;")
        .replace('\t', "&#9;")
}

/// シート直下の `name` の要素（`customSheetView` の中のものは見ない）。
fn top<'a>(els: &'a [El], name: &str) -> Vec<&'a El> {
    els.iter()
        .filter(|e| e.depth == 2 && e.name() == name)
        .collect()
}

/// 最後に見ていた場所（どれも 0 始まり）: シート・選んだセル・左上に見えているセル。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpeningView {
    pub sheet: u32,
    pub cell: (i32, i32),
    pub top_left: (i32, i32),
}

/// workbook.xml の activeTab と、そのシートの `<sheetView>` を読む（IronCalc はどちらも読み捨てる）。
/// 固定した枠があれば、動く側の区画の選択と左上。読めなければ None（1枚目の A1 で開く）。
pub(crate) fn read_opening(pkg: &ppew_core::package::Package) -> Option<OpeningView> {
    use quick_xml::events::{BytesStart, Event};
    let attr = |e: &BytesStart, k: &str| {
        let a = e.try_get_attribute(k).ok().flatten()?;
        String::from_utf8(a.value.into_owned()).ok()
    };
    let book = pkg.read_xml_part("/xl/workbook.xml").ok()?;
    let mut r = quick_xml::Reader::from_reader(book.as_slice());
    let tab = loop {
        match r.read_event().ok()? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"workbookView" => {
                break attr(&e, "activeTab").map_or(Some(0), |v| v.parse::<usize>().ok())?;
            }
            Event::Eof => return None,
            _ => {}
        }
    };
    // activeTab はグラフシートも数える。開いた本のシートの番号はワークシートだけ。
    let paths = crate::save::book_sheet_paths(pkg).ok()?;
    let path = paths.get(tab)?.as_ref()?;
    let sheet = u32::try_from(paths.iter().take(tab).flatten().count()).ok()?;
    let xml = pkg.read_xml_part(path).ok()?;
    let mut r = quick_xml::Reader::from_reader(xml.as_slice());
    let at = |s: String| crate::struct_save::parse_cell(&s).map(|(r, c)| (r - 1, c - 1));
    let (mut top_left, mut pane, mut cell) = ((0, 0), None, (0, 0));
    loop {
        match r.read_event().ok()? {
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                b"sheetView" => top_left = attr(&e, "topLeftCell").and_then(at).unwrap_or((0, 0)),
                b"pane" => {
                    top_left = attr(&e, "topLeftCell").and_then(at).unwrap_or(top_left);
                    pane = attr(&e, "activePane");
                }
                b"selection" if attr(&e, "pane") == pane => {
                    cell = attr(&e, "activeCell").and_then(at).unwrap_or(cell);
                }
                b"sheetData" => break,
                _ => {}
            },
            Event::End(e) if e.local_name().as_ref() == b"sheetView" => break,
            Event::Eof => break,
            _ => {}
        }
    }
    Some(OpeningView {
        sheet,
        cell,
        top_left,
    })
}

/// `<pane>`（と選んだセル）の中身。固定なしなら空。
fn pane_xml(p: &str, rows: i32, cols: i32) -> String {
    if rows <= 0 && cols <= 0 {
        return String::new();
    }
    let cell = format!("{}{}", col_name(cols.max(0) + 1), rows.max(0) + 1);
    let active = match (rows > 0, cols > 0) {
        (true, true) => "bottomRight",
        (true, false) => "bottomLeft",
        _ => "topRight",
    };
    let mut s = format!("<{p}pane");
    if cols > 0 {
        s.push_str(&format!(" xSplit=\"{cols}\""));
    }
    if rows > 0 {
        s.push_str(&format!(" ySplit=\"{rows}\""));
    }
    s.push_str(&format!(
        " topLeftCell=\"{cell}\" activePane=\"{active}\" state=\"frozen\"/><{p}selection pane=\"{active}\" activeCell=\"{cell}\" sqref=\"{cell}\"/>"
    ));
    s
}

/// `<sheetView>` の `<pane>` を今の枠の固定にする。古い `<pane>` と、区画を指す `<selection pane=…>` は
/// 外す（無くなった区画を指すと Excel が修復する）。区画を指さない `<selection>` は残す。
/// sheetViews・sheetView が2つ以上あるシートは IronCalc が固定なしと読むので、書けずに断る。
pub(crate) fn fix_freeze(xml: &str, wb: &Workbook, sheet: u32) -> Result<String, SaveError> {
    let (rows, cols) = wb.freeze_panes(sheet);
    let els = elements(xml.as_bytes()).ok_or_else(broken)?;
    let root = els.first().ok_or_else(broken)?;
    let views = top(&els, "sheetViews");
    let many = || {
        SaveError::Unsupported(
            "表示の設定（sheetView）が2つ以上あるシートの枠の固定はまだ保存できません",
        )
    };
    let Some(sv) = views.first() else {
        let body = pane_xml(root.prefix(), rows, cols);
        if body.is_empty() {
            return Ok(xml.to_string());
        }
        let p = root.prefix();
        // CT_Worksheet では sheetViews は sheetPr・dimension の後
        let at = children(&els, root)
            .find(|e| !matches!(e.name(), "sheetPr" | "dimension"))
            .map_or(root.inner.end, |e| e.span.start);
        let rep = format!(
            "<{p}sheetViews><{p}sheetView workbookViewId=\"0\">{body}</{p}sheetView></{p}sheetViews>"
        );
        return Ok(apply(xml, vec![(at..at, rep)]));
    };
    if views.len() > 1 {
        return Err(many());
    }
    let list: Vec<&El> = children(&els, sv)
        .filter(|e| e.name() == "sheetView")
        .collect();
    let [v] = list.as_slice() else {
        return Err(many());
    };
    let body = pane_xml(v.prefix(), rows, cols);
    let mut edits: Vec<(std::ops::Range<usize>, String)> = children(&els, v)
        .filter(|e| e.name() == "pane" || (e.name() == "selection" && e.attr("pane").is_some()))
        .map(|e| (e.span.clone(), String::new()))
        .collect();
    if v.inner.start == v.span.end {
        // `<sheetView …/>` は開いて中身を入れる
        if !body.is_empty() {
            let tag = xml.get(v.span.clone()).ok_or_else(broken)?;
            let open = tag.trim_end_matches("/>").trim_end();
            edits.push((v.span.clone(), format!("{open}>{body}</{}>", v.qname)));
        }
    } else {
        // 先頭の子を外すときは、その置き換えに入れる（apply は同じ位置で始まる2つ目を捨てる）
        match edits.iter_mut().find(|e| e.0.start == v.inner.start) {
            Some(e) => e.1 = body,
            None => edits.push((v.inner.start..v.inner.start, body)),
        }
    }
    Ok(apply(xml, edits))
}

/// 列の条件の `<filterColumn>` の中身。
fn cond_xml(p: &str, cond: &FilterCond) -> String {
    let custom = |list: &[(&str, String)], and: bool| {
        let and = if and { " and=\"1\"" } else { "" };
        let items: String = list
            .iter()
            .map(|(op, v)| format!("<{p}customFilter operator=\"{op}\" val=\"{}\"/>", q(v)))
            .collect();
        format!("<{p}customFilters{and}>{items}</{p}customFilters>")
    };
    match cond {
        FilterCond::Values { values, blanks } => {
            let blank = if *blanks { " blank=\"1\"" } else { "" };
            let items: String = values
                .iter()
                .map(|v| format!("<{p}filter val=\"{}\"/>", q(v)))
                .collect();
            format!("<{p}filters{blank}>{items}</{p}filters>")
        }
        FilterCond::Number(n) => {
            let one = |op: &str, x: f64| custom(&[(op, x.to_string())], false);
            match *n {
                NumberFilter::Eq(x) => one("equal", x),
                NumberFilter::Ne(x) => one("notEqual", x),
                NumberFilter::Gt(x) => one("greaterThan", x),
                NumberFilter::Ge(x) => one("greaterThanOrEqual", x),
                NumberFilter::Lt(x) => one("lessThan", x),
                NumberFilter::Le(x) => one("lessThanOrEqual", x),
                NumberFilter::Between(a, b) => custom(
                    &[
                        ("greaterThanOrEqual", a.min(b).to_string()),
                        ("lessThanOrEqual", a.max(b).to_string()),
                    ],
                    true,
                ),
            }
        }
        FilterCond::Text { filter, not } => {
            // `*`・`?`・`~` は Excel では `~` を前に付けると文字そのもの
            let lit = |s: &str| {
                s.chars().fold(String::new(), |mut o, c| {
                    if matches!(c, '*' | '?' | '~') {
                        o.push('~');
                    }
                    o.push(c);
                    o
                })
            };
            let v = match filter {
                TextFilter::Equals(s) => lit(s),
                TextFilter::Contains(s) => format!("*{}*", lit(s)),
                TextFilter::BeginsWith(s) => format!("{}*", lit(s)),
                TextFilter::EndsWith(s) => format!("*{}", lit(s)),
            };
            let op = if *not { "notEqual" } else { "equal" };
            custom(&[(op, v)], false)
        }
    }
}

/// `<autoFilter>` を作る。`keep` は元の要素から残す子（sortState・extLst）。
fn filter_xml(p: &str, f: &AutoFilter, keep: &str) -> String {
    let (r0, c0, r1, c1) = f.range;
    let mut body: String = f
        .columns
        .iter()
        .filter(|(c, _)| (c0..=c1).contains(*c))
        .map(|(c, cond)| {
            format!(
                "<{p}filterColumn colId=\"{}\">{}</{p}filterColumn>",
                c - c0,
                cond_xml(p, cond)
            )
        })
        .collect();
    body.push_str(keep);
    let r = fmt_range((r0, c0, r1, c1));
    if body.is_empty() {
        format!("<{p}autoFilter ref=\"{r}\"/>")
    } else {
        format!("<{p}autoFilter ref=\"{r}\">{body}</{p}autoFilter>")
    }
}

/// シート直下の `<autoFilter>` を今のフィルターにする（無ければ外す・足す）。
/// 元の要素に PPEW が読めない列の条件（色・上位・日付のまとまりなど）があると、残したまま他の列を
/// 変えると隠した行と食い違うので、外す（解除）以外は断る。元の sortState は範囲が同じときだけ、
/// extLst はいつも残す。
pub(crate) fn fix_filter(xml: &str, wb: &Workbook, sheet: u32) -> Result<String, SaveError> {
    let els = elements(xml.as_bytes()).ok_or_else(broken)?;
    let root = els.first().ok_or_else(broken)?;
    let old = top(&els, "autoFilter");
    let old = old.first();
    let Some(f) = wb.auto_filter(sheet) else {
        return Ok(match old {
            Some(o) => apply(xml, vec![(o.span.clone(), String::new())]),
            None => xml.to_string(),
        });
    };
    let mut keep = String::new();
    if let Some(o) = old {
        let text = xml.get(o.span.clone()).ok_or_else(broken)?;
        let read = parse_auto_filter(format!("<worksheet>{text}</worksheet>").as_bytes());
        let cols = children(&els, o)
            .filter(|e| e.name() == "filterColumn")
            .count();
        let same_range = read.as_ref().is_some_and(|r| r.0 == f.range);
        if read.is_none_or(|r| r.1.len() != cols) {
            return Err(SaveError::Unsupported(
                "読めない条件（色・上位など）のあるフィルターの変更はまだ保存できません。元に戻すか、フィルターを解除すると保存できます",
            ));
        }
        for k in children(&els, o) {
            if k.name() == "extLst" || (k.name() == "sortState" && same_range) {
                keep.push_str(xml.get(k.span.clone()).ok_or_else(broken)?);
            }
        }
    }
    let p = old.map_or(root.prefix(), |o| o.prefix());
    let rep = filter_xml(p, f, &keep);
    let at = match old {
        Some(o) => o.span.clone(),
        None => {
            // CT_Worksheet では autoFilter は sortState・dataConsolidate・customSheetViews・mergeCells より前
            let after = |n: &str| {
                matches!(
                    n,
                    "sortState" | "dataConsolidate" | "customSheetViews" | "mergeCells"
                ) || AFTER_MERGES.contains(&n)
            };
            let at = children(&els, root)
                .find(|e| after(e.name()))
                .map_or(root.inner.end, |e| e.span.start);
            at..at
        }
    };
    Ok(apply(xml, vec![(at, rep)]))
}

/// 入力規則1つの `<dataValidation>`（属性は CT_DataValidation の順）。
fn rule_xml(p: &str, v: &Validation) -> String {
    let mut a = String::new();
    let mut put = |k: &str, val: &str| a.push_str(&format!(" {k}=\"{}\"", q(val)));
    let kind = match v.kind {
        ValidationKind::Any => None,
        ValidationKind::List => Some("list"),
        ValidationKind::Whole => Some("whole"),
        ValidationKind::Decimal => Some("decimal"),
        ValidationKind::Date => Some("date"),
        ValidationKind::Time => Some("time"),
        ValidationKind::TextLength => Some("textLength"),
        ValidationKind::Custom => Some("custom"),
    };
    if let Some(k) = kind {
        put("type", k);
    }
    match v.error_style {
        ErrorStyle::Stop => {}
        ErrorStyle::Warning => put("errorStyle", "warning"),
        ErrorStyle::Information => put("errorStyle", "information"),
    }
    let op = match v.op {
        ValidationOp::Between => None,
        ValidationOp::NotBetween => Some("notBetween"),
        ValidationOp::Equal => Some("equal"),
        ValidationOp::NotEqual => Some("notEqual"),
        ValidationOp::GreaterThan => Some("greaterThan"),
        ValidationOp::LessThan => Some("lessThan"),
        ValidationOp::GreaterOrEqual => Some("greaterThanOrEqual"),
        ValidationOp::LessOrEqual => Some("lessThanOrEqual"),
    };
    if v.uses_op()
        && let Some(o) = op
    {
        put("operator", o);
    }
    for (k, on) in [
        ("allowBlank", v.allow_blank),
        // ファイルの showDropDown="1" は「出さない」
        ("showDropDown", !v.in_cell_dropdown),
        ("showInputMessage", v.show_input),
        ("showErrorMessage", v.show_error),
    ] {
        if on {
            put(k, "1");
        }
    }
    for (k, t) in [
        ("errorTitle", &v.error_title),
        ("error", &v.error),
        ("promptTitle", &v.prompt_title),
        ("prompt", &v.prompt),
    ] {
        if !t.is_empty() {
            put(k, t);
        }
    }
    let sqref: Vec<String> = v.ranges.iter().map(|r| fmt_range(*r)).collect();
    put("sqref", &sqref.join(" "));
    let f = |n: u8, val: &str| {
        let t = val.trim();
        // 直書きのリストは数字だけでも文字の並びとして `"…"` で書く
        let x = if v.kind == ValidationKind::List && !t.starts_with('=') {
            format!("\"{}\"", t.replace('"', "\"\""))
        } else {
            formula_of(t, v.kind)
        };
        format!("<{p}formula{n}>{}</{p}formula{n}>", esc(&x))
    };
    let mut body = String::new();
    if v.kind != ValidationKind::Any {
        body.push_str(&f(1, &v.value1));
        if v.uses_op() && v.two() {
            body.push_str(&f(2, &v.value2));
        }
    }
    format!("<{p}dataValidation{a}>{body}</{p}dataValidation>")
}

/// シート直下の `<dataValidations>` を今の入力規則にする。読み直して今の規則と同じものは元の XML ごと
/// （imeMode などを残す）、読めない規則も元の文字のまま残し、新しい・変えた規則を後ろに足す。
/// x14（extLst）の規則は触らない。それを変えた・消したときと、行・列の挿入削除と一緒のときは断る。
pub(crate) fn fix_validations(xml: &str, wb: &Workbook, sheet: u32) -> Result<String, SaveError> {
    let els = elements(xml.as_bytes()).ok_or_else(broken)?;
    let root = els.first().ok_or_else(broken)?;
    let mut want: Vec<Option<&Validation>> = wb.validations(sheet).iter().map(Some).collect();
    // 読めた規則なら、今の規則のうち同じものを1つ使い済みにする（あれば true）。読めなければ None
    let mut take = |raw: &str| {
        let (read, bad) = parse_validations(format!("<worksheet>{raw}</worksheet>").as_bytes());
        match read.first() {
            // mutants: equivalent — 1つの dataValidation の文字を読むと、読めた規則か bad のどちらか1つだけが立つ
            Some(r) if bad == 0 => Some(
                want.iter_mut()
                    .find(|w| **w == Some(r))
                    .is_some_and(|w| w.take().is_some()),
            ),
            _ => None,
        }
    };
    let main = top(&els, "dataValidations");
    let main = main.first();
    // 元の規則のうち残すもの（元の文字）
    let mut kept = Vec::new();
    for el in els.iter().filter(|e| e.name() == "dataValidation") {
        let raw = xml.get(el.span.clone()).ok_or_else(broken)?;
        let found = take(raw);
        if main.is_some_and(|m| children(&els, m).any(|c| c.span == el.span)) {
            if found != Some(false) {
                kept.push(raw);
            }
        } else if found == Some(false) {
            return Err(SaveError::Unsupported(
                "別のシートを指すリストなど拡張の形（x14）の入力規則の変更・削除はまだ保存できません。元に戻すと保存できます",
            ));
        }
    }
    let p = main.map_or(root.prefix(), |m| m.prefix());
    let added: Vec<String> = want.iter().flatten().map(|v| rule_xml(p, v)).collect();
    let n = kept.len() + added.len();
    let body: String = kept.into_iter().map(str::to_string).chain(added).collect();
    let (at, rep) = match main {
        Some(m) if n == 0 => (m.span.clone(), String::new()),
        Some(m) => {
            let tag = xml.get(open_tag(m)).ok_or_else(broken)?;
            let tag = set_attr(tag, "count", &n.to_string());
            let open = tag.trim_end_matches("/>").trim_end_matches('>').trim_end();
            (m.span.clone(), format!("{open}>{body}</{}>", m.qname))
        }
        // mutants: equivalent — 本体が無く n == 0 なのは今の規則が x14 の元の規則と同じときで、並べ替えの操作は無いので保存はここを呼ばない
        None if n == 0 => return Ok(xml.to_string()),
        None => {
            // CT_Worksheet では dataValidations は conditionalFormatting の後、hyperlinks などの前
            let after: Vec<&str> = AFTER_MERGES
                .iter()
                .skip_while(|n| **n != "dataValidations")
                .skip(1)
                .copied()
                .collect();
            let at = children(&els, root)
                .find(|e| after.contains(&e.name()))
                .map_or(root.inner.end, |e| e.span.start);
            let rep = format!("<{p}dataValidations count=\"{n}\">{body}</{p}dataValidations>");
            (at..at, rep)
        }
    };
    Ok(apply(xml, vec![(at, rep)]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn view_save_reads_the_last_viewed_place() {
        use ppew_core::package::{Limits, open_package_bytes};
        let mut wb = crate::new_workbook().unwrap();
        wb.model.add_sheet("S2").unwrap();
        let bytes = crate::save_xlsx_new(&wb).unwrap();
        let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
        let second = crate::save::sheet_paths(&pkg).unwrap().remove(1);
        let mut changes = ppew_ooxml::PartChanges::new();
        let mut edit = |part: &str, from: &str, to: &str| {
            let xml = String::from_utf8(pkg.read_xml_part(part).unwrap()).unwrap();
            let at = xml.find(from).unwrap_or_else(|| panic!("{part}: {xml}"));
            let mut out = xml.clone();
            out.replace_range(at..at + from.len(), to);
            changes.insert(part.into(), out.into_bytes());
        };
        edit("/xl/workbook.xml", "activeTab=\"0\"", "activeTab=\"1\"");
        let xml = String::from_utf8(pkg.read_xml_part(&second).unwrap()).unwrap();
        let from = xml.find("<sheetViews").unwrap();
        let to = xml.find("</sheetViews>").unwrap() + "</sheetViews>".len();
        edit(
            &second,
            &xml[from..to],
            r#"<sheetViews><sheetView workbookViewId="0" topLeftCell="A21"><selection activeCell="C30" sqref="C30"/></sheetView></sheetViews>"#,
        );
        let bytes = ppew_ooxml::save_with_changes_to_vec(&pkg, &changes).unwrap();
        let wb = crate::open_xlsx_bytes(&bytes).unwrap();
        assert_eq!(
            wb.opening_view(),
            Some(OpeningView {
                sheet: 1,
                cell: (29, 2),
                top_left: (20, 0),
            })
        );
    }

    #[test]
    fn view_save_pane_xml_by_case() {
        assert_eq!(pane_xml("", 0, 0), "");
        assert_eq!(
            pane_xml("", 2, 1),
            r#"<pane xSplit="1" ySplit="2" topLeftCell="B3" activePane="bottomRight" state="frozen"/><selection pane="bottomRight" activeCell="B3" sqref="B3"/>"#
        );
        assert_eq!(
            pane_xml("x:", 3, 0),
            r#"<x:pane ySplit="3" topLeftCell="A4" activePane="bottomLeft" state="frozen"/><x:selection pane="bottomLeft" activeCell="A4" sqref="A4"/>"#
        );
        assert_eq!(
            pane_xml("", 0, 27),
            r#"<pane xSplit="27" topLeftCell="AB1" activePane="topRight" state="frozen"/><selection pane="topRight" activeCell="AB1" sqref="AB1"/>"#
        );
    }

    /// 書いたフィルターを読み込みの解析で読み直すと同じ条件になる。
    #[test]
    fn view_save_filter_xml_reads_back() {
        let mut columns = BTreeMap::new();
        columns.insert(
            2,
            FilterCond::Values {
                values: vec!["a\"<&".into(), "B".into()],
                blanks: true,
            },
        );
        columns.insert(3, FilterCond::Number(NumberFilter::Between(5.0, 2.5)));
        columns.insert(4, FilterCond::Number(NumberFilter::Ge(-1.5)));
        columns.insert(
            5,
            FilterCond::Text {
                filter: TextFilter::Contains("ab".into()),
                not: true,
            },
        );
        columns.insert(
            6,
            FilterCond::Text {
                filter: TextFilter::EndsWith("z".into()),
                not: false,
            },
        );
        let f = AutoFilter {
            range: (2, 2, 9, 6),
            columns: columns.clone(),
            hidden: BTreeSet::new(),
        };
        let x = filter_xml("", &f, "");
        assert!(
            x.starts_with(r#"<autoFilter ref="B2:F9"><filterColumn colId="0">"#),
            "{x}"
        );
        let (rg, cols, any) =
            parse_auto_filter(format!("<worksheet>{x}</worksheet>").as_bytes()).unwrap();
        assert_eq!(rg, (2, 2, 9, 6));
        assert!(any);
        let mut want = columns;
        want.insert(3, FilterCond::Number(NumberFilter::Between(2.5, 5.0)));
        assert_eq!(cols, want);
        // 条件なしは空要素、範囲の外の列は書かない
        let bare = AutoFilter {
            range: (1, 1, 3, 2),
            columns: BTreeMap::from([(7, FilterCond::Number(NumberFilter::Eq(1.0)))]),
            hidden: BTreeSet::new(),
        };
        assert_eq!(filter_xml("", &bare, ""), r#"<autoFilter ref="A1:B3"/>"#);
    }

    /// 書いた入力規則を読み込みの解析で読み直すと同じ規則になる（種類・比べ方・印・文の逃がし）。
    #[test]
    fn view_save_rule_xml_reads_back() {
        use ValidationKind as K;
        use ValidationOp as O;
        let ops = [
            O::Between,
            O::NotBetween,
            O::Equal,
            O::NotEqual,
            O::GreaterThan,
            O::LessThan,
            O::GreaterOrEqual,
            O::LessOrEqual,
        ];
        let styles = [
            ErrorStyle::Stop,
            ErrorStyle::Warning,
            ErrorStyle::Information,
        ];
        let mut all = Vec::new();
        for (i, kind) in [
            K::Any,
            K::List,
            K::Whole,
            K::Decimal,
            K::Date,
            K::Time,
            K::TextLength,
            K::Custom,
        ]
        .into_iter()
        .enumerate()
        {
            for (j, op) in ops.into_iter().enumerate() {
                let mut v = Validation::new(vec![(1, 1, 2, 3), (5, 5, 5, 5)], kind);
                let uses = !matches!(kind, K::Any | K::List | K::Custom);
                if uses {
                    v.op = op;
                }
                v.value1 = match kind {
                    K::Any => String::new(),
                    K::List if j % 2 == 0 => "a,\"b\" & <c>,7".into(),
                    K::List => "=$A$1:$A$4".into(),
                    K::Custom => "=AND(A1>0,A1<\"x\")".into(),
                    _ => "5".into(),
                };
                if uses && v.two() {
                    v.value2 = "=$B$1".into();
                }
                v.allow_blank = j % 2 == 0;
                v.in_cell_dropdown = j % 3 != 0;
                v.show_input = i % 2 == 0;
                v.show_error = j % 4 != 0;
                v.error_style = styles[(i + j) % 3];
                v.prompt_title = "題\"<&".into();
                v.prompt = "一行目\n二行目\tタブ\r".into();
                v.error_title = if j == 0 { String::new() } else { "E".into() };
                v.error = "'あ'".into();
                all.push(v);
            }
        }
        let xml: String = all.iter().map(|v| rule_xml("x:", v)).collect();
        let (back, bad) = parse_validations(format!("<worksheet>{xml}</worksheet>").as_bytes());
        assert_eq!(bad, 0);
        assert_eq!(back, all);
        // 既定の規則は属性を書かない
        assert_eq!(
            rule_xml("", &Validation::new(vec![(1, 1, 1, 1)], K::Any)),
            r#"<dataValidation allowBlank="1" showInputMessage="1" showErrorMessage="1" sqref="A1"></dataValidation>"#
        );
        let mut d = Validation::new(vec![(1, 1, 1, 1)], K::Date);
        (d.value1, d.value2, d.op) = ("2026/1/31".into(), "9:30".into(), O::NotBetween);
        assert_eq!(
            rule_xml("", &d),
            r#"<dataValidation type="date" operator="notBetween" allowBlank="1" showInputMessage="1" showErrorMessage="1" sqref="A1"><formula1>DATE(2026,1,31)</formula1><formula2>"9:30"</formula2></dataValidation>"#
        );
    }

    #[test]
    fn view_save_text_wildcards_are_escaped() {
        let c = FilterCond::Text {
            filter: TextFilter::BeginsWith("a*?~".into()),
            not: false,
        };
        assert_eq!(
            cond_xml("", &c),
            r#"<customFilters><customFilter operator="equal" val="a~*~?~~*"/></customFilters>"#
        );
    }

    #[test]
    fn view_save_list_values_quote_only_literals() {
        let list = |v: &str| {
            let mut d = Validation::new(vec![(1, 1, 1, 1)], ValidationKind::List);
            d.value1 = v.into();
            rule_xml("", &d)
        };
        // 数字だけの直書きのリストも文字の並び、`=` で始まる参照は式のまま
        assert!(
            list("7").ends_with(r#"<formula1>"7"</formula1></dataValidation>"#),
            "{}",
            list("7")
        );
        assert!(
            list("=$A$1:$A$4").ends_with("<formula1>$A$1:$A$4</formula1></dataValidation>"),
            "{}",
            list("=$A$1:$A$4")
        );
    }
}

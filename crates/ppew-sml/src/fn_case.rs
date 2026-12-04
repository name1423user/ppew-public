//! IronCalc は知らない関数名（`NamedFunctionKind`）を小文字で文字にする（ironcalc_base-0.9.1
//! expressions/parser/stringify.rs:918）。数式バーと保存の `<f>` では元の綴りに戻す（SH-M5-5u3b）。

use crate::{MISSING_FUNCTIONS, WEB_FUNCTIONS};
use ironcalc::base::expressions::parser::Node;

const PREFIXES: [&str; 2] = ["_xlfn.", "_xlws."];
/// MISSING_FUNCTIONS のうち、ファイルの中では `_xlfn.` を付ける関数（Excel 2010 以降。付けないと
/// Excel が `#NAME?` にする。MS-XLSX 2.2.2 の future function の一覧）。
const FUTURE: [&str; 1] = ["AGGREGATE"];

/// IronCalc は昔からある CEILING も `_xlfn.CEILING` と書く（ironcalc_base-0.9.1 functions/mod.rs:2200）が、
/// MS-XLSX 2.2.2 の future function にあるのは CEILING.MATH・CEILING.PRECISE・ECMA.CEILING・ISO.CEILING
/// だけ。保存の形からは外す。
const NOT_FUTURE: &str = "CEILING";

/// IronCalc の書き出しが Excel の形と違う関数（CEILING）を含むか。
pub(crate) fn has_legacy_prefixed(node: &Node) -> bool {
    let mut hit = false;
    let mut n = node.clone();
    crate::edit::walk_ranges(&mut n, &mut |x| {
        if let Node::FunctionKind { kind, .. } = x {
            hit |= kind.to_xlsx_string() == format!("_xlfn.{NOT_FUTURE}");
        }
        false
    });
    hit
}

/// 式の木に出てくる、IronCalc が知らない関数の名前（読み込み・入力の時の綴り）。
pub(crate) fn fn_names(node: &Node) -> Vec<String> {
    let mut out = Vec::new();
    let mut n = node.clone();
    crate::edit::walk_ranges(&mut n, &mut |x| {
        if let Node::NamedFunctionKind { name, .. } = x {
            out.push(name.clone());
        }
        false
    });
    out
}

/// `f`（IronCalc が文字にした式）の中の、小文字にされた関数名を戻す。Excel の関数（MISSING_FUNCTIONS・
/// WEB_FUNCTIONS）は大文字にし、`save` なら `_xlfn.` を付ける（画面では外す）。それ以外は `names`
/// （式の木の綴り）に大文字小文字を無視して一致すれば、その綴りにする。
///
/// shortcut: ユーザー定義の関数（VBA）の綴りは、IronCalc の行・列の挿入やコピーで式を読み直すと木からも
/// 消える（小文字のまま）。Excel は大文字小文字を区別しないので値は変わらない。綴りを控える必要が出たら足す。
pub(crate) fn restore(f: &str, names: impl FnOnce() -> Vec<String>, save: bool) -> String {
    let mut names = Some(names);
    let mut known: Vec<String> = Vec::new();
    let mut out = String::with_capacity(f.len());
    let (mut dq, mut sq, mut br) = (false, false, 0u32);
    let mut start: Option<usize> = None;
    for (i, c) in f.char_indices() {
        let word = c.is_alphanumeric() || c == '_' || c == '.';
        if word && !dq && !sq && br == 0 {
            start.get_or_insert(i);
            continue;
        }
        if let Some(s) = start.take() {
            let w = &f[s..i];
            let fixed = (c == '(' && w.chars().any(char::is_lowercase))
                .then(|| fix(w, &mut names, &mut known, save))
                .flatten();
            out.push_str(fixed.as_deref().unwrap_or(w));
        }
        match c {
            '"' if !sq => dq = !dq,
            '\'' if !dq => sq = !sq,
            '[' if !dq && !sq => br += 1,
            ']' if !dq && !sq => br = br.saturating_sub(1),
            _ => {}
        }
        out.push(c);
    }
    if let Some(s) = start {
        out.push_str(&f[s..]);
    }
    out
}

/// 1つの関数名 `w` の直し。直さないなら None。
fn fix(
    w: &str,
    names: &mut Option<impl FnOnce() -> Vec<String>>,
    known: &mut Vec<String>,
    save: bool,
) -> Option<String> {
    let mut core = w;
    while let Some(p) = PREFIXES.iter().find(|p| {
        core.get(..p.len())
            .is_some_and(|h| h.eq_ignore_ascii_case(p))
    }) {
        core = &core[p.len()..];
    }
    let pre = &w[..w.len() - core.len()];
    let up = core.to_ascii_uppercase();
    if save && up == NOT_FUTURE && pre.eq_ignore_ascii_case("_xlfn.") {
        return Some(up);
    }
    if MISSING_FUNCTIONS.contains(&up.as_str()) || WEB_FUNCTIONS.contains(&up.as_str()) {
        return Some(
            match (save, pre.is_empty() && FUTURE.contains(&up.as_str())) {
                (false, _) => up,
                (true, true) => format!("_xlfn.{up}"),
                (true, false) => format!("{}{up}", pre.to_ascii_lowercase()),
            },
        );
    }
    if let Some(get) = names.take() {
        *known = get();
    }
    let low = w.to_lowercase();
    known.iter().find(|n| n.to_lowercase() == low).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> Vec<String> {
        Vec::new()
    }

    #[test]
    fn functions_case_restore_rules() {
        let r = |f: &str, save| restore(f, none, save);
        assert_eq!(r("aggregate(9,6,A1:A1)", false), "AGGREGATE(9,6,A1:A1)");
        assert_eq!(
            r("aggregate(9,6,A1:A1)", true),
            "_xlfn.AGGREGATE(9,6,A1:A1)"
        );
        assert_eq!(r("_xlfn.aggregate(9,6,A1)", false), "AGGREGATE(9,6,A1)");
        assert_eq!(
            r("_xlfn.aggregate(9,6,A1)", true),
            "_xlfn.AGGREGATE(9,6,A1)"
        );
        // 昔からある CEILING の `_xlfn.` は保存で外す（CEILING.MATH などは残す）
        assert_eq!(
            r("_xlfn.CEILING(1)+_xlfn.CEILING.MATH(1)", true),
            "CEILING(1)+_xlfn.CEILING.MATH(1)"
        );
        assert_eq!(r("_xlfn.CEILING(1)", false), "_xlfn.CEILING(1)");
        // 付けない関数は prefix なし
        assert_eq!(r("SUM(jis(\"a\"),1)", true), "SUM(JIS(\"a\"),1)");
        assert_eq!(r("webservice(\"x\")", true), "WEBSERVICE(\"x\")");
        // 文字列・引用したシート名・構造化参照の中は触らない
        assert_eq!(
            r("\"aggregate(\"&'jis(x'!A1&T[jis(]&jis(1)", false),
            "\"aggregate(\"&'jis(x'!A1&T[jis(]&JIS(1)"
        );
        // 知らない名前・括弧の続かない名前・名前の一部は触らない
        assert_eq!(r("foo(1)+x.jis(1)+jis", false), "foo(1)+x.jis(1)+jis");
        assert_eq!(r("aggregate", false), "aggregate");
        assert_eq!(r("a日本語x(1)+_xlfn.é(1)", true), "a日本語x(1)+_xlfn.é(1)");
        // 木の綴り（ユーザー定義の関数）
        let names = || vec!["MyUdf".to_string()];
        assert_eq!(restore("myudf(A1)+f(2)", names, true), "MyUdf(A1)+f(2)");
        // 大文字は木を引かない
        let panics = || -> Vec<String> { panic!("引かない") };
        assert_eq!(restore("SUM(A1)+'x'!B2", panics, true), "SUM(A1)+'x'!B2");
    }

    /// SH-M5-1m-h: 文字列・引用したシート名・構造化参照の中の記号は、外の状態を変えない。
    #[test]
    fn functions_case_restore_quotes_and_brackets_nest_correctly() {
        let r = |f: &str| restore(f, none, false);
        // シート名の中の `"`、文字列の中の `'`・`[` は数えない
        assert_eq!(r("'a\"b'!A1+jis(1)"), "'a\"b'!A1+JIS(1)");
        assert_eq!(r("\"it's\"&jis(1)"), "\"it's\"&JIS(1)");
        assert_eq!(r("\"[\"&jis(1)"), "\"[\"&JIS(1)");
        assert_eq!(r("'[x'!A1&jis(1)"), "'[x'!A1&JIS(1)");
        // 構造化参照の中の文字列の `]` で括弧を閉じない
        assert_eq!(r("T[\"]\"jis(1)]"), "T[\"]\"jis(1)]");
    }

    /// SH-M5-1m-h: 保存で `_xlfn.` を外す CEILING を含む式だけを見つける。
    #[test]
    fn functions_case_legacy_prefixed_is_only_ceiling() {
        let mut wb = crate::tests::blank();
        let hit = |wb: &crate::Workbook| {
            wb.model
                .parsed_formulas
                .iter()
                .flatten()
                .any(|(n, _)| has_legacy_prefixed(n))
        };
        wb.set_input(0, 1, 1, "=CEILING.MATH(2.5)+SUM(1)").unwrap();
        assert!(!hit(&wb));
        wb.set_input(0, 2, 1, "=1+CEILING(2.5,1)").unwrap();
        assert!(hit(&wb));
    }
}

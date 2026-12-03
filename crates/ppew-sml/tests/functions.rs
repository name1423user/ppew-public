//! SH-M2-7a: 主要7分類の関数のうち IronCalc 0.9.1 に無いものを実際に評価して確かめる。
//! 一覧は Excel の主要な関数（記憶で書いた候補。要確認）。表は docs/sheets/MISSING_FUNCTIONS.md。
//! 「無い」が変わる（IronCalc を上げた・関数を足した）と落ちるので、表と MISSING を直す。

use ppew_sml::open_xlsx_bytes;

const CANDIDATES: &[(&str, &str)] = &[
    (
        "数学",
        "ABS ACOS ACOSH ASIN ASINH ATAN ATAN2 ATANH CEILING CEILING.MATH COMBIN COS COSH DEGREES EVEN EXP FACT FACTDOUBLE FLOOR FLOOR.MATH GCD INT LCM LN LOG LOG10 MDETERM MINVERSE MMULT MOD MROUND MULTINOMIAL ODD PI POWER PRODUCT QUOTIENT RADIANS RAND RANDBETWEEN ROMAN ROUND ROUNDDOWN ROUNDUP SIGN SIN SINH SQRT SQRTPI SUBTOTAL SUM SUMIF SUMIFS SUMPRODUCT SUMSQ SUMX2MY2 SUMX2PY2 SUMXMY2 TAN TANH TRUNC AGGREGATE ARABIC BASE DECIMAL PERMUT SEC CSC COT SERIESSUM RANDARRAY",
    ),
    (
        "統計",
        "AVERAGE AVERAGEA AVERAGEIF AVERAGEIFS COUNT COUNTA COUNTBLANK COUNTIF COUNTIFS MAX MAXA MAXIFS MIN MINA MINIFS MEDIAN MODE MODE.SNGL MODE.MULT STDEV STDEV.S STDEV.P STDEVA STDEVP VAR VAR.S VAR.P VARA VARP LARGE SMALL RANK RANK.EQ RANK.AVG PERCENTILE PERCENTILE.INC PERCENTILE.EXC QUARTILE QUARTILE.INC QUARTILE.EXC PERCENTRANK CORREL COVAR COVARIANCE.P COVARIANCE.S FORECAST FORECAST.LINEAR SLOPE INTERCEPT RSQ STEYX TREND GROWTH LINEST LOGEST FREQUENCY GEOMEAN HARMEAN TRIMMEAN DEVSQ AVEDEV KURT SKEW NORM.DIST NORM.INV NORM.S.DIST NORM.S.INV NORMDIST NORMINV BINOM.DIST POISSON.DIST EXPON.DIST T.DIST T.INV T.TEST CHISQ.DIST CHISQ.TEST F.DIST F.TEST CONFIDENCE.NORM CONFIDENCE.T Z.TEST GAUSS PHI FISHER FISHERINV STANDARDIZE PROB",
    ),
    (
        "論理",
        "IF IFS AND OR NOT XOR IFERROR IFNA SWITCH TRUE FALSE LET LAMBDA MAP REDUCE SCAN BYROW BYCOL MAKEARRAY",
    ),
    (
        "文字列",
        "CHAR CLEAN CODE CONCAT CONCATENATE EXACT FIND FIXED LEFT LEN LOWER MID NUMBERVALUE PROPER REPLACE REPT RIGHT SEARCH SUBSTITUTE T TEXT TEXTJOIN TRIM UPPER VALUE UNICHAR UNICODE DOLLAR TEXTBEFORE TEXTAFTER TEXTSPLIT VALUETOTEXT ARRAYTOTEXT LEFTB RIGHTB MIDB LENB FINDB SEARCHB REPLACEB ASC JIS PHONETIC BAHTTEXT",
    ),
    (
        "日付と時刻",
        "DATE DATEDIF DATEVALUE DAY DAYS DAYS360 EDATE EOMONTH HOUR ISOWEEKNUM MINUTE MONTH NETWORKDAYS NETWORKDAYS.INTL NOW SECOND TIME TIMEVALUE TODAY WEEKDAY WEEKNUM WORKDAY WORKDAY.INTL YEAR YEARFRAC",
    ),
    (
        "検索と行列",
        "ADDRESS AREAS CHOOSE CHOOSECOLS CHOOSEROWS COLUMN COLUMNS DROP EXPAND FORMULATEXT HLOOKUP HSTACK HYPERLINK INDEX INDIRECT LOOKUP MATCH OFFSET ROW ROWS TAKE TOCOL TOROW TRANSPOSE VLOOKUP VSTACK WRAPCOLS WRAPROWS XLOOKUP XMATCH GETPIVOTDATA RTD",
    ),
    (
        "配列",
        "FILTER SORT SORTBY UNIQUE SEQUENCE RANDARRAY TRANSPOSE MMULT MUNIT",
    ),
];

/// 無いと確かめた関数（`#NAME?`）。分類ごと。
const MISSING: &[(&str, &[&str])] = &[
    ("数学", &["AGGREGATE"]),
    ("統計", &[]),
    ("論理", &[]),
    ("文字列", &["JIS", "PHONETIC", "BAHTTEXT"]),
    ("日付と時刻", &[]),
    ("検索と行列", &["GETPIVOTDATA", "RTD"]),
    ("配列", &[]),
];

/// 無い=None、名前だけある（未実装）=Some(true)、ある=Some(false)。
fn status(wb: &mut ppew_sml::Workbook, name: &str) -> Option<bool> {
    wb.set_input(0, 1, 1, &format!("={name}()")).ok()?;
    match wb.cell_text(0, 1, 1) {
        e if e.contains("NAME") => None,
        e if e.contains("IMPL") => Some(true),
        _ => Some(false),
    }
}

#[test]
fn missing_functions_match_the_table() {
    let bytes = std::fs::read(format!(
        "{}/../../tests/fixtures/calc_basic.xlsx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut wb = open_xlsx_bytes(&bytes).unwrap();
    // 検出器自体の確認: 無い名前は無いと判定し、SUM はあると判定する。
    assert_eq!(status(&mut wb, "NO_SUCH_FUNCTION_X"), None);
    assert_eq!(status(&mut wb, "SUM"), Some(false));
    for (cat, names) in CANDIDATES {
        let mut missing = vec![];
        for f in names.split(' ') {
            match status(&mut wb, f) {
                None => missing.push(f),
                Some(true) => panic!("{f}: 名前だけある（未実装）。表に「未実装」欄を足す"),
                Some(false) => {}
            }
        }
        let want = MISSING.iter().find(|(c, _)| c == cat).map(|(_, m)| *m);
        assert_eq!(Some(missing.as_slice()), want, "{cat}");
    }
}

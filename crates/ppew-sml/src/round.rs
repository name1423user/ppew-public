//! 表示の丸めを Excel に合わせる（SH-M3-4a2）。IronCalc 0.9.1 の `format_number` は小数桁で
//! 偶数への丸め（1234.5 → 1,234）をするので、固定小数の書式だけ先に Excel と同じ丸め
//! （有効数字15桁にしてから、書式の小数桁で 0 から遠い方へ四捨五入）をしてから渡す。
//! 負のセクションが無い書式の負の符号も自前で付ける（SH-M3-4a3）。

use ironcalc::base::formatter::format::format_number;
use ironcalc::base::formatter::parser::{ParsePart, Parser, TextToken};
use ironcalc::base::locale::Locale;

/// 書式 `fmt` での数値の表示（Excel と同じ丸めと符号）。
pub(crate) fn format_text(v: f64, fmt: &str, locale: &Locale) -> String {
    // 負のセクションが無い数値の書式は、絶対値で書式化して先頭に `-` を付ける。IronCalc は
    // `値 < -10^-小数桁` で負を判定し、-1 単位ちょうど（-1 を `0` で 1）や 0 に丸まる値で符号を
    // 落とす。Excel は通貨などのリテラルより前に付け（-¥1,235）、0 に丸まる値も -0.00 と出す。
    let (sign, x) = if v < 0.0 && single_number_section(fmt) {
        ("-", -v)
    } else {
        ("", v)
    };
    let f = format_number(round_for_format(x, fmt), fmt, locale);
    // 読めない書式は「#VALUE!」にせず、数そのものを見せる（値は無事なので、エラーに見せない）
    if f.error.is_some() {
        return format_number(v, "general", locale).text;
    }
    format!("{sign}{}", f.text)
}

/// セクションが1つで、それが数値の書式（標準・日付ではない）か。
fn single_number_section(fmt: &str) -> bool {
    let mut parser = Parser::new(fmt);
    parser.parse();
    matches!(parser.parts.as_slice(), [ParsePart::Number(_)])
}

/// 書式 `fmt` で表示する前に `v` を Excel と同じに丸めた値。丸めが要らない書式
/// （標準・日付・指数・分数・書式の誤り）と非有限の値は `v` のまま。
pub(crate) fn round_for_format(v: f64, fmt: &str) -> f64 {
    if !v.is_finite() {
        return v;
    }
    let mut parser = Parser::new(fmt);
    parser.parse();
    // セクションの選び方は IronCalc の format_number と同じ（条件 [>100] は IronCalc も見ない）。
    let idx = match parser.parts.len() {
        // mutants: equivalent — `<` を `<=` にして増えるのは v == 0 だけで、0 はどのセクションでも丸めが 0 になり元の v を返す
        2 if v < 0.0 => 1,
        // mutants: equivalent — `<` を `<=` にしたときだけ。上と同じく v == 0 は元の v を返す
        3 | 4 if v < 0.0 => 1,
        // mutants: equivalent — 常に偽にしたときだけ。v == 0 がセクション 0 に行っても元の v を返す
        3 | 4 if v == 0.0 => 2,
        1..=4 => 0,
        _ => return v,
    };
    let Some(ParsePart::Number(p)) = parser.parts.get(idx) else {
        return v;
    };
    let is_fraction = p
        .tokens
        .iter()
        .any(|t| matches!(t, TextToken::Literal('/')));
    if p.is_scientific || is_fraction {
        return v;
    }
    // `%` と末尾の `,` は値を掛け割りせず、丸める桁をずらす（掛け算の誤差を入れない）。
    let dec = p.precision + 2 * p.percent - 3 * p.comma;
    let r = round_half_away(v, dec);
    // 0 になる丸めは IronCalc の丸めと同じ結果なので元の値を渡す（0 のセクションに移さない）。
    if r == 0.0 { v } else { r }
}

/// 有効数字15桁にしてから、小数 `dec` 桁（負なら十の位などで）で 0 から遠い方へ四捨五入する。
/// 10 進の数字の列で丸める（`v * 10^dec` の誤差で 1.005 → 1.00 にならないように）。
fn round_half_away(v: f64, dec: i32) -> f64 {
    let s = format!("{:.14e}", v.abs());
    let Some((mant, exp)) = s.split_once('e') else {
        return v;
    };
    let Ok(exp) = exp.parse::<i32>() else {
        return v;
    };
    let digits: Vec<u8> = mant.bytes().filter(u8::is_ascii_digit).collect();
    // 残す桁の数（先頭の桁は 10^exp の位）。
    let keep = exp + 1 + dec;
    let n = digits.len() as i32;
    let (kept, up) = if keep >= n {
        (digits.as_slice(), false)
    } else if keep < 0 {
        return 0.0;
    } else {
        let k = keep as usize;
        (&digits[..k], digits.get(k).is_some_and(|d| *d >= b'5'))
    };
    let mut m: u64 = kept.iter().fold(0, |a, d| a * 10 + u64::from(d - b'0'));
    if up {
        m += 1;
    }
    let scale = exp + 1 - kept.len() as i32;
    let Ok(r) = format!("{m}e{scale}").parse::<f64>() else {
        return v;
    };
    // mutants: equivalent — v == 0 は r == 0 で、-0.0 == 0.0 なので round_for_format が元の v を返す
    if v < 0.0 { -r } else { r }
}

#[cfg(test)]
mod tests {
    use super::round_for_format;
    use crate::Value;
    use crate::tests::blank;
    use ironcalc::base::formatter::format::format_number;
    use ironcalc::base::locale::get_locale;

    /// IronCalc だけで書式化した表示（丸めを足す前の値）。
    fn raw(v: f64, fmt: &str) -> String {
        let Ok(l) = get_locale("en") else {
            panic!("en locale");
        };
        format_number(v, fmt, l).text
    }

    /// セルに値と書式を入れて画面の表示を得る。
    fn shown(input: &str, fmt: &str) -> String {
        let mut wb = blank();
        wb.set_input(0, 1, 1, input).unwrap();
        let mut st = wb.model.get_style_for_cell(0, 1, 1).unwrap();
        st.num_fmt = fmt.to_string();
        wb.model.set_cell_style(0, 1, 1, &st).unwrap();
        wb.cell_text(0, 1, 1)
    }

    const YEN: &str = "\"¥\"#,##0";

    #[test]
    fn number_format_ironcalc_baseline_rounds_half_to_even() {
        assert_eq!(raw(1234.5, YEN), "¥1,234");
        assert_eq!(raw(-1234.0, YEN), "-¥1,234");
        assert_eq!(raw(2.675, "0.00"), "2.67");
        assert_eq!(raw(0.5, "0"), "1"); // 整数部が 0 のときは丸めがずれない
    }

    #[test]
    fn number_format_rounds_half_away_from_zero() {
        assert_eq!(shown("1234.5", YEN), "¥1,235");
        assert_eq!(shown("-1234.5", YEN), "-¥1,235");
        assert_eq!(shown("2.675", "0.00"), "2.68");
        assert_eq!(shown("1.005", "0.00"), "1.01");
        assert_eq!(shown("0.5", "0"), "1");
        assert_eq!(shown("-1.5", "0"), "-2");
        assert_eq!(shown("-0.015", "0.00"), "-0.02");
        assert_eq!(shown("0.4", "0"), "0");
        assert_eq!(shown("2.5", "#,##0"), "3");
        assert_eq!(shown("1234.5", crate::NUM_FMT_NUMBER), "1,234.50");
    }

    #[test]
    fn number_format_negative_keeps_sign() {
        // IronCalc だけでは -1 単位ちょうどで符号が落ちる。
        assert_eq!(raw(-1.0, "0"), "1");
        assert_eq!(shown("-1", "0"), "-1");
        assert_eq!(shown("-0.5", "0"), "-1");
        assert_eq!(shown("-0.005", "0.00"), "-0.01");
        assert_eq!(shown("-0.012", "0.00"), "-0.01");
        assert_eq!(shown("-1234.5", YEN), "-¥1,235");
        assert_eq!(shown("-1", "0%"), "-100%");
        assert_eq!(shown("-0.0012", "0.0%"), "-0.1%");
        assert_eq!(shown("-10", "0E+00"), "-1E+01");
        // 0 に丸まる負の数は Excel と同じく -0.00。
        assert_eq!(shown("-0.004", "0.00"), "-0.00");
        // 負のセクションがある書式はそのセクションの見た目のまま。
        assert_eq!(shown("-2.5", "0.00;(0)"), "(3)");
        assert_eq!(shown("-1", "0;[Red]-0"), "-1");
        assert_eq!(shown("-0.004", "0.00;(0.00)"), "(0.00)");
        // 標準・正の数・0 は今どおり。
        assert_eq!(shown("-1.5", "general"), "-1.5");
        assert_eq!(shown("1", "0"), "1");
        assert_eq!(shown("0", "0.00"), "0.00");
        assert_eq!(shown("0.004", "0.00"), "0.00");
    }

    #[test]
    fn number_format_percent_and_thousands_shift_the_digit() {
        assert_eq!(shown("0.125", "0.0%"), "12.5%");
        assert_eq!(shown("0.1235", "0.0%"), "12.4%");
        assert_eq!(shown("0.005", "0%"), "1%");
        assert_eq!(round_for_format(2500.0, "0,"), 3000.0);
    }

    #[test]
    fn number_format_scientific_and_fraction_stay_as_ironcalc() {
        assert_eq!(shown("1.5", "0.00E+00"), raw(1.5, "0.00E+00"));
        assert_eq!(round_for_format(1.25, "0.0E+00"), 1.25);
        assert_eq!(round_for_format(1.5, "# ?/?"), 1.5);
        assert_eq!(round_for_format(1.5, "general"), 1.5);
        assert_eq!(round_for_format(1.5, "yyyy/m/d"), 1.5);
        assert!(round_for_format(f64::NAN, "0").is_nan());
    }

    /// SH-M5-1m-h: セクションの選び方と、残す桁が 0 桁ちょうど（先頭の桁で切り上げ）の丸め。
    #[test]
    fn number_format_round_picks_the_section_and_rounds_at_zero_digits() {
        // 3 セクション: 正は 0 番（2 桁）、負は 1 番（0 桁）、0 番以外の 2 番は 0 だけ
        assert_eq!(round_for_format(2.345, "0.00;(0);0"), 2.35);
        assert_eq!(round_for_format(-2.5, "0.00;(0);0"), -3.0);
        assert_eq!(round_for_format(-2.345, "0.00;(0.0);0"), -2.3);
        // 2 セクション: 正は 0 番
        assert_eq!(round_for_format(2.345, "0.00;(0)"), 2.35);
        // 残す桁が 0 桁ちょうど（0.6 を整数に）は先頭の桁で切り上げる。それより下は 0 で元の値
        assert_eq!(round_for_format(0.6, "0"), 1.0);
        assert_eq!(round_for_format(0.06, "0.0"), 0.1);
        assert_eq!(round_for_format(0.004, "0"), 0.004);
        assert_eq!(round_for_format(-0.6, "0"), -1.0);
    }

    #[test]
    fn number_format_literals_and_sections_do_not_count_as_decimals() {
        // 文字列リテラル・エスケープの中の 0 や . は小数桁に数えない。
        assert_eq!(shown("1234.5", "\"0.00\"#,##0"), "0.001,235");
        assert_eq!(shown("2.5", "0\\.\\0"), raw(3.0, "0\\.\\0"));
        assert_eq!(shown("2.5", "0\" pt.00\""), "3 pt.00");
        // 負のセクションは小数なし、正は2桁。
        assert_eq!(shown("-2.5", "0.00;(0)"), "(3)");
        assert_eq!(shown("2.345", "0.00;(0)"), "2.35");
        // 0 に丸まる値は 0 のセクションに移さない（IronCalc と同じ選び方）。
        assert_eq!(shown("0.4", "0;-0;\"zero\""), "0");
    }

    #[test]
    fn number_format_unquoted_characters_show_as_is() {
        for (fmt, want) in [
            ("¥#,##0", "¥2,707"),
            ("￥#,##0", "￥2,707"),
            ("\\¥#,##0", "¥2,707"),
            ("\"¥\"#,##0", "¥2,707"),
            ("[$¥-411]#,##0", "¥2,707"),
            ("£#,##0", "£2,707"),
            ("$#,##0", "$2,707"),
            ("€#,##0", "€2,707"),
            ("#,##0円", "2,707円"),
            ("0個", "2707個"),
            ("¥#,##0;[Red]¥-#,##0", "¥2,707"),
        ] {
            assert_eq!(shown("2707", fmt), want, "{fmt}");
        }
        assert_eq!(shown("-2707", "¥#,##0"), "-¥2,707");
        assert_eq!(shown("45001", "yyyy年m月d日"), "2023年3月16日");
    }

    #[test]
    fn number_format_japanese_weekday_and_era() {
        for (value, fmt, want) in [
            ("45001", "m/d(aaa)", "3/16(木)"),
            ("45001", "m\"月\"d\"日\"(aaaa)", "3月16日(木曜日)"),
            ("45001", "[$-411]ggge\"年\"m\"月\"d\"日\"", "令和5年3月16日"),
            ("45001", "[$-411]ge.m.d", "R5.3.16"),
            ("45001", "ggee", "令05"),
            ("43585", "ggge", "平成31"),
            ("43586", "ggge", "令和1"),
            ("32516", "ge", "H1"),
            ("32515", "ge", "S64"),
            ("2", "ge", "M33"),
            ("45001", "[$-F800]yyyy/m/d", "2023/3/16"),
            ("1.5", "General", "1.5"),
            ("1.5", "G/標準", "1.5"),
        ] {
            assert_eq!(shown(value, fmt), want, "{value} {fmt}");
        }
    }

    #[test]
    fn number_format_unreadable_format_shows_the_number_not_an_error() {
        for fmt in ["0 kg", "[DBNum1]General", "TEL 0"] {
            assert_eq!(shown("45001.5", fmt), "45001.5", "{fmt}");
            assert_eq!(shown("-2", fmt), "-2", "{fmt}");
        }
    }

    #[test]
    fn number_format_round_and_text_functions_are_ironcalc_values() {
        let mut wb = blank();
        wb.set_input(0, 1, 1, "=ROUND(2.5,0)").unwrap();
        wb.set_input(0, 2, 1, "=ROUND(-2.5,0)").unwrap();
        wb.set_input(0, 3, 1, "=TEXT(1234.5,\"#,##0\")").unwrap();
        assert_eq!(wb.value(0, 1, 1), Value::Number(3.0));
        assert_eq!(wb.value(0, 2, 1), Value::Number(-3.0));
        assert_eq!(wb.value(0, 3, 1), Value::Text("1,234".into()));
    }
}

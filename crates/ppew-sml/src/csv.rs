//! CSV / TSV の読み込みと保存（D-038）。値は数式として評価しない。

use crate::{OpenError, SmlLimits, Workbook};
use ironcalc::base::Model;
use std::collections::{BTreeMap, BTreeSet};

/// 文字コード。自動で判定するのは UTF-8（BOM の有無）と Shift_JIS だけ。他は呼び出し側のダイアログで選ばせる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CsvEncoding {
    Utf8,
    /// BOM 付き UTF-8（保存でも BOM を付ける）。
    Utf8Bom,
    ShiftJis,
    EucJp,
    Gb18030,
    Big5,
    EucKr,
    Windows1252,
}

impl CsvEncoding {
    /// ダイアログで選べる順。
    pub const ALL: [CsvEncoding; 8] = [
        Self::Utf8,
        Self::Utf8Bom,
        Self::ShiftJis,
        Self::EucJp,
        Self::Gb18030,
        Self::Big5,
        Self::EucKr,
        Self::Windows1252,
    ];

    /// ダイアログに出す名前。
    pub fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8（BOM 付き）",
            Self::ShiftJis => "Shift_JIS",
            Self::EucJp => "EUC-JP",
            Self::Gb18030 => "GB18030（簡体字中国語）",
            Self::Big5 => "Big5（繁体字中国語）",
            Self::EucKr => "EUC-KR（韓国語）",
            Self::Windows1252 => "Windows-1252（西欧）",
        }
    }

    fn encoding(self) -> &'static encoding_rs::Encoding {
        match self {
            Self::Utf8 | Self::Utf8Bom => encoding_rs::UTF_8,
            Self::ShiftJis => encoding_rs::SHIFT_JIS,
            Self::EucJp => encoding_rs::EUC_JP,
            Self::Gb18030 => encoding_rs::GB18030,
            Self::Big5 => encoding_rs::BIG5,
            Self::EucKr => encoding_rs::EUC_KR,
            Self::Windows1252 => encoding_rs::WINDOWS_1252,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CsvOptions {
    /// None なら BOM → 厳密な UTF-8 → Shift_JIS の順に判定する。
    pub encoding: Option<CsvEncoding>,
    /// None なら先頭行から判定する（`,` タブ `;`）。
    pub delimiter: Option<u8>,
    /// 読めないバイトを U+FFFD に置き換えて読む（false なら NeedEncoding）。
    /// encoding が None で判定できなければ UTF-8 として置き換える。置き換えたら警告を足す。
    pub replace_invalid: bool,
}

/// 元の文字コードと区切り。保存で使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CsvSaveInfo {
    pub encoding: CsvEncoding,
    pub delimiter: u8,
    /// 読み込みで U+FFFD に置き換えた文字の数（0 でなければ上書きしない。[`check_csv_overwrite`]）。
    pub replaced: usize,
    /// 行の上限で途中までしか読めなかった（上書きすると残りが消える）。
    pub truncated: bool,
    /// CSV を読み込んだシート。後から前にシート（ピボットなど）が入っても、ここを書く。
    pub sheet_id: u32,
    /// 行の区切り（元のファイルの最初の改行。`\r\n`・`\n`・`\r`）。
    pub newline: &'static str,
}

/// `"` の外の最初の改行。改行が無ければ CRLF。
fn newline_of(text: &str) -> &'static str {
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '\n' if !quoted => return "\n",
            '\r' if !quoted => {
                return if chars.peek() == Some(&'\n') {
                    "\r\n"
                } else {
                    "\r"
                };
            }
            _ => {}
        }
    }
    "\r\n"
}

const BOM: &[u8] = b"\xEF\xBB\xBF";
/// 1つのセルの文字数の上限（Excel と同じ 32,767）。長いフィールドはここで切り、上書きを断る。
pub const CELL_MAX_CHARS: usize = 32_767;
/// フィールドを [`CELL_MAX_CHARS`] で切ったときの警告。
pub const MSG_CSV_CELL_CUT: &str =
    "32,767 文字を超えるセルは、超えた分を読み込んでいません（上書きはできません）";
const MAX_ROWS: usize = 1_048_576;
/// 置き換えて読んだ CSV の上書きを断る理由（元の文字が失われるため）。
pub const MSG_CSV_REPLACED: &str = "読めない文字を置き換えて開いた CSV には上書きしません（元の文字が失われます）。別名で保存してください";

/// 上書きしてよいか。置き換えて読んだものは断る（別名保存は呼び出し側で .xlsx に）。
pub fn check_csv_overwrite(info: &CsvSaveInfo) -> Result<(), crate::SaveError> {
    if info.replaced > 0 {
        return Err(crate::SaveError::Unsupported(MSG_CSV_REPLACED));
    }
    Ok(())
}

/// 読めないバイトを U+FFFD にして読む。戻り値は（文字列、置き換えた数、最初に置き換えた行）。
fn decode_lossy(bytes: &[u8], enc: &'static encoding_rs::Encoding) -> (String, usize, usize) {
    use encoding_rs::DecoderResult;
    let mut d = enc.new_decoder_without_bom_handling();
    let (mut out, mut rest) = (String::new(), bytes);
    let (mut n, mut first_line) = (0, 0);
    loop {
        let need = d
            .max_utf8_buffer_length_without_replacement(rest.len())
            .unwrap_or(rest.len().saturating_mul(3))
            .saturating_add(4);
        out.reserve(need);
        let (r, read) = d.decode_to_string_without_replacement(rest, &mut out, true);
        rest = &rest[read..];
        match r {
            DecoderResult::InputEmpty => break,
            DecoderResult::OutputFull => {}
            DecoderResult::Malformed(..) => {
                if n == 0 {
                    first_line = out.matches('\n').count() + 1;
                }
                n += 1;
                out.push('\u{FFFD}');
            }
        }
    }
    (out, n, first_line)
}

/// 戻り値は（文字列、文字コード、置き換えた数、最初に置き換えた行）。
fn decode(
    bytes: &[u8],
    opts: &CsvOptions,
) -> Result<(String, CsvEncoding, usize, usize), OpenError> {
    use CsvEncoding::*;
    let (enc, body) = match (opts.encoding, bytes.strip_prefix(BOM)) {
        (Some(e @ (Utf8 | Utf8Bom)), Some(rest)) => (e, rest),
        (None, Some(rest)) => (Utf8Bom, rest),
        (Some(e), _) => (e, bytes),
        (None, None) => (Utf8, bytes),
    };
    let strict = |e: CsvEncoding| {
        e.encoding()
            .decode_without_bom_handling_and_without_replacement(body)
            .map(|s| (s.into_owned(), e, 0, 0))
    };
    let auto_sjis = opts.encoding.is_none() && enc == Utf8;
    if let Some(r) = strict(enc).or_else(|| auto_sjis.then(|| strict(ShiftJis)).flatten()) {
        return Ok(r);
    }
    if !opts.replace_invalid {
        return Err(OpenError::NeedEncoding);
    }
    let (s, n, line) = decode_lossy(body, enc.encoding());
    Ok((s, enc, n, line))
}

fn sniff_delimiter(text: &str) -> u8 {
    let line = text.lines().next().unwrap_or("");
    b",\t;"
        .iter()
        .copied()
        .max_by_key(|d| (line.bytes().filter(|b| b == d).count(), *d == b','))
        .unwrap_or(b',')
}

/// `start` から次のレコードまでの空の行の数（csv クレートは黙って飛ばすので、行の位置はここで数える）。
fn blank_lines(text: &[u8], start: usize) -> usize {
    let mut rest = text.get(start..).unwrap_or_default();
    // 前のレコードの CRLF の残り。
    if start > 0 && text.get(start - 1) == Some(&b'\r') {
        rest = rest.strip_prefix(b"\n").unwrap_or(rest);
    }
    let mut n = 0;
    while let [b'\r' | b'\n', ..] = rest {
        let len = if rest.starts_with(b"\r\n") { 2 } else { 1 };
        rest = &rest[len..];
        n += 1;
    }
    n
}

/// 数値は「文字に戻しても同じ」ものだけ数値にする（先頭ゼロ・長い数字列・`+5` は文字のまま）。
fn as_number(s: &str) -> Option<f64> {
    let n: f64 = s.parse().ok()?;
    // 16桁以上の整数（カード番号など）は、表で指数の形にならないように文字のまま。
    let long = !s.contains('.') && s.bytes().filter(u8::is_ascii_digit).count() > 15;
    (!long && n.is_finite() && n.to_string() == s).then_some(n)
}

/// 書式 `0.00`・`#,##0`・`#,##0.00`（小数の桁は何桁でも）の形で `n` を書く。ほかの書式や、
/// 書式の桁で丸まってしまう値は全桁で書く。読み込んだ CSV を元の形で書き戻すため。
fn number_field(n: f64, num_fmt: &str) -> String {
    let (grouped, rest) = match num_fmt.strip_prefix("#,##") {
        Some(r) => (true, r),
        None => (false, num_fmt),
    };
    let decimals = match rest.strip_prefix('0') {
        Some("") if grouped => 0,
        Some(d) => match d.strip_prefix('.') {
            Some(z) if !z.is_empty() && z.bytes().all(|b| b == b'0') => z.len(),
            _ => return n.to_string(),
        },
        None => return n.to_string(),
    };
    let text = format!("{n:.decimals$}");
    if text.parse() != Ok(n) {
        return n.to_string();
    }
    if !grouped {
        return text;
    }
    let (sign, body) = text.split_at(usize::from(text.starts_with('-')));
    let (int, frac) = body.split_at(body.find('.').unwrap_or(body.len()));
    let mut out = sign.to_string();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out + frac
}

/// 末尾の0（`1.50`）や桁区切り（`1,234`）のある数。同じ形で書き戻せるものだけ (値, 書式)。
/// `;` 区切りの CSV のカンマは小数点のことがあるので、桁区切りとは読まない。
fn as_styled_number(s: &str, delimiter: u8) -> Option<(f64, String)> {
    let grouped = s.contains(',');
    let digits = s.bytes().filter(u8::is_ascii_digit).count();
    if (grouped && delimiter == b';') || digits > 15 {
        return None;
    }
    let n: f64 = s.replace(',', "").parse().ok()?;
    let zeros = s.split_once('.').map_or(0, |(_, f)| f.len());
    let mut fmt = String::from(if grouped { "#,##0" } else { "0" });
    if zeros > 0 {
        fmt.push('.');
        fmt.extend(std::iter::repeat_n('0', zeros));
    }
    // 先頭の0（`007`・`00.50`）や区切りの位置が違うものは、ここで形が合わず文字のまま
    (n.is_finite() && (grouped || zeros > 0) && number_field(n, &fmt) == s).then_some((n, fmt))
}

/// 年月日（`2026/1/5`・`2026-01-05`）も「文字に戻して同じ」ものは日付の値にする（並べ替えが日付順になる）。
fn as_date(s: &str) -> Option<(f64, &'static str)> {
    if !(8..=10).contains(&s.len()) {
        return None;
    }
    let mut p = s.split(['/', '-']);
    let mut next = || p.next()?.parse::<u32>().ok();
    let (y, m, d) = (next()?, next()?, next()?);
    let date = chrono::NaiveDate::from_ymd_opt(i32::try_from(y).ok()?, m, d)?;
    let serial = (date - chrono::NaiveDate::from_ymd_opt(1899, 12, 30)?).num_days() as f64;
    // 1900年2月以前は Excel のシリアル値とずれるので文字のまま
    if y < 1901 {
        return None;
    }
    let locale = ironcalc::base::locale::get_locale("en").ok()?;
    ["yyyy/m/d", "yyyy/mm/dd", "yyyy-mm-dd", "yyyy-m-d"]
        .into_iter()
        .find(|f| crate::round::format_text(serial, f, locale) == s)
        .map(|f| (serial, f))
}

pub fn open_csv_bytes(
    bytes: &[u8],
    opts: &CsvOptions,
) -> Result<(Workbook, CsvSaveInfo), OpenError> {
    open_csv_bytes_limited(bytes, opts, MAX_ROWS)
}

/// 行の上限を指定して開く（テストで小さくできる）。
pub fn open_csv_bytes_limited(
    bytes: &[u8],
    opts: &CsvOptions,
    max_rows: usize,
) -> Result<(Workbook, CsvSaveInfo), OpenError> {
    open_csv_inner(bytes, opts, max_rows, &SmlLimits::default())
}

fn open_csv_inner(
    bytes: &[u8],
    opts: &CsvOptions,
    max_rows: usize,
    limits: &SmlLimits,
) -> Result<(Workbook, CsvSaveInfo), OpenError> {
    let (text, encoding, replaced, first_line) = decode(bytes, opts)?;
    let delimiter = opts.delimiter.unwrap_or_else(|| sniff_delimiter(&text));
    let mut model = Model::new_empty("book", "en", "UTC", "en").map_err(OpenError::Xlsx)?;
    let mut rd = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(delimiter)
        .from_reader(text.as_bytes());
    let (mut cells, mut warnings, mut truncated) = (0u64, Vec::new(), false);
    let mut truncated_cell = false;
    if replaced > 0 {
        warnings.push(format!(
            "読めない文字を{replaced}文字「\u{FFFD}」に置き換えました（最初は{first_line}行目あたり）"
        ));
    }
    let mut blanks = 0;
    for (i, rec) in rd.records().enumerate() {
        let rec = rec.map_err(|e| OpenError::Xlsx(e.to_string()))?;
        let start = rec.position().map_or(0, |p| p.byte() as usize);
        blanks += blank_lines(text.as_bytes(), start);
        let i = i + blanks;
        if i >= max_rows {
            truncated = true;
            warnings.push(format!(
                "行が多すぎるため、{}行目以降は読み込んでいません",
                max_rows + 1
            ));
            break;
        }
        if rec.len() as u64 > limits.max_cols {
            return Err(OpenError::TooManyCols);
        }
        for (j, f) in rec.iter().enumerate() {
            let f = &*crate::text::xml_text(f);
            if f.is_empty() {
                continue;
            }
            cells += 1;
            if cells > limits.max_cells {
                return Err(OpenError::TooManyCells);
            }
            let f = match f.char_indices().nth(CELL_MAX_CHARS) {
                Some((cut, _)) => {
                    if !truncated_cell {
                        truncated_cell = true;
                        warnings.push(MSG_CSV_CELL_CUT.to_string());
                    }
                    &f[..cut]
                }
                None => f,
            };
            let (r, c) = (i as i32 + 1, j as i32 + 1);
            let number = as_number(f)
                .map(|n| (n, None))
                .or_else(|| as_date(f).map(|(n, fmt)| (n, Some(fmt.to_string()))))
                .or_else(|| as_styled_number(f, delimiter).map(|(n, fmt)| (n, Some(fmt))));
            match number {
                Some((n, fmt)) => model.update_cell_with_number(0, r, c, n).and_then(|()| {
                    let Some(fmt) = fmt else { return Ok(()) };
                    let mut st = model.get_style_for_cell(0, r, c)?;
                    st.num_fmt = fmt;
                    model.set_cell_style(0, r, c, &st)
                }),
                // 文字は quote 付きで入るので "=1+1" も式にならない。
                None => model.update_cell_with_text(0, r, c, f),
            }
            .map_err(OpenError::Xlsx)?;
        }
    }
    let wb = Workbook {
        save_target: Default::default(),
        precision: Default::default(),
        past_names: Default::default(),
        model,
        dirty: BTreeSet::new(),
        frozen: BTreeMap::new(),
        prints: Vec::new(),
        history: Default::default(),
        charts: Vec::new(),
        pivots: Vec::new(),
        warnings,
    };
    let sheet_id = wb
        .model
        .workbook
        .worksheets
        .first()
        .map_or(1, |w| w.sheet_id);
    Ok((
        wb,
        CsvSaveInfo {
            encoding,
            delimiter,
            replaced,
            truncated: truncated || truncated_cell,
            sheet_id,
            newline: newline_of(&text),
        },
    ))
}

/// 保存前の警告（CSV は開いたシートの値だけ保存する）。
pub fn csv_save_warning(_wb: &Workbook) -> Option<String> {
    Some("書式や追加したシートは保存されません".to_string())
}

/// 元の文字コードに無い文字があるときに上書きを断る理由（数値文字参照に化けるため）。
pub const MSG_CSV_UNMAPPABLE: &str =
    "元の文字コードに無い文字があるため CSV には上書きしません。別名で保存してください";

/// CSV のシートを消したときに上書きを断る理由。
pub const MSG_CSV_SHEET_GONE: &str =
    "CSV を開いたシートが削除されたため上書きしません。別名で保存してください";

/// CSV を読み込んだシートを区切りで書いた文字。数式セルは計算結果。書き出せなければ Err。
fn csv_text(wb: &Workbook, info: &CsvSaveInfo) -> Result<String, crate::SaveError> {
    use crate::Value;
    const FAIL: crate::SaveError = crate::SaveError::Broken("CSV を書き出せません");
    let sheets = &wb.model.workbook.worksheets;
    let sheet = sheets
        .iter()
        .position(|w| w.sheet_id == info.sheet_id)
        .ok_or(crate::SaveError::Unsupported(MSG_CSV_SHEET_GONE))?;
    let ws = &sheets[sheet];
    let sheet = sheet as u32;
    let (rows, _) = wb.sheet_dims(sheet);
    let writer = || {
        csv::WriterBuilder::new()
            .delimiter(info.delimiter)
            // 1行ずつ CRLF で書いてから元の改行に差し替える（`\r`・`\n` を含む字が必ず引用される）
            .terminator(csv::Terminator::CRLF)
            .flexible(true)
            .from_writer(Vec::new())
    };
    let mut out = Vec::new();
    // 数値だけは表示の丸めを避けて全桁で書く。日付・時刻は見た目どおり（シリアル値を書かない）。
    // 文字・TRUE / FALSE・エラーは cell_text と同じ
    let field = |r, c| match wb.value(sheet, r, c) {
        Value::Number(n) => wb.date_field(sheet, r, c).unwrap_or_else(|| {
            wb.model
                .get_style_for_cell(sheet, r, c)
                .map_or_else(|_| n.to_string(), |st| number_field(n, &st.num_fmt))
        }),
        _ => wb.cell_text(sheet, r, c),
    };
    for r in 1..=rows {
        // 行ごとに値のある最後の列まで（離れた2セルで 行×全列 を書かない。書式だけのセルは数えない）
        let last = ws
            .sheet_data
            .columns_in_row(r)
            .into_iter()
            .rev()
            .find(|&c| !field(r, c).is_empty())
            .unwrap_or(0);
        // 空の行は空のまま書く（csv は `""` と書くので、直接足す）。
        if last == 0 {
            out.extend_from_slice(info.newline.as_bytes());
            continue;
        }
        let mut w = writer();
        w.write_record((1..=last).map(|c| field(r, c)))
            .map_err(|_| FAIL)?;
        let line = w.into_inner().map_err(|_| FAIL)?;
        out.extend_from_slice(line.strip_suffix(b"\r\n").unwrap_or(&line));
        out.extend_from_slice(info.newline.as_bytes());
    }
    String::from_utf8(out).map_err(|_| FAIL)
}

/// 上書き保存のバイト列（元の文字コード・区切り）。[`check_csv_overwrite`] で断るもの、元の文字コードに
/// 無い文字があるもの（[`MSG_CSV_UNMAPPABLE`]）、書き出せないものは Err（黙って化けさせない）。
pub fn save_csv_checked(wb: &Workbook, info: &CsvSaveInfo) -> Result<Vec<u8>, crate::SaveError> {
    check_csv_overwrite(info)?;
    let text = csv_text(wb, info)?;
    let (body, _, unmappable) = info.encoding.encoding().encode(&text);
    if unmappable {
        return Err(crate::SaveError::Unsupported(MSG_CSV_UNMAPPABLE));
    }
    Ok(match info.encoding {
        CsvEncoding::Utf8Bom => [BOM, &body].concat(),
        _ => body.into_owned(),
    })
}

/// CSV のシートを元の文字コード・区切りで書く。数式セルは計算結果。
/// その文字コードに無い文字は数値文字参照になり、書き出しの失敗は空になる。上書きには
/// [`save_csv_checked`] を使う（こちらは置き換えまでの互換）。
pub fn save_csv(wb: &Workbook, info: &CsvSaveInfo) -> Vec<u8> {
    let text = csv_text(wb, info).unwrap_or_default();
    let body = info.encoding.encoding().encode(&text).0;
    match info.encoding {
        CsvEncoding::Utf8Bom => [BOM, &body].concat(),
        _ => body.into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lim(cols: u64, cells: u64) -> SmlLimits {
        SmlLimits {
            max_cols: cols,
            max_cells: cells,
            ..SmlLimits::default()
        }
    }

    fn open(text: &str, l: &SmlLimits) -> Result<Workbook, OpenError> {
        open_csv_inner(text.as_bytes(), &CsvOptions::default(), MAX_ROWS, l).map(|r| r.0)
    }

    #[test]
    fn long_integers_stay_text() {
        assert_eq!(as_number("123456789012345"), Some(123456789012345.0));
        assert_eq!(as_number("4111111111111111"), None);
        assert_eq!(as_number("-4111111111111111"), None);
        assert_eq!(as_number("007"), None);
    }

    #[test]
    fn zeros_and_thousands_are_numbers_and_saved_as_they_were() {
        let text =
            "1.50,007\r\n2.25,00.50\r\n3.00,\"1,234\"\r\n10,\"-1,234,567.50\"\r\n\"1,23\",=1+1\r\n";
        let (mut wb, info) = open_csv_bytes(text.as_bytes(), &CsvOptions::default()).unwrap();
        wb.set_input(0, 1, 4, "=SUM(A1:A5)").unwrap();
        wb.set_input(0, 2, 4, "=SUM(B1:B4)").unwrap();
        assert_eq!(wb.cell_text(0, 1, 4), "16.75");
        // 007・00.50 は文字のまま。"1,234" と "-1,234,567.50" は数
        assert_eq!(wb.cell_text(0, 2, 4), "-1233333.5");
        assert_eq!(wb.cell_input(0, 1, 2), "'007");
        assert_eq!(wb.cell_input(0, 5, 2), "'=1+1");
        assert_eq!(wb.cell_text(0, 5, 1), "1,23");
        let saved = String::from_utf8(save_csv(&wb, &info)).unwrap();
        assert!(saved.starts_with("1.50,007,,16.75\r\n"), "{saved}");
        assert!(saved.contains("10,\"-1,234,567.50\"\r\n"), "{saved}");
        // 書式の桁に収まらない値は丸めない
        wb.set_input(0, 1, 1, "1.234").unwrap();
        assert!(save_csv(&wb, &info).starts_with(b"1.234,"));
        // `;` 区切りのカンマは桁区切りと読まない
        let (wb, _) = open_csv_bytes(b"1,234;1.50;x\r\n", &CsvOptions::default()).unwrap();
        assert_eq!(wb.cell_input(0, 1, 1), "1,234");
        assert_eq!(wb.cell_text(0, 1, 2), "1.50");
    }

    #[test]
    fn comma_wins_ties() {
        assert_eq!(sniff_delimiter("abc\r\n"), b',');
        assert_eq!(sniff_delimiter("a;b,c\r\n"), b',');
        assert_eq!(sniff_delimiter("a;b;c,d\r\n"), b';');
    }

    #[test]
    fn column_limit_exact_and_one_over() {
        assert!(open("1,2\r\n", &lim(2, 100)).is_ok());
        assert!(matches!(
            open("1,2,3\r\n", &lim(2, 100)),
            Err(OpenError::TooManyCols)
        ));
    }

    #[test]
    fn cell_limit_exact_and_one_over_skips_empty_fields() {
        assert!(open("1,,2\r\n3\r\n", &lim(100, 3)).is_ok());
        assert!(matches!(
            open("1,2\r\n3,4\r\n", &lim(100, 3)),
            Err(OpenError::TooManyCells)
        ));
    }

    #[test]
    fn numbers_are_saved_with_full_precision() {
        let text = "0.30000000000000004,TRUE,FALSE,x,001,=1+1\r\n";
        let (mut wb, info) = open_csv_bytes(text.as_bytes(), &CsvOptions::default()).unwrap();
        assert_eq!(wb.cell_text(0, 1, 1), "0.3");
        assert_eq!(save_csv(&wb, &info), text.as_bytes());
        // CSV の TRUE は文字のまま。真偽値は数式の結果でだけ出る
        wb.set_input(0, 1, 7, "=1=1").unwrap();
        wb.set_input(0, 1, 8, "=1=2").unwrap();
        assert_eq!(wb.value(0, 1, 7), crate::Value::Bool(true));
        assert_eq!(
            save_csv(&wb, &info),
            b"0.30000000000000004,TRUE,FALSE,x,001,=1+1,TRUE,FALSE\r\n"
        );
        assert_eq!(
            save_csv_checked(&wb, &info).ok().as_deref(),
            Some(&b"0.30000000000000004,TRUE,FALSE,x,001,=1+1,TRUE,FALSE\r\n"[..])
        );
    }

    /// SH-M5-1m-h: BOM 付きで読んだ CSV は、上書きでも BOM を付ける。
    #[test]
    fn csv_checked_save_keeps_the_bom() {
        let text = [&b"\xEF\xBB\xBF"[..], b"a,1\r\n"].concat();
        let (wb, info) = open_csv_bytes(&text, &CsvOptions::default()).unwrap();
        assert_eq!(info.encoding, CsvEncoding::Utf8Bom);
        assert_eq!(
            save_csv_checked(&wb, &info).ok().as_deref(),
            Some(&text[..])
        );
    }

    #[test]
    fn csv_overwrite_refuses_characters_missing_from_the_encoding() {
        let sjis = |text: &str| {
            let (body, _, bad) = encoding_rs::SHIFT_JIS.encode(text);
            assert!(!bad);
            body.into_owned()
        };
        let opts = CsvOptions {
            encoding: Some(CsvEncoding::ShiftJis),
            ..CsvOptions::default()
        };
        let (mut wb, info) = open_csv_bytes(&sjis("あ,1\r\n"), &opts).unwrap();
        assert_eq!(info.encoding, CsvEncoding::ShiftJis);
        assert_eq!(save_csv_checked(&wb, &info).ok(), Some(sjis("あ,1\r\n")));
        // 絵文字は Shift_JIS に無い。互換の save_csv は数値文字参照に化ける
        wb.set_input(0, 1, 2, "😀").unwrap();
        assert!(matches!(
            save_csv_checked(&wb, &info),
            Err(crate::SaveError::Unsupported(m)) if m == MSG_CSV_UNMAPPABLE
        ));
        assert_eq!(save_csv(&wb, &info), b"\x82\xa0,&#128512;\r\n");
        // 置き換えて読んだものも断る（check_csv_overwrite と同じ）
        let replaced = CsvSaveInfo {
            replaced: 1,
            ..info
        };
        assert!(matches!(
            save_csv_checked(&wb, &replaced),
            Err(crate::SaveError::Unsupported(m)) if m == MSG_CSV_REPLACED
        ));
        // UTF-8 にはどの文字もある
        let utf8 = CsvSaveInfo {
            encoding: CsvEncoding::Utf8,
            ..info
        };
        assert_eq!(
            save_csv_checked(&wb, &utf8).ok(),
            Some("あ,😀\r\n".as_bytes().to_vec())
        );
    }

    #[test]
    fn csv_save_writes_each_row_up_to_its_last_value() {
        let (mut wb, info) = open_csv_bytes(b"1,,2\r\n3\r\n", &CsvOptions::default()).unwrap();
        // 離れたセル（XFD3）と、書式だけのセル（A1 の行の Z 列）
        wb.set_input(0, 4, 16_384, "x").unwrap();
        wb.apply(crate::Edit::SetFormat {
            sheet: 0,
            range: (1, 26, 1, 26),
            change: crate::FormatChange {
                bold: Some(true),
                ..Default::default()
            },
        })
        .unwrap();
        let want = format!("1,,2\r\n3\r\n\r\n{}x\r\n", ",".repeat(16_383));
        let out = save_csv_checked(&wb, &info).unwrap();
        assert_eq!(String::from_utf8(out.clone()).unwrap(), want);
        // 開き直しても同じ位置（空の行も残る）
        let (back, _) = open_csv_bytes(&out, &CsvOptions::default()).unwrap();
        assert_eq!(back.value(0, 1, 3), crate::Value::Number(2.0));
        assert_eq!(back.value(0, 2, 1), crate::Value::Number(3.0));
        assert_eq!(back.value(0, 4, 16_384), crate::Value::Text("x".into()));
        assert_eq!(back.sheet_dims(0), (4, 16_384));
    }

    /// 空の行は開いて保存しても残る（改行の種類と、引用符の中の改行を混ぜる）。
    #[test]
    fn csv_blank_lines_keep_their_place() {
        for nl in ["\r\n", "\n", "\r"] {
            let text = ["", "a", "", "", "\"x\n\ny\"", "", "b", ""].join(nl);
            let (wb, info) = open_csv_bytes(text.as_bytes(), &CsvOptions::default()).unwrap();
            assert_eq!(wb.cell_text(0, 2, 1), "a", "{nl:?}");
            assert_eq!(wb.cell_text(0, 5, 1), "x\n\ny", "{nl:?}");
            assert_eq!(wb.cell_text(0, 7, 1), "b", "{nl:?}");
            assert_eq!(
                String::from_utf8(save_csv_checked(&wb, &info).unwrap()).unwrap(),
                text,
                "{nl:?}"
            );
        }
        // 行の上限は空の行も数える。
        let (wb, info) = open_csv_bytes_limited(b"1\n\n2\n", &CsvOptions::default(), 2).unwrap();
        assert!(info.truncated);
        assert_eq!(wb.sheet_dims(0).0, 1);
    }

    #[test]
    fn csv_cell_length_exact_and_one_over() {
        let exact = "あ".repeat(CELL_MAX_CHARS);
        let (wb, info) =
            open_csv_bytes(format!("{exact},1\r\n").as_bytes(), &CsvOptions::default()).unwrap();
        assert_eq!(wb.cell_text(0, 1, 1), exact);
        assert!(!info.truncated && wb.warnings().is_empty());
        assert!(save_csv_checked(&wb, &info).is_ok());
        // 1文字超え: 32,767 文字に切り、警告を出し、上書きを断る印を付ける（2つ目の長いセルでも警告は1つ）
        let over = format!("{exact}い,1,{exact}う\r\n");
        let (wb, info) = open_csv_bytes(over.as_bytes(), &CsvOptions::default()).unwrap();
        assert_eq!(wb.cell_text(0, 1, 1), exact);
        assert_eq!(wb.cell_text(0, 1, 3), exact);
        assert_eq!(wb.value(0, 1, 2), crate::Value::Number(1.0));
        assert!(info.truncated);
        assert_eq!(wb.warnings(), [MSG_CSV_CELL_CUT.to_string()]);
    }
}

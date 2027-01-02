//! PPEW Sheets の計算（IronCalc）との橋渡し・往復保存の補強（docs/sheets/PLAN.md）。
#![cfg_attr(test, allow(clippy::disallowed_methods))]

use ironcalc::base::Model;
use ironcalc::base::expressions::parser::Node;
use ironcalc::base::types::{Cell, FormulaValue};
use ppew_core::package::{Limits, open_package_bytes};
mod chart;
mod chart_save;
mod clean;
mod cond_save;
mod csv;
mod diff;
mod dup_copy;
mod edit;
mod exact;
mod explain;
mod external;
mod fn_case;
mod format;
mod functions;
mod guard;
mod layout_save;
mod linked;
mod pivot;
mod preflight;
mod print;
mod print_save;
mod repair;
mod round;
mod save;
#[cfg(test)]
mod save_copy_tests;
mod save_gate;
mod sheet_save;
mod struct_pivot;
mod struct_save;
mod style;
mod style_save;
mod table_names;
mod text;
mod untouched;
mod view_save;
pub use view_save::OpeningView;
mod whatif;
mod xls;
pub use chart::{
    CHART_RANGE_MAX_CELLS, CellAnchor, ChartAnchor, ChartContent, ChartSpec, MSG_TOO_MANY_CHARTS,
    SheetChart, SheetPicture,
};
pub use clean::{Candidate, CleanKind};
pub use csv::{
    CELL_MAX_CHARS, CsvEncoding, CsvOptions, CsvSaveInfo, MSG_CSV_CELL_CUT, MSG_CSV_REPLACED,
    MSG_CSV_UNMAPPABLE, check_csv_overwrite, csv_save_warning, open_csv_bytes,
    open_csv_bytes_limited, save_csv, save_csv_checked,
};
pub use diff::{CellDiff, CellState, VersionDiff};
pub use edit::{
    Applied, AutoFilter, BROKEN as CALC_BROKEN_MSG, CF_RANK_MAX, CHART_EMU_MAX, CHART_MAX_SERIES,
    CHART_TITLE_MAX_CHARS, COL_WIDTH_MAX, CellRange, CfOp, CfRuleInfo, CfRuleSpec, CfStyle, Edit,
    ErrorStyle, FIND_MAX_CELLS, FIND_MAX_CHARS, FilterCond, FindAll, FindOptions, Invalid,
    LIST_MAX_CHARS, LIST_NAME_DEPTH, LookIn, MERGE_MAX_CELLS, NumberFilter, PASTE_MAX_CELLS,
    PIVOT_MAX_CELLS, PasteKind, PivotDest, ROW_HEIGHT_MAX, SHEET_NAME_MAX_CHARS, SORT_MAX_KEYS,
    SortKey, TextFilter, UNDO_LIMIT, Validation, ValidationKind, ValidationOp, parse_tsv,
};
pub use exact::{ExactText, Mismatch, Precision};
pub use explain::{Area, ChartUse, ExplainLimits, Explanation, Source};
pub use external::external_links;
pub use format::{
    BorderChange, BorderTarget, FONT_NAME_MAX_CHARS, FONT_SIZE_RANGE, FormatChange,
    NUM_FMT_CURRENCY, NUM_FMT_DATE, NUM_FMT_GENERAL, NUM_FMT_MAX_CHARS, NUM_FMT_NUMBER,
    NUM_FMT_PERCENT, NUM_FMT_TIME,
};
pub use functions::{ArgInfo, FunctionInfo, function, functions};
pub use guard::{SmlLimits, check_formula};
pub use linked::{current_values, open_table, source_path};
pub use pivot::date_label;
pub use pivot::{
    AxisField, CacheField, CacheSource, CacheValue, DataField, PageField, PivotCache, PivotGrid,
    PivotLayout, PivotTable, Subtotal, pivot_grid,
};
pub use preflight::Finding as PreflightFinding;
pub use print::PrintSetupInfo;
pub use save::{SaveError, save_xlsx_new, save_xlsx_preserving, save_xlsx_preserving_with_heights};
pub use save_gate::SaveTarget;
pub use style::{
    BorderSide, CellFmt, CellFmtDiff, DEFAULT_COL_PX, DEFAULT_ROW_PX, DataBarFmt, HAlign, IconFmt,
    LineStyle, VAlign,
};
pub use whatif::{Outcome, TRIAL_INPUT_MAX, Trial, TrialCell, WhatIf};
pub use xls::open_xls_bytes;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// 開くのに失敗した理由。
#[derive(Debug)]
pub enum OpenError {
    /// 上限つきの検証（ppew-core::package）で拒否された。
    Package(ppew_core::package::OpenError),
    /// 行が上限（既定 1,048,576）を超える。
    TooManyRows,
    /// 列が上限（既定 16,384）を超える。
    TooManyCols,
    /// セル数（または共有文字列の数）が上限を超える。
    TooManyCells,
    /// 数式が長すぎる、または括弧の入れ子が深すぎる。
    FormulaTooComplex,
    /// シート数（または シート数×名前の定義の数）が上限を超える。
    TooManySheets,
    /// XML の要素の入れ子が深すぎる。
    XmlTooDeep,
    /// CSV の文字コードを判定できない（呼び出し側がダイアログで選ばせる）。
    NeedEncoding,
    /// 先頭バイトが ZIP（.xlsx / .xlsm）でも OLE2（.xls）でもない。
    UnknownFormat,
    /// .xls を読めなかった。
    Xls(String),
    /// IronCalc が読めなかった。
    Xlsx(String),
    /// IronCalc の内部で panic が起きた（壊れたファイル）。
    Panicked,
    /// パスワード付き（OLE2 の中に EncryptionInfo と EncryptedPackage がある）。拡張子が .xlsx でも。
    Encrypted,
}

/// パスワード付きのファイルを開けないときの文言（docs/sheets/SPEC.md 5章の表）。
pub const MSG_ENCRYPTED: &str = "パスワード付きのファイルにはまだ対応していません";

/// 計算に失敗した理由（IronCalc 内の panic）。
#[derive(Debug)]
pub struct CalcPanicked;

/// [`on_calc_stack`] のスタックの大きさ。数式の木の深さは `SmlLimits::max_formula_ops` で抑えるが、
/// 上限ちょうどの数式は debug で約 27MB を使う（Windows の主スレッドは 1MB、macOS は 8MB）。
pub const CALC_STACK_BYTES: usize = 64 << 20;

/// `f` を [`CALC_STACK_BYTES`] のスタックのスレッドで走らせて終わるのを待つ。IronCalc は数式の木を
/// 再帰で計算・文字列化・解放するので、開く・入力・再計算・保存・本を捨てるのはここで呼ぶ。
/// スレッドを作れない・`f` が panic したら `CalcPanicked`。
pub fn on_calc_stack<R: Send>(f: impl FnOnce() -> R + Send) -> Result<R, CalcPanicked> {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .name("ppew-calc".into())
            .stack_size(CALC_STACK_BYTES)
            .spawn_scoped(s, f)
            .map_err(|_| CalcPanicked)?
            .join()
            .map_err(|_| CalcPanicked)
    })
}

/// セルの値。
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Empty,
    Number(f64),
    Text(String),
    Bool(bool),
    /// `#DIV/0!` などの表記。
    Error(String),
}

/// 数式セルとその現在の値。
#[derive(Debug, Clone)]
pub struct FormulaCell {
    pub sheet: u32,
    pub row: i32,
    pub col: i32,
    pub formula: String,
    pub value: Value,
}

pub struct Workbook {
    model: Model<'static>,
    /// 変えたセル（シート, 行, 列）。保存で書き換える対象。
    dirty: BTreeSet<(u32, i32, i32)>,
    /// 取り込めなかった要素の一覧（.xls など）。
    warnings: Vec<String>,
    /// 評価しない数式セル（外部参照・Web 関数・未対応の関数）の読み込み時の保存値。
    frozen: BTreeMap<(u32, i32, i32), (Value, FrozenKind)>,
    /// シートごとの印刷設定（読み込み時の XML から。.xlsx 以外は空）。
    prints: Vec<print::PrintSetupInfo>,
    /// 元に戻す・やり直すの履歴。
    history: edit::History,
    /// シートごとのグラフ（読み込み時の drawing から。.xlsx 以外は空）。
    charts: Vec<Vec<chart::StoredChart>>,
    /// シートごとのピボットテーブル（読み込み時の部品から。.xlsx 以外は空）。
    pivots: Vec<Vec<pivot::PivotTable>>,
    /// 開いた後に足して、名前を変えた・消したシートの元の名前。保存でその名前を指す式を今の式にする
    /// （元に戻した後に残っても、今の式に書き直すだけ）。
    past_names: BTreeSet<String>,
    /// 保存の仕方（保存できなくなる操作を断るため。save_gate.rs）。
    save_target: save_gate::SaveTarget,
    /// 精度の設定と、正確な値の控え（exact.rs）。
    precision: exact::State,
}

/// 評価しないセルの理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrozenKind {
    /// 外部参照（`[1]Sheet1!A1`）。
    External,
    /// 通信する関数（WEBSERVICE・FILTERXML・RTD）。
    Web,
    /// IronCalc に無い関数（`#NAME?` になる）。
    Unsupported,
    /// 開いた後に入力した、IronCalc に無い関数。保存値が無いので値は IronCalc の計算（`#NAME?` など）を
    /// 出し、`unsupported_function_cells()` の印だけに使う。
    Typed,
}

/// シートの表示の状態（workbook.xml の `<sheet state>`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetVisibility {
    Visible,
    /// 非表示（Excel の「再表示」で戻せる）。
    Hidden,
    /// VBA でだけ戻せる非表示。
    VeryHidden,
}

/// 編集の結果の警告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// 循環参照になっているセル（値は `#CIRC!` のまま）。
    Circular { sheet: u32, row: i32, col: i32 },
}

const WEB_FUNCTIONS: [&str; 3] = ["WEBSERVICE", "FILTERXML", "RTD"];
/// docs/sheets/MISSING_FUNCTIONS.md の6個から Web 関数（RTD）を除いたもの。
const MISSING_FUNCTIONS: [&str; 5] = ["AGGREGATE", "JIS", "PHONETIC", "BAHTTEXT", "GETPIVOTDATA"];

/// 数式の分類。文字列リテラルの中は見ない。
fn classify(formula: &str) -> Option<FrozenKind> {
    let (mut lit, mut word, mut out) = (false, String::new(), None);
    let mut chars = formula.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            lit = !lit;
            word.clear();
        } else if lit {
        } else if c.is_ascii_alphanumeric() || c == '_' || c == '.' {
            word.push(c.to_ascii_uppercase());
        } else {
            if c == '(' {
                // ファイルの中の `_xlfn.AGGREGATE` など
                while let Some(w) = ["_XLFN.", "_XLWS."]
                    .iter()
                    .find_map(|p| word.strip_prefix(p))
                {
                    word = w.to_string();
                }
                if WEB_FUNCTIONS.contains(&word.as_str()) {
                    return Some(FrozenKind::Web);
                }
                if MISSING_FUNCTIONS.contains(&word.as_str()) {
                    out = Some(FrozenKind::Unsupported);
                }
            }
            // `[数字]` の外部ブック参照。
            if c == '[' {
                let mut rest = chars.clone().skip_while(|d| d.is_ascii_digit());
                if chars.peek().is_some_and(char::is_ascii_digit) && rest.next() == Some(']') {
                    return Some(FrozenKind::External);
                }
            }
            word.clear();
        }
    }
    out
}

/// `SUM(Sheet1:Sheet3!A1)` のような、シートをまたぐ参照があるか（IronCalc は対応していない）。
fn spans_sheets(formula: &str, sheets: &[String]) -> bool {
    let mut parts: Vec<&str> = formula.split('!').collect();
    parts.pop();
    parts.iter().any(|p| {
        p.trim_end_matches('\'')
            .rsplit_once(':')
            .is_some_and(|(first, last)| {
                let last = last.trim_start_matches('\'');
                sheets.iter().any(|s| s == last) && sheets.iter().any(|s| first.ends_with(s))
            })
    })
}

/// 条件（2番目の引数）が複数セルの範囲の SUMIF があるか。
fn has_sumif_range_criteria(node: &Node) -> bool {
    let mut hit = false;
    edit::walk_ranges(&mut node.clone(), &mut |x| {
        if let Node::FunctionKind { kind, args } = x
            && kind.to_xlsx_string() == "SUMIF"
            && let Some(mut criteria) = args.get(1)
        {
            if let Node::ImplicitIntersection { child, .. } = criteria {
                criteria = child;
            }
            hit |= matches!(criteria, Node::RangeKind { row1, row2, column1, column2, .. }
                if row1 != row2 || column1 != column2);
        }
        false
    });
    hit
}

/// 開く形式。拡張子ではなく先頭バイトで決める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// ZIP（.xlsx / .xlsm）。
    Zip,
    /// OLE2（.xls）。
    Ole2,
}

pub fn detect_format(bytes: &[u8]) -> Result<Format, OpenError> {
    if bytes.starts_with(b"PK\x03\x04") {
        Ok(Format::Zip)
    } else if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        Ok(Format::Ole2)
    } else {
        Err(OpenError::UnknownFormat)
    }
}

fn in_grid(row: i32, col: i32) -> bool {
    (1..=1_048_576).contains(&row) && (1..=16_384).contains(&col)
}

/// マクロ有効の本（保存は内容の種類を保つので、名前も .xlsm でないと Excel が開けない）。
pub fn is_macro_enabled(bytes: &[u8]) -> bool {
    open_package_bytes(bytes.to_vec(), &Limits::default())
        .and_then(|pkg| pkg.read_part("/[Content_Types].xml"))
        .is_ok_and(|ct| String::from_utf8_lossy(&ct).contains("macroEnabled.main+xml"))
}

/// 形式を判定して開く（.xlsx / .xlsm / .xls）。
pub fn open_bytes(bytes: &[u8]) -> Result<Workbook, OpenError> {
    match detect_format(bytes)? {
        Format::Zip => open_xlsx_bytes(bytes),
        Format::Ole2 => open_xls_bytes(bytes),
    }
}

/// 新しい表（シート1つ・空）。保存は `save_xlsx_new` で行う。
pub fn new_workbook() -> Result<Workbook, OpenError> {
    Ok(Workbook {
        save_target: Default::default(),
        precision: Default::default(),
        past_names: Default::default(),
        model: Model::new_empty("book", "en", "UTC", "en").map_err(OpenError::Xlsx)?,
        dirty: BTreeSet::new(),
        frozen: BTreeMap::new(),
        warnings: Vec::new(),
        prints: Vec::new(),
        history: Default::default(),
        charts: Vec::new(),
        pivots: Vec::new(),
    })
}

/// `workbook.xml` の `workbookPr date1904`。
fn is_date1904(pkg: &ppew_core::package::Package) -> bool {
    let xml = pkg.read_xml_part("/xl/workbook.xml").unwrap_or_default();
    let xml = String::from_utf8_lossy(&xml);
    ["date1904=\"1\"", "date1904=\"true\""]
        .iter()
        .any(|a| xml.contains(a))
}

/// .xlsx のバイト列を開く。先に上限つきで検証してから IronCalc に渡す（API-NOTES 2章 案A）。
pub fn open_xlsx_bytes(bytes: &[u8]) -> Result<Workbook, OpenError> {
    open_xlsx_bytes_with(bytes, &SmlLimits::default())
}

/// 上限を指定して開く（テストで小さくできる）。
pub fn open_xlsx_bytes_with(bytes: &[u8], limits: &SmlLimits) -> Result<Workbook, OpenError> {
    open_xlsx_vec_with(bytes.to_vec(), limits)
}

/// バイト列を渡して開く（`open_xlsx_bytes_with` と同じ。写しを作らない）。
pub fn open_xlsx_vec_with(bytes: Vec<u8>, limits: &SmlLimits) -> Result<Workbook, OpenError> {
    let pkg = open_package_bytes(bytes, &Limits::default()).map_err(OpenError::Package)?;
    guard::check_package(&pkg, limits)?;
    let pkg = match repair::repair(&pkg) {
        Some(b) => open_package_bytes(b, &Limits::default()).map_err(OpenError::Package)?,
        None => pkg,
    };
    let fixed = relative_comment_targets(&pkg);
    let bytes = fixed.as_deref().unwrap_or_else(|| pkg.raw_bytes());
    let r = catch_unwind(AssertUnwindSafe(|| {
        let wb = ironcalc::import::load_from_xlsx_bytes(bytes, "book", "en", "UTC")
            .map_err(|e| OpenError::Xlsx(e.to_string()))?;
        let mut wb = wb;
        wb.settings.date1904 = is_date1904(&pkg);
        Model::from_workbook(wb, "en")
            .map(|model| Workbook {
                save_target: Default::default(),
                precision: Default::default(),
                past_names: Default::default(),
                model,
                dirty: BTreeSet::new(),
                frozen: BTreeMap::new(),
                warnings: Vec::new(),
                prints: Vec::new(),
                history: Default::default(),
                charts: Vec::new(),
                pivots: Vec::new(),
            })
            .map(|mut wb| {
                let unsaved = unsaved_formulas(&pkg);
                wb.freeze_unevaluable(&unsaved);
                // openpyxl などは数式の計算値を保存しない。そのままだと 0 に見えるので、開くときに
                // 1回だけ計算する（保存値がそろっている本は計算しない。dirty にも入れない）
                if !unsaved.is_empty() {
                    wb.model.evaluate();
                }
                wb.warn_unread_conditional_formats(&pkg);
                wb.read_print_setups(&pkg);
                wb.read_auto_filters(&pkg);
                wb.keep_open_cond();
                wb.read_validations(&pkg);
                wb.read_charts(&pkg, limits);
                wb.read_sheet_extras(&pkg);
                wb.keep_open_charts();
                wb.read_pivots(&pkg, limits);
                wb.read_precision(&pkg);
                wb.history.opening = view_save::read_opening(&pkg);
                wb
            })
            .map_err(OpenError::Xlsx)
    }));
    r.unwrap_or(Err(OpenError::Panicked))
}

/// IronCalc 0.9.1 はコメントの関係の絶対パス（openpyxl が書く `/xl/comments/…`）を開けないので、
/// IronCalc に渡す写しだけ相対パスにする。直す所が無ければ None。保存は元のバイト列を使う。
fn relative_comment_targets(pkg: &ppew_core::package::Package) -> Option<Vec<u8>> {
    use quick_xml::events::Event;
    let mut changes = ppew_ooxml::PartChanges::new();
    for name in pkg
        .part_names()
        .filter(|n| n.contains("/worksheets/_rels/"))
    {
        let Ok(mut xml) = pkg.read_xml_part(name).map(String::from_utf8) else {
            continue;
        };
        let Ok(text) = &mut xml else { continue };
        let mut targets = Vec::new();
        let mut r = quick_xml::Reader::from_str(text);
        loop {
            match r.read_event() {
                Ok(Event::Start(e) | Event::Empty(e)) => {
                    let get = |k: &str| {
                        let a = e.try_get_attribute(k).ok().flatten()?;
                        String::from_utf8(a.value.into_owned()).ok()
                    };
                    if get("Type").is_some_and(|t| t.ends_with("comments"))
                        && let Some(t) = get("Target").filter(|t| t.starts_with("/xl/"))
                    {
                        targets.push(t);
                    }
                }
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
        if targets.is_empty() {
            continue;
        }
        for t in targets {
            let relative = t.replacen("/xl/", "../", 1);
            for q in ['"', '\''] {
                *text = text.replace(&format!("{q}{t}{q}"), &format!("{q}{relative}{q}"));
            }
        }
        changes.insert(name.to_string(), std::mem::take(text).into_bytes());
    }
    if changes.is_empty() {
        return None;
    }
    ppew_ooxml::save_with_changes_to_vec(pkg, &changes).ok()
}

/// 計算値が保存されていない数式セル（`<v>` が無い・空。文字列の式の空 `<v>` は空文字という値）。
/// 読めない部品は飛ばす（中身の検査は `guard::check_package` が済ませている）。
fn unsaved_formulas(pkg: &ppew_core::package::Package) -> HashSet<(u32, i32, i32)> {
    use quick_xml::events::Event;
    let mut out = HashSet::new();
    let Ok(paths) = save::sheet_paths(pkg) else {
        return out;
    };
    for (sheet, path) in (0u32..).zip(&paths) {
        let Ok(xml) = pkg.read_xml_part(path) else {
            continue;
        };
        let mut r = quick_xml::Reader::from_reader(xml.as_slice());
        // (セル, t="str", <f> がある, 値がある)
        let (mut cell, mut in_v) = (None, false);
        loop {
            let ev = r.read_event();
            // `<v/>` は中身が無い（後ろの改行を値と数えない）
            let open = matches!(ev, Ok(Event::Start(_)));
            match ev {
                Ok(Event::Start(e) | Event::Empty(e)) => match e.local_name().as_ref() {
                    b"c" => {
                        let get = |k: &str| e.try_get_attribute(k).ok().flatten();
                        let pos = get("r").and_then(|a| {
                            let r = std::str::from_utf8(&a.value).ok()?;
                            let row = r.trim_start_matches(|c: char| c.is_ascii_alphabetic());
                            Some((row.parse::<i32>().ok()?, save::col_index(r)))
                        });
                        let text = get("t").is_some_and(|a| a.value.as_ref() == b"str");
                        cell = pos.map(|p| (p, text, false, false));
                    }
                    b"f" => cell.iter_mut().for_each(|c| c.2 = true),
                    b"v" => {
                        in_v = open;
                        cell.iter_mut().for_each(|c| c.3 |= c.1);
                    }
                    _ => {}
                },
                Ok(Event::Text(_) | Event::GeneralRef(_) | Event::CData(_)) if in_v => {
                    cell.iter_mut().for_each(|c| c.3 = true);
                }
                Ok(Event::End(e)) => match e.local_name().as_ref() {
                    b"v" => in_v = false,
                    b"c" => {
                        if let Some(((row, col), _, true, false)) = cell.take() {
                            out.insert((sheet, row, col));
                        }
                    }
                    _ => {}
                },
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
    }
    out
}

fn plain(v: ironcalc::base::cell::CellValue) -> Value {
    use ironcalc::base::cell::CellValue;
    match v {
        CellValue::Number(n) => Value::Number(n),
        CellValue::String(s) => Value::Text(s),
        CellValue::Boolean(b) => Value::Bool(b),
        _ => Value::Empty,
    }
}

impl Workbook {
    /// 循環参照になっている数式セルの警告（シート・行・列の順）。
    /// 値だけを見る（`formula_cells` のように数式を文字列に戻さない。入力のたびに呼ぶので重い。AC-032）。
    pub fn circular_cells(&self) -> Vec<Warning> {
        let circ = Value::Error("#CIRC!".into());
        let mut out = Vec::new();
        for (i, ws) in self.model.workbook.worksheets.iter().enumerate() {
            let sheet = i as u32;
            // 数式のセルは shared_formulas の番号を持つので、空なら数式が無い（毎回の操作で全セルをなめない）
            // shortcut: 数式のあるシートは操作のたびに全セルをなめる（10 万セルで約 0.3ms）。続けて何万回も
            // 当てる操作で困ったら、数式のセルの位置を控えて引く
            if ws.shared_formulas.is_empty() {
                continue;
            }
            for (row, col, cell) in ws.sheet_data.cells() {
                let computed = match &*cell {
                    Cell::CellFormula { v, .. } | Cell::ArrayFormula { v, .. } => {
                        matches!(v, FormulaValue::Error { ei, .. } if *ei == ironcalc::base::expressions::token::Error::CIRC)
                    }
                    _ => continue,
                };
                // formula_cells と同じく、固定した保存値があればそれが値
                let is_circ = match self.saved((sheet, row, col)) {
                    Some(fv) => *fv == circ,
                    None => computed,
                };
                if is_circ {
                    out.push((sheet, row, col));
                }
            }
        }
        out.sort_unstable();
        out.into_iter()
            .map(|(sheet, row, col)| Warning::Circular { sheet, row, col })
            .collect()
    }

    /// 評価しない（読み込み時の保存値を表示する）未対応の関数のセル。
    /// 開いた後に入力した未対応の関数のセルも入る（値は IronCalc の計算）。
    pub fn unsupported_function_cells(&self) -> Vec<(u32, i32, i32)> {
        let f = self.frozen.iter();
        f.filter(|(_, (_, k))| matches!(k, FrozenKind::Unsupported | FrozenKind::Typed))
            .map(|(p, _)| *p)
            .collect()
    }

    /// 評価しない外部参照のセル。
    pub fn external_ref_cells(&self) -> Vec<(u32, i32, i32)> {
        self.frozen_of(FrozenKind::External)
    }

    /// 評価しない Web 関数のセル。
    pub fn web_function_cells(&self) -> Vec<(u32, i32, i32)> {
        self.frozen_of(FrozenKind::Web)
    }

    fn frozen_of(&self, kind: FrozenKind) -> Vec<(u32, i32, i32)> {
        let f = self.frozen.iter();
        f.filter(|(_, (_, k))| *k == kind)
            .map(|(p, _)| *p)
            .collect()
    }

    /// 開いた時から中身を変えたセルのある行（シート, 0 始まりの行）。並びはシート・行の順で重複なし。
    /// 往復保存が自動の行の高さ（`save_xlsx_preserving_with_heights` の `auto_heights`）を書くのは
    /// この行だけなので、画面はこの行だけ測って渡せばよい。保存しても空にならない（保存は毎回
    /// 開いた時のバイト列から作るため。D-043）。元に戻して開いた時と同じになった行は外れる。
    pub fn edited_rows(&self) -> Vec<(u32, u32)> {
        let mut out: Vec<(u32, u32)> = self
            .dirty
            .iter()
            .map(|&(s, r, _)| (s, r))
            .chain(self.wide_sheets().into_iter().flat_map(|s| {
                self.wide_rows(s)
                    .into_iter()
                    .flat_map(move |(a, b)| (a..=b).map(move |r| (s, r)))
            }))
            .filter_map(|(s, r)| Some((s, u32::try_from(r).ok()?.checked_sub(1)?)))
            .collect();
        // 並んだ列が2本（dirty と長方形の行）つながった形なので、並びを見つける安定な並べ替えが速い
        out.sort();
        out.dedup();
        out
    }

    /// 保存で `<v>` を書き換えてはいけないセルか。
    pub(crate) fn is_frozen(&self, sheet: u32, row: i32, col: i32) -> bool {
        self.saved((sheet, row, col)).is_some()
    }

    /// 評価しないセルの読み込み時の保存値（`FrozenKind::Typed` は保存値が無いので None）。
    pub(crate) fn saved(&self, pos: (u32, i32, i32)) -> Option<&Value> {
        let (v, k) = self.frozen.get(&pos)?;
        (*k != FrozenKind::Typed).then_some(v)
    }

    /// 入力したセルが IronCalc に無い関数の数式なら、未対応の関数の印を付ける。
    pub(crate) fn mark_typed(&mut self, pos: (u32, i32, i32)) {
        // 文字として入れた `'=AGGREGATE(1)` などは数式でないので None
        let f = self.model.get_cell_formula(pos.0, pos.1, pos.2);
        let Some(f) = f.ok().flatten() else {
            return;
        };
        if !self.frozen.contains_key(&pos) && classify(&f) == Some(FrozenKind::Unsupported) {
            self.frozen.insert(pos, (Value::Empty, FrozenKind::Typed));
        }
    }

    /// 数式セルの式（`=…`）。IronCalc が小文字にした関数名を戻す（fn_case.rs）。`save` なら `<f>` に書く形:
    /// IronCalc の書き出しと同じ `to_excel_string` で、Excel 2010 以降の関数に `_xlfn.`、LET・LAMBDA の
    /// 変数に `_xlpm.` を付ける（一覧は ironcalc_base-0.9.1 functions/mod.rs:2125 `to_xlsx_string`。
    /// MS-XLSX 2.2.2 の future function）。読み込みでは IronCalc の解析が `_xlfn.` を外す（parser/mod.rs:978）。
    pub(crate) fn formula_text(
        &self,
        sheet: u32,
        row: i32,
        col: i32,
        save: bool,
    ) -> Option<String> {
        let node = self.cell_node(sheet, row, col);
        let names = || node.map_or_else(Vec::new, fn_case::fn_names);
        let f = match (save, node, self.model.workbook.worksheet(sheet)) {
            (true, Some(n), Ok(ws)) => {
                let ctx = ironcalc::base::expressions::types::CellReferenceRC {
                    sheet: ws.get_name(),
                    row,
                    column: col,
                };
                let f = ironcalc::base::expressions::parser::stringify::to_excel_string(n, &ctx);
                format!("={f}")
            }
            _ => self
                .model
                .get_cell_formula(sheet, row, col)
                .ok()
                .flatten()?,
        };
        Some(fn_case::restore(&f, names, save))
    }

    /// 数式セルの式の木。
    pub(crate) fn cell_node(
        &self,
        sheet: u32,
        row: i32,
        col: i32,
    ) -> Option<&ironcalc::base::expressions::parser::Node> {
        let ws = self.model.workbook.worksheet(sheet).ok()?;
        let i = ws.cell(row, col)?.get_formula()?;
        let f = self.model.parsed_formulas.get(sheet as usize)?;
        f.get(i as usize).map(|(n, _)| &**n)
    }

    /// IronCalc が読めなかった条件付き書式の規則があれば警告（保存は元の XML のまま）。
    fn warn_unread_conditional_formats(&mut self, pkg: &ppew_core::package::Package) {
        let Ok(paths) = save::sheet_paths(pkg) else {
            return;
        };
        let (mut in_xml, mut loaded) = (0, 0);
        for (i, path) in paths.iter().enumerate() {
            let Ok(b) = pkg.read_xml_part(path) else {
                continue;
            };
            in_xml += String::from_utf8_lossy(&b).matches("<cfRule ").count();
            loaded += self
                .model
                .workbook
                .worksheet(i as u32)
                .map_or(0, |w| w.conditional_formatting.len());
        }
        if in_xml > loaded {
            self.warnings
                .push("条件付き書式の一部は表示のみ・未対応です".to_string());
        }
    }

    /// 読み込み直後（未評価）に、外部参照・Web 関数・未対応の関数のセルを控える。
    /// 分類は関数名と `[数字]` だけを見て位置で変わらないので、数式の番号ごとに最初のセルで1回だけ
    /// 文字にする（共有数式を何万セルに置いても文字にするのは番号の数だけ）。
    fn freeze_unevaluable(&mut self, unsaved: &HashSet<(u32, i32, i32)>) {
        let mut hit = Vec::new();
        let names = self.sheet_names();
        for (i, ws) in self.model.workbook.worksheets.iter().enumerate() {
            let sheet = i as u32;
            let mut kinds = HashMap::new();
            for (row, col, cell) in ws.sheet_data.cells() {
                let Some(f) = cell.get_formula() else {
                    continue;
                };
                let plain_cell = matches!(*cell, Cell::CellFormula { .. });
                let k = *kinds.entry((f, plain_cell)).or_insert_with(|| {
                    let text = self.formula_text(sheet, row, col, false)?;
                    classify(&text).or_else(|| {
                        // IronCalc が読めない式と 3D 参照は、計算すると違う値になる
                        let unread = matches!(
                            self.cell_node(sheet, row, col),
                            Some(Node::ParseErrorKind { .. })
                        );
                        // 配列数式でない SUMIF の条件が複数セル: IronCalc は広げようとして #VALUE!
                        let spills = plain_cell
                            && self
                                .cell_node(sheet, row, col)
                                .is_some_and(has_sumif_range_criteria);
                        (unread || spills || spans_sheets(&text, &names))
                            .then_some(FrozenKind::Unsupported)
                    })
                });
                if let Some(k) = k {
                    hit.push((
                        sheet,
                        row,
                        col,
                        self.formula_value(sheet, row, col, &cell),
                        k,
                    ));
                }
            }
        }
        for (sheet, row, col, v, k) in hit {
            // 保存値の無いセルは読み込んだ 0 を控えない。未対応の関数は入力したのと同じ扱い
            let (v, k) = match (unsaved.contains(&(sheet, row, col)), k) {
                (false, k) => (v, k),
                (true, FrozenKind::Unsupported) => (Value::Empty, FrozenKind::Typed),
                (true, k) => (Value::Empty, k),
            };
            self.frozen.insert((sheet, row, col), (v, k));
        }
        let has = |k| self.frozen.values().any(|(_, f)| *f == k);
        if has(FrozenKind::External) {
            self.warnings
                .push("外部参照は保存された値を表示しています（読み直すにはコマンド検索の「外部参照を更新」）".into());
        }
        if has(FrozenKind::Web) {
            self.warnings
                .push("Web 関数は更新しません（保存された値を表示します）".into());
        }
    }

    /// 保存の入口（`save_xlsx_preserving_with_heights`・`save_xlsx_new`・`save_csv_checked` など）に
    /// そのまま渡せる写し。裏のスレッドで保存するために使う（`Workbook` は `Send`）。元に戻す・やり直すの
    /// 履歴は持たない（写しの編集・元に戻すはしない前提）。計算の panic で戻せなかった本の写しは、
    /// 元と同じく保存を断る。
    ///
    /// 数式の木を作り直すので [`on_calc_stack`] の上で作る。写しを捨てるのも数式の木を辿るので、
    /// 写しは `CALC_STACK_BYTES` のスタックのスレッドで保存して、そのスレッドで捨てる。
    pub fn save_copy(&self) -> Result<Workbook, CalcPanicked> {
        on_calc_stack(|| {
            catch_unwind(AssertUnwindSafe(|| {
                Model::from_workbook(self.model.workbook.clone(), "en")
            }))
            .map_err(|_| CalcPanicked)?
            .map_err(|_| CalcPanicked)
            .map(|mut model| {
                model.pinned = self.model.pinned.clone();
                model
            })
            .map(|model| Workbook {
                save_target: Default::default(),
                model,
                dirty: self.dirty.clone(),
                warnings: self.warnings.clone(),
                frozen: self.frozen.clone(),
                prints: self.prints.clone(),
                history: self.history.without_steps(),
                charts: self.charts.clone(),
                pivots: self.pivots.clone(),
                past_names: self.past_names.clone(),
                precision: self.precision.copy(),
            })
        })?
    }

    /// 保存で式を書き直すシート名（`stale` と、開いた後に使われなくなった名前）。
    pub(crate) fn stale_names(&self, stale: &[String]) -> Vec<String> {
        let gone = self.past_names.iter().cloned();
        stale.iter().cloned().chain(gone).collect()
    }

    /// 全数式を再計算する。
    pub fn recalculate(&mut self) -> Result<(), CalcPanicked> {
        self.precision.forget();
        self.pin_frozen();
        catch_unwind(AssertUnwindSafe(|| self.model.evaluate())).map_err(|_| CalcPanicked)
    }

    /// `changed` のセルだけを変えた後の再計算。結果は `recalculate` と同じで、依存するセルだけを計算する。
    fn recalculate_changed(&mut self, changed: &[(u32, i32, i32)]) -> Result<(), CalcPanicked> {
        self.precision.forget();
        self.pin_frozen();
        catch_unwind(AssertUnwindSafe(|| self.model.evaluate_changed(changed)))
            .map_err(|_| CalcPanicked)
    }

    /// 保存値を見せるセルを計算の側にも固定する。固定しないと、再計算のたびにそれを参照する式がエラーになる。
    fn pin_frozen(&mut self) {
        use ironcalc::base::Pinned;
        self.model.pinned = self
            .frozen
            .iter()
            .filter(|(_, (_, k))| *k != FrozenKind::Typed)
            .map(|(p, (v, _))| {
                let v = match v {
                    Value::Empty => Pinned::Empty,
                    Value::Number(n) => Pinned::Number(*n),
                    Value::Text(s) => Pinned::String(s.clone()),
                    Value::Bool(b) => Pinned::Boolean(*b),
                    Value::Error(e) => Pinned::Error(e.clone()),
                };
                (*p, v)
            })
            .collect();
    }

    /// セルの現在の値（範囲外・空は `Empty`）。
    pub fn value(&self, sheet: u32, row: i32, col: i32) -> Value {
        if let Some(v) = self.saved((sheet, row, col)) {
            return v.clone();
        }
        match self.model.get_cell_value_by_index(sheet, row, col) {
            Ok(v) => plain(v),
            Err(_) => Value::Empty,
        }
    }

    /// 中身のあるセルの `((行, 列), 値)`（0 始まり・行と列の順）。全部のセルの値を読むときは、
    /// `non_empty_cells` と `value` を組み合わせるより速い（1件ごとにセルを引き直さない。AC-032）。
    pub fn cell_values(&self, sheet: u32) -> impl Iterator<Item = ((u32, u32), Value)> + '_ {
        // 言語はエラーの文字にだけ効く。このクレートは本をいつも "en"（既定）で作る。
        let language = ironcalc::base::language::get_default_language();
        let strings = &self.model.workbook.shared_strings;
        self.model
            .workbook
            .worksheet(sheet)
            .ok()
            .into_iter()
            .flat_map(|ws| ws.sheet_data.cells())
            .map(move |(r, c, cell)| {
                let v = match self.saved((sheet, r, c)) {
                    Some(v) => v.clone(),
                    None => plain(cell.value(strings, language)),
                };
                (((r - 1).max(0) as u32, (c - 1).max(0) as u32), v)
            })
    }

    /// 使用範囲 `(最終行, 最終列)`（1 始まり）。空のシート・範囲外のシートは `(0, 0)`。
    pub fn sheet_dims(&self, sheet: u32) -> (i32, i32) {
        let Ok(ws) = self.model.workbook.worksheet(sheet) else {
            return (0, 0);
        };
        // 範囲の書式の長方形も使用範囲に入れる（セルを作るやり方では長方形にセルがあった）
        let wide = self.wide_extent(sheet);
        if ws.sheet_data.cells().next().is_none() {
            return wide.unwrap_or((0, 0));
        }
        let d = ws.dimension();
        let (r, c) = wide.unwrap_or((0, 0));
        (d.max_row.max(r), d.max_column.max(c))
    }

    /// 画面に出す文字（数式は計算結果。数値形式は IronCalc の整形）。範囲外は空文字。
    pub fn cell_text(&self, sheet: u32, row: i32, col: i32) -> String {
        if !in_grid(row, col) {
            return String::new();
        }
        match self.saved((sheet, row, col)) {
            Some(Value::Number(n)) => return n.to_string(),
            Some(Value::Text(t)) => return t.clone(),
            Some(Value::Bool(b)) => return b.to_string().to_uppercase(),
            Some(Value::Error(e)) => return e.clone(),
            _ => {}
        }
        if let Some(t) = self.number_text(sheet, row, col) {
            return t;
        }
        self.model
            .get_formatted_cell_value(sheet, row, col)
            .unwrap_or_default()
    }

    /// 数値のセルの表示。IronCalc の `get_formatted_cell_value` と同じ呼び出しで、丸めと
    /// 負の符号を Excel に合わせる（round.rs）。数値でない・引けないときは `None`。
    fn number_text(&self, sheet: u32, row: i32, col: i32) -> Option<String> {
        use ironcalc::base::cell::CellValue;
        let Ok(CellValue::Number(v)) = self.model.get_cell_value_by_index(sheet, row, col) else {
            return None;
        };
        let fmt = self.model.get_style_for_cell(sheet, row, col).ok()?.num_fmt;
        let locale = ironcalc::base::locale::get_locale(&self.model.get_locale()).ok()?;
        let _date = self.model.date_scope();
        Some(round::format_text(v, &fmt, locale))
    }

    /// 数式バーに出す入力（数式は `=…`、定数はそのまま）。範囲外は空文字。
    pub fn cell_input(&self, sheet: u32, row: i32, col: i32) -> String {
        if !in_grid(row, col) {
            return String::new();
        }
        if let Some(f) = self.formula_text(sheet, row, col, false) {
            return f;
        }
        if let Some(t) = self.date_input(sheet, row, col) {
            return t;
        }
        self.model
            .get_localized_cell_content(sheet, row, col)
            .unwrap_or_default()
    }

    /// 年を出さない日付（`m"月"d"日"` など）は、打ち直しても年が変わらないように年を付けて返す。
    fn date_input(&self, sheet: u32, row: i32, col: i32) -> Option<String> {
        use ironcalc::base::cell::CellValue;
        let fmt = self.model.get_style_for_cell(sheet, row, col).ok()?.num_fmt;
        let fmt = fmt.to_ascii_lowercase();
        if !fmt.contains('d') || fmt.contains('y') || fmt.contains('h') {
            return None;
        }
        let Ok(CellValue::Number(v)) = self.model.get_cell_value_by_index(sheet, row, col) else {
            return None;
        };
        if v.fract() != 0.0 {
            return None;
        }
        let locale = ironcalc::base::locale::get_locale(&self.model.get_locale()).ok()?;
        let _date = self.model.date_scope();
        Some(round::format_text(v, "yyyy/m/d", locale))
    }

    /// CSV に書く日付・時刻の文字（1枚目）。日付でも時刻でもない形式なら None。
    pub(crate) fn date_field(&self, sheet: u32, row: i32, col: i32) -> Option<String> {
        let fmt = self.model.get_style_for_cell(sheet, row, col).ok()?.num_fmt;
        let fmt = fmt.to_ascii_lowercase();
        let value = self.value(sheet, row, col);
        // 「円」「△」は見た目のまま書き戻す（数だけにすると単位や印が消える）
        if matches!(value, Value::Number(_)) && fmt.contains(['円', '△', '▲']) {
            return Some(self.cell_text(sheet, row, col));
        }
        let negative = matches!(value, Value::Number(n) if n < 0.0);
        if negative || fmt == "general" || !fmt.contains(['y', 'd', 'h']) {
            return None;
        }
        Some(
            self.date_input(sheet, row, col)
                .unwrap_or_else(|| self.cell_text(sheet, row, col)),
        )
    }

    /// 取り込めなかった要素の警告（.xlsx では空）。
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// シートの表示の状態（`sheet_names()` と同じ番号）。範囲外は None。
    pub fn sheet_visibility(&self, sheet: u32) -> Option<SheetVisibility> {
        use ironcalc::base::types::SheetState;
        Some(match self.model.workbook.worksheet(sheet).ok()?.state {
            SheetState::Visible => SheetVisibility::Visible,
            SheetState::Hidden => SheetVisibility::Hidden,
            SheetState::VeryHidden => SheetVisibility::VeryHidden,
        })
    }

    /// シートの見出しの色（0xRRGGBB。テーマの色と tint は解いた値）。色が無い・範囲外は None。
    /// tint は IronCalc の計算（HSL を整数の百分率で丸めるので Excel と 1 ずれることがある）。
    pub fn sheet_tab_color(&self, sheet: u32) -> Option<u32> {
        self.rgb(&self.model.workbook.worksheet(sheet).ok()?.color)
    }

    /// ファイルに書いてある、最後に見ていた場所（.xlsx を開いた本だけ）。
    pub fn opening_view(&self) -> Option<OpeningView> {
        self.history.opening
    }

    pub fn sheet_names(&self) -> Vec<String> {
        self.model
            .workbook
            .worksheets
            .iter()
            .map(|s| s.name.clone())
            .collect()
    }

    /// 数式セルの値（控えた値があればそれ、無ければ保存された計算結果。数式でなければ空）。
    fn formula_value(&self, sheet: u32, row: i32, col: i32, cell: &Cell) -> Value {
        if let Some(fv) = self.saved((sheet, row, col)) {
            return fv.clone();
        }
        match cell {
            Cell::CellFormula { v, .. } | Cell::ArrayFormula { v, .. } => match v {
                FormulaValue::Unevaluated => Value::Empty,
                FormulaValue::Boolean(b) => Value::Bool(*b),
                FormulaValue::Number(n) => Value::Number(*n),
                FormulaValue::Text(t) => Value::Text(t.clone()),
                FormulaValue::Error { ei, .. } => Value::Error(ei.to_string()),
            },
            _ => Value::Empty,
        }
    }

    /// 数式セルの一覧（シート・行・列の順）。値は直前の再計算（または読み込んだ保存値）。
    pub fn formula_cells(&self) -> Vec<FormulaCell> {
        let mut out = Vec::new();
        for (i, ws) in self.model.workbook.worksheets.iter().enumerate() {
            let sheet = i as u32;
            for (row, col, cell) in ws.sheet_data.cells() {
                if cell.get_formula().is_none() {
                    continue;
                }
                let value = self.formula_value(sheet, row, col, &cell);
                let formula = self
                    .formula_text(sheet, row, col, false)
                    .unwrap_or_default();
                out.push(FormulaCell {
                    sheet,
                    row,
                    col,
                    formula,
                    value,
                });
            }
        }
        out.sort_by_key(|c| (c.sheet, c.row, c.col));
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn blank() -> Workbook {
        new_workbook().unwrap()
    }

    #[test]
    fn classify_ignores_string_literals_and_lookalikes() {
        assert_eq!(classify("=\"WEBSERVICE(\""), None);
        assert_eq!(classify("=\"[1]A1\"&A1"), None);
        assert_eq!(classify("=X.RTD(1)"), None);
        assert_eq!(classify("=MY_RTD(1)"), None);
        assert_eq!(classify("=RTD2(1)"), None);
        assert_eq!(classify("=T[1x]"), None);
        assert_eq!(classify("=T[]"), None);
        assert_eq!(classify("=rtd(1)"), Some(FrozenKind::Web));
        assert_eq!(classify("=[12]Sheet1!A1"), Some(FrozenKind::External));
        assert_eq!(
            classify("=AGGREGATE(9,0,A1)"),
            Some(FrozenKind::Unsupported)
        );
        assert_eq!(
            classify("=_xlfn._xlws.aggregate(9,0,A1)"),
            Some(FrozenKind::Unsupported)
        );
        assert_eq!(classify("=X._xlfn.AGGREGATE(1)"), None);
    }

    #[test]
    fn out_of_grid_is_empty_text() {
        let mut wb = blank();
        let x = || (Value::Text("x".into()), FrozenKind::External);
        for p in [(0, 0, 1), (0, 1, 0), (0, 1_048_577, 1), (0, 1, 16_385)] {
            wb.frozen.insert(p, x());
            assert_eq!(wb.cell_text(p.0, p.1, p.2), "", "{p:?}");
        }
        wb.frozen.insert((0, 1_048_576, 16_384), x());
        assert_eq!(wb.cell_text(0, 1_048_576, 16_384), "x");
    }

    #[test]
    fn unsupported_function_alone_gives_no_external_or_web_warning() {
        let mut wb = blank();
        wb.set_input(0, 1, 1, "=AGGREGATE(9,0,B1)").unwrap();
        wb.freeze_unevaluable(&HashSet::new());
        assert_eq!(wb.unsupported_function_cells(), vec![(0, 1, 1)]);
        assert!(wb.warnings().is_empty(), "{:?}", wb.warnings());
    }

    #[test]
    fn circular_cells_sees_saved_values_and_sorts_by_sheet() {
        let mut wb = blank();
        wb.model.add_sheet("S2").unwrap();
        wb.set_input(1, 2, 2, "=B2").unwrap();
        wb.set_input(0, 3, 1, "=A3").unwrap();
        wb.set_input(0, 1, 1, "=A1").unwrap();
        wb.set_input(0, 5, 1, "=1+1").unwrap();
        wb.set_input(0, 6, 1, "=A6").unwrap();
        wb.set_input(0, 7, 1, "=A7").unwrap();
        // 保存値が #CIRC! なら計算が 2 でも循環、保存値が数なら計算が #CIRC! でも循環でない。
        let k = FrozenKind::External;
        wb.frozen
            .insert((0, 5, 1), (Value::Error("#CIRC!".into()), k));
        wb.frozen.insert((0, 6, 1), (Value::Number(1.0), k));
        // Typed は保存値を見ない（計算の #CIRC! のまま）。
        wb.frozen
            .insert((0, 7, 1), (Value::Number(1.0), FrozenKind::Typed));
        let c = |sheet, row, col| Warning::Circular { sheet, row, col };
        let want = vec![c(0, 1, 1), c(0, 3, 1), c(0, 5, 1), c(0, 7, 1), c(1, 2, 2)];
        assert_eq!(wb.circular_cells(), want);
        let slow: Vec<Warning> = wb
            .formula_cells()
            .into_iter()
            .filter(|f| f.value == Value::Error("#CIRC!".into()))
            .map(|f| c(f.sheet, f.row, f.col))
            .collect();
        assert_eq!(slow, want);
    }

    #[test]
    fn boolean_input_is_bool_value() {
        let mut wb = blank();
        wb.set_input(0, 1, 1, "TRUE").unwrap();
        assert_eq!(wb.value(0, 1, 1), Value::Bool(true));
    }

    #[test]
    fn frozen_values_are_shown_as_saved() {
        let mut wb = blank();
        let k = FrozenKind::External;
        wb.frozen.insert((0, 1, 1), (Value::Number(1.5), k));
        wb.frozen.insert((0, 1, 2), (Value::Bool(false), k));
        wb.frozen
            .insert((0, 1, 3), (Value::Error("#N/A".into()), k));
        assert_eq!(wb.cell_text(0, 1, 1), "1.5");
        assert_eq!(wb.cell_text(0, 1, 2), "FALSE");
        assert_eq!(wb.cell_text(0, 1, 3), "#N/A");
    }
}

#[cfg(test)]
mod japanese_name_tests {
    use super::*;

    // D-172: 日本語で始まる定義された名前（見本 02_budget の形）を、入力でも開き直しでも計算する。
    #[test]
    fn japanese_defined_names_are_calculated() {
        let mut wb = new_workbook().unwrap();
        wb.set_input(0, 1, 1, "0.1").unwrap();
        wb.model
            .new_defined_name("税率", None, "Sheet1!$A$1")
            .unwrap();
        wb.set_input(0, 2, 1, "=税率*100").unwrap();
        assert_eq!(wb.value(0, 2, 1), Value::Number(10.0));
        let out = save_xlsx_new(&wb).unwrap();
        let mut again = open_xlsx_bytes(&out).unwrap();
        assert_eq!(again.cell_input(0, 2, 1), "=税率*100");
        again.set_input(0, 1, 1, "0.2").unwrap();
        assert_eq!(again.value(0, 2, 1), Value::Number(20.0));
    }
}

#[cfg(test)]
mod x_string_tests {
    #[test]
    fn text_that_looks_like_an_escape_survives_save() {
        let mut wb = crate::new_workbook().unwrap();
        wb.set_input(0, 1, 1, "x").unwrap();
        let base = crate::save_xlsx_new(&wb).unwrap();
        let mut w = crate::open_bytes(&base).unwrap();
        let typed = ["_x0041_", "a_x0041_x0042_b", "=\"_x0041_\""];
        for (i, t) in typed.iter().enumerate() {
            w.set_input(0, 1, i as i32 + 2, t).unwrap();
        }
        for out in [
            crate::save_xlsx_preserving(&base, &w).unwrap(),
            crate::save_xlsx_new(&w).unwrap(),
        ] {
            let back = crate::open_bytes(&out).unwrap();
            for (i, t) in typed.iter().enumerate() {
                assert_eq!(back.cell_input(0, 1, i as i32 + 2), *t);
            }
            assert_eq!(back.cell_text(0, 1, 4), "_x0041_");
        }
    }
}

#[cfg(test)]
mod circ_save_tests {
    #[test]
    fn circular_values_are_not_written_as_an_unknown_error() {
        let parts = |b: &[u8]| {
            let pkg = ppew_core::package::open_package_bytes(
                b.to_vec(),
                &ppew_core::package::Limits::default(),
            )
            .unwrap();
            String::from_utf8(pkg.read_part("/xl/worksheets/sheet1.xml").unwrap()).unwrap()
        };
        let mut wb = crate::new_workbook().unwrap();
        wb.set_input(0, 1, 1, "x").unwrap();
        let base = crate::save_xlsx_new(&wb).unwrap();
        let mut w = crate::open_bytes(&base).unwrap();
        w.set_input(0, 2, 1, "=B2").unwrap();
        w.set_input(0, 2, 2, "=A2").unwrap();
        for out in [
            crate::save_xlsx_preserving(&base, &w).unwrap(),
            crate::save_xlsx_new(&w).unwrap(),
        ] {
            let xml = parts(&out);
            assert!(!xml.contains("#CIRC!") && !xml.contains("t=\"e\""), "{xml}");
            // 開き直しても循環と分かる
            let back = crate::open_bytes(&out).unwrap();
            assert_eq!(back.circular_cells().len(), 2);
        }
    }
}

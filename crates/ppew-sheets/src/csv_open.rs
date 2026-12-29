//! CSV / TSV を開く・上書きする・.xls と .csv を .xlsx で別名保存する決まり（SH-M5-3c、AC-004・005・028）。
//! ウィンドウなしでテストできる。読み込みと書き出しは ppew-sml（値は数式として評価しない。D-038）。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ppew_sml::{CsvEncoding, CsvOptions, CsvSaveInfo, OpenError, SaveError, Workbook};

use crate::autosave::{self as au, Fail};
use crate::sheet_view::Doc;
use crate::ui_layout::OPEN_ERROR_TEXT;

/// SPEC 5章「CSV の文字コードが判定できない」。判定できるのは UTF-8・Shift_JIS だけなので、他は選んでもらう。
pub const MSG_NEED_ENCODING: &str = "文字コードを判定できませんでした。文字コードを選んでください";
/// 選んだ文字コードでも読めなかった。
pub const MSG_PICK_FAILED: &str = "この文字コードでは読めませんでした。別の文字コードを選ぶか「読めない文字を置き換える」を付けてください";
/// 読めなかった後に「読めない文字を置き換える」を付けた（付けてくださいとは言わない）。
pub const MSG_PICK_FAILED_REPLACING: &str =
    "この文字コードでは読めませんでした。このまま開くと読めない文字を置き換えます";
/// 行の上限で途中までしか読めなかった CSV（上書きすると残りが消える）。
pub const MSG_TRUNCATED: &str =
    "途中までしか読み込んでいない CSV には上書きしません。別名で保存してください";

/// CSV から開いた本の保存の情報（元の文字コード・区切り・置き換えた数・切れたか）。
#[derive(Debug)]
pub struct CsvFile {
    pub info: CsvSaveInfo,
    warned: bool,
}

impl CsvFile {
    /// CSV で落ちるものの知らせ（AC-005）。最初の1回だけ。
    /// CSV に上書きしない（切れた・置き換えた）なら .xlsx でしか保存しないので出さない。
    pub fn warning(&mut self, wb: &Workbook) -> Option<String> {
        if std::mem::replace(&mut self.warned, true) || self.info.truncated {
            return None;
        }
        ppew_sml::check_csv_overwrite(&self.info).ok()?;
        ppew_sml::csv_save_warning(wb)
    }
}

/// 文字コードを選ぶ欄（NeedEncoding のとき。SPEC 5章）。選んだ設定で開き直す。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EncodingPick {
    pub path: PathBuf,
    /// `CsvEncoding::ALL` の位置。
    pub choice: usize,
    /// 読めない文字を U+FFFD に置き換える（置き換えたら上書きしない。D-065）。
    pub replace: bool,
    /// 区切り。None は先頭の行から判定する。
    pub delimiter: Option<u8>,
    /// 選んだ設定でも読めなかった。
    pub failed: bool,
}

impl EncodingPick {
    pub fn options(&self) -> CsvOptions {
        CsvOptions {
            encoding: CsvEncoding::ALL.get(self.choice).copied(),
            delimiter: self.delimiter,
            replace_invalid: self.replace,
        }
    }

    /// 欄の文（問いなので赤字にしない）。
    pub fn message(&self) -> &'static str {
        if self.failed && self.replace {
            MSG_PICK_FAILED_REPLACING
        } else if self.failed {
            MSG_PICK_FAILED
        } else {
            MSG_NEED_ENCODING
        }
    }

    /// ↑↓: 選ぶ文字コードを1つ動かす（端で止まる）。
    pub fn step(&mut self, down: bool) {
        let last = CsvEncoding::ALL.len() - 1;
        self.choice = if down {
            (self.choice + 1).min(last)
        } else {
            self.choice.saturating_sub(1).min(last)
        };
    }
}

/// 読み込みの画面で選べる区切り（値・ボタンの id・名前）。
pub const DELIMITERS: [(Option<u8>, &str, &str); 4] = [
    (None, "csv-delim-auto", "自動"),
    (Some(b','), "csv-delim-comma", "カンマ"),
    (Some(b';'), "csv-delim-semicolon", "セミコロン"),
    (Some(b'\t'), "csv-delim-tab", "タブ"),
];

/// 起動画面と文字コードを選ぶ欄のキー（画面の入れ物で受ける。ボタンの Enter・Space は GPUI がボタンに渡す）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartKey {
    /// Tab・Shift+Tab（起動画面は ↑↓ も）: ボタンを順に選ぶ。
    Focus { back: bool },
    /// ⌘O（Ctrl+O）、起動画面で入れ物に焦点があるときの Enter: ファイルの選択画面。
    PromptOpen,
    /// 文字コードの欄の ↑↓: 選ぶ文字コードを動かす。
    Choice { down: bool },
    /// 文字コードの欄の Space: 「読めない文字を置き換える」を切り替える。
    ToggleReplace,
    /// 文字コードの欄の Enter: 選んだ文字コードで開く。
    OpenPicked,
    /// 文字コードの欄の Esc: やめて起動画面へ。
    Cancel,
}

/// `picking` は文字コードの欄か、`on_button` はボタンに焦点があるか（そのときの Enter・Space はボタンのもの）。
pub fn start_key(
    key: &str,
    shift: bool,
    secondary: bool,
    picking: bool,
    on_button: bool,
) -> Option<StartKey> {
    if secondary {
        return (key == "o").then_some(StartKey::PromptOpen);
    }
    Some(match key {
        "tab" => StartKey::Focus { back: shift },
        "up" | "down" if picking => StartKey::Choice {
            down: key == "down",
        },
        "up" | "down" => StartKey::Focus { back: key == "up" },
        "escape" if picking => StartKey::Cancel,
        "enter" | "space" if on_button => return None,
        "enter" if picking => StartKey::OpenPicked,
        "enter" => StartKey::PromptOpen,
        "space" if picking => StartKey::ToggleReplace,
        _ => return None,
    })
}

/// 開けなかったとき、文字コードを選ぶ欄を出すか（`err` が NeedEncoding のときだけ）。
/// 同じファイルを選び直して開けなかったときは前の選択を残す。
pub fn pick_after_error(
    path: PathBuf,
    err: &str,
    prev: Option<EncodingPick>,
) -> Option<EncodingPick> {
    if err != MSG_NEED_ENCODING {
        return None;
    }
    Some(match prev {
        Some(p) if p.path == path => EncodingPick { failed: true, ..p },
        // UTF-8・Shift_JIS は判定で読めなかったので、最初は EUC-JP を選んでおく。
        _ => EncodingPick {
            path,
            choice: first_choice(),
            ..EncodingPick::default()
        },
    })
}

fn first_choice() -> usize {
    CsvEncoding::ALL
        .iter()
        .position(|e| *e == CsvEncoding::EucJp)
        .unwrap_or_default()
}

/// 読み直すときの設定（CSV は開いたときの文字コード・区切り・置き換えのまま。ほかは既定）。
pub fn reopen_options(doc: Option<&Doc>) -> CsvOptions {
    match doc.and_then(|d| d.csv.as_ref()) {
        Some(c) => CsvOptions {
            encoding: Some(c.info.encoding),
            delimiter: Some(c.info.delimiter),
            replace_invalid: c.info.replaced > 0,
        },
        None => CsvOptions::default(),
    }
}

fn is_csv_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("csv") || e.eq_ignore_ascii_case("tsv"))
}

/// 中身で .xlsx / .xlsm / .xls と分かればそれとして、分からず拡張子が .csv / .tsv なら CSV として開く。
/// `max` は読んだバイト数の上限（それを超えたら途中で切れているので開かない）。
/// .xlsx / .xlsm は `bytes` をそのまま ppew-sml に渡す（写しを作らない）。
pub fn open(
    path: &Path,
    bytes: Vec<u8>,
    max: u64,
    opts: &CsvOptions,
) -> Result<(Workbook, Option<CsvFile>), String> {
    let opened = match ppew_sml::detect_format(&bytes) {
        Err(OpenError::UnknownFormat) if is_csv_path(path) => {
            if bytes.len() as u64 > max {
                return Err(OPEN_ERROR_TEXT.to_string());
            }
            let mut opts = *opts;
            // .tsv は先頭の行にタブが無くてもタブ区切り（中身から判定しない）。
            if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("tsv"))
            {
                opts.delimiter.get_or_insert(b'\t');
            }
            let (wb, info) = ppew_sml::open_csv_bytes(&bytes, &opts).map_err(|e| match e {
                OpenError::NeedEncoding => MSG_NEED_ENCODING.to_string(),
                _ => OPEN_ERROR_TEXT.to_string(),
            })?;
            let csv = CsvFile {
                info,
                warned: false,
            };
            return Ok((wb, Some(csv)));
        }
        Ok(ppew_sml::Format::Zip) => {
            ppew_sml::open_xlsx_vec_with(bytes, &ppew_sml::SmlLimits::default())
        }
        _ => ppew_sml::open_bytes(&bytes),
    };
    opened
        .map(|wb| (wb, None))
        .map_err(|e| open_error_text(&e).to_string())
}

const MSG_FORMULA_TOO_COMPLEX: &str =
    "このファイルは開けません（理由: 長すぎるか、入れ子が深すぎる数式があります）";

/// 開けなかったときの文言。パスワードと数式の上限だけは理由を言う（ほかは汎用の文言）。
pub fn open_error_text(e: &OpenError) -> &'static str {
    match e {
        OpenError::Encrypted => ppew_sml::MSG_ENCRYPTED,
        OpenError::FormulaTooComplex => MSG_FORMULA_TOO_COMPLEX,
        _ => OPEN_ERROR_TEXT,
    }
}

/// .xls から開いた（上書きしない）。CSV・.xlsx で別名保存した後は違う。
pub fn is_xls(doc: &Doc) -> bool {
    doc.original.is_none() && doc.csv.is_none() && !doc.new_xlsx
}

/// 開いた時点で上書きしないと決まる理由（.xls・途中で切れた CSV・読めない文字を置き換えた CSV）。
/// 自動保存はこれで止め、保存してから失敗させない（「保存失敗」と出さない）。
pub fn overwrite_refusal(doc: &Doc) -> Option<&'static str> {
    if is_xls(doc) {
        return Some(au::MSG_XLS);
    }
    let c = doc.csv.as_ref()?;
    if c.info.truncated {
        return Some(MSG_TRUNCATED);
    }
    ppew_sml::check_csv_overwrite(&c.info).err()?;
    Some(ppew_sml::MSG_CSV_REPLACED)
}

/// 開いた時の通知に上書きを断る理由を足す。.xls は読み込みの警告（ppew-sml）が「別名保存になります」と
/// 既に言うので足さない（案内が二重になる。保存を断るときの MSG_XLS はそのまま）。
pub fn open_notice(notice: Option<String>, refused: Option<&str>, xls: bool) -> Option<String> {
    match refused.filter(|_| !xls) {
        Some(msg) => Some(match notice {
            Some(n) => format!("{n}　{msg}"),
            None => msg.into(),
        }),
        None => notice,
    }
}

/// 保存の書き方。画面のスレッドで決め（行の高さは文字の測定が要るのでここで測る）、写しと一緒に裏へ渡せる。
#[derive(Debug)]
enum Kind {
    Csv(CsvSaveInfo),
    New,
    /// 開いた時のバイト列（D-015）と、表示で広げた行の高さ（D-064）。
    Xlsx(Arc<[u8]>, Vec<(u32, u32, f64)>),
}

fn broken() -> Fail {
    Fail::Build(SaveError::Unsupported(ppew_sml::CALC_BROKEN_MSG))
}

/// 写しを作れない・計算用のスレッドを作れない（本は壊れていない。次の編集でもう一度試す＝MSG_FAILED）。
fn no_copy() -> Fail {
    Fail::Io(std::io::Error::other("保存の写しを作れません"))
}

/// 書き方を決める。計算が落ちた本（D-083）・切れた CSV・.xls の上書きはここで断る。
/// `save_as` は別名保存（元の .xlsx があれば往復保存、無ければ新しい .xlsx。D-061）。
fn kind(doc: &Doc, save_as: bool) -> Result<Kind, Fail> {
    if doc.broken {
        return Err(broken());
    }
    let xlsx = |o: &Arc<[u8]>| Kind::Xlsx(o.clone(), crate::book::auto_heights(&doc.wb));
    if save_as {
        return Ok(doc.original.as_ref().map_or(Kind::New, xlsx));
    }
    match (&doc.csv, &doc.original) {
        (Some(c), _) if c.info.truncated => Err(Fail::Build(SaveError::Unsupported(MSG_TRUNCATED))),
        // 置き換えて読んだもの（MSG_CSV_REPLACED）・元の文字コードに無い文字があるもの
        // （MSG_CSV_UNMAPPABLE）は save_csv_checked が断る。別名で保存すれば .xlsx に書ける。
        (Some(c), _) => Ok(Kind::Csv(c.info)),
        (None, _) if doc.new_xlsx => Ok(Kind::New),
        (None, Some(o)) => Ok(xlsx(o)),
        (None, None) => Err(Fail::Build(SaveError::Unsupported(au::MSG_XLS))),
    }
}

/// バイト列を作る（数式を文字にするので CALC_STACK_BYTES のスタックの上で呼ぶ）。
fn build(wb: &Workbook, kind: &Kind) -> Result<Vec<u8>, Fail> {
    match kind {
        Kind::Csv(info) => ppew_sml::save_csv_checked(wb, info),
        Kind::New => ppew_sml::save_xlsx_new(wb),
        Kind::Xlsx(original, heights) => {
            ppew_sml::save_xlsx_preserving_with_heights(original, wb, heights)
        }
    }
    .map_err(Fail::Build)
}

/// 今のスレッドで作る（終了の直前など待てないとき）。計算が落ちた本は保存しない（途中の状態かもしれない）。
fn build_now(doc: &Doc, save_as: bool) -> Result<Vec<u8>, Fail> {
    let kind = kind(doc, save_as)?;
    ppew_sml::on_calc_stack(|| build(&doc.wb, &kind)).unwrap_or_else(|_| Err(broken()))
}

/// 上書き保存（自動保存・⌘S）のバイト列。CSV は元の文字コードと区切りで、.xls は断る。
pub fn save_bytes(doc: &Doc) -> Result<Vec<u8>, Fail> {
    build_now(doc, false)
}

/// 別名保存のバイト列。元の .xlsx があれば往復保存、無ければ（.xls・.csv）新しい .xlsx（D-061）。
/// 画面は save_as_job（裏で作る）を通る。試験で写しの結果と比べるために残す。
#[cfg(test)]
pub fn save_as_bytes(doc: &Doc) -> Result<Vec<u8>, Fail> {
    build_now(doc, true)
}

/// 裏のスレッドで保存する材料: 本の写し（`Workbook::save_copy`）と書き方（D-090・SH-M5-4e3）。
/// 写しは数式の木を再帰で辿って捨てるので、作る・捨てるはどちらも CALC_STACK_BYTES のスタックの上
/// （`run` の中、`run` を呼ばずに捨てたら `Drop` の中）。写しの間はメモリが倍になるので、
/// 同時に作るのは1つまで（上書きは `Autosave::begin` が保存中なら断る）。
pub struct SaveJob {
    wb: Option<Workbook>,
    kind: Kind,
    /// 元の形を保って書けなければ、新しい .xlsx で書く（控えだけ）。
    fallback: bool,
}

/// 控え（`drafts`）の材料: 別名保存と同じ。元の形を保って書けない中身は、値と数式を残せる新しい .xlsx にする。
pub fn draft_job(doc: &Doc) -> Result<SaveJob, Fail> {
    let mut job = job(doc, true)?;
    job.fallback = true;
    Ok(job)
}

/// 上書き保存（自動保存・⌘S）の材料を画面のスレッドで作る。断る理由は `save_bytes` と同じ。
pub fn save_job(doc: &Doc) -> Result<SaveJob, Fail> {
    job(doc, false)
}

/// 別名保存の材料。
pub fn save_as_job(doc: &Doc) -> Result<SaveJob, Fail> {
    job(doc, true)
}

fn job(doc: &Doc, save_as: bool) -> Result<SaveJob, Fail> {
    let kind = kind(doc, save_as)?;
    // 写しを作るのは最後（ここから先で失敗しない。写しは SaveJob の中から出ない）。
    let wb = doc.wb.save_copy().map_err(|_| no_copy())?;
    Ok(SaveJob {
        wb: Some(wb),
        kind,
        fallback: false,
    })
}

impl SaveJob {
    /// バイト列を作る（裏のスレッドで呼ぶ。待つ間そのスレッドは止まる）。作るのに失敗しても
    /// panic しても、写しは大きなスタックのスレッドの中で捨てる。
    pub fn run(mut self) -> Result<Vec<u8>, Fail> {
        let wb = self.wb.take();
        let (kind, fallback) = (&self.kind, self.fallback);
        // shortcut: スレッドを作れなかったときだけ、写しは呼んだスレッドで捨てる（作れないのでほかに手が無い）。
        ppew_sml::on_calc_stack(move || {
            // 作る途中の panic は計算が壊れた扱い（同じ編集では何度やっても落ちる）。外の Err はスレッドを作れないときだけ。
            let r = wb.as_ref().map_or_else(
                || Err(broken()),
                |wb| {
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        build(wb, kind).or_else(|e| match kind {
                            Kind::Xlsx(..) if fallback => build(wb, &Kind::New),
                            _ => Err(e),
                        })
                    }))
                    .unwrap_or_else(|_| Err(broken()))
                },
            );
            drop(wb);
            r
        })
        .unwrap_or_else(|_| Err(no_copy()))
    }
}

impl Drop for SaveJob {
    /// `run` を呼ばずに捨てた（裏の仕事が取りやめになった）ときも、写しは大きなスタックで捨てる。
    fn drop(&mut self) {
        if let Some(wb) = self.wb.take() {
            let _ = ppew_sml::on_calc_stack(move || drop(wb));
        }
    }
}

/// 別名保存の先。元の .xlsx が無ければ中身は .xlsx なので、拡張子も必ず .xlsx にする。
pub fn save_as_path(doc: &Doc, path: PathBuf) -> PathBuf {
    // 中身で決める（開いたファイルの名前は当てにしない）。
    let xlsm = doc
        .original
        .as_deref()
        .is_some_and(ppew_sml::is_macro_enabled);
    au::xlsx_path(path, if xlsm { "xlsm" } else { "xlsx" })
}

/// 別名保存の画面に出す初めの名前。開いているのが .csv・.xls なら拡張子は入れ替える。
pub fn copy_name(doc: &Doc, open: &Path) -> Option<String> {
    let base = if au::is_book_name(open) {
        open.to_path_buf()
    } else {
        open.with_extension("xlsx")
    };
    au::copy_name(&save_as_path(doc, base))
}

/// 別名保存できた。.xls・.csv から開いた本は、以後その .xlsx を本体として新しく書く。
pub fn saved_as(doc: &mut Doc) {
    if doc.original.is_none() {
        doc.csv = None;
        doc.new_xlsx = true;
        doc.wb.set_save_target(ppew_sml::SaveTarget::New);
    }
}

/// 題名（ファイル名）。
pub fn title(path: &Path) -> String {
    path.file_name().map_or_else(
        || "PPEW Sheets".into(),
        |n| n.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::CellSource;
    use crate::sheet_view::{Book, load, load_with};

    fn tmp(name: &str, body: &[u8]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ppew-csv-open-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join(name);
        std::fs::write(&p, body).ok();
        p
    }

    fn book(path: &Path) -> Book {
        let (sheets, warnings, note, prints, doc) = load(path).ok().unwrap_or_else(|| {
            unreachable!("開けない: {}", path.display());
        });
        let sheets = sheets
            .into_iter()
            .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
            .collect();
        Book::from_parts(sheets, &warnings, note, prints, Some(doc)).unwrap_or_else(|| {
            unreachable!("シートが無い");
        })
    }

    fn doc(b: &Book) -> &Doc {
        b.doc.as_ref().unwrap_or_else(|| unreachable!("doc が無い"))
    }

    /// 演算子が上限ちょうど（1,024）の数式の本を、Windows の主スレッドと同じ 1MB のスタックで開き、
    /// 同じ深さの数式を入力し、元に戻し、保存して捨てる（数式の木をたどる所は on_calc_stack。D-083）。
    #[test]
    fn calc_stack_formula_ops_at_limit_on_small_thread() {
        let n = ppew_sml::SmlLimits::default().max_formula_ops;
        let bytes = ppew_sml::on_calc_stack(|| {
            let mut wb = ppew_sml::new_workbook().ok()?;
            wb.set_input(0, 1, 1, &format!("={}1", "1+".repeat(n)))
                .ok()?;
            ppew_sml::save_xlsx_new(&wb).ok()
        })
        .ok()
        .flatten()
        .unwrap_or_else(|| unreachable!("本を作れない"));
        let p = tmp("deep_ops.xlsx", &bytes);
        let got = std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(move || {
                let mut b = book(&p);
                let first = b.src().value(0, 0);
                b.state.sel = (0, 1);
                // 偶数個（上限 4,095 は奇数）
                b.type_text(None, &format!("={}A1", "-".repeat(n - n % 2)));
                let typed = b.commit_edit();
                let entered = b.src().value(0, 1);
                b.undo_redo(false, (800.0, 600.0));
                let undone = b.src().value(0, 1);
                b.undo_redo(true, (800.0, 600.0));
                let saved = save_bytes(doc(&b)).ok();
                let reopened = saved.as_deref().map(|s| {
                    let p2 = tmp("deep_ops_saved.xlsx", s);
                    book(&p2).src().value(0, 1)
                });
                (first, typed, entered, undone, reopened)
            })
            .ok()
            .and_then(|h| h.join().ok())
            .unwrap_or_else(|| unreachable!("小さいスタックのスレッドが落ちた"));
        let want = (n + 1).to_string();
        assert_eq!(got.0, want);
        assert!(got.1, "ちょうどは入力できる");
        assert_eq!(got.2, want, "マイナスが偶数個");
        assert_eq!(got.3, "");
        assert_eq!(got.4.as_deref(), Some(want.as_str()));
    }

    /// 計算のスレッドが落ちた本（`Doc::broken`）は以後の編集・保存を断る（ppew-sml の History.broken と同じ）。
    #[test]
    fn calc_stack_broken_refuses_edit_and_save() {
        let mut b = book(&tmp("broken_calc.csv", b"1,2\r\n"));
        let d = b.doc.as_mut().unwrap_or_else(|| unreachable!("doc"));
        d.broken = true;
        let edit = ppew_sml::Edit::SetInput {
            sheet: 0,
            row: 1,
            col: 1,
            text: "3".into(),
        };
        assert_eq!(
            d.apply(edit).err().as_deref(),
            Some(ppew_sml::CALC_BROKEN_MSG)
        );
        assert_eq!(
            d.undo_redo(false).err().as_deref(),
            Some(ppew_sml::CALC_BROKEN_MSG)
        );
        for r in [save_bytes(d), save_as_bytes(d)] {
            assert!(matches!(
                r,
                Err(Fail::Build(SaveError::Unsupported(m))) if m == ppew_sml::CALC_BROKEN_MSG
            ));
        }
        assert_eq!(d.wb.cell_text(0, 1, 1), "1");
    }

    #[test]
    fn csv_open_formula_stays_text() {
        let p = tmp("formula.csv", b"=1+1,2\r\n+3,abc\r\n");
        let b = book(&p);
        let d = doc(&b);
        assert!(d.csv.is_some() && !is_xls(d));
        assert_eq!(overwrite_refusal(d), None, "ふつうの CSV は上書きする");
        assert_eq!(d.wb.cell_text(0, 1, 1), "=1+1");
        assert_eq!(d.wb.cell_text(0, 1, 2), "2");
        assert_eq!(d.wb.cell_text(0, 2, 1), "+3");
        // 上書き保存は CSV のまま、`=1+1` も印なしで書き戻す。
        let bytes = save_bytes(d).unwrap_or_default();
        assert_eq!(bytes, b"=1+1,2\r\n+3,abc\r\n");
    }

    #[test]
    fn csv_open_keeps_encoding_and_delimiter() {
        // Shift_JIS の「東京<TAB>1」「京<TAB>2」。
        let sjis = b"\x93\x8c\x8b\x9e\t1\r\n\x8b\x9e\t2\r\n";
        let p = tmp("sjis.tsv", sjis);
        let b = book(&p);
        let d = doc(&b);
        assert_eq!(d.wb.cell_text(0, 1, 1), "東京");
        assert_eq!(d.wb.cell_text(0, 2, 1), "京");
        assert_eq!(save_bytes(d).unwrap_or_default(), sjis);
        // Shift_JIS に無い文字を入れたら化けさせずに断る（自動保存は止めて一度だけ知らせる）。
        let mut b = b;
        b.type_text(None, "😀");
        assert!(b.commit_edit());
        let fail = save_bytes(doc(&b)).map(|_| ());
        assert!(matches!(
            fail,
            Err(Fail::Build(SaveError::Unsupported(m))) if m == ppew_sml::MSG_CSV_UNMAPPABLE
        ));
        assert_eq!(
            fail.map_err(|e| au::classify(&e).refuse),
            Err(Some(ppew_sml::MSG_CSV_UNMAPPABLE))
        );
    }

    #[test]
    fn tsv_without_a_tab_on_the_first_line_is_still_tab_separated() {
        let body = b"a,b\r\n1\t2,3\r\n";
        let b = book(&tmp("first_line.tsv", body));
        let d = doc(&b);
        assert_eq!(d.wb.cell_text(0, 1, 1), "a,b");
        assert_eq!(d.wb.cell_text(0, 2, 2), "2,3");
        assert_eq!(save_bytes(d).unwrap_or_default(), body);
        // 区切りを選んで開くときは、選んだ方。
        let opts = CsvOptions {
            delimiter: Some(b','),
            ..CsvOptions::default()
        };
        let got = open(Path::new("a.tsv"), body.to_vec(), 100, &opts);
        assert_eq!(got.ok().map(|r| r.0.cell_text(0, 1, 2)), Some("b".into()));
    }

    #[test]
    fn csv_open_new_book_saves_and_reopens() {
        let mut b = crate::sheet_view::new_book().unwrap_or_else(|| unreachable!());
        assert_eq!(b.sheets.len(), 1);
        assert!(b.file.is_none() && b.notice.is_none());
        assert!(!b.unsaved_new(), "作った直後は編集が無い");
        let d = doc(&b);
        assert!(d.new_xlsx && d.original.is_none() && d.csv.is_none());
        assert!(!is_xls(d));
        assert_eq!(overwrite_refusal(d), None);
        // 別名保存の先は必ず .xlsx。
        assert_eq!(
            save_as_path(d, PathBuf::from("/x/無題.csv")),
            PathBuf::from("/x/無題.csv.xlsx")
        );
        for bytes in [save_as_bytes(d), save_bytes(d)] {
            let bytes = bytes.unwrap_or_default();
            assert!(ppew_sml::open_bytes(&bytes).is_ok());
        }
        b.edits = 1;
        assert!(b.unsaved_new(), "編集があれば開く前に断る");
    }

    #[test]
    fn csv_open_encrypted_says_why() {
        assert_eq!(
            open_error_text(&OpenError::Encrypted),
            ppew_sml::MSG_ENCRYPTED
        );
        assert_eq!(open_error_text(&OpenError::UnknownFormat), OPEN_ERROR_TEXT);
        assert_eq!(
            open_error_text(&OpenError::FormulaTooComplex),
            MSG_FORMULA_TOO_COMPLEX
        );
        assert_ne!(ppew_sml::MSG_ENCRYPTED, OPEN_ERROR_TEXT);
    }

    #[test]
    fn csv_open_warns_once() {
        let p = tmp("warn.csv", b"a,b\r\n");
        let b = book(&p);
        // 開いたときに知らせる（保存の前）。
        let notice = b.notice.clone().unwrap_or_default();
        assert_eq!(
            notice
                .matches("書式や追加したシートは保存されません")
                .count(),
            1
        );
        let mut d = b.doc.unwrap_or_else(|| unreachable!());
        let c = d.csv.as_mut().unwrap_or_else(|| unreachable!());
        assert_eq!(c.warning(&d.wb), None);
    }

    #[test]
    fn csv_open_save_as_switches_to_xlsx() {
        let p = tmp("switch.csv", b"1,2\r\n");
        let mut b = book(&p);
        let d = b.doc.as_mut().unwrap_or_else(|| unreachable!());
        assert_eq!(
            save_as_path(d, p.with_file_name("switch のコピー.csv")),
            p.with_file_name("switch のコピー.csv.xlsx")
        );
        let bytes = save_as_bytes(d).unwrap_or_default();
        assert!(bytes.starts_with(b"PK\x03\x04"));
        assert_eq!(copy_name(d, &p).as_deref(), Some("switch のコピー.xlsx"));
        saved_as(d);
        assert!(d.csv.is_none() && d.new_xlsx && !is_xls(d));
        // 以後の上書き保存は .xlsx。
        assert!(save_bytes(d).unwrap_or_default().starts_with(b"PK\x03\x04"));
        let out = tmp("switch.xlsx", &bytes);
        assert_eq!(doc(&book(&out)).wb.cell_text(0, 1, 2), "2");
        assert_eq!(title(&out), "switch.xlsx");
    }

    #[test]
    fn csv_open_xls_notice_says_save_as_once() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/mini.xls");
        let mut b = book(&p);
        let d = doc(&b);
        let (refused, xls) = (overwrite_refusal(d), is_xls(d));
        assert_eq!(refused, Some(au::MSG_XLS));
        assert!(xls);
        let n = open_notice(b.notice.take(), refused, xls).unwrap_or_default();
        assert_eq!(n.matches("別名").count(), 1, "{n}");
        // .xls 以外は理由を後ろに足す。
        assert_eq!(
            open_notice(Some("a".into()), Some(MSG_TRUNCATED), false),
            Some(format!("a　{MSG_TRUNCATED}"))
        );
        assert_eq!(
            open_notice(None, Some(MSG_TRUNCATED), false).as_deref(),
            Some(MSG_TRUNCATED)
        );
        assert_eq!(open_notice(None, None, false), None);
        assert_eq!(
            open_notice(Some("a".into()), None, true).as_deref(),
            Some("a")
        );
    }

    #[test]
    fn csv_open_xls_and_xlsx_paths() {
        // マクロの無い本は .xlsm の名前を選んでも .xlsx にする（中身が合わないと開けない）。
        let p = tmp("plain.csv", b"1\r\n");
        let mut b = book(&p);
        let d = b.doc.as_mut().unwrap_or_else(|| unreachable!());
        d.original = Some(Vec::new().into());
        assert_eq!(save_as_path(d, "a.xlsm".into()), PathBuf::from("a.xlsx"));
        // .xls（元も CSV も無い）は上書きしない。
        d.original = None;
        assert_eq!(overwrite_refusal(d), None, ".xlsx は上書きする");
        d.csv = None;
        assert!(is_xls(d));
        assert_eq!(overwrite_refusal(d), Some(au::MSG_XLS));
        assert!(matches!(
            save_bytes(d),
            Err(Fail::Build(SaveError::Unsupported(au::MSG_XLS)))
        ));
        assert_eq!(save_as_path(d, "a.xlsm".into()), PathBuf::from("a.xlsx"));
    }

    /// マクロ有効の本は .xlsx の名前で保存すると Excel が開けないので .xlsm にする。
    #[test]
    fn save_as_keeps_xlsm_for_a_macro_book() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/macro.xlsm");
        let b = book(&p);
        let d = doc(&b);
        for (chosen, want) in [
            ("/x/a.xlsx", "/x/a.xlsm"),
            ("/x/a.xlsm", "/x/a.xlsm"),
            ("/x/a", "/x/a.xlsm"),
        ] {
            assert_eq!(save_as_path(d, chosen.into()), PathBuf::from(want));
        }
        assert_eq!(copy_name(d, &p).as_deref(), Some("macro のコピー.xlsm"));
    }

    #[test]
    fn csv_open_truncated_not_overwritten() {
        let (wb, info) = ppew_sml::open_csv_bytes_limited(b"1\r\n2\r\n", &CsvOptions::default(), 1)
            .unwrap_or_else(|_| unreachable!());
        assert!(info.truncated);
        let mut d = Doc::new(wb, ppew_core::layout::FontSystem::new());
        d.csv = Some(CsvFile {
            info,
            warned: false,
        });
        assert!(matches!(
            save_bytes(&d),
            Err(Fail::Build(SaveError::Unsupported(MSG_TRUNCATED)))
        ));
        assert!(save_as_bytes(&d).is_ok());
        assert_eq!(overwrite_refusal(&d), Some(MSG_TRUNCATED));
        let c = d.csv.as_mut().unwrap_or_else(|| unreachable!());
        assert_eq!(
            c.warning(&d.wb),
            None,
            "CSV には書かないので AC-005 の知らせは要らない"
        );
        refused_from_open(overwrite_refusal(&d), MSG_TRUNCATED);
    }

    /// 開いた時点で止まり、編集しても自動保存も ⌘S もせず、表示は「保存失敗」にならない。
    fn refused_from_open(refused: Option<&'static str>, want: &str) {
        use std::time::Instant;
        let mut f = au::OpenFile::new("a.csv".into(), refused, true, None);
        let t0 = Instant::now();
        assert!(f.sync_edits(1, t0));
        assert_eq!(f.autosave.wait(t0 + au::DELAY), None);
        assert_eq!(f.autosave.manual_allowed(), Err(want));
        assert_eq!(f.autosave.status(), au::Status::NoOverwrite);
    }

    #[test]
    fn csv_open_bad_encoding_and_renamed_xlsx() {
        let p = tmp("bad.csv", &[0x82, 0xFF, 0xFF, 0x0A]);
        assert_eq!(load(&p).err().as_deref(), Some(MSG_NEED_ENCODING));
        // 中身が .xlsx なら拡張子が .csv でも .xlsx として開く。
        let x = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/calc_basic.xlsx");
        let bytes = std::fs::read(&x).unwrap_or_default();
        let o = CsvOptions::default();
        let r = open(Path::new("x.csv"), bytes, u64::MAX, &o);
        assert!(r.is_ok_and(|(_, c)| c.is_none()));
        assert_eq!(
            open(Path::new("x.csv"), b"a,b".to_vec(), 2, &o)
                .err()
                .as_deref(),
            Some(OPEN_ERROR_TEXT)
        );
    }

    #[test]
    fn csv_open_pick_encoding_and_reopen() {
        // EUC-JP の「東京,1」（UTF-8 でも Shift_JIS でも読めない）。
        let euc = b"\xc5\xec\xb5\xfe,1\r\n";
        let p = tmp("euc.csv", euc);
        let err = load(&p).err().unwrap_or_default();
        let pick = pick_after_error(p.clone(), &err, None).unwrap_or_default();
        assert_eq!(pick.path, p);
        assert_eq!(CsvEncoding::ALL[pick.choice], CsvEncoding::EucJp);
        assert!(!pick.replace && !pick.failed);
        assert_eq!(pick.message(), MSG_NEED_ENCODING);
        // 開けない理由が別なら欄は出さない。
        assert_eq!(pick_after_error(p.clone(), OPEN_ERROR_TEXT, None), None);
        // UTF-8 を選んで開き直すとまた読めない → 選択を残して「読めない」と出す。
        let utf8 = EncodingPick { choice: 0, ..pick };
        let err = load_with(&p, &utf8.options()).err().unwrap_or_default();
        let again = pick_after_error(p.clone(), &err, Some(utf8)).unwrap_or_default();
        assert!(again.failed && again.choice == 0 && again.path == p);
        assert_eq!(again.message(), MSG_PICK_FAILED);
        // 置き換えを付けたら、付けてくださいとは言わない。
        let replacing = EncodingPick {
            replace: true,
            ..again.clone()
        };
        assert_eq!(replacing.message(), MSG_PICK_FAILED_REPLACING);
        let fresh = EncodingPick {
            replace: true,
            ..EncodingPick::default()
        };
        assert_eq!(fresh.message(), MSG_NEED_ENCODING);
        // 別のファイルなら選び直しは引き継がない。
        let other = pick_after_error("y.csv".into(), &err, Some(again.clone())).unwrap_or_default();
        assert!(!other.failed && other.path == Path::new("y.csv"));
        // EUC-JP を選ぶと読めて、上書きも元の文字コードのまま。
        let choice = CsvEncoding::ALL
            .iter()
            .position(|e| *e == CsvEncoding::EucJp)
            .unwrap_or_default();
        assert_eq!(CsvEncoding::ALL[choice].label(), "EUC-JP");
        let pick = EncodingPick { choice, ..again };
        let (_, _, _, _, d) =
            load_with(&p, &pick.options()).unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(d.wb.cell_text(0, 1, 1), "東京");
        assert_eq!(save_bytes(&d).unwrap_or_default(), euc);
        // 読み直しは開いたときの設定のまま。
        let o = reopen_options(Some(&d));
        assert_eq!(o.encoding, Some(CsvEncoding::EucJp));
        assert_eq!(o.delimiter, Some(b','));
        assert!(!o.replace_invalid);
        assert_eq!(reopen_options(None).encoding, None);
    }

    #[test]
    fn csv_open_replaced_not_overwritten() {
        let p = tmp("broken.csv", &[b'a', b',', 0xFF, b'\n']);
        let pick = EncodingPick {
            path: p.clone(),
            replace: true,
            ..EncodingPick::default()
        };
        let (_, warnings, note, _, d) =
            load_with(&p, &pick.options()).unwrap_or_else(|e| unreachable!("{e}"));
        // CSV には書かないので「書式や追加したシートは保存されません」は出さない。
        assert!(!note.unwrap_or_default().contains("保存されません"));
        assert!(warnings.iter().any(|w| w.contains("置き換えました")));
        let c = d.csv.as_ref().unwrap_or_else(|| unreachable!());
        // 置き換えは「切れた」ではない（警告はあるが truncated ではない）。
        assert!(c.info.replaced == 1 && !c.info.truncated);
        assert_eq!(d.wb.cell_text(0, 1, 2), "\u{FFFD}");
        assert!(matches!(
            save_bytes(&d),
            Err(Fail::Build(SaveError::Unsupported(
                ppew_sml::MSG_CSV_REPLACED
            )))
        ));
        // 別名保存（.xlsx）はできる。読み直しも置き換えのまま。
        assert!(save_as_bytes(&d).is_ok());
        assert!(reopen_options(Some(&d)).replace_invalid);
        assert_eq!(overwrite_refusal(&d), Some(ppew_sml::MSG_CSV_REPLACED));
        refused_from_open(overwrite_refusal(&d), ppew_sml::MSG_CSV_REPLACED);
    }

    #[test]
    fn csv_open_start_and_picker_keys() {
        use StartKey::*;
        // ⌘O はどちらの画面でも、Tab・Shift+Tab はボタンを順に
        for picking in [false, true] {
            assert_eq!(start_key("o", false, true, picking, true), Some(PromptOpen));
            assert_eq!(start_key("q", false, true, picking, false), None);
            assert_eq!(
                start_key("tab", false, false, picking, true),
                Some(Focus { back: false })
            );
            assert_eq!(
                start_key("tab", true, false, picking, false),
                Some(Focus { back: true })
            );
            // ボタンの Enter・Space はボタンが受ける
            assert_eq!(start_key("enter", false, false, picking, true), None);
            assert_eq!(start_key("space", false, false, picking, true), None);
            assert_eq!(start_key("a", false, false, picking, false), None);
        }
        // 起動画面: ↑↓ は最近使ったファイルを順に、入れ物の Enter は開く。Esc は何もしない
        assert_eq!(
            start_key("down", false, false, false, true),
            Some(Focus { back: false })
        );
        assert_eq!(
            start_key("up", false, false, false, true),
            Some(Focus { back: true })
        );
        assert_eq!(
            start_key("enter", false, false, false, false),
            Some(PromptOpen)
        );
        assert_eq!(start_key("escape", false, false, false, false), None);
        assert_eq!(start_key("space", false, false, false, false), None);
        // 文字コードの欄: ↑↓ で選び、Space で置き換え、Enter で開く、Esc でやめる
        assert_eq!(
            start_key("down", false, false, true, true),
            Some(Choice { down: true })
        );
        assert_eq!(
            start_key("up", false, false, true, false),
            Some(Choice { down: false })
        );
        assert_eq!(
            start_key("space", false, false, true, false),
            Some(ToggleReplace)
        );
        assert_eq!(
            start_key("enter", false, false, true, false),
            Some(OpenPicked)
        );
        assert_eq!(start_key("escape", false, false, true, true), Some(Cancel));
        // 選ぶ位置は端で止まる
        let mut p = EncodingPick::default();
        p.step(false);
        assert_eq!(p.choice, 0);
        p.step(true);
        assert_eq!(p.choice, 1);
        for _ in 0..20 {
            p.step(true);
        }
        assert_eq!(p.choice, CsvEncoding::ALL.len() - 1);
        p.step(false);
        assert_eq!(p.choice, CsvEncoding::ALL.len() - 2);
    }

    /// 裏のスレッドで写しから作ったバイト列は、今のスレッドで本から作ったものと同じ（SH-M5-4e3）。
    /// 新しい .xlsx は保存の時刻（docProps/core.xml・zip の時刻）が変わるので部品ごとに比べる。
    #[test]
    fn autosave_job_same_bytes_as_now() {
        fn parts(r: Result<Vec<u8>, Fail>) -> Result<Vec<(String, Vec<u8>)>, String> {
            let bytes = r.map_err(|e| au::classify(&e).message)?;
            if !bytes.starts_with(b"PK") {
                return Ok(vec![(String::new(), bytes)]);
            }
            let pkg = ppew_core::package::open_package_bytes(bytes, &Default::default())
                .map_err(|e| format!("{e:?}"))?;
            pkg.part_names()
                .filter(|&n| n != "/docProps/core.xml")
                .map(|n| {
                    Ok((
                        n.to_string(),
                        pkg.read_part(n).map_err(|e| format!("{e:?}"))?,
                    ))
                })
                .collect()
        }
        let on_thread = |job: Result<SaveJob, Fail>| {
            // 裏へ渡せる（Send）ことも確かめる。
            std::thread::spawn(move || job.and_then(SaveJob::run))
                .join()
                .unwrap_or_else(|_| unreachable!("裏のスレッドが落ちた"))
        };
        let check = |d: &Doc, what: &str| {
            assert_eq!(
                parts(on_thread(save_job(d))),
                parts(save_bytes(d)),
                "{what}"
            );
            assert_eq!(
                parts(on_thread(save_as_job(d))),
                parts(save_as_bytes(d)),
                "{what}（別名）"
            );
        };
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
        // 往復保存（編集した行の高さも写しで同じに書かれる）。
        let mut b = book(&fixture.join("style_basic.xlsx"));
        b.state.sel = (0, 2);
        b.type_text(None, "6");
        assert!(b.commit_edit());
        assert!(!crate::book::auto_heights(&doc(&b).wb).is_empty());
        assert!(save_bytes(doc(&b)).is_ok());
        check(doc(&b), "xlsx");
        // CSV・切れた CSV・置き換えた CSV（断る理由も同じ）。
        let mut b = book(&tmp("job.csv", "1,あ\r\n=1+1,x\r\n".as_bytes()));
        check(doc(&b), "csv");
        let d = b.doc.as_mut().unwrap_or_else(|| unreachable!());
        for (replaced, truncated) in [(0, true), (1, false)] {
            if let Some(c) = d.csv.as_mut() {
                c.info.replaced = replaced;
                c.info.truncated = truncated;
            }
            assert!(save_bytes(d).is_err());
            check(d, "断る CSV");
        }
        // .xls（上書きしない）・別名保存した後の新しい .xlsx・計算が落ちた本。
        d.csv = None;
        assert!(is_xls(d));
        check(d, "xls");
        saved_as(d);
        check(d, "new_xlsx");
        d.broken = true;
        assert!(save_bytes(d).is_err());
        check(d, "broken");
    }

    #[test]
    fn autosave_job_no_copy_is_plain_failure() {
        let f = au::classify(&no_copy());
        assert!(f.message.starts_with(au::MSG_FAILED), "{}", f.message);
        assert!(!f.stop && !f.until_edit);
    }

    /// 写しは、作れた・作るのに失敗した・作らずに捨てたのどれでも、大きなスタックの上で捨てる
    /// （SH-M5-4e3・監査 M-2）。数式の木が深い本の写しを小さいスタックのスレッドへ渡しても落ちないこと。
    #[test]
    fn autosave_job_drops_copy_on_calc_stack() {
        let n = ppew_sml::SmlLimits::default().max_formula_ops;
        let bytes = ppew_sml::on_calc_stack(|| {
            let mut wb = ppew_sml::new_workbook().ok()?;
            for row in 1..=20 {
                wb.set_input(0, row, 1, &format!("={}1", "1+".repeat(n)))
                    .ok()?;
            }
            ppew_sml::save_xlsx_new(&wb).ok()
        })
        .ok()
        .flatten()
        .unwrap_or_else(|| unreachable!("本を作れない"));
        let mut b = book(&tmp("job_deep.xlsx", &bytes));
        let d = b.doc.as_mut().unwrap_or_else(|| unreachable!());
        let jobs = [save_job(d), save_job(d), save_job(d)].map(|j| j.ok());
        // 写しを渡す先は小さいスタックのスレッド。160KB は debug で、写しをこのスレッドで捨てると
        // 溢れて落ちる大きさ（run・Drop の中で捨てずに呼んだスレッドで捨てると落ちることを確かめた。96KB では保存の配線自体が溢れる）。
        let got = std::thread::Builder::new()
            .stack_size(160 << 10)
            .spawn(move || {
                let [ok, mut failed, dropped] = jobs;
                let ok = ok.map(|j| j.run().is_ok());
                // 作るのに失敗する（置き換えて読んだ CSV として書く）。
                if let Some(j) = failed.as_mut() {
                    j.kind = Kind::Csv(CsvSaveInfo {
                        encoding: CsvEncoding::Utf8,
                        delimiter: b',',
                        replaced: 1,
                        truncated: false,
                        sheet_id: 1,
                        newline: "\r\n",
                    });
                }
                let failed = failed.map(|j| j.run().is_err());
                // 裏の仕事が取りやめになった（run を呼ばずに捨てる）。
                let dropped = dropped.map(drop).is_some();
                (ok, failed, dropped)
            })
            .ok()
            .and_then(|h| h.join().ok())
            .unwrap_or_else(|| unreachable!("小さいスタックのスレッドが落ちた"));
        assert_eq!(got, (Some(true), Some(true), true));
    }
}

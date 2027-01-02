//! 編集画面の状態の決まり（開いた本・キーの対応・ドラッグ・座標の換算・セルの描き方の計画）。
//! main.rs から切り出した GPUI に依存しない純関数。main.rs は計画を GPUI の要素に写すだけ。

use std::io::Read;
use std::path::Path;

use ppew_core::layout::FontSystem;
use ppew_sml::{Applied, Edit, SaveTarget, Warning, Workbook};
use ppew_ui::line_input::LineInput;

use crate::formula_input as fi;
use crate::grid::{CellSource, CellStyle, Frozen, GridState, HDR_H, HDR_W, Head, col_name};
use crate::render_format::{self, Align};
use crate::ui_layout::{self, Layout, READ_ERROR_TEXT, Rect, Selection, Whole};
use crate::{
    autofill, book, clipboard, command_palette, conditional_format, csv_open, find_replace,
    format_panel, pdf_export, sheet_tabs, sort_filter, structure, theme, validation,
};

pub type Sheets = Vec<(String, Box<dyn CellSource>)>;

/// 読み込み（裏のスレッドで動かす）。壊れていても落ちず、画面の文言を返す。
pub type Loaded = (
    Vec<(String, book::SheetGrid)>,
    Vec<String>,
    Option<String>,
    Vec<pdf_export::PrintSetup>,
    Doc,
);

#[cfg(test)]
pub fn load(path: &Path) -> Result<Loaded, String> {
    load_with(path, &ppew_sml::CsvOptions::default())
}

/// CSV は `opts`（文字コード・区切り・置き換え）で読む。.xlsx などには効かない。
pub fn load_with(path: &Path, opts: &ppew_sml::CsvOptions) -> Result<Loaded, String> {
    let max = ppew_core::package::Limits::default().max_total_size;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(max.saturating_add(1)).read_to_end(&mut bytes))
        .map_err(|_| READ_ERROR_TEXT.to_string())?;
    // 開く・写しを作る（全セルの数式を文字にする）は数式の木をたどるので大きなスタックで（D-083）。
    ppew_sml::on_calc_stack(|| load_bytes(path, bytes, max, opts))
        .unwrap_or_else(|_| Err(ui_layout::OPEN_ERROR_TEXT.to_string()))
}

fn load_bytes(
    path: &Path,
    bytes: Vec<u8>,
    max: u64,
    opts: &ppew_sml::CsvOptions,
) -> Result<Loaded, String> {
    // .xlsx / .xlsm だけ往復保存の元として持つ（.xls は上書きしない）。CSV は Zip と判定されない。
    // 開くほうへは Vec をそのまま渡すので、元の控えはここで1回だけ写す。
    let original: Option<std::sync::Arc<[u8]>> =
        matches!(ppew_sml::detect_format(&bytes), Ok(ppew_sml::Format::Zip))
            .then(|| bytes.as_slice().into());
    // フォントの準備（約40ms）は本の解釈と並べて行う（AC-001）。
    let (opened, fonts) = std::thread::scope(|s| {
        let fonts = s.spawn(FontSystem::new);
        (csv_open::open(path, bytes, max, opts), fonts.join())
    });
    let (wb, mut csv) = opened?;
    let mut fonts = fonts.unwrap_or_else(|_| FontSystem::new());
    let grids = book::SheetGrid::from_workbook(&wb, &mut fonts);
    // CSV で落ちるものは開いたとき（保存の前）に一度だけ知らせる（AC-005）。
    let csv_note = csv.as_mut().and_then(|c| c.warning(&wb));
    let fonts_note = [
        csv_note,
        ui_layout::font_notice(&wb.used_font_names(), &mut fonts),
    ]
    .into_iter()
    .flatten()
    .reduce(|a, b| format!("{a}　{b}"));
    let prints = (0..wb.sheet_names().len())
        .map(|i| pdf_export::PrintSetup::from_info(&wb.print_setup(i as u32)))
        .collect();
    let warnings = wb.warnings().to_vec();
    let mut doc = Doc::new(wb, fonts);
    if let Some(o) = &original {
        doc.wb.set_save_target(SaveTarget::Preserving(o.clone()));
    } else if csv.is_none() {
        doc.wb.set_save_target(SaveTarget::New);
    }
    doc.original = original;
    doc.csv = csv;
    Ok((grids, warnings, fonts_note, prints, doc))
}

/// 新しい表（シート1つ。保存先は無く、⌘S は別名保存。保存は新しい .xlsx で書く。SH-M5-5u2b）。
pub fn new_book() -> Option<Book> {
    let wb = ppew_sml::new_workbook().ok()?;
    let mut fonts = FontSystem::new();
    let sheets = book::SheetGrid::from_workbook(&wb, &mut fonts)
        .into_iter()
        .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
        .collect();
    let prints = (0..wb.sheet_names().len())
        .map(|i| pdf_export::PrintSetup::from_info(&wb.print_setup(i as u32)))
        .collect();
    let mut doc = Doc::new(wb, fonts);
    doc.new_xlsx = true;
    doc.wb.set_save_target(SaveTarget::New);
    Book::from_parts(sheets, &[], None, prints, Some(doc))
}

impl Book {
    /// 保存先の無い本（新しい表）に、まだ書いていない編集がある。開く前に断り、閉じる前に聞く。
    pub fn unsaved_new(&self) -> bool {
        self.file.is_none() && self.doc.is_some() && self.edits > 0
    }
}

/// 読むだけの操作（検索・写しを作る・コピー）で計算のスレッドが落ちた（本は変わっていない）。
pub const MSG_CALC_FAILED: &str = "計算で問題が起きたため、この操作はできませんでした";

/// 編集できる本の中身（計算のモデルと、表示の写しを作り直すフォント）。`--demo` には無い。
pub struct Doc {
    pub wb: Workbook,
    pub(crate) fonts: FontSystem,
    /// 表示の写しが古いシート（再計算は他のシートにも及ぶので、切り替えたときに作り直す）。
    stale: Vec<bool>,
    /// 開いた時の .xlsx のバイト列（保存はずっとこれと今の `wb` から作る。保存後も差し替えない。D-015）。
    /// .xls から開いたときは `None`（上書きしない）。
    pub original: Option<std::sync::Arc<[u8]>>,
    /// CSV から開いた（上書きは元の文字コードと区切りで CSV に書く）。
    pub csv: Option<csv_open::CsvFile>,
    /// .xls・.csv から .xlsx で別名保存した（以後は元の zip なしで新しい .xlsx を書く。D-061）。
    pub new_xlsx: bool,
    /// 計算のスレッドが落ちた（`ppew_sml::CALC_BROKEN_MSG`。ppew-sml の History.broken と同じく以後の編集・保存を断る）。
    pub broken: bool,
    /// CSV から開いた本に、CSV へは残らない変更（数式・書式・結合・シート・グラフなど）をした。
    csv_dropped: bool,
}

impl Doc {
    pub fn new(wb: Workbook, fonts: FontSystem) -> Self {
        let stale = vec![false; wb.sheet_names().len()];
        Self {
            wb,
            fonts,
            stale,
            original: None,
            csv: None,
            new_xlsx: false,
            broken: false,
            csv_dropped: false,
        }
    }

    /// CSV の上書きでは残らない変更があるか。.xlsx で別名保存するか、全部元に戻すと偽になる。
    pub fn csv_drops(&self) -> bool {
        self.csv.is_some() && self.csv_dropped && self.wb.can_undo()
    }

    /// 数式の木をたどって本を変える操作（入力・計算）を大きなスタックで（D-083）。落ちたら以後を断る。
    pub(crate) fn calc<R: Send>(
        &mut self,
        f: impl FnOnce(&mut Workbook, &mut FontSystem) -> Result<R, String> + Send,
    ) -> Result<R, String> {
        if self.broken {
            return Err(ppew_sml::CALC_BROKEN_MSG.into());
        }
        let (wb, fonts) = (&mut self.wb, &mut self.fonts);
        ppew_sml::on_calc_stack(|| f(wb, fonts)).unwrap_or_else(|_| {
            self.broken = true;
            Err(ppew_sml::CALC_BROKEN_MSG.into())
        })
    }

    /// 数式の木をたどって読むだけの操作（数式の文字・検索・写し）を大きなスタックで（D-083）。
    pub fn read<R: Send>(
        &mut self,
        f: impl FnOnce(&Workbook, &mut FontSystem) -> R + Send,
    ) -> Result<R, String> {
        let (wb, fonts) = (&self.wb, &mut self.fonts);
        ppew_sml::on_calc_stack(|| f(wb, fonts)).map_err(|_| MSG_CALC_FAILED.into())
    }

    pub fn apply(&mut self, edit: Edit) -> Result<Applied, String> {
        // 列幅・非表示・固定・フィルター（見え方）は数えない（CSV を開くたびに聞くと邪魔になる）
        let drops = matches!(
            edit,
            Edit::SetFormat { .. }
                | Edit::Merge { .. }
                | Edit::AddSheet { .. }
                | Edit::DuplicateSheet { .. }
                | Edit::AddChart { .. }
                | Edit::AddPicture { .. }
                | Edit::AddPivot { .. }
                | Edit::AddCondFormat { .. }
                | Edit::AddValidation { .. }
        ) || match &edit {
            // 数式は計算結果だけが残る
            Edit::SetInput { text, .. } => text.starts_with('='),
            Edit::SetInputs { cells, .. } => cells.iter().any(|c| c.2.starts_with('=')),
            _ => false,
        };
        let applied = self.calc(|wb, _| wb.apply(edit))?;
        self.csv_dropped |= drops;
        Ok(applied)
    }

    pub fn undo_redo(&mut self, redo: bool) -> Result<Option<Applied>, String> {
        self.calc(|wb, _| if redo { wb.redo() } else { wb.undo() })
    }
}

impl Drop for Doc {
    /// 数式の木の解放も再帰するので、空の本と入れ替えて大きなスタックで捨てる（D-083）。
    fn drop(&mut self) {
        if let Ok(empty) = ppew_sml::new_workbook() {
            let wb = std::mem::replace(&mut self.wb, empty);
            let _ = ppew_sml::on_calc_stack(move || drop(wb));
        }
    }
}

/// セルの編集の始め方（Excel の「入力」と「編集」）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditMode {
    /// 打って始めた（上書き）。矢印は確定して移動する。
    Typed,
    /// F2・ダブルクリック・数式バーで始めた（追記）。矢印は文字の中のカーソル。
    InText,
}

/// 編集中のセル（シート `sheet` の `at`。数式の参照を選ぶ間は別のシートを表示していることがある）。
#[derive(Clone, Debug, PartialEq)]
pub struct CellEdit {
    pub at: (usize, usize),
    pub sheet: usize,
    pub input: LineInput,
    pub mode: EditMode,
    /// 始めたときのセルの入力（同じなら確定しても操作を積まない）。
    orig: String,
    /// 最後にクリック・ドラッグ・矢印で入れた参照（続けて選ぶと置き換える）。
    pick: Option<Pick>,
    /// 関数の候補の選んでいる位置と、Esc で閉じたか（`text` が今の文字と同じ間だけ有効）。
    menu: (String, usize, bool),
    /// 別のシートへ参照を選びに行ったときの、元のシートの表示（戻すときに使う）。
    home: Option<GridState>,
    /// 編集中の Ctrl+Z・Ctrl+Y 用の控え（文字とカーソル）。
    undo: Vec<LineInput>,
    redo: Vec<LineInput>,
}

/// 編集中に戻せる回数。
const EDIT_UNDO: usize = 200;

/// 編集中の文字への操作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextOp {
    All,
    Copy,
    Cut,
    Undo,
    Redo,
}

/// 編集中の文字の描き方（色つきの参照・選んだ範囲・カーソルのバイト位置）。
#[derive(Clone, Debug, PartialEq)]
pub struct EditView {
    pub text: String,
    pub marks: Vec<(std::ops::Range<usize>, u32)>,
    pub selection: Option<std::ops::Range<usize>>,
    pub caret: usize,
}

/// 数式に入れた参照（`after` は入れた直後の文字。文字が変わったら続きの選択ではない）。
#[derive(Clone, Debug, PartialEq)]
struct Pick {
    range: std::ops::Range<usize>,
    after: String,
    sheet: usize,
    anchor: (usize, usize),
    end: (usize, usize),
    dragging: bool,
}

/// 入力中の窓の1行と、上下の余白・枠の高さ（px。置く向きを決める見積もり）。
const POPUP_ROW: f32 = 20.0;
const POPUP_PAD: f32 = 10.0;

impl Popup {
    fn height(&self) -> f32 {
        let lines = match self {
            Popup::Suggest(names, _) => names.len(),
            Popup::Hint(_) => 1,
            // 幅 240px に日本語が16字ほど。
            Popup::Message(title, text) => [title, text]
                .iter()
                .flat_map(|s| s.lines())
                .map(|l| l.chars().count().div_ceil(16).max(1))
                .sum(),
        };
        lines as f32 * POPUP_ROW + POPUP_PAD
    }
}

/// 関数の候補の窓に一度に出す数。
const MENU_ROWS: usize = 10;

/// 入力中に表の上に出す窓。
#[derive(Clone, Debug, PartialEq)]
pub enum Popup {
    /// 関数の候補（見えている名前・その中で選んでいる位置）。多いときは選んでいる所を含む `MENU_ROWS` 個だけ。
    Suggest(Vec<&'static str>, usize),
    /// 引数の説明（太字の印つきの断片）。
    Hint(Vec<(String, bool)>),
    /// 入力規則の入力時のメッセージ（題, 本文）。
    Message(String, String),
}

impl CellEdit {
    /// 続けて選べば置き換える参照（入れた直後から文字もカーソルも動いていない）。
    fn live_pick(&self) -> Option<&Pick> {
        self.pick
            .as_ref()
            .filter(|p| self.input.text() == p.after && self.input.cursor() == p.range.end)
    }

    /// 参照を選べる状態（数式の参照を入れてよい位置か、続けて選べる参照がある）。
    fn can_pick(&self) -> bool {
        !self.input.is_composing()
            && (self.live_pick().is_some() || fi::ref_point(self.input.text(), self.input.cursor()))
    }

    /// 関数の候補（打った名前のバイト範囲・候補）。変換中・Esc で閉じた後は出さない。
    fn suggestions(&self) -> Option<(std::ops::Range<usize>, Vec<&'static fi::Func>)> {
        let closed = self.menu.0 == self.input.text() && self.menu.2;
        if self.input.is_composing() || closed {
            return None;
        }
        fi::suggest(self.input.text(), self.input.cursor())
    }

    fn menu_sel(&self) -> usize {
        if self.menu.0 == self.input.text() {
            self.menu.1
        } else {
            0
        }
    }

    /// 文字を変える前の控えを積む。変換中と、直前の控えと同じときは積まない。
    fn checkpoint(&mut self) {
        if self.input.is_composing()
            || self
                .undo
                .last()
                .is_some_and(|u| u.text() == self.input.text())
        {
            return;
        }
        if self.undo.len() >= EDIT_UNDO {
            self.undo.remove(0);
        }
        self.undo.push(self.input.clone());
        self.redo.clear();
    }

    fn step_history(&mut self, redo: bool) {
        if self.input.is_composing() {
            return;
        }
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some(prev) = from.pop() {
            to.push(std::mem::replace(&mut self.input, prev));
        }
    }

    /// バイト範囲を置き換える（LineInput の範囲は UTF-16）。カーソルは入れた文字の後ろ。
    fn replace_bytes(&mut self, r: std::ops::Range<usize>, text: &str) {
        let u = self.input.utf16_of_byte(r.start)..self.input.utf16_of_byte(r.end);
        self.input.replace(Some(u), text);
    }
}

/// 確定の後の警告（循環参照）→ 通知の文。無ければ None。
pub fn warning_text(warnings: &[Warning], sheet_name: impl Fn(u32) -> String) -> Option<String> {
    let Warning::Circular { sheet, row, col } = warnings.first()?;
    let cell = format!(
        "{}!{}{row}",
        sheet_name(*sheet),
        col_name(usize::try_from(*col - 1).unwrap_or(0))
    );
    Some(match warnings.len() {
        1 => format!("循環参照があります: {cell}"),
        n => format!("循環参照があります: {cell} ほか {} か所", n - 1),
    })
}

/// 未対応の関数のセルを選んだときに数式バーに添える文言（SPEC 4章の表）。
pub const UNSUPPORTED_TEXT: &str = "この関数はまだ計算できません（保存済みの値を表示中）";

/// 未対応の関数のセルの左上の角の印の一辺。
pub const UNSUPPORTED_MARK: f32 = 6.0;

/// 読み込み時の通知: 未対応の関数のセルの数（0 なら None）。
pub fn unsupported_notice(n: usize) -> Option<String> {
    (n > 0).then(|| format!("{n} 個のセルの関数はまだ計算できません（保存済みの値を表示中）"))
}

/// 空のシートに出す「このシートは空です」の上端。
pub const BLANK_NOTE_TOP: f32 = HDR_H + 60.0;

/// `at` が `cells` を囲む四角の角なら、その向かいの角（四角が 1 セルなら None）。
fn far_corner(cells: &[(usize, usize)], at: (usize, usize)) -> Option<(usize, usize)> {
    let (r0, r1) = (
        cells.iter().map(|p| p.0).min()?,
        cells.iter().map(|p| p.0).max()?,
    );
    let (c0, c1) = (
        cells.iter().map(|p| p.1).min()?,
        cells.iter().map(|p| p.1).max()?,
    );
    let far = (
        if at.0 == r0 { r1 } else { r0 },
        if at.1 == c0 { c1 } else { c0 },
    );
    let corner = (at.0 == r0 || at.0 == r1) && (at.1 == c0 || at.1 == c1);
    (corner && far != at).then_some(far)
}

pub struct Book {
    pub sheets: Sheets,
    /// 非表示のシート（`sheets` と同じ番号。足りない分は表示）。タブから外すだけで `sheets` には残す。
    pub(crate) hidden: Vec<bool>,
    pub active: usize,
    pub state: GridState,
    pub sel: Selection,
    /// Tab で横に入力している列の並び（シート・行・始めの列・今の列）。Enter で始めの列に戻る。
    pub(crate) tab_run: Option<(usize, usize, usize, usize)>,
    /// 通知バーの文（閉じると None）。
    pub notice: Option<String>,
    /// シートごとの印刷設定（デモなど無い場合は既定）。
    pub prints: Vec<pdf_export::PrintSetup>,
    /// 計算のモデル（無ければ編集できない）。
    pub doc: Option<Doc>,
    pub edit: Option<CellEdit>,
    /// 右パネルの開いている入力欄（打った文字はセルより先にここへ）。
    pub field: Option<format_panel::PanelField>,
    /// 罫線のボタンで付ける線（右パネルで選ぶ）。
    pub border_pick: format_panel::BorderPick,
    /// 見出しの境目のドラッグ（幅・高さ）の途中。
    pub resize: Option<structure::Resize>,
    /// コピー・切り取りの範囲（点線）と、使い終えたクリップボードの文字。
    pub clip: clipboard::Clip,
    /// オートフィルのつまみのドラッグの途中。
    pub fill: Option<autofill::FillDrag>,
    /// 右パネルの並べ替えの欄。
    pub sort: sort_filter::SortPanel,
    /// 右パネルのフィルターの欄（▼で開いた列）。
    pub filter: Option<sort_filter::FilterPanel>,
    /// 右パネルの検索と置換の欄（⌘F・⌘H）。
    pub find: find_replace::FindPanel,
    /// 右パネルのデータの掃除の欄。
    pub clean: Option<crate::clean_ui::CleanPanel>,
    /// 右パネルの「出す前の点検」の一覧（UX-02）。
    pub preflight: Option<Vec<ppew_sml::PreflightFinding>>,
    /// 右パネルの「この数字はどこから」の欄。
    pub explain: Option<crate::explain_ui::ExplainPanel>,
    /// 右パネルの「試し書き」の欄。
    pub whatif: Option<crate::whatif_ui::WhatIfPanel>,
    /// 試し書きで残した案（アプリの実行中だけ。ファイルに書かない）。
    pub plans: Vec<crate::whatif_ui::Plan>,
    /// 開いているコマンド検索（⌘K。打った文字は何より先にここへ）。
    pub palette: Option<command_palette::OpenPalette>,
    /// コマンド検索で行き先を試している間の、元の表示（シート・位置・範囲）。
    pub preview: Option<(usize, GridState, Selection)>,
    /// 右パネルの条件付き書式の欄。
    pub cond: conditional_format::CondPanel,
    /// 右パネルの入力規則の欄。
    pub valid: validation::ValidPanel,
    /// リストのセルの▼で開いた候補の一覧。
    pub list_menu: Option<validation::ListMenu>,
    /// 入力規則（注意）で「続けますか」と聞いている入力。
    pub ask: Option<validation::InputAsk>,
    /// 閲覧モード（⌘⇧R、AC-035）。true の間は書き換えない。自動保存もこれが true なら止める。
    pub reader: bool,
    /// 当てた編集の数（増えたら自動保存の「手が止まってから2秒」を数え直す。元に戻すも数える）。
    pub edits: u64,
    /// 開いているファイル（場所・自動保存・外での変更）。`--demo` には無い。
    pub file: Option<crate::autosave::OpenFile>,
    /// 本体に書けていない編集の控えと、控えにある時点の `edits`（`drafts`）。
    pub draft: Option<(crate::drafts::Draft, Option<u64>)>,
    /// 控えを書く予約をした時の `edits`。
    pub draft_seen: Option<u64>,
    /// 「保存せずに閉じる」などで捨てると決めた（もう控えを書かない）。
    pub discarded: bool,
    /// 新しい表の初めての保存を裏で書いている（保存先が決まるまでの「保存中」。二重に書かない）。
    pub saving_new: bool,
    /// 新しい表の初めての保存が失敗した理由（保存先が決まるまで帯に出し続ける）。
    pub save_error: Option<String>,
    /// PDF を裏で書き出している（二重に書き出さない。SH-M5-5s8）。
    pub exporting_pdf: bool,
    /// 表示中のシートのグラフの控え（値・構造が変わったら取り直す）。
    pub charts: crate::chart_render::ChartCache,
    /// 選んでいるグラフ（表示中のシートの番号）とドラッグの途中。
    pub chart_sel: Option<crate::chart_edit::ChartSel>,
    /// この本でコピーした写真と大きさ（EMU）。貼るときに大きさを引き継ぐ。
    pub pic_clip: Option<(std::sync::Arc<[u8]>, i64, i64)>,
    /// 前の版をのぞく画面の「いまと違うセル」の印（シート, 行, 列。0 始まり）。
    pub version_marks: Vec<(usize, usize, usize)>,
    /// 右パネルの「正確な値」の欄（選んだセルに出せる値があるときだけ出る）。
    pub exact_open: bool,
}

impl Book {
    pub fn new(sheets: Sheets) -> Self {
        Self {
            sheets,
            hidden: Vec::new(),
            active: 0,
            state: GridState::new(),
            sel: Selection::default(),
            tab_run: None,
            notice: None,
            prints: Vec::new(),
            doc: None,
            edit: None,
            field: None,
            border_pick: format_panel::BorderPick::default(),
            resize: None,
            clip: clipboard::Clip::default(),
            fill: None,
            sort: sort_filter::SortPanel::default(),
            filter: None,
            find: find_replace::FindPanel::default(),
            clean: None,
            preflight: None,
            explain: None,
            whatif: None,
            plans: Vec::new(),
            palette: None,
            preview: None,
            cond: conditional_format::CondPanel::default(),
            valid: validation::ValidPanel::default(),
            list_menu: None,
            ask: None,
            reader: false,
            edits: 0,
            file: None,
            draft: None,
            draft_seen: None,
            discarded: false,
            saving_new: false,
            save_error: None,
            exporting_pdf: false,
            charts: Default::default(),
            chart_sel: None,
            pic_clip: None,
            exact_open: false,
            version_marks: Vec::new(),
        }
    }

    /// 読み込んだ結果から本を作る。シートが 1 つも無ければ None（開けない扱い）。
    pub fn from_parts(
        sheets: Sheets,
        warnings: &[String],
        fonts_note: Option<String>,
        prints: Vec<pdf_export::PrintSetup>,
        doc: Option<Doc>,
    ) -> Option<Self> {
        if sheets.is_empty() {
            return None;
        }
        let mut book = Self::new(sheets);
        book.prints = prints;
        let unsupported = doc
            .as_ref()
            .and_then(|d| unsupported_notice(d.wb.unsupported_function_cells().len()));
        book.doc = doc;
        if let Some(d) = &book.doc {
            book.hidden = sheet_tabs::hidden_of(&d.wb, book.sheets.len());
        }
        // 最後に見ていたシートと場所から始める。そのシートが非表示・無ければ見えるシートの先頭。
        let view = book.doc.as_ref().and_then(|d| d.wb.opening_view());
        let at = view.map_or(0, |v| v.sheet as usize);
        book.active = sheet_tabs::nearest_shown(&book.hidden, book.sheets.len(), at);
        if let Some(v) = view.filter(|v| v.sheet as usize == book.active) {
            book.restore_view(v);
        }
        book.notice = [ui_layout::notice_text(warnings), unsupported, fonts_note]
            .into_iter()
            .flatten()
            .reduce(|a, b| format!("{a}　{b}"));
        Some(book)
    }

    /// ファイルに書いてあった選んだセルと左上の見え方にする。
    fn restore_view(&mut self, v: ppew_sml::OpeningView) {
        // 表の外を指すおかしなファイルは端に収める。
        let n = |(r, c): (i32, i32)| {
            let r = usize::try_from(r).unwrap_or(0).min(1_048_575);
            (r, usize::try_from(c).unwrap_or(0).min(16_383))
        };
        let (cell, top) = (n(v.cell), n(v.top_left));
        self.state.sel = cell;
        self.grow_to((cell.0.max(top.0), cell.1.max(top.1)));
        let (fr, fc) = self.panes();
        let src = self.src();
        let (ra, ca) = (src.row_axis(), src.col_axis());
        let scroll = (
            (ca.start(top.1) - ca.start(fc)).max(0.0),
            (ra.start(top.0) - ra.start(fr)).max(0.0),
        );
        self.state.scroll = scroll;
    }

    /// 表示中のシート（active が範囲外なら最後のシート）。シートは 1 つ以上ある前提。
    pub fn current(&self) -> &(String, Box<dyn CellSource>) {
        &self.sheets[self.active.min(self.sheets.len() - 1)]
    }

    pub fn src(&self) -> &dyn CellSource {
        &*self.current().1
    }

    /// シートを切り替える（範囲外は何もしない）。編集中なら先に確定し、確定できなければ切り替えない。
    /// 切り替えたら true。
    /// 数式の参照を選べる状態なら、確定せずに切り替える（別のシートの参照を選ぶ。Excel と同じ）。
    /// 前（`back`）・次の見えるシートの番号。端なら None。
    pub fn next_sheet(&self, back: bool) -> Option<usize> {
        let shown = |&i: &usize| sheet_tabs::is_shown(&self.hidden, i);
        if back {
            (0..self.active).rev().find(shown)
        } else {
            (self.active + 1..self.sheets.len()).find(shown)
        }
    }

    pub fn step_sheet(&mut self, back: bool) -> bool {
        self.next_sheet(back).is_some_and(|i| self.switch(i))
    }

    pub fn switch(&mut self, i: usize) -> bool {
        if i >= self.sheets.len() {
            return false;
        }
        // 右パネルの欄は今のシートの選択に当ててから。
        self.leave_field();
        let keep = self.edit.as_ref().is_some_and(CellEdit::can_pick);
        if !keep && !self.commit_edit() {
            return false;
        }
        if i == self.active {
            return true;
        }
        self.filter = None;
        self.chart_sel = None;
        let saved = std::mem::take(&mut self.state);
        if let Some(e) = &mut self.edit {
            if self.active == e.sheet {
                e.home = Some(saved);
            }
            if i == e.sheet {
                self.state = e.home.take().unwrap_or_default();
            }
        }
        self.active = i;
        self.sel.collapse();
        self.refresh_active();
        true
    }

    /// 編集を終えた（確定・取り消し）: 参照を選びに別のシートにいたら、編集したセルのシートに戻る。
    fn go_home(&mut self, e: &CellEdit) {
        if self.active == e.sheet || e.sheet >= self.sheets.len() {
            return;
        }
        self.active = e.sheet;
        self.state = e.home.unwrap_or_else(|| GridState {
            sel: e.at,
            ..GridState::new()
        });
        self.sel.collapse();
        self.refresh_active();
    }

    /// 表示中のシートの写しが古ければ作り直す。選択は新しい大きさに収める。
    pub(crate) fn refresh_active(&mut self) {
        self.check_rule_forms();
        let i = self.active;
        let Some(doc) = &mut self.doc else {
            return;
        };
        if let (Some(true), Some(slot)) = (doc.stale.get(i).copied(), self.sheets.get_mut(i)) {
            // shortcut: シート全体の写しを作り直す（5000 行で数十 ms）。重くなったら変わったセルだけ直す。
            match doc.read(|wb, fonts| book::SheetGrid::from_sheet(wb, i as u32, fonts)) {
                Ok(g) => slot.1 = Box::new(g),
                Err(msg) => {
                    self.notice = Some(msg);
                    return;
                }
            }
            doc.stale[i] = false;
            // 値・幅・高さが変わったかもしれない: グラフも取り直す。
            self.charts.invalidate();
        }
        self.keep_reach();
        let src = self.src();
        let (rows, cols) = (src.rows(), src.cols());
        let (r, c) = self.state.sel;
        self.state.sel = (r.min(rows.saturating_sub(1)), c.min(cols.saturating_sub(1)));
        self.sel.clamp(rows, cols);
    }

    /// 表示中の写しを `at`（0 始まり）まで延ばす。延ばせない元なら false。
    pub(crate) fn grow_to(&mut self, at: (usize, usize)) -> bool {
        let Some(g) = self
            .sheets
            .get_mut(self.active)
            .and_then(|s| s.1.as_any_mut())
            .and_then(|a| a.downcast_mut::<book::SheetGrid>())
        else {
            return false;
        };
        g.grow(at);
        true
    }

    /// 写しを直した後: 使っている所が縮んでも、選んでいる所までは出したままにする。
    fn keep_reach(&mut self) {
        let (sel, end) = (self.state.sel, self.sel.cursor(self.state.sel));
        // 列全体・行全体の端は表の端なので延ばさない。
        let end = if self.sel.whole.is_some() { sel } else { end };
        self.grow_to((sel.0.max(end.0), sel.1.max(end.1)));
    }

    /// `i`（シートの数に収める）を表示する。別のシートなら見た位置と選択を初めに戻す。
    pub(crate) fn show_sheet(&mut self, i: usize) {
        let i = i.min(self.sheets.len().saturating_sub(1));
        if i != self.active {
            self.active = i;
            self.state = GridState::new();
            self.sel.collapse();
            self.chart_sel = None;
        }
    }

    /// シートの追加・削除・名前変更・並べ替え（とその元に戻す・やり直す）の後: シートタブ・印刷設定・
    /// 控えをブックから作り直し、`show` のシートを出す（シートの数に収める）。写しは表示中だけ作り、
    /// 他は古い印にして切り替えたときに作る（大きな本でも軽く）。
    pub(crate) fn sheets_changed(&mut self, show: Option<u32>, warnings: &[Warning]) {
        let Some(doc) = &mut self.doc else {
            return;
        };
        let names = doc.wb.sheet_names();
        let n = names.len();
        if n == 0 {
            return;
        }
        self.prints = (0..n)
            .map(|i| pdf_export::PrintSetup::from_info(&doc.wb.print_setup(i as u32)))
            .collect();
        doc.stale = vec![true; n];
        self.chart_sel = None;
        // シートの番号がずれるので、調べた場所は持ち越さない。
        self.explain = None;
        self.whatif = None;
        self.plans.clear();
        let to = show.map_or(self.active, |s| s as usize).min(n - 1);
        self.hidden = sheet_tabs::hidden_of(&doc.wb, n);
        // 削除・元に戻すで非表示のシートに当たったら、近くの見えるシートを出す。
        let to = sheet_tabs::nearest_shown(&self.hidden, n, to);
        // 同じ数で名前が1つしか違わない（名前の変更）なら同じシート: 見た位置を保つ。
        let differ = self
            .sheets
            .iter()
            .zip(&names)
            .filter(|(old, new)| old.0 != **new)
            .count();
        if to != self.active || self.sheets.len() != n || differ > 1 {
            self.active = n; // show_sheet で必ず初めに戻す
        }
        self.sheets = names
            .into_iter()
            .map(|nm| {
                (
                    nm,
                    Box::new(book::SheetGrid::empty()) as Box<dyn CellSource>,
                )
            })
            .collect();
        self.show_sheet(to);
        self.changed(warnings);
    }

    /// 計算の結果が変わった: 全シートを古い印にし、表示中を作り直す。警告は通知に出す。
    pub(crate) fn changed(&mut self, warnings: &[Warning]) {
        if let Some(doc) = &mut self.doc {
            doc.stale.iter_mut().for_each(|s| *s = true);
        }
        self.after_change(warnings);
    }

    /// 値の入力の後（`changed` の軽い版）: 表示中のシートの写しは、入力したセルと値の変わったセルだけ直す
    /// （全部作り直すと 5,000 行×20 列で 100 ms を超える。AC-032）。直せなければ `changed` と同じ。
    pub(crate) fn changed_values(&mut self, a: &Applied) {
        let active = self.active;
        let edited: Vec<(usize, usize)> = a
            .cells
            .iter()
            .map(|&(_, r, c)| ((r - 1).max(0) as usize, (c - 1).max(0) as usize))
            .collect();
        let mut patched = false;
        if let (Some(doc), Some(slot)) = (&mut self.doc, self.sheets.get_mut(active))
            && doc.stale.get(active) == Some(&false)
            && a.cells.iter().all(|p| p.0 as usize == active)
            && let Some(g) = slot
                .1
                .as_any_mut()
                .and_then(|g| g.downcast_mut::<book::SheetGrid>())
        {
            patched = doc
                .read(|wb, fonts| g.refresh_values(wb, active as u32, fonts, &edited))
                .unwrap_or(false);
            if patched {
                // 他のシートは数式の値が変わったかもしれない: 切り替えたときに作る。
                for (i, s) in doc.stale.iter_mut().enumerate() {
                    *s = i != active;
                }
            }
        }
        if !patched {
            return self.changed(&a.warnings);
        }
        // 値が変わった: グラフも取り直す。
        self.charts.invalidate();
        self.after_change(&a.warnings);
    }

    fn after_change(&mut self, warnings: &[Warning]) {
        self.edits += 1;
        self.refresh_active();
        self.keep_reach();
        self.check_filter_panel();
        self.refresh_explain();
        self.refresh_preflight();
        self.refresh_whatif();
        if let Some(n) = warning_text(warnings, |i| {
            self.sheets
                .get(i as usize)
                .map(|s| s.0.clone())
                .unwrap_or_default()
        }) {
            self.notice = Some(n);
        }
    }

    /// 編集を始める。`typed` が Some なら上書き（打って始めた）、None なら今の入力に追記（F2）。
    /// 編集できない本（デモ）では何もしない。
    pub fn begin_edit(&mut self, typed: Option<&str>) {
        if self.doc.is_none() || self.reader {
            return;
        }
        self.chart_sel = None;
        if let Some(e) = &mut self.edit {
            e.mode = EditMode::InText;
            return;
        }
        let at = self.state.sel;
        let orig = self.src().input(at.0, at.1);
        let (text, mode) = match typed {
            Some(t) => (t, EditMode::Typed),
            None => (orig.as_str(), EditMode::InText),
        };
        self.edit = Some(CellEdit {
            at,
            sheet: self.active,
            input: LineInput::new(text),
            mode,
            orig: orig.clone(),
            pick: None,
            menu: (String::new(), 0, false),
            home: None,
            undo: Vec::new(),
            redo: Vec::new(),
        });
    }

    /// 打った文字・IME の確定（`range` は IME の UTF-16 の範囲）。編集していなければ上書きで始める。
    pub fn type_text(&mut self, range: Option<std::ops::Range<usize>>, text: &str) {
        if let Some(p) = &mut self.palette {
            p.input.replace(range, text);
            self.palette_refresh();
            return;
        }
        if let Some(f) = &mut self.field {
            f.input.replace(range, text);
            return;
        }
        // 入力規則の問いに答えるまでセルの文字は変えない（Y・N は答えのキー）。
        if self.ask.is_some() {
            return;
        }
        // グラフ・画像を選んでいる間の文字はセルに入れない（Excel と同じ）。
        if self.chart_sel.is_some() {
            return;
        }
        if self.edit.is_none() && text.chars().any(|c| !c.is_control()) {
            self.begin_edit(Some(""));
        }
        if let Some(e) = &mut self.edit {
            e.checkpoint();
            e.input.replace(range, text);
        }
    }

    /// IME の変換中の文字。編集していなければ上書きで始める。
    pub fn mark_text(&mut self, range: Option<std::ops::Range<usize>>, text: &str) {
        if let Some(p) = &mut self.palette {
            p.input.set_marked(range, text);
            self.palette_refresh();
            return;
        }
        if let Some(f) = &mut self.field {
            f.input.set_marked(range, text);
            return;
        }
        // 入力規則の問いに答えるまでセルの文字は変えない（Y・N は答えのキー）。
        if self.ask.is_some() {
            return;
        }
        // グラフ・画像を選んでいる間の文字はセルに入れない（Excel と同じ）。
        if self.chart_sel.is_some() {
            return;
        }
        if self.edit.is_none() && text.chars().any(|c| !c.is_control()) {
            self.begin_edit(Some(""));
        }
        if let Some(e) = &mut self.edit {
            e.checkpoint();
            e.input.set_marked(range, text);
        }
    }

    /// 編集中の Alt+Enter: 改行を入れる。編集していなければ false。
    pub fn edit_newline(&mut self) -> bool {
        let Some(e) = self.edit.as_mut().filter(|e| !e.input.is_composing()) else {
            return false;
        };
        e.checkpoint();
        e.input.replace_multiline(None, "\n");
        true
    }

    /// 編集中の貼り付け（改行は残し、末尾の改行は落とす）。編集していなければ false。
    pub fn edit_paste(&mut self, text: &str) -> bool {
        if self.ask.is_some() || self.field.is_some() || self.palette.is_some() {
            return false;
        }
        let Some(e) = &mut self.edit else {
            return false;
        };
        e.checkpoint();
        let text = text.replace("\r\n", "\n");
        e.input.replace_multiline(None, text.trim_end_matches('\n'));
        true
    }

    /// 編集中の文字のコピー・切り取り。選んでいなければ None。
    pub fn edit_copy(&mut self, cut: bool) -> Option<String> {
        let e = self.edit.as_mut()?;
        let r = e.input.selection()?;
        let text = e.input.text().get(r)?.to_string();
        if cut {
            e.checkpoint();
            e.input.backspace();
        }
        Some(text)
    }

    /// 編集中の文字の上を押した（`byte` はその位置）。2回以上で語を選び、Shift で広げる。
    pub fn edit_press(&mut self, byte: usize, shift: bool, clicks: usize) {
        if let Some(e) = &mut self.edit {
            e.mode = EditMode::InText;
            match clicks {
                _ if shift => e.input.drag_to(byte),
                0 | 1 => e.input.set_cursor_byte(byte),
                _ => e.input.select_word(byte),
            }
        }
    }

    /// 編集中の文字の上をドラッグした。
    pub fn edit_drag(&mut self, byte: usize) {
        if let Some(e) = &mut self.edit {
            e.input.drag_to(byte);
        }
    }

    /// 編集を確定する（再計算して表示を作り直す）。編集していなければ何もしない。
    /// 入力が通らなければ通知を出して編集を続け、false を返す（打った文字を失わない）。
    /// 確定の前に入力規則で判定する（停止は通知して編集を続け、注意は続けるか聞き、情報は知らせて確定）。
    pub fn commit_edit(&mut self) -> bool {
        self.commit_checked(true)
    }

    /// `check` が false なら入力規則で判定しない（注意に「はい」と答えた）。
    pub(crate) fn commit_checked(&mut self, check: bool) -> bool {
        let Some(e) = &self.edit else {
            return true;
        };
        let text = e.input.committed();
        if text == e.orig {
            self.cancel_edit();
            return true;
        }
        let (sheet, at) = (e.sheet, e.at);
        if self.in_pivot(sheet, &Rect::cell(at)) {
            self.notice = Some(crate::pivot_ui::INTO_PIVOT.into());
            return false;
        }
        let edit = Edit::SetInput {
            sheet: sheet as u32,
            row: at.0 as i32 + 1,
            col: at.1 as i32 + 1,
            text: text.clone(),
        };
        let Some(doc) = &mut self.doc else {
            self.edit = None;
            return true;
        };
        // 打ち間違えた式は黙って #ERROR! にせず、直させる。
        let (row, col) = (at.0 as i32 + 1, at.1 as i32 + 1);
        if let Ok(Some(m)) = doc.read(|wb, _| wb.formula_error(sheet as u32, row, col, &text)) {
            self.notice = Some(m);
            return false;
        }
        let verdict = if check {
            // 入力規則の数式を計算する（D-083）。
            let (row, col) = (at.0 as i32 + 1, at.1 as i32 + 1);
            match doc.read(|wb, _| wb.check_input(sheet as u32, row, col, &text)) {
                Ok(bad) => validation::verdict(bad.as_ref()),
                Err(m) => validation::Verdict::Refuse(m),
            }
        } else {
            validation::Verdict::Commit
        };
        let tell = match verdict {
            validation::Verdict::Commit => None,
            validation::Verdict::Tell(m) => Some(m),
            validation::Verdict::Ask(message) => {
                self.ask = Some(validation::InputAsk {
                    sheet,
                    at,
                    text,
                    message,
                });
                return false;
            }
            validation::Verdict::Refuse(m) => {
                self.notice = Some(m);
                return false;
            }
        };
        match doc.apply(edit) {
            Ok(a) => {
                self.ask = None;
                self.note_applied(&a);
                if let Some(e) = self.edit.take() {
                    self.go_home(&e);
                }
                self.changed_values(&a);
                if tell.is_some() {
                    self.notice = tell;
                }
                true
            }
            Err(msg) => {
                self.notice = Some(msg);
                false
            }
        }
    }

    pub fn cancel_edit(&mut self) {
        self.ask = None;
        if let Some(e) = self.edit.take() {
            self.go_home(&e);
        }
    }

    /// 参照を数式に入れる（続けて選んでいれば置き換える）。`sheet` が編集中のセルのシートと違えばシート名を付ける。
    fn put_ref(
        &mut self,
        sheet: usize,
        anchor: (usize, usize),
        end: (usize, usize),
        dragging: bool,
    ) {
        let name = self.sheets.get(sheet).map(|s| s.0.clone());
        let Some(e) = &mut self.edit else {
            return;
        };
        let prefix = name.filter(|_| sheet != e.sheet);
        let text = fi::ref_text(prefix.as_deref(), anchor, end);
        let at = e.input.cursor();
        let range = e.live_pick().map_or(at..at, |p| p.range.clone());
        e.replace_bytes(range.clone(), &text);
        e.pick = Some(Pick {
            range: range.start..range.start + text.len(),
            after: e.input.text().to_string(),
            sheet,
            anchor,
            end,
            dragging,
        });
    }

    /// 数式の入力中に表のセルを押した: 参照を選べる状態なら参照を入れて true（Shift なら続けて選んだ参照を広げる）。
    /// 編集中のセル自身・参照を選べない状態なら false（ふつうのクリック）。
    pub fn pick_click(&mut self, at: (usize, usize), extend: bool) -> bool {
        let active = self.active;
        let Some(e) = &self.edit else {
            return false;
        };
        if !e.can_pick() || (e.sheet == active && e.at == at) {
            return false;
        }
        let anchor = match e.live_pick() {
            Some(p) if extend && p.sheet == active => p.anchor,
            _ => at,
        };
        self.put_ref(active, anchor, at, true);
        true
    }

    /// 参照を選ぶドラッグの途中（`at` まで広げる）。ドラッグ中でなければ false。
    pub fn pick_drag(&mut self, at: (usize, usize)) -> bool {
        let Some(p) = self.picking() else {
            return false;
        };
        let (sheet, anchor) = (p.sheet, p.anchor);
        if p.end != at {
            self.put_ref(sheet, anchor, at, true);
        }
        true
    }

    fn picking(&self) -> Option<&Pick> {
        self.edit
            .as_ref()?
            .live_pick()
            .filter(|p| p.dragging && p.sheet == self.active)
    }

    /// 参照を選ぶドラッグを終える（ボタンを離した）。
    pub fn end_pick_drag(&mut self) {
        if let Some(p) = self.edit.as_mut().and_then(|e| e.pick.as_mut()) {
            p.dragging = false;
        }
    }

    /// 矢印で参照を選ぶ（打って始めた数式で参照を選べる状態のとき）。選んだら true。
    /// 続けて選んでいればその端から、無ければ編集中のセルから動かす。Shift なら範囲を広げる。
    fn pick_move(&mut self, dr: isize, dc: isize, extend: bool, vp: (f32, f32)) -> bool {
        let active = self.active;
        let Some(e) = &self.edit else {
            return false;
        };
        if e.mode != EditMode::Typed || !e.can_pick() {
            return false;
        }
        let (anchor, end) = match e.live_pick() {
            Some(p) if p.sheet == active => (p.anchor, p.end),
            _ if e.sheet == active => (e.at, e.at),
            _ => (self.state.sel, self.state.sel),
        };
        let src = self.src();
        let clamp =
            |v: usize, d: isize, n: usize| v.saturating_add_signed(d).min(n.saturating_sub(1));
        let end = (clamp(end.0, dr, src.rows()), clamp(end.1, dc, src.cols()));
        // 選んだ参照が見えるようにスクロールだけ動かす（表の選択は変えない）。
        let mut probe = self.state;
        probe.select(end.0, end.1, src, vp, self.panes());
        self.state.scroll = probe.scroll;
        self.put_ref(active, if extend { anchor } else { end }, end, false);
        true
    }

    /// F4: カーソルのある参照の $ を切り替える。続けて選んでいた参照なら、そのまま続けて選べる。
    fn toggle_abs(&mut self) {
        let Some(e) = &mut self.edit else {
            return;
        };
        if e.input.is_composing() {
            return;
        }
        let Some((text, r)) = fi::toggle_abs(e.input.text(), e.input.cursor()) else {
            return;
        };
        let live = e.live_pick().is_some();
        e.input = LineInput::new(text);
        e.input.set_cursor_byte(r.end);
        if let Some(p) = e.pick.as_mut().filter(|_| live) {
            p.range = r;
            p.after = e.input.text().to_string();
        }
    }

    /// 関数の候補の中で上下に動く。候補が出ていなければ false。
    fn menu_move(&mut self, d: isize) -> bool {
        let Some(e) = &mut self.edit else {
            return false;
        };
        let Some((_, list)) = e.suggestions() else {
            return false;
        };
        let sel = e.menu_sel().saturating_add_signed(d).min(list.len() - 1);
        e.menu = (e.input.text().to_string(), sel, false);
        true
    }

    /// Tab: 選んでいる候補で確定する（`SUM(` まで入る）。候補が出ていなければ false。
    fn menu_accept(&mut self) -> bool {
        let Some(e) = &mut self.edit else {
            return false;
        };
        let Some((range, list)) = e.suggestions() else {
            return false;
        };
        let Some(f) = list.get(e.menu_sel()) else {
            return false;
        };
        e.replace_bytes(range, &format!("{}(", f.name));
        true
    }

    /// Esc: 候補が出ていれば候補だけ閉じる。出ていなければ false。
    fn menu_close(&mut self) -> bool {
        let Some(e) = &mut self.edit else {
            return false;
        };
        if e.suggestions().is_none() {
            return false;
        }
        e.menu = (e.input.text().to_string(), 0, true);
        true
    }

    /// 入力中に出す窓（関数の候補が先、無ければ引数の説明）。
    pub fn popup(&self) -> Option<Popup> {
        self.formula_popup().or_else(|| self.input_message())
    }

    fn formula_popup(&self) -> Option<Popup> {
        let e = self.edit.as_ref()?;
        if let Some((_, list)) = e.suggestions() {
            let sel = e.menu_sel();
            let top = (sel + 1).saturating_sub(MENU_ROWS);
            return Some(Popup::Suggest(
                list.iter()
                    .skip(top)
                    .take(MENU_ROWS)
                    .map(|f| f.name)
                    .collect(),
                sel - top,
            ));
        }
        if e.input.is_composing() {
            return None;
        }
        let (f, i) = fi::arg_at(e.input.text(), e.input.cursor())?;
        Some(Popup::Hint(fi::hint_parts(f, i)))
    }

    /// 選んだ（編集中の）セルの入力時のメッセージ。候補の一覧やグラフを選んでいる間は出さない。
    fn input_message(&self) -> Option<Popup> {
        if self.list_menu.is_some() || self.chart_sel.is_some() {
            return None;
        }
        let (r, c) = match &self.edit {
            Some(e) if e.sheet != self.active => return None,
            Some(e) => e.at,
            None => self.state.sel,
        };
        let (row, col) = (i32::try_from(r + 1).ok()?, i32::try_from(c + 1).ok()?);
        let (_, v) = self
            .doc
            .as_ref()?
            .wb
            .validation_at(self.active as u32, row, col)?;
        let shown = v.show_input && !(v.prompt_title.is_empty() && v.prompt.is_empty());
        shown.then(|| Popup::Message(v.prompt_title.clone(), v.prompt.clone()))
    }

    /// 窓を出す位置（表の左上から）: 編集中（していなければ選んでいる）セルの左下。
    /// 別のシートの式を編集しているときは表の左上。
    ///
    /// `popup_place` はこれを画面の px にして、下に入らなければセルの上に向ける:
    /// (左, 下向きなら窓の上端・上向きなら窓の下端, 上向きか)。編集していないセルが見えなければ None。
    pub fn popup_place(&self, p: &Popup, view: (f32, f32), z: f32) -> Option<(f32, f32, bool)> {
        let (x, bottom) = self.popup_at();
        let other = self.edit.as_ref().is_some_and(|e| e.sheet != self.active);
        let (r, c) = self.edit.as_ref().map_or(self.state.sel, |e| e.at);
        if self.edit.is_none() {
            self.range_box((r, c, r, c), 0, view)
                .filter(|b| b.w > 0.0 && b.h > 0.0)?;
        }
        let top = if other {
            bottom
        } else {
            bottom - self.src().row_axis().size(r)
        };
        let below = (view.1 - bottom) * z;
        let above = p.height() > below && (top - HDR_H) * z > below;
        Some((x * z, if above { top } else { bottom } * z, above))
    }

    pub fn popup_at(&self) -> (f32, f32) {
        let fallback = (HDR_W, HDR_H);
        let (r, c) = match &self.edit {
            Some(e) if e.sheet != self.active => return fallback,
            Some(e) => e.at,
            None => self.state.sel,
        };
        let (src, fz) = (self.src(), self.panes());
        (
            self.state.col_x(src, fz, c),
            self.state.row_y(src, fz, r) + src.row_axis().size(r),
        )
    }

    /// 入力中の数式の参照と色（数式の中の範囲・色・表示中のシートの範囲なら左上と右下）。
    fn ref_marks(&self) -> Vec<(fi::Ref, u32, bool)> {
        let Some(e) = &self.edit else {
            return Vec::new();
        };
        let text = e.input.text();
        let refs = fi::refs(text);
        let colors = fi::ref_colors(text, &refs);
        let active_name = &self.current().0;
        refs.into_iter()
            .zip(colors)
            .map(|(r, c)| {
                let here = match &r.sheet {
                    Some(n) => n.to_lowercase() == active_name.to_lowercase(),
                    None => e.sheet == self.active,
                };
                (r, c, here)
            })
            .collect()
    }

    /// 編集中の文字の描き方。編集していなければ None。
    pub fn edit_view(&self) -> Option<EditView> {
        let e = self.edit.as_ref()?;
        Some(EditView {
            text: e.input.text().to_string(),
            marks: self
                .ref_marks()
                .into_iter()
                .map(|(r, c, _)| (r.span, c))
                .collect(),
            selection: e.input.selection(),
            caret: e.input.cursor(),
        })
    }

    /// Delete（編集していない）: 選んだセル（範囲なら全部）を空にする。もともと空のセルは触らない。
    /// 1 回の操作（元に戻すも 1 歩、再計算も 1 回）。弾かれたら何も変えず通知に出す。
    pub fn clear_selection(&mut self) {
        if !self.cells_in_reach() {
            return;
        }
        let rect = self.sel.rect(self.state.sel);
        let sheet = self.active;
        let src = self.src();
        let mut cells = Vec::new();
        // 列全体・行全体の選択は表の外まで及ぶが、表の外のセルは空。
        let rows = self.unfiltered_runs(rect.r0, rect.r1.min(src.rows().saturating_sub(1)));
        for (a, z) in rows {
            for (r, c) in src.filled((a, z), (rect.c0, rect.c1)) {
                if !src.input(r, c).is_empty() {
                    if self.in_pivot(sheet, &Rect::cell((r, c))) {
                        self.notice = Some(crate::pivot_ui::INTO_PIVOT.into());
                        return;
                    }
                    cells.push((r as i32 + 1, c as i32 + 1, String::new()));
                }
            }
        }
        let Some(doc) = &mut self.doc else {
            return;
        };
        if cells.is_empty() {
            return;
        }
        match doc.apply(Edit::SetInputs {
            sheet: sheet as u32,
            cells,
        }) {
            Ok(a) => {
                self.note_applied(&a);
                self.changed_values(&a);
            }
            Err(msg) => self.notice = Some(msg),
        }
    }

    /// 元に戻す（`redo` なら やり直す）。変わったセルへ選択を動かす（見えなければスクロール、別のシートなら切り替え）。
    /// 複数のセルが変わったら、先頭のセルを選び、それが変わったセル全体を囲む四角の角なら四角を範囲選択にする。
    /// 失敗は通知に出す。`vp` は表の領域の大きさ。
    pub fn undo_redo(&mut self, redo: bool, vp: (f32, f32)) {
        let Some(doc) = &mut self.doc else {
            return;
        };
        let r = doc.undo_redo(redo);
        // 開いていた条件の欄・規則の欄は元に戻す前の状態（規則の番号も古い）なので閉じる。
        self.filter = None;
        self.cond.form = None;
        self.valid.form = None;
        self.list_menu = None;
        // 戻したグラフの番号は変わりうる。
        self.chart_sel = None;
        let a = match r {
            Ok(Some(a)) => a,
            Ok(None) => return,
            Err(msg) => {
                self.notice = Some(msg);
                return;
            }
        };
        self.note_applied(&a);
        if a.sheets {
            self.sheets_changed(a.structure, &a.warnings);
            return;
        }
        let Some(&(sheet, r0, c0)) = a.cells.first() else {
            // 行・列の挿入削除はそのシートへ。幅・高さ・非表示は structure も無いので表示中のまま描き直す。
            if let Some(s) = a.structure {
                self.show_sheet(s as usize);
            }
            self.changed(&a.warnings);
            return;
        };
        let sheet = sheet as usize;
        if sheet >= self.sheets.len() {
            self.changed(&a.warnings);
            return;
        }
        if sheet != self.active {
            self.active = sheet;
            self.state = GridState::new();
        }
        self.changed(&a.warnings);
        let at = ((r0 - 1).max(0) as usize, (c0 - 1).max(0) as usize);
        let same: Vec<(usize, usize)> = a
            .cells
            .iter()
            .filter(|p| p.0 as usize == sheet)
            .map(|p| ((p.1 - 1).max(0) as usize, (p.2 - 1).max(0) as usize))
            .collect();
        self.sel.collapse();
        let fz = self.panes();
        let src = &*self.sheets[sheet].1;
        self.state.select(at.0, at.1, src, vp, fz);
        // 表の外（戻して表が縮んだ）なら範囲にしない
        if let Some(far) = far_corner(&same, at)
            && self.state.sel == at
            && far.0 < src.rows()
            && far.1 < src.cols()
        {
            self.sel.extend_from(far);
        }
    }

    /// キーの操作を当てる。`vp` は表の領域の大きさ。
    pub fn key(&mut self, k: CellKey, vp: (f32, f32)) {
        if self.reader && !crate::reader_mode::allows_key(k) {
            return;
        }
        if self.chart_key(k) {
            return;
        }
        self.list_menu = None;
        match k {
            CellKey::Edit => self.begin_edit(None),
            CellKey::Retype => self.begin_edit(Some("")),
            CellKey::Commit { dr: 0, dc: 1 } if self.menu_accept() => {}
            CellKey::Commit { dr, mut dc } => {
                if self.commit_edit() {
                    let (row, col) = self.state.sel;
                    let run = self
                        .tab_run
                        .take()
                        .filter(|&(s, r, _, c)| (s, r, c) == (self.active, row, col));
                    let home = run.map_or(col, |r| r.2);
                    if dr > 0 && dc == 0 {
                        dc = home as isize - col as isize;
                        self.move_by(dr, dc, false, vp);
                    } else {
                        self.move_by(dr, dc, false, vp);
                        if dr == 0 {
                            let (row, col) = self.state.sel;
                            self.tab_run = Some((self.active, row, home, col));
                        }
                    }
                }
            }
            CellKey::Arrow { dr, dc, extend } => {
                let typed = self.edit.as_ref().map(|e| e.mode) == Some(EditMode::Typed);
                if (dc == 0 && self.menu_move(dr)) || self.pick_move(dr, dc, extend, vp) {
                } else if typed && self.commit_edit() {
                    self.move_by(dr, dc, false, vp);
                }
            }
            CellKey::Abs => self.toggle_abs(),
            CellKey::Cancel => {
                if !self.menu_close() {
                    self.cancel_edit();
                }
            }
            CellKey::Backspace => {
                if let Some(e) = &mut self.edit {
                    e.checkpoint();
                    e.input.backspace();
                }
            }
            CellKey::Delete => {
                if let Some(e) = &mut self.edit {
                    e.checkpoint();
                    e.input.delete();
                }
            }
            CellKey::Caret(m) => {
                if let Some(e) = &mut self.edit {
                    match m {
                        Caret::Left => e.input.move_left(),
                        Caret::Right => e.input.move_right(),
                        Caret::Home => e.input.home(),
                        Caret::End => e.input.end(),
                    }
                }
            }
            CellKey::Select(m) => {
                if let Some(e) = &mut self.edit {
                    let key = match m {
                        Caret::Left => "left",
                        Caret::Right => "right",
                        Caret::Home => "home",
                        Caret::End => "end",
                    };
                    e.input.move_key(key, true);
                }
            }
            CellKey::Text(op) => {
                if let Some(e) = &mut self.edit {
                    match op {
                        TextOp::All => e.input.select_all(),
                        TextOp::Undo => e.step_history(false),
                        TextOp::Redo => e.step_history(true),
                        // クリップボードに書くので main が Book::edit_copy を呼ぶ。
                        TextOp::Copy | TextOp::Cut => {}
                    }
                }
            }
            CellKey::Clear => self.clear_selection(),
            CellKey::Undo => self.undo_redo(false, vp),
            CellKey::Redo => self.undo_redo(true, vp),
            CellKey::Move { dr, dc, extend } => self.move_by(dr, dc, extend, vp),
            CellKey::Page { down, extend } => {
                let rows = ((vp.1 - HDR_H) / self.src().row_axis().size(self.state.sel.0).max(1.0))
                    .floor()
                    .max(1.0) as isize;
                self.move_by(if down { rows } else { -rows }, 0, extend, vp);
            }
            CellKey::Jump { dr, dc, extend } => {
                let src = self.src();
                let (r, c) = self.moving(extend);
                // shortcut: 非表示の行・列も端の判定に入る。フィルター中に困れば飛ばす。
                let to = if dr != 0 {
                    let filled = |i| !src.value(i, c).is_empty();
                    (data_edge(filled, r, dr, src.rows()), c)
                } else {
                    let filled = |i| !src.value(r, i).is_empty();
                    (r, data_edge(filled, c, dc, src.cols()))
                };
                self.move_to(to, extend, vp);
            }
            CellKey::Goto { to, extend } => {
                let (rows, cols) = self.src().used();
                // 枠を固定していれば、固定の外の左上・左端へ（Excel と同じ。固定の中へ移ると表が送られない）。
                let (fr, fc) = self.panes();
                let at = match to {
                    Goto::First => (fr, fc),
                    Goto::RowStart => (self.moving(extend).0, fc),
                    Goto::Last => (rows.saturating_sub(1), cols.saturating_sub(1)),
                };
                self.move_to(at, extend, vp);
            }
            CellKey::SelectAll => self.click_head(Head::Corner, false),
            CellKey::ClearCopy => self.clip.drop_mark(),
            CellKey::FillDown => {
                self.fill_copy(true);
            }
            CellKey::FillRight => {
                self.fill_copy(false);
            }
            CellKey::Sheet { back } => {
                self.step_sheet(back);
            }
            // クリップボードを読み書きするので Book::clip_key で扱う。
            CellKey::Copy { .. } | CellKey::Paste => {}
        }
    }

    /// 動きの起点: 範囲を広げるなら動く側の端、そうでなければ有効セル。
    fn moving(&self, extend: bool) -> (usize, usize) {
        if extend {
            self.sel.cursor(self.state.sel)
        } else {
            self.state.sel
        }
    }

    /// Shift+クリック・ドラッグ: 有効セルは動かさず、範囲の端を `at` にして見える所まで送る。
    pub fn select_to(&mut self, at: (usize, usize), vp: (f32, f32)) {
        let fz = self.panes();
        let mut probe = self.state;
        probe.select(at.0, at.1, self.src(), vp, fz);
        self.state.scroll = probe.scroll;
        self.sel.set_end(at);
    }

    fn move_to(&mut self, (r, c): (usize, usize), extend: bool, vp: (f32, f32)) {
        let (sr, sc) = self.moving(extend);
        let d = |to: usize, from: usize| to as isize - from as isize;
        self.move_by(d(r, sr), d(c, sc), extend, vp);
    }

    fn move_by(&mut self, dr: isize, dc: isize, extend: bool, vp: (f32, f32)) {
        let from = self.moving(extend);
        if !extend {
            self.sel.collapse();
        }
        let fz = self.panes();
        let src = &*self.sheets[self.active.min(self.sheets.len() - 1)].1;
        let mut probe = self.state;
        probe.sel = from;
        probe.move_sel(dr, dc, src, vp, fz);
        if extend {
            self.state.scroll = probe.scroll;
            self.sel.set_end(probe.sel);
        } else {
            self.state = probe;
        }
    }

    /// 表のセルを押した（`clicks` は連続の回数）。編集中に別のセルを押したら先に確定する。
    /// 選択を動かしてよければ true（同じセルを押した・確定できなかったときは false）。
    pub fn click_cell(&mut self, at: (usize, usize), clicks: usize) -> bool {
        let active = self.active;
        let at = self.src().merge_at(at.0, at.1).map_or(at, |m| (m.r0, m.c0));
        if self
            .edit
            .as_ref()
            .is_some_and(|e| e.at == at && e.sheet == active)
            || !self.commit_edit()
        {
            return false;
        }
        // 別のシートで参照を選んでいた編集を確定した: 元のシートに戻ったので、押したセルは選ばない。
        if self.active != active {
            return false;
        }
        if clicks >= 2 && self.state.sel == at {
            self.begin_edit(None);
            return false;
        }
        true
    }

    /// 見出しを押した: 列全体・行全体・全体（左上の角）を選ぶ。Shift なら有効セルから広げる。
    /// 編集中なら先に確定する（できなければ何もしない）。有効セルは、列なら見えている先頭の行、
    /// 行なら見えている先頭の列に置く（スクロールは動かさない）。
    pub fn click_head(&mut self, head: Head, shift: bool) {
        let active = self.active;
        if !self.commit_edit() || self.active != active {
            return;
        }
        let (src, fz) = (self.src(), self.panes());
        let top = src
            .row_axis()
            .at(self.state.content_y(src, fz, HDR_H))
            .unwrap_or(0);
        let left = src
            .col_axis()
            .at(self.state.content_x(src, fz, HDR_W))
            .unwrap_or(0);
        let (at, whole) = match head {
            Head::Corner => (self.state.sel, Whole::All),
            Head::Col(c) => ((top, c), Whole::Cols),
            Head::Row(r) => ((r, left), Whole::Rows),
        };
        if shift {
            self.sel.set_end(at);
        } else {
            self.sel.start_drag(at);
            self.state.sel = at;
        }
        self.sel.whole = Some(whole);
    }

    /// 見出しを押したままのドラッグ（`x`・`y` は表の左上から）: 列なら x、行なら y で端を動かす
    /// （表の中に入っても）。端が動いたら true。
    pub fn drag_head(&mut self, x: f32, y: f32) -> bool {
        let (src, fz) = (self.src(), self.panes());
        let end = self.sel.cursor(self.state.sel);
        let (r, c) = end;
        let st = &self.state;
        let at = match self.sel.whole {
            Some(Whole::Cols) => (r, src.col_axis().at(st.content_x(src, fz, x)).unwrap_or(c)),
            Some(Whole::Rows) => (src.row_axis().at(st.content_y(src, fz, y)).unwrap_or(r), c),
            _ => return false,
        };
        self.sel.set_end(at);
        at != end
    }

    /// 数式バーを押した: そこで編集する（編集中なら文字の中のカーソルの扱いに変える）。
    /// 合計: 1つのセルを選んでいれば、そこに式を入れ始める。範囲なら下のセル（横1行なら右のセル）に。
    /// 入れる先に値があるとき・表の外のときは、入れずに知らせる。
    pub fn auto_sum(&mut self, vp: (f32, f32)) {
        if !self.cells_in_reach() {
            return;
        }
        let r = self.sel.rect(self.state.sel);
        let name = |row: usize, col: usize| format!("{}{}", crate::grid::col_name(col), row + 1);
        let (at, formula) = if r.is_single() {
            let (row, col) = self.state.sel;
            (
                (row, col),
                crate::format_panel::sum_formula(self.src(), row, col),
            )
        } else {
            // shortcut: 複数の行と列を選んでも左の列だけ。要るなら列ごとに式を書く。
            let (at, end) = if r.r0 == r.r1 {
                ((r.r0, r.c1.saturating_add(1)), (r.r0, r.c1))
            } else {
                ((r.r1.saturating_add(1), r.c0), (r.r1, r.c0))
            };
            if at.0 >= self.src().rows() || at.1 >= self.src().cols() {
                self.notice = Some("合計を入れるセルがありません".into());
                return;
            }
            if !self.src().value(at.0, at.1).is_empty() {
                self.notice = Some(format!(
                    "{} に値があるので、合計を入れませんでした",
                    name(at.0, at.1)
                ));
                return;
            }
            (
                at,
                format!("=SUM({}:{})", name(r.r0, r.c0), name(end.0, end.1)),
            )
        };
        let fz = self.panes();
        self.sel.collapse();
        let src = &*self.sheets[self.active].1;
        self.state.select(at.0, at.1, src, vp, fz);
        self.begin_edit(Some(&formula));
    }

    pub fn click_formula_bar(&mut self) {
        self.leave_field();
        self.begin_edit(None);
    }

    /// 数式バーに出す文字（編集中は打っている文字）。
    pub fn formula_text(&self) -> String {
        match &self.edit {
            Some(e) => e.input.text().to_string(),
            None => self.src().input(self.state.sel.0, self.state.sel.1),
        }
    }

    /// 表示中のシートの未対応の関数のセル（0 始まり）。編集で消えたセルも構造の変更も、毎回モデルから引くので追従する
    /// （一覧は評価しないセルの控えだけを見るので軽い）。
    fn unsupported_here(&self) -> Vec<(usize, usize)> {
        let Some(doc) = &self.doc else {
            return Vec::new();
        };
        doc.wb
            .unsupported_function_cells()
            .into_iter()
            .filter(|p| p.0 as usize == self.active && p.1 >= 1 && p.2 >= 1)
            .map(|(_, r, c)| (r as usize - 1, c as usize - 1))
            .collect()
    }

    /// 数式バーに添える文言（編集していない間、選んだセルが未対応の関数なら）。
    pub fn formula_note(&self) -> Option<&'static str> {
        let here = self.edit.is_none() && self.unsupported_here().contains(&self.state.sel);
        here.then_some(UNSUPPORTED_TEXT)
    }

    /// 数式バーのカーソルのバイト位置（編集していなければ None）。
    #[cfg(test)]
    pub fn formula_caret(&self) -> Option<usize> {
        self.edit.as_ref().map(|e| e.input.cursor())
    }

    /// F6（`back` なら Shift+F6）: `from` から次の場所へ。数式バーに入ったら編集を始め、
    /// 道具バー・シートタブへ出るときは編集を確定する（確定できなければ動かない）。
    /// `panel` は右パネルが開いているか（閉じていれば飛ばす）。
    pub fn pane_step(&mut self, from: Pane, back: bool, panel: bool) -> Pane {
        let bar = self.has_bar();
        let mut to = from.next(back, panel, bar);
        // 閲覧モードは道具バーを出さず、数式バーは編集できない。
        while self.reader && matches!(to, Pane::Toolbar | Pane::Formula) {
            to = to.next(back, panel, bar);
        }
        match to {
            Pane::Formula => self.click_formula_bar(),
            Pane::Toolbar | Pane::Panel | Pane::Tabs if !self.commit_edit() => return from,
            _ => {}
        }
        to
    }

    /// 表の上に通知の帯・外での変更の帯が出ているか（F6 で回る）。入力規則の問いは表のまま Y・N で答える。
    pub fn has_bar(&self) -> bool {
        self.notice.is_some() || self.has_external()
    }

    /// 外での変更の帯が出ているか。
    pub fn has_external(&self) -> bool {
        self.file
            .as_ref()
            .is_some_and(|f| f.watcher.state().message().is_some())
    }

    /// 表と数式バーのどちらに焦点を見せるか。数式バーの編集を Enter・Esc・シートの切り替えで終えたら表に戻す
    /// （編集できない本では編集が始まらないので、数式バーのまま。そうしないと F6 が表と数式バーを往復する）。
    pub fn shown_pane(&self, stored: Pane) -> Pane {
        if stored == Pane::Formula && self.doc.is_some() && self.edit.is_none() {
            Pane::Grid
        } else {
            stored
        }
    }

    /// 見えているセルの描き方（編集中のセルは打っている文字を左寄せで出す）。
    /// 入力中の数式の参照は、同じ色の枠（`ref_boxes`）で示す。
    pub fn plan(&self, view: (f32, f32)) -> GridPlan {
        let mut p = plan_grid(
            self.src(),
            &self.state,
            self.panes(),
            self.sel.rect(self.state.sel),
            view,
        );
        if let Some(e) = self.edit.as_ref().filter(|e| e.sheet == self.active)
            && let Some(c) = p.cells.iter_mut().find(|c| c.active)
        {
            c.text = e.input.text().to_string();
            c.align = Align::Left;
            c.caret = Some(e.input.cursor());
        }
        for (r, color, here) in self.ref_marks() {
            if here && let Some(b) = self.range_box(r.bounds(), color, view) {
                p.ref_boxes.push(b);
            }
        }
        self.clean_marks(&mut p, view);
        self.explain_marks(&mut p, view);
        self.whatif_marks(&mut p, view);
        for &(s, r, c) in &self.version_marks {
            if s == self.active
                && let Some(b) = self.range_box((r, c, r, c), theme::VERSION_MARK, view)
            {
                p.ref_boxes.push(b);
            }
        }
        p.copy_box = self
            .clip
            .mark
            .as_ref()
            .filter(|m| m.sheet == self.active)
            .and_then(|m| {
                let r = m.rect;
                self.range_box((r.r0, r.c0, r.r1, r.c1), theme::COPY_MARK, view)
            });
        p.fill_box = self.fill_box(view);
        p.fill_handle = self.fill_handle(view);
        p.unsupported = self.unsupported_marks(&p, view);
        self.exact_overlay(&mut p);
        p
    }

    /// 見えている未対応の関数のセルの左上の角の印（動く部分のセルは固定の部分の下へ隠れたら出さない）。
    fn unsupported_marks(&self, p: &GridPlan, view: (f32, f32)) -> Vec<Piece> {
        let fz = self.panes();
        let (fx, fy) = (p.freeze_x.unwrap_or(HDR_W), p.freeze_y.unwrap_or(HDR_H));
        self.unsupported_here()
            .into_iter()
            .filter_map(|(r, c)| {
                let b = self.range_box((r, c, r, c), theme::UNSUPPORTED_MARK, view)?;
                let hidden = (c >= fz.1 && b.x < fx) || (r >= fz.0 && b.y < fy);
                (!hidden && b.w > 0.0 && b.h > 0.0).then_some(Piece {
                    w: UNSUPPORTED_MARK.min(b.w),
                    h: UNSUPPORTED_MARK.min(b.h),
                    ..b
                })
            })
            .collect()
    }

    /// 表示中のシートの範囲（0 始まり・両端を含む）の枠（表の左上から）。表の外へ出る分は表の端で切り、
    /// 見えていなければ None（列全体のコピーでも 1,048,576 行を描かない）。
    pub(crate) fn range_box(
        &self,
        (r0, c0, r1, c1): (usize, usize, usize, usize),
        color: u32,
        view: (f32, f32),
    ) -> Option<Piece> {
        let (src, fz, st) = (self.src(), self.panes(), &self.state);
        let (ca, ra) = (src.col_axis(), src.row_axis());
        let (rows, cols) = (src.rows(), src.cols());
        if r0 >= rows || c0 >= cols {
            return None;
        }
        let (r1, c1) = (r1.min(rows - 1), c1.min(cols - 1));
        // 固定の境目をまたぐ枠は、端の位置どうしの差（スクロールで縮む。負なら 0）。
        // shortcut: 動く部分の枠は固定の部分の上にも描く（境目で切らない）。気になれば区画ごとに切る。
        let (x, y) = (st.col_x(src, fz, c0), st.row_y(src, fz, r0));
        let (w, h) = (
            (st.col_x(src, fz, c1) + ca.size(c1) - x).max(0.0),
            (st.row_y(src, fz, r1) + ra.size(r1) - y).max(0.0),
        );
        // 見えていない枠は描かない（表の外へ出る分は描画側で切る）。
        if x + w < HDR_W || y + h < HDR_H || x > view.0 || y > view.1 {
            return None;
        }
        Some(Piece { x, y, w, h, color })
    }

    /// 編集中のセルの枠（ウィンドウの座標。IME の候補の窓の位置）。編集していなければ None。
    pub fn edit_bounds(&self, l: &Layout) -> Option<(f32, f32, f32, f32)> {
        let (r, c) = self.edit.as_ref().filter(|e| e.sheet == self.active)?.at;
        let (src, fz) = (self.src(), self.panes());
        Some((
            l.grid_origin.0 + self.state.col_x(src, fz, c) * l.zoom,
            l.grid_origin.1 + self.state.row_y(src, fz, r) * l.zoom,
            src.col_axis().size(c) * l.zoom,
            src.row_axis().size(r) * l.zoom,
        ))
    }

    /// 表示中のシートにデータのセルが 1 つも無い（使用範囲で判定）。
    pub fn is_blank(&self) -> bool {
        self.src().used() == (0, 0)
    }

    /// シートタブ: (実際の番号, 名前, 表示中か, タブの色 0xRRGGBB)。非表示のシートは飛ばす
    /// （並びが見えるタブ番号→実際の番号の写し。クリック・ドラッグは実際の番号で渡す）。
    pub fn tabs(&self) -> impl Iterator<Item = (usize, &str, bool, Option<u32>)> {
        self.sheets
            .iter()
            .enumerate()
            .filter(|(i, _)| sheet_tabs::is_shown(&self.hidden, *i))
            .map(|(i, (n, _))| {
                let color = self
                    .doc
                    .as_ref()
                    .and_then(|d| d.wb.sheet_tab_color(i as u32));
                (i, n.as_str(), i == self.active, color)
            })
    }
}

/// F6 で焦点を回す場所（Excel の F6 に倣う。Tab は表の中の移動に使う）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pane {
    #[default]
    Grid,
    Formula,
    Toolbar,
    /// 右パネル（開いているときだけ回る）。
    Panel,
    Tabs,
    /// 通知の帯・外での変更の帯（出ているときだけ回る）。
    Notice,
}

impl Pane {
    const ORDER: [Pane; 6] = [
        Pane::Grid,
        Pane::Formula,
        Pane::Toolbar,
        Pane::Panel,
        Pane::Tabs,
        Pane::Notice,
    ];

    /// 表 → 数式バー → 道具バー → 右パネル → シートタブ → 通知の帯 → 表（`back` なら逆）。
    /// 右パネルは `panel`（開いている）、通知の帯は `bar`（出ている）のときだけ通る。
    pub fn next(self, back: bool, panel: bool, bar: bool) -> Self {
        let n = Self::ORDER.len();
        let mut i = Self::ORDER.iter().position(|p| *p == self).unwrap_or(0);
        loop {
            i = (i + if back { n - 1 } else { 1 }) % n;
            let p = Self::ORDER[i];
            let shown = match p {
                Pane::Panel => panel,
                Pane::Notice => bar,
                _ => true,
            };
            if shown {
                return p;
            }
        }
    }
}

/// 焦点の場所のキー（表のキーより後で、表で扱わなかったものだけ来る）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneKey {
    /// F6・Shift+F6（`back`）: 次の場所へ。
    Cycle { back: bool },
    /// 道具バー・右パネル・シートタブの中の Tab・Shift+Tab: 欄・ボタンを順に選ぶ。
    Within { back: bool },
    /// 道具バー・右パネル・シートタブの中の Esc: 表へ戻る。
    Leave,
}

pub fn pane_key(key: &str, shift: bool, now: Pane) -> Option<PaneKey> {
    let outside = matches!(now, Pane::Toolbar | Pane::Panel | Pane::Tabs | Pane::Notice);
    match key {
        "f6" => Some(PaneKey::Cycle { back: shift }),
        "tab" if outside => Some(PaneKey::Within { back: shift }),
        "escape" if outside => Some(PaneKey::Leave),
        _ => None,
    }
}

/// 文字の中のカーソルの動き。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caret {
    Left,
    Right,
    Home,
    End,
}

/// 表のキー操作の意味（Excel と同じ）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goto {
    First,
    RowStart,
    Last,
}

/// Ctrl+矢印の行き先（Excel と同じ）: 中身が続いていれば続きの端、そうでなければ次の中身、
/// 無ければシートの端。
fn data_edge(filled: impl Fn(usize) -> bool, from: usize, step: isize, len: usize) -> usize {
    let next = |i: usize| i.checked_add_signed(step).filter(|&n| n < len);
    let Some(mut i) = next(from) else {
        return from;
    };
    if filled(from) && filled(i) {
        while let Some(n) = next(i).filter(|&n| filled(n)) {
            i = n;
        }
    } else {
        while !filled(i) {
            let Some(n) = next(i) else { break };
            i = n;
        }
    }
    i
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellKey {
    /// F2: 今の入力に追記で編集を始める（打って始めた編集なら矢印を文字の中に切り替える）。
    Edit,
    /// 編集していないときの Backspace: 空にして編集を始める。
    Retype,
    /// 確定して動く（Enter で下、Tab で右、打って始めた編集の矢印）。
    Commit {
        dr: isize,
        dc: isize,
    },
    /// Esc: 編集を取り消す。
    Cancel,
    Backspace,
    /// 編集中の Delete: カーソルの後ろの 1 文字を消す。
    Delete,
    /// F2 の編集の ←→、編集中の Home・End: 文字の中のカーソルを動かす。
    Caret(Caret),
    /// 編集していないときの Delete: 選んだセルを空にする。
    Clear,
    Undo,
    Redo,
    /// ⌘/Ctrl+矢印: データの端まで飛ぶ（Shift なら広げる）。
    Jump {
        dr: isize,
        dc: isize,
        extend: bool,
    },
    /// PageUp・PageDown: 1画面ぶん動く。
    Page {
        down: bool,
        extend: bool,
    },
    /// Home（行の先頭）・Ctrl+Home（A1）・Ctrl+End（使用範囲の右下）。
    Goto {
        to: Goto,
        extend: bool,
    },
    /// ⌘/Ctrl+A: 全体を選ぶ。
    SelectAll,
    /// 選択を動かす（Shift の矢印なら範囲を広げる）。
    Move {
        dr: isize,
        dc: isize,
        extend: bool,
    },
    /// 編集中の矢印（打って始めた編集の矢印と、F2 の編集の ↑↓）。関数の候補・参照の選択・確定して移動のどれかは
    /// Book が決める（Excel の「入力」「参照」モード）。
    Arrow {
        dr: isize,
        dc: isize,
        extend: bool,
    },
    /// F4: カーソルのある参照の $ を切り替える。
    Abs,
    /// 編集中の Shift+←→・Home・End: 文字を選びながら動かす。
    Select(Caret),
    /// 編集中の ⌘A・⌘C・⌘X・⌘Z・⌘Y: 文字の操作。
    Text(TextOp),
    /// ⌘C・⌘X（`cut`）: 選んだ範囲をコピー・切り取りする。
    Copy {
        cut: bool,
    },
    /// ⌘V: 貼り付ける。
    Paste,
    /// 編集していないときの Esc: コピーの点線を解く。
    ClearCopy,
    /// ⌘D: 下へコピー。
    FillDown,
    /// ⌘R: 右へコピー。
    FillRight,
    /// ⌘/Ctrl+PageUp・PageDown: 前・次のシート。
    Sheet {
        back: bool,
    },
}

/// キー → 操作。None は表で扱わない（文字は入力の経路へ流す）。
/// `secondary` は Mac の ⌘・他の Ctrl。`composing` は IME の変換中（Enter・Esc も IME に任せる）。
pub fn cell_key(
    key: &str,
    shift: bool,
    secondary: bool,
    editing: Option<EditMode>,
    composing: bool,
) -> Option<CellKey> {
    if composing {
        return None;
    }
    if secondary {
        // ⌘Z / Ctrl+Z で元に戻す、⌘⇧Z / Ctrl+Y でやり直す。
        let extend = shift;
        let jump = |dr, dc| Some(CellKey::Jump { dr, dc, extend });
        return match key {
            "pageup" | "pagedown" => Some(CellKey::Sheet {
                back: key == "pageup",
            }),
            "a" if editing.is_some() => Some(CellKey::Text(TextOp::All)),
            "c" if editing.is_some() => Some(CellKey::Text(TextOp::Copy)),
            "x" if editing.is_some() => Some(CellKey::Text(TextOp::Cut)),
            "z" if editing.is_some() && !shift => Some(CellKey::Text(TextOp::Undo)),
            "z" | "y" if editing.is_some() => Some(CellKey::Text(TextOp::Redo)),
            // 編集中の ⌘V は main が入力の文字に貼る。表では扱わない。
            _ if editing.is_some() => None,
            "up" => jump(-1, 0),
            "down" => jump(1, 0),
            "left" => jump(0, -1),
            "right" => jump(0, 1),
            "home" => Some(CellKey::Goto {
                to: Goto::First,
                extend,
            }),
            "end" => Some(CellKey::Goto {
                to: Goto::Last,
                extend,
            }),
            "a" => Some(CellKey::SelectAll),
            "c" => Some(CellKey::Copy { cut: false }),
            "x" => Some(CellKey::Copy { cut: true }),
            "v" => Some(CellKey::Paste),
            "d" => Some(CellKey::FillDown),
            "r" => Some(CellKey::FillRight),
            "z" if !shift => Some(CellKey::Undo),
            "z" | "y" => Some(CellKey::Redo),
            _ => None,
        };
    }
    let back = if shift { -1 } else { 1 };
    let arrow = match key {
        "up" => Some((-1, 0)),
        "down" => Some((1, 0)),
        "left" => Some((0, -1)),
        "right" => Some((0, 1)),
        _ => None,
    };
    if shift && editing == Some(EditMode::InText) {
        if key == "left" {
            return Some(CellKey::Select(Caret::Left));
        }
        if key == "right" {
            return Some(CellKey::Select(Caret::Right));
        }
    }
    if let Some((dr, dc)) = arrow {
        return Some(match editing {
            None => CellKey::Move {
                dr,
                dc,
                extend: shift,
            },
            Some(EditMode::InText) if dc < 0 => CellKey::Caret(Caret::Left),
            Some(EditMode::InText) if dc > 0 => CellKey::Caret(Caret::Right),
            Some(_) => CellKey::Arrow {
                dr,
                dc,
                extend: shift,
            },
        });
    }
    let editing = editing.is_some();
    Some(match key {
        "enter" if editing => CellKey::Commit { dr: back, dc: 0 },
        "enter" => CellKey::Move {
            dr: back,
            dc: 0,
            extend: false,
        },
        "tab" if editing => CellKey::Commit { dr: 0, dc: back },
        "tab" => CellKey::Move {
            dr: 0,
            dc: back,
            extend: false,
        },
        "escape" if editing => CellKey::Cancel,
        "escape" => CellKey::ClearCopy,
        "home" if !editing => CellKey::Goto {
            to: Goto::RowStart,
            extend: shift,
        },
        "pageup" | "pagedown" if !editing => CellKey::Page {
            down: key == "pagedown",
            extend: shift,
        },
        "f2" => CellKey::Edit,
        "f4" if editing => CellKey::Abs,
        "backspace" if editing => CellKey::Backspace,
        "backspace" => CellKey::Retype,
        "home" if editing && shift => CellKey::Select(Caret::Home),
        "end" if editing && shift => CellKey::Select(Caret::End),
        "home" if editing => CellKey::Caret(Caret::Home),
        "end" if editing => CellKey::Caret(Caret::End),
        "delete" if editing => CellKey::Delete,
        "delete" => CellKey::Clear,
        _ => return None,
    })
}

/// ウィンドウ内の座標 → 表（見出し込み）の左上からの座標。
pub fn to_grid(l: &Layout, x: f32, y: f32) -> (f32, f32) {
    (
        (x - l.grid_origin.0) / l.zoom,
        (y - l.grid_origin.1) / l.zoom,
    )
}

/// ホイールの移動量 → スクロール量（下へ回すと表は上へ流れる）。
pub fn wheel_scroll(dx: f32, dy: f32) -> (f32, f32) {
    (-dx, -dy)
}

/// ドラッグ中に動いた: 左ボタンが離れていたらドラッグを終える。続けるなら true。
pub fn keep_dragging(sel: &mut Selection, left_down: bool) -> bool {
    sel.dragging = sel.dragging && left_down;
    sel.dragging
}

/// セルが結合なら右端の列・下端の行（結合でなければ自分）。
pub fn merge_end(m: Option<render_format::Merge>, r: usize, c: usize) -> (usize, usize) {
    m.map_or((c, r), |m| (m.c1, m.r1))
}

/// セルの中の四角（罫線 1 辺・データバー）。座標はセルの左上から。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: u32,
}

impl Piece {
    /// 画面の拡大率を掛ける。
    pub fn scaled(mut self, z: f32) -> Self {
        (self.x, self.y, self.w, self.h) = (self.x * z, self.y * z, self.w * z, self.h * z);
        self
    }
}

impl GridPlan {
    /// 100% の座標で作った計画を、画面に出す大きさにする。
    pub fn scaled(mut self, z: f32) -> Self {
        for c in &mut self.cells {
            (c.left, c.top, c.w, c.h) = (c.left * z, c.top * z, c.w * z, c.h * z);
            (c.size, c.line_h, c.text_top) = (c.size * z, c.line_h * z, c.text_top * z);
            for e in &mut c.edges {
                *e = e.scaled(z);
            }
            c.bar = c.bar.map(|b| b.scaled(z));
        }
        for m in &mut self.exact_marks {
            m.1 = m.1.scaled(z);
        }
        for h in self.col_heads.iter_mut().chain(&mut self.row_heads) {
            (h.left, h.top, h.w, h.h) = (h.left * z, h.top * z, h.w * z, h.h * z);
        }
        for p in self.ref_boxes.iter_mut().chain(&mut self.unsupported) {
            *p = p.scaled(z);
        }
        self.copy_box = self.copy_box.map(|p| p.scaled(z));
        self.fill_box = self.fill_box.map(|p| p.scaled(z));
        self.fill_handle = self.fill_handle.map(|p| p.scaled(z));
        self.freeze_x = self.freeze_x.map(|x| x * z);
        self.freeze_y = self.freeze_y.map(|y| y * z);
        self
    }
}

/// 1 セルの描き方。座標は表（見出し込み）の左上から。
#[derive(Clone, Debug, PartialEq)]
pub struct CellPlan {
    /// 行・列（0 始まり）。
    pub at: (usize, usize),
    pub left: f32,
    pub top: f32,
    pub w: f32,
    pub h: f32,
    pub bg: u32,
    pub fg: u32,
    pub size: f32,
    /// 文字 1 行の高さ（折り返しは `style.wrap`）。
    pub line_h: f32,
    /// 文字の塊の上端（セルの上から。縦の配置と見積りの行数で決める）。
    pub text_top: f32,
    pub align: Align,
    /// 字体・太字・斜体・下線はここから読む。
    pub style: CellStyle,
    /// 罫線（右・下・左・上の順）。
    pub edges: Vec<Piece>,
    pub bar: Option<Piece>,
    /// 選択中のセル（枠を描く）。
    pub active: bool,
    /// 編集中のセルならカーソルのバイト位置（そこに線を描く）。
    pub caret: Option<usize>,
    pub text: String,
    /// 右端に「！」の印がある（文字はその左に収める）。
    pub mark: bool,
}

/// 列記号・行番号の 1 つ。
#[derive(Clone, Debug, PartialEq)]
pub struct HeadPlan {
    pub left: f32,
    pub top: f32,
    pub w: f32,
    pub h: f32,
    /// 選択範囲にかかる（塗る）。
    pub hot: bool,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GridPlan {
    /// 描く順（右へはみ出す文字は隣の枠に隠されないよう最後）。
    pub cells: Vec<CellPlan>,
    pub col_heads: Vec<HeadPlan>,
    pub row_heads: Vec<HeadPlan>,
    /// 入力中の数式の参照の枠（表の左上から。色は参照の色）。
    pub ref_boxes: Vec<Piece>,
    /// コピー・切り取りの範囲の点線の枠（表示中のシートにあって見えているときだけ）。
    pub copy_box: Option<Piece>,
    /// オートフィルのドラッグ中の埋める範囲の枠。
    pub fill_box: Option<Piece>,
    /// 選択範囲の右下のつまみ（出すときだけ）。
    pub fill_handle: Option<Piece>,
    /// 未対応の関数のセルの左上の角の印（見えているものだけ）。
    pub unsupported: Vec<Piece>,
    /// 「正確に見せる」で丸めが食い違うセルの「！」（行・列と場所）。
    pub exact_marks: Vec<((usize, usize), Piece)>,
    /// 固定した列の右の境目の x・固定した行の下の境目の y（表の左上から。固定が無ければ None）。
    pub freeze_x: Option<f32>,
    pub freeze_y: Option<f32>,
}

/// 見えているセルだけの描き方を決める（5000 行以上でも軽い）。`view` は表の領域の大きさ。
/// `fz` は固定した行・列の数（固定の部分はスクロールしても上・左に残す）。
pub fn plan_grid(
    src: &dyn CellSource,
    state: &GridState,
    fz: Frozen,
    rect: Rect,
    (vw, vh): (f32, f32),
) -> GridPlan {
    let (ca, ra) = (src.col_axis(), src.row_axis());
    let (rows_f, rows_s) = state.visible_rows(src, fz, vh);
    let (cols_f, cols_s) = state.visible_cols(src, fz, vw);
    let mut cells = Vec::new();
    // 描く順: 動く部分 → 上の帯 → 左の帯 → 角（固定の部分が、その下に半分隠れたセルを覆う）。
    for (rows, cols) in [
        (rows_s.clone(), cols_s.clone()),
        (rows_f.clone(), cols_s.clone()),
        (rows_s.clone(), cols_f.clone()),
        (rows_f.clone(), cols_f.clone()),
    ] {
        plan_block(src, state, fz, rect, rows, cols, &mut cells);
    }
    let col_heads = drawn_cols(src, cols_s)
        .chain(drawn_cols(src, cols_f))
        .filter(|&c| ca.size(c) > 0.0) // 幅 0 の列の見出しは作らない（SH-M5-5s17）
        .map(|c| HeadPlan {
            left: state.col_x(src, fz, c),
            top: 0.0,
            w: ca.size(c),
            h: HDR_H,
            hot: c >= rect.c0 && c <= rect.c1,
            label: col_name(c),
        })
        .collect();
    let row_heads = rows_s
        .chain(rows_f)
        .map(|r| HeadPlan {
            left: 0.0,
            top: state.row_y(src, fz, r),
            w: HDR_W,
            h: ra.size(r),
            hot: r >= rect.r0 && r <= rect.r1,
            label: (r + 1).to_string(),
        })
        .collect();
    GridPlan {
        cells,
        col_heads,
        row_heads,
        ref_boxes: Vec::new(),
        copy_box: None,
        fill_box: None,
        fill_handle: None,
        unsupported: Vec::new(),
        exact_marks: Vec::new(),
        freeze_x: (fz.1 > 0).then(|| HDR_W + ca.start(fz.1)),
        freeze_y: (fz.0 > 0).then(|| HDR_H + ra.start(fz.0)),
    }
}

/// 区画の列のうち描くかもしれない列（先頭は必ず `cols.start`。幅 0 の列のまとまりは飛ばす。SH-M5-5s17）。
fn drawn_cols(
    src: &dyn CellSource,
    cols: std::ops::Range<usize>,
) -> impl Iterator<Item = usize> + '_ {
    let end = cols.end;
    std::iter::successors(Some(cols.start), move |&c| Some(src.next_drawn_col(c + 1)))
        .take_while(move |&c| c < end)
}

/// 1 つの区画（行の範囲 × 列の範囲）のセルを `out` に足す（右へはみ出す文字は区画の最後）。
fn plan_block(
    src: &dyn CellSource,
    state: &GridState,
    fz: Frozen,
    rect: Rect,
    rows: std::ops::Range<usize>,
    cols: std::ops::Range<usize>,
    out: &mut Vec<CellPlan>,
) {
    let (ca, ra) = (src.col_axis(), src.row_axis());
    let mut cells = Vec::new();
    let mut spilled = Vec::new();
    for r in rows.clone() {
        for c in drawn_cols(src, cols.clone()) {
            let m = src.merge_at(r, c);
            if render_format::is_merge_hidden(m, r, c) {
                continue;
            }
            let mut v = src.value(r, c);
            if v.is_empty() && m.is_none() && ca.size(c) <= 0.0 {
                continue; // 幅 0 の列の空のセルは何も描かない（書式を引く前に外す。SH-M5-5s10）
            }
            let st = src.style(r, c);
            let in_range = !rect.is_single() && rect.contains(r, c);
            let (mut w, h) = render_format::cell_extent(m, r, c, ca, ra);
            let number = src.number(r, c);
            let align = render_format::resolve_align(st.halign, number.is_some());
            let size = st.size.unwrap_or(12.0);
            if let Some(n) = number.filter(|_| w > 0.0)
                && let Some(s) = render_format::fit_number(n, &v, st.fixed_fmt, size, w)
            {
                v = s;
            }
            let hidden = st.data_bar.is_some_and(|b| !b.show_value);
            let span = render_format::overflow_cols_skip(
                align,
                st.wrap,
                if hidden { "" } else { &v },
                size,
                |n| ca.size(n),
                (c, src.cols()),
                |n| {
                    src.value(r, n).is_empty()
                        && !render_format::is_merge_hidden(src.merge_at(r, n), r, n)
                },
                |n| src.next_drawn_col(n),
            );
            w = w.max(ca.start(c + span) - ca.start(c));
            if w <= 0.0 || h <= 0.0 {
                continue; // 非表示の列・行
            }
            let base = st.bg.unwrap_or(theme::CELL_BG);
            let bg = if in_range {
                theme::selected_bg(base)
            } else {
                base
            };
            // ファイルの指定はそのまま。指定が無ければ黒（Excel と同じ）。
            let fg = st.color.unwrap_or(theme::CELL_TEXT);
            // 罫線: 共有辺は太い方を 1 回だけ（右・下は自分が描き、左・上は見えている先頭だけ）。
            // shortcut: 結合セルの罫線は左上のセルの書式だけで決める。
            let (re, be) = merge_end(m, r, c);
            let right =
                render_format::shared_border(st.borders.right, src.style(r, re + 1).borders.left);
            let bottom =
                render_format::shared_border(st.borders.bottom, src.style(be + 1, c).borders.top);
            let left = if c == cols.start {
                let l = c.checked_sub(1).map(|n| src.style(r, n).borders.right);
                render_format::shared_border(l.flatten(), st.borders.left)
            } else {
                None
            };
            let top = if r == rows.start {
                let u = r.checked_sub(1).map(|n| src.style(n, c).borders.bottom);
                render_format::shared_border(u.flatten(), st.borders.top)
            } else {
                None
            };
            let piece = |x, y, w, h, color| Piece { x, y, w, h, color };
            let edges = [
                right.map(|b| piece(w - b.width, 0.0, b.width, h, b.color)),
                bottom.map(|b| piece(0.0, h - b.width, w, b.width, b.color)),
                left.map(|b| piece(0.0, 0.0, b.width, h, b.color)),
                top.map(|b| piece(0.0, 0.0, w, b.width, b.color)),
            ]
            .into_iter()
            .flatten()
            .collect();
            // 条件付き書式のデータバー（文字の下）とアイコン（左端）。
            let bar = st.data_bar.as_ref().map(|bar| {
                let (x, bw, color) = render_format::data_bar_span(bar, w);
                piece(x, 1.0, bw, h - 2.0, color)
            });
            // データバーの「値を出さない」（アイコンは残す）
            let v = if hidden { String::new() } else { v };
            let text = match st.icon {
                Some(i) => format!("{} {v}", render_format::icon_glyph(i.icon)),
                None => v,
            };
            let line_h = render_format::line_h(size);
            let lines = render_format::text_lines(&text, size, st.wrap, w);
            let text_top = render_format::text_top(st.valign, h, lines as f32 * line_h);
            let plan = CellPlan {
                at: (r, c),
                left: state.col_x(src, fz, c),
                top: state.row_y(src, fz, r),
                w,
                h,
                bg,
                fg,
                size,
                line_h,
                text_top,
                align,
                edges,
                bar,
                active: state.sel == (r, c),
                caret: None,
                text,
                mark: false,
                style: st,
            };
            if span == 1 {
                cells.push(plan);
            } else {
                spilled.push(plan);
            }
        }
    }
    out.extend(cells);
    out.extend(spilled);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format_panel::FormatCmd;
    use crate::grid::{Axis, COL_W, DemoSource, ROW_H};
    use crate::render_format::{Border, Merge};
    use std::collections::HashMap;

    /// 試験用の小さな表。値・書式・結合・列幅・行高を自由に決める。
    struct T {
        ca: Axis,
        ra: Axis,
        vals: HashMap<(usize, usize), String>,
        styles: HashMap<(usize, usize), CellStyle>,
        merges: Vec<Merge>,
    }

    impl T {
        fn new(rows: usize, cols: usize, row_h: &[(u32, f64)], col_w: &[(u32, f64)]) -> Self {
            Self {
                ca: Axis::new(cols, COL_W, col_w),
                ra: Axis::new(rows, ROW_H, row_h),
                vals: HashMap::new(),
                styles: HashMap::new(),
                merges: Vec::new(),
            }
        }
        fn val(mut self, r: usize, c: usize, v: &str) -> Self {
            self.vals.insert((r, c), v.into());
            self
        }
        fn style(mut self, r: usize, c: usize, f: impl FnOnce(&mut CellStyle)) -> Self {
            f(self.styles.entry((r, c)).or_default());
            self
        }
    }

    impl CellSource for T {
        fn rows(&self) -> usize {
            self.ra.count()
        }
        fn cols(&self) -> usize {
            self.ca.count()
        }
        fn col_axis(&self) -> &Axis {
            &self.ca
        }
        fn row_axis(&self) -> &Axis {
            &self.ra
        }
        fn value(&self, r: usize, c: usize) -> String {
            self.vals.get(&(r, c)).cloned().unwrap_or_default()
        }
        fn style(&self, r: usize, c: usize) -> CellStyle {
            self.styles.get(&(r, c)).cloned().unwrap_or_default()
        }
        fn merges(&self) -> &[Merge] {
            &self.merges
        }
    }

    fn rect(r0: usize, c0: usize, r1: usize, c1: usize) -> Rect {
        Rect { r0, c0, r1, c1 }
    }

    fn at(p: &GridPlan, left: f32, top: f32) -> &CellPlan {
        let found = p.cells.iter().find(|c| (c.left, c.top) == (left, top));
        found.unwrap_or_else(|| panic!("({left}, {top}) のセルが無い"))
    }

    fn bd(width: f32, color: u32) -> Option<Border> {
        Some(Border { width, color })
    }

    #[test]
    fn plan_positions_ranges_and_heads() {
        let src = DemoSource::new(100, 20);
        let state = GridState {
            sel: (2, 2),
            scroll: (70.0, 30.0),
        };
        let p = plan_grid(
            &src,
            &state,
            (0, 0),
            rect(2, 2, 2, 2),
            (HDR_W + 128.0, HDR_H + 40.0),
        );
        // 列 1..4（B〜D）・行 1..4 だけが見える。
        let heads = |h: &[HeadPlan]| {
            h.iter()
                .map(|h| (h.left, h.top, h.w, h.h, h.hot, h.label.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            heads(&p.col_heads),
            vec![
                (42.0, 0.0, 64.0, HDR_H, false, "B".into()),
                (106.0, 0.0, 64.0, HDR_H, true, "C".into()),
                (170.0, 0.0, 64.0, HDR_H, false, "D".into()),
            ]
        );
        assert_eq!(
            heads(&p.row_heads),
            vec![
                (0.0, 10.0, HDR_W, 20.0, false, "2".into()),
                (0.0, 30.0, HDR_W, 20.0, true, "3".into()),
                (0.0, 50.0, HDR_W, 20.0, false, "4".into()),
            ]
        );
        assert_eq!(p.cells.len(), 9);
        let first = &p.cells[0];
        assert_eq!(
            (first.left, first.top, first.w, first.h),
            (42.0, 10.0, 64.0, 20.0)
        );
        // 選択が 1 セルなら塗らず、枠だけ。
        let cur = at(&p, 106.0, 30.0);
        assert!(cur.active);
        assert_eq!((cur.bg, cur.fg), (theme::CELL_BG, theme::CELL_TEXT));
        assert!(!first.active);
        // 既定は下揃え: 1 行（12px * 1.3）をセルの下に付ける。
        assert_eq!((cur.line_h, cur.text_top), (12.0 * 1.3, 20.0 - 12.0 * 1.3));
    }

    #[test]
    fn cell_colors_default_to_black_on_white_and_keep_the_file_colors() {
        let src = T::new(3, 3, &[], &[])
            .style(1, 1, |s| {
                s.bg = Some(0x000000);
                s.color = Some(0xffffff);
            })
            .style(1, 2, |s| s.color = Some(0xffffff));
        let state = GridState {
            sel: (0, 0),
            scroll: (0.0, 0.0),
        };
        let p = plan_grid(
            &src,
            &state,
            (0, 0),
            rect(0, 0, 0, 0),
            (HDR_W + 192.0, HDR_H + 60.0),
        );
        let colors = |c: f32, r: f32| {
            let x = at(&p, HDR_W + 64.0 * c, HDR_H + 20.0 * r);
            (x.bg, x.fg)
        };
        assert_eq!(colors(0.0, 1.0), (0xffffff, 0x000000));
        assert_eq!(colors(1.0, 1.0), (0x000000, 0xffffff));
        assert_eq!(colors(2.0, 1.0), (0xffffff, 0xffffff));
    }

    #[test]
    fn plan_range_fill_and_head_bounds() {
        let src = DemoSource::new(10, 10);
        let state = GridState {
            sel: (2, 2),
            scroll: (0.0, 0.0),
        };
        let p = plan_grid(
            &src,
            &state,
            (0, 0),
            rect(1, 1, 2, 2),
            (HDR_W + 256.0, HDR_H + 80.0),
        );
        let hot = |h: &[HeadPlan]| h.iter().map(|h| h.hot).collect::<Vec<_>>();
        assert_eq!(hot(&p.col_heads), [false, true, true, false]);
        assert_eq!(hot(&p.row_heads), [false, true, true, false]);
        let fill = |l, t| at(&p, l, t).bg;
        assert_eq!(
            fill(HDR_W + 64.0, HDR_H + 20.0),
            theme::selected_bg(theme::CELL_BG)
        );
        assert_eq!(
            fill(HDR_W + 128.0, HDR_H + 40.0),
            theme::selected_bg(theme::CELL_BG)
        );
        assert_eq!(fill(HDR_W + 192.0, HDR_H + 60.0), theme::CELL_BG);
        assert_eq!(fill(HDR_W, HDR_H), theme::CELL_BG);
    }

    #[test]
    fn plan_spills_into_empty_neighbor_and_draws_it_last() {
        let src = T::new(2, 5, &[], &[])
            .val(0, 1, "abcdefghij")
            .val(0, 3, "x")
            .val(1, 1, "abcdefghij")
            .val(1, 2, "y");
        let p = plan_grid(
            &src,
            &GridState::new(),
            (0, 0),
            rect(0, 0, 0, 0),
            (HDR_W + 320.0, HDR_H + 40.0),
        );
        assert_eq!(p.cells.len(), 10);
        let last = &p.cells[9];
        assert_eq!((last.left, last.top, last.w), (HDR_W + 64.0, HDR_H, 128.0));
        // 右が埋まっていればはみ出さない。
        assert_eq!(at(&p, HDR_W + 64.0, HDR_H + 20.0).w, 64.0);
        // はみ出さないセルは元の順。
        let order: Vec<_> = p.cells[..9].iter().map(|c| (c.left, c.top)).collect();
        assert_eq!(order[0], (HDR_W, HDR_H));
        assert_eq!(order[1], (HDR_W + 128.0, HDR_H));
    }

    #[test]
    fn plan_skips_hidden_rows_and_cols() {
        // 右隣が埋まっていれば、幅 0 の列の空セルははみ出さない。
        let src = T::new(3, 3, &[(1, 0.0)], &[(1, 0.0)])
            .val(0, 2, "z")
            .val(1, 2, "z")
            .val(2, 2, "z");
        let p = plan_grid(
            &src,
            &GridState::new(),
            (0, 0),
            rect(0, 0, 0, 0),
            (HDR_W + 300.0, HDR_H + 300.0),
        );
        let pos: Vec<_> = p.cells.iter().map(|c| (c.left, c.top)).collect();
        assert_eq!(
            pos,
            [
                (HDR_W, HDR_H),
                (HDR_W + 64.0, HDR_H),
                (HDR_W, HDR_H + 20.0),
                (HDR_W + 64.0, HDR_H + 20.0)
            ]
        );
    }

    #[test]
    fn plan_borders_share_edges_with_neighbors() {
        let src = T::new(4, 4, &[], &[])
            .style(1, 1, |s| s.borders.left = bd(1.0, 0x111111))
            .style(1, 0, |s| s.borders.right = bd(3.0, 0x333333))
            .style(1, 2, |s| s.borders.left = bd(2.0, 0x222222))
            .style(0, 1, |s| s.borders.bottom = bd(2.0, 0x444444))
            .style(2, 1, |s| s.borders.top = bd(1.5, 0x555555));
        let state = GridState {
            sel: (1, 1),
            scroll: (64.0, 20.0),
        };
        let p = plan_grid(
            &src,
            &state,
            (0, 0),
            rect(1, 1, 1, 1),
            (HDR_W + 192.0, HDR_H + 60.0),
        );
        let piece = |x, y, w, h, color| Piece { x, y, w, h, color };
        // 見えている先頭（1,1）: 右・下は隣と共有、左・上は見えない隣と共有。
        assert_eq!(
            at(&p, HDR_W, HDR_H).edges,
            [
                piece(62.0, 0.0, 2.0, 20.0, 0x222222),
                piece(0.0, 18.5, 64.0, 1.5, 0x555555),
                piece(0.0, 0.0, 3.0, 20.0, 0x333333),
                piece(0.0, 0.0, 64.0, 2.0, 0x444444),
            ]
        );
        // 先頭でない列・行の左・上は描かない（隣の右・下が描く）。
        assert_eq!(at(&p, HDR_W + 64.0, HDR_H).edges, []);
        assert_eq!(at(&p, HDR_W, HDR_H + 20.0).edges, []);
    }

    #[test]
    fn plan_data_bar_icon_and_wrap() {
        let bar = ppew_sml::DataBarFmt {
            len: 0.5,
            color: 0x638ec6,
            negative_color: 0xff0000,
            axis: 0.0,
            show_value: true,
        };
        let src = T::new(1, 1, &[(0, 30.0)], &[])
            .val(0, 0, "7")
            .style(0, 0, |s| {
                s.wrap = true;
                s.data_bar = Some(bar);
                s.icon = Some(ppew_sml::IconFmt { icon: 0, color: 0 });
            });
        let p = plan_grid(
            &src,
            &GridState::new(),
            (0, 0),
            rect(0, 0, 0, 0),
            (HDR_W + 64.0, HDR_H + 30.0),
        );
        let c = &p.cells[0];
        assert_eq!(
            c.bar,
            Some(Piece {
                x: 0.0,
                y: 1.0,
                w: 32.0,
                h: 28.0,
                color: 0x638ec6
            })
        );
        assert!(c.style.wrap);
        assert_eq!((c.line_h, c.text_top), (12.0 * 1.3, 30.0 - 12.0 * 1.3));
        assert_eq!(c.text, format!("{} 7", render_format::icon_glyph(0)));
        let hidden = ppew_sml::DataBarFmt {
            show_value: false,
            ..bar
        };
        let src = T::new(1, 2, &[], &[])
            .val(0, 0, "abcdefghijklmnop")
            .style(0, 0, |s| s.data_bar = Some(hidden));
        let p = plan_grid(
            &src,
            &GridState::new(),
            (0, 0),
            rect(0, 0, 0, 0),
            (HDR_W + 128.0, HDR_H + 20.0),
        );
        // 値は出さず、右の空のセルへも広がらない。バーは残る
        let c = &p.cells[0];
        assert_eq!((c.text.as_str(), c.w, c.bar.is_some()), ("", 64.0, true));
    }

    #[test]
    fn merge_end_is_col_then_row() {
        let m = [Merge {
            r0: 1,
            c0: 1,
            r1: 2,
            c1: 3,
        }];
        let end = |r, c| merge_end(render_format::merge_at(&m, r, c), r, c);
        assert_eq!(end(1, 1), (3, 2));
        assert_eq!(end(4, 5), (5, 4));
    }

    fn two_sheets() -> Book {
        Book::new(vec![
            ("A".into(), Box::new(DemoSource::new(2, 2))),
            ("B".into(), Box::new(DemoSource::new(0, 0))),
        ])
    }

    #[test]
    fn blank_note_sits_below_header() {
        assert_eq!(BLANK_NOTE_TOP, 80.0); // 列記号の行（20）の下 60
    }

    #[test]
    fn book_src_clamps_active_and_blank() {
        let mut b = two_sheets();
        assert!(!b.is_blank());
        b.active = 5;
        assert_eq!(b.current().0, "B");
        assert!(b.is_blank());
    }

    #[test]
    fn book_switch_resets_view_and_ignores_out_of_range() {
        let mut b = two_sheets();
        b.state.sel = (1, 1);
        b.sel.start_drag((0, 0));
        assert!(b.switch(1));
        assert_eq!((b.active, b.state.sel), (1, (0, 0)));
        assert_eq!(b.sel, Selection::default());
        assert!(!b.switch(2));
        assert_eq!(b.active, 1);
        let tabs: Vec<_> = b.tabs().collect();
        assert_eq!(tabs, [(0, "A", false, None), (1, "B", true, None)]);
    }

    #[test]
    fn book_from_parts_needs_a_sheet_and_joins_notices() {
        assert!(Book::from_parts(Vec::new(), &[], None, Vec::new(), None).is_none());
        let one = || -> Sheets { vec![("A".into(), Box::new(DemoSource::new(1, 1)))] };
        let w = ["w1".to_string()];
        let b = Book::from_parts(one(), &w, Some("f".into()), vec![Default::default()], None);
        let b = b.unwrap_or_else(|| panic!("開けるはず"));
        let joined = ui_layout::notice_text(&w).map(|n| format!("{n}　f"));
        assert_eq!(b.notice, joined);
        assert_eq!(b.prints.len(), 1);
        let quiet = Book::from_parts(one(), &[], None, Vec::new(), None);
        assert_eq!(quiet.map(|b| b.notice), Some(None));
    }

    #[test]
    fn enter_after_tab_goes_back_to_the_first_column() {
        let mut b = Book::new(vec![("A".into(), Box::new(DemoSource::new(9, 9)) as _)]);
        let vp = (800.0, 600.0);
        let key = |b: &mut Book, dr, dc| b.key(CellKey::Commit { dr, dc }, vp);
        b.state.sel = (1, 1);
        key(&mut b, 0, 1);
        key(&mut b, 0, 1);
        key(&mut b, 1, 0);
        assert_eq!(b.state.sel, (2, 1));
        // 別の場所へ移った後の Enter は、そのまま下へ。
        key(&mut b, 0, 1);
        b.state.sel = (5, 5);
        key(&mut b, 1, 0);
        assert_eq!(b.state.sel, (6, 5));
    }

    /// 値の入力・Delete の後に直した写しは、作り直した写しと同じ（AC-032 の速い道）。
    #[test]
    fn commit_and_delete_patch_shown_sheet_like_rebuild() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (grids, w, f, prints, doc) = load(&dir.join("../../tests/fixtures/calc_basic.xlsx"))
            .unwrap_or_else(|e| panic!("{e}"));
        let sheets = grids
            .into_iter()
            .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
            .collect();
        let mut b = Book::from_parts(sheets, &w, f, prints, Some(doc))
            .unwrap_or_else(|| panic!("開けるはず"));
        let same_as_rebuild = |b: &mut Book| {
            let Some(doc) = &mut b.doc else { panic!("doc") };
            let fresh = book::SheetGrid::from_sheet(&doc.wb, 0, &mut doc.fonts);
            let g = b.sheets[0]
                .1
                .as_any_mut()
                .and_then(|g| g.downcast_mut::<book::SheetGrid>())
                .unwrap_or_else(|| panic!("写し"));
            assert_eq!(*g, fresh);
            assert_eq!(doc.stale, vec![false]);
        };
        b.state.sel = (0, 0);
        b.type_text(None, "20");
        assert!(b.commit_edit());
        assert_eq!(b.src().value(1, 0), "23");
        same_as_rebuild(&mut b);
        b.state.sel = (0, 0);
        b.clear_selection();
        assert_eq!(b.src().value(1, 0), "3");
        same_as_rebuild(&mut b);
        // 元に戻す・やり直す・その後の確定でも同じ。
        for redo in [false, false, true] {
            b.undo_redo(redo, VP);
            same_as_rebuild(&mut b);
        }
        b.state.sel = (0, 0);
        b.type_text(None, "5000000000");
        assert!(b.commit_edit());
        same_as_rebuild(&mut b);
        // 保存する計算済みの値は、写しの直し方に依らず本の値。
        let Some(doc) = &b.doc else { panic!("doc") };
        let bytes = crate::autosave::xlsx_bytes(doc).unwrap_or_else(|e| panic!("{e:?}"));
        let again = ppew_sml::open_xlsx_bytes(&bytes).unwrap_or_else(|e| panic!("{e:?}"));
        for (r, c) in doc.wb.non_empty_cells(0) {
            let (r, c) = (r as i32 + 1, c as i32 + 1);
            assert_eq!(again.value(0, r, c), doc.wb.value(0, r, c), "{r},{c}");
        }
        assert_eq!(b.src().value(1, 0), "5000000003");
    }

    #[test]
    fn load_reads_fixture_and_reports_errors() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (sheets, _, _, prints, doc) = load(&dir.join("../../tests/fixtures/calc_basic.xlsx"))
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(!sheets.is_empty());
        assert_eq!(prints.len(), sheets.len());
        assert_eq!(doc.stale, vec![false; sheets.len()]);
        assert_eq!(
            load(&dir.join("no-such.xlsx")).err().as_deref(),
            Some(READ_ERROR_TEXT)
        );
        assert_eq!(
            load(&dir.join("Cargo.toml")).err().as_deref(),
            Some(crate::ui_layout::OPEN_ERROR_TEXT)
        );
    }

    #[test]
    fn pointer_and_wheel_conversions() {
        let l = Layout {
            zoom: 1.0,
            covered: 0.0,
            grid_origin: (10.0, 68.0),
            grid_size: (500.0, 400.0),
        };
        assert_eq!(to_grid(&l, 100.0, 100.0), (90.0, 32.0));
        assert_eq!(wheel_scroll(3.0, -4.0), (-3.0, 4.0));
    }

    #[test]
    fn drag_ends_when_button_released() {
        let mut s = Selection::default();
        assert!(!keep_dragging(&mut s, true)); // ドラッグしていない
        s.start_drag((0, 0));
        assert!(keep_dragging(&mut s, true));
        assert!(!keep_dragging(&mut s, false));
        assert!(!s.dragging);
    }

    fn fixture_book(name: &str) -> Book {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (grids, w, f, prints, doc) =
            load(&dir.join("../../tests/fixtures").join(name)).unwrap_or_else(|e| panic!("{e}"));
        let sheets = grids
            .into_iter()
            .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
            .collect();
        Book::from_parts(sheets, &w, f, prints, Some(doc)).unwrap_or_else(|| panic!("開けるはず"))
    }

    const VP: (f32, f32) = (HDR_W + 640.0, HDR_H + 400.0);

    /// キーを押す（Shift・⌘ なし）。
    fn press(b: &mut Book, key: &str, shift: bool) {
        let mode = b.edit.as_ref().map(|e| e.mode);
        let composing = b.edit.as_ref().is_some_and(|e| e.input.is_composing());
        if let Some(k) = cell_key(key, shift, false, mode, composing) {
            b.key(k, VP);
        }
    }

    /// ⌘Z（`redo` なら ⌘⇧Z）。
    fn press_undo(b: &mut Book, redo: bool) {
        let mode = b.edit.as_ref().map(|e| e.mode);
        if let Some(k) = cell_key("z", redo, true, mode, false) {
            b.key(k, VP);
        }
    }

    fn can_undo(b: &Book) -> bool {
        b.doc.as_ref().is_some_and(|d| d.wb.can_undo())
    }

    #[test]
    fn cell_input_keys_map_like_excel() {
        use CellKey::*;
        let (t, f) = (Some(EditMode::Typed), Some(EditMode::InText));
        let k = |key, shift, ed| cell_key(key, shift, false, ed, false);
        let mv = |dr, dc, extend| Some(Move { dr, dc, extend });
        // 編集していない: 矢印・Enter・Tab は移動、F2 で編集、Backspace は空にして編集、Esc は扱わない。
        assert_eq!(k("up", false, None), mv(-1, 0, false));
        assert_eq!(k("down", true, None), mv(1, 0, true));
        assert_eq!(k("left", false, None), mv(0, -1, false));
        assert_eq!(k("right", false, None), mv(0, 1, false));
        assert_eq!(k("enter", false, None), mv(1, 0, false));
        assert_eq!(k("enter", true, None), mv(-1, 0, false));
        assert_eq!(k("tab", false, None), mv(0, 1, false));
        assert_eq!(k("tab", true, None), mv(0, -1, false));
        assert_eq!(k("f2", false, None), Some(Edit));
        assert_eq!(k("backspace", false, None), Some(Retype));
        assert_eq!(k("escape", false, None), Some(ClearCopy));
        assert_eq!(k("a", false, None), None);
        // 打って始めた編集: 矢印は Book が決める（参照の選択・候補・確定して移動）。
        let arrow = |dr, dc, extend| Some(Arrow { dr, dc, extend });
        assert_eq!(k("left", false, t), arrow(0, -1, false));
        assert_eq!(k("up", true, t), arrow(-1, 0, true));
        assert_eq!(k("enter", false, t), Some(Commit { dr: 1, dc: 0 }));
        assert_eq!(k("enter", true, t), Some(Commit { dr: -1, dc: 0 }));
        assert_eq!(k("tab", false, t), Some(Commit { dr: 0, dc: 1 }));
        assert_eq!(k("tab", true, f), Some(Commit { dr: 0, dc: -1 }));
        assert_eq!(k("escape", false, t), Some(Cancel));
        assert_eq!(k("backspace", false, f), Some(Backspace));
        assert_eq!(k("f2", false, t), Some(Edit));
        assert_eq!(k("x", false, t), None);
        // F2 の編集: ←→ は文字の中のカーソル、↑↓ は Book へ（関数の候補だけ動かす）。
        assert_eq!(k("left", false, f), Some(Caret(super::Caret::Left)));
        assert_eq!(k("right", true, f), Some(Select(super::Caret::Right)));
        assert_eq!(k("down", false, f), arrow(1, 0, false));
        assert_eq!(k("up", false, f), arrow(-1, 0, false));
        // F4 は編集中だけ。
        assert_eq!(k("f4", false, t), Some(Abs));
        assert_eq!(k("f4", false, None), None);
        // 編集中の Home・End はどちらの始め方でも文字の中、Delete はカーソルの後ろを消す。
        assert_eq!(k("home", false, f), Some(Caret(super::Caret::Home)));
        assert_eq!(k("end", false, t), Some(Caret(super::Caret::End)));
        assert_eq!(k("delete", false, t), Some(Delete));
        assert_eq!(k("delete", false, f), Some(Delete));
        // 編集していない: Delete は選んだセルを空に、Home は行の先頭へ、End は扱わない。
        assert_eq!(k("delete", false, None), Some(Clear));
        let to = crate::sheet_view::Goto::RowStart;
        assert_eq!(k("home", false, None), Some(Goto { to, extend: false }));
        assert_eq!(k("end", false, None), None);
        // ⌘Z・⌘⇧Z・Ctrl+Y。編集中は打った文字を戻す。
        assert_eq!(cell_key("z", false, true, None, false), Some(Undo));
        assert_eq!(cell_key("z", true, true, None, false), Some(Redo));
        assert_eq!(cell_key("y", false, true, None, false), Some(Redo));
        assert_eq!(
            cell_key("z", false, true, t, false),
            Some(Text(TextOp::Undo))
        );
        assert_eq!(
            cell_key("y", false, true, f, false),
            Some(Text(TextOp::Redo))
        );
        assert_eq!(cell_key("a", false, true, None, false), Some(SelectAll));
        // 変換中は Enter・Esc も IME に任せる。
        assert_eq!(cell_key("enter", false, false, t, true), None);
        assert_eq!(cell_key("escape", false, false, t, true), None);
        assert_eq!(cell_key("z", false, true, t, true), None);
    }

    #[test]
    fn cell_input_typing_overwrites_and_enter_recalculates() {
        let mut b = fixture_book("calc_basic.xlsx");
        assert_eq!(b.src().value(0, 0), "10");
        b.type_text(None, "2");
        b.type_text(None, "0");
        let e = b.edit.as_ref().unwrap_or_else(|| panic!("編集中のはず"));
        assert_eq!(
            (e.at, e.mode, e.input.text()),
            ((0, 0), EditMode::Typed, "20")
        );
        // 編集中のセルと数式バーは打っている文字。
        assert_eq!(b.formula_text(), "20");
        let p = b.plan(VP);
        let c = p
            .cells
            .iter()
            .find(|c| c.active)
            .unwrap_or_else(|| panic!("選択"));
        assert_eq!(
            (c.text.as_str(), c.align, c.caret),
            ("20", Align::Left, Some(2))
        );
        assert_eq!(p.cells.iter().filter(|c| c.caret.is_some()).count(), 1);
        press(&mut b, "enter", false);
        assert!(b.edit.is_none());
        assert_eq!(b.state.sel, (1, 0));
        // A1 は 20、A2（=A1+B1）は再計算される。行・列は 1 始まりへ正しく換算する。
        assert_eq!(b.src().value(0, 0), "20");
        assert_eq!(b.src().value(1, 0), "23");
        assert_eq!(b.src().value(0, 1), "3");
        assert_eq!(b.formula_text(), "=A1+B1");
        assert!(!b.plan(VP).cells.iter().any(|c| c.caret.is_some()));
        assert!(can_undo(&b));
    }

    #[test]
    fn cell_input_f2_appends_and_escape_restores() {
        let mut b = fixture_book("calc_basic.xlsx");
        press(&mut b, "down", false);
        press(&mut b, "f2", false);
        assert_eq!(b.formula_text(), "=A1+B1");
        b.type_text(None, "*2");
        assert_eq!(b.formula_text(), "=A1+B1*2");
        press(&mut b, "backspace", false);
        assert_eq!(b.formula_text(), "=A1+B1*");
        // F2 の編集では矢印で確定しない。
        press(&mut b, "right", false);
        assert_eq!((b.state.sel, b.edit.is_some()), ((1, 0), true));
        press(&mut b, "escape", false);
        assert!(b.edit.is_none());
        assert_eq!(b.formula_text(), "=A1+B1");
        assert_eq!(b.src().value(1, 0), "13");
        assert!(!can_undo(&b));
        // 同じ入力のまま確定しても操作は積まない。
        press(&mut b, "f2", false);
        press(&mut b, "enter", false);
        assert_eq!(b.state.sel, (2, 0));
        assert!(!can_undo(&b));
    }

    #[test]
    fn cell_input_typed_arrows_commit_and_f2_switches_mode() {
        let mut b = fixture_book("calc_basic.xlsx");
        b.state.sel = (3, 2);
        b.type_text(None, "x");
        press(&mut b, "f2", false); // 打って始めた編集を文字の中のカーソルの扱いへ
        assert_eq!(b.edit.as_ref().map(|e| e.mode), Some(EditMode::InText));
        press(&mut b, "left", false);
        assert_eq!(b.state.sel, (3, 2));
        press(&mut b, "escape", false);
        b.type_text(None, "y");
        press(&mut b, "left", false);
        assert_eq!(b.state.sel, (3, 1));
        assert_eq!(b.src().value(3, 2), "y");
        b.type_text(None, "z");
        press(&mut b, "up", false);
        assert_eq!((b.state.sel, b.src().value(3, 1).as_str()), ((2, 1), "z"));
    }

    #[test]
    fn ctrl_page_keys_step_through_sheets() {
        use CellKey::Sheet;
        let k = |key| cell_key(key, false, true, None, false);
        assert_eq!(k("pagedown"), Some(Sheet { back: false }));
        assert_eq!(k("pageup"), Some(Sheet { back: true }));
    }

    #[test]
    fn cell_input_enter_tab_targets_and_sheet_edges() {
        let mut b = fixture_book("calc_basic.xlsx");
        b.type_text(None, "1");
        press(&mut b, "tab", false);
        assert_eq!(b.state.sel, (0, 1));
        b.type_text(None, "2");
        press(&mut b, "tab", true);
        assert_eq!(b.state.sel, (0, 0));
        // 端: 1 行目で Shift+Enter、A 列で Shift+Tab はその場で確定。
        b.type_text(None, "3");
        press(&mut b, "enter", true);
        assert_eq!(b.state.sel, (0, 0));
        b.type_text(None, "4");
        press(&mut b, "tab", true);
        assert_eq!(b.state.sel, (0, 0));
        assert_eq!(b.src().value(0, 0), "4");
        // 出している表の最後の列で Tab、最後の行で Enter: 表が延びて先へ動く。
        let (rows, cols) = (b.src().rows(), b.src().cols());
        b.state.sel = (rows - 1, cols - 1);
        b.type_text(None, "5");
        press(&mut b, "tab", false);
        assert_eq!(b.state.sel, (rows - 1, cols));
        b.state.sel = (rows - 1, cols - 1);
        b.type_text(None, "6");
        press(&mut b, "enter", false);
        assert_eq!(b.state.sel, (rows, cols - 1));
        assert_eq!(b.src().value(rows - 1, cols - 1), "6");
        // 編集していない Enter・Tab も同じ向きに動く。
        b.state.sel = (2, 2);
        press(&mut b, "enter", false);
        press(&mut b, "tab", false);
        assert_eq!(b.state.sel, (3, 3));
        press(&mut b, "enter", true);
        press(&mut b, "tab", true);
        assert_eq!(b.state.sel, (2, 2));
    }

    #[test]
    fn cell_input_undo_redo_updates_view() {
        let mut b = fixture_book("calc_basic.xlsx");
        b.type_text(None, "20");
        press(&mut b, "enter", false);
        let undo = cell_key("z", false, true, None, false);
        let redo = cell_key("z", true, true, None, false);
        b.key(undo.unwrap_or(CellKey::Cancel), VP);
        assert_eq!(
            (b.src().value(0, 0), b.src().value(1, 0)),
            ("10".into(), "13".into())
        );
        assert!(!can_undo(&b));
        b.key(redo.unwrap_or(CellKey::Cancel), VP);
        assert_eq!(
            (b.src().value(0, 0), b.src().value(1, 0)),
            ("20".into(), "23".into())
        );
        // 戻すものが無ければ何も起きない。
        b.undo_redo(true, VP);
        assert_eq!(b.src().value(0, 0), "20");
    }

    #[test]
    fn cell_input_bad_formula_keeps_edit_and_shows_notice() {
        let mut b = fixture_book("calc_basic.xlsx");
        let deep = format!("={}1{}", "(".repeat(70), ")".repeat(70));
        b.type_text(None, &deep);
        press(&mut b, "enter", false);
        assert_eq!(b.edit.as_ref().map(|e| e.input.text()), Some(deep.as_str()));
        assert_eq!(b.state.sel, (0, 0));
        assert!(b.notice.as_deref().is_some_and(|n| n.contains("数式")));
        assert!(!can_undo(&b));
        // 確定できないうちは別のセル・シートへ移らない。
        assert!(!b.click_cell((5, 5), 1));
        assert!(!b.switch(0));
        assert!(b.edit.is_some());
    }

    /// 未対応の関数（calc_special の A2 = AGGREGATE）: 開いた時の通知・角の印・数式バーの文言。編集で消える。
    #[test]
    fn unsupported_function_cell_is_noticed_and_marked() {
        let mut b = fixture_book("calc_special.xlsx");
        let n = "1 個のセルの関数はまだ計算できません（保存済みの値を表示中）";
        assert!(
            b.notice.as_deref().is_some_and(|t| t.contains(n)),
            "{:?}",
            b.notice
        );
        assert_eq!(unsupported_notice(0), None);
        let (x, y) = (HDR_W, HDR_H + b.src().row_axis().size(0));
        let mark = Piece {
            x,
            y,
            w: UNSUPPORTED_MARK,
            h: UNSUPPORTED_MARK,
            color: theme::UNSUPPORTED_MARK,
        };
        assert_eq!(b.plan(VP).unsupported, [mark]);
        assert_eq!(b.formula_note(), None, "A1 は普通の値");
        press(&mut b, "down", false);
        assert_eq!(b.formula_note(), Some(UNSUPPORTED_TEXT));
        // IronCalc は知らない関数名を小文字で返す（ppew-sml へ報告済み）。
        assert!(
            b.formula_text().to_uppercase().contains("AGGREGATE"),
            "数式は消さない"
        );
        // 下へスクロールして見えなくなったら描かない。
        let mut far = b.state;
        far.scroll.1 = 1000.0;
        let st = std::mem::replace(&mut b.state, far);
        assert!(b.plan(VP).unsupported.is_empty());
        b.state = st;
        b.begin_edit(Some("1"));
        assert_eq!(b.formula_note(), None, "編集中は出さない");
        press(&mut b, "enter", false);
        b.state.sel = (1, 0);
        assert!(b.plan(VP).unsupported.is_empty(), "打ち直したら印は消える");
        assert_eq!(b.formula_note(), None);
    }

    #[test]
    fn cell_input_circular_reference_is_noticed() {
        let mut b = fixture_book("calc_basic.xlsx");
        b.type_text(None, "=A2");
        press(&mut b, "enter", false);
        assert_eq!(
            b.notice.as_deref(),
            Some("循環参照があります: Sheet1!A1 ほか 7 か所")
        );
        let one = [Warning::Circular {
            sheet: 0,
            row: 3,
            col: 28,
        }];
        assert_eq!(
            warning_text(&one, |_| "S".into()).as_deref(),
            Some("循環参照があります: S!AB3")
        );
        assert_eq!(warning_text(&[], |_| "S".into()), None);
    }

    #[test]
    fn cell_input_mouse_double_click_and_formula_bar() {
        let mut b = fixture_book("calc_basic.xlsx");
        // 1 回目で選び、同じセルの 2 回目で編集。
        assert!(b.click_cell((1, 0), 1));
        b.state.sel = (1, 0);
        assert!(!b.click_cell((1, 0), 2));
        assert_eq!(b.edit.as_ref().map(|e| e.mode), Some(EditMode::InText));
        assert_eq!(b.formula_text(), "=A1+B1");
        // 編集中に同じセルを押しても何もしない、別のセルを押したら確定してから選ぶ。
        b.type_text(None, "+1");
        assert!(!b.click_cell((1, 0), 1));
        assert!(b.click_cell((4, 4), 1));
        assert!(b.edit.is_none());
        assert_eq!(b.src().value(1, 0), "14");
        // ダブルクリックでも、別のセルの 2 回目は選ぶだけ。
        assert!(b.click_cell((6, 6), 2));
        assert!(b.edit.is_none());
        // 数式バーを押すと今の入力で編集、打って始めた編集は文字の中の扱いになる。
        b.click_formula_bar();
        assert_eq!(b.edit.as_ref().map(|e| e.mode), Some(EditMode::InText));
        b.cancel_edit();
        b.type_text(None, "q");
        b.click_formula_bar();
        assert_eq!(
            b.edit.as_ref().map(|e| (e.mode, e.input.text())),
            Some((EditMode::InText, "q"))
        );
    }

    #[test]
    fn cell_input_ime_marks_then_commits() {
        let mut b = fixture_book("calc_basic.xlsx");
        b.mark_text(None, ""); // 空の変換・制御文字は編集を始めない
        b.type_text(None, "");
        b.type_text(None, "\r");
        b.mark_text(None, "\u{8}");
        assert!(b.edit.is_none());
        b.mark_text(None, "とうきょう");
        assert!(b.edit.as_ref().is_some_and(|e| e.input.is_composing()));
        // 変換中の Enter は IME のもの。
        press(&mut b, "enter", false);
        assert!(b.edit.is_some());
        b.type_text(None, "東京");
        press(&mut b, "enter", false);
        assert_eq!(b.src().value(0, 0), "東京");
    }

    #[test]
    fn cell_input_needs_a_workbook() {
        let mut b = two_sheets();
        b.type_text(None, "x");
        b.mark_text(None, "x");
        b.key(CellKey::Edit, VP);
        b.undo_redo(false, VP);
        b.clear_selection();
        assert!(b.edit.is_none());
        assert!(b.commit_edit());
        let l = Layout {
            zoom: 1.0,
            covered: 0.0,
            grid_origin: (0.0, 0.0),
            grid_size: (100.0, 100.0),
        };
        assert_eq!(b.edit_bounds(&l), None);
    }

    #[test]
    fn cell_input_switch_commits_and_rebuilds_stale_sheet() {
        let mut b = fixture_book("print_setup.xlsx");
        let stale = |b: &Book| b.doc.as_ref().map(|d| d.stale.clone());
        b.state.sel = (9, 3);
        b.type_text(None, "7");
        press(&mut b, "enter", false);
        // 再計算は他のシートにも及ぶので、見えていないシートは切り替えたときに作り直す。
        assert_eq!(stale(&b), Some(vec![false, true]));
        assert!(b.switch(1));
        assert_eq!(stale(&b), Some(vec![false, false]));
        // 編集中に切り替えると先に確定する。
        b.type_text(None, "8");
        assert!(b.switch(0));
        assert!(b.edit.is_none());
        assert_eq!(b.src().value(9, 3), "7");
        assert!(b.switch(1));
        assert_eq!(b.src().value(0, 0), "8");
    }

    #[test]
    fn cell_input_edit_bounds_follow_scroll() {
        let mut b = fixture_book("calc_basic.xlsx");
        let l = Layout {
            zoom: 1.0,
            covered: 0.0,
            grid_origin: (10.0, 68.0),
            grid_size: (500.0, 400.0),
        };
        b.state.sel = (2, 1);
        b.state.scroll = (5.0, 7.0);
        b.begin_edit(None);
        assert_eq!(
            b.edit_bounds(&l),
            Some((
                10.0 + HDR_W + 64.0 - 5.0,
                68.0 + HDR_H + 40.0 - 7.0,
                64.0,
                20.0
            ))
        );
    }

    #[test]
    fn cell_input_caret_moves_inserts_and_deletes_in_f2_mode() {
        let mut b = fixture_book("calc_basic.xlsx");
        press(&mut b, "down", false);
        press(&mut b, "f2", false); // =A1+B1、カーソルは末尾
        let caret = |b: &Book| b.formula_caret();
        assert_eq!(caret(&b), Some(6));
        press(&mut b, "left", false);
        press(&mut b, "left", false);
        assert_eq!(caret(&b), Some(4));
        b.type_text(None, "2*");
        assert_eq!(b.formula_text(), "=A1+2*B1");
        // セルの描き方にもカーソルの位置が載る。
        let p = b.plan(VP);
        let c = p.cells.iter().find(|c| c.active).map(|c| c.caret);
        assert_eq!(c, Some(Some(6)));
        press(&mut b, "home", false);
        assert_eq!(caret(&b), Some(0));
        press(&mut b, "right", false);
        press(&mut b, "delete", false); // カーソルの後ろの A を消す
        assert_eq!(b.formula_text(), "=1+2*B1");
        press(&mut b, "backspace", false);
        assert_eq!((b.formula_text().as_str(), caret(&b)), ("1+2*B1", Some(0)));
        press(&mut b, "end", false);
        assert_eq!(caret(&b), Some(6));
        // 選択は動かない。
        assert_eq!(b.state.sel, (1, 0));
        press(&mut b, "enter", false);
        assert_eq!(b.src().value(1, 0), "1+2*B1");
        assert_eq!(b.formula_caret(), None);
    }

    #[test]
    fn cell_input_typed_mode_home_end_delete_stay_in_text() {
        let mut b = fixture_book("calc_basic.xlsx");
        b.type_text(None, "abc");
        press(&mut b, "home", false);
        press(&mut b, "delete", false);
        assert_eq!(b.formula_text(), "bc");
        b.type_text(None, "x");
        assert_eq!(b.formula_text(), "xbc");
        press(&mut b, "end", false);
        b.type_text(None, "!");
        assert_eq!(b.formula_text(), "xbc!");
        assert_eq!(b.state.sel, (0, 0));
        // 矢印は今のまま確定して動く。
        press(&mut b, "right", false);
        assert_eq!(
            (b.state.sel, b.src().value(0, 0).as_str()),
            ((0, 1), "xbc!")
        );
    }

    #[test]
    fn cell_input_select_copy_undo_newline_in_editor() {
        let mut b = fixture_book("calc_basic.xlsx");
        let t = Some(EditMode::InText);
        b.state.sel = (5, 0);
        b.begin_edit(Some(""));
        b.begin_edit(None);
        b.type_text(None, "abc def");
        let key = |b: &mut Book, k: &str, shift: bool, secondary: bool| {
            let k = cell_key(k, shift, secondary, t, false).unwrap_or_else(|| panic!("{k}"));
            b.key(k, VP);
        };
        key(&mut b, "left", true, false);
        key(&mut b, "left", true, false);
        assert_eq!(b.edit_copy(false).as_deref(), Some("ef"));
        assert_eq!(b.edit_copy(true).as_deref(), Some("ef"));
        assert_eq!(b.formula_text(), "abc d");
        key(&mut b, "z", false, true);
        assert_eq!(b.formula_text(), "abc def");
        key(&mut b, "y", false, true);
        assert_eq!(b.formula_text(), "abc d");
        key(&mut b, "a", false, true);
        assert_eq!(b.edit_view().and_then(|v| v.selection), Some(0..5));
        b.edit_press(1, false, 2);
        assert_eq!(b.edit_view().and_then(|v| v.selection), Some(0..3));
        b.edit_press(4, false, 1);
        b.edit_drag(5);
        assert_eq!(b.edit_copy(false).as_deref(), Some("d"));
        assert!(b.edit_newline());
        assert!(b.edit_paste("x\r\ny\r\n"));
        assert_eq!(b.formula_text(), "abc \nx\ny");
    }

    #[test]
    fn cell_input_broken_formula_is_told_and_keeps_editing() {
        let mut b = fixture_book("calc_basic.xlsx");
        b.type_text(None, "=1+");
        assert!(!b.commit_edit());
        assert!(b.edit.is_some() && b.notice.is_some());
        assert_eq!(b.src().input(0, 0), "10");
    }

    #[test]
    fn cell_input_delete_clears_range_in_one_undo_step() {
        let mut b = fixture_book("calc_basic.xlsx");
        // A1=10, B1=3, A2=A1+B1。A1:B1 を選んで Delete。
        b.sel.extend_from((0, 0));
        b.state.sel = (0, 1);
        press(&mut b, "delete", false);
        assert!(b.edit.is_none());
        assert_eq!(
            (b.src().input(0, 0), b.src().input(0, 1)),
            ("".into(), "".into())
        );
        assert_eq!(b.src().value(1, 0), "0");
        // 空文字ではなく空のセルになる。
        let wb = &mut b.doc.as_mut().unwrap_or_else(|| panic!("本")).wb;
        wb.set_input(0, 30, 1, "=COUNTA(A1:B1)")
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(wb.cell_text(0, 30, 1), "0");
        wb.undo().unwrap_or_else(|e| panic!("{e}"));
        // 1 回で全部戻る。選択は先頭のセル、範囲は変わったセル全体。
        b.state.sel = (5, 5);
        b.sel.collapse();
        press_undo(&mut b, false);
        assert_eq!(
            (
                b.src().value(0, 0),
                b.src().value(0, 1),
                b.src().value(1, 0)
            ),
            ("10".into(), "3".into(), "13".into())
        );
        assert_eq!(b.state.sel, (0, 0));
        assert_eq!(
            b.sel.rect(b.state.sel),
            Rect {
                r0: 0,
                c0: 0,
                r1: 0,
                c1: 1
            }
        );
        assert!(!can_undo(&b));
        // やり直しも 1 歩。
        press_undo(&mut b, true);
        assert_eq!(
            (b.src().value(0, 0), b.src().value(0, 1), b.state.sel),
            ("".into(), "".into(), (0, 0))
        );
        assert!(!b.sel.rect(b.state.sel).is_single());
        // 空のセルだけなら何も積まない（戻すと A1:B1 の Delete が戻る）。
        b.state.sel = (20, 5);
        b.sel.collapse();
        press(&mut b, "delete", false);
        b.undo_redo(false, VP);
        assert_eq!(b.src().value(0, 1), "3");
        assert!(!can_undo(&b));
    }

    #[test]
    fn cell_input_delete_over_200_cells_is_one_step() {
        let mut b = fixture_book("calc_basic.xlsx");
        // 15 行 × 15 列 = 225 セルに入力してから、まとめて Delete。
        for r in 0..15 {
            for c in 0..15 {
                b.state.sel = (r + 10, c);
                b.type_text(None, "1");
                press(&mut b, "enter", false);
            }
        }
        b.state.sel = (10, 0);
        b.sel.extend_from((24, 14));
        press(&mut b, "delete", false);
        assert_eq!(b.src().input(24, 14), "");
        press_undo(&mut b, false);
        assert!((10..25).all(|r| (0..15).all(|c| b.src().input(r, c) == "1")));
        assert_eq!(b.state.sel, (10, 0));
        assert_eq!(
            b.sel.rect(b.state.sel),
            Rect {
                r0: 10,
                c0: 0,
                r1: 24,
                c1: 14
            }
        );
        // 次の元に戻すは最後の 1 セルの入力。
        press_undo(&mut b, false);
        assert_eq!((b.src().input(24, 14), b.state.sel), ("".into(), (24, 14)));
        assert!(b.sel.rect(b.state.sel).is_single());
    }

    #[test]
    fn far_corner_only_from_a_corner() {
        let cells = [(1, 2), (3, 1), (2, 4)];
        assert_eq!(far_corner(&cells, (1, 1)), Some((3, 4)));
        assert_eq!(far_corner(&cells, (3, 4)), Some((1, 1)));
        assert_eq!(far_corner(&cells, (1, 4)), Some((3, 1)));
        assert_eq!(far_corner(&cells, (1, 2)), None);
        assert_eq!(far_corner(&[(5, 5)], (5, 5)), None);
        assert_eq!(far_corner(&[], (0, 0)), None);
    }

    #[test]
    fn cell_input_undo_scrolls_and_switches_to_changed_cell() {
        let mut b = fixture_book("print_setup.xlsx");
        b.state.sel = (9, 3);
        b.type_text(None, "7");
        press(&mut b, "enter", false);
        assert!(b.switch(1));
        b.state.sel = (0, 0);
        // 別のシートで戻すと、変わったセルのシートへ切り替えて選ぶ。
        press_undo(&mut b, false);
        assert_eq!((b.active, b.state.sel), (0, (9, 3)));
        // 見えていないセルはスクロールして見せる。
        b.state.sel = (60, 3);
        b.type_text(None, "1");
        press(&mut b, "enter", false);
        b.state.sel = (0, 0);
        b.state.scroll = (0.0, 0.0);
        assert_eq!(b.state.scroll.1, 0.0);
        press_undo(&mut b, false);
        assert_eq!(b.state.sel, (60, 3));
        assert!(b.state.scroll.1 > 0.0);
    }

    #[test]
    fn cell_input_undo_keeps_selection_inside_shrunk_sheet() {
        let mut b = fixture_book("calc_basic.xlsx");
        b.state.sel = (249, 130);
        b.type_text(None, "1");
        press(&mut b, "tab", false);
        assert_eq!((b.src().rows(), b.src().cols()), (350, 157));
        // 戻して使っている所が縮んでも、戻したセルは表の中に残して選ぶ。
        press_undo(&mut b, false);
        assert_eq!(b.state.sel, (249, 130));
        assert!(b.src().rows() > 249 && b.src().cols() > 130);
    }

    #[test]
    fn cell_input_f6_cycles_panes_and_commits_on_leaving() {
        use Pane::*;
        assert_eq!(
            [Grid, Formula, Toolbar, Tabs].map(|p| p.next(false, false, false)),
            [Formula, Toolbar, Tabs, Grid]
        );
        assert_eq!(
            [Grid, Formula, Toolbar, Tabs].map(|p| p.next(true, false, false)),
            [Tabs, Grid, Formula, Toolbar]
        );
        assert_eq!(
            pane_key("f6", false, Grid),
            Some(PaneKey::Cycle { back: false })
        );
        assert_eq!(
            pane_key("f6", true, Tabs),
            Some(PaneKey::Cycle { back: true })
        );
        assert_eq!(
            pane_key("tab", true, Toolbar),
            Some(PaneKey::Within { back: true })
        );
        assert_eq!(
            pane_key("tab", false, Tabs),
            Some(PaneKey::Within { back: false })
        );
        assert_eq!(pane_key("escape", false, Tabs), Some(PaneKey::Leave));
        assert_eq!(pane_key("tab", false, Grid), None);
        assert_eq!(pane_key("escape", false, Formula), None);
        assert_eq!(pane_key("a", false, Toolbar), None);
        let mut b = fixture_book("calc_basic.xlsx");
        b.notice = None; // 読み込みの通知（無いフォント）は閉じておく
        // 数式バーに入ると今の入力で編集を始める。
        assert_eq!(b.pane_step(Grid, false, false), Formula);
        assert_eq!(b.edit.as_ref().map(|e| e.mode), Some(EditMode::InText));
        b.type_text(None, "5");
        // 道具バーへ出るときは確定する。
        assert_eq!(b.pane_step(Formula, false, false), Toolbar);
        assert!(b.edit.is_none());
        assert_eq!(b.src().value(0, 0), "105");
        assert_eq!(b.pane_step(Toolbar, false, false), Tabs);
        assert_eq!(b.pane_step(Tabs, false, false), Grid);
        // 表 → 逆向きでシートタブへ: 打ちかけは確定、通らなければ動かない。
        b.type_text(None, &format!("={}1{}", "(".repeat(70), ")".repeat(70)));
        assert_eq!(b.pane_step(Grid, true, false), Grid);
        assert!(b.edit.is_some());
        // 確定できなかった理由は通知の帯に出る: 帯へは確定せずに回れる（編集は続く）。
        assert!(b.has_bar());
        assert_eq!(b.pane_step(Grid, true, false), Notice);
        assert!(b.edit.is_some());
        assert_eq!(b.pane_step(Notice, true, false), Notice); // シートタブへは確定が要る
        assert_eq!(b.pane_step(Notice, false, false), Grid);
        assert_eq!(pane_key("escape", false, Notice), Some(PaneKey::Leave));
        assert_eq!(
            pane_key("tab", true, Notice),
            Some(PaneKey::Within { back: true })
        );
        assert_eq!(Tabs.next(false, false, true), Notice);
        assert_eq!(Grid.next(true, true, true), Notice);
        b.notice = None;
        assert!(!b.has_bar());
        b.cancel_edit();
        assert_eq!(b.pane_step(Grid, true, false), Tabs);
        // 数式バーから表へ戻るときは編集を続ける。
        b.pane_step(Grid, false, false);
        assert_eq!(b.pane_step(Formula, true, false), Grid);
        assert!(b.edit.is_some());
    }

    #[test]
    fn cell_input_f6_visits_open_right_panel() {
        use Pane::*;
        // 開いているとき: 道具バーの次に右パネル。閉じたままの右パネルからも次へ進める。
        assert_eq!(
            [Grid, Formula, Toolbar, Panel, Tabs].map(|p| p.next(false, true, false)),
            [Formula, Toolbar, Panel, Tabs, Grid]
        );
        assert_eq!(
            [Grid, Formula, Toolbar, Panel, Tabs].map(|p| p.next(true, true, false)),
            [Tabs, Grid, Formula, Toolbar, Panel]
        );
        assert_eq!(Panel.next(false, false, false), Tabs);
        assert_eq!(Panel.next(true, false, false), Toolbar);
        assert_eq!(
            pane_key("tab", false, Panel),
            Some(PaneKey::Within { back: false })
        );
        assert_eq!(
            pane_key("tab", true, Panel),
            Some(PaneKey::Within { back: true })
        );
        assert_eq!(pane_key("escape", false, Panel), Some(PaneKey::Leave));
        assert_eq!(
            pane_key("f6", true, Panel),
            Some(PaneKey::Cycle { back: true })
        );
        // 右パネルへ入るときは打ちかけを確定する。通らなければ動かない。
        let mut b = fixture_book("calc_basic.xlsx");
        assert_eq!(b.pane_step(Grid, false, true), Formula);
        b.type_text(None, "5");
        assert_eq!(b.pane_step(Formula, false, true), Toolbar);
        assert!(b.edit.is_none());
        assert_eq!(b.pane_step(Toolbar, false, true), Panel);
        assert_eq!(b.pane_step(Panel, false, true), Tabs);
        assert_eq!(b.pane_step(Tabs, true, true), Panel);
        b.pane_step(Grid, false, true);
        b.type_text(None, &format!("={}1{}", "(".repeat(70), ")".repeat(70)));
        assert_eq!(b.pane_step(Toolbar, false, true), Toolbar);
        assert!(b.edit.is_some());
        b.cancel_edit();
        assert_eq!(b.pane_step(Toolbar, false, true), Panel);
    }

    fn row_h(b: &Book, r: usize) -> f32 {
        b.src().row_axis().size(r)
    }

    #[test]
    fn render_format_big_font_grows_row_but_not_manual_and_undo_restores() {
        let mut b = fixture_book("style_basic.xlsx");
        // 1 行目は B1 の 14pt で 25px（D1 の折り返しは 1 行に収まる）。2 行目は ht=30 customHeight（40px）。
        let (h0, h1) = (row_h(&b, 0), row_h(&b, 1));
        assert_eq!((h0, h1), (25.0, 40.0));
        b.state.sel = (0, 0);
        assert!(b.run_format(&FormatCmd::FontSize(36))); // 48px → 62.4
        assert_eq!(row_h(&b, 0), 63.0);
        // ppew-sml 側は行の高さを書かない（表示だけで広げる）。
        let wb = &b.doc.as_ref().unwrap_or_else(|| panic!("doc")).wb;
        assert!(wb.row_heights(0).iter().all(|x| x.0 != 0));
        b.state.sel = (1, 0);
        assert!(b.run_format(&FormatCmd::FontSize(36)));
        assert_eq!(row_h(&b, 1), 40.0); // 手で決めた行は変えない
        // 結合したセル（A3:B4）の文字は数えない。
        b.state.sel = (2, 0);
        assert!(b.run_format(&FormatCmd::FontSize(36)));
        assert_eq!(row_h(&b, 2), 20.0);
        b.undo_redo(false, (800.0, 600.0));
        b.undo_redo(false, (800.0, 600.0));
        b.undo_redo(false, (800.0, 600.0));
        assert_eq!((row_h(&b, 0), row_h(&b, 1)), (h0, h1));
        b.undo_redo(true, (800.0, 600.0));
        assert_eq!(row_h(&b, 0), 63.0);
    }

    #[test]
    fn render_format_valign_reaches_the_plan() {
        let mut b = fixture_book("style_basic.xlsx");
        b.state.sel = (1, 0);
        let cell = |b: &Book| {
            let p = b.plan((800.0, 600.0));
            let c = p.cells.iter().find(|c| c.text == "1").cloned();
            c.unwrap_or_else(|| panic!("A2"))
        };
        // A2（行 40px・既定 11pt）。既定は下揃え。
        let lh = 11.0 * 96.0 / 72.0 * 1.3;
        assert_eq!((cell(&b).h, cell(&b).text_top), (40.0, 40.0 - lh));
        for (v, top) in [
            (ppew_sml::VAlign::Top, 0.0),
            (ppew_sml::VAlign::Center, (40.0 - lh) / 2.0),
            (ppew_sml::VAlign::Bottom, 40.0 - lh),
        ] {
            assert!(b.run_format(&FormatCmd::VAlign(v)) || v == ppew_sml::VAlign::Bottom);
            assert_eq!(cell(&b).text_top, top, "{v:?}");
        }
    }

    #[test]
    fn cell_input_formula_pane_returns_to_grid_after_edit() {
        let mut b = fixture_book("calc_basic.xlsx");
        let p = b.pane_step(Pane::Grid, false, false);
        assert_eq!(b.shown_pane(p), Pane::Formula);
        b.type_text(None, "1");
        press(&mut b, "enter", false);
        assert_eq!(b.shown_pane(p), Pane::Grid);
        assert_eq!(b.shown_pane(Pane::Toolbar), Pane::Toolbar);
        // 編集できない本は数式バーのまま（F6 で道具バーへ進める）。
        let mut demo = two_sheets();
        let p = demo.pane_step(Pane::Grid, false, false);
        assert_eq!(demo.shown_pane(p), Pane::Formula);
        assert_eq!(
            demo.pane_step(demo.shown_pane(p), false, false),
            Pane::Toolbar
        );
    }

    fn typed(b: &Book) -> String {
        b.edit
            .as_ref()
            .map(|e| e.input.text().to_string())
            .unwrap_or_default()
    }

    #[test]
    fn formula_input_click_drag_and_replace() {
        let mut b = fixture_book("calc_basic.xlsx");
        b.state.sel = (5, 0);
        assert!(!b.pick_click((0, 0), false)); // 編集していない
        b.type_text(None, "abc");
        assert!(!b.pick_click((0, 0), false)); // 数式でない
        press(&mut b, "escape", false);
        // 広がる式は確定を断るので SUM で包む。
        b.type_text(None, "=SUM(");
        assert!(!b.pick_click((5, 0), false)); // 編集中のセル自身
        assert!(b.pick_click((0, 0), false));
        assert_eq!(typed(&b), "=SUM(A1");
        assert!(b.pick_drag((2, 1)));
        assert!(b.pick_drag((2, 1)));
        assert_eq!(typed(&b), "=SUM(A1:B3");
        b.end_pick_drag();
        assert!(!b.pick_drag((3, 3))); // ボタンを離した後
        assert!(b.pick_click((1, 1), false)); // 続けて押すと置き換える
        assert_eq!(typed(&b), "=SUM(B2");
        assert!(b.pick_click((2, 2), true)); // Shift で広げる
        assert_eq!(typed(&b), "=SUM(B2:C3");
        b.type_text(None, ")+");
        assert!(b.pick_click((0, 1), false));
        assert_eq!(typed(&b), "=SUM(B2:C3)+B1");
        b.type_text(None, "*2");
        assert!(!b.pick_click((0, 2), false)); // 参照を入れてよい位置でない
        assert_eq!(b.state.sel, (5, 0)); // 表の選択は動かない
        press(&mut b, "enter", false);
        assert_eq!(b.src().input(5, 0), "=SUM(B2:C3)+B1*2");
        // 全角の文字の後ろでも置き換えの位置が合う（LineInput の範囲は UTF-16）。
        b.state.sel = (6, 0);
        b.type_text(None, "=\"あ\"&");
        assert!(b.pick_click((0, 0), false));
        assert!(b.pick_click((0, 1), false));
        assert_eq!(typed(&b), "=\"あ\"&B1");
    }

    #[test]
    fn formula_input_arrows_pick_refs_in_typed_mode() {
        let mut b = fixture_book("calc_basic.xlsx");
        b.state.sel = (2, 2);
        b.type_text(None, "=SUM(");
        press(&mut b, "right", false);
        assert_eq!(typed(&b), "=SUM(D3");
        press(&mut b, "right", false);
        press(&mut b, "down", true);
        assert_eq!(typed(&b), "=SUM(E3:E4");
        b.type_text(None, ")+");
        press(&mut b, "up", false); // 新しい参照は編集中のセルから
        assert_eq!(typed(&b), "=SUM(E3:E4)+C2");
        press(&mut b, "left", false);
        press(&mut b, "left", false);
        press(&mut b, "left", false); // 左端で止まる
        assert_eq!(typed(&b), "=SUM(E3:E4)+A2");
        assert_eq!(b.state.sel, (2, 2));
        b.type_text(None, "1"); // 参照を入れてよい位置でない → 矢印は確定して移動
        press(&mut b, "right", false);
        assert!(b.edit.is_none());
        assert_eq!(b.state.sel, (2, 3));
        assert_eq!(b.src().input(2, 2), "=SUM(E3:E4)+A21");
        // F2 の編集では矢印は文字の中。
        b.state.sel = (7, 0);
        b.type_text(None, "=");
        press(&mut b, "f2", false);
        press(&mut b, "right", false);
        press(&mut b, "down", false);
        assert_eq!(typed(&b), "=");
        // 下へ見えない所まで選ぶとスクロールする（選択は動かない）。
        press(&mut b, "escape", false);
        b.state.sel = (0, 0);
        b.type_text(None, "=");
        for _ in 0..40 {
            press(&mut b, "down", false);
        }
        assert_eq!(typed(&b), "=A41");
        assert!(b.state.scroll.1 > 0.0);
        assert_eq!(b.state.sel, (0, 0));
    }

    #[test]
    fn formula_input_other_sheet_gets_prefix_and_returns_home() {
        let mut b = fixture_book("print_setup.xlsx");
        let name = b.sheets[1].0.clone();
        b.state.sel = (9, 3);
        b.type_text(None, "=");
        assert!(b.switch(1)); // 参照を選べる状態なら確定しない
        assert_eq!(b.active, 1);
        assert!(b.edit.is_some());
        assert_eq!(
            b.edit_bounds(&Layout {
                zoom: 1.0,
                covered: 0.0,
                grid_origin: (0.0, 0.0),
                grid_size: VP
            }),
            None
        );
        assert!(b.plan(VP).cells.iter().all(|c| c.caret.is_none()));
        assert_eq!(b.popup_at(), (HDR_W, HDR_H));
        assert!(b.pick_click((0, 0), false));
        let want = format!("={}A1", crate::formula_input::sheet_prefix(&name));
        assert_eq!(typed(&b), want);
        assert_eq!(b.plan(VP).ref_boxes.len(), 1); // 選んでいるシートに枠
        press(&mut b, "enter", false);
        assert_eq!(b.active, 0);
        assert_eq!(b.state.sel, (10, 3));
        assert_eq!(b.src().input(9, 3), want);
        // Esc でも元のシートの元のセルに戻る。
        b.type_text(None, "=");
        assert!(b.switch(1));
        assert!(b.switch(0)); // 戻っても続けられる
        assert!(b.switch(1));
        press(&mut b, "escape", false);
        assert_eq!((b.active, b.state.sel), (0, (10, 3)));
        // 参照を選べない状態で切り替えると確定する。
        b.type_text(None, "=1");
        assert!(b.switch(1));
        assert!(b.edit.is_none());
        // 別のシートで選んだ後に打って確定できない位置で押したら、確定して元のシートへ（押したセルは選ばない）。
        assert!(b.switch(0));
        b.state.sel = (11, 3);
        b.type_text(None, "=");
        assert!(b.switch(1));
        assert!(b.pick_click((1, 1), false));
        b.type_text(None, "*3");
        assert!(!b.pick_click((2, 2), false));
        assert!(!b.click_cell((2, 2), 1));
        assert_eq!((b.active, b.state.sel), (0, (11, 3)));
    }

    #[test]
    fn formula_input_popup_goes_above_on_the_bottom_row() {
        let mut b = fixture_book("calc_basic.xlsx");
        let h = b.src().row_axis().size(0);
        // 上の行は下へ、一番下に見えている行は上へ。
        b.state.sel = (0, 0);
        b.type_text(None, "=su");
        let p = b.popup().unwrap_or_else(|| panic!("候補が出るはず"));
        let (_, y, above) = b
            .popup_place(&p, VP, 1.0)
            .unwrap_or_else(|| panic!("置けるはず"));
        assert_eq!((y, above), (HDR_H + h, false));
        b.cancel_edit();
        let last = 18;
        b.state.sel = (last, 0);
        b.type_text(None, "=su");
        let (_, y, above) = b
            .popup_place(&p, VP, 1.0)
            .unwrap_or_else(|| panic!("置けるはず"));
        assert!(above, "{y}");
        assert_eq!(y, HDR_H + b.src().row_axis().start(last));
    }

    #[test]
    fn restore_view_selects_and_scrolls_to_the_saved_place() {
        let mut b = fixture_book("calc_basic.xlsx");
        b.restore_view(ppew_sml::OpeningView {
            sheet: 0,
            cell: (499, 2),
            top_left: (479, 0),
        });
        assert_eq!(b.state.sel, (499, 2));
        assert_eq!(b.state.scroll, (0.0, b.src().row_axis().start(479)));
        assert!(b.src().rows() >= 500);
    }

    #[test]
    fn formula_input_f4_toggles_picked_ref() {
        let mut b = fixture_book("calc_basic.xlsx");
        b.state.sel = (5, 0);
        b.type_text(None, "=");
        assert!(b.pick_click((0, 0), false));
        press(&mut b, "f4", false);
        assert_eq!(typed(&b), "=$A$1");
        assert!(b.pick_click((1, 1), false)); // F4 の後も続けて選べる
        assert_eq!(typed(&b), "=B2");
        press(&mut b, "f4", false);
        press(&mut b, "f4", false);
        assert_eq!(typed(&b), "=B$2");
        b.type_text(None, "+1");
        press(&mut b, "f4", false); // 参照の上でない
        assert_eq!(typed(&b), "=B$2+1");
        // 参照の中にカーソルがあっても切り替わる（範囲は両端）。
        b.type_text(None, "+C1:D2");
        press(&mut b, "f2", false);
        press(&mut b, "left", false);
        press(&mut b, "left", false);
        press(&mut b, "f4", false);
        assert_eq!(typed(&b), "=B$2+1+$C$1:$D$2");
        assert_eq!(b.edit.as_ref().map(|e| e.input.cursor()), Some(16));
    }

    #[test]
    fn formula_input_suggest_tab_and_hint() {
        let mut b = fixture_book("calc_basic.xlsx");
        b.state.sel = (5, 0);
        assert_eq!(b.popup(), None);
        b.type_text(None, "=sum");
        let sums = vec![
            "SUM",
            "SUMIF",
            "SUMIFS",
            "SUMPRODUCT",
            "SUMSQ",
            "SUMX2MY2",
            "SUMX2PY2",
            "SUMXMY2",
        ];
        assert_eq!(b.popup(), Some(Popup::Suggest(sums.clone(), 0)));
        for _ in 0..9 {
            press(&mut b, "down", false); // 最後で止まる
        }
        assert_eq!(b.popup(), Some(Popup::Suggest(sums.clone(), 7)));
        for _ in 0..6 {
            press(&mut b, "up", false);
        }
        assert_eq!(b.popup(), Some(Popup::Suggest(sums, 1)));
        press(&mut b, "tab", false);
        assert_eq!(typed(&b), "=SUMIF(");
        assert!(b.edit.is_some());
        let bold = |b: &Book| match b.popup() {
            Some(Popup::Hint(p)) => p
                .into_iter()
                .filter(|x| x.1)
                .map(|x| x.0)
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        assert_eq!(bold(&b), ["範囲"]);
        b.type_text(None, "A1:A3,");
        assert_eq!(bold(&b), ["検索条件"]);
        // 打ち直すと候補は先頭から。Esc は候補だけ閉じ、もう一度で取り消す。
        b.type_text(None, "co");
        assert!(matches!(b.popup(), Some(Popup::Suggest(_, 0))));
        press(&mut b, "escape", false);
        assert!(matches!(b.popup(), Some(Popup::Hint(_))));
        assert!(b.edit.is_some());
        press(&mut b, "tab", false); // 候補が無ければ Tab は確定して右へ
        assert!(b.edit.is_none());
        // 候補が多いときは選んでいる所を含む MENU_ROWS 個だけ出す。
        b.state.sel = (7, 0);
        b.type_text(None, "=s");
        let Some(Popup::Suggest(first, 0)) = b.popup() else {
            panic!("候補が出ない");
        };
        assert_eq!((first.len(), first[0]), (MENU_ROWS, "SCAN"));
        for _ in 0..MENU_ROWS {
            press(&mut b, "down", false);
        }
        let Some(Popup::Suggest(win, sel)) = b.popup() else {
            panic!("候補が出ない");
        };
        assert_eq!(
            (win.len(), sel, win[0]),
            (MENU_ROWS, MENU_ROWS - 1, first[1])
        );
        press(&mut b, "escape", false);
        press(&mut b, "escape", false);
        // 変換中は候補を出さない。
        b.state.sel = (6, 0);
        b.type_text(None, "=");
        b.mark_text(None, "s");
        assert_eq!(b.popup(), None);
    }

    #[test]
    fn formula_input_ref_boxes_and_colored_runs() {
        let mut b = fixture_book("calc_basic.xlsx");
        b.state.sel = (5, 0);
        b.type_text(None, "=A1:B2+C3+a1:b2");
        let p = b.plan(VP);
        let c = crate::formula_input::REF_COLORS;
        let boxes: Vec<_> = p
            .ref_boxes
            .iter()
            .map(|x| (x.x, x.y, x.w, x.h, x.color))
            .collect();
        let (cw, rh) = (crate::grid::COL_W, crate::grid::ROW_H);
        assert_eq!(
            boxes,
            [
                (HDR_W, HDR_H, 2.0 * cw, 2.0 * rh, c[0]),
                (HDR_W + 2.0 * cw, HDR_H + 2.0 * rh, cw, rh, c[1]),
                (HDR_W, HDR_H, 2.0 * cw, 2.0 * rh, c[0]),
            ]
        );
        let v = b.edit_view().unwrap_or_else(|| panic!("編集中"));
        assert_eq!(v.marks[0], (1..6, c[0]));
        assert_eq!(v.caret, v.text.len());
        // 表の外・見えない参照は描かない。
        b.cancel_edit();
        b.type_text(None, "=Z999+A1");
        assert_eq!(b.plan(VP).ref_boxes.len(), 1);
        assert_eq!(b.edit_view().map(|v| v.marks.len()), Some(2));
        b.cancel_edit();
        assert_eq!(b.edit_view(), None);
        assert!(b.plan(VP).ref_boxes.is_empty());
    }

    #[test]
    fn large_tables_can_be_walked_with_the_keyboard() {
        let mut b = new_book().unwrap_or_else(|| panic!("作れるはず"));
        for r in [0, 1, 2, 6] {
            b.state.sel = (r, 0);
            b.type_text(None, "1");
            assert!(b.commit_edit());
        }
        let vp = (800.0, 600.0);
        b.state.sel = (0, 0);
        let mut press = |key: &str, shift, secondary| {
            let k = cell_key(key, shift, secondary, None, false).unwrap_or_else(|| panic!("{key}"));
            b.key(k, vp);
            (b.state.sel, b.sel.rect(b.state.sel).r0)
        };
        assert_eq!(press("down", false, true).0, (2, 0));
        assert_eq!(press("down", false, true).0, (6, 0));
        // Shift で広げても有効セルは動かない（範囲の端だけが 3 行目へ）。
        assert_eq!(press("up", true, true), ((6, 0), 2));
        assert_eq!(press("end", false, true).0, (6, 0));
        assert_eq!(press("home", false, true).0, (0, 0));
        assert!(press("pagedown", false, false).0.0 > 10);
    }
}

//! 編集の操作と元に戻す・やり直す（PLAN sheets M3-T01、AC-028）。
//!
//! IronCalc の `UserModel` の履歴は使わない: 履歴が `pub(crate)` の上限なしの Vec で 200 回に
//! 切れない、入力で行の高さを自動で変える（保存が追わない構造の変更）、PPEW の `frozen`・`dirty`
//! を載せられない。代わりに IronCalc 自身の元に戻す（undo_redo.rs の SetCellValue）と同じく、
//! 変える前のセルの中身（`Cell`）をそのまま控えて書き戻す。
//!
//! 保存へ伝える変更箇所（`Workbook::dirty`）は、Slides の D-015 に倣い「開いた時のセル」と比べて
//! 決める。元に戻して開いた時と同じになったセルは変更なしとして元の XML のまま残る。

use crate::format::{Edges, FormatChange};
use crate::pivot::{AxisField, DataField, PageField, PivotTable};
use crate::{
    CalcPanicked, FrozenKind, Value, Warning, Workbook, check_formula, guard::SmlLimits, in_grid,
};
use ironcalc::base::Model;
use ironcalc::base::cf_types::ConditionalFormatting;
use ironcalc::base::expressions::parser::Node;
use ironcalc::base::expressions::parser::stringify::{
    DisplaceData, to_english_string, to_string_displaced,
};
use ironcalc::base::expressions::parser::{Parser, new_parser_english};
use ironcalc::base::expressions::token;
use ironcalc::base::expressions::types::Area;
use ironcalc::base::expressions::types::CellReferenceRC;
use ironcalc::base::formatter::dates;
use ironcalc::base::language::{Language, get_language};
use ironcalc::base::locale::{Locale, get_locale};
use ironcalc::base::types::{ArrayKind, Cell, Col, FormulaValue, Link, MergedCell, Row, Style};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};

mod autofill;
mod chart;
mod clipboard;
mod cond;
mod duplicate;
mod find;
mod merge;
mod pivot;
mod print;
mod rules;
mod sort_filter;
mod validation;
mod wide;
pub(crate) use autofill::{serial_to_ymd, ymd_to_serial};
pub use chart::{CHART_EMU_MAX, CHART_MAX_SERIES, CHART_TITLE_MAX_CHARS};
pub use clipboard::{PASTE_MAX_CELLS, PasteKind, parse_tsv};
pub(crate) use cond::parse_sqref;
pub use cond::{CF_RANK_MAX, CfOp, CfRuleInfo, CfRuleSpec, CfStyle};
pub use find::{FIND_MAX_CELLS, FIND_MAX_CHARS, FindAll, FindOptions, LookIn};
pub use pivot::PIVOT_MAX_CELLS;
pub use sort_filter::{AutoFilter, FilterCond, NumberFilter, SORT_MAX_KEYS, SortKey, TextFilter};
pub(crate) use sort_filter::{map_span, parse as parse_auto_filter};
pub use validation::{
    ErrorStyle, Invalid, LIST_MAX_CHARS, LIST_NAME_DEPTH, Validation, ValidationKind, ValidationOp,
};
pub(crate) use validation::{formula_of, parse as parse_validations};

/// IronCalc が入力・計算の途中で落ちたとき（入力は取り消して前の状態に戻した）。
const CALC_FAILED: &str = "この入力は計算できないため、取り消しました";
/// 戻した後の計算も落ちたとき。以後の編集も保存も受け付けない（画面の計算のスレッドが落ちたときも
/// この文言を使う）。
pub const BROKEN: &str =
    "計算で問題が起きたため、この表はこれ以上編集できません。保存せずに開き直してください";

/// 元に戻せる回数（AC-028）。超えたら一番古いものを捨てる。
pub const UNDO_LIMIT: usize = 200;

const LAST_ROW: i32 = 1_048_576;
const LAST_COL: i32 = 16_384;
/// 結合できるセルの数の上限（列全体1本・行全体1本はちょうど収まる）。
pub const MERGE_MAX_CELLS: i64 = LAST_ROW as i64;

/// 範囲 `(上の行, 左の列, 下の行, 右の列)`。1 始まり、両端を含む。
pub type CellRange = (i32, i32, i32, i32);

/// 作るピボットテーブルの置き場所。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PivotDest {
    /// `at` 番目（`AddSheet` と同じ）に新しいシートを足し、A3 に置く（Excel と同じ。フィルターが
    /// 2つ以上ならその分下げる）。
    NewSheet { at: u32, name: Option<String> },
    /// 既存のシートの `row`・`col`（1 始まり）を表の左上にする（フィルターはその上）。
    Cell { sheet: u32, row: i32, col: i32 },
}

/// 編集の操作。
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    /// セルに入力する（`=` 始まりは数式）。
    SetInput {
        sheet: u32,
        row: i32,
        col: i32,
        text: String,
    },
    /// 精度の設定を変える（`Workbook::set_precision`）。
    SetPrecision { precision: crate::Precision },
    /// データの掃除（`Workbook::apply_clean`）: セルに入力してから行を削除する。1歩で元に戻す。
    /// `delete_rows` は削除する行（入力する前の番号）。
    Clean {
        sheet: u32,
        cells: Vec<(i32, i32, String)>,
        delete_rows: Vec<i32>,
    },
    /// 同じシートの複数のセルに入力する（1歩で元に戻す。Delete の範囲・貼り付けなど）。
    /// 1つでも弾かれたら何も変えない。空文字は空のセル。
    SetInputs {
        sheet: u32,
        /// (行, 列, 入力)。同じセルが2回あれば後の入力が残る。
        cells: Vec<(i32, i32, String)>,
    },
    /// 複数のシートのセルに入力する（1歩で元に戻す。ブック全体のすべて置換）。決まりは `SetInputs` と同じ。
    SetInputsInBook {
        /// (シート, 行, 列, 入力)。
        cells: Vec<(u32, i32, i32, String)>,
    },
    /// 枠の固定: シートの上の `rows` 行と左の `cols` 列を固定する（0 なら固定しない。両方 0 で解除）。
    /// `rows` は 0〜1,048,575、`cols` は 0〜16,383（IronCalc の `set_frozen_rows`・`_columns` と同じ）。
    SetFreeze { sheet: u32, rows: i32, cols: i32 },
    /// シートの印刷設定（用紙・向き・拡大縮小・印刷範囲）を `setup` にする。
    SetPrint {
        sheet: u32,
        setup: crate::PrintSetupInfo,
    },
    /// 範囲の書式を変える（`Some` の項目だけ）。列全体（1〜1,048,576 行）・行全体（1〜16,384 列）は
    /// 列・行の書式として持ち、セルを1つずつ作らない。それ以外でも広い範囲（65,536 セル以上）は、
    /// セルの無い所を範囲の書式（長方形）で持ち、セルを作らない（edit/wide.rs）。
    SetFormat {
        sheet: u32,
        range: CellRange,
        change: FormatChange,
    },
    /// 範囲を結合する（IronCalc の `merge_cells`: 中身のあるセルが2つ以上なら断る。
    /// 中身は左上へ移る）。セル数の上限は `MERGE_MAX_CELLS`。
    Merge { sheet: u32, range: CellRange },
    /// 範囲に重なる結合を解除する。
    Unmerge { sheet: u32, range: CellRange },
    /// 行 `at` の上に `count` 行を挿入する（`at` 以降が下へずれる）。数式の参照・結合・書式・
    /// 高さ・条件付き書式・リンクは IronCalc が追従させる。最後の行に中身があってはみ出すなら断る。
    InsertRows { sheet: u32, at: i32, count: i32 },
    /// 行 `at`〜`at + count - 1` を削除する。消えたセルを指す参照は `#REF!` になる。
    DeleteRows { sheet: u32, at: i32, count: i32 },
    /// 列 `at` の左に `count` 列を挿入する。
    InsertColumns { sheet: u32, at: i32, count: i32 },
    /// 列 `at`〜`at + count - 1` を削除する。
    DeleteColumns { sheet: u32, at: i32, count: i32 },
    /// 列 `first`〜`last` の幅を `width` にする。単位は Excel の画面の「列の幅」と同じ文字数
    /// （px は `width * 7 + 5`）。モデルとファイルには余白込みの値（8.43 字 → 9.140625）で持つ。0 より大きく `COL_WIDTH_MAX` まで。
    SetColumnWidth {
        sheet: u32,
        first: i32,
        last: i32,
        width: f64,
    },
    /// 行 `first`〜`last` の高さを `height`（ポイント。px は `height * 96 / 72`）にする。
    /// 0 より大きく `ROW_HEIGHT_MAX` まで。手で決めた高さになる（`fixed_rows` に入る）。
    SetRowHeight {
        sheet: u32,
        first: i32,
        last: i32,
        height: f64,
    },
    /// 列 `first`〜`last` を非表示にする（`hidden: false` で再表示）。
    HideColumns {
        sheet: u32,
        first: i32,
        last: i32,
        hidden: bool,
    },
    /// 行 `first`〜`last` を非表示にする（`hidden: false` で再表示）。
    HideRows {
        sheet: u32,
        first: i32,
        last: i32,
        hidden: bool,
    },
    /// `at` 番目（0 始まり。シートの数と同じなら末尾）に空のシートを足す。`name` が `None` なら
    /// Excel と同じく「Sheet」＋空いている一番小さい番号。
    AddSheet { at: u32, name: Option<String> },
    /// シートを削除する。最後の1枚は断る。他のシートからこのシートへの参照は `#REF!` になる。
    DeleteSheet { sheet: u32 },
    /// シートの名前を変える。他のシートの数式・名前の定義の参照も追従する。名前の決まりは Excel と
    /// 同じ（`SHEET_NAME_MAX_CHARS` 文字まで、`: \ / ? * [ ]` 不可、先頭末尾の `'` 不可、大文字小文字を
    /// 区別せず重複不可、`History` 不可）。
    RenameSheet { sheet: u32, name: String },
    /// シートを複製して右隣に置く。名前は「元の名前 (2)」から順に空いているもの。写すのは値・数式・
    /// 書式・列幅・行高・非表示・結合・枠の固定。ほか（`Workbook::duplicate_losses`）は写さない。
    /// 外部参照・Web 関数・配列数式・そのシートだけの名前の定義があれば断る。
    DuplicateSheet { sheet: u32 },
    /// シートを `to` 番目（0 始まり）へ動かす。
    MoveSheet { sheet: u32, to: u32 },
    /// シート `from_sheet` の範囲 `from` を、シート `sheet` の `to` へ貼り付ける（Excel と同じ）。
    /// `to` は1セル（そこを左上に）か `from` と同じ大きさ。コピーなら `from` の倍数の大きさで
    /// 繰り返して埋める。数式の相対参照はずれ（`$` 付きは固定）、シートの外へ出る参照は `#REF!`。
    /// `cut` は切り取り（移動。`kind` は `All` だけ）: 元は空になり、動かしたセルを指していた数式は
    /// 新しい位置を指す。結合したセルの一部に掛かるときは断る。元の範囲はこの操作を当てる時に読む。
    Paste {
        from_sheet: u32,
        from: CellRange,
        sheet: u32,
        to: CellRange,
        kind: PasteKind,
        cut: bool,
    },
    /// オートフィル（フィルハンドルのドラッグ）。`from` を `to`（埋めた後の全体）まで広げる。
    /// `to` は `from` を上下左右のどれか1方向へ伸ばした範囲か、左上をそのままに縮めた範囲。
    /// 行（左右なら列）ごとに Excel と同じ連続データにし（数値・日付の連続、曜日・月の名前、
    /// 文字の中の数字の連番）、それ以外は繰り返して写す。数式は相対参照がずれ、書式も写る。
    /// 縮めたときは外れたセルの中身を消す（書式は残る）。結合したセルに掛かるときは断る。
    /// 埋める（消す）範囲の大きさの上限は `PASTE_MAX_CELLS`。
    AutoFill {
        sheet: u32,
        from: CellRange,
        to: CellRange,
    },
    /// 範囲の行を並べ替える（Excel と同じ順: 昇順で 数値 < 文字（大文字小文字を区別しない）<
    /// 真偽値 < エラー、空は昇順でも降順でも最後。同じ値は元の順）。`keys` は先のものほど優先
    /// （1〜`SORT_MAX_KEYS` 個、範囲の中の列）。`header` なら1行目は見出しとして動かさない。
    /// 範囲の列のセルが行ごと動き（書式も）、数式の相対参照は行の移動量だけずれる。隠れた行は
    /// 動かさない。結合・配列数式を含む範囲は断る。最後の行は使用範囲で切る。
    Sort {
        sheet: u32,
        range: CellRange,
        keys: Vec<SortKey>,
        header: bool,
    },
    /// オートフィルターを `range`（1行目が見出し）に設定する。シートに1つで、前のフィルターは
    /// 条件ごと置き換える（前のフィルターで隠した行は表示に戻る）。
    SetAutoFilter { sheet: u32, range: CellRange },
    /// オートフィルターを解除する（フィルターで隠した行は表示に戻り、手で隠した行は残る）。
    ClearAutoFilter { sheet: u32 },
    /// フィルターの列 `col`（絶対の列番号）の条件を変え（`None` で外す）、全部の列の条件で隠す行を
    /// 決め直す。手で隠した行はそのまま。
    SetFilterColumn {
        sheet: u32,
        col: i32,
        cond: Option<FilterCond>,
    },
    /// 条件付き書式を足す（Excel と同じく優先順位は一番先）。`ranges` は1つ以上。
    AddCondFormat {
        sheet: u32,
        ranges: Vec<CellRange>,
        rule: CfRuleSpec,
    },
    /// `cond_formats` の `index` の規則の範囲と中身を変える（優先順位は変えない）。
    UpdateCondFormat {
        sheet: u32,
        index: usize,
        ranges: Vec<CellRange>,
        rule: CfRuleSpec,
    },
    /// `index` の規則を消す。
    DeleteCondFormat { sheet: u32, index: usize },
    /// `index` の規則の優先順位を1つ上げる（`up`）・下げる。端なら何もしない（履歴に積まない）。
    MoveCondFormat { sheet: u32, index: usize, up: bool },
    /// 入力規則を足す（`validations` の後ろ）。ほかの規則と重なる範囲は断る。
    AddValidation { sheet: u32, rule: Validation },
    /// `validations` の `index` の規則を置き換える。
    UpdateValidation {
        sheet: u32,
        index: usize,
        rule: Validation,
    },
    /// `index` の規則を消す。
    DeleteValidation { sheet: u32, index: usize },
    /// ピボットテーブル（シート `sheet` の `index` 番目）を元の範囲から読み直して集計し直す
    /// （Excel の「更新」）。同じキャッシュを使う表はすべて集計し直す。
    RefreshPivot { sheet: u32, index: usize },
    /// ピボットテーブルの行・列・フィルター・値を差し替えて集計し直す（キャッシュは読み直さない）。
    /// 値が2つ以上で「Σ 値」をどこにも置かなければ列の最後に置く。値が1つ以下なら「Σ 値」は外す。
    SetPivotFields {
        sheet: u32,
        index: usize,
        rows: Vec<AxisField>,
        cols: Vec<AxisField>,
        pages: Vec<PageField>,
        data: Vec<DataField>,
    },
    /// ピボットの総計の行と列（`rowGrandTotals`・`colGrandTotals`）をまとめて出す・消す。
    SetPivotGrandTotals {
        sheet: u32,
        index: usize,
        show: bool,
    },
    /// シート `source_sheet` の範囲 `source`（1行目が見出し）からピボットテーブルを新しく作り、
    /// `dest` に置く。行・列・フィルター・値の決まりは `SetPivotFields` と同じ。新しいシートに置くときは
    /// シートの追加も同じ1歩（元に戻すで両方戻る）。作った表は `pivots` に出て、`SetPivotFields`・
    /// `RefreshPivot` がそのまま効く。作った表は保存で部品を足す（pivot/write.rs、SH-M5-1f2）。
    AddPivot {
        source_sheet: u32,
        source: CellRange,
        dest: PivotDest,
        rows: Vec<AxisField>,
        cols: Vec<AxisField>,
        pages: Vec<PageField>,
        data: Vec<DataField>,
    },
    /// グラフを足す（シートのグラフの最後）。`spec.data` が要る。置き場所の上限は `CHART_EMU_MAX`。
    AddChart {
        sheet: u32,
        anchor: crate::ChartAnchor,
        spec: crate::ChartSpec,
    },
    /// 写真を足す（グラフと同じ並びの最後。移動・大きさは `MoveChart`、削除は `DeleteChart`）。
    /// `data` は PNG・JPEG・GIF（`ppew_core::image::check_image` で確かめ、断るときは何も変えない）。
    /// 画面は伸び縮みしない `ChartAnchor::OneCell` で渡す。
    AddPicture {
        sheet: u32,
        anchor: crate::ChartAnchor,
        data: std::sync::Arc<[u8]>,
    },
    /// `charts` の `index` のグラフの種類・見た目・データ範囲を `spec` にする（`chart_spec` で読んだものを
    /// 変えて渡す）。描けないグラフ（未対応の種類・壊れたもの）は断る。
    SetChart {
        sheet: u32,
        index: usize,
        spec: crate::ChartSpec,
    },
    /// グラフを動かす・大きさを変える。置き場所の形（2セル・1セル・絶対）は今と同じものだけ。
    MoveChart {
        sheet: u32,
        index: usize,
        anchor: crate::ChartAnchor,
    },
    /// グラフを消す。
    DeleteChart { sheet: u32, index: usize },
}

impl Edit {
    /// 下へコピー（⌘D）: 範囲の先頭の行を残りの行へ写す（連続データにしない）。範囲が1行なら
    /// Excel と同じく1つ上の行を写す（1行目なら何もしない）。
    pub fn fill_down(sheet: u32, (r0, c0, r1, c1): CellRange) -> Edit {
        let (from, to) = if r1 > r0 {
            ((r0, c0, r0, c1), (r0 + 1, c0, r1, c1))
        } else {
            ((r0 - 1, c0, r0 - 1, c1), (r0, c0, r1, c1))
        };
        Edit::fill_copy(sheet, from, to)
    }

    /// 右へコピー（⌘R）: 範囲の先頭の列を残りの列へ写す。範囲が1列なら1つ左の列を写す。
    pub fn fill_right(sheet: u32, (r0, c0, r1, c1): CellRange) -> Edit {
        let (from, to) = if c1 > c0 {
            ((r0, c0, r1, c0), (r0, c0 + 1, r1, c1))
        } else {
            ((r0, c0 - 1, r1, c0 - 1), (r0, c0, r1, c1))
        };
        Edit::fill_copy(sheet, from, to)
    }

    fn fill_copy(sheet: u32, from: CellRange, to: CellRange) -> Edit {
        if !in_grid(from.0, from.1) {
            return Edit::SetInputs {
                sheet,
                cells: Vec::new(),
            };
        }
        Edit::Paste {
            from_sheet: sheet,
            from,
            sheet,
            to,
            kind: PasteKind::All,
            cut: false,
        }
    }
}

/// 列の幅の上限（文字数。Excel と同じ）。
pub const COL_WIDTH_MAX: f64 = 255.0;
/// 行の高さの上限（ポイント。Excel と同じ）。
pub const ROW_HEIGHT_MAX: f64 = 409.0;
/// シート名の長さの上限（文字数。Excel と同じ）。
pub const SHEET_NAME_MAX_CHARS: usize = 31;
/// 行を新しく持つときの既定の高さ（ポイント。`DEFAULT_ROW_PX` の 20px）。
const DEFAULT_ROW_PT: f64 = 15.0;

/// 行・列の挿入削除の中身（シート, 列か, 挿入か, 位置, 数）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Structure {
    pub(crate) sheet: u32,
    pub(crate) cols: bool,
    pub(crate) insert: bool,
    pub(crate) at: i32,
    pub(crate) count: i32,
}

impl Edit {
    fn structure(&self) -> Option<Structure> {
        let (sheet, cols, insert, at, count) = match *self {
            Edit::InsertRows { sheet, at, count } => (sheet, false, true, at, count),
            Edit::DeleteRows { sheet, at, count } => (sheet, false, false, at, count),
            Edit::InsertColumns { sheet, at, count } => (sheet, true, true, at, count),
            Edit::DeleteColumns { sheet, at, count } => (sheet, true, false, at, count),
            _ => return None,
        };
        Some(Structure {
            sheet,
            cols,
            insert,
            at,
            count,
        })
    }
}

impl Edit {
    /// シートの数・並び・名前を変える操作か。
    fn sheet_op(&self) -> bool {
        matches!(
            self,
            Edit::AddSheet { .. }
                | Edit::DeleteSheet { .. }
                | Edit::RenameSheet { .. }
                | Edit::MoveSheet { .. }
                | Edit::DuplicateSheet { .. }
        )
    }

    /// 新しいシートに置くピボットの作成なら、そのシートを足す位置。
    fn pivot_sheet(&self) -> Option<u32> {
        match self {
            Edit::AddPivot {
                dest: PivotDest::NewSheet { at, .. },
                ..
            } => Some(*at),
            _ => None,
        }
    }
}

impl Structure {
    /// 行（列の操作なら列）の番号の行き先。削除で消えるなら `None`。
    pub(crate) fn map(&self, x: i32) -> Option<i32> {
        if x < self.at {
            Some(x)
        } else if self.insert {
            Some(x + self.count)
        } else if x < self.at + self.count {
            None
        } else {
            Some(x - self.count)
        }
    }

    /// `map` の、最後の行・列を越えたら `None` にするもの（挿入で押し出された行・列は消える）。
    pub(crate) fn map_in_grid(&self, x: i32) -> Option<i32> {
        let last = if self.cols { LAST_COL } else { LAST_ROW };
        self.map(x).filter(|n| *n <= last)
    }

    pub(crate) fn map_pos(&self, (sheet, row, col): Pos) -> Option<Pos> {
        if sheet != self.sheet {
            Some((sheet, row, col))
        } else if self.cols {
            self.map(col).map(|c| (sheet, row, c))
        } else {
            self.map(row).map(|r| (sheet, r, col))
        }
    }
}

/// `apply`・`undo`・`redo` の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    /// 変わったセル（シート, 行, 列。1 始まり）。操作の順、重なりなし。
    /// 書式の操作では、列・行の書式・範囲の書式だけで見た目が変わるセル（セルを持たないところ）は含まない
    /// （画面は書式の操作・その元に戻す・やり直すのたびに、表示中の範囲を全部描き直す）。
    /// 行・列の挿入削除（とその元に戻す・やり直す）では空（`structure` を見る）。
    pub cells: Vec<(u32, i32, i32)>,
    /// 行・列の挿入削除で行・列がずれたシート。`Some` なら位置が全部ずれ、別のシートの数式の値も
    /// 変わりうるので、画面は全シートを描き直し、選択・スクロールの位置を必要なら付け直す。
    /// シートの操作（`sheets` が true）では、操作の後に表示するとよいシート。
    pub structure: Option<u32>,
    /// シートの追加・削除・名前変更・並べ替え（とその元に戻す・やり直す）。画面はシートタブと
    /// シートごとの表示の控えを作り直す（表示中の番号がシートの数を超えることがある）。
    pub sheets: bool,
    /// 再計算後の警告（循環参照のセル）。
    pub warnings: Vec<Warning>,
}

type Pos = (u32, i32, i32);

/// 控えたセルの位置を、重なりを除いて順に返す。
fn positions(before: &[(Pos, Slot)]) -> Vec<Pos> {
    let mut seen: HashSet<Pos> = HashSet::with_capacity(before.len());
    before
        .iter()
        .map(|(p, _)| *p)
        .filter(|p| seen.insert(*p))
        .collect()
}

/// 1セルの、IronCalc の中身と PPEW の固定値。
#[derive(Debug, Clone)]
struct Slot {
    cell: Option<Cell>,
    frozen: Option<(Value, FrozenKind)>,
}

/// シートの、列・行の書式と結合（書式の操作の元に戻す用）。
#[derive(Debug, Clone)]
struct SheetSnap {
    cols: Vec<Col>,
    rows: Vec<Row>,
    merged: Merges,
    /// リンク・条件付き書式・入力規則は、触らない書式の操作では控えない（`None` は戻すときもそのまま。
    /// 200 歩の控えで丸ごと写さない。SH-M5-5s26 M-2）。
    links: Option<HashMap<(i32, i32), Link>>,
    filter: Option<AutoFilter>,
    /// 枠の固定（行, 列）。
    panes: (i32, i32),
    /// 条件付き書式。
    cf: Option<Vec<ConditionalFormatting>>,
    /// 入力規則。
    dv: Option<Vec<Validation>>,
    /// ピボットの操作のときだけ、ブック全体のピボット（表は複数のシートにまたがる）。
    pivots: Option<Vec<Vec<PivotTable>>>,
    /// グラフの操作のときだけ、ブック全体のグラフ。
    charts: Option<Vec<Vec<crate::chart::StoredChart>>>,
    /// 印刷設定の操作のときだけ、そのシートの設定。
    print: Option<crate::print::PrintSetupInfo>,
    /// 精度の設定の操作のときだけ、前に選んでいた値。
    precision: Option<Option<crate::Precision>>,
}

/// シートの控えの結合。
#[derive(Debug, Clone)]
enum Merges {
    /// 結合の一覧全部。
    All(Vec<MergedCell>),
    /// 結合を足す操作の前の長さ。戻すときはそこまで切る（1つ足すたびに一覧を写さない。SH-M5-4c5）。
    /// 元に戻すは後から順なので、戻す時の一覧は「操作の前の一覧＋足した分」。
    Len(usize),
    /// `Len` で切った後ろの分（戻した後に失敗して、元に戻すのを取り消すときに付け直す）。
    Tail(Vec<MergedCell>),
}

/// 保存で比べる、シートの書式の要点（列・行の書式と結合。幅・高さは比べない）。
type FmtKey = (Vec<(i32, i32, i32)>, Vec<(i32, i32)>, Vec<MergedCell>);

/// 保存で比べる、列の幅・行の高さ・非表示の要点。列は (最初, 最後, 手で決めた幅, 非表示) を
/// 隣と同じなら1つにまとめ、行は (行, 手で決めた高さ, 非表示)。既定のものは含まない。
type LayoutKey = (
    Vec<(i32, i32, Option<u64>, bool)>,
    Vec<(i32, Option<u64>, bool)>,
);

/// 一時的に外したやり直しの列。
pub(crate) struct Redo(Vec<Step>);

/// 履歴の1歩。`edit` をやり直しに、`before`（と `sheet`）を元に戻すに使う。
#[derive(Debug, Clone)]
struct Step {
    edit: Edit,
    before: Vec<(Pos, Slot)>,
    sheet: Option<(u32, SheetSnap)>,
    /// 行・列の挿入削除の前の、ブック全体と PPEW 側の控え。
    structure: Option<Box<StructSnap>>,
    /// 範囲の書式の長方形を変えた操作の、前の長方形。
    wide: Option<wide::WideMap>,
}

/// 行・列の挿入削除の前の状態。削除で `#REF!` になった参照や消えたセル・書式・結合は逆の操作では
/// 戻せないので、ブック全体を控える。
// shortcut: 1歩ごとにブック全体を控える（IronCalc の `to_bytes` で詰めた形。D-045）。まだ重ければ
// 消える行・列と変わる数式だけを控える形にする。
#[derive(Debug, Clone)]
struct StructSnap {
    /// IronCalc の Workbook を `Model::to_bytes` で詰めたもの（複製のままより小さい）。
    workbook: Vec<u8>,
    frozen: BTreeMap<Pos, (Value, FrozenKind)>,
    dirty: BTreeSet<Pos>,
    base: BTreeMap<Pos, Option<Cell>>,
    fmt_cells: BTreeMap<Pos, i32>,
    fmt_sheets: BTreeMap<u32, FmtKey>,
    layout_sheets: BTreeMap<u32, LayoutKey>,
    prints: Vec<crate::print::PrintSetupInfo>,
    charts: Vec<Vec<crate::chart::StoredChart>>,
    charts_open: Vec<Vec<crate::chart::StoredChart>>,
    sheet_open: BTreeMap<u32, Vec<crate::chart::StoredChart>>,
    pivots: Vec<Vec<crate::pivot::PivotTable>>,
    pivots_open: Vec<PivotTable>,
    structures: Vec<Structure>,
    lost_readers: BTreeSet<Pos>,
    sheet_changes: usize,
    filters: BTreeMap<u32, AutoFilter>,
    cf_open: BTreeMap<u32, Vec<ConditionalFormatting>>,
    panes_open: BTreeMap<u32, (i32, i32)>,
    validations: BTreeMap<u32, Vec<Validation>>,
    /// 開いた時の控えもシートの番号で持つので、シートの操作で付け直したものを一緒に戻す。
    filters_open: BTreeMap<u32, AutoFilter>,
    validations_open: BTreeMap<u32, Vec<Validation>>,
    wide: wide::WideMap,
}

/// `run` の結果: 変える前のセルと、変える前のシートの書式。
type Done = (Vec<(Pos, Slot)>, Option<(u32, SheetSnap)>);

#[derive(Clone, Copy)]
enum FmtOp<'a> {
    Set(&'a FormatChange),
    Merge,
    Unmerge,
}

/// 元に戻す・やり直すの履歴と、変更箇所を決めるための開いた時のセル。
#[derive(Debug, Default)]
pub(crate) struct History {
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    pushed: u64,
    /// 初めて触ったときのセルの中身（開いた時の状態）。
    base: BTreeMap<Pos, Option<Cell>>,
    /// IronCalc が落ちて前の状態に戻せなかった（以後の編集を断る）。
    broken: bool,
    /// 書式の操作で初めて触る前のセルの書式番号（無いセルは 0）。保存で今と比べる。
    fmt_cells: BTreeMap<Pos, i32>,
    /// 書式の操作で触ったシートの、初めて触る前の書式の要点。
    fmt_sheets: BTreeMap<u32, FmtKey>,
    /// 幅・高さ・非表示の操作で触ったシートの、初めて触る前の要点。
    layout_sheets: BTreeMap<u32, LayoutKey>,
    /// 当てたままの行・列の挿入削除（当てた順。履歴から落ちても消えない）。保存はこの順に元の XML を動かす。
    /// `sheet` は今のシートの番号（シートの操作のたびに `renumber_sheets` が付け直し、消したシートの分は捨てる）。
    structures: Vec<Structure>,
    /// 消した行・列のマスを読んでいた式（今の番地）。式の形からは分からなくなるので、消す前に覚える。
    lost_readers: BTreeSet<Pos>,
    /// 当てたままのシートの追加・削除・名前変更・並べ替えの数（同じく）。
    sheet_changes: usize,
    /// 複製で足したシートの sheetId → 元の sheetId（保存で元のシートの設定を引き継ぐ）。
    dup_from: BTreeMap<u32, u32>,
    /// 開いた時の最後に見ていた場所。
    pub(crate) opening: Option<crate::OpeningView>,
    /// 開いた時のシート（sheetId）にある、複製で写さないもの。
    extras: BTreeMap<u32, BTreeSet<&'static str>>,
    /// グラフ・コメントを写せないシート（sheetId。dup_copy.rs）。
    pub(crate) no_copy: BTreeSet<u32>,
    /// グラフ・コメントを写した複製の sheetId。
    pub(crate) dup_objects: BTreeSet<u32>,
    /// 開いた時の各シート（sheetId）のグラフ（複製の保存で比べる）。
    pub(crate) sheet_open: BTreeMap<u32, Vec<crate::chart::StoredChart>>,
    /// これまでに見たいちばん大きい sheetId。新しいシートはこれより大きい番号にする（IronCalc の
    /// 既定は今あるシートの最大＋1 で、消したシートの番号を使い回し、保存で元の部品と取り違える）。
    max_sheet_id: u32,
    /// シートごとのオートフィルター。
    filters: BTreeMap<u32, AutoFilter>,
    /// 開いた時のオートフィルター（保存で今と比べる）。
    filters_open: BTreeMap<u32, AutoFilter>,
    /// 枠の固定を初めて変える前の（行, 列）。保存で今と比べる。
    panes_open: BTreeMap<u32, (i32, i32)>,
    /// 開いた時の条件付き書式（sheet_id ごと）。保存で今と比べる。
    cf_open: BTreeMap<u32, Vec<ConditionalFormatting>>,
    /// シートごとの入力規則。
    validations: BTreeMap<u32, Vec<Validation>>,
    /// 開いた時の入力規則（保存で今と比べる）。
    validations_open: BTreeMap<u32, Vec<Validation>>,
    /// 開いた時のピボット（部品名の順。保存で今と比べる）。
    pub(crate) pivots_open: Vec<PivotTable>,
    /// 開いた時のグラフ（シートごと。保存で今と比べる）。
    charts_open: Vec<Vec<crate::chart::StoredChart>>,
    /// 範囲の書式の長方形（SH-M5-4c2、edit/wide.rs）。開いた時は空。
    wide: wide::WideMap,
    /// 範囲の書式で持つ範囲のセルの数の下限（試験用に変える。`None` は `WIDE_MIN_CELLS`）。
    wide_min: Option<i64>,
    /// 続けて結合するあいだの結合の索引（edit/merge.rs）。結合以外の操作で捨てる。
    merge_idx: Option<merge::MergeIdx>,
}

impl History {
    /// 元に戻す・やり直すの列を除いた写し（`Workbook::save_copy` 用）。欄を足したらここも足す
    /// （分解で全部の欄を名指しするので、足し忘れはコンパイルで分かる）。
    pub(crate) fn without_steps(&self) -> History {
        let History {
            undo: _,
            redo: _,
            pushed,
            base,
            broken,
            fmt_cells,
            fmt_sheets,
            layout_sheets,
            structures,
            lost_readers,
            sheet_changes,
            dup_from,
            opening,
            extras,
            no_copy,
            dup_objects,
            sheet_open,
            max_sheet_id,
            filters,
            filters_open,
            panes_open,
            cf_open,
            validations,
            validations_open,
            pivots_open,
            charts_open,
            wide,
            wide_min,
            merge_idx: _,
        } = self;
        History {
            undo: VecDeque::new(),
            redo: Vec::new(),
            pushed: *pushed,
            base: base.clone(),
            broken: *broken,
            fmt_cells: fmt_cells.clone(),
            fmt_sheets: fmt_sheets.clone(),
            layout_sheets: layout_sheets.clone(),
            structures: structures.clone(),
            lost_readers: lost_readers.clone(),
            sheet_changes: *sheet_changes,
            dup_from: dup_from.clone(),
            opening: *opening,
            extras: extras.clone(),
            no_copy: no_copy.clone(),
            dup_objects: dup_objects.clone(),
            sheet_open: sheet_open.clone(),
            max_sheet_id: *max_sheet_id,
            filters: filters.clone(),
            filters_open: filters_open.clone(),
            panes_open: panes_open.clone(),
            cf_open: cf_open.clone(),
            validations: validations.clone(),
            validations_open: validations_open.clone(),
            pivots_open: pivots_open.clone(),
            charts_open: charts_open.clone(),
            wide: wide.clone(),
            wide_min: *wide_min,
            merge_idx: None,
        }
    }
}

/// 比べるときは数式の計算結果を見ない（入力と書式が同じなら同じセル）。
fn same_input(a: &Option<Cell>, b: &Option<Cell>) -> bool {
    let strip = |c: &Option<Cell>| match c {
        Some(Cell::CellFormula { f, s, .. }) => Some(Cell::CellFormula {
            f: *f,
            s: *s,
            v: FormulaValue::Unevaluated,
        }),
        other => other.clone(),
    };
    strip(a) == strip(b)
}

/// 挿入した行・列へ引き継ぐ書式か（罫線か表示形式がある）。
pub(crate) fn inherited(f: &crate::CellFmt) -> bool {
    let borders = [&f.left, &f.right, &f.top, &f.bottom];
    borders.iter().any(|b| b.is_some()) || !f.num_fmt.eq_ignore_ascii_case("general")
}

/// 打った日付・時刻と同じ種類の形式がセルにあれば、その形式を残す（`¥` は常に付け直す）。
/// 「円」「△」も、同じ印のある形式なら残す。日時は、日付と時刻の両方を出す形式なら残す。
fn keeps_format(old: &str, new: &str) -> bool {
    if new.contains('¥') {
        false
    } else if new.contains(['円', '△', '▲']) {
        ['円', '△', '▲']
            .into_iter()
            .all(|c| !new.contains(c) || old.contains(c))
    } else if new.contains('d') {
        old.contains(['y', 'd']) && (!new.contains('h') || old.contains('h'))
    } else {
        old.contains('h')
    }
}

/// 1〜4桁の数字だけ。
fn digits(s: &str) -> Option<u32> {
    let ok = (1..=4).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    ok.then(|| s.parse().ok()).flatten()
}

/// 日付（`12/2`・`2026/12/2`・`12月2日`・`2026年12月2日`・`令和8年12月2日`）のシリアル値と表示形式。
/// 年が無ければ `year`。
fn date_part(s: &str, year: i32) -> Option<(f64, &'static str)> {
    let serial = |y: i32, m: &str, d: &str| {
        let date = chrono::NaiveDate::from_ymd_opt(y, digits(m)?, digits(d)?)?;
        let base = chrono::NaiveDate::from_ymd_opt(1899, 12, 30)?;
        let serial = (date - base).num_days() - i64::from(dates::date_offset());
        ((1900..=9999).contains(&y) && serial >= 0).then_some(serial as f64)
    };
    // 元号の年は西暦にする（元年は1年）
    let western = |y: &str| {
        for (era, before) in [
            ("令和", 2018),
            ("平成", 1988),
            ("昭和", 1925),
            ("大正", 1911),
            ("明治", 1867),
        ] {
            if let Some(n) = y.strip_prefix(era) {
                let n = if n == "元" { 1 } else { digits(n)? };
                return (n > 0).then_some(before + i32::try_from(n).ok()?);
            }
        }
        i32::try_from(digits(y)?).ok()
    };
    if let Some((md, d)) = s.strip_suffix('日').and_then(|s| s.split_once('月')) {
        return match md.split_once('年') {
            Some((y, m)) => Some((serial(western(y)?, m, d)?, "yyyy\"年\"m\"月\"d\"日\"")),
            None => Some((serial(year, md, d)?, "m\"月\"d\"日\"")),
        };
    }
    let (first, rest) = s.split_once(['/', '-'])?;
    if first.len() == 4 {
        let (m, d) = rest.split_once(['/', '-'])?;
        let y = i32::try_from(digits(first)?).ok()?;
        return Some((serial(y, m, d)?, "yyyy/m/d"));
    }
    s.split_once('/')
        .and_then(|(m, d)| Some((serial(year, m, d)?, "m\"月\"d\"日\"")))
}

/// 時刻（`9:30`・`1:30 PM`・`午後1:30`・`13時30分`）の1日を1とした値と表示形式。
fn time_part(s: &str) -> Option<(f64, &'static str)> {
    let mut s = s.trim();
    let mut pm = None;
    for (mark, is_pm) in [("午前", false), ("午後", true)] {
        if let Some(r) = s.strip_prefix(mark) {
            (s, pm) = (r.trim_start(), Some(is_pm));
        }
    }
    let mut ampm = false;
    if pm.is_none() && s.len() >= 2 && s.is_char_boundary(s.len() - 2) {
        let (rest, mark) = s.split_at(s.len() - 2);
        if mark.eq_ignore_ascii_case("am") || mark.eq_ignore_ascii_case("pm") {
            (s, pm) = (rest.trim_end(), Some(mark.eq_ignore_ascii_case("pm")));
            ampm = true;
        }
    }
    let kanji = s.contains('時');
    let (h, m, sec) = if kanji {
        let (h, rest) = s.split_once('時')?;
        let (m, rest) = rest.split_once('分')?;
        let sec = match rest {
            "" => None,
            r => Some(r.strip_suffix('秒')?),
        };
        (h, m, sec)
    } else {
        let mut parts = s.split(':');
        let (h, m, sec) = (parts.next()?, parts.next()?, parts.next());
        if parts.next().is_some() || m.len() != 2 || sec.is_some_and(|x| x.len() != 2) {
            return None;
        }
        (h, m, sec)
    };
    let has_sec = sec.is_some();
    let (mut h, m, x) = (digits(h)?, digits(m)?, sec.map_or(Some(0), digits)?);
    if m > 59 || x > 59 {
        return None;
    }
    if let Some(pm) = pm {
        if h > 12 {
            return None;
        }
        h = h % 12 + if pm { 12 } else { 0 };
    }
    let fmt = match (kanji, ampm, h > 23, has_sec) {
        (true, _, false, false) => "h\"時\"mm\"分\"",
        (true, _, false, true) => "h\"時\"mm\"分\"ss\"秒\"",
        (false, true, false, false) => "h:mm AM/PM",
        (false, true, false, true) => "h:mm:ss AM/PM",
        (false, false, false, false) => "h:mm",
        (false, false, false, true) => "h:mm:ss",
        (_, _, true, false) => "[h]:mm",
        (_, _, true, true) => "[h]:mm:ss",
    };
    Some((f64::from(h * 3600 + m * 60 + x) / 86400.0, fmt))
}

/// IronCalc が読まない日付・時刻・日時を、Excel と同じくシリアル値と表示形式にする。
/// 西暦の日付だけ（`2026/12/2`）は IronCalc が読むので `None`。
fn date_or_time(s: &str, year: i32) -> Option<(f64, &'static str)> {
    if let Some(t) = time_part(s) {
        return Some(t);
    }
    if let Some(d) = date_part(s, year) {
        return (d.1 != "yyyy/m/d").then_some(d);
    }
    let (date, time) = s.split_once(char::is_whitespace)?;
    let (date, _) = date_part(date, year)?;
    let (time, fmt) = time_part(time)?;
    if time >= 1.0 {
        return None;
    }
    let fmt = if fmt.contains('s') {
        "yyyy/m/d h:mm:ss"
    } else {
        "yyyy/m/d h:mm"
    };
    Some((date + time, fmt))
}

/// IronCalc が式の結果に付ける米国式の表示形式（`new`）の日本式。通貨は金額を返す関数の式だけ
/// （ドルのセルを参照した式の `$` は変えない）。
fn japanese_auto_format(formula: &str, new: &str) -> Option<&'static str> {
    const MONEY: [&str; 11] = [
        "PMT(",
        "FV(",
        "NPER(",
        "NPV(",
        "SLN(",
        "SYD(",
        "DB(",
        "DDB(",
        "CUMIPMT(",
        "CUMPRINC(",
        "TBILLPRICE(",
    ];
    match new {
        "m/d/yyyy" => Some("yyyy/m/d"),
        "m/d/yyyy, h:mm AM/PM" => Some("yyyy/m/d h:mm"),
        "$#,##0.00" => {
            let upper = formula.to_ascii_uppercase();
            MONEY
                .iter()
                .any(|f| upper.contains(f))
                .then_some("\"¥\"#,##0;\"¥\"-#,##0")
        }
        _ => None,
    }
}

/// 日本語入力の数値を IronCalc が読める形にする（Excel と同じく全角の数字も数値）。`¥`・「円」・
/// 「△」は IronCalc が読まないので外して、打った形に見える表示形式を返す。数値でない入力はそのまま。
pub(crate) fn japanese_number(text: &str) -> (String, Option<String>) {
    let ascii: String = text
        .trim()
        .chars()
        .map(|c| match c {
            '０'..='９' => {
                char::from_u32(u32::from(c) - u32::from('０') + u32::from('0')).unwrap_or(c)
            }
            '，' => ',',
            '．' => '.',
            '％' => '%',
            '－' | '−' => '-',
            '＋' => '+',
            '／' => '/',
            '￥' => '¥',
            '：' => ':',
            _ => c,
        })
        .collect();
    let year = chrono::Datelike::year(&chrono::Local::now());
    if let Some((serial, fmt)) = date_or_time(&ascii, year) {
        return (serial.to_string(), Some(fmt.to_string()));
    }
    if let Some(found) = marked_number(&ascii) {
        return found;
    }
    let (sign, rest) = ascii
        .strip_prefix('-')
        .map_or(("", ascii.as_str()), |r| ("-", r));
    let (yen, rest) = rest.strip_prefix('¥').map_or((false, rest), |r| (true, r));
    let number = rest.bytes().any(|b| b.is_ascii_digit())
        && rest
            .bytes()
            .all(|b| b.is_ascii_digit() || b",.%+-/".contains(&b));
    if !number {
        return (text.to_string(), None);
    }
    if !yen {
        return (format!("{sign}{rest}"), None);
    }
    match rest.replace(',', "").parse::<f64>() {
        Ok(n) if n.is_finite() => {
            let fmt = if rest.contains('.') {
                "\"¥\"#,##0.00"
            } else {
                "\"¥\"#,##0"
            };
            (
                format!("{sign}{}", rest.replace(',', "")),
                Some(fmt.to_string()),
            )
        }
        _ => (text.to_string(), None),
    }
}

/// 「1200円」「△500」の形。どちらの印も無い入力や数値でない入力は `None`。
fn marked_number(s: &str) -> Option<(String, Option<String>)> {
    let (rest, unit) = s.strip_suffix('円').map_or((s, ""), |r| (r, "\"円\""));
    let tri = rest.chars().next().filter(|c| matches!(c, '△' | '▲'));
    if unit.is_empty() && tri.is_none() {
        return None;
    }
    let (minus, rest) = match tri {
        Some(c) => (true, &rest[c.len_utf8()..]),
        None => rest.strip_prefix('-').map_or((false, rest), |r| (true, r)),
    };
    let digits = rest.replace(',', "");
    let (int, dec) = digits.split_once('.').unwrap_or((&digits, ""));
    // 小数の桁は、表示形式の上限（30桁）まで
    if int.is_empty()
        || dec.len() > 30
        || !int.bytes().chain(dec.bytes()).all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let mut base = if rest.contains(',') { "#,##0" } else { "0" }.to_string();
    if !dec.is_empty() {
        base = format!("{base}.{}", "0".repeat(dec.len()));
    }
    base += unit;
    let fmt = match tri {
        Some(c) => format!("{base};\"{c}\"{base}"),
        None => base,
    };
    let sign = if minus { "-" } else { "" };
    Some((format!("{sign}{digits}"), Some(fmt)))
}

impl Workbook {
    /// セルに入力する（`=` 始まりは数式）。再計算もし、元に戻せる。保存では、このセルだけ書き換わる。
    /// 戻り値は再計算後の警告（循環参照のセル。値は IronCalc の `#CIRC!` のまま）。
    ///
    /// 再計算は全数式をやり直す。IronCalc 0.9.1 の公開 API は `Model::evaluate`（全体）だけで、
    /// 変えたセルに依存するセルだけを評価する入口が無い（evaluation.rs:506）。
    /// コスト: 数式の数に比例する。5,000 行・数式 3 万で 150〜220 ms（tests/recalc_bench.rs。AC-009 の 100 ms に未達）。
    /// 増えたら fork して依存グラフを足す（D-040 は関数だけ fork しない決め。これは別件）。
    pub fn set_input(
        &mut self,
        sheet: u32,
        row: i32,
        col: i32,
        text: &str,
    ) -> Result<Vec<Warning>, String> {
        self.apply(Edit::SetInput {
            sheet,
            row,
            col,
            text: text.to_string(),
        })
        .map(|a| a.warnings)
    }

    /// 保存の判定（save_gate.rs の `apply`）を通さずに当てる。
    /// 変えるセルが無い操作（空の `SetInputs`）は履歴に積まない。
    pub(crate) fn apply_unchecked(&mut self, edit: Edit) -> Result<Applied, String> {
        self.check_broken()?;
        self.precision.forget();
        // mutants: equivalent — 索引を使うのは結合だけ。`!` を消すと結合のたびに索引を作り直すだけで結果は同じ（速さだけ）
        if !matches!(edit, Edit::Merge { .. }) {
            self.history.merge_idx = None;
        }
        if self.sheet_noop(&edit) {
            return Ok(Applied {
                cells: Vec::new(),
                structure: None,
                sheets: false,
                warnings: self.circular_cells(),
            });
        }
        if let Some(r) = self.run_whole(&edit) {
            let snap = r?;
            self.history.redo.clear();
            let a = self.whole_applied(&edit, false);
            self.push_undo(Step {
                edit,
                before: Vec::new(),
                sheet: None,
                structure: Some(Box::new(snap)),
                wide: None,
            });
            return Ok(a);
        }
        let ((before, sheet), wide) = self.run_wide(&edit)?;
        let cells = positions(&before);
        if cells.is_empty() && sheet.is_none() && wide.is_none() {
            return Ok(Applied {
                cells,
                structure: None,
                sheets: false,
                warnings: self.circular_cells(),
            });
        }
        self.history.redo.clear();
        self.push_undo(Step {
            edit,
            before,
            sheet,
            structure: None,
            wide,
        });
        Ok(Applied {
            cells,
            structure: None,
            sheets: false,
            warnings: self.circular_cells(),
        })
    }

    /// 履歴に積んだ回数（操作が何かを変えたかを save_gate.rs が見る）。
    pub(crate) fn pushed(&self) -> u64 {
        self.history.pushed
    }

    pub(crate) fn take_redo(&mut self) -> Redo {
        Redo(std::mem::take(&mut self.history.redo))
    }

    pub(crate) fn put_redo(&mut self, redo: Redo) {
        self.history.redo = redo.0;
    }

    fn push_undo(&mut self, step: Step) {
        self.history.pushed += 1;
        self.history.undo.push_back(step);
        if self.history.undo.len() > UNDO_LIMIT {
            self.history.undo.pop_front();
        }
    }

    /// ブック全体の控えで戻す操作（行・列の挿入削除とシートの操作）を当てる。それ以外は `None`。
    fn run_whole(&mut self, edit: &Edit) -> Option<Result<StructSnap, String>> {
        if let Some(st) = edit.structure() {
            Some(self.run_structure(st).inspect(|_| self.inherit_format(st)))
        } else if edit.sheet_op() {
            Some(self.run_sheet(edit))
        } else if edit.pivot_sheet().is_some() {
            Some(self.run_pivot_sheet(edit))
        } else if let Edit::Clean {
            sheet,
            cells,
            delete_rows,
        } = edit
        {
            Some(self.run_clean(*sheet, cells, delete_rows))
        } else {
            None
        }
    }

    /// 挿入した行（列）に、Excel と同じく上の行（左の列）の書式を引き継ぐ（罫線か表示形式があるとき）。
    /// 引き継げないとき（配列数式に掛かる・多すぎる）は、書式なしの挿入のままにする。
    fn inherit_format(&mut self, st: Structure) {
        if !st.insert || st.at <= 1 {
            return;
        }
        let (rows, cols) = self.sheet_dims(st.sheet);
        let (src, end) = (st.at - 1, st.at + st.count - 1);
        // 列ごと（行ごと）に写す。大きな範囲の書式の長方形は `shift_wide` が伸ばす（同じ条件）
        for i in 1..=if st.cols { rows } else { cols } {
            let (r, c) = if st.cols { (i, src) } else { (src, i) };
            let has_cell = self
                .cells_in(st.sheet, (r, c, r, c))
                .is_ok_and(|v| !v.is_empty());
            if !has_cell {
                continue;
            }
            let to = if st.cols {
                (i, st.at, i, end)
            } else {
                (st.at, i, end, i)
            };
            // 範囲の書式がここまで伸びたときは、上のセルの書式で上書きしないと食い違う
            if !inherited(&self.cell_style(st.sheet, (r - 1) as u32, (c - 1) as u32))
                && self.wide_at(st.sheet, to.0, to.1).is_none()
            {
                continue;
            }
            let _ = self.run_paste(
                st.sheet,
                (r, c, r, c),
                st.sheet,
                to,
                PasteKind::Formats,
                false,
            );
        }
    }

    /// ブック全体の控えで戻す操作の結果。`undone` なら元に戻した後。
    fn whole_applied(&self, edit: &Edit, undone: bool) -> Applied {
        let last = (self.model.workbook.worksheets.len() as u32).saturating_sub(1);
        let sheet = match *edit {
            Edit::AddSheet { at, .. } if undone => at.saturating_sub(1),
            Edit::AddSheet { at, .. } => at,
            Edit::AddPivot {
                dest: PivotDest::NewSheet { at, .. },
                ..
            } if undone => at.saturating_sub(1),
            Edit::AddPivot {
                dest: PivotDest::NewSheet { at, .. },
                ..
            } => at,
            Edit::DeleteSheet { sheet } | Edit::RenameSheet { sheet, .. } => sheet,
            Edit::MoveSheet { sheet, .. } if undone => sheet,
            Edit::MoveSheet { to, .. } => to,
            Edit::DuplicateSheet { sheet } if undone => sheet,
            Edit::DuplicateSheet { sheet } => sheet + 1,
            Edit::Clean { sheet, .. } => sheet,
            _ => edit.structure().map_or(0, |st| st.sheet),
        };
        Applied {
            cells: Vec::new(),
            structure: Some(sheet.min(last)),
            sheets: edit.sheet_op() || edit.pivot_sheet().is_some(),
            warnings: self.circular_cells(),
        }
    }

    /// 直前の操作を元に戻す。戻すものが無ければ `None`。
    /// 再計算で IronCalc が落ちたら、戻す前の状態に戻して `Err`（履歴も変えない）。
    pub fn undo(&mut self) -> Result<Option<Applied>, String> {
        self.check_broken()?;
        self.precision.forget();
        self.history.merge_idx = None;
        let Some(step) = self.history.undo.pop_back() else {
            return Ok(None);
        };
        if let Some(snap) = &step.structure {
            if let Err(e) = self.undo_structure(snap) {
                self.history.undo.push_back(step);
                return Err(e);
            }
            let a = self.whole_applied(&step.edit, true);
            self.history.redo.push(step);
            return Ok(Some(a));
        }
        let cells = positions(&step.before);
        let mut after = Vec::with_capacity(cells.len());
        for pos in &cells {
            match self.slot(*pos) {
                Ok(s) => after.push((*pos, s)),
                Err(e) => {
                    self.history.undo.push_back(step);
                    return Err(e);
                }
            }
        }
        let now = match &step.sheet {
            Some((sh, snap)) => match self.swap_snap(*sh, snap.clone()) {
                Ok(old) => Some((*sh, old)),
                Err(e) => {
                    self.history.undo.push_back(step);
                    return Err(e);
                }
            },
            None => None,
        };
        let wide_now = step
            .wide
            .as_ref()
            .map(|w| std::mem::replace(&mut self.history.wide, w.clone()));
        for (pos, slot) in step.before.iter().rev() {
            if let Err(e) = self.restore(*pos, slot.clone()) {
                self.history.undo.push_back(step);
                if let Some(w) = wide_now {
                    self.history.wide = w;
                }
                self.revert(after, now)?;
                return Err(e);
            }
        }
        // セルの中身だけを戻すときは、依存するセルだけでよい
        // 精度の設定は値を変えないので計算し直さない（RAND などが動かないように）
        let recalc = if matches!(step.edit, Edit::SetPrecision { .. }) {
            Ok(())
        } else if step.sheet.is_none() && step.wide.is_none() {
            self.recalculate_slots(after.iter().chain(&step.before))
        } else {
            self.recalculate()
        };
        if recalc.is_err() {
            self.history.undo.push_back(step);
            if let Some(w) = wide_now {
                self.history.wide = w;
            }
            self.revert(after, now)?;
            return Err(CALC_FAILED.to_string());
        }
        self.history.redo.push(step);
        Ok(Some(Applied {
            cells,
            structure: None,
            sheets: false,
            warnings: self.circular_cells(),
        }))
    }

    /// 元に戻した操作をやり直す。やり直すものが無ければ `None`。
    pub fn redo(&mut self) -> Result<Option<Applied>, String> {
        self.check_broken()?;
        self.precision.forget();
        self.history.merge_idx = None;
        let Some(step) = self.history.redo.pop() else {
            return Ok(None);
        };
        if let Some(r) = self.run_whole(&step.edit) {
            return match r {
                Ok(snap) => {
                    let a = self.whole_applied(&step.edit, false);
                    self.push_undo(Step {
                        edit: step.edit,
                        before: Vec::new(),
                        sheet: None,
                        structure: Some(Box::new(snap)),
                        wide: None,
                    });
                    Ok(Some(a))
                }
                Err(e) => {
                    self.history.redo.push(step);
                    Err(e)
                }
            };
        }
        // run が失敗したら何も変わっていないので、やり直しの列に戻す
        let cells = match self.run_wide(&step.edit) {
            Ok(((before, sheet), wide)) => {
                let cells = positions(&before);
                self.history.undo.push_back(Step {
                    edit: step.edit,
                    before,
                    sheet,
                    structure: None,
                    wide,
                });
                cells
            }
            Err(e) => {
                self.history.redo.push(step);
                return Err(e);
            }
        };
        Ok(Some(Applied {
            cells,
            structure: None,
            sheets: false,
            warnings: self.circular_cells(),
        }))
    }

    #[cfg(test)]
    pub(crate) fn history_len(&self) -> usize {
        self.history.undo.len()
    }

    pub fn can_undo(&self) -> bool {
        !self.history.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.history.redo.is_empty()
    }

    /// 入力と行の削除をまとめて当てる。どれかが断られたら全部戻す。
    // shortcut: 削除する行のかたまりごとにブック全体を控える（`run_structure`）。かたまりが
    // 何百もあって遅ければ、まとめて削除する形にする。
    fn run_clean(
        &mut self,
        sheet: u32,
        cells: &[(i32, i32, String)],
        delete_rows: &[i32],
    ) -> Result<StructSnap, String> {
        let snap = self.whole_snap();
        let rows: BTreeSet<i32> = delete_rows.iter().copied().collect();
        let mut r = self
            .run(&Edit::SetInputs {
                sheet,
                cells: cells.to_vec(),
            })
            .map(|_| ());
        // 下から消すので、上の行の番号は変わらない。続いた行はまとめて消す
        let mut it = rows.into_iter().rev().peekable();
        while r.is_ok() {
            let Some(mut at) = it.next() else {
                break;
            };
            let mut count = 1;
            while it.next_if_eq(&(at - 1)).is_some() {
                at -= 1;
                count += 1;
            }
            r = self
                .run_structure(Structure {
                    sheet,
                    cols: false,
                    insert: false,
                    at,
                    count,
                })
                .map(|_| ());
        }
        match r {
            Ok(()) => Ok(snap),
            Err(e) => {
                self.restore_structure(&snap)?;
                Err(e)
            }
        }
    }

    /// 操作を適用し、変える前の各セルを返す。途中で失敗したら変えたセルを戻し、何も変えない。
    /// 再計算は最後に1回だけ。
    fn run(&mut self, edit: &Edit) -> Result<Done, String> {
        let cells: Vec<(Pos, &str)> = match edit {
            Edit::SetFormat {
                sheet,
                range,
                change,
            } => return self.run_format(*sheet, *range, FmtOp::Set(change)),
            Edit::Merge { sheet, range } => return self.run_format(*sheet, *range, FmtOp::Merge),
            Edit::Unmerge { sheet, range } => {
                return self.run_format(*sheet, *range, FmtOp::Unmerge);
            }
            Edit::SetInput {
                sheet,
                row,
                col,
                text,
            } => vec![((*sheet, *row, *col), text.as_str())],
            Edit::SetInputs { sheet, cells } => cells
                .iter()
                .map(|(r, c, t)| ((*sheet, *r, *c), t.as_str()))
                .collect(),
            Edit::SetInputsInBook { cells } => cells
                .iter()
                .map(|(s, r, c, t)| ((*s, *r, *c), t.as_str()))
                .collect(),
            Edit::SetFreeze { sheet, rows, cols } => return self.run_freeze(*sheet, *rows, *cols),
            Edit::SetPrint { sheet, setup } => return self.run_print(*sheet, setup),
            Edit::SetPrecision { precision } => {
                let mut snap = self.snap(0)?;
                snap.precision = Some(self.swap_precision(Some(*precision)));
                return Ok((Vec::new(), Some((0, snap))));
            }
            Edit::SetColumnWidth { .. }
            | Edit::SetRowHeight { .. }
            | Edit::HideColumns { .. }
            | Edit::HideRows { .. } => return self.run_layout(edit),
            Edit::Paste {
                from_sheet,
                from,
                sheet,
                to,
                kind,
                cut,
            } => return self.run_paste_with_rules(*from_sheet, *from, *sheet, *to, *kind, *cut),
            Edit::AutoFill { sheet, from, to } => return self.run_autofill(*sheet, *from, *to),
            Edit::Sort {
                sheet,
                range,
                keys,
                header,
            } => return self.run_sort(*sheet, *range, keys, *header),
            Edit::SetAutoFilter { .. }
            | Edit::ClearAutoFilter { .. }
            | Edit::SetFilterColumn { .. } => return self.run_filter(edit),
            Edit::AddCondFormat { .. }
            | Edit::UpdateCondFormat { .. }
            | Edit::DeleteCondFormat { .. }
            | Edit::MoveCondFormat { .. } => return self.run_cond(edit),
            Edit::AddValidation { .. }
            | Edit::UpdateValidation { .. }
            | Edit::DeleteValidation { .. } => return self.run_validation(edit),
            Edit::RefreshPivot { .. }
            | Edit::SetPivotFields { .. }
            | Edit::SetPivotGrandTotals { .. }
            | Edit::AddPivot { .. } => {
                return self.run_pivot(edit);
            }
            Edit::AddChart { .. }
            | Edit::AddPicture { .. }
            | Edit::SetChart { .. }
            | Edit::MoveChart { .. }
            | Edit::DeleteChart { .. } => return self.run_chart(edit),
            Edit::InsertRows { .. }
            | Edit::DeleteRows { .. }
            | Edit::InsertColumns { .. }
            | Edit::DeleteColumns { .. }
            | Edit::AddSheet { .. }
            | Edit::DeleteSheet { .. }
            | Edit::RenameSheet { .. }
            | Edit::MoveSheet { .. }
            | Edit::DuplicateSheet { .. }
            | Edit::Clean { .. } => {
                return Err("行・列・シートの操作はここでは扱えません".to_string());
            }
        };
        for (_, text) in &cells {
            check_formula(text, &SmlLimits::default())
                .map_err(|_| "数式が長すぎるか、入れ子が深すぎます".to_string())?;
        }
        let mut done: Vec<(Pos, Slot)> = Vec::with_capacity(cells.len());
        for (pos, text) in cells {
            let before = match self.slot(pos) {
                Ok(b) => b,
                Err(e) => {
                    self.rollback(done)?;
                    return Err(e);
                }
            };
            let model = &mut self.model;
            let set = catch_unwind(AssertUnwindSafe(|| {
                let _date = model.date_scope();
                let old = model.get_style_for_cell(pos.0, pos.1, pos.2)?.num_fmt;
                let raw = text;
                // 「文字列」の表示形式のセルは、打ったまま残す
                let (text, fmt) = if old == "@" {
                    (text.to_string(), None)
                } else {
                    japanese_number(text)
                };
                // セルの中で改行した文字は、行が見えるように折り返す（Excel と同じ）
                let wraps = text.contains('\n') && !text.starts_with('=');
                model.set_user_input(pos.0, pos.1, pos.2, text)?;
                if wraps {
                    let mut st = model.get_style_for_cell(pos.0, pos.1, pos.2)?;
                    st.alignment.get_or_insert_default().wrap_text = true;
                    model.set_cell_style(pos.0, pos.1, pos.2, &st)?;
                }
                // 式に付く形式は米国式なので、日本式にする（すでに形式のあるセルはそのまま）
                if raw.starts_with('=') {
                    let mut st = model.get_style_for_cell(pos.0, pos.1, pos.2)?;
                    let auto = if old.eq_ignore_ascii_case("general") {
                        japanese_auto_format(raw, &st.num_fmt)
                    } else {
                        Some(old.as_str())
                    };
                    if let Some(f) = auto.filter(|f| *f != st.num_fmt) {
                        st.num_fmt = f.to_string();
                        model.set_cell_style(pos.0, pos.1, pos.2, &st)?;
                    }
                }
                // 日付・時刻は、すでに日付の形式があるセルなら、その形式を残す
                if let Some(fmt) = fmt
                    && !keeps_format(&old.to_ascii_lowercase(), &fmt)
                {
                    let mut st = model.get_style_for_cell(pos.0, pos.1, pos.2)?;
                    st.num_fmt = fmt;
                    model.set_cell_style(pos.0, pos.1, pos.2, &st)?;
                }
                Ok::<(), String>(())
            }));
            match set {
                Ok(Ok(())) => {
                    // 入力したセルは評価する（保存値の固定を外す）。
                    self.frozen.remove(&pos);
                    self.mark_typed(pos);
                    self.touched(pos, &before.cell);
                    done.push((pos, before));
                }
                Ok(Err(e)) => {
                    self.rollback(done)?;
                    return Err(e);
                }
                Err(_) => {
                    // 落ちた途中でこのセルも書きかけかもしれないので、これも戻す
                    done.push((pos, before));
                    self.revert(done, None)?;
                    return Err(CALC_FAILED.to_string());
                }
            }
        }
        if self.recalculate_slots(done.iter()).is_err() {
            self.revert(done, None)?;
            return Err(CALC_FAILED.to_string());
        }
        Ok((done, None))
    }

    /// 書式の操作を適用する。変わったセルの控えと（列・行全体や結合なら）シートの控えを返す。
    fn run_format(&mut self, sheet: u32, range: CellRange, op: FmtOp) -> Result<Done, String> {
        let (r0, c0, r1, c1) = range;
        if !(in_grid(r0, c0) && in_grid(r1, c1) && r0 <= r1 && c0 <= c1) {
            return Err("範囲が正しくありません".to_string());
        }
        self.model.workbook.worksheet(sheet)?;
        let full = fmt_mode(range) != Mode::Cells;
        match op {
            FmtOp::Set(ch) => ch.check()?,
            FmtOp::Merge => {
                if i64::from(r1 - r0 + 1) * i64::from(c1 - c0 + 1) > MERGE_MAX_CELLS {
                    return Err("結合する範囲が広すぎます".to_string());
                }
            }
            FmtOp::Unmerge => {}
        }
        let snap = if full || !matches!(op, FmtOp::Set(_)) {
            // 結合は足すだけなので、一覧を写さずに長さだけ控える
            Some((sheet, self.snap_as(sheet, Some(&op))?))
        } else {
            None
        };
        // 列・行の書式で変えるときは、範囲の外で固定するセルも控える
        let scan = scan_range(range);
        let existing = self.cells_in(sheet, scan)?;
        let mut before = Vec::with_capacity(existing.len());
        for pos in &existing {
            before.push((*pos, self.slot(*pos)?));
        }
        let r = catch_unwind(AssertUnwindSafe(|| {
            self.apply_format(sheet, range, op, &existing)
        }));
        // 新しくできたセルは「無かった」として控える
        let known: BTreeSet<Pos> = existing.into_iter().collect();
        for pos in self.cells_in(sheet, scan)? {
            if !known.contains(&pos) {
                before.push((
                    pos,
                    Slot {
                        cell: None,
                        frozen: None,
                    },
                ));
            }
        }
        match r {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                self.rollback(before)?;
                if let Some((sh, s)) = snap {
                    self.swap_snap(sh, s)?;
                }
                return Err(e);
            }
            Err(_) => {
                self.revert(before, snap)?;
                return Err(CALC_FAILED.to_string());
            }
        }
        if matches!(op, FmtOp::Merge) {
            // 中身が左上へ移ったセルの保存値の固定を外す
            for (pos, _) in &before {
                if self.frozen.contains_key(pos)
                    && matches!(slot_cell(self, *pos), None | Some(Cell::EmptyCell { .. }))
                {
                    self.frozen.remove(pos);
                }
            }
            if self.recalculate().is_err() {
                self.revert(before, snap)?;
                return Err(CALC_FAILED.to_string());
            }
        }
        before.retain(|(p, s)| {
            slot_cell(self, *p) != s.cell || self.frozen.get(p) != s.frozen.as_ref()
        });
        if !self.history.fmt_sheets.contains_key(&sheet)
            && let Some((_, s)) = &snap
        {
            let key = match &s.merged {
                Merges::Len(n) => {
                    let m = &self.model.workbook.worksheet(sheet)?.merged_cells;
                    fmt_key_with(s, m.get(..*n).unwrap_or(m))
                }
                _ => fmt_key(s),
            };
            self.history.fmt_sheets.insert(sheet, key);
        }
        for (pos, slot) in &before {
            self.touched(*pos, &slot.cell);
            self.history
                .fmt_cells
                .entry(*pos)
                .or_insert_with(|| style_of(&slot.cell));
        }
        Ok((before, snap))
    }

    /// 書式の操作の本体。`existing` は `scan_range` の中の、操作前からあるセル。
    fn apply_format(
        &mut self,
        sheet: u32,
        range: CellRange,
        op: FmtOp,
        existing: &[Pos],
    ) -> Result<(), String> {
        let (r0, c0, r1, c1) = range;
        let area = Area {
            sheet,
            row: r0,
            column: c0,
            width: c1 - c0 + 1,
            height: r1 - r0 + 1,
        };
        let ch = match op {
            FmtOp::Merge => return self.merge_indexed(&area),
            FmtOp::Unmerge => return self.model.unmerge_cells(&area),
            FmtOp::Set(ch) => ch,
        };
        let edges = |r: i32, c: i32| Edges {
            top: r == r0,
            bottom: r == r1,
            left: c == c0,
            right: c == c1,
        };
        let inside = |r: i32, c: i32| (r0..=r1).contains(&r) && (c0..=c1).contains(&c);
        let mode = fmt_mode(range);
        // 範囲の外で列・行の書式に頼っているセルは、今の書式で固定してから列・行の書式を変える
        let pins: Vec<(i32, i32)> = match mode {
            Mode::Cols => (1..r0)
                .flat_map(|r| (c0..=c1).map(move |c| (r, c)))
                .collect(),
            Mode::Rows => (r0..=r1)
                .flat_map(|r| (1..c0).map(move |c| (r, c)))
                .collect(),
            Mode::Cells => Vec::new(),
        };
        let mut targets: BTreeSet<(i32, i32)> = existing
            .iter()
            .map(|p| (p.1, p.2))
            .filter(|&(r, c)| inside(r, c))
            .collect();
        let look = StyleLookup::new(self.model.workbook.worksheet(sheet)?);
        let blank = if mode == Mode::Cells {
            Style::default()
        } else {
            self.default_style(sheet, &look)?
        };
        for (r, c) in pins {
            // 範囲の書式の長方形は列・行の書式より先に効くので固定しなくてよい
            if self.wide_at(sheet, r, c).is_some() {
                continue;
            }
            let ws = self.model.workbook.worksheet_mut(sheet)?;
            if ws.cell(r, c).is_none() {
                let idx = look.index(ws, r, c);
                ws.set_cell_style(r, c, idx)?;
            }
        }
        match mode {
            Mode::Cols => {
                // 列の書式を変え、セルを持つところと行の書式を持つ行のセルだけ1つずつ変える
                // （IronCalc の UserModel::update_range_style と同じ分け方）
                for c in c0..=c1 {
                    let old = match self.model.get_column_style(sheet, c)? {
                        Some(st) => st,
                        None => blank.clone(),
                    };
                    // 行 0 は範囲の上下の端に当たらない（列の書式に上下の罫線は付けない）
                    let new = ch.apply(&old, edges(0, c));
                    // IronCalc は複数列の <col> の中の1列に書式を付けると、分けた後に元の書式で上書きする
                    // （ironcalc_base-0.9.1 worksheet.rs:531 の set_column_width_and_style）。1回目で分け、
                    // 2回目で1列だけの <col> に付ける
                    self.model.set_column_style(sheet, c, &new)?;
                    self.model.set_column_style(sheet, c, &new)?;
                }
                for &r in look.rows.keys().filter(|r| (r0..=r1).contains(*r)) {
                    targets.extend(
                        (c0..=c1)
                            .map(|c| (r, c))
                            .filter(|&(r, c)| self.wide_shown(sheet, r, c).is_none()),
                    );
                }
                // 範囲に掛かる長方形は、そこにセルがあるのと同じく書式を変える
                self.wide_format(sheet, range, ch, false)?;
            }
            Mode::Rows => {
                // 列の書式を持つ列のセルを変え、最後に行の書式を変える
                for &(min, max, _) in &look.cols {
                    for c in min.max(c0)..=max.min(c1) {
                        targets.extend(
                            (r0..=r1)
                                .map(|r| (r, c))
                                .filter(|&(r, c)| self.wide_shown(sheet, r, c).is_none()),
                        );
                    }
                }
                self.wide_format(sheet, range, ch, false)?;
            }
            // 広い範囲は、セルの無い所を範囲の書式の長方形で持つ（edit/wide.rs）
            Mode::Cells if self.wide_fits(sheet, range, ch)? => {
                self.wide_format(sheet, range, ch, true)?;
            }
            Mode::Cells => {
                targets.extend((r0..=r1).flat_map(|r| (c0..=c1).map(move |c| (r, c))));
            }
        }
        // 同じ（元の書式, 端）なら同じ新しい書式番号になるので、書式を作るのは1回だけ
        let mut made: HashMap<(i32, [bool; 4]), i32> = HashMap::new();
        for (r, c) in targets {
            let at = edges(r, c);
            let old = look.index(self.model.workbook.worksheet(sheet)?, r, c);
            let key = (old, [at.top, at.bottom, at.left, at.right]);
            match made.get(&key) {
                Some(&new) => {
                    if new != old {
                        self.model
                            .workbook
                            .worksheet_mut(sheet)?
                            .set_cell_style(r, c, new)?;
                    }
                }
                None => {
                    let st = self.model.get_style_for_cell(sheet, r, c)?;
                    let new = ch.apply(&st, at);
                    if new != st {
                        self.model.set_cell_style(sheet, r, c, &new)?;
                    }
                    made.insert(key, self.model.get_cell_style_index(sheet, r, c)?);
                }
            }
        }
        if mode == Mode::Rows {
            for r in r0..=r1 {
                let old = match self.model.get_row_style(sheet, r)? {
                    Some(st) => st,
                    None => blank.clone(),
                };
                self.model
                    .set_row_style(sheet, r, &ch.apply(&old, edges(r, 0)))?;
            }
        }
        Ok(())
    }

    /// ブックの既定の書式（書式番号 0）。IronCalc の `Style::default()` は Inter 12pt でブックの既定と
    /// 違うので、セルも行・列の書式も無いところの書式を引く（見つからなければ `Style::default()`）。
    fn default_style(&self, sheet: u32, look: &StyleLookup) -> Result<Style, String> {
        let ws = self.model.workbook.worksheet(sheet)?;
        let mut spans: Vec<(i32, i32)> = look.cols.iter().map(|&(a, b, _)| (a, b)).collect();
        spans.sort_unstable();
        let mut col = 1;
        for (a, b) in spans {
            if col < a {
                break;
            }
            col = col.max(b + 1);
        }
        let row = (1..=LAST_ROW).find(|r| !look.rows.contains_key(r) && ws.cell(*r, col).is_none());
        match row {
            Some(r) if col <= LAST_COL => self.model.get_style_for_cell(sheet, r, col),
            _ => Ok(Style::default()),
        }
    }

    /// 範囲の中の、セルを持つ位置（行・列順）。
    fn cells_in(&self, sheet: u32, (r0, c0, r1, c1): CellRange) -> Result<Vec<Pos>, String> {
        let ws = self.model.workbook.worksheet(sheet)?;
        let mut out = Vec::new();
        // 行の少ない範囲は行を直接引く（シートの全部の行を並べない。続けて結合すると行が増えて2乗になる）
        // mutants: equivalent — どちらの枝も行の順で範囲の行だけを引く（rows() は昇順）。分け目は速さだけ
        let rows: Vec<i32> = if r1 - r0 < 4_096 {
            (r0..=r1).collect()
        } else {
            ws.sheet_data.rows()
        };
        for r in rows {
            if (r0..=r1).contains(&r) {
                out.extend(
                    ws.sheet_data
                        .cells_in_row_between(r, c0, c1)
                        .map(|(c, _)| (sheet, r, c)),
                );
            }
        }
        Ok(out)
    }

    fn snap(&self, sheet: u32) -> Result<SheetSnap, String> {
        self.snap_as(sheet, None)
    }

    /// シートの控え。`op` が書式の操作なら、その操作が変えないものは控えない: 結合を足す操作は結合を
    /// 今の長さだけ、書式の設定はリンク・条件付き書式・入力規則を控えない（結合はリンクを動かす。
    /// IronCalc merged_cells.rs）。`None` は全部控える。
    fn snap_as(&self, sheet: u32, op: Option<&FmtOp>) -> Result<SheetSnap, String> {
        let ws = self.model.workbook.worksheet(sheet)?;
        let all = op.is_none();
        let links = !matches!(op, Some(FmtOp::Set(_)));
        Ok(SheetSnap {
            cols: ws.cols.clone(),
            rows: ws.rows.clone(),
            merged: if matches!(op, Some(FmtOp::Merge)) {
                Merges::Len(ws.merged_cells.len())
            } else {
                Merges::All(ws.merged_cells.clone())
            },
            links: links.then(|| ws.links.clone()),
            filter: self.history.filters.get(&sheet).cloned(),
            panes: (ws.frozen_rows, ws.frozen_columns),
            cf: all.then(|| ws.conditional_formatting.clone()),
            dv: all.then(|| {
                self.history
                    .validations
                    .get(&sheet)
                    .cloned()
                    .unwrap_or_default()
            }),
            pivots: None,
            charts: None,
            print: None,
            precision: None,
        })
    }

    /// シートの書式を `snap` に入れ替え、入れ替える前のものを返す。
    fn swap_snap(&mut self, sheet: u32, snap: SheetSnap) -> Result<SheetSnap, String> {
        self.model.workbook.worksheet(sheet)?;
        let filter = match snap.filter {
            Some(f) => self.history.filters.insert(sheet, f),
            None => self.history.filters.remove(&sheet),
        };
        let dv = snap.dv.map(|dv| {
            if dv.is_empty() {
                self.history.validations.remove(&sheet)
            } else {
                self.history.validations.insert(sheet, dv)
            }
            .unwrap_or_default()
        });
        let pivots = snap.pivots.map(|p| std::mem::replace(&mut self.pivots, p));
        let charts = snap.charts.map(|c| std::mem::replace(&mut self.charts, c));
        let print = snap.print.and_then(|p| {
            let slot = self.prints.get_mut(sheet as usize)?;
            Some(std::mem::replace(slot, p))
        });
        let precision = snap.precision.map(|p| self.swap_precision(p));
        let ws = self.model.workbook.worksheet_mut(sheet)?;
        Ok(SheetSnap {
            precision,
            print,
            pivots,
            charts,
            dv,
            filter,
            cols: std::mem::replace(&mut ws.cols, snap.cols),
            rows: std::mem::replace(&mut ws.rows, snap.rows),
            merged: match snap.merged {
                Merges::All(v) => Merges::All(std::mem::replace(&mut ws.merged_cells, v)),
                Merges::Len(n) => {
                    let n = n.min(ws.merged_cells.len());
                    Merges::Tail(ws.merged_cells.split_off(n))
                }
                Merges::Tail(t) => {
                    let n = ws.merged_cells.len();
                    ws.merged_cells.extend(t);
                    Merges::Len(n)
                }
            },
            links: snap.links.map(|l| std::mem::replace(&mut ws.links, l)),
            panes: (
                std::mem::replace(&mut ws.frozen_rows, snap.panes.0),
                std::mem::replace(&mut ws.frozen_columns, snap.panes.1),
            ),
            cf: snap
                .cf
                .map(|c| std::mem::replace(&mut ws.conditional_formatting, c)),
        })
    }

    /// 行・列の挿入削除を当てる。失敗したら（IronCalc が落ちても）控えから戻し、何も変えない。
    fn run_structure(&mut self, st: Structure) -> Result<StructSnap, String> {
        let last = if st.cols { LAST_COL } else { LAST_ROW };
        let ws = self.model.workbook.worksheet(st.sheet)?;
        let (at, count) = (i64::from(st.at), i64::from(st.count));
        let what = if st.cols { "列" } else { "行" };
        if count < 1 || at < 1 || at + count - 1 > i64::from(last) {
            return Err(format!("{what}の範囲が正しくありません"));
        }
        // 使用範囲には範囲の書式の長方形も入る（セルを作るやり方と同じ）
        let (max_row, max_col) = self.sheet_dims(st.sheet);
        if st.insert && (max_row, max_col) != (0, 0) {
            let end = if st.cols { max_col } else { max_row };
            if i64::from(end) + count > i64::from(last) {
                return Err(format!(
                    "最後の{what}まで中身があるため、これ以上{what}を挿入できません"
                ));
            }
        }
        // 開いた時の控えと同じだったもの（利用者が変えていないもの）は、操作の後の状態を控えにする
        // （ずれただけなら保存は元の XML を同じく動かすので「変更なし」）
        let h = &self.history;
        let sid = ws.sheet_id;
        let cf_same = h
            .cf_open
            .get(&sid)
            .map_or(ws.conditional_formatting.is_empty(), |o| {
                *o == ws.conditional_formatting
            });
        let filter_same = h.filters.get(&st.sheet) == h.filters_open.get(&st.sheet);
        let fmt_same = match h.fmt_sheets.get(&st.sheet) {
            Some(k) => fmt_key(&self.snap(st.sheet)?) == *k,
            None => false,
        };
        let snap = self.whole_snap();
        let lost: Vec<Pos> = if st.insert {
            Vec::new()
        } else {
            self.cell_values(st.sheet)
                .map(|((r, c), _)| (st.sheet, r as i32 + 1, c as i32 + 1))
                .filter(|&p| st.map_pos(p).is_none())
                .collect()
        };
        let mut lost_readers = self.history.lost_readers.clone();
        if !lost.is_empty() {
            lost_readers.extend(self.model.affected_by(&lost).certain);
        }
        // 動かす前のシート（定数の置き直しと条件付き書式の縮めに使う。控えは詰めてあるので別に持つ）
        let old_ws = self.model.workbook.worksheet(st.sheet).ok().cloned();
        let sheets = self.model.workbook.worksheets.iter();
        let plain: Vec<Pos> = (0u32..)
            .zip(sheets)
            .flat_map(|(s, w)| {
                let cells = w.sheet_data.cells();
                cells
                    .filter(|c| matches!(*c.2, Cell::CellFormula { .. }))
                    .filter_map(move |(r, c, _)| st.map_pos((s, r, c)))
            })
            .collect();
        let model = &mut self.model;
        let r = catch_unwind(AssertUnwindSafe(|| {
            let (sh, a, n) = (st.sheet, st.at, st.count);
            if !st.insert {
                shrink_ranges(model, st)?;
            }
            let names = displace_names(model, st);
            match (st.cols, st.insert) {
                (false, true) => model.insert_rows(sh, a, n),
                (false, false) => model.delete_rows(sh, a, n),
                (true, true) => model.insert_columns(sh, a, n),
                (true, false) => model.delete_columns(sh, a, n),
            }?;
            if names {
                // 名前の定義の解釈は Model の中（pub(crate)）にあるので作り直す
                *model = Model::from_workbook(model.workbook.clone(), "en")?;
            }
            Ok::<(), String>(())
        }));
        let failed = match r {
            Ok(Ok(())) => None,
            Ok(Err(e)) if e.contains("array formula") => Some(format!(
                "配列数式の一部だけが動くため、この{what}は挿入・削除できません"
            )),
            Ok(Err(_)) => Some(format!("この{what}は挿入・削除できません")),
            Err(_) => Some(CALC_FAILED.to_string()),
        };
        if let Some(e) = failed {
            self.restore_structure(&snap)?;
            return Err(e);
        }
        for pos in plain {
            keep_plain(&mut self.model, pos);
        }
        // IronCalc はセルを入力の文字列で入れ直して動かすので、文字の "0012"・"TRUE"・"=A1" が数値・
        // 真偽値・数式に化ける。数式でないセルは控えの中身をそのまま行き先へ置き直す（文字列の番号は
        // 増えるだけなので控えの番号のまま使える）
        if let Some(old) = &old_ws {
            let consts: Vec<(Pos, Cell)> = old
                .sheet_data
                .cells()
                .filter(|(_, _, c)| {
                    !matches!(
                        &**c,
                        Cell::CellFormula { .. }
                            | Cell::ArrayFormula { .. }
                            | Cell::SpillCell { .. }
                    )
                })
                .filter_map(|(r, c, cell)| {
                    st.map_pos((st.sheet, r, c)).map(|p| (p, cell.into_owned()))
                })
                .collect();
            if let Ok(ws) = self.model.workbook.worksheet_mut(st.sheet) {
                for ((_, r, c), cell) in consts {
                    ws.sheet_data.set_cell(r, c, cell);
                }
            }
        }
        // IronCalc は挿入で押し出された行の書式・高さと列の範囲を最後の行・列で止めない
        if st.insert
            && let Ok(ws) = self.model.workbook.worksheet_mut(st.sheet)
        {
            if st.cols {
                ws.cols.retain(|c| c.min <= LAST_COL);
                for c in &mut ws.cols {
                    c.max = c.max.min(LAST_COL);
                }
            } else {
                ws.rows.retain(|r| r.r <= LAST_ROW);
            }
        }
        // フィルターの範囲・条件の列・隠した行も動かす（範囲が全部消えたら解除）
        if let Some(f) = self.history.filters.remove(&st.sheet)
            && let Some(f) = sort_filter::shift_filter(f, &st)
        {
            self.history.filters.insert(st.sheet, f);
        }
        // ほかのシートの条件付き書式と、全シートの入力規則の式（IronCalc は操作したシートの条件付き書式だけ動かす）
        if let Ok(mut d) = Displacer::new(&self.model) {
            self.map_rule_formulas(Some(st.sheet), |sh, f| {
                d.displace(f, (sh, 1, 1), st).ok().flatten()
            });
            // 操作したシートの開いた時の条件付き書式は IronCalc が動かさないので、ここで同じに動かす
            if let Some(list) = self.history.cf_open.get_mut(&sid) {
                for s in list
                    .iter_mut()
                    .flat_map(|c| cond::formulas_mut(&mut c.cf_rule))
                {
                    let (eq, body) = s.strip_prefix('=').map_or(("", s.as_str()), |b| ("=", b));
                    if let Ok(Some(n)) = d.displace(body, (st.sheet, 1, 1), st) {
                        *s = format!("{eq}{n}");
                    }
                }
            }
            self.shift_charts(&st, |f| d.displace(f, (0, 1, 1), st).ok().flatten());
        }
        self.shift_pivots(&st);
        let h = &mut self.history;
        for m in [&mut h.validations, &mut h.validations_open] {
            if let Some(list) = m.remove(&st.sheet) {
                let list = validation::shift_validations(list, &st);
                if !list.is_empty() {
                    m.insert(st.sheet, list);
                }
            }
        }
        if let Some(list) = h.cf_open.get_mut(&sid) {
            list.retain_mut(|cf| {
                crate::struct_save::shift_sqref(&cf.range, &st)
                    .map(|r| cf.range = r)
                    .is_some()
            });
        }
        // IronCalc は削除で端の消える条件付き書式の範囲を動かさないので、Excel と同じく縮める
        // （全部消えたら外す。保存の struct_save::shift_sqref と同じ形）
        if let (Ok(old), Ok(ws)) = (
            old_ws.as_ref().ok_or(()),
            self.model.workbook.worksheet_mut(st.sheet),
        ) && old.conditional_formatting.len() == ws.conditional_formatting.len()
        {
            let mut olds = old.conditional_formatting.iter();
            ws.conditional_formatting.retain_mut(|cf| {
                match olds
                    .next()
                    .and_then(|o| crate::struct_save::shift_sqref(&o.range, &st))
                {
                    Some(r) => {
                        cf.range = r;
                        true
                    }
                    None => false,
                }
            });
        }
        // 保存値を見せるセル・保存へ伝える変更箇所・開いた時のセルと書式も一緒に動かす
        // （消えた行・列のものは捨てる）
        let h = &mut self.history;
        self.frozen = std::mem::take(&mut self.frozen)
            .into_iter()
            .filter_map(|(p, v)| st.map_pos(p).map(|q| (q, v)))
            .collect();
        self.dirty = std::mem::take(&mut self.dirty)
            .into_iter()
            .filter_map(|p| st.map_pos(p))
            .collect();
        h.base = std::mem::take(&mut h.base)
            .into_iter()
            .filter_map(|(p, v)| st.map_pos(p).map(|q| (q, v)))
            .collect();
        h.fmt_cells = std::mem::take(&mut h.fmt_cells)
            .into_iter()
            .filter_map(|(p, v)| st.map_pos(p).map(|q| (q, v)))
            .collect();
        self.shift_wide(&st);
        self.shift_print(&st);
        if self.recalculate().is_err() {
            self.restore_structure(&snap)?;
            return Err(CALC_FAILED.to_string());
        }
        if cf_same && let Ok(ws) = self.model.workbook.worksheet(st.sheet) {
            let now = ws.conditional_formatting.clone();
            self.history.cf_open.insert(sid, now);
        }
        let h = &mut self.history;
        if filter_same {
            match h.filters.get(&st.sheet).cloned() {
                Some(f) => h.filters_open.insert(st.sheet, f),
                None => h.filters_open.remove(&st.sheet),
            };
        }
        if fmt_same && let Ok(k) = self.snap(st.sheet).map(|s| fmt_key(&s)) {
            self.history.fmt_sheets.insert(st.sheet, k);
        }
        self.history.structures.push(st);
        self.history.lost_readers = lost_readers
            .into_iter()
            .filter_map(|p| st.map_pos(p))
            .collect();
        Ok(snap)
    }

    fn whole_snap(&self) -> StructSnap {
        StructSnap {
            workbook: self.model.to_bytes(),
            frozen: self.frozen.clone(),
            dirty: self.dirty.clone(),
            base: self.history.base.clone(),
            fmt_cells: self.history.fmt_cells.clone(),
            fmt_sheets: self.history.fmt_sheets.clone(),
            layout_sheets: self.history.layout_sheets.clone(),
            prints: self.prints.clone(),
            charts: self.charts.clone(),
            charts_open: self.history.charts_open.clone(),
            sheet_open: self.history.sheet_open.clone(),
            pivots: self.pivots.clone(),
            pivots_open: self.history.pivots_open.clone(),
            structures: self.history.structures.clone(),
            lost_readers: self.history.lost_readers.clone(),
            cf_open: self.history.cf_open.clone(),
            sheet_changes: self.history.sheet_changes,
            filters: self.history.filters.clone(),
            validations: self.history.validations.clone(),
            panes_open: self.history.panes_open.clone(),
            filters_open: self.history.filters_open.clone(),
            validations_open: self.history.validations_open.clone(),
            wide: self.history.wide.clone(),
        }
    }

    /// 行・列の挿入削除の前の状態に戻す（再計算も）。戻せなければ以後の編集を断る。
    fn restore_structure(&mut self, snap: &StructSnap) -> Result<(), String> {
        let model = catch_unwind(AssertUnwindSafe(|| Model::from_bytes(&snap.workbook, "en")));
        let Ok(Ok(model)) = model else {
            self.history.broken = true;
            return Err(BROKEN.to_string());
        };
        self.model = model;
        self.restore_ppew(snap);
        if self.recalculate().is_err() {
            self.history.broken = true;
            return Err(BROKEN.to_string());
        }
        Ok(())
    }

    fn restore_ppew(&mut self, snap: &StructSnap) {
        self.frozen = snap.frozen.clone();
        self.dirty = snap.dirty.clone();
        self.history.base = snap.base.clone();
        self.history.fmt_cells = snap.fmt_cells.clone();
        self.history.fmt_sheets = snap.fmt_sheets.clone();
        self.history.layout_sheets = snap.layout_sheets.clone();
        self.prints = snap.prints.clone();
        self.charts = snap.charts.clone();
        self.history.charts_open = snap.charts_open.clone();
        self.history.sheet_open = snap.sheet_open.clone();
        self.pivots = snap.pivots.clone();
        self.history.pivots_open = snap.pivots_open.clone();
        self.history.structures = snap.structures.clone();
        self.history.lost_readers = snap.lost_readers.clone();
        self.history.cf_open = snap.cf_open.clone();
        self.history.sheet_changes = snap.sheet_changes;
        self.history.filters = snap.filters.clone();
        self.history.validations = snap.validations.clone();
        self.history.panes_open = snap.panes_open.clone();
        self.history.filters_open = snap.filters_open.clone();
        self.history.validations_open = snap.validations_open.clone();
        self.history.wide = snap.wide.clone();
    }

    /// 列の幅・行の高さ・非表示を変える。元に戻すはシートの控え（列・行の一覧）で入れ替える。
    fn run_layout(&mut self, edit: &Edit) -> Result<Done, String> {
        let (sheet, cols, first, last) = match *edit {
            Edit::SetColumnWidth {
                sheet, first, last, ..
            }
            | Edit::HideColumns {
                sheet, first, last, ..
            } => (sheet, true, first, last),
            Edit::SetRowHeight {
                sheet, first, last, ..
            }
            | Edit::HideRows {
                sheet, first, last, ..
            } => (sheet, false, first, last),
            _ => return Err("この操作はここでは扱えません".to_string()),
        };
        let what = if cols { "列" } else { "行" };
        let end = if cols { LAST_COL } else { LAST_ROW };
        if !(1 <= first && first <= last && last <= end) {
            return Err(format!("{what}の範囲が正しくありません"));
        }
        match *edit {
            Edit::SetColumnWidth { width, .. } if !(width > 0.0 && width <= COL_WIDTH_MAX) => {
                return Err(format!(
                    "列の幅は 0 より大きく {COL_WIDTH_MAX} 以下にしてください"
                ));
            }
            Edit::SetRowHeight { height, .. } if !(height > 0.0 && height <= ROW_HEIGHT_MAX) => {
                return Err(format!(
                    "行の高さは 0 より大きく {ROW_HEIGHT_MAX} 以下にしてください"
                ));
            }
            _ => {}
        }
        let snap = self.snap(sheet)?;
        let ws = self.model.workbook.worksheet_mut(sheet)?;
        match *edit {
            Edit::SetColumnWidth { width, .. } => edit_cols(&mut ws.cols, first, last, true, |c| {
                c.width = crate::style::width_to_file(width);
                c.custom_width = true;
            }),
            Edit::HideColumns { hidden, .. } => {
                edit_cols(&mut ws.cols, first, last, hidden, |c| c.hidden = hidden);
            }
            Edit::SetRowHeight { height, .. } => edit_rows(&mut ws.rows, first, last, true, |r| {
                r.height = height;
                r.custom_height = true;
            }),
            Edit::HideRows { hidden, .. } => {
                edit_rows(&mut ws.rows, first, last, hidden, |r| r.hidden = hidden);
            }
            _ => {}
        }
        self.history
            .layout_sheets
            .entry(sheet)
            .or_insert_with(|| layout_key(&snap.cols, &snap.rows));
        Ok((Vec::new(), Some((sheet, snap))))
    }

    /// 名前を変えない名前変更・同じ位置への並べ替え（履歴に積まない）。
    fn sheet_noop(&self, edit: &Edit) -> bool {
        let ws = &self.model.workbook.worksheets;
        match edit {
            Edit::RenameSheet { sheet, name } => {
                ws.get(*sheet as usize).is_some_and(|w| w.name == *name)
            }
            Edit::MoveSheet { sheet, to } => sheet == to && (*sheet as usize) < ws.len(),
            Edit::SetPrint { sheet, setup } => self.print_setup(*sheet) == *setup,
            Edit::SetPrecision { precision } => self.precision_noop(*precision),
            _ => false,
        }
    }

    /// Excel と同じシート名の決まりで確かめる。`except` は名前を変えるシート（自分とは重複しない）。
    fn check_sheet_name(&self, name: &str, except: Option<u32>) -> Result<(), String> {
        if name.is_empty() {
            return Err("シート名を入力してください".to_string());
        }
        if name.chars().count() > SHEET_NAME_MAX_CHARS {
            return Err(format!(
                "シート名は {SHEET_NAME_MAX_CHARS} 文字までにしてください"
            ));
        }
        if name.contains([':', '\\', '/', '?', '*', '[', ']']) {
            return Err("シート名に : \\ / ? * [ ] は使えません".to_string());
        }
        if name.starts_with('\'') || name.ends_with('\'') {
            return Err("シート名の先頭と末尾に ' は使えません".to_string());
        }
        if name.eq_ignore_ascii_case("History") {
            return Err("「History」はシート名に使えません".to_string());
        }
        let upper = name.to_uppercase();
        let dup = self
            .model
            .workbook
            .worksheets
            .iter()
            .enumerate()
            .any(|(i, w)| Some(i as u32) != except && w.name.to_uppercase() == upper);
        if dup {
            return Err("同じ名前のシートがあります".to_string());
        }
        Ok(())
    }

    /// 新しいシートの既定の名前（Excel と同じく Sheet＋空いている一番小さい番号）。
    fn new_sheet_name(&self) -> String {
        let used: BTreeSet<String> = self
            .model
            .workbook
            .worksheets
            .iter()
            .map(|w| w.name.to_uppercase())
            .collect();
        (1..)
            .map(|i| format!("Sheet{i}"))
            .find(|n| !used.contains(&n.to_uppercase()))
            .unwrap_or_default()
    }

    /// シートの追加・削除・名前変更・並べ替えを当てる。失敗したら（IronCalc が落ちても）控えから
    /// 戻し、何も変えない。
    fn run_sheet(&mut self, edit: &Edit) -> Result<StructSnap, String> {
        let n = self.model.workbook.worksheets.len() as u32;
        let no_sheet = || Err("シートが正しくありません".to_string());
        let name = match edit {
            Edit::AddSheet { at, name } => {
                if *at > n {
                    return Err("シートを足す位置が正しくありません".to_string());
                }
                match name {
                    Some(nm) => {
                        self.check_sheet_name(nm, None)?;
                        nm.clone()
                    }
                    None => self.new_sheet_name(),
                }
            }
            Edit::DeleteSheet { sheet } if *sheet < n => {
                if n == 1 {
                    return Err("最後の1枚のシートは削除できません".to_string());
                }
                String::new()
            }
            Edit::RenameSheet { sheet, name } if *sheet < n => {
                self.check_sheet_name(name, Some(*sheet))?;
                name.clone()
            }
            Edit::MoveSheet { sheet, to } if *sheet < n && *to < n => String::new(),
            Edit::DuplicateSheet { sheet } if *sheet < n => {
                self.check_duplicate(*sheet)?;
                self.copy_name(*sheet)
            }
            _ => return no_sheet(),
        };
        let copies = matches!(*edit, Edit::DuplicateSheet { sheet } if self.copies_objects(sheet));
        let snap = self.whole_snap();
        let ids: Vec<u32> = self.sheet_ids();
        let top = ids.iter().copied().max().unwrap_or(0);
        self.history.max_sheet_id = self.history.max_sheet_id.max(top);
        let new_id = self.history.max_sheet_id + 1;
        let old_name = match edit {
            Edit::RenameSheet { sheet, .. } | Edit::DeleteSheet { sheet } => {
                self.sheet_names().get(*sheet as usize).cloned()
            }
            _ => None,
        };
        // 開いた時からあるシートの名前は `sheet_save` が `stale` に入れる
        if let Edit::RenameSheet { sheet, .. } | Edit::DeleteSheet { sheet } = edit
            && ids
                .get(*sheet as usize)
                .is_some_and(|id| !self.history.cf_open.contains_key(id))
        {
            self.past_names.extend(old_name.clone());
        }
        let model = &mut self.model;
        let r = catch_unwind(AssertUnwindSafe(|| match *edit {
            Edit::AddSheet { at, .. } => model.insert_sheet(&name, at, Some(new_id)),
            Edit::DeleteSheet { sheet } => {
                ref_out_sheet(model, sheet)?;
                model.delete_sheet(sheet)
            }
            Edit::RenameSheet { sheet, .. } => model.rename_sheet_by_index(sheet, &name),
            Edit::MoveSheet { sheet, to } => model.move_sheet(sheet, to),
            Edit::DuplicateSheet { sheet } => {
                // IronCalc の複製は自分のシートを指す式を付け替える。名前・sheetId はこちらの決まりにし、
                // 写さないもの（コメント・リンク・条件付き書式・足された名前の定義）は落とす
                let names = model.workbook.defined_names.len();
                let (_, at) = model.duplicate_sheet(sheet)?;
                model.workbook.defined_names.truncate(names);
                let ws = model.workbook.worksheet_mut(at)?;
                ws.sheet_id = new_id;
                ws.comments.clear();
                ws.links.clear();
                ws.conditional_formatting.clear();
                model.rename_sheet_by_index(at, &name)
            }
            _ => Ok(()),
        }));
        let failed = match r {
            Ok(Ok(())) => None,
            Ok(Err(_)) => Some("このシートの操作はできません"),
            Err(_) => Some(CALC_FAILED),
        };
        if let Some(e) = failed {
            self.restore_structure(&snap)?;
            return Err(e.to_string());
        }
        let now = self.sheet_ids();
        let new_of_old: Vec<Option<u32>> = ids
            .iter()
            .map(|id| now.iter().position(|x| x == id).map(|i| i as u32))
            .collect();
        self.renumber_sheets(&new_of_old, now.len());
        if let Edit::DuplicateSheet { sheet } = *edit {
            let source = ids.get(sheet as usize).copied().unwrap_or(0);
            // 元に戻した後に同じ番号を使い回すと `dup_from` が別のシートに当たる
            self.history.max_sheet_id = new_id;
            self.history.dup_from.insert(new_id, source);
            self.copy_sheet_state(sheet);
            if copies {
                self.history.dup_objects.insert(new_id);
                self.copy_charts(sheet, sheet + 1);
            }
        }
        if let Some(old) = &old_name {
            // 消したシートは `name` が空で、`#REF!` になる
            let names = [(old.as_str(), name.as_str())];
            self.map_rule_formulas(None, |_, f| crate::sheet_save::rename_refs(f, &names));
        }
        if let Some(old) = old_name.filter(|_| !name.is_empty()) {
            // グラフの参照（c:f）は IronCalc の外なので、ここでシート名を追わせる
            for c in self.charts.iter_mut().flatten() {
                for r in &mut c.refs {
                    for f in [&mut r.name, &mut r.cat, &mut r.val, &mut r.x]
                        .into_iter()
                        .flatten()
                    {
                        if let Some(n) = crate::sheet_save::rename_in_ref(f, &old, &name) {
                            *f = n;
                        }
                    }
                }
            }
            self.rename_pivot_sources(&old, &name);
        }
        if self.recalculate().is_err() {
            self.restore_structure(&snap)?;
            return Err(CALC_FAILED.to_string());
        }
        self.history.sheet_changes += 1;
        Ok(snap)
    }

    /// 条件付き書式（`cf_except` のシートを除く）と入力規則の式に `f(シート, 式)` を当て、`Some` なら置き換える。
    /// 開いた時の控えにも同じに当てるので、利用者が変えていない規則は「変更なし」のまま。
    fn map_rule_formulas(
        &mut self,
        cf_except: Option<u32>,
        mut f: impl FnMut(u32, &str) -> Option<String>,
    ) {
        let ids = self.sheet_ids();
        let mut put = |sheet: u32, s: &mut String| {
            let (eq, body) = s.strip_prefix('=').map_or(("", s.as_str()), |b| ("=", b));
            if let Some(n) = f(sheet, body) {
                *s = format!("{eq}{n}");
            }
        };
        let h = &mut self.history;
        let now = self.model.workbook.worksheets.iter_mut();
        let lists = now
            .map(|w| (w.sheet_id, &mut w.conditional_formatting))
            .chain(h.cf_open.iter_mut().map(|(id, l)| (*id, l)));
        for (id, list) in lists {
            let sheet = ids.iter().position(|i| *i == id).map(|i| i as u32);
            let Some(sheet) = sheet.filter(|s| Some(*s) != cf_except) else {
                continue;
            };
            for s in list
                .iter_mut()
                .flat_map(|c| cond::formulas_mut(&mut c.cf_rule))
            {
                put(sheet, s);
            }
        }
        for (sheet, list) in h.validations.iter_mut().chain(&mut h.validations_open) {
            for v in list {
                // `=` の無い値は式ではない（直書きのリストなど）
                for s in [&mut v.value1, &mut v.value2] {
                    if s.starts_with('=') {
                        put(*sheet, s);
                    }
                }
            }
        }
    }

    fn sheet_ids(&self) -> Vec<u32> {
        let ws = &self.model.workbook.worksheets;
        ws.iter().map(|w| w.sheet_id).collect()
    }

    /// シートの並びが変わった後に、PPEW 側の控えのシート番号を付け直す。`new_of_old[i]` は元の
    /// i 番のシートの新しい番号（消えたら `None`）。`count` は今のシートの数。
    fn renumber_sheets(&mut self, new_of_old: &[Option<u32>], count: usize) {
        let m = |s: u32| new_of_old.get(s as usize).copied().flatten();
        let pos = |(s, r, c): Pos| m(s).map(|t| (t, r, c));
        let h = &mut self.history;
        self.frozen = std::mem::take(&mut self.frozen)
            .into_iter()
            .filter_map(|(p, v)| pos(p).map(|q| (q, v)))
            .collect();
        self.dirty = std::mem::take(&mut self.dirty)
            .into_iter()
            .filter_map(pos)
            .collect();
        h.base = std::mem::take(&mut h.base)
            .into_iter()
            .filter_map(|(p, v)| pos(p).map(|q| (q, v)))
            .collect();
        h.fmt_cells = std::mem::take(&mut h.fmt_cells)
            .into_iter()
            .filter_map(|(p, v)| pos(p).map(|q| (q, v)))
            .collect();
        h.fmt_sheets = std::mem::take(&mut h.fmt_sheets)
            .into_iter()
            .filter_map(|(s, v)| m(s).map(|t| (t, v)))
            .collect();
        h.lost_readers = std::mem::take(&mut h.lost_readers)
            .into_iter()
            .filter_map(pos)
            .collect();
        h.structures = std::mem::take(&mut h.structures)
            .into_iter()
            .filter_map(|st| m(st.sheet).map(|sheet| Structure { sheet, ..st }))
            .collect();
        h.layout_sheets = std::mem::take(&mut h.layout_sheets)
            .into_iter()
            .filter_map(|(s, v)| m(s).map(|t| (t, v)))
            .collect();
        h.filters = std::mem::take(&mut h.filters)
            .into_iter()
            .filter_map(|(s, v)| m(s).map(|t| (t, v)))
            .collect();
        h.validations = std::mem::take(&mut h.validations)
            .into_iter()
            .filter_map(|(s, v)| m(s).map(|t| (t, v)))
            .collect();
        h.filters_open = std::mem::take(&mut h.filters_open)
            .into_iter()
            .filter_map(|(s, v)| m(s).map(|t| (t, v)))
            .collect();
        h.validations_open = std::mem::take(&mut h.validations_open)
            .into_iter()
            .filter_map(|(s, v)| m(s).map(|t| (t, v)))
            .collect();
        h.panes_open = std::mem::take(&mut h.panes_open)
            .into_iter()
            .filter_map(|(s, v)| m(s).map(|t| (t, v)))
            .collect();
        let mut prints = vec![crate::print::PrintSetupInfo::default(); count];
        for (old, p) in std::mem::take(&mut self.prints).into_iter().enumerate() {
            if let Some(slot) = m(old as u32).and_then(|t| prints.get_mut(t as usize)) {
                *slot = p;
            }
        }
        self.prints = prints;
        let mut charts = vec![Vec::new(); count];
        for (old, c) in std::mem::take(&mut self.charts).into_iter().enumerate() {
            if let Some(slot) = m(old as u32).and_then(|t| charts.get_mut(t as usize)) {
                *slot = c;
            }
        }
        self.charts = charts;
        let open = self.history.charts_open.iter_mut();
        let by_sheet = self.history.sheet_open.values_mut();
        for c in self.charts.iter_mut().chain(open).chain(by_sheet).flatten() {
            if let Some(spec) = &mut c.spec {
                spec.data = spec.data.and_then(|(s, r)| m(s).map(|t| (t, r)));
            }
        }
        let mut pivots = vec![Vec::new(); count];
        for (old, p) in std::mem::take(&mut self.pivots).into_iter().enumerate() {
            if let Some(slot) = m(old as u32).and_then(|t| pivots.get_mut(t as usize)) {
                *slot = p;
            }
        }
        self.pivots = pivots;
        self.renumber_wide(|s| new_of_old.get(s as usize).copied().flatten());
    }

    /// 行・列の挿入削除を元に戻す。計算が落ちたら戻す前の状態のままで `Err`。
    fn undo_structure(&mut self, snap: &StructSnap) -> Result<(), String> {
        let model = catch_unwind(AssertUnwindSafe(|| Model::from_bytes(&snap.workbook, "en")));
        let Ok(Ok(model)) = model else {
            return Err(CALC_FAILED.to_string());
        };
        let old = std::mem::replace(&mut self.model, model);
        // 再計算は保存値を見せるセルを固定して走るので、そのセルも戻す先のものにしてから
        let old_frozen = std::mem::replace(&mut self.frozen, snap.frozen.clone());
        if self.recalculate().is_err() {
            // 戻す前のモデルは無傷なのでそのまま戻す
            self.model = old;
            self.frozen = old_frozen;
            return Err(CALC_FAILED.to_string());
        }
        self.restore_ppew(snap);
        Ok(())
    }

    /// 枠の固定（上の行数, 左の列数）。固定なし・無いシートは `(0, 0)`。もらったファイルの
    /// `<pane state="frozen">` も読む（IronCalc の読み込み。`sheetView` が1つのときだけ）。
    pub fn freeze_panes(&self, sheet: u32) -> (i32, i32) {
        let rows = self.model.get_frozen_rows_count(sheet).unwrap_or(0);
        let cols = self.model.get_frozen_columns_count(sheet).unwrap_or(0);
        (rows, cols)
    }

    fn run_freeze(&mut self, sheet: u32, rows: i32, cols: i32) -> Result<Done, String> {
        if !(0..LAST_ROW).contains(&rows) || !(0..LAST_COL).contains(&cols) {
            return Err("固定する行・列の数が正しくありません".to_string());
        }
        let snap = self.snap(sheet)?;
        if snap.panes == (rows, cols) {
            return Ok((Vec::new(), None));
        }
        let set = self
            .model
            .set_frozen_rows(sheet, rows)
            .and_then(|()| self.model.set_frozen_columns(sheet, cols));
        if set.is_err() {
            self.swap_snap(sheet, snap)?;
            return Err("枠を固定できませんでした".to_string());
        }
        self.history.panes_open.entry(sheet).or_insert(snap.panes);
        Ok((Vec::new(), Some((sheet, snap))))
    }

    /// 枠の固定が開いた時と違うシート（保存で `<sheetView>` の `<pane>` を書く）。
    pub(crate) fn freeze_changed_sheets(&self) -> Vec<u32> {
        let h = &self.history;
        h.panes_open
            .iter()
            .filter(|(sh, base)| self.freeze_panes(**sh) != **base)
            .map(|(sh, _)| *sh)
            .collect()
    }

    /// 行・列の挿入削除が当たったままか。
    pub(crate) fn structure_changed(&self) -> bool {
        !self.history.structures.is_empty()
    }

    /// 消した行・列のマスを読んでいた式。
    pub(crate) fn lost_readers(&self) -> impl Iterator<Item = Pos> + '_ {
        self.history.lost_readers.iter().copied()
    }

    /// 当てたままの行・列の挿入削除（当てた順）。
    pub(crate) fn structures(&self) -> &[Structure] {
        &self.history.structures
    }

    /// IronCalc の書き出しに入らない中身（グラフ・ピボット・入力規則・フィルター）があるか。
    pub(crate) fn has_extras(&self) -> bool {
        self.has_filters()
            || self.has_validations()
            || self.charts.iter().any(|c| !c.is_empty())
            || self.pivots.iter().any(|p| !p.is_empty())
            || self.prints.iter().any(|p| *p != Default::default())
            || self.chosen_precision() == Some(crate::Precision::ExactView)
    }

    /// `from`（シートの並びは同じ）の `has_extras` の中身を、開いた後に足したものとして写す。
    pub(crate) fn take_extras(&mut self, from: &Workbook) {
        self.swap_precision(from.chosen_precision());
        self.history.filters = from.history.filters.clone();
        self.history.validations = from.history.validations.clone();
        self.pivots = from.pivots.clone();
        self.prints = from.prints.clone();
        for p in &mut self.prints {
            if *p != Default::default() {
                p.page_edited = true;
                p.area_edited |= p.print_area.is_some();
            }
        }
        self.charts = from.charts.clone();
        for c in self.charts.iter_mut().flatten() {
            c.origin = None;
        }
    }

    /// オートフィルターがあるか（PPEW だけが持ち IronCalc は書かない）。
    pub(crate) fn has_filters(&self) -> bool {
        !self.history.filters.is_empty()
    }

    /// 入力規則があるか（同じく）。
    pub(crate) fn has_validations(&self) -> bool {
        self.history.validations.values().any(|v| !v.is_empty())
    }

    /// シートの追加・削除・名前変更・並べ替えが当たったままか（同じく）。
    pub(crate) fn sheets_changed(&self) -> bool {
        self.history.sheet_changes > 0
    }

    /// 列の幅・行の高さ・非表示が開いた時と違うシートの番号（保存で `<cols>`・`<row>` を書く）。
    pub(crate) fn layout_changed_sheets(&self) -> Vec<u32> {
        let ws = &self.model.workbook.worksheets;
        self.history
            .layout_sheets
            .iter()
            .filter(|(sh, base)| {
                // 控えは挿入削除で動かないので、挿入削除のあるシートは同じに見えても書く
                self.history.structures.iter().any(|st| st.sheet == **sh)
                    || ws
                        .get(**sh as usize)
                        .is_none_or(|w| layout_key(&w.cols, &w.rows) != **base)
            })
            .map(|(sh, _)| *sh)
            .collect()
    }

    /// 書式の操作で、列・行の書式か結合が開いた時と違うシート（保存で `<cols>`・`<row>`・`<mergeCells>` を書く）。
    pub(crate) fn format_changed_sheets(&self) -> Vec<u32> {
        self.history
            .fmt_sheets
            .iter()
            .filter(|(sh, base)| self.snap(**sh).map_or(true, |s| fmt_key(&s) != **base))
            .map(|(sh, _)| *sh)
            .collect()
    }

    /// セルの、開いた時の書式番号（書式の操作か入力で初めて触る前。触っていなければ `None`）。
    /// 保存で新しい書式を、元の書式の XML を写して作るのに使う。
    pub(crate) fn open_cell_style(&self, pos: Pos) -> Option<i32> {
        match self.history.fmt_cells.get(&pos) {
            Some(s) => Some(*s),
            None => self.history.base.get(&pos).map(style_of),
        }
    }

    /// `dirty` のうち、書式だけでなく中身も開いた時と違うセル。
    pub(crate) fn changed_inputs(&self) -> Vec<Pos> {
        let unstyled = |c: &Option<Cell>| {
            let mut c = c.clone();
            c.iter_mut().for_each(|c| c.set_style(0));
            // 書式だけの空のセルは、セルが無いのと同じ
            c.filter(|c| !matches!(c, Cell::EmptyCell { .. }))
        };
        let same = |p: &Pos| {
            let base = self.history.base.get(p);
            // 外部参照の取り直しは、式が同じまま値を変える
            !self.is_frozen(p.0, p.1, p.2)
                && base.is_some_and(|b| same_input(&unstyled(b), &unstyled(&slot_cell(self, *p))))
        };
        self.dirty.iter().filter(|p| !same(p)).copied().collect()
    }

    /// 開いた時は配列の式（かそのこぼれた先）だったセルを変えたか。
    pub(crate) fn array_edited(&self) -> bool {
        let array = |c: &Option<Cell>| {
            matches!(c, Some(Cell::ArrayFormula { .. } | Cell::SpillCell { .. }))
        };
        let mut dirty = self.dirty.iter();
        dirty.any(|p| self.history.base.get(p).is_some_and(array))
    }

    /// 列・行の、開いた時の書式番号（書式の操作で初めて触る前。`col` が真なら列 `at`、偽なら行 `at`）。
    pub(crate) fn open_line_style(&self, sheet: u32, col: bool, at: i32) -> Option<i32> {
        let (cols, rows, _) = self.history.fmt_sheets.get(&sheet)?;
        match col {
            true => cols.iter().find(|c| (c.0..=c.1).contains(&at)).map(|c| c.2),
            false => rows.iter().find(|r| r.0 == at).map(|r| r.1),
        }
    }

    /// 列 `min..=max` の、開いた時の書式番号（重なりなし。書式の無い列が混じれば `None` も）。
    pub(crate) fn open_col_styles(&self, sheet: u32, min: i32, max: i32) -> Vec<Option<i32>> {
        let mut out = vec![self.open_line_style(sheet, true, min)];
        if let Some((cols, _, _)) = self.history.fmt_sheets.get(&sheet) {
            // mutants: equivalent — `&&`→`||`: 重ならない列の端は下の min < at <= max で必ず外れる
            for &(a, b, _) in cols.iter().filter(|c| c.0 <= max && c.1 >= min) {
                for at in [a, b.saturating_add(1)]
                    .into_iter()
                    // mutants: equivalent — `min <`→`<=`: at == min は先頭に入れた min の書式と同じ（dedup で消える）
                    .filter(|&at| min < at && at <= max)
                {
                    out.push(self.open_line_style(sheet, true, at));
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// 計算の panic で前の状態に戻せず、編集を断っているか（保存も断る）。
    pub(crate) fn is_broken(&self) -> bool {
        self.history.broken
    }

    /// 試験用: 計算の panic で戻せなかった状態にする。
    #[cfg(test)]
    pub(crate) fn mark_broken(&mut self) {
        self.history.broken = true;
    }

    /// IronCalc が落ちた後に、`done` のセルを戻して計算し直す。計算し直しも落ちたら
    /// （依存セルの値が落ちた計算の途中のまま）以後の編集を断る印を付ける。
    fn revert(
        &mut self,
        done: Vec<(Pos, Slot)>,
        sheet: Option<(u32, SheetSnap)>,
    ) -> Result<(), String> {
        let mut r = self.rollback(done);
        if let Some((sh, s)) = sheet {
            r = r.and(self.swap_snap(sh, s).map(|_| ()));
        }
        if r.is_err() || self.recalculate().is_err() {
            self.history.broken = true;
            return Err(BROKEN.to_string());
        }
        Ok(())
    }

    fn check_broken(&self) -> Result<(), String> {
        if self.history.broken {
            return Err(BROKEN.to_string());
        }
        Ok(())
    }

    /// `run` の途中で変えたセルを逆順に戻す（再計算はしない）。
    fn rollback(&mut self, done: Vec<(Pos, Slot)>) -> Result<(), String> {
        for (pos, slot) in done.into_iter().rev() {
            self.restore(pos, slot)?;
        }
        Ok(())
    }

    /// セルの中身だけを変えた後の再計算。`slots` は変えたセルの前の中身。
    /// 配列（スピル）が絡むと周りのセルも変わるので、全部を計算する。
    fn recalculate_slots<'a>(
        &mut self,
        slots: impl Iterator<Item = &'a (Pos, Slot)>,
    ) -> Result<(), CalcPanicked> {
        let mut changed = Vec::new();
        for (pos, slot) in slots {
            if matches!(
                slot.cell,
                Some(Cell::ArrayFormula { .. } | Cell::SpillCell { .. })
            ) {
                return self.recalculate();
            }
            changed.push(*pos);
        }
        self.recalculate_changed(&changed)
    }

    fn slot(&self, (sheet, row, col): Pos) -> Result<Slot, String> {
        let ws = self.model.workbook.worksheet(sheet)?;
        Ok(Slot {
            cell: ws.cell(row, col).map(std::borrow::Cow::into_owned),
            frozen: self.frozen.get(&(sheet, row, col)).cloned(),
        })
    }

    /// セルを控えた中身に戻す（再計算は呼び出し側）。動的配列の数式なら、こぼれたセルを先に消す
    /// （IronCalc の undo_redo.rs の SetCellValue と同じ）。
    fn restore(&mut self, pos: Pos, slot: Slot) -> Result<(), String> {
        let (sheet, row, col) = pos;
        let ws = self.model.workbook.worksheet_mut(sheet)?;
        if let Some(Cell::ArrayFormula {
            kind: ArrayKind::Dynamic,
            r: (w, h),
            ..
        }) = ws.cell(row, col).as_deref().cloned()
        {
            let mut cleared = Vec::new();
            for r in row..row + h {
                for c in col..col + w {
                    let spilled = matches!(ws.cell(r, c).as_deref(),
                        Some(Cell::SpillCell { a, .. }) if *a == (row, col));
                    if spilled {
                        ws.cell_clear_contents(r, c)?;
                        cleared.push((r, c));
                    }
                }
            }
            // 範囲の書式の所にこぼれ先の空セル（書式なし）が残ると、範囲の書式が隠れる
            for (r, c) in cleared {
                let covered = self.wide_at(sheet, r, c).is_some();
                let ws = self.model.workbook.worksheet_mut(sheet)?;
                if covered && matches!(ws.cell(r, c).as_deref(), Some(Cell::EmptyCell { s: 0 })) {
                    ws.sheet_data.remove_cell(r, c);
                }
            }
        }
        let ws = self.model.workbook.worksheet_mut(sheet)?;
        match slot.cell {
            Some(c) => {
                ws.sheet_data.set_cell(row, col, c);
            }
            None => {
                ws.sheet_data.remove_cell(row, col);
            }
        }
        match slot.frozen {
            Some(f) => {
                self.frozen.insert(pos, f);
            }
            None => {
                self.frozen.remove(&pos);
            }
        }
        let now = slot_cell(self, pos);
        self.touched(pos, &now);
        Ok(())
    }

    /// 変更箇所を更新する。開いた時のセルと同じなら変更なし。
    fn touched(&mut self, pos: Pos, before: &Option<Cell>) {
        let base = self
            .history
            .base
            .entry(pos)
            .or_insert_with(|| before.clone())
            .clone();
        let now = slot_cell(self, pos);
        if same_input(&now, &base) {
            self.dirty.remove(&pos);
        } else {
            self.dirty.insert(pos);
        }
    }
}

/// 削除する行・列に端が掛かる範囲を、Excel と同じく残る側へ縮めておく。IronCalc は範囲の両端を
/// 別々にずらすので、`SUM(A1:A5)` の5行目を消すと `SUM(A1:#REF!)` になる（Excel は `SUM(A1:A4)`）。
/// 端を消える範囲のすぐ外へ寄せてから消せば、IronCalc のずらしで Excel と同じ位置になる。
fn shrink_ranges(model: &mut Model, st: Structure) -> Result<(), String> {
    rewrite_formulas(model, None, |row, column, node| {
        let base = if st.cols { column } else { row };
        walk_ranges(node, &mut |n| shrink_range(n, st, base))
    })
}

/// 消すシート `d` を指す参照を `#REF!` にする（他のシートの数式と名前の定義）。`d` だけに効く名前は
/// 消す（Excel と同じ）。IronCalc はシートを消しても数式にシート名を残すので、同じ名前のシートを
/// 足すと参照が生き返ってしまう（Excel は `#REF!` のまま）。
fn ref_out_sheet(model: &mut Model, d: u32) -> Result<(), String> {
    let mut hit = |n: &mut Node| {
        let on = matches!(n, Node::ReferenceKind { sheet_index, .. }
            | Node::RangeKind { sheet_index, .. } if *sheet_index == d);
        if on {
            *n = Node::ErrorKind(token::Error::REF);
        }
        on
    };
    rewrite_formulas(model, Some(d), |_, _, node| walk_ranges(node, &mut hit))?;
    let id = model.workbook.worksheet(d)?.sheet_id;
    rewrite_names(model, |node, ctx| {
        let mut node = node.clone();
        walk_ranges(&mut node, &mut hit).then(|| to_english_string(&node, ctx))
    });
    model
        .workbook
        .defined_names
        .retain(|dn| dn.sheet_id != Some(id));
    Ok(())
}

/// 全シート（`skip` のシートを除く）の数式セルの木に `f(行, 列, 木)` を当て、変えたものを入れ直す。
fn rewrite_formulas(
    model: &mut Model,
    skip: Option<u32>,
    mut edit: impl FnMut(i32, i32, &mut Node) -> bool,
) -> Result<(), String> {
    let mut changed = Vec::new();
    for (i, ws) in model.workbook.worksheets.iter().enumerate() {
        let sheet = i as u32;
        if Some(sheet) == skip {
            continue;
        }
        for (row, column, cell) in ws.sheet_data.cells() {
            let Cell::CellFormula { f, .. } = &*cell else {
                continue;
            };
            let Some((node, _)) = model
                .parsed_formulas
                .get(i)
                .and_then(|v| v.get(*f as usize))
            else {
                continue;
            };
            let mut node = Node::clone(node);
            if edit(row, column, &mut node) {
                let ctx = CellReferenceRC {
                    sheet: ws.get_name(),
                    row,
                    column,
                };
                changed.push((sheet, row, column, to_english_string(&node, &ctx)));
            }
        }
    }
    for (sheet, row, column, f) in changed {
        model.update_cell_with_formula(sheet, row, column, format!("={f}"))?;
        keep_plain(model, (sheet, row, column));
    }
    Ok(())
}

/// 普通の式だったセルを普通の式のままにする。IronCalc は式を入れ直すとき、名前や INDEX などを含む式を
/// 動的配列に変える。変わったままだと値がこぼれうるうえ、保存が計算し直した値を書かない。
fn keep_plain(model: &mut Model, (sheet, row, col): Pos) {
    let Ok(ws) = model.workbook.worksheet_mut(sheet) else {
        return;
    };
    let cell = ws.cell(row, col).map(std::borrow::Cow::into_owned);
    if let Some(Cell::ArrayFormula {
        f,
        s,
        v,
        kind: ArrayKind::Dynamic,
        r: (1, 1),
    }) = cell
    {
        ws.sheet_data
            .set_cell(row, col, Cell::CellFormula { f, s, v });
    }
}

/// 名前の定義（印刷範囲などを含む）の参照を動かす。IronCalc の行・列の挿入削除は名前の定義を
/// 動かさない（Excel は動かす）。変えたら true（呼び出し側が Model を作り直す）。
fn displace_names(model: &mut Model, st: Structure) -> bool {
    let (Ok(locale), Ok(language)) = (get_locale("en"), get_language("en")) else {
        return false;
    };
    let delta = if st.insert { st.count } else { -st.count };
    let disp = if st.cols {
        DisplaceData::Column {
            sheet: st.sheet,
            column: st.at,
            delta,
        }
    } else {
        DisplaceData::Row {
            sheet: st.sheet,
            row: st.at,
            delta,
        }
    };
    rewrite_names(model, |node, ctx| {
        let mut moved = node.clone();
        if !st.insert {
            walk_ranges(&mut moved, &mut |n| shrink_range(n, st, 1));
        }
        let f = to_string_displaced(&moved, ctx, &disp, locale, language);
        (f != to_english_string(node, ctx)).then_some(f)
    })
}

/// `Displacer::displace` が断った理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DisplaceError {
    /// IronCalc が読めない式。
    Unreadable,
    /// 数式の上限（`check_formula`）を超える式。IronCalc に渡すと深い入れ子でスタックを使い切る。
    TooComplex,
}

/// 保存で条件付き書式・入力規則・グラフの式を動かす器。構文解析の器（全シート名・名前・表の写し）は
/// 保存1回で1つを使い回す（式ごとに作ると「式の数×名前の数」を写す。SH-M5-5s26 M-3）。
pub(crate) struct Displacer {
    parser: Parser<'static>,
    sheets: Vec<String>,
    locale: &'static Locale,
    language: &'static Language,
}

impl Displacer {
    pub(crate) fn new(model: &Model) -> Result<Self, DisplaceError> {
        let (Ok(locale), Ok(language)) = (get_locale("en"), get_language("en")) else {
            return Err(DisplaceError::Unreadable);
        };
        let wb = &model.workbook;
        let sheets: Vec<String> = wb.worksheets.iter().map(|w| w.get_name()).collect();
        let parser = Parser::new(
            sheets.clone(),
            wb.get_defined_names_with_scope(),
            wb.tables.clone(),
            locale,
            language,
        );
        Ok(Self {
            parser,
            sheets,
            locale,
            language,
        })
    }

    /// 式の文字 `f`（先頭の `=` なし）を `sheet` の (`row`, `column`) にあるものとして読み、行・列の
    /// 挿入削除 `st` の分だけ動かす（`displace_names` と同じ形。削除は Excel と同じく範囲を縮める）。
    /// 変わらなければ `Ok(None)`。数式の上限を超える式は解析せずに `TooComplex`、IronCalc が読めない
    /// 式は `Unreadable`。
    pub(crate) fn displace(
        &mut self,
        f: &str,
        pos: Pos,
        st: Structure,
    ) -> Result<Option<String>, DisplaceError> {
        if check_formula(f, &SmlLimits::default()).is_err() {
            return Err(DisplaceError::TooComplex);
        }
        displace_with(self, f, pos, st).ok_or(DisplaceError::Unreadable)
    }
}

fn displace_with(
    d: &mut Displacer,
    f: &str,
    (sheet, row, column): Pos,
    st: Structure,
) -> Option<Option<String>> {
    let ctx = CellReferenceRC {
        sheet: d.sheets.get(sheet as usize)?.clone(),
        row,
        column,
    };
    let mut node = d.parser.parse(f, &ctx);
    if matches!(node, Node::ParseErrorKind { .. }) {
        return None;
    }
    let before = to_english_string(&node, &ctx);
    if !st.insert {
        let base = if st.cols { column } else { row };
        walk_ranges(&mut node, &mut |n| shrink_range(n, st, base));
    }
    let delta = if st.insert { st.count } else { -st.count };
    let disp = if st.cols {
        DisplaceData::Column {
            sheet: st.sheet,
            column: st.at,
            delta,
        }
    } else {
        DisplaceData::Row {
            sheet: st.sheet,
            row: st.at,
            delta,
        }
    };
    let after = to_string_displaced(&node, &ctx, &disp, d.locale, d.language);
    Some((after != before).then_some(after))
}

/// 名前の定義を1つずつ解釈して `f(木, 基準)` に渡し、`Some(式)` が返ったら置き換える。変えたら true。
fn rewrite_names(
    model: &mut Model,
    mut f: impl FnMut(&Node, &CellReferenceRC) -> Option<String>,
) -> bool {
    let wb = &model.workbook;
    let sheets: Vec<String> = wb.worksheets.iter().map(|w| w.get_name()).collect();
    let Some(first) = sheets.first().cloned() else {
        return false;
    };
    let mut parser =
        new_parser_english(sheets, wb.get_defined_names_with_scope(), wb.tables.clone());
    let ctx = CellReferenceRC {
        sheet: first,
        row: 1,
        column: 1,
    };
    let mut changed = false;
    for dn in &mut model.workbook.defined_names {
        let node = parser.parse(&dn.formula, &ctx);
        if matches!(node, Node::ParseErrorKind { .. }) {
            continue;
        }
        if let Some(new) = f(&node, &ctx) {
            dn.formula = new;
            changed = true;
        }
    }
    changed
}

/// 範囲の端が削除する行・列に掛かり、反対の端が残るなら、端を残る側へ寄せる。`base` は数式の
/// セルの行（列）で、相対参照の基準。
fn shrink_range(node: &mut Node, st: Structure, base: i32) -> bool {
    let Node::RangeKind {
        sheet_index,
        absolute_row1,
        absolute_column1,
        row1,
        column1,
        absolute_row2,
        absolute_column2,
        row2,
        column2,
        ..
    } = node
    else {
        return false;
    };
    if *sheet_index != st.sheet {
        return false;
    }
    let (abs1, p1, abs2, p2, last) = if st.cols {
        (
            *absolute_column1,
            column1,
            *absolute_column2,
            column2,
            LAST_COL,
        )
    } else {
        (*absolute_row1, row1, *absolute_row2, row2, LAST_ROW)
    };
    // 列全体・行全体（A:A）は IronCalc がずらさない
    if abs1 && abs2 && *p1 == 1 && *p2 == last {
        return false;
    }
    let x1 = if abs1 { *p1 } else { *p1 + base };
    let x2 = if abs2 { *p2 } else { *p2 + base };
    let (a, b) = (st.at, st.at + st.count - 1);
    if (a..=b).contains(&x1) && (a..=b).contains(&x2) {
        // 範囲が全部消える。IronCalc は `#REF!:#REF!`（#VALUE! になる）なので Excel と同じ `#REF!` に
        *node = Node::ErrorKind(token::Error::REF);
        return true;
    }
    // mutants: equivalent — `x2 > b`→`>=`: x2 == b なら両端とも消える範囲で、上で返している
    let (n1, n2) = if (a..=b).contains(&x1) && x2 > b {
        (b + 1, x2)
    // mutants: equivalent — `x1 < a`→`<=`: x1 == a なら両端とも消える範囲で、上で返している
    } else if (a..=b).contains(&x2) && x1 < a {
        (x1, a - 1)
    } else {
        return false;
    };
    *p1 = if abs1 { n1 } else { n1 - base };
    *p2 = if abs2 { n2 } else { n2 - base };
    true
}

/// 数式の木のすべての節に `f` を当てる。どれかが変えたら true。
pub(crate) fn walk_ranges(node: &mut Node, f: &mut impl FnMut(&mut Node) -> bool) -> bool {
    let mut changed = f(node);
    match node {
        Node::OpRangeKind { left, right }
        | Node::OpConcatenateKind { left, right }
        | Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right }
        | Node::CompareKind { left, right, .. } => {
            changed |= walk_ranges(left, f);
            changed |= walk_ranges(right, f);
        }
        Node::FunctionKind { args, .. } | Node::NamedFunctionKind { args, .. } => {
            for a in args {
                changed |= walk_ranges(a, f);
            }
        }
        Node::LambdaCallKind { lambda, args } => {
            changed |= walk_ranges(lambda, f);
            for a in args {
                changed |= walk_ranges(a, f);
            }
        }
        Node::LambdaDefKind { body, .. } => changed |= walk_ranges(body, f),
        Node::ImplicitIntersection { child, .. } | Node::SpillRangeOperator { child } => {
            changed |= walk_ranges(child, f);
        }
        Node::UnaryKind { right, .. } => changed |= walk_ranges(right, f),
        Node::BooleanKind(_)
        | Node::NumberKind(_)
        | Node::StringKind(_)
        | Node::ReferenceKind { .. }
        | Node::RangeKind { .. }
        | Node::WrongReferenceKind { .. }
        | Node::WrongRangeKind { .. }
        | Node::ArrayKind(_)
        | Node::DefinedNameKind(_)
        | Node::TableNameKind(_)
        | Node::NamedVariableKind { .. }
        | Node::ErrorKind(_)
        | Node::ParseErrorKind { .. }
        | Node::EmptyArgKind => {}
    }
    changed
}

/// 列 `first`〜`last` の設定に `f` を当てる（範囲をまたぐ列の設定は分ける）。`create` なら設定の
/// 無い列にも既定の設定を作って当てる。
fn edit_cols(cols: &mut Vec<Col>, first: i32, last: i32, create: bool, f: impl Fn(&mut Col)) {
    let gap = |min: i32, max: i32, out: &mut Vec<Col>| {
        if create {
            let mut c = Col {
                min,
                max,
                width: crate::style::DEFAULT_COL_WIDTH,
                custom_width: false,
                hidden: false,
                style: None,
            };
            f(&mut c);
            out.push(c);
        }
    };
    let mut src = std::mem::take(cols);
    src.sort_by_key(|c| c.min);
    let mut out = Vec::with_capacity(src.len() + 2);
    let mut next = first;
    for c in src {
        if c.max < first || c.min > last {
            out.push(c);
            continue;
        }
        let (a, b) = (c.min.max(first), c.max.min(last));
        if c.min < first {
            out.push(Col {
                max: first - 1,
                ..c.clone()
            });
        }
        if next < a {
            gap(next, a - 1, &mut out);
        }
        let mut mid = Col {
            min: a,
            max: b,
            ..c.clone()
        };
        f(&mut mid);
        out.push(mid);
        next = b + 1;
        if c.max > last {
            out.push(Col { min: last + 1, ..c });
        }
    }
    if next <= last {
        gap(next, last, &mut out);
    }
    out.sort_by_key(|c| c.min);
    *cols = out;
}

/// 行 `first`〜`last` の設定に `f` を当てる。`create` なら設定の無い行にも既定の設定を作る。
// shortcut: 全行（1,048,576 行）の高さ・非表示は行ごとに設定を作る（メモリが重い）。重ければ
// sheetFormatPr の既定の高さとして持つ。
fn edit_rows(rows: &mut Vec<Row>, first: i32, last: i32, create: bool, f: impl Fn(&mut Row)) {
    let mut seen = BTreeSet::new();
    for r in rows.iter_mut().filter(|r| (first..=last).contains(&r.r)) {
        f(r);
        seen.insert(r.r);
    }
    if create {
        for r in (first..=last).filter(|r| !seen.contains(r)) {
            let mut row = Row {
                r,
                height: DEFAULT_ROW_PT,
                custom_format: false,
                custom_height: false,
                s: 0,
                hidden: false,
            };
            f(&mut row);
            rows.push(row);
        }
    }
}

fn layout_key(cols: &[Col], rows: &[Row]) -> LayoutKey {
    let mut cs: Vec<&Col> = cols.iter().collect();
    cs.sort_by_key(|c| c.min);
    let mut ck: Vec<(i32, i32, Option<u64>, bool)> = Vec::new();
    for c in cs {
        let w = c.custom_width.then(|| c.width.to_bits());
        if w.is_none() && !c.hidden {
            continue;
        }
        match ck.last_mut() {
            Some(p) if p.1 + 1 == c.min && p.2 == w && p.3 == c.hidden => p.1 = c.max,
            _ => ck.push((c.min, c.max, w, c.hidden)),
        }
    }
    let mut rk: Vec<(i32, Option<u64>, bool)> = rows
        .iter()
        .filter(|r| r.custom_height || r.hidden)
        .map(|r| (r.r, r.custom_height.then(|| r.height.to_bits()), r.hidden))
        .collect();
    rk.sort_unstable();
    (ck, rk)
}

fn slot_cell(wb: &Workbook, (sheet, row, col): Pos) -> Option<Cell> {
    let ws = wb.model.workbook.worksheet(sheet).ok()?;
    ws.cell(row, col).map(std::borrow::Cow::into_owned)
}

fn fmt_key(s: &SheetSnap) -> FmtKey {
    // `Len`・`Tail` は結合の操作の控えだけで、その要点は run_format が今の一覧から作る
    let merged = match &s.merged {
        Merges::All(v) => v.as_slice(),
        Merges::Len(_) | Merges::Tail(_) => &[],
    };
    fmt_key_with(s, merged)
}

fn fmt_key_with(s: &SheetSnap, merged: &[MergedCell]) -> FmtKey {
    (
        s.cols
            .iter()
            .filter_map(|c| c.style.map(|st| (c.min, c.max, st)))
            .collect(),
        s.rows
            .iter()
            .filter(|r| r.custom_format)
            .map(|r| (r.r, r.s))
            .collect(),
        merged.to_vec(),
    )
}

fn style_of(c: &Option<Cell>) -> i32 {
    c.as_ref().map_or(0, Cell::get_style)
}

/// 書式の当て方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// 列の書式（下端が最終行で、上に外れる行が範囲の行より少ない）。
    Cols,
    /// 行の書式（右端が最終列で、左に外れる列が範囲の列より少ない）。
    Rows,
    /// セルを1つずつ。
    Cells,
}

fn fmt_mode((r0, c0, r1, c1): CellRange) -> Mode {
    if r1 == LAST_ROW && r0 - 1 <= r1 - r0 + 1 {
        Mode::Cols
    } else if c1 == LAST_COL && c0 - 1 <= c1 - c0 + 1 {
        Mode::Rows
    } else {
        Mode::Cells
    }
}

/// 控えを取る範囲（列・行の書式で変えるなら、固定するセルの分を広げる）。
fn scan_range(range: CellRange) -> CellRange {
    let (r0, c0, r1, c1) = range;
    match fmt_mode(range) {
        Mode::Cols => (1, c0, r1, c1),
        Mode::Rows => (r0, 1, r1, c1),
        Mode::Cells => range,
    }
}

/// セルの書式番号を、行の書式の表を毎回なめずに引く（IronCalc の get_cell_style_index と同じ順）。
struct StyleLookup {
    rows: BTreeMap<i32, i32>,
    cols: Vec<(i32, i32, i32)>,
}

impl StyleLookup {
    fn new(ws: &ironcalc::base::types::Worksheet) -> Self {
        StyleLookup {
            rows: ws
                .rows
                .iter()
                .filter(|r| r.custom_format)
                .map(|r| (r.r, r.s))
                .collect(),
            cols: ws
                .cols
                .iter()
                .filter_map(|c| c.style.map(|s| (c.min, c.max, s)))
                .collect(),
        }
    }

    fn index(&self, ws: &ironcalc::base::types::Worksheet, r: i32, c: i32) -> i32 {
        if let Some(cell) = ws.cell(r, c) {
            return cell.get_style();
        }
        if let Some(&s) = self.rows.get(&r) {
            return s;
        }
        self.cols
            .iter()
            .find(|&&(min, max, _)| (min..=max).contains(&c))
            .map_or(0, |x| x.2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PPEW 側の控え（IronCalc の部分を除く）。
    fn ppew_state(wb: &Workbook) -> String {
        let mut s = wb.whole_snap();
        s.workbook = Vec::new();
        format!("{s:?}")
    }

    #[test]
    fn structure_edit_undo_from_bytes_restores_whole_state() {
        let p = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/preserve_parts.xlsx"
        );
        let orig = std::fs::read(p).unwrap();
        let mut wb = crate::open_xlsx_bytes(&orig).unwrap();
        wb.set_input(0, 3, 1, "x").unwrap();
        wb.set_input(0, 6, 1, "=SUM(A1:A5)").unwrap();
        wb.set_input(1, 3, 1, "=Data!$A$1+Data!A5").unwrap();
        wb.apply(Edit::SetFormat {
            sheet: 0,
            range: (2, 1, 4, 2),
            change: crate::FormatChange {
                bold: Some(true),
                ..Default::default()
            },
        })
        .unwrap();
        wb.apply(Edit::SetColumnWidth {
            sheet: 0,
            first: 2,
            last: 2,
            width: 30.0,
        })
        .unwrap();
        let model = wb.model.workbook.clone();
        let ppew = ppew_state(&wb);
        let saved = crate::save_xlsx_preserving(&orig, &wb).unwrap();
        let edits = [
            Edit::InsertRows {
                sheet: 0,
                at: 2,
                count: 3,
            },
            // Other!A3 の参照が #REF! になる削除
            Edit::DeleteRows {
                sheet: 0,
                at: 1,
                count: 6,
            },
            Edit::InsertColumns {
                sheet: 0,
                at: 1,
                count: 2,
            },
            Edit::DeleteColumns {
                sheet: 1,
                at: 1,
                count: 1,
            },
            Edit::DeleteSheet { sheet: 1 },
        ];
        for e in &edits {
            wb.apply(e.clone()).unwrap();
        }
        assert_ne!(wb.model.workbook, model);
        for _ in &edits {
            wb.undo().unwrap().unwrap();
        }
        assert_eq!(wb.model.workbook, model);
        assert_eq!(ppew_state(&wb), ppew);
        assert_eq!(wb.cell_input(0, 3, 1), "x");
        assert_eq!(wb.cell_input(1, 3, 1), "=Data!$A$1+Data!A5");
        assert_eq!(crate::save_xlsx_preserving(&orig, &wb).unwrap(), saved);
        // 履歴いっぱい（200歩）の挿入も、200歩戻すと同じに戻る
        for _ in 0..UNDO_LIMIT {
            wb.apply(edits[0].clone()).unwrap();
        }
        for _ in 0..UNDO_LIMIT {
            wb.undo().unwrap().unwrap();
        }
        assert!(!wb.can_undo());
        assert_eq!(wb.model.workbook, model);
        assert_eq!(ppew_state(&wb), ppew);
    }

    /// SH-M5-5s26 M-2: 列全体の書式を 200 歩かけても、控えにリンク・条件付き書式・入力規則を写さない。
    /// 200 歩戻すとそれらも書式も元どおり。結合はリンクを動かすので控え、戻すとリンクが元の位置。
    #[test]
    fn struct_format_undo_does_not_copy_links_cf_dv() {
        let p = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/struct_save.xlsx"
        );
        let orig = std::fs::read(p).unwrap();
        let mut wb = crate::open_xlsx_bytes(&orig).unwrap();
        let ws = wb.model.workbook.worksheet_mut(0).unwrap();
        for r in 100..1_100 {
            ws.links.insert(
                (r, 9),
                Link::External {
                    target: "https://example.invalid/".to_string(),
                    tooltip: None,
                },
            );
        }
        let ws = wb.model.workbook.worksheet(0).unwrap();
        let (links, cf) = (ws.links.clone(), ws.conditional_formatting.clone());
        let dv = wb.validations(0).to_vec();
        assert_eq!((links.len(), cf.is_empty(), dv.len()), (1_001, false, 1));
        // 書式の表（styles）は戻しても足した分が残るので、シートだけ比べる
        let model = wb.model.workbook.worksheets.clone();
        for i in 0..UNDO_LIMIT {
            wb.apply(Edit::SetFormat {
                sheet: 0,
                range: (1, 2, LAST_ROW, 2),
                change: FormatChange {
                    bold: Some(i % 2 == 0),
                    ..Default::default()
                },
            })
            .unwrap();
        }
        let steps = &wb.history.undo;
        assert_eq!(steps.len(), UNDO_LIMIT);
        let held: Vec<_> = steps
            .iter()
            .filter_map(|s| s.sheet.as_ref())
            .map(|(_, s)| (s.links.is_some(), s.cf.is_some(), s.dv.is_some()))
            .collect();
        assert_eq!(held, vec![(false, false, false); UNDO_LIMIT]);
        for _ in 0..UNDO_LIMIT {
            wb.undo().unwrap().unwrap();
        }
        assert_eq!(wb.model.workbook.worksheets, model);
        assert_eq!(wb.validations(0), dv.as_slice());

        // 結合: 左上でないセルのリンクは左上へ動く。控えて戻す
        wb.apply(Edit::Merge {
            sheet: 0,
            range: (99, 9, 100, 9),
        })
        .unwrap();
        let s = wb
            .history
            .undo
            .back()
            .and_then(|s| s.sheet.as_ref())
            .unwrap();
        assert!(s.1.links.is_some() && s.1.cf.is_none() && s.1.dv.is_none());
        assert_ne!(wb.model.workbook.worksheet(0).unwrap().links, links);
        wb.undo().unwrap().unwrap();
        let ws = wb.model.workbook.worksheet(0).unwrap();
        assert_eq!((&ws.links, &ws.conditional_formatting), (&links, &cf));
        // 戻したものをやり直しても同じ（None のものは入れ替えない）
        wb.redo().unwrap().unwrap();
        wb.undo().unwrap().unwrap();
        assert_eq!(wb.model.workbook.worksheets, model);
    }

    fn fixture(name: &str) -> Workbook {
        let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        crate::open_xlsx_bytes(&std::fs::read(p).unwrap()).unwrap()
    }

    fn new_book() -> Workbook {
        crate::new_workbook().unwrap()
    }

    fn err(wb: &mut Workbook, e: Edit) -> Result<(), String> {
        wb.apply(e).map(|_| ())
    }

    fn col(min: i32, max: i32) -> Col {
        Col {
            min,
            max,
            width: 10.0,
            custom_width: true,
            hidden: false,
            style: None,
        }
    }

    fn bold() -> FormatChange {
        FormatChange {
            bold: Some(true),
            ..Default::default()
        }
    }

    #[test]
    fn fill_down_and_right_copy_the_first_line_or_the_one_before() {
        let paste = |from, to| Edit::Paste {
            from_sheet: 0,
            from,
            sheet: 0,
            to,
            kind: PasteKind::All,
            cut: false,
        };
        assert_eq!(
            Edit::fill_down(0, (2, 1, 4, 3)),
            paste((2, 1, 2, 3), (3, 1, 4, 3))
        );
        assert_eq!(
            Edit::fill_down(0, (3, 1, 3, 3)),
            paste((2, 1, 2, 3), (3, 1, 3, 3))
        );
        assert_eq!(
            Edit::fill_right(0, (1, 2, 3, 4)),
            paste((1, 2, 3, 2), (1, 3, 3, 4))
        );
        assert_eq!(
            Edit::fill_right(0, (1, 3, 2, 3)),
            paste((1, 2, 2, 2), (1, 3, 2, 3))
        );
    }

    #[test]
    fn fmt_mode_exact_and_one_over() {
        // 上に外れる行（h - 1）と範囲の行（LAST_ROW - h + 1）が同じなら列の書式
        let h = (LAST_ROW + 2) / 2;
        assert_eq!(fmt_mode((h, 1, LAST_ROW, 1)), Mode::Cols);
        assert_eq!(fmt_mode((h + 1, 1, LAST_ROW, 1)), Mode::Cells);
        let w = (LAST_COL + 2) / 2;
        assert_eq!(fmt_mode((1, w, 1, LAST_COL)), Mode::Rows);
        assert_eq!(fmt_mode((1, w + 1, 1, LAST_COL)), Mode::Cells);
    }

    #[test]
    fn layout_key_joins_only_adjacent_columns() {
        let w = Some(10f64.to_bits());
        let (ck, _) = layout_key(&[col(3, 4), col(1, 2)], &[]);
        assert_eq!(ck, vec![(1, 4, w, false)]);
        let (ck, _) = layout_key(&[col(1, 2), col(4, 5)], &[]);
        assert_eq!(ck, vec![(1, 2, w, false), (4, 5, w, false)]);
    }

    #[test]
    fn edit_cols_splits_at_both_ends() {
        let run = |cols: Vec<Col>| {
            let mut cols = cols;
            edit_cols(&mut cols, 2, 3, false, |c| c.hidden = true);
            cols.iter()
                .map(|c| (c.min, c.max, c.hidden))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            run(vec![col(1, 5)]),
            [(1, 1, false), (2, 3, true), (4, 5, false)]
        );
        assert_eq!(run(vec![col(2, 5)]), [(2, 3, true), (4, 5, false)]);
        // create でも、設定の左端ちょうどから始まるなら手前に空の隙間（min > max）を作らない
        let mut cols = vec![col(2, 5)];
        edit_cols(&mut cols, 2, 3, true, |c| c.hidden = true);
        let got: Vec<_> = cols.iter().map(|c| (c.min, c.max, c.hidden)).collect();
        assert_eq!(got, [(2, 3, true), (4, 5, false)]);
    }

    #[test]
    fn walk_ranges_reports_a_change_in_any_child() {
        let hit = || Box::new(Node::NumberKind(1.0));
        let miss = || Node::NumberKind(0.0);
        let mut cases = vec![
            Node::LambdaCallKind {
                lambda: hit(),
                args: vec![miss()],
            },
            Node::LambdaCallKind {
                lambda: Box::new(miss()),
                args: vec![*hit()],
            },
            Node::LambdaDefKind {
                parameters: Vec::new(),
                body: hit(),
            },
            Node::ImplicitIntersection {
                automatic: false,
                child: hit(),
            },
            Node::SpillRangeOperator { child: hit() },
            Node::UnaryKind {
                kind: token::OpUnary::Minus,
                right: hit(),
            },
        ];
        for n in &mut cases {
            let mut f = |n: &mut Node| matches!(n, Node::NumberKind(x) if *x == 1.0);
            assert!(walk_ranges(n, &mut f), "{n:?}");
        }
    }

    #[test]
    fn default_style_skips_column_and_row_styles() {
        let mut wb = fixture("calc_basic.xlsx");
        let style = |wb: &Workbook| {
            let look = StyleLookup::new(wb.model.workbook.worksheet(0).unwrap());
            wb.default_style(0, &look).unwrap()
        };
        let plain = wb.model.get_style_for_cell(0, 100, 100).unwrap();
        assert_ne!(plain, Style::default());
        // A 列の書式（と A1 のセルの書式）は使わない
        for range in [(1, 1, LAST_ROW, 1), (1, 1, 1, 1)] {
            wb.apply(Edit::SetFormat {
                sheet: 0,
                range,
                change: bold(),
            })
            .unwrap();
        }
        assert!(wb.model.get_style_for_cell(0, 4, 1).unwrap().font.b);
        assert_eq!(style(&wb), plain);
        let b = wb.model.get_cell_style_index(0, 4, 1).unwrap();
        let styled = |min, max| Col {
            style: Some(b),
            ..col(min, max)
        };
        // 重なる列の書式（A:C と B:E）の先の F 列
        wb.model.workbook.worksheet_mut(0).unwrap().cols = vec![styled(1, 3), styled(2, 5)];
        assert_eq!(style(&wb), plain);
        // 行の書式のある 4 行目は使わない
        wb.model.workbook.worksheet_mut(0).unwrap().cols = Vec::new();
        wb.apply(Edit::SetFormat {
            sheet: 0,
            range: (4, 1, 4, LAST_COL),
            change: bold(),
        })
        .unwrap();
        assert_eq!(style(&wb), plain);
        // 全部の列に書式があれば IronCalc の既定
        wb.model.workbook.worksheet_mut(0).unwrap().cols = vec![styled(1, LAST_COL)];
        assert_eq!(style(&wb), Style::default());
    }

    #[test]
    fn merge_keeps_frozen_value_of_the_top_left_cell() {
        let mut wb = fixture("calc_special.xlsx");
        assert_eq!(wb.external_ref_cells(), vec![(0, 4, 1)]);
        wb.apply(Edit::Merge {
            sheet: 0,
            range: (4, 1, 4, 2),
        })
        .unwrap();
        assert_eq!(wb.external_ref_cells(), vec![(0, 4, 1)]);
        assert_eq!(wb.value(0, 4, 1), Value::Number(42.0));
    }

    #[test]
    fn insert_rows_up_to_the_last_row_exact_and_one_over() {
        let ins = |count| Edit::InsertRows {
            sheet: 0,
            at: 1,
            count,
        };
        let book = || {
            let mut wb = new_book();
            wb.set_input(0, 1000, 1, "x").unwrap();
            wb
        };
        let mut wb = book();
        assert_eq!(err(&mut wb, ins(LAST_ROW - 1000)), Ok(()));
        assert_eq!(wb.cell_input(0, LAST_ROW, 1), "x");
        let mut wb = book();
        assert_eq!(
            err(&mut wb, ins(LAST_ROW - 999)),
            Err("最後の行まで中身があるため、これ以上行を挿入できません".to_string())
        );
        // 削除は最後の行の中身を見ない
        let mut wb = book();
        let del = Edit::DeleteRows {
            sheet: 0,
            at: 1,
            count: LAST_ROW - 999,
        };
        assert_eq!(err(&mut wb, del), Ok(()));
        assert_eq!(wb.sheet_dims(0), (0, 0));
    }

    #[test]
    fn structure_errors_name_array_formulas_only_for_them() {
        let mut wb = new_book();
        wb.model
            .set_user_array_formula(0, 2, 1, 1, 3, "=1")
            .unwrap();
        let ins = Edit::InsertRows {
            sheet: 0,
            at: 3,
            count: 1,
        };
        assert_eq!(
            err(&mut wb, ins),
            Err("配列数式の一部だけが動くため、この行は挿入・削除できません".to_string())
        );
        // 空のシートでも IronCalc は 1 行目を使用範囲と見て断る（配列数式ではない）
        let mut wb = new_book();
        let ins = Edit::InsertRows {
            sheet: 0,
            at: 1,
            count: LAST_ROW,
        };
        assert_eq!(
            err(&mut wb, ins),
            Err("この行は挿入・削除できません".to_string())
        );
    }

    #[test]
    fn structure_keeps_user_changed_filter_and_format_as_changed() {
        let mut wb = new_book();
        for r in 1..=3 {
            wb.set_input(0, r, 1, &r.to_string()).unwrap();
        }
        wb.apply(Edit::SetAutoFilter {
            sheet: 0,
            range: (1, 1, 3, 1),
        })
        .unwrap();
        wb.apply(Edit::Merge {
            sheet: 0,
            range: (5, 1, 5, 2),
        })
        .unwrap();
        assert_eq!(wb.filter_changed_sheets(), [0]);
        assert_eq!(wb.format_changed_sheets(), [0]);
        wb.apply(Edit::InsertRows {
            sheet: 0,
            at: 1,
            count: 1,
        })
        .unwrap();
        assert_eq!(wb.filter_changed_sheets(), [0]);
        assert_eq!(wb.format_changed_sheets(), [0]);
    }

    #[test]
    fn delete_rows_shrinks_and_drops_conditional_formats() {
        let mut wb = fixture("cond_basic.xlsx");
        let ranges = |wb: &Workbook| {
            let ws = wb.model.workbook.worksheet(0).unwrap();
            let mut v: Vec<String> = ws
                .conditional_formatting
                .iter()
                .map(|c| c.range.clone())
                .collect();
            v.sort();
            v
        };
        assert_eq!(ranges(&wb), ["A1:A4", "B1:B3", "C1:C3", "D1:D3"]);
        let del = |at, count| Edit::DeleteRows {
            sheet: 0,
            at,
            count,
        };
        wb.apply(del(4, 1)).unwrap();
        assert_eq!(ranges(&wb), ["A1:A3", "B1:B3", "C1:C3", "D1:D3"]);
        wb.apply(del(1, 3)).unwrap();
        assert_eq!(ranges(&wb), Vec::<String>::new());
    }

    #[test]
    fn sheet_ops_on_a_missing_sheet_are_refused() {
        let mut wb = new_book();
        let bad = Err("シートが正しくありません".to_string());
        for e in [
            Edit::MoveSheet { sheet: 1, to: 1 },
            Edit::DeleteSheet { sheet: 1 },
            Edit::RenameSheet {
                sheet: 1,
                name: "x".into(),
            },
            Edit::MoveSheet { sheet: 1, to: 0 },
            Edit::MoveSheet { sheet: 0, to: 1 },
        ] {
            assert_eq!(err(&mut wb, e.clone()), bad, "{e:?}");
        }
        assert_eq!(wb.sheet_names(), ["Sheet1"]);
    }

    #[test]
    fn freeze_counts_exact_and_one_over() {
        let mut wb = new_book();
        let f = |rows, cols| Edit::SetFreeze {
            sheet: 0,
            rows,
            cols,
        };
        let bad = Err("固定する行・列の数が正しくありません".to_string());
        assert_eq!(err(&mut wb, f(0, LAST_COL)), bad);
        assert_eq!(err(&mut wb, f(LAST_ROW, 0)), bad);
        assert_eq!(err(&mut wb, f(LAST_ROW - 1, LAST_COL - 1)), Ok(()));
        assert_eq!(wb.freeze_panes(0), (LAST_ROW - 1, LAST_COL - 1));
    }

    #[test]
    fn whole_applied_names_the_sheet_to_show() {
        let mut wb = new_book();
        for at in [1, 2] {
            wb.apply(Edit::AddSheet { at, name: None }).unwrap();
        }
        let a = wb.apply(Edit::AddSheet { at: 1, name: None }).unwrap();
        assert_eq!(a.structure, Some(1));
        // 戻すと足した位置の前のシート
        let a = wb.undo().unwrap().unwrap();
        assert_eq!(a.structure, Some(0));
        let a = wb.apply(Edit::DeleteSheet { sheet: 1 }).unwrap();
        assert_eq!(a.structure, Some(1));
        let a = wb
            .apply(Edit::RenameSheet {
                sheet: 1,
                name: "X".into(),
            })
            .unwrap();
        assert_eq!(a.structure, Some(1));

        // ピボットを新しいシートに作る
        let mut wb = fixture("pivot_basic.xlsx");
        let a = wb
            .apply(Edit::AddPivot {
                source_sheet: 0,
                source: (1, 1, 6, 4),
                dest: PivotDest::NewSheet { at: 1, name: None },
                rows: vec![AxisField::Field(0)],
                cols: vec![AxisField::Field(1)],
                pages: vec![],
                data: vec![DataField {
                    name: "合計 / Sales".into(),
                    field: 2,
                    subtotal: crate::pivot::Subtotal::Sum,
                }],
            })
            .unwrap();
        assert_eq!(a.structure, Some(1));
        let a = wb.undo().unwrap().unwrap();
        assert_eq!(a.structure, Some(0));
    }

    #[test]
    fn has_validations_ignores_empty_lists() {
        let mut wb = new_book();
        assert!(!wb.has_validations());
        wb.history.validations.insert(0, Vec::new());
        assert!(!wb.has_validations());
        assert!(fixture("validation.xlsx").has_validations());
    }

    #[test]
    fn open_line_and_col_styles_read_the_open_key() {
        let mut wb = new_book();
        wb.history.fmt_sheets.insert(
            0,
            (
                vec![(2, 3, 5), (4, 4, 8), (6, 6, 9)],
                vec![(4, 7)],
                Vec::new(),
            ),
        );
        assert_eq!(wb.open_line_style(0, true, 2), Some(5));
        assert_eq!(wb.open_line_style(0, true, 1), None);
        assert_eq!(wb.open_line_style(0, false, 4), Some(7));
        assert_eq!(wb.open_line_style(0, false, 2), None);
        assert_eq!(wb.open_line_style(1, true, 2), None);
        // 範囲の外（4 列目の 8）は入らない
        assert_eq!(wb.open_col_styles(0, 1, 3), vec![None, Some(5)]);
        assert_eq!(
            wb.open_col_styles(0, 1, 6),
            vec![None, Some(5), Some(8), Some(9)]
        );
    }

    #[test]
    fn restore_clears_the_spill_of_a_dynamic_array() {
        let mut wb = new_book();
        wb.set_input(0, 1, 1, "=SEQUENCE(3,3)").unwrap();
        assert_eq!(wb.cell_text(0, 3, 3), "9");
        wb.restore(
            (0, 1, 1),
            Slot {
                cell: None,
                frozen: None,
            },
        )
        .unwrap();
        // cell_clear_contents は書式の空セルを残すので、こぼれ（SpillCell）が残らないことを見る
        let ws = wb.model.workbook.worksheet(0).unwrap();
        let left: Vec<(i32, i32)> = (1..=3)
            .flat_map(|r| (1..=3).map(move |c| (r, c)))
            .filter(|&(r, c)| {
                matches!(
                    ws.cell(r, c).as_deref(),
                    Some(Cell::SpillCell { .. } | Cell::ArrayFormula { .. })
                )
            })
            .collect();
        assert_eq!(left, vec![]);
        assert_eq!(wb.cell_text(0, 3, 3), "");
    }

    #[test]
    fn delete_sheet_drops_only_its_local_names() {
        let mut wb = new_book();
        wb.apply(Edit::AddSheet {
            at: 1,
            name: Some("B".into()),
        })
        .unwrap();
        wb.model.new_defined_name("g", None, "Sheet1!$A$1").unwrap();
        wb.model.new_defined_name("loc", Some(1), "B!$A$1").unwrap();
        wb.apply(Edit::DeleteSheet { sheet: 1 }).unwrap();
        let names: Vec<&str> = wb
            .model
            .workbook
            .defined_names
            .iter()
            .map(|d| d.name.as_str())
            .collect();
        assert_eq!(names, ["g"]);
    }

    #[test]
    fn delete_rows_shrinks_defined_names() {
        let mut wb = new_book();
        wb.model
            .new_defined_name("rng", None, "Sheet1!$A$1:$A$5")
            .unwrap();
        wb.apply(Edit::DeleteRows {
            sheet: 0,
            at: 5,
            count: 1,
        })
        .unwrap();
        let f: Vec<&str> = wb
            .model
            .workbook
            .defined_names
            .iter()
            .map(|d| d.formula.as_str())
            .collect();
        assert_eq!(f, ["Sheet1!$A$1:$A$4"]);
    }

    #[test]
    fn displace_shrinks_ranges_like_excel() {
        let wb = new_book();
        let mut d = Displacer::new(&wb.model).unwrap();
        let del = |at| {
            Edit::DeleteRows {
                sheet: 0,
                at,
                count: 1,
            }
            .structure()
            .unwrap()
        };
        let cases = [
            ("SUM($A$1:A5)", 5, "SUM($A$1:A4)"),
            ("SUM($A$2:$A$5)", 5, "SUM($A$2:$A$4)"),
            ("SUM($A$1:$A$5)", 5, "SUM($A$1:$A$4)"),
            ("SUM($A$2:$A$1048576)", LAST_ROW, "SUM($A$2:$A$1048575)"),
        ];
        for (f, at, want) in cases {
            assert_eq!(
                d.displace(f, (0, 10, 2), del(at)),
                Ok(Some(want.to_string())),
                "{f}"
            );
        }
    }

    #[test]
    fn dates_and_times_are_values() {
        let y = chrono::Datelike::year(&chrono::Local::now());
        let day = |y, m, d| {
            let base = chrono::NaiveDate::from_ymd_opt(1899, 12, 30).unwrap();
            (chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap() - base).num_days() as f64
        };
        let mut wb = crate::new_workbook().unwrap();
        for (row, (text, value, shown)) in [
            ("12/2", day(y, 12, 2), "12月2日".to_string()),
            ("１２月４日", day(y, 12, 4), "12月4日".to_string()),
            ("2027年1月5日", day(2027, 1, 5), "2027年1月5日".to_string()),
            ("9:30", 9.5 / 24.0, "9:30".to_string()),
            ("２５：００", 25.0 / 24.0, "25:00".to_string()),
        ]
        .into_iter()
        .enumerate()
        {
            let r = row as i32 + 1;
            wb.set_input(0, r, 1, text).unwrap();
            assert_eq!(wb.value(0, r, 1), Value::Number(value), "{text}");
            assert_eq!(wb.cell_text(0, r, 1), shown, "{text}");
        }
        for (row, text) in ["2/30", "1-2", "9:75", "1/2/x", "月日"]
            .into_iter()
            .enumerate()
        {
            let r = row as i32 + 20;
            wb.set_input(0, r, 1, text).unwrap();
            assert_eq!(wb.value(0, r, 1), Value::Text(text.to_string()), "{text}");
        }
        // 数式バーは年も出す（打ち直しても年が変わらない）
        assert_eq!(wb.cell_input(0, 1, 1), format!("{y}/12/2"));
        // すでにある日付の形式は変えない
        wb.set_input(0, 30, 1, "2026/1/1").unwrap();
        wb.set_input(0, 30, 1, "12/2").unwrap();
        assert_eq!(wb.cell_text(0, 30, 1), format!("{y}/12/2"));
        // 種類が違えば変える
        wb.set_input(0, 30, 1, "9:30").unwrap();
        assert_eq!(wb.cell_text(0, 30, 1), "9:30");
    }

    #[test]
    fn date_times_and_eras_are_values() {
        let base = chrono::NaiveDate::from_ymd_opt(1899, 12, 30).unwrap();
        let day = (chrono::NaiveDate::from_ymd_opt(2026, 12, 29).unwrap() - base).num_days() as f64;
        let half_past_one = 13.5 / 24.0;
        let mut wb = crate::new_workbook().unwrap();
        for (row, (text, value)) in [
            ("2026/12/29 13:30", day + half_past_one),
            ("2026-12-29　１３：３０", day + half_past_one),
            ("1:30 PM", half_past_one),
            ("午後1:30", half_past_one),
            ("13時30分", half_past_one),
            ("令和8年12月29日", day),
            ("令和8年12月29日 13時30分", day + half_past_one),
        ]
        .into_iter()
        .enumerate()
        {
            let r = row as i32 + 1;
            wb.set_input(0, r, 1, text).unwrap();
            let Value::Number(n) = wb.value(0, r, 1) else {
                panic!("{text}");
            };
            assert!((n - value).abs() < 1e-9, "{text} {n}");
            // 数式バーの文字を打ち直しても同じ値
            let again = wb.cell_input(0, r, 1);
            wb.set_input(0, r, 1, &again).unwrap();
            assert_eq!(wb.value(0, r, 1), Value::Number(n), "{text} {again}");
        }
        for (row, text) in ["13:30 PM", "令和0年1月1日", "13時", "1 PM", "あam"]
            .into_iter()
            .enumerate()
        {
            let r = row as i32 + 20;
            wb.set_input(0, r, 1, text).unwrap();
            assert_eq!(wb.value(0, r, 1), Value::Text(text.to_string()), "{text}");
        }
    }

    #[test]
    fn csv_dates_are_values_and_save_as_written() {
        let y = chrono::Datelike::year(&chrono::Local::now());
        let text = "2026/1/5,2026-01-05,2026/13/1,9/9\r\n";
        let (mut wb, info) =
            crate::open_csv_bytes(text.as_bytes(), &crate::CsvOptions::default()).unwrap();
        assert!(matches!(wb.value(0, 1, 1), Value::Number(_)));
        assert!(matches!(wb.value(0, 1, 2), Value::Number(_)));
        assert!(matches!(wb.value(0, 1, 3), Value::Text(_)));
        assert_eq!(crate::save_csv(&wb, &info), text.as_bytes());
        // 打った日付・時刻もシリアル値で書かない
        wb.set_input(0, 1, 1, "12/2").unwrap();
        wb.set_input(0, 1, 2, "9:30").unwrap();
        let out = String::from_utf8(crate::save_csv(&wb, &info)).unwrap();
        assert!(out.starts_with(&format!("{y}/12/2,9:30,")), "{out}");
    }

    #[test]
    fn inserted_rows_take_the_format_above_and_save() {
        let mut wb = crate::new_workbook().unwrap();
        wb.set_input(0, 1, 1, "¥1,000").unwrap();
        wb.set_input(0, 2, 1, "¥2,000").unwrap();
        wb.apply(Edit::InsertRows {
            sheet: 0,
            at: 2,
            count: 2,
        })
        .unwrap();
        for r in [2, 3] {
            wb.set_input(0, r, 1, "5000").unwrap();
            assert_eq!(wb.cell_text(0, r, 1), "¥5,000");
        }
        assert_eq!(wb.cell_text(0, 4, 1), "¥2,000");
        let bytes = crate::save_xlsx_new(&wb).unwrap();
        let back = crate::open_bytes(&bytes).unwrap();
        assert_eq!(back.cell_text(0, 2, 1), "¥5,000");
        // 1回の「元に戻す」で挿入ごと戻る
        for _ in 0..3 {
            wb.undo().unwrap();
        }
        assert_eq!(wb.cell_text(0, 2, 1), "¥2,000");
        assert_eq!(wb.cell_text(0, 3, 1), "");
    }

    #[test]
    fn yen_and_triangle_are_numbers_shown_as_typed() {
        let mut wb = crate::new_workbook().unwrap();
        let typed = ["1200円", "１，２００円", "△500", "▲1,500円", "-3.5円"];
        for (i, text) in typed.iter().enumerate() {
            wb.set_input(0, i as i32 + 1, 1, text).unwrap();
        }
        let shown: Vec<_> = (1..=5).map(|r| wb.cell_text(0, r, 1)).collect();
        assert_eq!(shown, ["1200円", "1,200円", "△500", "▲1,500円", "-3.5円"]);
        wb.set_input(0, 6, 1, "=SUM(A1:A5)").unwrap();
        assert!(matches!(wb.value(0, 6, 1), crate::Value::Number(n) if n == 396.5));
        for (row, text) in ["円", "△", "約100円", "△-5", "5%円"].iter().enumerate() {
            wb.set_input(0, row as i32 + 10, 1, text).unwrap();
            assert_eq!(wb.cell_text(0, row as i32 + 10, 1), *text);
        }
        // CSV へは見た目のまま書き戻す
        assert_eq!(wb.date_field(0, 4, 1).as_deref(), Some("▲1,500円"));
    }

    #[test]
    fn japanese_input_becomes_numbers() {
        let mut wb = crate::new_workbook().unwrap();
        for (row, text) in ["￥2,000", "１２３４", "-¥1.5", "１丁目", "¥"]
            .into_iter()
            .enumerate()
        {
            wb.set_input(0, row as i32 + 1, 1, text).unwrap();
        }
        let shown: Vec<_> = (1..=5).map(|r| wb.cell_text(0, r, 1)).collect();
        assert_eq!(shown, ["¥2,000", "1234", "-¥1.50", "１丁目", "¥"]);
        assert_eq!(wb.value(0, 1, 1), crate::Value::Number(2000.0));
        wb.undo().unwrap();
    }
}

//! 検索と置換の欄（⌘F・⌘H。PLAN sheets M3-T06、AC-016）。GPUI に依存しない決まり。
//! 欄は右パネルの入力欄（`Field::FindText`・`FindWith`）を使い、文字はこの欄の状態に残す。
//! 照合・置換の操作そのものは ppew-sml（`find_next`・`replace_edit`・`replace_all_edit`）。

use ppew_sml::{Edit, FindOptions, LookIn};

use crate::format_panel::Field;
use crate::sheet_view::Book;

const NOT_FOUND: &str = "検索する文字が見つかりません";
const NO_QUERY: &str = "検索する文字を入れてください";
const NOTHING_TO_REPLACE: &str = "置換できるセルがありません";

/// 右パネルの検索と置換の欄の状態（閉じても文字と条件は残す。Excel と同じ）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FindPanel {
    pub open: bool,
    /// 置換の欄も出す（⌘H で開いた）。
    pub replace: bool,
    pub query: String,
    pub with: String,
    pub opts: FindOptions,
}

/// 切り替えられる条件。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindOpt {
    MatchCase,
    WholeCell,
    /// 値（表示の文字）を対象にする（切れば数式）。
    Values,
    WholeBook,
    ByColumns,
}

impl FindOpt {
    pub const ALL: [FindOpt; 5] = [
        FindOpt::MatchCase,
        FindOpt::WholeCell,
        FindOpt::Values,
        FindOpt::WholeBook,
        FindOpt::ByColumns,
    ];

    pub fn label(self) -> &'static str {
        match self {
            FindOpt::MatchCase => "大文字と小文字を区別",
            FindOpt::WholeCell => "セル全体が一致",
            FindOpt::Values => "値を対象（切ると数式）",
            FindOpt::WholeBook => "ブック全体",
            FindOpt::ByColumns => "列ごとに探す",
        }
    }
}

impl FindPanel {
    pub fn is_on(&self, o: FindOpt) -> bool {
        let p = &self.opts;
        match o {
            FindOpt::MatchCase => p.match_case,
            FindOpt::WholeCell => p.whole_cell,
            FindOpt::Values => p.look_in == LookIn::Values,
            FindOpt::WholeBook => p.whole_book,
            FindOpt::ByColumns => p.by_columns,
        }
    }

    pub fn toggle(&mut self, o: FindOpt) {
        let p = &mut self.opts;
        match o {
            FindOpt::MatchCase => p.match_case = !p.match_case,
            FindOpt::WholeCell => p.whole_cell = !p.whole_cell,
            FindOpt::Values => {
                p.look_in = match p.look_in {
                    LookIn::Formulas => LookIn::Values,
                    LookIn::Values => LookIn::Formulas,
                }
            }
            FindOpt::WholeBook => p.whole_book = !p.whole_book,
            FindOpt::ByColumns => p.by_columns = !p.by_columns,
        }
    }

    /// 置換を押せるか（Excel の置換は数式が対象。値だけで当たったセルは置換しない）。
    pub fn can_replace(&self) -> bool {
        self.opts.look_in == LookIn::Formulas
    }
}

/// ⌘F・⌘H（Windows は Ctrl）→ 欄を開く（`true` なら置換の欄も出す）。
pub fn open_key(key: &str, secondary: bool) -> Option<bool> {
    match key {
        "f" if secondary => Some(false),
        "h" if secondary => Some(true),
        _ => None,
    }
}

/// 検索の欄に打っているときのキー。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindKey {
    /// Enter で次へ、Shift+Enter で前へ。
    Step { forward: bool },
    /// Esc: 欄を閉じて表へ戻る。
    Close,
}

pub fn find_key(key: &str, shift: bool) -> Option<FindKey> {
    match key {
        "enter" => Some(FindKey::Step { forward: !shift }),
        "escape" => Some(FindKey::Close),
        _ => None,
    }
}

/// 1 始まりの (シート, 行, 列) → 0 始まり。表の外なら None。
fn to_cell((s, r, c): (u32, i32, i32)) -> Option<(usize, usize, usize)> {
    Some((
        s as usize,
        usize::try_from(r - 1).ok()?,
        usize::try_from(c - 1).ok()?,
    ))
}

impl Book {
    /// ⌘F・⌘H: 欄を開いて検索語の欄に打てるようにする。セルの編集は先に確定する（できなければ開かない）。
    /// 編集できない本（デモ）では開かない。開いたら true。
    pub fn open_find(&mut self, replace: bool) -> bool {
        if self.doc.is_none() {
            return false;
        }
        self.leave_field();
        if !self.commit_edit() {
            return false;
        }
        self.find.open = true;
        self.find.replace |= replace && !self.reader;
        self.open_field(Field::FindText);
        true
    }

    /// 欄を閉じる（打っていた文字は残す）。
    pub fn close_find(&mut self) {
        self.sync_find();
        if self.find_field_open() {
            self.field = None;
        }
        self.find.open = false;
    }

    fn find_field_open(&self) -> bool {
        self.field
            .as_ref()
            .is_some_and(|f| matches!(f.field, Field::FindText | Field::FindWith))
    }

    /// 打っている検索の欄の文字を欄の状態へ写す（欄は閉じない）。
    fn sync_find(&mut self) {
        if let Some(f) = self.field.as_ref().filter(|_| self.find_field_open()) {
            let text = f.input.committed();
            let field = f.field;
            self.set_find_text(field, text);
        }
    }

    pub(crate) fn set_find_text(&mut self, field: Field, text: String) {
        match field {
            Field::FindWith => self.find.with = text,
            _ => self.find.query = text,
        }
    }

    pub(crate) fn find_text(&self, field: Field) -> String {
        match field {
            Field::FindWith => self.find.with.clone(),
            _ => self.find.query.clone(),
        }
    }

    /// 検索の欄に打っているときのキー（Enter・Shift+Enter・Esc）。扱ったら true。変換中は IME に任せる。
    pub fn find_field_key(&mut self, key: &str, shift: bool, vp: (f32, f32)) -> bool {
        if !self.find_field_open() || self.field.as_ref().is_some_and(|f| f.input.is_composing()) {
            return false;
        }
        match find_key(key, shift) {
            Some(FindKey::Step { forward }) => {
                self.find_step(forward, vp);
            }
            Some(FindKey::Close) => self.close_find(),
            None => return false,
        }
        true
    }

    /// 次（`forward` が false なら前）に当たるセルを選び、見える所へスクロールする（別のシートなら
    /// そのシートへ）。見つからない・断られたら通知に出して false。
    pub fn find_step(&mut self, forward: bool, vp: (f32, f32)) -> bool {
        if !self.find_prepare() {
            return false;
        }
        let from = self.find_from();
        let Some(doc) = &mut self.doc else {
            return false;
        };
        if self.find.query.is_empty() {
            self.notice = Some(NO_QUERY.to_string());
            return false;
        }
        // 数式の中を探すと数式の木を文字にする（D-083）。
        let (query, opts) = (&self.find.query, &self.find.opts);
        match doc
            .read(|wb, _| wb.find_next(query, opts, from, forward))
            .and_then(|r| r)
        {
            Ok(Some(at)) => self.go_to_found(at, vp),
            Ok(None) => {
                self.notice = Some(NOT_FOUND.to_string());
                false
            }
            Err(msg) => {
                self.notice = Some(msg);
                false
            }
        }
    }

    /// 検索・置換の前に: 検索の欄の文字を写し、他の右パネルの欄は当てて閉じ、セルの編集は確定する
    /// （右パネルのボタンから来たとき。確定できなければ false で何もしない）。
    fn find_prepare(&mut self) -> bool {
        self.sync_find();
        if !self.find_field_open() {
            self.leave_field();
        }
        self.commit_edit()
    }

    /// 今の選択のセル（ppew-sml の 1 始まり）。
    fn find_from(&self) -> (u32, i32, i32) {
        let n = |v: usize| i32::try_from(v + 1).unwrap_or(i32::MAX);
        (self.active as u32, n(self.state.sel.0), n(self.state.sel.1))
    }

    fn go_to_found(&mut self, at: (u32, i32, i32), vp: (f32, f32)) -> bool {
        let Some((s, r, c)) = to_cell(at) else {
            return false;
        };
        if s >= self.sheets.len() {
            return false;
        }
        // 検索の欄を開いたまま切り替える（switch は欄を当てて閉じる）。前のシートの条件の欄は閉じる。
        if s != self.active {
            self.filter = None;
        }
        self.show_sheet(s);
        self.refresh_active();
        self.sel.collapse();
        let fz = self.panes();
        let src = &*self.sheets[self.active].1;
        self.state.select(r, c, src, vp, fz);
        self.state.sel == (r, c)
    }

    /// 置換（Excel と同じ）: 今のセルが当たれば置換してから次へ、当たらなければ次へ進むだけ。
    pub fn replace_one(&mut self, vp: (f32, f32)) -> bool {
        if self.reader || !self.find_prepare() {
            return false;
        }
        let at = self.find_from();
        let Some(doc) = &mut self.doc else {
            return false;
        };
        let f = &self.find;
        let edit = match doc
            .read(|wb, _| wb.replace_edit(&f.query, &f.with, &f.opts, at))
            .and_then(|r| r)
        {
            Ok(e) => e,
            Err(msg) => {
                self.notice = Some(msg);
                return false;
            }
        };
        // 絞り込みで隠れた行は置換しない（次を探すだけ）
        if let Some(edit) = edit.filter(|_| !self.is_filtered(at.0, at.1)) {
            let Some(doc) = &mut self.doc else {
                return false;
            };
            match doc.apply(edit) {
                Ok(a) => {
                    self.note_applied(&a);
                    self.changed(&a.warnings);
                }
                Err(msg) => {
                    self.notice = Some(msg);
                    return false;
                }
            }
        }
        self.find_step(true, vp)
    }

    /// すべて置換（1歩で元に戻す）。置換した件数を通知に出す。置換したら true。
    pub fn replace_all(&mut self) -> bool {
        if self.reader || !self.find_prepare() {
            return false;
        }
        let sheet = self.active as u32;
        let Some(doc) = &mut self.doc else {
            return false;
        };
        let f = &self.find;
        let (mut edit, mut n) = match doc
            .read(|wb, _| wb.replace_all_edit(&f.query, &f.with, &f.opts, sheet))
            .and_then(|r| r)
        {
            Ok(Some(done)) => done,
            Ok(None) => {
                self.notice = Some(NOTHING_TO_REPLACE.to_string());
                return false;
            }
            Err(msg) => {
                self.notice = Some(msg);
                return false;
            }
        };
        // 絞り込みで隠れた行は置換しない
        if let Edit::SetInputsInBook { cells } = &mut edit {
            cells.retain(|c| !self.is_filtered(c.0, c.1));
            n = cells.len();
        }
        if n == 0 {
            self.notice = Some(NOTHING_TO_REPLACE.to_string());
            return false;
        }
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.apply(edit) {
            Ok(a) => {
                self.note_applied(&a);
                self.changed(&a.warnings);
                self.notice = Some(format!("{n} 件を置換しました"));
                true
            }
            Err(msg) => {
                self.notice = Some(msg);
                false
            }
        }
    }

    /// 検索語があるか（打っている途中の文字も見る。次へ・置換を押せるか）。
    pub fn find_has_query(&self) -> bool {
        match self.field.as_ref().filter(|f| f.field == Field::FindText) {
            Some(f) => !f.input.text().is_empty(),
            None => !self.find.query.is_empty(),
        }
    }

    /// 条件を切り替える（打っている欄の文字は先に写す）。
    pub fn toggle_find_opt(&mut self, o: FindOpt) {
        self.sync_find();
        self.find.toggle(o);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::{CellSource, HDR_H, HDR_W};
    use crate::sheet_view::load;
    use std::path::Path;

    const VP: (f32, f32) = (HDR_W + 640.0, HDR_H + 200.0);

    fn book(name: &str) -> Book {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (grids, w, f, prints, doc) =
            load(&dir.join("../../tests/fixtures").join(name)).unwrap_or_else(|e| panic!("{e}"));
        let sheets = grids
            .into_iter()
            .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
            .collect();
        let mut b = Book::from_parts(sheets, &w, f, prints, Some(doc))
            .unwrap_or_else(|| panic!("開けるはず"));
        b.notice = None;
        b
    }

    fn put(b: &mut Book, sheet: usize, at: (usize, usize), text: &str) {
        assert!(b.switch(sheet));
        b.sel.collapse();
        b.state.sel = at;
        b.type_text(None, text);
        assert!(b.commit_edit());
    }

    fn input(b: &Book, sheet: u32, r: i32, c: i32) -> String {
        let doc = b.doc.as_ref().unwrap_or_else(|| panic!("本"));
        doc.wb.cell_input(sheet, r, c)
    }

    /// 検索の欄を開いて `q` を打つ。
    fn type_query(b: &mut Book, q: &str) {
        assert!(b.open_find(false));
        b.type_text(None, q);
    }

    #[test]
    fn find_replace_keys() {
        assert_eq!(open_key("f", true), Some(false));
        assert_eq!(open_key("h", true), Some(true));
        assert_eq!(open_key("f", false), None);
        assert_eq!(open_key("h", false), None);
        assert_eq!(open_key("g", true), None);
        assert_eq!(
            find_key("enter", false),
            Some(FindKey::Step { forward: true })
        );
        assert_eq!(
            find_key("enter", true),
            Some(FindKey::Step { forward: false })
        );
        assert_eq!(find_key("escape", false), Some(FindKey::Close));
        assert_eq!(find_key("a", false), None);
        assert_eq!(to_cell((1, 3, 4)), Some((1, 2, 3)));
        assert_eq!(to_cell((0, 0, 1)), None);
        assert_eq!(to_cell((0, 1, 0)), None);
    }

    #[test]
    fn find_replace_options_toggle() {
        let mut p = FindPanel::default();
        for o in FindOpt::ALL {
            assert!(!p.is_on(o), "{o:?} の既定は切");
            p.toggle(o);
            assert!(p.is_on(o), "{o:?}");
        }
        assert!(p.opts.match_case && p.opts.whole_cell && p.opts.whole_book && p.opts.by_columns);
        assert_eq!(p.opts.look_in, LookIn::Values);
        assert!(!p.can_replace());
        p.toggle(FindOpt::Values);
        assert!(p.can_replace());
        assert!(FindOpt::ALL.iter().all(|o| !o.label().is_empty()));
    }

    #[test]
    fn find_replace_open_takes_typing_and_keeps_text() {
        let mut b = book("print_setup.xlsx");
        assert!(b.open_find(true));
        assert!(b.find.open && b.find.replace);
        b.type_text(None, "abc");
        assert_eq!(b.state.sel, (0, 0));
        assert!(b.edit.is_none(), "打った文字でセルの編集を始めない");
        // Esc: 閉じて表へ。文字は残る。
        assert!(b.find_field_key("escape", false, VP));
        assert!(!b.find.open);
        assert_eq!(b.field, None);
        assert_eq!(b.find.query, "abc");
        // 開き直すと前の文字が入っている。
        assert!(b.open_find(false));
        assert!(b.find.replace, "置換の欄は出したまま");
        assert_eq!(b.active_input().map(|i| i.text()), Some("abc"));
        // 検索の欄でないキーは扱わない。
        assert!(!b.find_field_key("a", false, VP));
        b.field = None;
        assert!(!b.find_field_key("enter", false, VP), "欄に打っていない");
    }

    #[test]
    fn find_replace_has_query_sees_typing() {
        let mut b = book("print_setup.xlsx");
        assert!(!b.find_has_query());
        assert!(b.open_find(false));
        assert!(!b.find_has_query());
        b.type_text(None, "a");
        assert!(b.find_has_query(), "打っている途中");
        assert_eq!(b.find.query, "");
        b.close_find();
        assert!(b.find_has_query());
        b.find.query.clear();
        assert!(!b.find_has_query());
    }

    #[test]
    fn find_replace_demo_book_cannot_open() {
        let mut b = Book::new(vec![(
            "S".into(),
            Box::new(crate::grid::DemoSource::new(10, 10)) as Box<dyn CellSource>,
        )]);
        assert!(!b.open_find(false));
        assert!(!b.find.open);
        assert!(!b.find_step(true, VP));
        assert!(!b.replace_one(VP));
        assert!(!b.replace_all());
    }

    #[test]
    fn find_replace_next_prev_and_other_sheet() {
        let mut b = book("print_setup.xlsx");
        assert!(b.sheets.len() >= 2);
        put(&mut b, 0, (1, 1), "xyz");
        put(&mut b, 0, (40, 2), "XYZ");
        put(&mut b, 1, (3, 0), "xyz");
        assert!(b.switch(0));
        b.state.sel = (0, 0);
        type_query(&mut b, "xyz");
        assert!(b.find_field_key("enter", false, VP));
        assert_eq!((b.active, b.state.sel), (0, (1, 1)));
        assert!(b.find_field_key("enter", false, VP));
        assert_eq!((b.active, b.state.sel), (0, (40, 2)));
        // 見える所へスクロール（行 41 の下端が窓の下端に合う）。
        let ra = b.src().row_axis();
        assert_eq!(b.state.scroll.1, ra.start(41) - (VP.1 - HDR_H));
        assert!(b.field.is_some(), "欄は開いたまま");
        // 端で最初に戻る。
        assert!(b.find_field_key("enter", false, VP));
        assert_eq!(b.state.sel, (1, 1));
        // Shift+Enter で前へ（端で最後へ）。
        assert!(b.find_field_key("enter", true, VP));
        assert_eq!(b.state.sel, (40, 2));
        // 大文字と小文字を区別すると XYZ は当たらない。
        b.toggle_find_opt(FindOpt::MatchCase);
        assert!(b.find_step(true, VP));
        assert_eq!(b.state.sel, (1, 1));
        assert!(b.find_step(true, VP));
        assert_eq!(b.state.sel, (1, 1), "今のセルしか当たらない");
        // ブック全体: 別のシートへ移り、欄は開いたまま。
        b.toggle_find_opt(FindOpt::WholeBook);
        assert!(b.find_step(true, VP));
        assert_eq!((b.active, b.state.sel), (1, (3, 0)));
        assert!(b.find.open && b.field.is_some());
        assert_eq!(b.notice, None);
    }

    #[test]
    fn find_replace_buttons_commit_edit_and_other_fields_first() {
        let mut b = book("print_setup.xlsx");
        assert!(b.sheets.len() >= 2);
        put(&mut b, 1, (2, 2), "xyz");
        assert!(b.switch(0));
        b.find.query = "xyz".into();
        b.find.opts.whole_book = true;
        // セルの編集中に「次へ」: 確定してから動く。
        b.state.sel = (0, 0);
        b.type_text(None, "typed");
        assert!(b.edit.is_some());
        b.filter = Some(crate::sort_filter::FilterPanel::new(
            0,
            1,
            (Vec::new(), false),
            None,
        ));
        assert!(b.find_step(true, VP));
        assert!(b.edit.is_none());
        assert_eq!(input(&b, 0, 1, 1), "typed");
        assert_eq!((b.active, b.state.sel), (1, (2, 2)));
        assert_eq!(b.filter, None, "前のシートの条件の欄は閉じる");
        // 書式の欄を開いたまま「次へ」: 元の選択に当ててから動く。
        b.state.sel = (5, 5);
        b.open_field(Field::FontSize);
        b.field = b.field.take().map(|f| crate::format_panel::PanelField {
            input: ppew_ui::line_input::LineInput::new("20"),
            ..f
        });
        assert!(b.find_step(true, VP));
        assert_eq!(b.field, None);
        let doc = b.doc.as_ref().unwrap_or_else(|| panic!("本"));
        assert_eq!(doc.wb.cell_style(1, 5, 5).size, 20.0);
        // 確定できない編集なら動かない。
        b.state.sel = (0, 0);
        let deep = format!("={}1{}", "(".repeat(70), ")".repeat(70));
        b.type_text(None, &deep);
        assert!(!b.find_step(true, VP));
        assert!(!b.replace_one(VP));
        assert!(!b.replace_all());
        assert!(b.edit.is_some(), "打った文字を失わない");
    }

    #[test]
    fn find_replace_not_found_and_empty_query_notice() {
        let mut b = book("print_setup.xlsx");
        assert!(b.open_find(false));
        assert!(!b.find_step(true, VP));
        assert_eq!(b.notice.as_deref(), Some(NO_QUERY));
        b.type_text(None, "見つからない文字");
        assert!(!b.find_step(true, VP));
        assert_eq!(b.notice.as_deref(), Some(NOT_FOUND));
        assert_eq!(b.state.sel, (0, 0));
        // 長すぎる検索語は ppew-sml の文言のまま。
        b.find.query = "a".repeat(256);
        b.field = None;
        assert!(!b.find_step(true, VP));
        assert_eq!(b.notice.as_deref(), Some("検索する文字は 255 文字までです"));
    }

    #[test]
    fn find_replace_one_then_next_and_undo() {
        let mut b = book("print_setup.xlsx");
        put(&mut b, 0, (0, 1), "cat");
        put(&mut b, 0, (2, 1), "a cat");
        b.state.sel = (0, 0);
        assert!(b.open_find(true));
        b.type_text(None, "cat");
        b.open_field(Field::FindWith); // 検索語は欄の状態に残る
        b.type_text(None, "dog");
        assert_eq!(b.find.query, "cat");
        // 今のセル (A1) は当たらない: 置換せず次へ。
        assert!(b.replace_one(VP));
        assert_eq!(b.state.sel, (0, 1));
        assert_eq!(input(&b, 0, 1, 2), "cat");
        // 当たる: 置換して次へ。
        assert!(b.replace_one(VP));
        assert_eq!(input(&b, 0, 1, 2), "dog");
        assert_eq!(b.state.sel, (2, 1));
        assert_eq!(b.src().value(0, 1), "dog", "表示も作り直す");
        // 元に戻せる。
        b.field = None;
        b.undo_redo(false, VP);
        assert_eq!(input(&b, 0, 1, 2), "cat");
    }

    #[test]
    fn find_replace_all_counts_and_undoes_in_one_step() {
        let mut b = book("print_setup.xlsx");
        put(&mut b, 0, (0, 1), "cat");
        put(&mut b, 0, (5, 2), "cats");
        put(&mut b, 1, (0, 0), "cat");
        assert!(b.switch(0));
        b.find.query = "cat".into();
        b.find.with = "dog".into();
        assert!(b.replace_all());
        assert_eq!(b.notice.as_deref(), Some("2 件を置換しました"));
        assert_eq!(input(&b, 0, 1, 2), "dog");
        assert_eq!(input(&b, 0, 6, 3), "dogs");
        assert_eq!(input(&b, 1, 1, 1), "cat", "シートだけ");
        assert_eq!(b.src().value(5, 2), "dogs");
        b.undo_redo(false, VP);
        assert_eq!(input(&b, 0, 1, 2), "cat");
        assert_eq!(input(&b, 0, 6, 3), "cats");
        // ブック全体。
        b.find.opts.whole_book = true;
        assert!(b.replace_all());
        assert_eq!(b.notice.as_deref(), Some("3 件を置換しました"));
        assert_eq!(input(&b, 1, 1, 1), "dog");
        // 何も無い。
        b.find.query = "zzz".into();
        assert!(!b.replace_all());
        assert_eq!(b.notice.as_deref(), Some(NOTHING_TO_REPLACE));
        // 断られた文言はそのまま。
        b.find.with = "a".repeat(256);
        b.find.query = "dog".into();
        assert!(!b.replace_all());
        assert_eq!(b.notice.as_deref(), Some("置換後の文字は 255 文字までです"));
        assert!(!b.replace_one(VP));
        assert_eq!(b.notice.as_deref(), Some("置換後の文字は 255 文字までです"));
    }
}

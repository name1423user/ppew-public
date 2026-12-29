//! シートタブの操作（追加・削除・名前変更・並べ替え）の決まり。GPUI に依存しない。
//! main.rs はタブのクリックの回数・ドラッグの元と先・ボタンを渡すだけ。

use ppew_sml::{Edit, SheetVisibility, Workbook};
use ppew_ui::line_input::LineInput;

use crate::format_panel::{Field, PanelField};
use crate::sheet_view::Book;

/// 本の `n` 枚のシートが非表示か（Hidden・VeryHidden）。
pub(crate) fn hidden_of(wb: &Workbook, n: usize) -> Vec<bool> {
    (0..n as u32)
        .map(|i| {
            wb.sheet_visibility(i)
                .is_some_and(|v| v != SheetVisibility::Visible)
        })
        .collect()
}

/// シート `i` をタブに出すか。全部が非表示の壊れたファイルは全部を出す（タブが無くならないよう）。
pub(crate) fn is_shown(hidden: &[bool], i: usize) -> bool {
    !hidden.get(i).copied().unwrap_or(false) || hidden.iter().all(|&h| h)
}

/// `i` から右へ、無ければ左へ探した最初の見えるシート（`n` 枚に収める）。
pub(crate) fn nearest_shown(hidden: &[bool], n: usize, i: usize) -> usize {
    let i = i.min(n.saturating_sub(1));
    (i..n)
        .chain((0..i).rev())
        .find(|&j| is_shown(hidden, j))
        .unwrap_or(i)
}

/// `i` の右（`right`）・左の隣の見えるシート（非表示は飛ばす）。端なら None。
pub(crate) fn shown_neighbor(hidden: &[bool], n: usize, i: usize, right: bool) -> Option<usize> {
    if right {
        (i + 1..n).find(|&j| is_shown(hidden, j))
    } else {
        (0..i.min(n)).rev().find(|&j| is_shown(hidden, j))
    }
}

/// タブの色の上の文字色: 地の色と既定の文字色・背景色のうち、コントラストの高い方（ダークテーマ）。
pub(crate) fn tab_text_on(color: u32) -> u32 {
    use crate::render_format::contrast;
    use crate::theme::{BACKGROUND_HEX, TEXT_HEX};
    if contrast(TEXT_HEX, color) >= contrast(BACKGROUND_HEX, color) {
        TEXT_HEX
    } else {
        BACKGROUND_HEX
    }
}

/// タブの文字の大きさ（main.rs の text_sm）と、1 枚のタブに出す名前の最大幅（px）。
pub(crate) const TAB_TEXT_PX: f32 = 14.0;
pub(crate) const TAB_NAME_MAX_W: f32 = 180.0;

/// タブに出す名前: 幅 `max_w` に収まらなければ収まるところで切って「…」を付ける
/// （幅は render_format::text_width の見積り。ファイルからは 255 バイトまで来る。全文は名前の欄で見る）。
pub(crate) fn tab_label(name: &str, max_w: f32) -> std::borrow::Cow<'_, str> {
    use crate::render_format::text_width;
    if text_width(name, TAB_TEXT_PX) <= max_w {
        return name.into();
    }
    let room = max_w - text_width("…", TAB_TEXT_PX);
    let mut w = 0.0;
    let mut end = 0;
    for (i, ch) in name.char_indices() {
        w += text_width(ch.encode_utf8(&mut [0; 4]), TAB_TEXT_PX);
        if w > room {
            break;
        }
        end = i + ch.len_utf8();
    }
    format!("{}…", &name[..end]).into()
}

impl Book {
    /// シートの操作を当てる。断られたら ppew-sml の文言をそのまま通知に出して false。
    /// 当てたらシートタブと控えを作り直す。名前が同じ・同じ位置（何も変わらない）は何もしない。
    pub(crate) fn apply_sheet_op(&mut self, edit: Edit) -> bool {
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.apply(edit) {
            Ok(a) => {
                self.note_applied(&a);
                if a.sheets {
                    self.sheets_changed(a.structure, &a.warnings);
                }
                true
            }
            Err(msg) => {
                self.notice = Some(msg);
                false
            }
        }
    }

    /// 操作の前に: 右パネルの欄・名前の入力を当て、セルの編集を確定する（シートの番号がずれるため）。
    fn settle_for_sheet_op(&mut self) -> bool {
        if !self.can_edit_sheets() {
            return false;
        }
        self.leave_field();
        self.commit_edit()
    }

    /// 編集できる本か（シートの追加・名前変更・並べ替え）。
    pub fn can_edit_sheets(&self) -> bool {
        self.doc.is_some() && !self.reader
    }

    /// 見えるシートの数。
    fn shown_count(&self) -> usize {
        (0..self.sheets.len())
            .filter(|&i| is_shown(&self.hidden, i))
            .count()
    }

    /// 削除できるか（最後の1枚・見える最後の1枚は消せない。Excel と同じ）。
    pub fn can_delete_sheet(&self) -> bool {
        self.can_edit_sheets() && self.shown_count() > 1
    }

    /// 表示中のシートの右に新しいシートを足して出す（名前は Sheet＋空いている番号）。
    pub fn add_sheet(&mut self) -> bool {
        if !self.settle_for_sheet_op() {
            return false;
        }
        let at = (self.active + 1).min(self.sheets.len());
        self.apply_sheet_op(Edit::AddSheet {
            at: at as u32,
            name: None,
        })
    }

    /// 表示中のシートを右隣に複製して出す。写らないものがあれば通知に出す。
    pub fn duplicate_sheet(&mut self) -> bool {
        if !self.settle_for_sheet_op() {
            return false;
        }
        let sheet = self.active as u32;
        let lost = self
            .doc
            .as_ref()
            .map_or_else(Vec::new, |d| d.wb.duplicate_losses(sheet));
        if !self.apply_sheet_op(Edit::DuplicateSheet { sheet }) {
            return false;
        }
        if !lost.is_empty() {
            self.notice = Some(format!(
                "シートを複製しました。次のものは写していません: {}",
                lost.join("、")
            ));
        }
        true
    }

    /// 削除の前に確かめるか: 中身のあるシート（値・式・書式・図・グラフ・コメントなど）。
    /// 入力中の文字は先に確定して中身に数える。
    pub(crate) fn delete_sheet_asks(&mut self) -> bool {
        if !self.can_delete_sheet() || !self.settle_for_sheet_op() {
            return false;
        }
        let sheet = self.active as u32;
        let Some(wb) = self.doc.as_ref().map(|d| &d.wb) else {
            return false;
        };
        wb.sheet_dims(sheet) != (0, 0)
            || !wb.chart_anchors(sheet).is_empty()
            || !wb.pivots(sheet).is_empty()
            || !wb.duplicate_losses(sheet).is_empty()
            || !wb.validations(sheet).is_empty()
            || !wb.cond_formats(sheet).is_empty()
            || wb.auto_filter(sheet).is_some()
            // コメントを見られる公開の口はこれだけ
            || wb
                .preflight()
                .iter()
                .any(|f| f.sheet == self.active && f.message.ends_with("コメントがあります"))
    }

    /// 表示中のシートを削除する（1歩で元に戻せる）。最後の1枚は ppew-sml が断り、文言を通知に出す。
    pub fn delete_sheet(&mut self) -> bool {
        if !self.settle_for_sheet_op() {
            return false;
        }
        // 最後の1枚は ppew-sml の文言に任せる。非表示が残るときは見える最後の1枚を守る。
        if self.sheets.len() > 1 && self.shown_count() < 2 {
            self.notice = Some("見えているシートが1枚だけのため削除できません".into());
            return false;
        }
        self.apply_sheet_op(Edit::DeleteSheet {
            sheet: self.active as u32,
        })
    }

    /// タブ `from` を `to` の位置へ落とした（ドラッグで並べ替え）。同じ位置なら何もしない。
    pub fn drop_tab(&mut self, from: usize, to: usize) -> bool {
        if from == to || !self.settle_for_sheet_op() {
            return false;
        }
        self.apply_sheet_op(Edit::MoveSheet {
            sheet: from as u32,
            to: to as u32,
        })
    }

    /// 表示中のシートの左（`right` が false）・右の見える隣（非表示は飛ばす）。
    fn move_target(&self, right: bool) -> Option<usize> {
        shown_neighbor(&self.hidden, self.sheets.len(), self.active, right)
    }

    /// 表示中のシートを左・右の隣へ動かせるか（編集できる本で、見えるタブの端でない）。
    pub fn can_move_sheet(&self, right: bool) -> bool {
        self.can_edit_sheets() && self.move_target(right).is_some()
    }

    /// 表示中のシートを左・右の見える隣の位置へ動かす（コマンド検索）。端では何もしない。
    pub fn move_sheet(&mut self, right: bool) -> bool {
        match self.move_target(right) {
            Some(to) if self.can_edit_sheets() => self.drop_tab(self.active, to),
            _ => false,
        }
    }

    /// 名前を変えているタブ（表示中のシート）。
    pub fn renaming_tab(&self) -> Option<usize> {
        self.field
            .as_ref()
            .filter(|f| f.field == Field::SheetName)
            .map(|_| self.active)
    }

    /// タブを押した: 1回目で切り替え、ダブルクリックで名前の入力を開く（編集できる本だけ）。
    pub fn click_tab(&mut self, i: usize, clicks: usize) {
        if self.renaming_tab() == Some(i) {
            return;
        }
        if !self.switch(i) || clicks < 2 || self.active != i || !self.settle_for_sheet_op() {
            return;
        }
        // 数式の参照を選びに来ていた: 確定で元のシートへ戻ったので名前の入力は開かない。
        if self.active != i {
            return;
        }
        let name = self.sheets[i].0.clone();
        self.field = Some(PanelField {
            field: Field::SheetName,
            input: LineInput::new(name.clone()),
            orig: name,
        });
    }

    /// 名前の入力を当てる（`commit_field` から）。断られたら文言を通知に出して false（欄は開いたまま）。
    pub(crate) fn rename_active(&mut self, name: String) -> bool {
        self.apply_sheet_op(Edit::RenameSheet {
            sheet: self.active as u32,
            name,
        })
    }
}

#[cfg(test)]
mod structure_edit_sheets {
    use super::*;
    use crate::grid::CellSource;
    use crate::sheet_view::load;
    use std::path::Path;

    const VP: (f32, f32) = (800.0, 600.0);

    fn book() -> Book {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (grids, w, f, prints, doc) = load(&dir.join("../../tests/fixtures/calc_basic.xlsx"))
            .unwrap_or_else(|e| panic!("{e}"));
        let sheets = grids
            .into_iter()
            .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
            .collect();
        Book::from_parts(sheets, &w, f, prints, Some(doc)).unwrap_or_else(|| panic!("開けるはず"))
    }

    fn names(b: &Book) -> Vec<String> {
        b.sheets.iter().map(|s| s.0.clone()).collect()
    }

    /// シートタブ・印刷設定・控え・ブックの数がそろい、表示中の番号が収まっている。
    fn check(b: &Book) {
        let wb = &b.doc.as_ref().unwrap_or_else(|| panic!("doc")).wb;
        assert_eq!(names(b), wb.sheet_names());
        assert_eq!(b.prints.len(), b.sheets.len());
        assert!(b.active < b.sheets.len());
        // 表示中の写しは作り直してある（仮の空の写しではない）。
        let (r, c) = wb.sheet_dims(b.active as u32);
        assert!(b.src().rows() >= r.max(0) as usize && b.src().cols() >= c.max(0) as usize);
    }

    fn undo(b: &mut Book, redo: bool) {
        b.undo_redo(redo, VP);
        check(b);
    }

    #[test]
    fn structure_edit_sheet_tab_label_cuts_long_names() {
        use crate::render_format::text_width;
        let fits = |l: &str| text_width(l, TAB_TEXT_PX) <= TAB_NAME_MAX_W;
        // 短い名前・ちょうど収まる幅は切らない。1 文字超えると 9 字＋「…」で 140 に収まる。
        assert_eq!(tab_label("Sheet1", TAB_NAME_MAX_W), "Sheet1");
        let exact = "あ".repeat(10);
        assert_eq!(tab_label(&exact, 140.0), exact);
        let over = "あ".repeat(11);
        assert_eq!(tab_label(&over, 140.0), format!("{}…", "あ".repeat(9)));
        // ファイルから来る 255 バイトの名前（ASCII 255 字・漢字 85 字）。
        for name in ["a".repeat(255), "漢".repeat(85)] {
            assert_eq!(name.len(), 255);
            let l = tab_label(&name, TAB_NAME_MAX_W);
            assert!(l.ends_with('…') && fits(&l), "{l}");
            let kept = l.trim_end_matches('…');
            assert!(name.starts_with(kept) && !kept.is_empty());
            // 1 文字足すと溢れる＝収まるだけ詰めてある。
            let next = name[kept.len()..].chars().next().map(String::from);
            assert!(!fits(&format!("{kept}{}…", next.unwrap_or_default())));
        }
        assert_eq!(
            tab_label(&"漢".repeat(85), TAB_NAME_MAX_W),
            format!("{}…", "漢".repeat(11))
        );
        // 1 文字も入らない幅でも落ちずに「…」だけ。
        assert_eq!(tab_label("漢字", 5.0), "…");
    }

    /// 長い名前でも、名前の欄（変更）には全文が入る（タブで切った字ではない）。
    #[test]
    fn structure_edit_sheet_rename_field_has_full_long_name() {
        for long in ["a".repeat(255), "漢".repeat(85)] {
            let mut b = book();
            b.sheets[0].0 = long.clone();
            b.notice = None;
            b.click_tab(0, 2);
            let f = b.field.as_ref().map(|f| f.input.text().to_string());
            assert_eq!(f.as_deref(), Some(long.as_str()));
            // 変えずに確定: 31 字の上限で断られず、何もせずに閉じる。
            b.commit_field();
            assert!(b.field.is_none() && b.notice.is_none(), "{:?}", b.notice);
        }
    }

    #[test]
    fn structure_edit_sheet_add_undo_redo() {
        let mut b = book();
        let before = names(&b);
        let n = before.len();
        assert!(b.add_sheet());
        check(&b);
        assert_eq!(b.sheets.len(), n + 1);
        assert_eq!(b.active, 1, "表示中の右に足して出す");
        assert!(b.is_blank());
        undo(&mut b, false);
        assert_eq!(names(&b), before);
        // 戻ったシートの写しは作り直してある（仮の空の写しではない）。
        assert_eq!(b.active, 0);
        assert_eq!(b.src().input(1, 0), "=A1+B1");
        undo(&mut b, true);
        assert_eq!(b.sheets.len(), n + 1);
        assert_eq!(b.active, 1);
    }

    #[test]
    fn structure_edit_sheet_delete_last_and_refuse_only_one() {
        let mut b = book();
        assert!(b.add_sheet());
        assert!(b.add_sheet());
        let n = b.sheets.len();
        // 一番右を表示して消す: 表示中の番号を収める。
        assert!(b.switch(n - 1));
        b.state.sel = (5, 5);
        assert!(b.delete_sheet());
        check(&b);
        assert_eq!(b.sheets.len(), n - 1);
        assert_eq!(b.active, n - 2);
        assert_eq!(b.state.sel, (0, 0), "別のシートになったら選択を初めに");
        undo(&mut b, false);
        assert_eq!(b.sheets.len(), n);
        assert_eq!(b.active, n - 1);
        // 1枚になるまで消し、最後の1枚は断って文言を出す。
        while b.can_delete_sheet() {
            assert!(b.delete_sheet());
            check(&b);
        }
        assert_eq!(b.sheets.len(), 1);
        b.notice = None;
        assert!(!b.delete_sheet());
        assert_eq!(
            b.notice.as_deref(),
            Some("最後の1枚のシートは削除できません")
        );
        check(&b);
    }

    #[test]
    fn structure_edit_sheet_rename_by_double_click() {
        let mut b = book();
        assert!(b.add_sheet());
        let old = b.sheets[0].0.clone();
        b.click_tab(0, 1);
        assert_eq!(b.active, 0);
        assert_eq!(b.renaming_tab(), None, "1回目は切り替えだけ");
        b.state.sel = (3, 2);
        b.click_tab(0, 2);
        assert_eq!(b.renaming_tab(), Some(0));
        assert_eq!(
            b.active_input().map(|i| i.text().to_string()),
            Some(old.clone())
        );
        // 打った文字・IME は名前の欄へ（セルの編集を始めない）。
        assert!(b.field_key("end", false));
        b.type_text(None, "_");
        b.mark_text(None, "けい");
        assert!(b.edit.is_none());
        b.type_text(None, "経費");
        assert!(b.field_key("enter", false));
        check(&b);
        assert_eq!(b.sheets[0].0, format!("{old}_経費"));
        assert_eq!(b.renaming_tab(), None);
        assert_eq!(b.state.sel, (3, 2), "名前の変更は見た位置を保つ");
        undo(&mut b, false);
        assert_eq!(b.sheets[0].0, old);
        assert_eq!(b.state.sel, (3, 2));
    }

    #[test]
    fn structure_edit_sheet_rename_refused_keeps_field_and_escape_cancels() {
        let mut b = book();
        let n0 = b.sheets.len();
        assert!(b.add_sheet());
        let other = b.sheets[1].0.clone();
        b.click_tab(0, 2);
        while b.active_input().is_some_and(|i| !i.text().is_empty()) {
            assert!(b.field_key("backspace", false));
        }
        b.type_text(None, &other);
        assert!(b.field_key("enter", false));
        assert_eq!(b.notice.as_deref(), Some("同じ名前のシートがあります"));
        assert_eq!(b.renaming_tab(), Some(0), "断られたら開いたまま");
        assert!(b.field_key("escape", false));
        assert_eq!(b.renaming_tab(), None);
        assert_ne!(b.sheets[0].0, other);
        // 名前を変えずに確定: 何もしない（元に戻すに積まない）。
        b.click_tab(0, 2);
        assert!(b.field_key("enter", false));
        undo(&mut b, false);
        assert_eq!(b.sheets.len(), n0, "直前の操作（追加）が戻る");
    }

    #[test]
    fn structure_edit_sheet_double_click_while_picking_ref_does_not_rename() {
        let mut b = book();
        assert!(b.add_sheet());
        assert!(b.switch(0));
        b.type_text(None, "=");
        b.click_tab(1, 1);
        assert_eq!(b.active, 1, "参照を選びに別のシートへ");
        assert!(b.pick_click((0, 0), false));
        b.click_tab(1, 2);
        assert!(b.edit.is_none());
        assert_eq!(b.active, 0, "確定で元のシートへ戻る");
        assert_eq!(b.renaming_tab(), None);
    }

    #[test]
    fn structure_edit_sheet_drag_reorders() {
        let mut b = book();
        let first = b.sheets[0].0.clone();
        assert!(b.add_sheet());
        assert!(b.add_sheet());
        let n = b.sheets.len();
        assert!(!b.drop_tab(1, 1));
        assert!(b.drop_tab(0, n - 1));
        check(&b);
        assert_eq!(b.sheets[n - 1].0, first);
        assert_eq!(b.active, n - 1, "動かしたシートを出す");
        undo(&mut b, false);
        assert_eq!(b.sheets[0].0, first);
        assert_eq!(b.active, 0);
        undo(&mut b, true);
        assert_eq!(b.sheets[n - 1].0, first);
    }

    #[test]
    fn structure_edit_sheet_move_left_right_from_palette() {
        use crate::command_palette::{Command, Ctx, available};
        let mut b = book();
        let first = b.sheets[0].0.clone();
        assert!(b.add_sheet());
        assert!(b.switch(0));
        // 左端: 左へは断る（何も変えない）。
        assert!(!b.can_move_sheet(false) && b.can_move_sheet(true));
        assert_eq!(
            available(Command::MoveSheet(false), &Ctx::of(&b)),
            Err("いちばん左のシートです")
        );
        assert!(!b.move_sheet(false));
        assert!(b.move_sheet(true));
        check(&b);
        assert_eq!(b.sheets[1].0, first);
        assert_eq!(b.active, 1, "動かしたシートを出したまま");
        assert_eq!(
            available(Command::MoveSheet(true), &Ctx::of(&b)),
            Err("いちばん右のシートです")
        );
        assert!(!b.move_sheet(true));
        assert!(b.move_sheet(false));
        assert_eq!(b.sheets[0].0, first);
        undo(&mut b, false);
        assert_eq!(b.sheets[1].0, first);
        // 閲覧モードでは動かせない。
        b.reader = true;
        assert!(!b.can_move_sheet(false) && !b.move_sheet(false));
    }

    #[test]
    fn structure_edit_sheet_hidden_map_and_neighbors() {
        // [見える, 非表示, 見える, 非表示]
        let h = [false, true, false, true];
        let shown: Vec<_> = (0..4).filter(|&i| is_shown(&h, i)).collect();
        assert_eq!(shown, [0, 2], "見えるタブ番号→実際の番号の写し");
        assert!(is_shown(&[], 3), "記録の無いシートは見える");
        assert!(
            is_shown(&[true, true], 0),
            "全部非表示の壊れたファイルは全部出す"
        );
        assert_eq!(nearest_shown(&h, 4, 1), 2, "右の見えるシート");
        assert_eq!(nearest_shown(&h, 4, 3), 2, "右に無ければ左");
        assert_eq!(nearest_shown(&h, 4, 9), 2, "数に収める");
        assert_eq!(
            nearest_shown(&[true, false], 2, 0),
            1,
            "開いたとき最初の見えるシート"
        );
        assert_eq!(nearest_shown(&[], 0, 0), 0);
        assert_eq!(shown_neighbor(&h, 4, 0, true), Some(2), "非表示を飛ばす");
        assert_eq!(shown_neighbor(&h, 4, 2, false), Some(0));
        assert_eq!(shown_neighbor(&h, 4, 2, true), None, "右の端");
        assert_eq!(shown_neighbor(&h, 4, 0, false), None, "左の端");
        assert_eq!(shown_neighbor(&[false, false], 2, 0, true), Some(1));
    }

    #[test]
    fn structure_edit_sheet_tab_text_is_readable() {
        use crate::render_format::contrast;
        use crate::theme::{BACKGROUND_HEX, TEXT_HEX};
        // ppew-sml の試験の色（緑・テーマの白を暗く・黒）と白・黄。
        for (c, want) in [
            (0x00B050, BACKGROUND_HEX),
            (0x808080, BACKGROUND_HEX),
            (0x000000, TEXT_HEX),
            (0xffffff, BACKGROUND_HEX),
            (0xffff00, BACKGROUND_HEX),
            (0x1f3864, TEXT_HEX),
        ] {
            assert_eq!(tab_text_on(c), want, "{c:06x}");
            assert!(contrast(tab_text_on(c), c) >= 3.0, "{c:06x}");
        }
    }

    /// 非表示のシートを挟んだ本: [Sheet1, 非表示, 足した2枚目]（隠すのは `hidden` を直接書く）。
    fn book_with_hidden_middle() -> Book {
        let mut b = book();
        assert!(b.add_sheet());
        assert!(b.add_sheet());
        assert!(b.switch(0));
        b.hidden = vec![false, true, false];
        b
    }

    #[test]
    fn structure_edit_sheet_tabs_skip_hidden() {
        let b = book_with_hidden_middle();
        let tabs: Vec<_> = b.tabs().map(|t| (t.0, t.2)).collect();
        assert_eq!(tabs, [(0, true), (2, false)]);
    }

    #[test]
    fn structure_edit_sheet_move_skips_hidden() {
        let mut b = book_with_hidden_middle();
        let n = names(&b);
        assert!(b.can_move_sheet(true) && !b.can_move_sheet(false));
        assert!(b.move_sheet(true));
        check(&b);
        assert_eq!(
            names(&b),
            [n[1].clone(), n[2].clone(), n[0].clone()],
            "見える隣を越える"
        );
        assert_eq!(b.active, 2);
        // 戻す: 右の端から左へ（非表示を飛ばす）。
        b.hidden = vec![true, false, false];
        assert!(b.move_sheet(false));
        assert_eq!(names(&b), [n[1].clone(), n[0].clone(), n[2].clone()]);
        assert_eq!(b.active, 1);
        // ドラッグは実際の番号で渡す: 見えるタブの上に落とした所へ。
        let mut b = book_with_hidden_middle();
        assert!(b.drop_tab(2, 0));
        assert_eq!(names(&b), [n[2].clone(), n[0].clone(), n[1].clone()]);
    }

    #[test]
    fn structure_edit_sheet_delete_asks_only_with_content() {
        let mut b = book();
        assert!(!b.delete_sheet_asks(), "1枚だけは消せないので聞かない");
        assert!(b.add_sheet());
        assert!(!b.delete_sheet_asks(), "空のシート");
        b.type_text(None, "=1");
        assert!(b.delete_sheet_asks(), "入力中の文字も中身");
        b.show_sheet(0);
        assert!(b.delete_sheet_asks(), "値のあるシート");
    }

    #[test]
    fn structure_edit_sheet_delete_keeps_one_visible_and_skips_hidden() {
        let mut b = book_with_hidden_middle();
        let n = names(&b);
        assert!(b.can_delete_sheet());
        assert!(b.delete_sheet());
        // 作り直した本はファイルの状態から読む（全部見える）ので、隠し直して確かめる。
        // 消した後に出すシートが非表示を飛ばすのは nearest_shown の試験で見る。
        assert_eq!(names(&b), [n[1].clone(), n[2].clone()]);
        b.hidden = vec![true, false];
        assert!(!b.can_delete_sheet(), "見える最後の1枚");
        b.notice = None;
        assert!(!b.delete_sheet());
        assert_eq!(
            b.notice.as_deref(),
            Some("見えているシートが1枚だけのため削除できません")
        );
        assert_eq!(b.sheets.len(), 2);
    }

    #[test]
    fn structure_edit_sheet_ops_need_a_workbook() {
        let src: Box<dyn CellSource> = Box::new(crate::grid::DemoSource::new(10, 10));
        let mut b = Book::new(vec![("S".into(), src)]);
        assert!(!b.can_edit_sheets() && !b.can_delete_sheet());
        assert!(!b.add_sheet() && !b.delete_sheet() && !b.drop_tab(0, 1));
        assert!(!b.move_sheet(true) && !b.move_sheet(false));
        b.click_tab(0, 2);
        assert_eq!(b.renaming_tab(), None);
        assert_eq!(b.sheets.len(), 1);
    }

    #[test]
    fn structure_edit_undo_of_width_and_row_insert_redraws() {
        use crate::structure::StructCmd;
        use crate::ui_layout::Whole;
        let mut b = crate::sheet_view::new_book().unwrap_or_else(|| panic!("新しい表"));
        assert!(b.add_sheet());
        // 足したシートで行を挿入し、Sheet1 に戻ってから元に戻す: そのシートへ切り替わる。
        b.sel.whole = Some(Whole::Rows);
        assert!(b.run_structure(&StructCmd::InsertRows));
        assert!(b.switch(0));
        undo(&mut b, false);
        assert_eq!(b.active, 1);
        // 幅の変更を元に戻す: 表示中のまま幅が戻る。
        assert!(b.switch(0));
        b.sel.whole = None;
        let w = b.src().col_axis().size(0);
        assert!(b.run_structure(&StructCmd::ColWidth(30.0)));
        assert_ne!(b.src().col_axis().size(0), w);
        undo(&mut b, false);
        assert_eq!(b.active, 0);
        assert_eq!(b.src().col_axis().size(0), w);
    }

    /// 行の挿入とシートの操作は、開いた本でもどの順でも混ぜて保存できる（D-179）。
    #[test]
    fn structure_edit_mixes_with_sheet_ops_and_saves() {
        use crate::structure::StructCmd;
        use crate::ui_layout::Whole;
        let mut b = book();
        let insert = |b: &mut Book| {
            b.sel.whole = Some(Whole::Rows);
            assert!(b.run_structure(&StructCmd::InsertRows), "{:?}", b.notice);
        };
        let check = |b: &Book| {
            let doc = b.doc.as_ref().unwrap();
            let bytes = crate::autosave::xlsx_bytes(doc).unwrap_or_else(|e| panic!("{e:?}"));
            let back = ppew_sml::open_xlsx_bytes(&bytes).unwrap();
            let names: Vec<_> = b.sheets.iter().map(|s| s.0.to_string()).collect();
            assert_eq!(back.sheet_names(), names);
        };
        let n = b.sheets.len();
        insert(&mut b);
        assert!(b.add_sheet());
        check(&b);
        insert(&mut b);
        assert!(b.switch(0) && b.duplicate_sheet());
        insert(&mut b);
        check(&b);
        assert_eq!(b.sheets.len(), n + 2);
        for _ in 0..5 {
            undo(&mut b, false);
            check(&b);
        }
        assert_eq!(b.sheets.len(), n);
        for _ in 0..5 {
            undo(&mut b, true);
            check(&b);
        }
        assert_eq!(b.sheets.len(), n + 2);
    }
}

//! 閲覧モード（Reader、PLAN M3-T09、AC-035）の決まり: 切り替えのキー、閲覧モードで効くキー・コマンド、
//! 右パネルを出すか。Slides の `reader`（AC-032）と同じ作り。ウィンドウなしでテストできる。
//!
//! 閲覧モードでは書き換えない: 編集の入口（`Book::begin_edit`・`key`・`clip_key`・シートの操作・境目と
//! つまみのドラッグ・▼・置換）が `Book::reader` を見て断る。道具バーと右パネルは出さない（検索の欄を
//! 開いている間だけ右パネルに検索の欄を出す）。自動保存（まだ無い）も `Book::reader` が true なら止める。

use crate::command_palette::Command;
use crate::sheet_view::{Book, CellKey};
use crate::ui_layout::{Layout, layout};

/// コマンド検索で編集の操作に出す理由。
pub const BLOCKED: &str = "閲覧モードでは使えません";

/// 入力規則の問いに答える前に切り替えようとした。
pub const ANSWER_FIRST: &str = "先に入力の確認（はい・いいえ）に答えてください";

/// ⌘⇧R / Ctrl+Shift+R か（⌘R は右へコピー）。
pub fn is_toggle_key(key: &str, secondary: bool, shift: bool) -> bool {
    key == "r" && secondary && shift
}

/// 閲覧モードで効く表のキー（選択の移動・コピー・Esc）。書き換えるキーは効かない。
pub fn allows_key(k: CellKey) -> bool {
    matches!(
        k,
        CellKey::Move { .. }
            | CellKey::Jump { .. }
            | CellKey::Page { .. }
            | CellKey::Goto { .. }
            | CellKey::SelectAll
            | CellKey::Sheet { .. }
            | CellKey::Commit { .. }
            | CellKey::Cancel
            | CellKey::ClearCopy
            | CellKey::Copy { cut: false }
            | CellKey::Ignore
    )
}

/// 閲覧モードで使えるコマンド（ここに無いものは「閲覧モードでは使えません」）。
pub fn allows_command(cmd: Command) -> bool {
    matches!(
        cmd,
        Command::Copy
            | Command::CopyLink
            | Command::Explain
            | Command::ExactValue
            | Command::Versions
            | Command::About
            | Command::Mirror
            | Command::Zoom(_)
            | Command::ZoomReset
            | Command::Find
            | Command::FindNext
            | Command::FindPrev
            | Command::FindOpt(_)
            | Command::CloseFind
            | Command::Freeze
            | Command::Unfreeze
            | Command::ExportPdf
            | Command::Print
            | Command::Open
            | Command::NewBook
            | Command::ToggleReader
            | Command::Reload
            | Command::CloseNotice
    )
}

/// 右パネルを出すか。`reader` は閲覧モードなら Some（中身は検索の欄を開いているか）で、そのときは検索の欄の
/// 間だけ出す。編集モードは `normal`（幅で決まる。`RightPanel::visible`）。
pub fn panel_shown(reader: Option<bool>, normal: bool) -> bool {
    reader.unwrap_or(normal)
}

/// 表の領域。閲覧モードは道具バーを隠して表を広げる。
pub fn frame(width: f32, height: f32, reader: Option<bool>, normal: bool) -> Layout {
    layout(width, height, panel_shown(reader, normal), reader.is_none())
}

impl Book {
    /// 編集モードと閲覧モードを切り替える。閲覧モードに入るときは途中の操作を片付ける（セルの編集は
    /// 確定し、断られたら切り替えない）。切り替えたら true。
    pub fn toggle_reader(&mut self) -> bool {
        if self.reader {
            self.reader = false;
            return true;
        }
        // 「続けますか」の問いが残っていると、閲覧モードで「はい」を押して書き換えてしまう。
        if self.ask.is_some() {
            self.notice = Some(ANSWER_FIRST.into());
            return false;
        }
        self.leave_field();
        if !self.commit_edit() {
            return false;
        }
        self.palette = None;
        self.list_menu = None;
        self.fill = None;
        self.chart_cancel_drag();
        self.resize = None;
        self.filter = None;
        self.find.replace = false;
        self.reader = true;
        true
    }

    /// マスに書いてよいか。グラフ・写真を選んでいる間は有効セルが画面に出ないので、書く操作は全部これで断る。
    pub fn cells_in_reach(&self) -> bool {
        self.chart_sel.is_none()
    }

    /// 打った文字・IME を受けるか: コマンド検索・右パネルの欄（閲覧モードでは検索の欄）と、編集モードのセル（グラフを選んでいる間は除く）。
    /// デモの本（計算のモデルが無い）はコマンド検索だけ。
    pub fn accepts_text(&self) -> bool {
        let cell = !self.reader && self.chart_sel.is_none();
        self.palette.is_some() || (self.doc.is_some() && (cell || self.field.is_some()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_palette::{Ctx, available, entries};
    use crate::grid::{CellSource, HDR_H, HDR_W};
    use crate::sheet_view::{Pane, load};
    use crate::ui_layout::{FORMULA_H, READER_BAR_H, TABS_H, TITLE_H, TOOLBAR_H};
    use ppew_sml::PasteKind;
    use std::path::Path;

    const VP: (f32, f32) = (HDR_W + 640.0, HDR_H + 400.0);

    fn book() -> Book {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (grids, w, f, prints, doc) = load(&dir.join("../../tests/fixtures/calc_basic.xlsx"))
            .unwrap_or_else(|e| panic!("{e}"));
        let sheets = grids
            .into_iter()
            .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
            .collect();
        let mut b = Book::from_parts(sheets, &w, f, prints, Some(doc))
            .unwrap_or_else(|| panic!("開けるはず"));
        b.notice = None;
        b
    }

    fn input(b: &Book, r: usize, c: usize) -> String {
        b.src().input(r, c)
    }

    /// 編集モードで書き換えられる操作が、閲覧モードでは同じセルを変えない。
    fn blocked(op: impl Fn(&mut Book)) {
        let mut b = book();
        b.state.sel = (0, 0);
        let before = input(&b, 0, 0);
        op(&mut b);
        assert_ne!(input(&b, 0, 0), before, "編集モードでは変わるはず");
        let mut b = book();
        b.state.sel = (0, 0);
        assert!(b.toggle_reader());
        op(&mut b);
        assert!(b.edit.is_none());
        assert_eq!(input(&b, 0, 0), before);
    }

    #[test]
    fn reader_mode_starts_in_edit_mode_and_toggles_back() {
        let mut b = book();
        assert!(!b.reader);
        assert!(b.toggle_reader());
        assert!(b.reader);
        assert!(b.toggle_reader());
        assert!(!b.reader);
    }

    #[test]
    fn reader_mode_toggle_key() {
        assert!(is_toggle_key("r", true, true));
        assert!(!is_toggle_key("r", true, false)); // ⌘R は右へコピー
        assert!(!is_toggle_key("r", false, true));
        assert!(!is_toggle_key("t", true, true));
    }

    #[test]
    fn reader_mode_typing_does_not_change_cells() {
        blocked(|b| {
            b.type_text(None, "9");
            b.key(CellKey::Commit { dr: 1, dc: 0 }, VP);
        });
        blocked(|b| {
            b.mark_text(None, "あ");
            b.type_text(None, "あ");
            b.key(CellKey::Commit { dr: 1, dc: 0 }, VP);
        });
        blocked(|b| {
            b.key(CellKey::Edit, VP);
            b.type_text(None, "9");
            b.key(CellKey::Commit { dr: 1, dc: 0 }, VP);
        });
        blocked(|b| {
            b.click_formula_bar();
            b.type_text(None, "9");
            b.key(CellKey::Commit { dr: 1, dc: 0 }, VP);
        });
        blocked(|b| {
            b.click_cell((0, 0), 2);
            b.type_text(None, "9");
            b.key(CellKey::Commit { dr: 1, dc: 0 }, VP);
        });
    }

    #[test]
    fn reader_mode_delete_paste_cut_fill_undo_do_nothing() {
        blocked(|b| b.key(CellKey::Clear, VP));
        blocked(|b| {
            b.key(CellKey::Retype, VP);
            b.type_text(None, "9");
            b.key(CellKey::Commit { dr: 1, dc: 0 }, VP);
        });
        blocked(|b| {
            b.clip_key(CellKey::Paste, VP, || Some("新しい".into()));
        });
        blocked(|b| {
            // 下のセルを上へ写す（⌘D の代わりに、下から上の範囲で下へコピー）。
            b.state.sel = (1, 0);
            b.clip_key(CellKey::Copy { cut: true }, VP, || None);
            b.state.sel = (0, 0);
            b.clip_key(CellKey::Paste, VP, || None);
        });
        // 元に戻す: 編集モードで書いた値を、閲覧モードで戻せない。
        let mut b = book();
        b.state.sel = (0, 0);
        b.type_text(None, "9");
        b.key(CellKey::Commit { dr: 0, dc: 0 }, VP);
        assert_eq!(input(&b, 0, 0), "9");
        assert!(b.toggle_reader());
        b.key(CellKey::Undo, VP);
        assert_eq!(input(&b, 0, 0), "9");
        assert!(b.toggle_reader());
        b.key(CellKey::Undo, VP);
        assert_ne!(input(&b, 0, 0), "9");
    }

    #[test]
    fn reader_mode_fill_down_does_nothing() {
        let mut b = book();
        b.state.sel = (0, 0);
        b.type_text(None, "x");
        b.key(CellKey::Commit { dr: 0, dc: 0 }, VP);
        let below = input(&b, 1, 0);
        assert_ne!(below, "x");
        assert!(b.toggle_reader());
        b.sel.extend_from((0, 0));
        b.state.sel = (1, 0);
        b.key(CellKey::FillDown, VP);
        assert_eq!(input(&b, 1, 0), below);
        assert!(b.toggle_reader());
        b.key(CellKey::FillDown, VP);
        assert_eq!(input(&b, 1, 0), "x");
    }

    #[test]
    fn reader_mode_copy_and_moves_still_work() {
        let mut b = book();
        assert!(b.toggle_reader());
        b.state.sel = (0, 0);
        assert!(
            b.clip_key(CellKey::Copy { cut: false }, VP, || None)
                .is_some()
        );
        assert!(b.clip.mark.is_some());
        b.key(CellKey::ClearCopy, VP);
        assert!(b.clip.mark.is_none());
        b.key(
            CellKey::Move {
                dr: 1,
                dc: 1,
                extend: false,
            },
            VP,
        );
        assert_eq!(b.state.sel, (1, 1));
        b.key(CellKey::Commit { dr: 1, dc: 0 }, VP);
        assert_eq!(b.state.sel, (2, 1));
        assert!(allows_key(CellKey::Copy { cut: false }));
        for k in [
            CellKey::Copy { cut: true },
            CellKey::Paste,
            CellKey::Clear,
            CellKey::Undo,
            CellKey::Redo,
            CellKey::FillDown,
            CellKey::FillRight,
            CellKey::Abs,
            CellKey::Edit,
            CellKey::Retype,
            CellKey::Backspace,
            CellKey::Delete,
        ] {
            assert!(!allows_key(k), "{k:?}");
        }
    }

    #[test]
    fn reader_mode_sheet_ops_resize_fill_and_list_are_off() {
        let mut b = book();
        let n = b.sheets.len();
        assert!(b.can_edit_sheets());
        assert!(b.fill_handle(VP).is_some());
        assert!(b.toggle_reader());
        assert!(!b.can_edit_sheets());
        assert!(!b.can_delete_sheet());
        assert!(!b.add_sheet());
        assert_eq!(b.sheets.len(), n);
        b.click_tab(b.active, 2); // ダブルクリックでも名前の入力を開かない
        assert!(b.field.is_none());
        assert!(b.fill_handle(VP).is_none());
        assert!(!b.begin_fill(HDR_W + 10.0, HDR_H + 10.0, VP));
        // 列 A と B の見出しの境目（幅を変えるドラッグ）。
        let x = HDR_W + b.src().col_axis().size(0);
        assert!(!b.begin_resize(x, HDR_H / 2.0));
        assert!(b.resize.is_none());
        assert!(b.list_button(VP).is_none());
        assert_eq!(b.hit_filter_button(HDR_W + 5.0, HDR_H + 5.0), None);
        assert!(b.toggle_reader());
        assert!(b.begin_resize(x, HDR_H / 2.0));
    }

    #[test]
    fn reader_mode_find_without_replace() {
        let mut b = book();
        assert!(b.toggle_reader());
        assert!(b.open_find(true));
        assert!(b.find.open);
        assert!(!b.find.replace);
        b.find.query = input(&b, 0, 0);
        b.find.with = "置き換え".into();
        let before = input(&b, 0, 0);
        assert!(!b.replace_all());
        assert!(!b.replace_one(VP));
        assert_eq!(input(&b, 0, 0), before);
    }

    #[test]
    fn reader_mode_toggle_settles_pending_state() {
        let mut b = book();
        b.state.sel = (0, 0);
        b.type_text(None, "7");
        b.open_find(true);
        assert!(b.find.replace);
        b.begin_edit(Some("8"));
        assert!(b.toggle_reader());
        assert!(b.edit.is_none());
        assert_eq!(input(&b, 0, 0), "8"); // 編集は確定してから入る
        assert!(!b.find.replace);
        assert!(b.field.is_none());
        assert!(b.list_menu.is_none() && b.fill.is_none() && b.resize.is_none());
    }

    #[test]
    fn reader_mode_pane_cycle_skips_toolbar_and_formula() {
        let mut b = book();
        assert!(b.toggle_reader());
        assert_eq!(b.pane_step(Pane::Grid, false, false), Pane::Tabs);
        assert_eq!(b.pane_step(Pane::Tabs, true, false), Pane::Grid);
        assert_eq!(b.pane_step(Pane::Grid, false, true), Pane::Panel);
        assert!(b.edit.is_none());
        assert!(b.toggle_reader());
        assert_eq!(b.pane_step(Pane::Grid, false, false), Pane::Formula);
    }

    #[test]
    fn reader_mode_palette_allows_only_reading() {
        let mut b = book();
        let edit_ctx = Ctx::of(&b);
        assert!(available(Command::Paste(PasteKind::All), &edit_ctx).is_ok());
        assert!(available(Command::ToggleReader, &edit_ctx).is_ok());
        assert!(b.toggle_reader());
        let ctx = Ctx::of(&b);
        for e in entries() {
            let r = available(e.command, &ctx);
            if allows_command(e.command) {
                assert_ne!(r, Err(BLOCKED), "{}", e.name);
            } else {
                assert_eq!(r, Err(BLOCKED), "{}", e.name);
            }
        }
        assert!(entries().iter().any(|e| e.command == Command::ToggleReader));
        assert_eq!(available(Command::ToggleReader, &ctx), Ok(()));
        assert_eq!(available(Command::Copy, &ctx), Ok(()));
        assert_eq!(available(Command::Find, &ctx), Ok(()));
        assert_eq!(available(Command::NewBook, &ctx), Ok(()), "新しい表");
        assert_eq!(available(Command::Replace, &ctx), Err(BLOCKED));
        assert_eq!(available(Command::Undo, &ctx), Err(BLOCKED));
    }

    #[test]
    fn reader_mode_text_input_only_for_palette_and_fields() {
        let mut b = book();
        assert!(b.accepts_text());
        assert!(b.toggle_reader());
        assert!(!b.accepts_text());
        assert!(b.open_find(false));
        assert!(b.accepts_text()); // 検索の欄
        b.close_find();
        b.toggle_palette();
        assert!(b.accepts_text());
        let demo = Book::new(vec![(
            "S".into(),
            Box::new(crate::grid::DemoSource::new(3, 3)) as Box<dyn CellSource>,
        )]);
        assert!(!demo.accepts_text());
    }

    #[test]
    fn selected_chart_blocks_cell_paste() {
        let mut b = book();
        b.chart_sel = Some(crate::chart_edit::ChartSel {
            index: 0,
            drag: None,
        });
        assert!(!b.paste(Some("x".into()), PasteKind::All));
        b.chart_sel = None;
        assert!(b.paste(Some("x".into()), PasteKind::All));
    }

    /// グラフ・写真を選んでいる間は、どの入口からも1マスも変わらない（見えない有効セルに書かない）。
    #[test]
    fn selected_object_blocks_every_cell_write() {
        use crate::format_panel::FormatCmd;
        use crate::structure::StructCmd;
        type Op = fn(&mut Book);
        let ops: [(&str, Op); 6] = [
            ("delete", |b| b.clear_selection()),
            ("sum", |b| b.auto_sum(VP)),
            ("fill", |b| {
                b.fill_copy(true);
            }),
            ("sort", |b| {
                b.sort_quick(true);
            }),
            ("row", |b| {
                b.run_structure(&StructCmd::DeleteRows);
            }),
            ("bold", |b| {
                b.run_format(&FormatCmd::Toggle(crate::format_panel::Flag::Bold));
            }),
        ];
        for (name, op) in ops {
            // 選んでいなければ当たる操作であること（試験が空振りしないように）と、選んでいれば当たらないこと
            for chart in [false, true] {
                let mut b = book();
                b.state.sel = (1, 0);
                b.sel.set_end((3, 0));
                if name == "sum" || name == "sort" {
                    // 合計と並べ替えは範囲だと始まらない（下に値がある・確認を聞く）ので、1セルで押す
                    b.sel.collapse();
                }
                if name == "row" {
                    b.sel.whole = Some(crate::ui_layout::Whole::Rows);
                }
                b.chart_sel = chart.then_some(crate::chart_edit::ChartSel {
                    index: 0,
                    drag: None,
                });
                op(&mut b);
                // 合計は式の入力を始めるだけ（編集欄が開けば書く入口）
                let wrote = b.edit.is_some() || b.doc.as_ref().is_some_and(|d| d.wb.can_undo());
                assert_eq!(wrote, !chart, "{name}");
                if chart {
                    assert!(b.copy(true).is_none());
                }
            }
        }
    }

    #[test]
    fn reader_mode_waits_for_validation_answer() {
        let mut b = book();
        b.ask = Some(crate::validation::InputAsk {
            sheet: 0,
            at: (0, 0),
            text: "x".into(),
            message: "続けますか".into(),
        });
        assert!(!b.toggle_reader());
        assert!(!b.reader);
        assert_eq!(b.notice.as_deref(), Some(ANSWER_FIRST));
    }

    #[test]
    fn reader_mode_panel_and_layout() {
        assert!(!panel_shown(Some(false), true));
        assert!(panel_shown(Some(true), false));
        assert!(panel_shown(None, true));
        assert!(!panel_shown(None, false));
        // 道具バーと右パネルを隠し、表を画面いっぱいに。
        let l = frame(1280.0, 800.0, Some(false), true);
        assert_eq!(l.grid_origin, (0.0, TITLE_H + READER_BAR_H + FORMULA_H));
        assert_eq!(
            l.grid_size,
            (1280.0, 800.0 - TITLE_H - READER_BAR_H - FORMULA_H - TABS_H)
        );
        // 検索の欄を開くと右パネルの分だけ狭い。
        let f = frame(1280.0, 800.0, Some(true), true);
        assert_eq!(f.grid_size.0, 1280.0 - crate::ui_layout::RIGHT_W);
        assert_eq!(f.grid_origin, (0.0, TITLE_H + READER_BAR_H + FORMULA_H));
        let e = frame(1280.0, 800.0, None, true);
        assert_eq!(e.grid_origin, (0.0, TITLE_H + TOOLBAR_H + FORMULA_H));
        assert_eq!(e.grid_size.0, 1280.0 - crate::ui_layout::RIGHT_W);
    }
}

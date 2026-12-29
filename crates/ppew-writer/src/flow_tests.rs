//! 開く → 紙を押す → 打つ → 書式 → 挿入 → 保存 → 開き直す、の通し（窓なし）。
//! 画面の点から始め、`WriterApp` が呼ぶのと同じ関数（`page_point`・`Open::click_at`・`TextInput`）だけを通す。
//! 窓のイベント・焦点・メニューの開閉は `window_tests` が通す。

use std::path::PathBuf;

use ppew_wml::cell_edit::CellAt;
use ppew_wml::edit::{Edit, Pos};
use ppew_wml::model::{Align, Block, Document, Paragraph, Run};
use ppew_wml::revisions::RevisionView;

use crate::Open;
use crate::autosave::Autosave;
use crate::caret_ui::page_point;
use crate::find_replace::FindBar;
use crate::notices::Notices;
use crate::page_view::PX_PER_PT;
use crate::run_style_ui::Choice;
use crate::sections_ui::{self, PageCmd, Prompt, PromptKind};
use crate::styles_ui::{self, ListKind};
use crate::table_ui::{self, Dir, TableCmd, TableSel};
use crate::text_input::{Effect, IN_CELL, Key, Para, TextInput};

const VIEW: RevisionView = RevisionView::AllMarkup;

/// 開いた文書と、紙の並べ方（列の数・倍率）。
pub(crate) struct Desk {
    o: Open,
    columns: usize,
    zoom: f32,
    pub(crate) path: PathBuf,
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Desk {
    /// 見本（スタイルと番号の部品がある .docx）の本文を `text` にして保存し、開き直したものを机に置く。
    pub(crate) fn new(name: &str, text: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "ppew-writer-flow-{}-{name}.docx",
            std::process::id()
        ));
        let fixture = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/writer_basic.docx"
        );
        std::fs::copy(fixture, &path).unwrap();
        let (doc, save) = Autosave::open(path.clone()).unwrap();
        let mut input = TextInput::new(doc, false);
        let with = text.split('\n').map(|t| {
            Block::Paragraph(Paragraph {
                runs: vec![Run {
                    text: t.into(),
                    ..Default::default()
                }]
                .into(),
                ..Default::default()
            })
        });
        let with = with.collect();
        assert!(input.edit_selection(|e, _, _| {
            // 最後のブロックは節の設定（`sectPr`）なので残す。
            let remove = e.document().body.len() - 1;
            assert!(matches!(e.document().body[remove], Block::Other(_)));
            e.apply(Edit::Replace {
                at: 0,
                remove,
                with,
            })
        }));
        let mut d = Self {
            o: Open::new(save, Notices::default(), input),
            columns: 1,
            zoom: 1.0,
            path,
        };
        d.save_and_reopen();
        d
    }

    fn reopen(&mut self) {
        let (doc, save) = Autosave::open(self.path.clone()).unwrap();
        self.o = Open::new(save, Notices::default(), TextInput::new(doc, false));
    }

    fn save_and_reopen(&mut self) {
        self.o
            .save
            .save(self.o.input.editor(), self.o.input.rev)
            .unwrap();
        self.reopen();
    }

    fn act(&mut self, f: impl FnOnce(&mut TextInput)) {
        f(&mut self.o.input);
        self.o.refresh(VIEW);
    }

    fn doc(&self) -> &Document {
        self.o.input.editor().document()
    }

    /// 画面の紙の四角（左上の余りと紙の間は適当な値）。
    fn papers(&self) -> Vec<[f32; 4]> {
        let (w, h) = self.o.view.page_size_px(0);
        let (w, h) = (w * self.zoom, h * self.zoom);
        (0..self.o.view.page_count())
            .map(|i| {
                let (row, col) = (i / self.columns, i % self.columns);
                [
                    37.0 + col as f32 * (w + 16.0),
                    90.0 + row as f32 * (h + 16.0),
                    w,
                    h,
                ]
            })
            .collect()
    }

    /// ページの中の点（pt）を画面の点として押す。
    fn press(&mut self, page: usize, x: f32, y: f32, shift: bool) -> bool {
        let (papers, scale) = (self.papers(), PX_PER_PT * self.zoom);
        let p = papers[page];
        let (sx, sy) = (p[0] + x * scale, p[1] + y * scale);
        let (page, x, y) = page_point(&papers, sx, sy, scale, false).expect("紙の上");
        self.o.click_at(page, x, y, shift)
    }

    /// 本文の位置を押す。
    fn press_at(&mut self, block: usize, offset: usize, shift: bool) {
        let pos = Pos { block, offset };
        let (page, r) = self
            .o
            .view
            .caret_map(self.doc())
            .caret(pos)
            .expect("キャレット");
        assert!(self.press(page, r.x, r.y + r.height / 2.0, shift));
        assert_eq!(self.o.input.head(), pos);
    }

    fn para(&self, block: usize) -> &Paragraph {
        match &self.doc().body[block] {
            Block::Paragraph(p) => p,
            b => panic!("段落ではない: {b:?}"),
        }
    }

    fn text(&self, block: usize) -> String {
        self.para(block)
            .runs
            .iter()
            .map(|r| r.text.as_str())
            .collect()
    }

    fn bold(&self, block: usize) -> String {
        let runs = self.para(block).runs.iter().filter(|r| r.bold);
        runs.map(|r| r.text.as_str()).collect()
    }
}

#[test]
fn clicks_land_on_the_text_at_any_zoom_and_in_spread() {
    let mut d = Desk::new("zoom", "一枚目\n二枚目\n三枚目");
    for b in [1, 2] {
        d.act(|t| {
            t.click(
                Pos {
                    block: b,
                    offset: 0,
                },
                false,
            );
            t.set_para(Para::PageBreakBefore(true));
        });
    }
    assert_eq!(d.o.view.page_count(), 3);
    for (columns, zoom) in [(1, 1.0), (2, 0.6), (2, 1.0), (1, 1.75)] {
        (d.columns, d.zoom) = (columns, zoom);
        for block in 0..3 {
            for offset in 0..=3 {
                d.press_at(block, offset, false);
            }
        }
    }
}

#[test]
fn typing_formatting_inserting_and_reopening_keeps_everything() {
    let mut d = Desk::new("body", "はじめ\nおわり");
    // 変換 → 確定。
    d.press_at(0, 3, false);
    d.act(|t| t.set_marked("かん"));
    assert_eq!(d.o.input.marked_utf16(), Some(3..5));
    d.act(|t| t.set_marked("漢字"));
    d.act(|t| t.commit("漢字"));
    assert_eq!(
        (d.text(0), d.o.input.is_composing()),
        ("はじめ漢字".into(), false)
    );
    // 押して Shift で選び、太字と揃え・箇条書き。
    d.press_at(0, 3, false);
    d.press_at(0, 5, true);
    d.act(|t| t.toggle(true));
    d.act(|t| {
        t.edit_selection(|e, a, b| styles_ui::toggle_list(e, a, b, ListKind::Bullet));
    });
    d.o.sync_sel();
    assert!(d.o.sel.bold && d.o.sel.list == Some(ListKind::Bullet));
    // コメントと脚注。印が紙の上に出る。
    let (a, b) = d.o.input.selection();
    for (kind, text) in [
        (PromptKind::NewComment(a, b), "見直す"),
        (PromptKind::Note(b, false), "出典"),
    ] {
        let mut p = Prompt::open(d.doc(), kind);
        p.input.replace(None, text);
        d.act(|t| p.commit_into(t, "A"));
        assert_eq!(d.o.input.notice, None);
    }
    assert_eq!(d.o.anchors.len(), 2);
    // 改ページと表。
    d.press_at(1, 0, false);
    d.act(|t| t.set_para(Para::PageBreakBefore(true)));
    assert_eq!(d.o.view.page_count(), 2);
    d.act(|t| {
        t.edit_body(|e, _, to| table_ui::insert_at(e, to.block + 1, 2, 2).map(|_| ()));
    });
    assert_eq!(d.o.view.cells(1).len(), 4);
    d.act(|t| t.key(Key::End, false));
    d.act(|t| t.commit("ました"));
    let shown = |d: &Desk| {
        (
            d.text(0),
            d.bold(0),
            d.text(1),
            d.o.anchors.len(),
            d.o.view.page_count(),
        )
    };
    let before = shown(&d);
    assert_eq!(before.1, "漢字");
    assert_eq!(before.2, "おわりました");
    d.save_and_reopen();
    assert_eq!(shown(&d), before);
    assert_eq!(d.o.view.cells(1).len(), 4);
    d.press_at(0, 4, false);
    d.o.sync_sel();
    assert_eq!(d.o.sel.list, Some(ListKind::Bullet));
}

// ---- 表のセルの中 ----

/// 本文「一」「二」・2×2 の表・「三」。保存して開き直した物なので、セルの先頭は `tcPr`。
fn table_desk(name: &str) -> Desk {
    let mut d = Desk::new(name, "一\n二\n三");
    d.act(|t| {
        t.edit_body(|e, _, _| table_ui::insert_at(e, 2, 2, 2).map(|_| ()));
    });
    d.save_and_reopen();
    let first = &cell_blocks(&d, 0, 0)[0];
    assert!(matches!(first, Block::Other(_)), "{first:?}");
    d
}

fn at(row: usize, cell: usize) -> CellAt {
    CellAt {
        block: 2,
        row,
        cell,
    }
}

fn cell_blocks(d: &Desk, row: usize, cell: usize) -> &[Block] {
    at(row, cell).blocks(d.doc()).expect("セル")
}

/// セルの段落の文字を「/」でつないだもの。
fn cell_text(d: &Desk, row: usize, cell: usize) -> String {
    let paras = cell_blocks(d, row, cell).iter().filter_map(|b| match b {
        Block::Paragraph(p) => Some(p.runs.iter().map(|r| r.text.as_str()).collect::<String>()),
        _ => None,
    });
    paras.collect::<Vec<_>>().join("/")
}

fn cell_paras(d: &Desk, row: usize, cell: usize) -> Vec<&Paragraph> {
    let blocks = cell_blocks(d, row, cell).iter();
    let paras = blocks.filter_map(|b| match b {
        Block::Paragraph(p) => Some(p),
        _ => None,
    });
    paras.collect()
}

/// セルの真ん中を押す。
fn press_cell(d: &mut Desk, row: usize, cell: usize) {
    let cells = d.o.view.cells(0);
    let c = cells.iter().find(|c| (c.row, c.cell) == (row, cell));
    let r = c.expect("セル").rect;
    assert!(d.press(0, r.x + r.width / 2.0, r.y + r.height / 2.0, false));
    assert_eq!(d.o.input.cell(), Some(at(row, cell)));
}

fn body_text(d: &Desk) -> String {
    d.o.input.text()
}

#[test]
fn a_cell_takes_typing_ime_formatting_paste_and_undo_without_touching_the_body() {
    let mut d = table_desk("cell");
    let body = body_text(&d);
    press_cell(&mut d, 0, 1);
    // 押したらキャレットが立ち、そのまま打てる。
    assert!(d.o.marks()[0].caret.is_some() && !d.o.marks()[0].cell.is_empty());
    d.act(|t| t.set_marked("か"));
    let (_, r) = d.o.ime_caret(0).expect("候補の窓の位置");
    assert!(
        d.o.view
            .cells(0)
            .iter()
            .any(|c| c.cell == 1 && r.x >= c.rect.x)
    );
    assert_eq!(d.o.input.marked_utf16(), Some(0..1));
    d.act(|t| t.set_marked("漢字"));
    d.act(|t| t.commit("漢字"));
    d.act(|t| t.key(Key::Enter, false));
    d.act(|t| t.commit("次の行"));
    assert_eq!(cell_text(&d, 0, 1), "漢字/次の行");
    // 段落の頭の Backspace はセルの中でつなぎ、セルの頭では何もしない。
    d.act(|t| t.key(Key::Home, false));
    d.act(|t| t.key(Key::Backspace, false));
    assert_eq!(cell_text(&d, 0, 1), "漢字次の行");
    d.act(TextInput::undo);
    assert_eq!(cell_text(&d, 0, 1), "漢字/次の行");
    // 全部選ぶのはセルの中だけ。書式・色・揃え・一覧・スタイル。
    d.act(|t| t.key(Key::SelectAll, false));
    d.act(|t| t.toggle(true));
    d.act(|t| t.toggle_effect(Effect::Underline));
    let red = Choice::Color(Some("C00000".into()));
    d.act(|t| t.set_run_style(&red));
    d.act(|t| t.set_align(Align::Center));
    d.act(|t| t.set_para(Para::After(240)));
    let plain = cell_blocks(&d, 0, 1).to_vec();
    d.act(|t| {
        t.edit_selection(|e, a, b| styles_ui::toggle_list(e, a, b, ListKind::Number));
    });
    assert_eq!(d.o.input.notice, None);
    d.o.sync_sel();
    let s = d.o.sel.clone();
    assert!(s.bold && s.underline && s.list == Some(ListKind::Number));
    assert_eq!((s.align, s.para.after), (Some(Align::Center), Some(240)));
    // 一覧は1歩で戻る。
    d.act(TextInput::undo);
    assert_eq!(cell_blocks(&d, 0, 1), plain);
    d.act(TextInput::redo);
    let style = d
        .doc()
        .styles
        .iter()
        .find(|s| s.is_paragraph && !s.is_default);
    let style = style.expect("スタイル").id.clone();
    d.act(|t| {
        t.edit_selection(|e, a, b| e.apply_style(a, b, Some(&style)));
    });
    // 書式つきで別のセルへ貼る。ほかのアプリの文字は改行で段落になる。
    let mut copied = None;
    d.act(|t| copied = t.copy());
    assert_eq!(copied.as_deref(), Some("漢字\n次の行"));
    press_cell(&mut d, 1, 0);
    d.act(|t| t.paste(copied.as_deref(), false));
    assert_eq!(cell_text(&d, 1, 0), "漢字/次の行");
    assert!(cell_paras(&d, 1, 0)[1].runs.iter().all(|r| r.bold));
    press_cell(&mut d, 1, 1);
    d.act(|t| t.paste(Some("x\r\ny"), false));
    d.act(|t| t.commit("z"));
    d.act(|t| t.key(Key::Left, true));
    let mut cut = None;
    d.act(|t| cut = t.cut());
    assert_eq!(
        (cut.as_deref(), cell_text(&d, 1, 1).as_str()),
        (Some("z"), "x/y")
    );
    assert_eq!(body_text(&d), body);

    let look = |d: &Desk| {
        let mut out = vec![];
        for (row, cell) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            for p in cell_paras(d, row, cell) {
                let bold: String = p
                    .runs
                    .iter()
                    .filter(|r| r.bold)
                    .map(|r| r.text.as_str())
                    .collect();
                let red = p.runs.iter().any(|r| r.color.as_deref() == Some("C00000"));
                out.push((
                    row,
                    cell,
                    bold,
                    red,
                    p.props.align,
                    p.style_id.clone(),
                    p.numbering.is_some(),
                ));
            }
        }
        (
            out,
            cell_text(d, 0, 1),
            cell_text(d, 1, 0),
            cell_text(d, 1, 1),
            d.o.input.text(),
        )
    };
    let before = look(&d);
    assert!(before.0.contains(&(
        0,
        1,
        "漢字".into(),
        true,
        Some(Align::Center),
        Some(style),
        true
    )));
    d.save_and_reopen();
    assert_eq!(look(&d), before);
}

#[test]
fn dragging_and_shift_click_stay_in_the_cell_where_they_started() {
    let mut d = table_desk("drag");
    press_cell(&mut d, 0, 0);
    d.act(|t| t.commit("あいう"));
    press_cell(&mut d, 0, 0);
    d.act(|t| t.key(Key::Home, false));
    // 本文の上まで引いても、選ぶのは始めたセルの中だけ。
    let (_, r) =
        d.o.view
            .caret_map(d.doc())
            .caret(Pos {
                block: 3,
                offset: 1,
            })
            .unwrap();
    assert!(d.press(0, r.x + 300.0, r.y, true));
    assert_eq!(d.o.input.cell(), Some(at(0, 0)));
    let marks = d.o.marks();
    assert!(!marks[0].selection.is_empty() && d.o.input.has_selection());
    d.act(|t| t.commit("え"));
    assert_eq!(
        (cell_text(&d, 0, 0).as_str(), body_text(&d).as_str()),
        ("え", "一\n二\n三")
    );
    // 本文から始めたら本文のまま。表の外を押すとセルから出る。
    d.press_at(0, 0, false);
    assert_eq!(d.o.input.cell(), None);
    let c = d.o.view.cells(0)[3].rect;
    d.press(0, c.x + 5.0, c.y + 5.0, true);
    assert_eq!(d.o.input.cell(), None);
}

#[test]
fn a_new_style_from_a_cell_is_one_undo_step_and_survives_reopen() {
    let mut d = table_desk("newstyle");
    press_cell(&mut d, 0, 0);
    d.act(|t| t.commit("セル"));
    let mut p = Prompt::open(d.doc(), PromptKind::NewStyle);
    p.input.replace(None, "表の見出し");
    d.act(|t| p.commit_into(t, ""));
    assert_eq!(d.o.input.notice, None);
    let id = cell_paras(&d, 0, 0)[0].style_id.clone();
    assert!(d.doc().styles.iter().any(|s| Some(&s.id) == id.as_ref()));
    d.act(TextInput::undo);
    assert!(!d.doc().styles.iter().any(|s| s.name == "表の見出し"));
    d.act(TextInput::redo);
    d.save_and_reopen();
    let id = cell_paras(&d, 0, 0)[0].style_id.clone();
    let style = d.doc().styles.iter().find(|s| Some(&s.id) == id.as_ref());
    assert_eq!(style.map(|s| s.name.as_str()), Some("表の見出し"));
}

#[test]
fn tab_arrows_and_escape_move_between_cells_and_the_body() {
    let mut d = table_desk("keys");
    let cell = |d: &Desk| d.o.input.cell().map(|c| (c.row, c.cell));
    let key = |d: &mut Desk, k| d.act(|t| t.key(k, false));
    d.press_at(1, 1, false);
    // 本文 → 表 → 読む順に → 本文。
    for want in [Some((0, 0)), Some((0, 1)), Some((1, 0)), Some((1, 1)), None] {
        key(&mut d, Key::Right);
        assert_eq!(cell(&d), want);
    }
    assert_eq!(
        d.o.input.head(),
        Pos {
            block: 3,
            offset: 0
        }
    );
    for want in [Some((1, 1)), Some((1, 0)), Some((0, 1)), Some((0, 0)), None] {
        key(&mut d, Key::Left);
        assert_eq!(cell(&d), want);
    }
    assert_eq!(
        d.o.input.head(),
        Pos {
            block: 1,
            offset: 1
        }
    );
    for want in [Some((0, 0)), Some((1, 0)), None] {
        key(&mut d, Key::Down);
        assert_eq!(cell(&d), want);
    }
    for want in [Some((1, 0)), Some((0, 0)), None] {
        key(&mut d, Key::Up);
        assert_eq!(cell(&d), want);
    }
    // Tab は続きを打てる所へ。最後のセルでは行を足す（1歩で戻り、キャレットは表に残る）。
    press_cell(&mut d, 0, 0);
    d.act(|t| t.tab_cell(true));
    assert_eq!(cell(&d), Some((0, 0)));
    for text in ["a", "b", "c", "d", "e"] {
        d.act(|t| t.commit(text));
        d.act(|t| t.tab_cell(false));
    }
    assert_eq!(cell(&d), Some((2, 1)));
    assert_eq!(
        (cell_text(&d, 1, 1), cell_text(&d, 2, 0)),
        ("d".into(), "e".into())
    );
    d.act(TextInput::undo);
    d.act(TextInput::undo);
    assert_eq!(table_ui::dims(d.doc(), 2), Some((2, 2)));
    assert_eq!(cell(&d), Some((1, 1)));
    d.act(TextInput::leave_cell);
    assert_eq!(
        (cell(&d), d.o.input.head()),
        (
            None,
            Pos {
                block: 1,
                offset: 1
            }
        )
    );
    // 表を入れる前まで戻しても、打てる所に残る。
    d.act(TextInput::redo);
    assert_eq!(body_text(&d), "一\n二\n三");
}

#[test]
fn table_commands_merges_and_body_only_commands_in_a_cell() {
    let mut d = table_desk("cmd");
    press_cell(&mut d, 0, 1);
    d.act(|t| t.commit("右"));
    let here = TableSel { row: 0, col: 1 };
    // 本文にだけ入る物は断り、文書を変えない。
    let rev = d.o.input.rev;
    d.act(|t| {
        t.edit_body(|e, _, to| table_ui::insert_at(e, to.block + 1, 1, 1).map(|_| ()));
    });
    d.act(|t| t.set_para(Para::PageBreakBefore(true)));
    assert_eq!(
        (d.o.input.rev, d.o.input.notice.as_deref()),
        (rev, Some(IN_CELL))
    );
    // 行を足すと、その行のセルへ。塗りではキャレットを動かさない。
    d.act(|t| table_ui::run(t, 2, here, TableCmd::Fill(1)));
    assert_eq!(
        (d.o.input.cell(), d.o.input.head().offset),
        (Some(at(0, 1)), 1)
    );
    d.act(|t| table_ui::run(t, 2, here, TableCmd::RowBelow));
    assert_eq!(d.o.input.cell(), Some(at(1, 1)));
    // 結合で隠れたセルには入らない。
    let head = TableSel::default();
    d.act(|t| table_ui::run(t, 2, head, TableCmd::MergeRight));
    d.act(|t| {
        t.enter_cell(2, here, true);
    });
    assert_eq!(d.o.input.cell(), Some(at(0, 0)));
    assert_eq!(table_ui::step(d.doc(), 2, head, Dir::Right), head);
    d.act(|t| t.commit("結"));
    // 隠れたセルの文字は先頭のセルに移っている。
    assert_eq!(cell_text(&d, 0, 0), "右結");
    // 本文のブロックの数が変わる操作では表の外へ出る。
    d.act(|t| {
        t.edit_document(|e| e.insert_table(0, 1, 1));
    });
    assert_eq!(d.o.input.cell(), None);
    assert!(d.o.head_caret().is_some());
}

#[test]
fn tracked_typing_in_a_cell_is_recorded_and_kept() {
    let mut d = table_desk("track");
    press_cell(&mut d, 0, 0);
    d.act(|t| t.set_tracking(Some("B")));
    d.act(|t| t.commit("記録"));
    let n = |d: &Desk| ppew_wml::revisions::list(d.doc()).len();
    assert_eq!(n(&d), 1);
    d.save_and_reopen();
    assert_eq!((n(&d), cell_text(&d, 0, 0).as_str()), (1, "記録"));
    // セルにいるまま、文書全体の承諾ができる。
    press_cell(&mut d, 0, 0);
    d.act(|t| {
        t.edit_document(|e| e.accept_all_revisions());
    });
    assert_eq!((n(&d), d.o.input.cell()), (0, Some(at(0, 0))));
}

#[test]
fn a_table_at_the_end_leaves_room_to_type_after_it() {
    let mut d = Desk::new("end", "一");
    d.act(|t| {
        t.edit_body(|e, _, to| table_ui::insert_at(e, to.block + 1, 1, 1).map(|_| ()));
        t.enter_cell(1, TableSel::default(), false);
    });
    d.act(|t| t.key(Key::Down, false));
    d.act(|t| t.commit("後"));
    d.save_and_reopen();
    assert_eq!(body_text(&d), "一\n後");
}

#[test]
fn next_format_and_undo_groups_work_inside_a_cell() {
    let mut d = table_desk("setup");
    press_cell(&mut d, 0, 0);
    // 何も選ばずに太字にして変換で打つ。1回で戻る。
    d.act(|t| t.toggle(true));
    d.o.sync_sel();
    assert!(d.o.sel.bold);
    d.act(|t| t.set_marked("ふと"));
    d.act(|t| t.commit("太"));
    assert!(
        cell_paras(&d, 0, 0)[0]
            .runs
            .iter()
            .any(|r| r.bold && r.text == "太")
    );
    d.act(TextInput::undo);
    assert_eq!(cell_text(&d, 0, 0), "");
    // 続けて打った文字も、セルの中で1回で戻る。
    for c in ["a", "b", "c"] {
        d.act(|t| t.commit(c));
    }
    d.act(TextInput::undo);
    assert_eq!(cell_text(&d, 0, 0), "");
    // 記録中も同じで、変更は1件にまとまる。
    d.act(|t| t.set_tracking(Some("B")));
    d.act(|t| t.toggle(true));
    for c in ["x", "y"] {
        d.act(|t| t.commit(c));
    }
    assert_eq!(ppew_wml::revisions::list(d.doc()).len(), 1);
    d.save_and_reopen();
    assert_eq!(cell_text(&d, 0, 0), "xy");
    assert!(cell_paras(&d, 0, 0)[0].runs.iter().all(|r| r.bold));
}

#[test]
fn every_search_hit_gets_a_colour() {
    let mut d = Desk::new("hits", "あか\nあお\nき");
    let mut bar = FindBar::new(false);
    bar.find.replace(None, "あ");
    bar.refresh(
        d.o.input.editor(),
        (
            None,
            Pos {
                block: 1,
                offset: 0,
            },
        ),
    );
    let long = std::time::Duration::from_secs(60);
    // 時間切れなら続きがあると返し、次の描画で足す。途中で「次へ」を押しても、抜けも重なりもない。
    assert!(d.o.sync_hits(&bar.hits, 0, std::time::Duration::ZERO));
    assert_eq!(d.o.marks()[0].hits.len(), 1);
    assert!(!d.o.sync_hits(&bar.hits, 1, long));
    let marks = d.o.marks();
    let hits = &marks[0].hits;
    assert_eq!(hits.len(), 2);
    assert_ne!(hits[0].y, hits[1].y);
    // 文書が変わったら古い位置は出さない。帯を閉じたら消える。
    d.act(|t| t.commit("x"));
    assert!(d.o.marks()[0].hits.is_empty());
    assert!(!d.o.sync_hits(&[], 0, long));
    assert!(d.o.marks()[0].hits.is_empty());
}

#[test]
fn page_setup_works_while_the_caret_is_in_a_cell() {
    let mut t = TextInput::new_blank();
    assert!(t.edit_body(|e, _, _| table_ui::insert_at(e, 1, 1, 1).map(|_| ())));
    assert!(t.enter_cell(1, TableSel::default(), true));
    let section = sections_ui::section_at(t.editor().document(), t.body_block());
    let landscape = |t: &TextInput| t.editor().document().sections[section].landscape;
    let was = landscape(&t);
    assert!(t.edit_document(|e| sections_ui::apply(e, section, PageCmd::ToggleLandscape)));
    assert!(landscape(&t) != was && t.cell().is_some() && t.notice.is_none());
    t.undo();
    assert!(landscape(&t) == was && t.cell().is_some());
}

#[test]
fn moving_to_another_cell_ends_the_typing_group_and_the_chosen_format() {
    let mut d = table_desk("move");
    press_cell(&mut d, 0, 0);
    d.act(|t| t.commit("a"));
    // Tab でもクリックでも、移った先の同じ位置に前のセルの文字を持ち込まない。
    d.act(|t| t.tab_cell(false));
    d.act(|t| t.commit("b"));
    press_cell(&mut d, 0, 0);
    d.act(|t| t.key(Key::End, false));
    d.act(|t| t.commit("c"));
    d.act(|t| t.toggle(true));
    d.act(|t| t.tab_cell(false));
    d.act(|t| t.commit("d"));
    assert_eq!(
        (cell_text(&d, 0, 0), cell_text(&d, 0, 1)),
        ("ac".into(), "bd".into())
    );
    d.act(|t| t.toggle(true));
    press_cell(&mut d, 1, 0);
    d.act(|t| t.commit("e"));
    d.act(|t| t.toggle(true));
    d.press_at(0, 1, false);
    d.act(|t| t.commit("f"));
    assert!(body_text(&d).starts_with("一f"));
    let plain = |p: &Paragraph| p.runs.iter().all(|r| !r.bold);
    assert!(plain(d.para(0)));
    for (r, c) in [(0, 0), (0, 1), (1, 0)] {
        assert!(cell_paras(&d, r, c).iter().all(|p| plain(p)));
    }
}

/// 保存できない形になる操作は、その場で取り消して理由を出し、やり直しにも残さない（UI-2k）。
#[test]
fn an_edit_that_cannot_be_saved_is_undone_at_once() {
    let mut d = Desk::new("refused", "x");
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/writer_layout.docx"
    );
    std::fs::copy(fixture, &d.path).unwrap();
    d.reopen();
    let body = d.doc().body.clone();
    let unknown = Edit::Replace {
        at: 0,
        remove: 0,
        with: vec![Block::Other(ppew_wml::model::Source {
            part: "x".into(),
            index: 0,
        })],
    };
    d.act(|t| {
        assert!(
            !t.edit_selection(|e, _, _| e.apply(unknown)),
            "元の場所の無い要素は断る"
        );
        t.redo();
    });
    let notice = d.o.input.notice.clone().unwrap_or_default();
    assert!(notice.contains("取り消しました"), "{notice}");
    assert_eq!(d.doc().body, body);
    d.save_and_reopen();
}

#[test]
fn search_hits_inside_cells_are_coloured() {
    let mut d = Desk::new("cellhits", "あ");
    d.act(|t| {
        t.edit_body(|e, _, _| e.insert_table(1, 1, 2));
    });
    d.act(|t| {
        t.enter_cell(1, crate::table_ui::TableSel { row: 0, col: 1 }, false);
        t.commit("あ");
    });
    let mut bar = FindBar::new(false);
    bar.find.replace(None, "あ");
    let top = Pos {
        block: 0,
        offset: 0,
    };
    bar.refresh(d.o.input.editor(), (None, top));
    assert_eq!(bar.hits.len(), 2);
    assert!(bar.hits[1].cell.is_some());
    let long = std::time::Duration::from_secs(60);
    assert!(!d.o.sync_hits(&bar.hits, 0, long));
    let marks = d.o.marks();
    assert_eq!(marks[0].hits.len(), 2);
    assert_ne!(marks[0].hits[0], marks[0].hits[1]);
}

/// 入力欄の欄は今の文章が入って開き、変えた時だけ書き換える。
#[test]
fn a_form_field_prompt_fills_only_when_changed() {
    let mut doc = Document::new_blank();
    doc.form_fields = vec![ppew_wml::model::FormField {
        block: 0,
        nth: 0,
        shown: None,
        label: "名前".into(),
        text: "1行目\n2行目".into(),
        fixed: false,
    }];
    let mut ed = ppew_wml::edit::Editor::new(doc);
    let mut p = Prompt::open(ed.document(), PromptKind::Field(0));
    p.commit(&mut ed, "a").unwrap();
    assert!(!ed.is_modified(), "そのまま決めても改行は消えない");
    p.input = Prompt::with(p.kind, "山田".into()).input;
    p.commit(&mut ed, "a").unwrap();
    assert_eq!(ed.form_fields()[0].text, "山田");
}

#[test]
fn dragging_across_cells_picks_them_for_formats_delete_and_table_commands() {
    let mut d = table_desk("pick");
    for (i, text) in ["a", "b", "c", "d"].into_iter().enumerate() {
        press_cell(&mut d, i / 2, i % 2);
        d.act(|t| t.commit(text));
    }
    press_cell(&mut d, 0, 0);
    d.act(|t| t.set_cell_end(Some((1, 1))));
    assert_eq!(d.o.input.picked_cells().len(), 4);
    d.act(|t| t.toggle(true));
    assert!(d.o.input.is_bold());
    let text = d.o.input.copy().expect("copy");
    assert_eq!(text, "a\tb\nc\td");
    d.act(|t| t.key(Key::Delete, false));
    assert_eq!(cell_text(&d, 1, 1), "");
    d.act(TextInput::undo);
    assert_eq!(
        (cell_text(&d, 0, 0), cell_text(&d, 1, 1)),
        ("a".into(), "d".into())
    );
}

//! UX-12a「資料を横に置いて書く」（D-189）。.xlsx を左に読むだけで置き、セルを押すと本文の
//! キャレットに値を入れる。どこから入れたかはアプリの設定フォルダに残し、文書と表には書かない。

use std::path::{Path, PathBuf};

use gpui::{Context, PathPromptOptions, Window, div, prelude::*, px};
use ppew_ui::theme;
use ppew_ui::{button, panel};

use crate::WriterApp;
use crate::screen::APP;

/// 欄の幅（px）。
pub const SOURCE_W: f32 = 320.0;
const PAGE_ROWS: usize = 100;
const PAGE_COLS: usize = 20;
/// shortcut: 表は先頭から 5000行・200列・合計50万セルまで。足りなくなったら見えている所だけ読む。
const MAX_ROWS: usize = 5000;
const MAX_COLS: usize = 200;
const MAX_CELLS: usize = 500_000;
const MAX_RECORDS: usize = 500;
const FILE: &str = "sources.txt";

const NOT_XLSX: &str = "横に置けるのは .xlsx だけです";
const UNREADABLE: &str = "この表は開けません（壊れている・パスワード付き・大きすぎる）";

/// 1シートの表示どおりの文字。
pub struct Sheet {
    name: String,
    rows: Vec<Vec<String>>,
    cols: usize,
    cut: bool,
}

/// 表を読んで文字だけを取り出す（非表示のシートは出さない）。時間がかかるので裏で呼ぶ。
fn read_table(path: &Path) -> Result<Vec<Sheet>, &'static str> {
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("xlsx"))
    {
        return Err(NOT_XLSX);
    }
    // 本は計算用のスタックの上で使い、そこで捨てる（D-083）。
    ppew_sml::on_calc_stack(|| {
        let book = ppew_sml::open_table(path)?;
        let mut budget = MAX_CELLS;
        let mut sheets = Vec::new();
        for (i, name) in book.sheet_names().into_iter().enumerate() {
            let i = u32::try_from(i).ok()?;
            if book.sheet_visibility(i) != Some(ppew_sml::SheetVisibility::Visible) {
                continue;
            }
            let (r, c) = book.sheet_dims(i);
            let (r, c) = (r.max(0) as usize, c.max(0) as usize);
            let cols = c.min(MAX_COLS);
            let rows = r.min(MAX_ROWS).min(budget / cols.max(1));
            budget -= rows * cols;
            sheets.push(Sheet {
                name,
                cut: rows < r || cols < c,
                cols,
                rows: (1..=rows)
                    .map(|row| {
                        (1..=cols)
                            .map(|col| book.cell_text(i, row as i32, col as i32))
                            .collect()
                    })
                    .collect(),
            });
        }
        Some(sheets)
    })
    .ok()
    .flatten()
    .ok_or(UNREADABLE)
}

fn column_name(mut col: usize) -> String {
    let mut name = Vec::new();
    loop {
        name.push(b'A' + (col % 26) as u8);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    name.iter().rev().map(|&b| char::from(b)).collect()
}

/// 入れた数字1件。`doc` が空なのは、まだ保存していない文書。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    doc: String,
    file: String,
    sheet: String,
    cell: String,
    value: String,
    /// この起動で入れた時の読み込みの番号（ファイルから読んだものは `None`）。
    load: Option<u64>,
}

impl Record {
    fn line(&self) -> String {
        let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        [&self.doc, &self.file, &self.sheet, &self.cell, &self.value]
            .map(|s| clean(s))
            .join("\t")
    }

    fn parse(line: &str) -> Option<Self> {
        let mut p = line.split('\t').map(str::to_owned);
        let r = Self {
            doc: p.next()?,
            file: p.next()?,
            sheet: p.next()?,
            cell: p.next()?,
            value: p.next()?,
            load: None,
        };
        p.next().is_none().then_some(r)
    }
}

fn dir() -> Option<PathBuf> {
    crate::recent::app_dir_with(crate::recent::env)
}

fn load_records(dir: &Path) -> Vec<Record> {
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap_or_default();
    text.lines().filter_map(Record::parse).collect()
}

/// 足して、新しい方から `MAX_RECORDS` 件を残す。一時ファイルに書いて差し替える。
fn append_records(dir: &Path, new: &[Record]) -> std::io::Result<()> {
    let mut all = load_records(dir);
    all.extend_from_slice(new);
    let skip = all.len().saturating_sub(MAX_RECORDS);
    let text: String = all[skip..].iter().map(|r| r.line() + "\n").collect();
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{FILE}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, dir.join(FILE))
}

struct Pane {
    path: PathBuf,
    /// `None` は読み込み中。
    table: Option<Result<Vec<Sheet>, &'static str>>,
    sheet: usize,
    row_page: usize,
    col_page: usize,
}

/// 左の欄と、入れた数字の控え。
#[derive(Default)]
pub struct Source {
    pane: Option<Pane>,
    records: Vec<Record>,
    /// まだ書いていない控え（文書を保存するまで書けない）。
    pending: Vec<Record>,
    seq: u64,
}

impl Source {
    pub fn is_open(&self) -> bool {
        self.pane.is_some()
    }
}

impl WriterApp {
    /// 開いていれば閉じ、閉じていれば表を選ぶ。
    pub(crate) fn toggle_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.source.pane.take().is_some() {
            cx.notify();
        } else {
            self.prompt_source(window, cx);
        }
    }

    // mutants: untested — ファイルの選択画面の結果を load_source に渡すだけ
    fn prompt_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let got = rx.await;
            let _ = this.update(cx, |v, cx| {
                if let Ok(Ok(Some(paths))) = got
                    && let Some(path) = paths.into_iter().next()
                {
                    v.load_source(path, cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn load_source(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.source.records = dir().map(|d| load_records(&d)).unwrap_or_default();
        self.source.records.extend(self.source.pending.clone());
        self.source.seq += 1;
        let seq = self.source.seq;
        self.source.pane = Some(Pane {
            path: path.clone(),
            table: None,
            sheet: 0,
            row_page: 0,
            col_page: 0,
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let table = cx
                .background_executor()
                .spawn(async move { read_table(&path) })
                .await;
            let _ = this.update(cx, |v, cx| {
                // 後から別の表を選んでいたら捨てる。
                if v.source.seq == seq
                    && let Some(p) = v.source.pane.as_mut()
                {
                    p.table = Some(table);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn doc_key(&self) -> String {
        self.open
            .as_ref()
            .and_then(|o| o.save.path())
            .map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()))
            .and_then(|p| p.to_str().map(str::to_owned))
            .unwrap_or_default()
    }

    /// 表示中のシートの (行, 列)（0 始まり）の値を本文に入れて、どこから入れたかを控える。
    pub(crate) fn insert_from_source(&mut self, row: usize, col: usize, cx: &mut Context<Self>) {
        let Some(p) = &self.source.pane else { return };
        let Some(Ok(sheets)) = &p.table else { return };
        let Some(sheet) = sheets.get(p.sheet) else {
            return;
        };
        let value: String = sheet
            .rows
            .get(row)
            .and_then(|r| r.get(col))
            .map(|v| v.trim().replace(char::is_control, " "))
            .unwrap_or_default();
        if value.is_empty() {
            return;
        }
        let record = Record {
            doc: String::new(),
            file: p.path.display().to_string(),
            sheet: sheet.name.clone(),
            cell: format!("{}{}", column_name(col), row + 1),
            value: value.clone(),
            load: Some(self.load_seq),
        };
        let before = self.open.as_ref().map(|o| o.input.rev);
        self.act(cx, |t| t.paste(Some(&value), true));
        // 閲覧モード・縦書きなどで入らなかった時は控えない。
        if self.open.as_ref().map(|o| o.input.rev) != before {
            self.source.records.push(record.clone());
            self.source.pending.push(record);
            self.flush_sources();
        }
    }

    /// 控えを設定フォルダに書く。保存前の文書の分は、保存した後の描画で書く。
    pub(crate) fn flush_sources(&mut self) {
        if self.source.pending.is_empty() {
            return;
        }
        let key = self.doc_key();
        if key.is_empty() {
            return;
        }
        let load = Some(self.load_seq);
        // 別の文書を開いた後に残った、保存しなかった文書の分は捨てる。
        self.source.pending.retain(|r| r.load == load);
        for r in self.source.records.iter_mut().filter(|r| r.load == load) {
            r.doc.clone_from(&key);
        }
        for r in &mut self.source.pending {
            r.doc.clone_from(&key);
        }
        let Some(d) = dir() else { return };
        match append_records(&d, &self.source.pending) {
            Ok(()) => self.source.pending.clear(),
            Err(e) => eprintln!("入れた数字の出どころを記録できませんでした: {e}"),
        }
    }

    fn turn_source(&mut self, f: impl FnOnce(&mut Pane), cx: &mut Context<Self>) {
        if let Some(p) = self.source.pane.as_mut() {
            f(p);
            cx.notify();
        }
    }

    /// 左の欄。閉じていれば `None`。
    pub(crate) fn source_pane(&self, cx: &mut Context<Self>) -> Option<gpui::Stateful<gpui::Div>> {
        let p = self.source.pane.as_ref()?;
        let name = p
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut pane = div()
            .id("source-pane")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(SOURCE_W))
            .gap(px(8.))
            .p(px(10.))
            .bg(theme::PANEL)
            .border_r_1()
            .border_color(theme::BORDER)
            .text_size(px(12.))
            .text_color(theme::TEXT)
            .overflow_y_scroll()
            .child(panel::heading("横に置いた表（読むだけ）"))
            .child(panel::hint(name))
            .child(
                panel::row()
                    .child(
                        button::normal("source-other", "別の表", APP)
                            .on_click(cx.listener(|v, _, w, cx| v.prompt_source(w, cx))),
                    )
                    .child(
                        button::normal("source-close", "閉じる", APP)
                            .on_click(cx.listener(|v, _, w, cx| v.toggle_source(w, cx))),
                    ),
            );
        pane = match &p.table {
            None => pane.child(panel::hint("読み込んでいます…")),
            Some(Err(why)) => pane.child(panel::hint(*why)),
            Some(Ok(sheets)) => {
                let mut tabs = panel::row().flex_wrap();
                for (i, s) in sheets.iter().enumerate() {
                    let id = gpui::SharedString::from(format!("source-sheet-{i}"));
                    let b = if i == p.sheet {
                        button::primary(id, s.name.clone(), APP)
                    } else {
                        button::normal(id, s.name.clone(), APP)
                    };
                    tabs = tabs.child(b.on_click(cx.listener(move |v, _, _, cx| {
                        v.turn_source(|p| (p.sheet, p.row_page, p.col_page) = (i, 0, 0), cx)
                    })));
                }
                pane = pane
                    .child(tabs)
                    .child(panel::hint("セルを押すと本文のキャレットに入ります"));
                match sheets.get(p.sheet) {
                    Some(s) => self.source_grid(pane, p, s, cx),
                    None => pane,
                }
            }
        };
        let key = self.doc_key();
        let mine: Vec<&Record> = self
            .source
            .records
            .iter()
            .filter(|r| r.load == Some(self.load_seq) || (!key.is_empty() && r.doc == key))
            .collect();
        if !mine.is_empty() {
            pane = pane.child(panel::heading("この文書に入れた数字"));
            // 新しい順に 20 件。
            for r in mine.iter().rev().take(20) {
                let file = Path::new(&r.file)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                pane = pane.child(panel::hint(format!(
                    "{}（{file} {}!{}）",
                    r.value, r.sheet, r.cell
                )));
            }
        }
        Some(pane)
    }

    fn source_grid(
        &self,
        pane: gpui::Stateful<gpui::Div>,
        p: &Pane,
        s: &Sheet,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        if s.rows.is_empty() || s.cols == 0 {
            return pane.child(panel::hint("このシートは空です"));
        }
        let (row0, col0) = (p.row_page * PAGE_ROWS, p.col_page * PAGE_COLS);
        let cols = col0..s.cols.min(col0 + PAGE_COLS);
        let cell = || {
            div()
                .flex_none()
                .w(px(80.))
                .h(px(22.))
                .px(px(4.))
                .overflow_hidden()
                .whitespace_nowrap()
                .border_r_1()
                .border_b_1()
                .border_color(theme::BORDER)
        };
        let head = || cell().text_color(theme::TEXT_MUTED);
        let mut header = div().flex().flex_none().child(head().w(px(40.)));
        for c in cols.clone() {
            header = header.child(head().child(column_name(c)));
        }
        let mut grid = div()
            .id("source-grid")
            .flex()
            .flex_col()
            .flex_none()
            .h(px(360.))
            .overflow_scroll()
            .child(header);
        for (r, row) in s.rows.iter().enumerate().skip(row0).take(PAGE_ROWS) {
            let mut line = div()
                .flex()
                .flex_none()
                .child(head().w(px(40.)).child((r + 1).to_string()));
            for c in cols.clone() {
                let text = row.get(c).cloned().unwrap_or_default();
                line = line.child(if text.trim().is_empty() {
                    cell().into_any_element()
                } else {
                    button::button(gpui::SharedString::from(format!("source-cell-{r}-{c}")))
                        .flex_none()
                        .w(px(80.))
                        .h(px(22.))
                        .px(px(4.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .hover(|s| s.bg(theme::HOVER))
                        .child(text)
                        .on_click(cx.listener(move |v, _, _, cx| v.insert_from_source(r, c, cx)))
                        .into_any_element()
                });
            }
            grid = grid.child(line);
        }
        let mut pane = pane.child(grid);
        let mut pages = panel::row().flex_wrap();
        let mut any = false;
        let mut turn = |show: bool, id: &'static str, label, rows: isize, cols: isize| {
            if show {
                any = true;
                pages = std::mem::replace(&mut pages, div()).child(
                    button::normal(id, label, APP).on_click(cx.listener(move |v, _, _, cx| {
                        v.turn_source(
                            |p| {
                                p.row_page = p.row_page.saturating_add_signed(rows);
                                p.col_page = p.col_page.saturating_add_signed(cols);
                            },
                            cx,
                        )
                    })),
                );
            }
        };
        turn(p.row_page > 0, "source-rows-prev", "前の行", -1, 0);
        turn(
            row0 + PAGE_ROWS < s.rows.len(),
            "source-rows-next",
            "次の行",
            1,
            0,
        );
        turn(p.col_page > 0, "source-cols-prev", "前の列", 0, -1);
        turn(
            col0 + PAGE_COLS < s.cols,
            "source-cols-next",
            "次の列",
            0,
            1,
        );
        if any {
            pane = pane.child(pages);
        }
        if s.cut {
            pane = pane.child(panel::hint("大きい表なので、先頭の一部だけを出しています"));
        }
        pane
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow_tests::Desk;
    use crate::testkit::Win;

    fn table(path: &Path) {
        let mut wb = ppew_sml::new_workbook().unwrap();
        wb.set_input(0, 1, 1, "予算").unwrap();
        wb.set_input(0, 1, 2, "=1200+34").unwrap();
        std::fs::write(path, ppew_sml::save_xlsx_new(&wb).unwrap()).unwrap();
    }

    #[test]
    fn a_cell_goes_to_the_caret_and_the_source_is_kept_outside_the_document() {
        let desk = Desk::new("source", "予算は");
        let xlsx = desk.path.with_extension("xlsx");
        table(&xlsx);
        let before = std::fs::read(&xlsx).unwrap();
        let path = desk.path.clone();
        let mut win = Win::open(1440., 900., |w, cx| {
            WriterApp::watch_close(w, cx);
            WriterApp::new(cx, false, Some(path))
        });
        win.update(|v, _, cx| {
            v.open
                .as_mut()
                .unwrap()
                .input
                .key(crate::text_input::Key::End, false);
            v.load_source(xlsx.clone(), cx);
        });
        win.press("source-cell-0-1");
        assert_eq!(
            win.read(|v| v.open.as_ref().unwrap().input.text()),
            "予算は1234"
        );
        let kept = load_records(&dir().unwrap());
        assert_eq!(kept.len(), 1);
        assert_eq!(
            (kept[0].cell.as_str(), kept[0].value.as_str()),
            ("B1", "1234")
        );
        assert!(kept[0].doc.ends_with(".docx"));
        assert_eq!(std::fs::read(&xlsx).unwrap(), before, "表は書き換えない");
        win.press("source-close");
        assert!(!win.shown("source-cell-0-1"));
        let _ = std::fs::remove_file(&xlsx);
    }

    #[test]
    fn only_readable_xlsx_is_opened() {
        let d = std::env::temp_dir().join(format!("ppew-writer-source-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.xlsx"), b"broken").unwrap();
        assert_eq!(read_table(&d.join("a.csv")).err(), Some(NOT_XLSX));
        assert_eq!(read_table(&d.join("a.xlsx")).err(), Some(UNREADABLE));
        table(&d.join("b.xlsx"));
        let sheets = read_table(&d.join("b.xlsx")).unwrap();
        assert_eq!(sheets[0].rows, [["予算", "1234"]]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn column_names_and_record_lines() {
        assert_eq!(
            [0, 25, 26, 701, 702].map(column_name),
            ["A", "Z", "AA", "ZZ", "AAA"]
        );
        let r = Record {
            doc: "d".into(),
            file: "f".into(),
            sheet: "s".into(),
            cell: "A1".into(),
            value: "1\t2".into(),
            load: None,
        };
        assert_eq!(Record::parse(&r.line()).unwrap().value, "1 2");
        assert_eq!(Record::parse("a\tb"), None);
    }
}

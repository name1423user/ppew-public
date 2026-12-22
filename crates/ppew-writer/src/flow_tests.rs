//! 開く → 紙を押す → 打つ → 書式 → 挿入 → 保存 → 開き直す、の通し（窓なし）。
//! 画面の点から始め、`WriterApp` が呼ぶのと同じ関数（`page_point`・`Open::click_at`・`TextInput`）だけを通す。
//! 窓のイベント・焦点・メニューの開閉は通らない（gpui の `test-support` が要る）。

use std::path::PathBuf;

use ppew_wml::edit::{Edit, Pos};
use ppew_wml::model::{Block, Document, Paragraph, Run};
use ppew_wml::revisions::RevisionView;

use crate::Open;
use crate::autosave::Autosave;
use crate::caret_ui::page_point;
use crate::notices::Notices;
use crate::page_view::PX_PER_PT;
use crate::sections_ui::{Prompt, PromptKind};
use crate::styles_ui::{self, ListKind};
use crate::text_input::{Key, Para, TextInput};

const VIEW: RevisionView = RevisionView::AllMarkup;

/// 開いた文書と、紙の並べ方（列の数・倍率）。
struct Desk {
    o: Open,
    columns: usize,
    zoom: f32,
    path: PathBuf,
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Desk {
    /// 見本（スタイルと番号の部品がある .docx）の本文を `text` にして保存し、開き直したものを机に置く。
    fn new(name: &str, text: &str) -> Self {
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
                }],
                ..Default::default()
            })
        });
        let with = with.collect();
        assert!(input.edit_selection(|e, _, _| {
            let remove = e.document().body.len();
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
        let (w, h) = self.o.view.page_size_px();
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
        t.edit_selection(|e, _, to| crate::table_ui::insert_at(e, to + 1, 2, 2).map(|_| ()));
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

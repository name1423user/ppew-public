//! 本文のキャレット・選択の表示とクリックでの位置決め（WR-M3-11b-2b）。位置の計算は `ppew_wml::pagination::CaretMap`。
//! キャレットが画面の外へ出たら `follow` でスクロールする。
//! shortcut: ドラッグ中の自動スクロール・ダブルクリックの単語選択・キャレットの点滅は無い。

use gpui::{
    Bounds, Context, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Window, point, px,
    size,
};
use ppew_core::layout::TextRect;
use ppew_wml::edit::Pos;
use ppew_wml::model::Block;

use crate::page_view::PX_PER_PT;
use crate::sections_ui::PromptKind;
use crate::table_ui::{self, TableSel};
use crate::text_input::TextInput;
use crate::{CELL_LOCKED, Open, WriterApp};

/// 画面の点（px）→（ページ番号, そのページの左上からの pt）。`pages` は描いたページの [左, 上, 幅, 高さ]。
/// `nearest` はドラッグ中（どのページの上でもなければ一番近いページ）。`scale` は 1pt が何 px か。
pub fn page_point(
    pages: &[[f32; 4]],
    x: f32,
    y: f32,
    scale: f32,
    nearest: bool,
) -> Option<(usize, f32, f32)> {
    let away = |v: f32, from: f32, len: f32| (from - v).max(v - from - len).max(0.0);
    let (i, d, r) = pages
        .iter()
        .enumerate()
        .map(|(i, r)| (i, away(x, r[0], r[2]) + away(y, r[1], r[3]), r))
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    (nearest || d == 0.0).then(|| (i, (x - r[0]) / scale, (y - r[1]) / scale))
}

/// 追従するときに端との間に残す幅（px）。
const FOLLOW_MARGIN: f32 = 24.0;

/// 1軸の追従: キャレット `[at, at+len]` を表示域 `[from, from+size]` に入れるためにスクロール位置へ足す量
/// （下・右へ送るときは負。GPUI の offset と同じ向き）。
pub fn follow(from: f32, size: f32, at: f32, len: f32) -> f32 {
    let (lo, hi) = (from + FOLLOW_MARGIN, from + size - FOLLOW_MARGIN);
    if at < lo {
        lo - at
    } else if at + len > hi {
        // 表示域より大きいときは始まりを合わせる。
        (hi - at - len).max(lo - at)
    } else {
        0.0
    }
}

/// 1ページに重ねる印（単位 pt）。
#[derive(Default, Clone)]
pub struct PageMarks {
    pub selection: Vec<TextRect>,
    pub caret: Option<TextRect>,
    /// 選んでいる表のセル（枠を描く）。
    pub cell: Vec<TextRect>,
}

impl Open {
    /// ページごとの選択の四角とキャレット。組み直しが済んでいないときは何も出さない。
    pub(crate) fn marks(&self) -> Vec<PageMarks> {
        let mut out = vec![PageMarks::default(); self.view.page_count()];
        if self.shown_rev != self.input.rev {
            return out;
        }
        if self.cell.is_some() {
            for (page, m) in out.iter_mut().enumerate() {
                m.cell = self.selected_cell_rects(page);
            }
            return out;
        }
        let map = self.view.caret_map(self.input.editor().document());
        if self.input.has_selection() {
            let (from, to) = self.input.selection();
            for (page, r) in map.selection_rects(from, to) {
                if let Some(m) = out.get_mut(page) {
                    m.selection.push(r);
                }
            }
        } else if let Some((page, r)) = map.caret(self.input.head())
            && let Some(m) = out.get_mut(page)
        {
            m.caret = Some(r);
        }
        out
    }

    /// キャレット（選択中は動いている端）のページ番号と pt。組み直し前・表の中などは `None`。
    pub(crate) fn head_caret(&self) -> Option<(usize, TextRect)> {
        if self.shown_rev != self.input.rev {
            return None;
        }
        // セルを選んでいる間の追従先はそのセル。
        if self.cell.is_some() {
            return (0..self.view.page_count())
                .find_map(|p| Some((p, *self.selected_cell_rects(p).first()?)));
        }
        self.view
            .caret_map(self.input.editor().document())
            .caret(self.input.head())
    }

    fn selected_cell_rects(&self, page: usize) -> Vec<TextRect> {
        let TableSel { row, col } = self.table_sel;
        self.view
            .cells(page)
            .into_iter()
            .filter(|c| Some(c.block) == self.cell && (c.row, c.cell) == (row, col))
            .map(|c| c.rect)
            .collect()
    }

    /// IME の候補窓を出す位置: 段落の UTF-16 の `n` 文字目のキャレット（ページ番号と pt）。
    pub(crate) fn ime_caret(&self, n: usize) -> Option<(usize, TextRect)> {
        if self.shown_rev != self.input.rev {
            return None;
        }
        self.view
            .caret_map(self.input.editor().document())
            .caret(self.input.pos_at_utf16(n))
    }

    /// セルを選ぶ。本文のキャレットは表のブロックに置くので、本文の段落は指さない。
    pub(crate) fn select_cell(&mut self, block: usize, sel: TableSel) {
        self.input.click(Pos { block, offset: 0 }, false);
        self.cell = Some(block);
        self.table_sel = sel;
    }

    /// 本文のキャレットが表の上にあれば、前（無ければ後ろ）の段落の端へ戻す。
    pub(crate) fn leave_table(&mut self) {
        let body = &self.input.editor().document().body;
        let at = self.input.head().block;
        if matches!(body.get(at), Some(Block::Paragraph(_))) {
            return;
        }
        let is_para = |&b: &usize| matches!(body.get(b), Some(Block::Paragraph(_)));
        let len = |b: usize| match body.get(b) {
            Some(Block::Paragraph(p)) => p.runs.iter().map(|r| r.text.chars().count()).sum(),
            _ => 0,
        };
        let to = (0..at)
            .rev()
            .find(is_para)
            .map(|b| Pos {
                block: b,
                offset: len(b),
            })
            .or_else(|| {
                (at..body.len())
                    .find(is_para)
                    .map(|block| Pos { block, offset: 0 })
            });
        if let Some(p) = to {
            self.input.click(p, false);
        }
    }

    /// セルを選んでいて本文を変えられないときは、知らせを出して true。
    pub(crate) fn locked(&mut self) -> bool {
        let locked = self.cell.is_some();
        if locked {
            self.input.notice = Some(CELL_LOCKED.to_string());
        }
        locked
    }

    /// 文書を変える操作を1つ行う。セルを選んでいる間は `in_cell`（表の操作・元に戻す・欄の決定など、
    /// 本文のキャレットを使わないもの）だけ通す。行ったら true。
    pub(crate) fn apply(&mut self, in_cell: bool, f: impl FnOnce(&mut TextInput)) -> bool {
        if !in_cell && self.locked() {
            return false;
        }
        let blocks = self.input.editor().document().body.len();
        f(&mut self.input);
        // 元に戻すなどでブロックがずれたら、セルの選択は外す。残るなら実在するセルに寄せる。
        if let Some(b) = self.cell {
            let doc = self.input.editor().document();
            if doc.body.len() != blocks || !matches!(doc.body.get(b), Some(Block::Table(_))) {
                self.cell = None;
                self.leave_table();
            } else {
                self.table_sel = table_ui::clamp(doc, b, self.table_sel);
            }
        }
        true
    }

    /// ページの点を押した・ドラッグした。表のセルを押したら（`extend` でなければ）セルを選び、
    /// ほかは本文のキャレットを置く（`extend` は選択を広げる）。本文に置けたら true（ドラッグを始める）。
    pub(crate) fn click_at(&mut self, page: usize, x: f32, y: f32, extend: bool) -> bool {
        if self.shown_rev != self.input.rev {
            return false;
        }
        if !extend {
            let hit = self.view.cells(page).into_iter().find(|c| {
                let r = c.rect;
                (r.x..r.x + r.width).contains(&x) && (r.y..r.y + r.height).contains(&y)
            });
            if let Some(c) = hit {
                let sel = TableSel {
                    row: c.row,
                    col: c.cell,
                };
                self.select_cell(c.block, sel);
                return false;
            }
        }
        if self.cell.take().is_some() {
            self.leave_table();
        }
        let map = self.view.caret_map(self.input.editor().document());
        let Some(pos) = map.hit(page, x, y) else {
            return false;
        };
        self.input.click(pos, extend);
        true
    }
}

impl WriterApp {
    fn point_in_pages(&self, p: Point<Pixels>, nearest: bool) -> Option<(usize, f32, f32)> {
        let pages: Vec<[f32; 4]> = self
            .page_bounds
            .borrow()
            .iter()
            .map(|b| {
                [
                    f32::from(b.origin.x),
                    f32::from(b.origin.y),
                    f32::from(b.size.width),
                    f32::from(b.size.height),
                ]
            })
            .collect();
        let scale = PX_PER_PT * self.page_scale;
        page_point(&pages, f32::from(p.x), f32::from(p.y), scale, nearest)
    }

    /// `ime_caret` を画面の座標にする。描いていないページは `None`（OS 任せ）。
    // mutants: untested — 描いた位置（page_bounds）が要る。位置は ime_caret でテスト済み
    pub(crate) fn ime_bounds(&self, n: usize) -> Option<Bounds<Pixels>> {
        let (page, r) = self.open.as_ref()?.ime_caret(n)?;
        let b = *self.page_bounds.borrow().get(page)?;
        if b.size.width <= px(0.) {
            return None;
        }
        let scale = PX_PER_PT * self.page_scale;
        Some(Bounds::new(
            b.origin + point(px(r.x * scale), px(r.y * scale)),
            size(px(1.), px(r.height * scale)),
        ))
    }

    /// キャレットが画面の外ならスクロールする。位置は前の描画の `page_bounds` を使うので、
    /// まだ描いていないページは次の描画でやり直す。
    // mutants: untested — 描いた位置が要る。量は follow でテスト済み
    pub(crate) fn follow_caret(&mut self, window: &mut Window) {
        if !self.follow {
            return;
        }
        // 倍率か列の数が変わった直後は、紙の位置が前の大きさのまま。次の描画で追う。
        if self.relayout {
            window.request_animation_frame();
            return;
        }
        let Some((page, r)) = self.open.as_ref().and_then(Open::head_caret) else {
            self.follow = false;
            return;
        };
        let painted = self.page_bounds.borrow().get(page).copied();
        let Some(b) = painted.filter(|b| b.size.width > px(0.)) else {
            // render 中の cx.notify() は次の描画を予約しないので、フレームを頼む。
            window.request_animation_frame();
            return;
        };
        self.follow = false;
        let scale = PX_PER_PT * self.page_scale;
        let view = self.scroll.bounds();
        let dx = follow(
            f32::from(view.origin.x),
            f32::from(view.size.width),
            f32::from(b.origin.x) + r.x * scale,
            1.0,
        );
        let dy = follow(
            f32::from(view.origin.y),
            f32::from(view.size.height),
            f32::from(b.origin.y) + r.y * scale,
            r.height * scale,
        );
        if dx != 0.0 || dy != 0.0 {
            self.scroll
                .set_offset(self.scroll.offset() + point(px(dx), px(dy)));
        }
    }

    // mutants: untested — GPUI のマウスの配線（座標は page_point、位置決めは click_at でテスト済み）
    pub(crate) fn body_mouse_down(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // セルの文字の欄は、紙を押したら決定する（変換中は決定できないので残る）。
        if !self.reader.on
            && self
                .prompt
                .as_ref()
                .is_some_and(|p| matches!(p.kind, PromptKind::CellText(..)))
        {
            self.prompt_key("enter", false, cx);
        }
        // 閲覧モードは選べない。ほかの入力の帯が開いている間はそちらが優先（Esc・決定で閉じる）。
        if self.reader.on || self.prompt.is_some() {
            return;
        }
        let Some((page, x, y)) = self.point_in_pages(e.position, false) else {
            return;
        };
        window.focus(&self.focus, cx);
        self.palette = None;
        if let Some(b) = self.find.as_mut() {
            b.active = false;
        }
        if let Some(o) = self.open.as_mut() {
            o.input.clear_notice();
            self.dragging = o.click_at(page, x, y, e.modifiers.shift);
        }
        cx.notify();
    }

    // mutants: untested — 同上
    pub(crate) fn body_mouse_move(
        &mut self,
        e: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.dragging {
            return;
        }
        // ウィンドウの外で離したのを取りこぼしたら終える。
        if e.pressed_button != Some(MouseButton::Left) {
            self.dragging = false;
            return;
        }
        let at = self.point_in_pages(e.position, true);
        if let (Some(o), Some((page, x, y))) = (self.open.as_mut(), at)
            && o.click_at(page, x, y, true)
        {
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autosave::Autosave;
    use crate::notices::Notices;

    #[test]
    fn page_point_picks_the_page_under_the_pointer() {
        let pages = [[10.0, 20.0, 100.0, 200.0], [10.0, 240.0, 100.0, 200.0]];
        assert_eq!(
            page_point(&pages, 30.0, 260.0, 2.0, false),
            Some((1, 10.0, 10.0))
        );
        // 隙間は押しても何もしない。ドラッグ中は近いページへ。
        assert_eq!(page_point(&pages, 30.0, 225.0, 2.0, false), None);
        assert_eq!(
            page_point(&pages, 30.0, 225.0, 2.0, true).map(|p| p.0),
            Some(0)
        );
        assert_eq!(page_point(&[], 0.0, 0.0, 1.0, true), None);
    }

    #[test]
    fn follow_scrolls_only_when_outside() {
        assert_eq!(follow(100.0, 500.0, 300.0, 20.0), 0.0);
        // 上に出たら下げ、下に出たら上げる。
        assert_eq!(follow(100.0, 500.0, 50.0, 20.0), 74.0);
        assert_eq!(follow(100.0, 500.0, 700.0, 20.0), -144.0);
        // 表示域より大きいときは始まりを合わせる。
        assert_eq!(follow(0.0, 100.0, 200.0, 300.0), -176.0);
    }

    #[test]
    fn head_caret_is_given_even_with_selection() {
        let mut input = TextInput::new_blank();
        input.insert("abc");
        let mut o = Open::new(Autosave::new_document(), Notices::default(), input);
        o.input.select(
            Pos {
                block: 0,
                offset: 0,
            },
            Pos {
                block: 0,
                offset: 2,
            },
        );
        assert!(o.head_caret().is_some());
        o.input.insert("q");
        assert!(o.head_caret().is_none());
    }

    #[test]
    fn ime_caret_follows_utf16_position() {
        let mut input = TextInput::new_blank();
        input.insert("a😀bc");
        let mut o = Open::new(Autosave::new_document(), Notices::default(), input);
        let x = |o: &Open, n| o.ime_caret(n).expect("キャレット").1.x;
        // 😀 は UTF-16 で2つ。3 は絵文字の後ろ、途中の 2 は手前に寄せる。
        assert_eq!(
            o.input.pos_at_utf16(3),
            Pos {
                block: 0,
                offset: 2
            }
        );
        assert_eq!(
            o.input.pos_at_utf16(2),
            Pos {
                block: 0,
                offset: 1
            }
        );
        assert_eq!(o.input.pos_at_utf16(99), o.input.head());
        assert!(x(&o, 0) < x(&o, 1) && x(&o, 1) < x(&o, 3));
        o.input.insert("q");
        assert!(o.ime_caret(0).is_none());
    }

    #[test]
    fn click_places_caret_and_shift_click_selects() {
        let mut input = TextInput::new_blank();
        input.insert("abcdef\nxyz");
        let mut o = Open::new(Autosave::new_document(), Notices::default(), input);
        let at = |offset| Pos { block: 0, offset };
        let spot = |o: &mut Open, p: Pos| {
            o.input.select(p, p);
            let m = o.marks();
            let r = m[0].caret.expect("キャレット");
            (r.x, r.y + r.height / 2.0)
        };
        let (x2, y2) = spot(&mut o, at(2));
        let (x5, y5) = spot(&mut o, at(5));
        assert!(o.click_at(0, x2, y2, false));
        assert_eq!(o.input.selection(), (at(2), at(2)));
        assert!(o.click_at(0, x5, y5, true));
        assert_eq!(o.input.selection(), (at(2), at(5)));
        let m = o.marks();
        assert!(m[0].caret.is_none());
        assert!((m[0].selection[0].width - (x5 - x2)).abs() < 0.01);
        // 組み直し前は古い配置を使わない。
        o.input.insert("q");
        assert!(o.marks()[0].caret.is_none());
        assert!(!o.click_at(0, x2, y2, false));
    }
}

#[cfg(test)]
mod cell_tests {
    use super::*;
    use crate::autosave::Autosave;
    use crate::notices::Notices;
    use crate::sections_ui::Prompt;
    use crate::table_ui::cell_text;

    /// 本文「前」の後ろに 2×2 の表。
    fn open() -> Open {
        let mut input = TextInput::new_blank();
        input.insert("前");
        assert!(input.edit_selection(|e, _, _| e.insert_table(1, 2, 2)));
        Open::new(Autosave::new_document(), Notices::default(), input)
    }

    fn click(o: &mut Open, row: usize, cell: usize) -> bool {
        let c = o
            .view
            .cells(0)
            .into_iter()
            .find(|c| (c.row, c.cell) == (row, cell))
            .expect("セル");
        let r = c.rect;
        o.click_at(0, r.x + r.width / 2.0, r.y + r.height / 2.0, false)
    }

    #[test]
    fn clicking_a_cell_selects_it_and_body_stays_unchanged() {
        let mut o = open();
        for (row, col) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            // セルを押したときはドラッグを始めない。
            assert!(!click(&mut o, row, col));
            assert_eq!((o.cell, o.table_sel), (Some(1), TableSel { row, col }));
            assert_eq!(o.marks()[0].cell.len(), 1);
            assert!(o.marks()[0].caret.is_none());
        }
        let rev = o.input.rev;
        assert!(!o.apply(false, |t| t.commit("x")));
        assert!(!o.apply(false, |t| t.paste(Some("x"), true)));
        assert!(!o.apply(false, |t| t.key(crate::text_input::Key::Backspace, false)));
        assert_eq!(o.input.rev, rev);
        assert_eq!(o.input.text(), "前");
        assert!(o.input.notice.is_some());
        // 表の外を押すと選択が外れて本文のキャレットになる。
        assert!(o.click_at(0, 80.0, 75.0, false));
        assert!(o.cell.is_none() && o.input.head().block == 0);
    }

    #[test]
    fn a_cell_of_a_reopened_docx_can_still_be_typed_into() {
        // 保存した表は読み直すとセルに `tcPr`（`Block::Other`）が付く。
        let dir = std::env::temp_dir().join(format!("ppew-writer-cell-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cell.docx");
        let mut o = open();
        o.save
            .save_as(path.clone(), o.input.editor(), o.input.rev)
            .unwrap();
        let cell = TableSel { row: 0, col: 1 };
        for text in ["い", "う"] {
            let (doc, save) = Autosave::open(path.clone()).unwrap();
            let mut o = Open::new(save, Notices::default(), TextInput::new(doc, false));
            click(&mut o, cell.row, cell.col);
            let Some(Block::Table(t)) = o.input.editor().document().body.get(1) else {
                panic!("表")
            };
            assert!(matches!(t.rows[0].cells[1][0], Block::Other(_)));
            let mut p = Prompt::open(o.input.editor().document(), PromptKind::CellText(1, 0, 1));
            p.input = ppew_ui::line_input::LineInput::new(text.to_string());
            assert!(o.apply(true, |t| p.commit_into(t, "A")));
            assert_eq!(o.input.notice, None);
            o.save.save(o.input.editor(), o.input.rev).unwrap();
            let (doc, _) = Autosave::open(path.clone()).unwrap();
            assert_eq!(cell_text(&doc, 1, cell), text);
            let Some(Block::Table(t)) = doc.body.get(1) else {
                panic!("表")
            };
            assert!(matches!(t.rows[0].cells[1][0], Block::Other(_)));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cell_prompt_writes_the_cell_only_when_changed() {
        let mut o = open();
        click(&mut o, 1, 1);
        let kind = PromptKind::CellText(1, 1, 1);
        let p = Prompt::open(o.input.editor().document(), kind);
        let rev = o.input.rev;
        assert!(o.apply(true, |t| p.commit_into(t, "A")));
        assert_eq!(o.input.rev, rev);
        let mut p = Prompt::open(o.input.editor().document(), kind);
        p.input.replace(None, "い");
        assert!(o.apply(true, |t| p.commit_into(t, "A")));
        let doc = o.input.editor().document();
        assert_eq!(cell_text(doc, 1, TableSel { row: 1, col: 1 }), "い");
        assert_eq!(o.input.text(), "前");
        assert_eq!(o.cell, Some(1));
        // 表を入れる前まで戻すと、セルの選択は外れる。
        assert!(o.apply(true, TextInput::undo));
        assert!(o.apply(true, TextInput::undo));
        assert!(o.cell.is_none() && o.input.head().block == 0);
    }
}

//! 本文と表のセルの中のキャレット・選択の表示とクリックでの位置決め（WR-M3-11b-2b）。位置の計算は `ppew_wml::pagination::CaretMap`。
//! キャレットが画面の外へ出たら `follow` でスクロールする。
//! shortcut: ドラッグ中の自動スクロール・キャレットの点滅は無い。

use std::time::{Duration, Instant};

use gpui::{
    Bounds, Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    Window, point, px, size,
};
use ppew_core::layout::TextRect;
use ppew_wml::cell_edit::CellAt;
use ppew_wml::edit::Pos;
use ppew_wml::model::{Block, Run, Wrap};
use ppew_wml::pagination::CaretMap;

use crate::find_replace::Match;
use crate::image_ui;
use crate::page_view::PX_PER_PT;
use crate::screen::Menu;
use crate::{Open, WriterApp, ui_layout};

/// 段落の `offset` 文字目にあるリンクの行き先（端も含む。画像は除く）。
fn link_at(runs: &[Run], offset: usize) -> Option<String> {
    let mut start = 0;
    runs.iter().find_map(|r| {
        let end = start + r.text.chars().count();
        let hit = (start..=end).contains(&offset);
        start = end;
        if !hit {
            return None;
        }
        let md = r.md_link.as_ref().filter(|l| !l.image).map(|l| &l.url);
        md.or(r.link.as_ref().and_then(|l| l.url.as_ref())).cloned()
    })
}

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
    /// 検索の一致（薄い色）。
    pub hits: Vec<TextRect>,
    pub caret: Option<TextRect>,
    /// キャレットのある表のセル（枠を描く）。
    pub cell: Vec<TextRect>,
}

/// 検索の一致の色を付ける所。長い文書では時間がかかるので、数フレームに分けて溜める。
#[derive(Default)]
pub struct HitRects {
    /// 作ったときの文書と一致。
    rev: u64,
    hits: Vec<Match>,
    /// 作り始めたときの「いまの一致」。途中で「次へ」を押しても、数える起点は変えない。
    from: usize,
    done: usize,
    rects: Vec<(usize, TextRect)>,
}

impl Open {
    /// 一致の場所を `budget` の間だけ進める。`from` 番目（いまの一致）から順に。残りがあれば true。
    pub(crate) fn sync_hits(&mut self, hits: &[Match], from: usize, budget: Duration) -> bool {
        let old = &self.hits;
        if old.rev != self.shown_rev || old.hits != hits {
            self.hits = HitRects {
                rev: self.shown_rev,
                hits: hits.to_vec(),
                from,
                ..Default::default()
            };
        }
        let (n, began) = (hits.len(), Instant::now());
        if self.hits.done >= n {
            return false;
        }
        let mut now = std::mem::take(&mut self.hits);
        // 組み直し前は進めない。同じセル（本文）の一致が続く間は、位置の計算を使い回す。
        let mut map = None;
        // 1回に必ず1件は進める。
        while self.shown_rev == self.input.rev && now.done < n {
            let m = hits[(now.from + now.done) % n];
            if map.as_ref().is_none_or(|(c, _)| *c != m.cell) {
                map = Some((m.cell, self.map_in(m.cell)));
            }
            if let Some((_, Some(map))) = &map {
                now.rects.extend(map.selection_rects(m.from, m.to));
            }
            now.done += 1;
            if began.elapsed() >= budget {
                break;
            }
        }
        let more = now.done < n;
        self.hits = now;
        more
    }

    /// 編集の行き先（本文かセルの中）の位置の計算。組み直しが済んでいないときは `None`。
    pub(crate) fn caret_map(&self) -> Option<CaretMap<'_>> {
        self.map_in(self.input.cell())
    }

    fn map_in(&self, cell: Option<CellAt>) -> Option<CaretMap<'_>> {
        if self.shown_rev != self.input.rev {
            return None;
        }
        let doc = self.input.editor().document();
        match cell {
            Some(at) => self.view.cell_map(doc, at),
            None => Some(self.view.caret_map(doc)),
        }
    }

    /// ページごとの選択の四角とキャレット。組み直しが済んでいないときは何も出さない。
    pub(crate) fn marks(&self) -> Vec<PageMarks> {
        let mut out = vec![PageMarks::default(); self.view.page_count()];
        let Some(map) = self.caret_map() else {
            return out;
        };
        if self.hits.rev == self.shown_rev {
            for &(page, r) in &self.hits.rects {
                if let Some(m) = out.get_mut(page) {
                    m.hits.push(r);
                }
            }
        }
        if let Some(at) = self.input.cell() {
            for (page, m) in out.iter_mut().enumerate() {
                m.cell = self.cell_rects(page, at);
            }
        }
        let picked = self.input.picked_cells();
        if !picked.is_empty() {
            for (page, m) in out.iter_mut().enumerate() {
                let rects = picked.iter().flat_map(|&at| self.cell_rects(page, at));
                m.selection.extend(rects);
            }
        } else if self.input.has_selection() {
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

    /// キャレット（選択中は動いている端）のページ番号と pt。組み直し前などは `None`。
    pub(crate) fn head_caret(&self) -> Option<(usize, TextRect)> {
        self.caret_map()?.caret(self.input.head())
    }

    fn cell_rects(&self, page: usize, at: CellAt) -> Vec<TextRect> {
        self.view
            .cells(page)
            .into_iter()
            .filter(|c| (c.block, c.row, c.cell) == (at.block, at.row, at.cell))
            .map(|c| c.rect)
            .collect()
    }

    /// IME の候補窓を出す位置: 段落の UTF-16 の `n` 文字目のキャレット（ページ番号と pt）。
    pub(crate) fn ime_caret(&self, n: usize) -> Option<(usize, TextRect)> {
        self.caret_map()?.caret(self.input.pos_at_utf16(n))
    }

    fn cell_under(&self, page: usize, x: f32, y: f32) -> Option<CellAt> {
        let hit = self.view.cells(page).into_iter().find(|c| {
            let r = c.rect;
            (r.x..r.x + r.width).contains(&x) && (r.y..r.y + r.height).contains(&y)
        });
        hit.map(|c| CellAt {
            block: c.block,
            row: c.row,
            cell: c.cell,
        })
    }

    /// 右クリックした所。選択の外ならキャレットを移す（中なら選択を保つ。`keep` は動かさない）。
    /// そこがリンクなら行き先を返す。
    fn right_click_at(&mut self, page: usize, x: f32, y: f32, keep: bool) -> Option<String> {
        let cell = self.cell_under(page, x, y);
        let pos = self.map_in(cell)?.hit(page, x, y)?;
        let (from, to) = self.input.selection();
        let inside =
            self.input.has_selection() && cell == self.input.cell() && (from..=to).contains(&pos);
        if !keep && !inside {
            self.input.click_in(cell, pos);
        }
        let doc = self.input.editor().document();
        let blocks = match cell {
            Some(at) => at.blocks(doc)?,
            None => &doc.body,
        };
        let Some(Block::Paragraph(p)) = blocks.get(pos.block) else {
            return None;
        };
        link_at(&p.runs, pos.offset)
    }

    /// ページの点を押した・ドラッグした。押した所がセルの中ならセルの中に、ほかは本文にキャレットを置く。
    /// `extend` はいまの行き先の中で選択を広げる。置けたら true（ドラッグを始める）。
    pub(crate) fn click_at(&mut self, page: usize, x: f32, y: f32, extend: bool) -> bool {
        // 同じ表の別のセルまで引いたら、セルをまとめて選ぶ。
        if extend
            && let (Some(at), Some(over)) = (self.input.cell(), self.cell_under(page, x, y))
            && at.block == over.block
        {
            let other = (over.row, over.cell) != (at.row, at.cell);
            self.input
                .set_cell_end(other.then_some((over.row, over.cell)));
            if other {
                return true;
            }
        }
        let cell = if extend {
            self.input.cell()
        } else {
            self.cell_under(page, x, y)
        };
        let Some(pos) = self.map_in(cell).and_then(|m| m.hit(page, x, y)) else {
            return false;
        };
        if extend {
            self.input.click(pos, true);
        } else {
            self.input.click_in(cell, pos);
        }
        true
    }
}

/// 画像を動かし始めたと見なす距離（pt）。
const DRAG_PT: f32 = 3.0;
const EMU_PER_PT: f32 = 12_700.0;

/// 掴んでいる画像と、掴んだ紙の点。
pub(crate) struct ImageDrag {
    page: usize,
    x: f32,
    y: f32,
    block: usize,
    run: usize,
}

impl Open {
    /// 点にある本文の画像を選ぶ（キャレットをその位置へ）。
    fn grab_picture(&mut self, page: usize, x: f32, y: f32) -> Option<(usize, usize)> {
        if self.shown_rev != self.input.rev {
            return None;
        }
        let (block, run) = self.view.picture_at(page, x, y)?;
        let doc = self.input.editor().document();
        if !image_ui::images_in(doc, block).contains(&run) {
            return None;
        }
        let Some(Block::Paragraph(p)) = doc.body.get(block) else {
            return None;
        };
        let offset = p
            .runs
            .iter()
            .take(run)
            .map(|r| r.text.chars().count())
            .sum();
        self.input.click_in(None, Pos { block, offset });
        self.input.pick_picture(run);
        Some((block, run))
    }

    /// 掴んだ画像を離した所。行内の画像は離した所の文字の間へ、浮動の画像はドラッグした分だけ動かす。
    fn drop_target(&self, d: &ImageDrag, page: usize, x: f32, y: f32) -> Option<Drop> {
        let (_, _, wrap) = image_ui::info(self.input.editor().document(), d.block, d.run)?;
        if wrap != Wrap::Inline {
            // shortcut: 浮動の画像は同じページの中だけで動かす。
            let emu = |v: f32| (v * EMU_PER_PT) as i64;
            return (page == d.page).then(|| Drop::Nudge(emu(x - d.x), emu(y - d.y)));
        }
        // 表の中へは動かさない。
        if self.cell_under(page, x, y).is_some() {
            return None;
        }
        self.map_in(None)?.hit(page, x, y).map(Drop::Move)
    }
}

enum Drop {
    Nudge(i64, i64),
    Move(Pos),
}

impl WriterApp {
    /// 検索の帯の一致に色を付ける分を少し進める（帯が無ければ消す）。
    pub(crate) fn sync_hits(&mut self, window: &mut Window) {
        let Some(o) = self.open.as_mut() else { return };
        let bar = self.find.as_ref();
        let (hits, cur) = bar.map_or((&[][..], 0), |b| (&b.hits[..], b.cur));
        if o.sync_hits(hits, cur, Duration::from_millis(6)) {
            window.request_animation_frame();
        }
    }

    /// 表・画像の帯が出入りしても、紙の見える位置を動かさない（押した所とポインターがずれる）。
    pub(crate) fn hold_pages(&mut self) {
        let shown =
            !self.reader.on && (self.table_target().is_some() || self.image_target().is_some());
        if std::mem::replace(&mut self.object_bar_shown, shown) == shown || self.reader.on {
            return;
        }
        let h = px(ui_layout::OBJECT_BAR_H);
        let dy = if shown { -h } else { h };
        self.scroll
            .set_offset(self.scroll.offset() + point(px(0.), dy));
        // 紙の欄の位置が変わるので、キャレットを追うのは次の描画で。
        self.relayout = true;
    }

    pub(crate) fn point_in_pages(
        &self,
        p: Point<Pixels>,
        nearest: bool,
    ) -> Option<(usize, f32, f32)> {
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
        self.image_drag = None;
        if let Some(o) = self.open.as_mut()
            && !e.modifiers.shift
            && let Some((block, run)) = o.grab_picture(page, x, y)
        {
            o.input.clear_notice();
            self.image_run = Some(run);
            self.image_drag = Some(ImageDrag {
                page,
                x,
                y,
                block,
                run,
            });
            self.dragging = false;
        } else if let Some(o) = self.open.as_mut() {
            o.input.clear_notice();
            self.dragging = o.click_at(page, x, y, e.modifiers.shift);
            // ダブルクリックは単語、トリプルクリックは段落。そのあとのドラッグでは広げない。
            if self.dragging && !e.modifiers.shift && e.click_count > 1 {
                if e.click_count == 2 {
                    o.input.select_word();
                } else {
                    o.input.select_paragraph();
                }
                self.dragging = false;
            }
        }
        self.follow_section();
        cx.notify();
    }

    // mutants: untested — GPUI の配線（窓のテストで確かめる）
    pub(crate) fn body_context_menu(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prompt.is_some() {
            return;
        }
        let Some((page, x, y)) = self.point_in_pages(e.position, false) else {
            return;
        };
        self.palette = None;
        self.dragging = false;
        let reader = self.reader.on;
        let Some(o) = self.open.as_mut() else { return };
        o.input.clear_notice();
        self.context_link = o.right_click_at(page, x, y, reader);
        self.follow_section();
        // 開いている別のプルダウンは閉じてから開く。
        self.menu = None;
        self.toggle_menu(Menu::Context(e.position), window, cx);
        // 紙の枠が押した所へ焦点を取り返さないように（Esc・↑↓をメニューで受ける）。
        window.prevent_default();
    }

    // mutants: untested — 同上
    pub(crate) fn body_mouse_up(
        &mut self,
        e: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dragging = false;
        let Some(drag) = self.image_drag.take() else {
            return;
        };
        let Some((page, x, y)) = self.point_in_pages(e.position, true) else {
            return;
        };
        let (dx, dy) = (x - drag.x, y - drag.y);
        // 手ぶれは押しただけとして扱う。
        if page == drag.page && dx.abs() < DRAG_PT && dy.abs() < DRAG_PT {
            return;
        }
        let Some(to) = self
            .open
            .as_ref()
            .and_then(|o| o.drop_target(&drag, page, x, y))
        else {
            return;
        };
        let (block, run) = (drag.block, drag.run);
        let mut moved = None;
        self.act(cx, |t| match to {
            Drop::Nudge(dx, dy) => {
                t.edit_document(|e| e.nudge_image(block, run, dx, dy));
                t.pick_picture(run);
            }
            Drop::Move(to) => {
                t.edit_document(|e| e.move_image(block, run, to).map(|r| moved = Some(r)));
                // 移した画像を選んだままにする。
                if let Some(run) = moved {
                    t.select(to, to);
                    t.pick_picture(run);
                }
            }
        });
        if moved.is_some() {
            self.image_run = moved;
        }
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
    use crate::text_input::TextInput;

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

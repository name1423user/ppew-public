//! コピー・切り取り・貼り付け・複製と、選んだ図形の削除（⌘C / ⌘X / ⌘V / ⌘D、Delete）。
//! 図形はこの資料の中だけで写せる（外のアプリへは中の文字）。外からは文字と画像を貼れる。

use gpui::{ClipboardEntry, ClipboardItem, Context};
use ppew_core::clip_table::ClipTable;
use ppew_core::edit::{Op, ShapeAddr};
use ppew_core::model::{Shape, ShapeKind};
use ppew_slides::insert::{self as ins, Insert};
use ppew_slides::selection_transform::Selection;

use super::{Phase, Viewer};

impl Viewer {
    /// 扱ったら真。
    pub(super) fn clipboard_key(
        &mut self,
        key: &str,
        secondary: bool,
        other_mods: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.reading() || !matches!(self.phase, Phase::Ready(_)) {
            return false;
        }
        let command = secondary && !other_mods;
        if let Some(line) = &mut self.line {
            // 1行の入力欄は貼り付けだけ。
            if !(command && key == "v") || line.input.is_composing() {
                return false;
            }
            if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                line.input.replace(None, &text);
                self.line_changed(cx);
            }
            return true;
        }
        let Phase::Ready(doc) = &self.phase else {
            return false;
        };
        if doc.text.as_ref().is_some_and(|e| e.marked.is_some()) {
            return false; // 変換中は IME に任せる
        }
        let editing = doc.text.is_some();
        match key {
            "c" if command => self.copy(cx),
            "x" if command => {
                if self.copy(cx) {
                    if editing {
                        self.text_do(|e, c, now| e.delete(c, now), cx);
                    } else {
                        self.delete_shapes(cx);
                    }
                }
                true
            }
            "v" if command => {
                self.paste(cx);
                true
            }
            // 一覧を選んでいて図形を選んでいなければ、スライドに効く。
            "d" if command && !editing && self.list_active && doc.selection.is_empty() => {
                self.duplicate_slide(cx);
                self.list_active = true;
                true
            }
            "delete" | "backspace"
                if !secondary && !editing && self.list_active && doc.selection.is_empty() =>
            {
                self.delete_slide(cx);
                self.list_active = true;
                true
            }
            "d" if command && !editing => {
                let shapes = self.selected_shapes();
                self.paste_shapes(&shapes, cx);
                true
            }
            "delete" | "backspace" if !secondary && !editing => self.delete_shapes(cx),
            _ => false,
        }
    }

    pub(super) fn selected_shapes(&self) -> Vec<Shape> {
        let Phase::Ready(doc) = &self.phase else {
            return Vec::new();
        };
        let Some(slide) = doc.slide() else {
            return Vec::new();
        };
        let mut picked = doc.selection.shapes.clone();
        picked.sort_unstable();
        picked
            .iter()
            .filter_map(|&i| slide.shapes.get(i).cloned())
            .collect()
    }

    /// 選んでいる文字、または図形をコピーする。何かコピーしたら真。
    fn copy(&mut self, cx: &mut Context<Self>) -> bool {
        let now = self.now_ms();
        let shapes = self.selected_shapes();
        let Phase::Ready(doc) = &mut self.phase else {
            return false;
        };
        if let Some(ed) = &doc.text {
            let (a, b) = ed.selection();
            if a == b {
                return false;
            }
            let range =
                ed.ime_offset_of(&doc.presentation, a)..ed.ime_offset_of(&doc.presentation, b);
            let (text, _) = ed.ime_text_for(&doc.presentation, &range);
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            return true;
        }
        if shapes.is_empty() {
            return false;
        }
        let text = shapes.iter().map(shape_text).collect::<Vec<_>>().join("\n");
        let tag = format!("ppew-slides-shapes:{}:{now}", doc.path.display());
        cx.write_to_clipboard(ClipboardItem::new_string_with_metadata(text, tag.clone()));
        doc.clip = Some((tag, shapes));
        true
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let editing = doc.text.is_some();
        if !editing
            && let Some((tag, shapes)) = &doc.clip
            && item.metadata() == Some(tag)
        {
            let shapes = shapes.clone();
            self.paste_shapes(&shapes, cx);
            return;
        }
        if !editing && let Some(t) = item.metadata().and_then(|m| ClipTable::decode(m)) {
            self.insert(Insert::CopiedTable(Box::new(t)), cx);
            return;
        }
        if let Some(text) = item.text().filter(|t| !t.is_empty()) {
            if !editing {
                // 文字だけを貼る所が無いので、テキストボックスを足して入れる。
                self.insert(Insert::Text, cx);
            }
            self.text_do(|e, c, now| e.insert(c, &text, now), cx);
            return;
        }
        let image = item.into_entries().find_map(|e| match e {
            ClipboardEntry::Image(i) => Some(i.bytes),
            _ => None,
        });
        match image.map(ins::check_image) {
            Some(Ok(img)) => self.insert(Insert::Image(img), cx),
            Some(Err(why)) => self.notify(why, true, cx),
            None => {}
        }
    }

    pub(super) fn paste_shapes(&mut self, shapes: &[Shape], cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let slide = doc.current;
        let Some((ops, picked)) = ins::paste_ops(&doc.presentation, slide, shapes) else {
            return;
        };
        self.edit(ops, cx);
        if let Phase::Ready(doc) = &mut self.phase
            && doc
                .slide()
                .is_some_and(|s| picked.iter().all(|&i| i < s.shapes.len()))
        {
            doc.selection.shapes = picked;
            doc.cells = None;
        }
    }

    /// 選んでいる図形を消す。消す物があれば真。
    pub(super) fn delete_shapes(&mut self, cx: &mut Context<Self>) -> bool {
        let Phase::Ready(doc) = &self.phase else {
            return false;
        };
        let mut picked = doc.selection.shapes.clone();
        // セルの範囲を選んでいる間は、表ごと消さない。
        if picked.is_empty() || doc.gesture.is_some()
            // 1マス（押して覚えただけ）なら表ごと消してよい。
            || doc.cells.as_ref().is_some_and(|(_, r)| r.first != r.last)
        {
            return false;
        }
        // 後ろから消せば、残りの番号がずれない。
        picked.sort_unstable_by(|a, b| b.cmp(a));
        let ops = picked
            .into_iter()
            .map(|i| Op::DeleteShape {
                shape: ShapeAddr::top(doc.current, i),
            })
            .collect();
        self.edit(ops, cx);
        if let Phase::Ready(doc) = &mut self.phase {
            doc.selection = Selection::default();
            doc.cells = None;
        }
        true
    }
}

/// 外のアプリへ渡す図形の中の文字（無ければ名前）。
fn shape_text(shape: &Shape) -> String {
    let body = match &shape.kind {
        ShapeKind::Geometry(g) => g.text.as_ref(),
        _ => None,
    };
    let text = body.map_or_else(String::new, |b| {
        b.paragraphs
            .iter()
            .map(ppew_slides::text_editing::paragraph_text)
            .collect::<Vec<_>>()
            .join("\n")
    });
    if text.is_empty() {
        shape.name.clone()
    } else {
        text
    }
}

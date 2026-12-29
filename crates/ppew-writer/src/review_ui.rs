//! コメント・目次・脚注・変更履歴の表示のコマンド（WR-M4-1b・3b・4b・5b）。配線だけ。
//! 決まりは `revisions_ui`・`comments_ui`・`toc_ui`・`footnotes_ui` に書いてテスト済み。
// mutants: untested — 配線だけ

use gpui::Context;
use ppew_ui::line_input::LineInput;
use ppew_wml::cell_edit::CellAt;
use ppew_wml::edit::Editor;
use ppew_wml::edit::Pos;
use ppew_wml::model::PageField;

use crate::command_palette::Command;
use crate::sections_ui::PromptKind;
use crate::{WriterApp, outline, revisions_ui, toc_ui};

impl WriterApp {
    /// この章のコマンドを実行する（該当しなければ false）。
    pub(crate) fn run_review_command(&mut self, c: Command, cx: &mut Context<Self>) -> bool {
        match c {
            Command::AddComment => {
                if let Some(o) = self.open.as_ref() {
                    let (a, b) = o.input.selection();
                    self.open_prompt(PromptKind::NewComment(a, b), cx);
                }
            }
            Command::ToggleMargin => self.margin_open = !self.margin_open,
            Command::ToggleResolved => self.show_resolved = !self.show_resolved,
            Command::NextMark => self.step_mark(true),
            Command::PrevMark => self.step_mark(false),
            Command::CycleRevisionView => {
                self.rev_view = revisions_ui::next_view(self.rev_view);
                let v = self.rev_view;
                if let Some(o) = self.open.as_mut() {
                    o.refresh(v);
                }
            }
            Command::ToggleTracking => {
                let author = self.author_name();
                if let Some(o) = self.open.as_mut() {
                    let on = o.input.is_tracking();
                    o.input.set_tracking((!on).then_some(author.as_str()));
                }
            }
            Command::SetAuthor => {
                self.open_prompt(PromptKind::Author, cx);
                if let Some(p) = self.prompt.as_mut() {
                    p.input = LineInput::new(self.author.clone());
                    p.input.select_all();
                    p.input.end();
                }
            }
            Command::AcceptAllRevisions => {
                self.act(cx, |t| {
                    t.edit_document(|e| e.accept_all_revisions());
                });
            }
            Command::RejectAllRevisions => {
                self.act(cx, |t| {
                    t.edit_document(|e| e.reject_all_revisions());
                });
            }
            Command::InsertToc => {
                let pages = self.page_table();
                self.act(cx, |t| {
                    let head = t.head();
                    let mut n = 0;
                    if t.edit_body(|e, _, _| toc_ui::insert(e, head.block, &pages).map(|m| n = m)) {
                        // キャレットは、いた段落に付いていく（目次の後ろへ）。
                        let at = Pos {
                            block: head.block + n,
                            ..head
                        };
                        t.select(at, at);
                    }
                });
            }
            Command::UpdateToc => {
                let pages = self.page_table();
                self.act(cx, |t| {
                    let (cell, head, (a, b)) = (t.cell(), t.head(), t.selection());
                    let mut done = None;
                    if t.edit_document(|e| toc_ui::update(e, &pages).map(|d| done = d))
                        && let Some((old, n)) = done
                    {
                        // 見出しの数が変わっても、キャレットと選択はいた段落に付いていく。
                        let moved = |i: usize| {
                            if i >= old.end {
                                i - old.len() + n
                            } else if i >= old.start {
                                i.min(old.start + n.saturating_sub(1))
                            } else {
                                i
                            }
                        };
                        let pos = |p: Pos| Pos {
                            block: moved(p.block),
                            ..p
                        };
                        let anchor = if head == a { b } else { a };
                        match cell {
                            // セルの中の番号は変わらない。表の位置だけ直す。
                            Some(c) => {
                                let c = CellAt {
                                    block: moved(c.block),
                                    ..c
                                };
                                t.click_in(Some(c), anchor);
                                t.click(head, true);
                            }
                            None => t.select(pos(anchor), pos(head)),
                        }
                    }
                });
            }
            Command::TidyHeadings => self.tidy_scan(cx),
            Command::FigureCaption | Command::TableCaption => {
                let field = if c == Command::TableCaption {
                    PageField::SeqTable
                } else {
                    PageField::SeqFigure
                };
                self.act(cx, |t| {
                    let block = t.body_block();
                    // 表の中からでも入る（表の上・下の本文に置き、キャレットを題の所へ移す）
                    t.leave_cell();
                    let mut at = None;
                    t.edit_document(|e| e.insert_caption(block, field).map(|p| at = Some(p)));
                    if let Some(p) = at {
                        t.select(p, p);
                    }
                });
            }
            Command::UpdateCaptions => {
                // 0件でも操作にすると未保存になるので、写しで先に数える。
                let none = self.open.as_ref().is_some_and(|o| {
                    let doc = o.input.editor().document().clone();
                    matches!(Editor::new(doc).renumber_captions(), Ok(0))
                });
                if let Some(o) = self.open.as_mut().filter(|_| none) {
                    o.input.notice = Some("振り直す図表番号はありません".into());
                    return true;
                }
                self.act(cx, |t| {
                    t.edit_document(|e| e.renumber_captions().map(|_| ()));
                });
            }
            Command::InsertFootnote | Command::InsertEndnote => {
                if let Some(o) = self.open.as_ref() {
                    let pos = o.input.head();
                    self.open_prompt(PromptKind::Note(pos, c == Command::InsertEndnote), cx);
                }
            }
            _ => return false,
        }
        true
    }

    /// 作成者名を決める。記録中なら以後の記録にも使う。
    pub(crate) fn set_author(&mut self, name: String, cx: &mut Context<Self>) {
        self.author = name.trim().to_string();
        let author = self.author_name();
        if let Some(o) = self.open.as_mut().filter(|o| o.input.is_tracking()) {
            o.input.set_tracking(Some(author.as_str()));
        }
        cx.notify();
    }

    /// 本文のブロックの位置 → ページ番号（1 始まり）。
    fn page_table(&self) -> Vec<u32> {
        let Some(o) = self.open.as_ref() else {
            return vec![];
        };
        let doc = o.input.editor().document();
        (0..doc.body.len())
            .map(|b| {
                o.view
                    .page_of_block(outline::page_block(doc, b))
                    .map_or(1, |p| u32::try_from(p + 1).unwrap_or(u32::MAX))
            })
            .collect()
    }
}

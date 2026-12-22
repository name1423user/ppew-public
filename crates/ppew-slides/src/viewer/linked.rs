//! UX-03「つながった数字」の画面側（D-167）。貼るのはメニュー（コマンド検索）から選んだ時だけ、
//! 元の表を読むのは「確かめる」を押した時だけ、書き換えは「更新」を押した時だけ。
// mutants: untested — GPUI の配線（決まりは ppew_slides::linked でテスト済み）

use std::path::PathBuf;

use gpui::{Context, prelude::*};
use ppew_core::links::{Copied, Link, relative_source};
use ppew_slides::linked as lk;
use ppew_slides::ui::layout::SideTab;
use ppew_ui::{button, side, theme};

const APP: theme::AppColor = theme::SLIDES;

use super::{Doc, Phase, Viewer};

pub const NEED_COPY: &str = "Sheets でセルを選び「つなげる形でコピー」をしてから使ってください";
pub const NEED_CURSOR: &str = "文字を入れる所をクリックしてから使ってください";
pub const NEED_SAVED: &str = "つなぐには、先に資料を .pptx で保存してください";
pub const NEED_NEAR: &str =
    "つなぐには、表のファイルを資料と同じフォルダ（かその下）に置いてください";

/// 保存に渡すつながり。読み込んだ時と同じなら `None`（元の部品のまま）。
pub(super) fn to_write(doc: &Doc) -> Option<Vec<Link>> {
    let links = lk::present(&doc.presentation, &doc.links);
    (links != doc.loaded_links).then_some(links)
}

impl Viewer {
    pub(super) fn paste_linked(&mut self, cx: &mut Context<Self>) {
        let copied = cx
            .read_from_clipboard()
            .and_then(|item| item.metadata().and_then(|m| Copied::decode(m)));
        let Some(copied) = copied.filter(|c| !c.value.is_empty() && !c.value.contains('\n')) else {
            return self.notify(NEED_COPY, false, cx);
        };
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        if doc.legacy || doc.package.is_none() {
            return self.notify(NEED_SAVED, false, cx);
        }
        let Some(editor) = doc.text.as_ref().filter(|e| !e.target.is_notes()) else {
            return self.notify(NEED_CURSOR, false, cx);
        };
        let Some(place) = lk::place(&doc.presentation, &editor.target.shape) else {
            return;
        };
        let document = std::fs::canonicalize(&doc.path).unwrap_or_else(|_| doc.path.clone());
        let Some(file) = relative_source(&document, &PathBuf::from(&copied.path)) else {
            return self.notify(NEED_NEAR, false, cx);
        };
        let link = Link {
            file,
            sheet: copied.sheet,
            cell: copied.cell,
            value: copied.value,
            place,
        };
        self.text_do(|e, c, now| e.insert(c, &link.value, now), cx);
        if let Phase::Ready(doc) = &mut self.phase {
            doc.links.push(link);
        }
        cx.notify();
    }

    /// 元の表と比べる。表を読むのは裏で。
    pub(super) fn check_links(&mut self, cx: &mut Context<Self>) {
        self.show_tab(SideTab::Format, cx);
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let (path, pres, links) = (
            doc.path.clone(),
            doc.presentation.clone(),
            doc.links.clone(),
        );
        cx.spawn(async move |this, cx| {
            let job = (path.clone(), links.clone());
            let stale = cx
                .background_executor()
                .spawn(async move { lk::check(&job.0, &pres, &job.1) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Phase::Ready(doc) = &mut v.phase
                    && doc.path == path
                    && doc.links == links
                {
                    doc.stale = Some(stale);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `only` 番目の古い数字（`None` は全部）を新しくする。1 回の元に戻すで戻る。
    pub(super) fn update_links(&mut self, only: Option<usize>, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        let Some(stale) = doc.stale.clone() else {
            return;
        };
        // 全部の時も 1 件ずつ当てて、同じ段落の 2 件目が 1 件目の後の文字を見るようにする。
        let mut presentation = (*doc.presentation).clone();
        let mut history = ppew_core::edit::History::new();
        let (mut ops, mut added, mut done) = (Vec::new(), Vec::new(), Vec::new());
        for (i, s) in stale.iter().enumerate() {
            if only.is_some_and(|o| o != i) {
                continue;
            }
            let (Some(link), Some(now)) = (doc.links.get(s.link), &s.now) else {
                continue;
            };
            if let Some((op, new)) = lk::update(&presentation, link, now)
                && history
                    .apply_group(&mut presentation, vec![op.clone()])
                    .is_ok()
            {
                ops.push(op);
                added.push(new);
                done.push(i);
            }
        }
        if ops.is_empty() || !self.mode.allows_edit() {
            return;
        }
        doc.links.extend(added);
        let mut i = 0;
        if let Some(list) = &mut doc.stale {
            list.retain(|_| {
                i += 1;
                !done.contains(&(i - 1))
            });
        }
        if doc.text.is_some() {
            self.exit_text(cx);
        }
        self.edit(ops, cx);
    }

    /// 右の欄の「つながった数字」。つながりが無い資料では出さない。
    pub(super) fn linked_section(&self, doc: &Doc, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if doc.links.is_empty() {
            return None;
        }
        let mut section = side::section("つながった数字").child(
            button::normal("links-check", "元の表と比べる", APP)
                .on_click(cx.listener(|v, _, _, cx| v.check_links(cx))),
        );
        let Some(stale) = &doc.stale else {
            return Some(section);
        };
        if stale.is_empty() {
            return Some(section.child(ppew_ui::panel::hint("古い数字はありません")));
        }
        for (i, s) in stale.iter().enumerate() {
            let Some(link) = doc.links.get(s.link) else {
                continue;
            };
            let now = s.now.as_deref().unwrap_or("読めません");
            let row = ppew_ui::panel::hint(format!(
                "{} → {}（{} {}!{}）",
                link.value, now, link.file, link.sheet, link.cell
            ));
            section = section.child(row);
            if s.now.as_ref().is_some_and(|n| !n.is_empty()) {
                let id = gpui::SharedString::from(format!("links-update-{i}"));
                section = section.child(
                    button::normal(id, "この数字を更新", APP)
                        .on_click(cx.listener(move |v, _, _, cx| v.update_links(Some(i), cx))),
                );
            }
        }
        Some(
            section.child(
                button::primary("links-update-all", "全部更新", APP)
                    .on_click(cx.listener(|v, _, _, cx| v.update_links(None, cx))),
            ),
        )
    }
}

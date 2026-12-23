//! UX-03「つながった数字」の画面側（D-167）。貼るのはメニュー・コマンド検索から選んだ時だけ、
//! 元の表を読むのは「比べる」を押した時だけ、書き換えは「更新」を押した時だけ。
// mutants: untested — GPUI の配線（決まりは ppew_wml::linked と ppew_sml でテスト済み。流れは window_tests）

use std::path::PathBuf;

use gpui::{Context, SharedString, prelude::*};
use ppew_core::links::{Copied, Link, relative_source};
use ppew_ui::{button, panel, side};
use ppew_wml::edit::Pos;
use ppew_wml::find_replace::Match;
use ppew_wml::model::{Block, Document};

use crate::WriterApp;
use crate::screen::APP;
use crate::ui_layout::SideTab;

pub const NEED_COPY: &str = "Sheets でセルを選び「つなげる形でコピー」をしてから使ってください";
pub const NEED_SAVED: &str = "つなぐには、先に文書を .docx で保存してください";
pub const NEED_NEAR: &str =
    "つなぐには、表のファイルを文書と同じフォルダ（かその下）に置いてください";
pub const NO_LINKS: &str = "この文書には、つながった数字がありません";

/// 本文にあるつながった数字1件（`LinkedNumbers::items` の1つ）。
pub type Row = (usize, Link, Match);

/// 数字のある所の前後の文（数字は【】で囲む）。
fn excerpt(doc: &Document, m: &Match) -> String {
    const AROUND: usize = 12;
    let body = match m.cell {
        Some(c) => c.blocks(doc),
        None => Some(&doc.body),
    };
    let Some(Block::Paragraph(p)) = body.and_then(|b| b.get(m.from.block)) else {
        return String::new();
    };
    let text: Vec<char> = p.runs.iter().flat_map(|r| r.text.chars()).collect();
    let cut = |a: usize, b: usize| -> String {
        let b = b.min(text.len());
        text[a.min(b)..b].iter().collect()
    };
    let (Pos { offset: from, .. }, Pos { offset: to, .. }) = (m.from, m.to);
    format!(
        "{}【{}】{}",
        cut(from.saturating_sub(AROUND), from),
        cut(from, to),
        cut(to, to + AROUND)
    )
}

impl WriterApp {
    fn tell(&mut self, why: &str, cx: &mut Context<Self>) {
        if let Some(o) = self.open.as_mut() {
            o.input.notice = Some(why.into());
        }
        cx.notify();
    }

    pub(crate) fn paste_linked(&mut self, cx: &mut Context<Self>) {
        let copied = cx
            .read_from_clipboard()
            .and_then(|item| item.metadata().and_then(|m| Copied::decode(m)));
        let Some(copied) = copied.filter(|c| !c.value.trim().is_empty() && !c.value.contains('\n'))
        else {
            return self.tell(NEED_COPY, cx);
        };
        // .txt・.md などには一覧を書けない。
        // shortcut: 貼った後に .md へ別名保存すると一覧は残らない（数字の文字は残る）。
        let Some(path) = self.open.as_ref().and_then(|o| o.save.path()).filter(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("docx") || e.eq_ignore_ascii_case("docm"))
        }) else {
            return self.tell(NEED_SAVED, cx);
        };
        let document = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let Some(file) = relative_source(&document, &PathBuf::from(&copied.path)) else {
            return self.tell(NEED_NEAR, cx);
        };
        self.act_linked(cx, |t, linked| t.paste_linked(linked, &copied, &file));
    }

    /// 元の表と比べる。表を読むのは裏で。終わったら最初の古い数字の場所を見せる。
    pub(crate) fn check_links(&mut self, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_ref() else { return };
        let (Some(path), false) = (o.save.path().map(PathBuf::from), o.links.is_empty()) else {
            return self.tell(NO_LINKS, cx);
        };
        if self.side.is_none() {
            self.side = Some(SideTab::Para);
            self.save_panels();
        }
        let links: Vec<Link> = o.links.iter().map(|r| r.1.clone()).collect();
        let seq = self.load_seq;
        cx.spawn(async move |this, cx| {
            let (links, now) = cx
                .background_executor()
                .spawn(async move {
                    let now = ppew_sml::current_values(&path, &links);
                    (links, now)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                // 読んでいる間に別の文書を開いていたら捨てる。
                if v.load_seq != seq {
                    return;
                }
                let Some(o) = v.open.as_mut() else { return };
                let doc = o.input.editor().document();
                let stale = o.save.linked.stale(doc, |link| {
                    let i = links.iter().position(|l| {
                        (&l.file, &l.sheet, &l.cell) == (&link.file, &link.sheet, &link.cell)
                    })?;
                    now[i].clone()
                });
                let first = stale.first().map(|s| s.link);
                o.stale = Some(stale);
                if let Some(i) = first {
                    v.show_link(i, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 本文のその数字を選んで、そこまで動かす。
    pub(crate) fn show_link(&mut self, link: usize, cx: &mut Context<Self>) {
        let m = self
            .open
            .as_ref()
            .and_then(|o| o.links.iter().find(|r| r.0 == link))
            .map(|r| r.2);
        if let Some(m) = m {
            self.goto_match(m, cx);
            cx.notify();
        }
    }

    /// `only` の古い数字（`None` は全部）を新しくする。元に戻すは1件ずつ。
    pub(crate) fn update_links(&mut self, only: Option<usize>, cx: &mut Context<Self>) {
        let Some(stale) = self.open.as_ref().and_then(|o| o.stale.clone()) else {
            return;
        };
        for s in stale {
            let Some(now) = s.now.filter(|n| !n.is_empty()) else {
                continue;
            };
            if only.is_some_and(|o| o != s.link) {
                continue;
            }
            if only.is_some() {
                self.show_link(s.link, cx);
            }
            let mut done = false;
            self.act_linked(cx, |t, linked| {
                done = t.edit_document(|e| linked.update(e, s.link, &now));
            });
            if let Some(list) = self.open.as_mut().and_then(|o| o.stale.as_mut())
                && done
            {
                list.retain(|x| x.link != s.link);
            }
        }
    }

    /// 右の欄の「つながった数字」。つながりが無い文書では出さない。
    pub(crate) fn linked_section(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let o = self.open.as_ref().filter(|o| !o.links.is_empty())?;
        let mut section = side::section("つながった数字").child(
            button::normal("links-check", "元の表と比べる", APP)
                .on_click(cx.listener(|v, _, _, cx| v.check_links(cx))),
        );
        let Some(stale) = &o.stale else {
            return Some(section);
        };
        let doc = o.input.editor().document();
        let mut any = false;
        for s in stale {
            // 本文から消した数字は出さない。
            let Some((i, link, m)) = o.links.iter().find(|r| r.0 == s.link) else {
                continue;
            };
            let i = *i;
            any = true;
            let now = s.now.as_deref().unwrap_or("読めません");
            section = section
                .child(panel::hint(format!(
                    "{} → {}（{} {}!{}）",
                    link.value, now, link.file, link.sheet, link.cell
                )))
                .child(panel::hint(excerpt(doc, m)));
            let show: SharedString = format!("links-show-{i}").into();
            section = section.child(
                button::normal(show, "本文で見る", APP)
                    .on_click(cx.listener(move |v, _, _, cx| v.show_link(i, cx))),
            );
            if s.now.as_ref().is_some_and(|n| !n.is_empty()) {
                let update: SharedString = format!("links-update-{i}").into();
                section = section.child(
                    button::normal(update, "この数字を更新", APP)
                        .on_click(cx.listener(move |v, _, _, cx| v.update_links(Some(i), cx))),
                );
            }
        }
        Some(if any {
            section.child(
                button::primary("links-update-all", "全部更新", APP)
                    .on_click(cx.listener(|v, _, _, cx| v.update_links(None, cx))),
            )
        } else {
            section.child(panel::hint("古い数字はありません"))
        })
    }
}

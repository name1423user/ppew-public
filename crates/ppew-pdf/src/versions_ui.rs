//! 「前の版をのぞく」（UX-01、AC-031〜034）。控えを別の読むだけの文書として開き、いまの文書には
//! 「戻す」を確かめるまで触らない。控えのファイルは読むだけ。違いの単位はページと注釈。
//! 目盛りと「この時／いま」は `ppew_ui::versions`。
//!
//! ページは文字・大きさ・向きで突き合わせる（文字の無いページは小さく描いた絵でも比べる）。
//! 「このページだけ戻す」は、ファイル全体の書き換えになり安全にできないので置かない。

use std::collections::HashMap;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use gpui::{
    BorderStyle, Bounds, Context, Image, ImageFormat, KeyDownEvent, ObjectFit, SharedString,
    Window, canvas, div, img, point, prelude::*, px, size,
};
use ppew_pdfcore::load::Limits;
use ppew_pdfcore::model::{Change, Entry};
use ppew_pdfcore::save::{Annotation, AnnotationKind};
use ppew_pdfcore::snapshot::step_breaks_signature;
use ppew_ui::button::{self, button};
use ppew_ui::versions::{ago, compare, timeline};
use ppew_ui::{files, notice, panel, theme};

use crate::page_list::{SIGNED_TITLE, commit, read_pdf};
use crate::page_view::{self, Doc};
use crate::{PdfApp, State, annotate_ui, autosave};

const APP: theme::AppColor = theme::PDF;
pub const EMPTY: &str = "控えがありません";
pub const EMPTY_DETAIL: &str =
    "控えは、開いた PDF を最初に書き換える前に作られます（最新10個、30日で削除）";
pub const BROKEN: &str = "この控えは読めません";
pub const RESTORED: &str = "版に戻しました。戻す前の内容は控えに残っています";
const ASK: &str = "全部この版に戻しますか";
const ASK_DETAIL: &str = if cfg!(target_os = "macos") {
    "いまの内容は控えに残します。⌘Z でも戻せます。"
} else {
    "いまの内容は控えに残します。Ctrl+Z でも戻せます。"
};
const SIGNED_WARNING: &str =
    "この PDF には署名があります。戻すと、いまの署名は確認できなくなる（消える）ことがあります。";
const SAME_PATH: &str = "写しには、開いているファイルや控えとは別の場所を選んでください";
/// 比べるページの上限。これより後ろは比べない。
const MAX_PAGES: usize = 500;
const LIST_W: f32 = 180.0;

// ---- 違い ----

/// ページの中身の目印。
pub(crate) fn page_sig(doc: &Doc, page: usize) -> u64 {
    let size = doc.sizes[page];
    let geom = &doc.geoms[page];
    let text: String = (doc.text_lines)(page)
        .map(|l| l.iter().map(|l| l.text.as_str()).collect())
        .unwrap_or_default();
    // shortcut: 文字のあるページは、画像だけの差し替えに気づかない。
    let picture = text.is_empty().then(|| {
        (doc.render)(page, 0.2)
            .map(|p| to_image(&p).bytes)
            .unwrap_or_default()
    });
    BuildHasherDefault::<DefaultHasher>::default().hash_one((
        size.0.to_bits(),
        size.1.to_bits(),
        geom.rotation,
        text,
        picture,
    ))
}

/// ページの突き合わせ: `then` の各ページに当たる `now` の番号と、中身が同じか。
/// 同じ中身の列（最長共通部分列）を先に結び、残りは間どうしを順に「中身が違う」で結ぶ。
pub(crate) fn align(then: &[u64], now: &[u64]) -> Vec<Option<(usize, bool)>> {
    let (n, m) = (then.len(), now.len());
    let mut len = vec![0u32; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            len[at(i, j)] = if then[i] == now[j] {
                len[at(i + 1, j + 1)] + 1
            } else {
                len[at(i + 1, j)].max(len[at(i, j + 1)])
            };
        }
    }
    let mut out = vec![None; n];
    let (mut i, mut j) = (0, 0);
    let (mut a, mut b) = (0, 0);
    let fill = |out: &mut Vec<Option<(usize, bool)>>, a: usize, i: usize, b: usize, j: usize| {
        for (x, y) in (a..i).zip(b..j) {
            out[x] = Some((y, false));
        }
    };
    while i < n && j < m {
        if then[i] == now[j] {
            fill(&mut out, a, i, b, j);
            out[i] = Some((j, true));
            (i, j) = (i + 1, j + 1);
            (a, b) = (i, j);
        } else if len[at(i + 1, j)] >= len[at(i, j + 1)] {
            i += 1;
        } else {
            j += 1;
        }
    }
    fill(&mut out, a, n, b, m);
    out
}

pub(crate) struct AnnotDiff {
    /// この版の注釈の場所（いまは無い・変わったもの）。
    pub rect: Option<[f32; 4]>,
    pub title: String,
    pub then: String,
    pub now: String,
}

fn kind_name(k: AnnotationKind) -> &'static str {
    use AnnotationKind::*;
    match k {
        Note => "付箋",
        Highlight => "ハイライト",
        Square => "四角",
        Underline => "下線",
        StrikeOut => "打ち消し線",
        Ink => "手書き",
        FreeText => "文字",
        Circle => "丸",
        Line => "線",
        Stamp => "スタンプ",
    }
}

/// 本文の無い注釈は「あり」。
fn there(contents: &str) -> String {
    if contents.is_empty() {
        "あり".into()
    } else {
        contents.into()
    }
}

/// 1ページの注釈の違い。ページ番号は比べない。同じ値を先に除き、残りを番号（id）で結ぶ。
pub(crate) fn annot_diffs(
    then: &[Entry<Annotation>],
    then_page: usize,
    now: &[Entry<Annotation>],
    now_page: usize,
) -> Vec<AnnotDiff> {
    let on = |list: &[Entry<Annotation>], page: usize| {
        list.iter()
            .filter(|e| e.change != Change::Deleted && e.value.page == page)
            .map(|e| {
                let mut v = e.value.clone();
                v.page = 0;
                (e.id, v)
            })
            .collect::<Vec<_>>()
    };
    let mut left = on(now, now_page);
    let mut rest = on(then, then_page);
    rest.retain(|(_, a)| match left.iter().position(|(_, b)| a == b) {
        Some(k) => {
            left.remove(k);
            false
        }
        None => true,
    });
    let mut out = Vec::new();
    for (id, a) in rest {
        let same = left.iter().position(|(i, _)| id.is_some() && *i == id);
        let (head, then, now) = match same.map(|k| left.remove(k).1) {
            Some(b) => (
                if a.rect != b.rect {
                    "位置・大きさ"
                } else {
                    "中身"
                },
                a.contents.clone(),
                b.contents,
            ),
            None => ("いまは無い", there(&a.contents), "なし".into()),
        };
        out.push(AnnotDiff {
            rect: Some(a.rect),
            title: format!("{}（{head}）", kind_name(a.kind)),
            then,
            now,
        });
    }
    out.extend(left.into_iter().map(|(_, b)| AnnotDiff {
        rect: None,
        title: format!("{}（この版に無い）", kind_name(b.kind)),
        then: "なし".into(),
        now: there(&b.contents),
    }));
    out
}

pub(crate) struct PageDiff {
    pub now_at: Option<usize>,
    /// 文字・大きさ・向き（文字が無ければ絵）が違う。
    pub content: bool,
    pub annots: Vec<AnnotDiff>,
}

impl PageDiff {
    pub fn is_same(&self) -> bool {
        self.now_at.is_some() && !self.content && self.annots.is_empty()
    }
}

#[derive(Default)]
pub(crate) struct DocDiff {
    pub pages: Vec<PageDiff>,
    /// この版に無い、いまのページの番号。
    pub only_now: Vec<usize>,
}

/// `annots` はいまの注釈（まだ保存していないものも含む）。重いので裏で呼ぶ。
pub(crate) fn doc_diff(then: &Doc, now: &Doc, annots: &[Entry<Annotation>]) -> DocDiff {
    let sigs = |d: &Doc| {
        (0..d.sizes.len().min(MAX_PAGES))
            .map(|i| page_sig(d, i))
            .collect::<Vec<_>>()
    };
    let (a, b) = (sigs(then), sigs(now));
    let pairs = align(&a, &b);
    let only_now = (0..b.len())
        .filter(|&j| !pairs.iter().flatten().any(|p| p.0 == j))
        .collect();
    let pages = pairs
        .into_iter()
        .enumerate()
        .map(|(i, p)| PageDiff {
            now_at: p.map(|p| p.0),
            content: p.is_some_and(|p| !p.1),
            annots: p.map_or_else(Vec::new, |p| annot_diffs(&then.annotations, i, annots, p.0)),
        })
        .collect();
    DocDiff { pages, only_now }
}

// ---- 画面の状態 ----

fn to_image(p: &ppew_pdfcore::render::RenderedPage) -> Image {
    Image::from_bytes(ImageFormat::Bmp, page_view::to_bmp(p))
}

pub(crate) struct Versions {
    /// 控え（場所, 時刻のミリ秒）。古い順。
    items: Vec<(PathBuf, u128)>,
    now: u128,
    selected: Option<usize>,
    shown: Option<Doc>,
    images: HashMap<usize, Arc<Image>>,
    diff: DocDiff,
    page: usize,
    message: Option<String>,
    seq: u64,
}

impl Versions {
    /// いま持っている画像。
    pub(crate) fn held(&self) -> impl Iterator<Item = &Arc<Image>> {
        self.images.values()
    }
}

impl PdfApp {
    pub(crate) fn open_versions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let State::Ready(v) = &self.state else {
            return;
        };
        let page = v.current;
        if !self.form_commit() || self.text_keep(cx) {
            return;
        }
        self.annot_text_done(true, cx);
        let Some(path) = &self.path else {
            return;
        };
        let (items, message) = match autosave::backup_dir() {
            Some(dir) => match files::versions_of(&dir, path) {
                Ok(v) => (v, None),
                Err(e) => (Vec::new(), Some(format!("控えを読めません: {e}"))),
            },
            None => (Vec::new(), None),
        };
        let last = items.len().checked_sub(1);
        self.versions = Some(Versions {
            items,
            now: files::millis(SystemTime::now()),
            selected: None,
            shown: None,
            images: HashMap::new(),
            diff: DocDiff::default(),
            page,
            message,
            seq: 0,
        });
        window.focus(&self.focus, cx);
        if let Some(i) = last {
            self.pick_version(i, window, cx);
        }
        cx.notify();
    }

    fn close_versions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.versions = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// 版を選ぶ: 控えを裏で読み、いまと比べる。
    fn pick_version(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let State::Ready(live) = &self.state else {
            return;
        };
        let live = live.doc.clone();
        let annots = self.annot.model.annotations.clone();
        let pw = self.password.clone();
        let Some(v) = &mut self.versions else {
            return;
        };
        let Some((path, _)) = v.items.get(i).cloned() else {
            return;
        };
        v.seq += 1;
        v.selected = Some(i);
        v.message = None;
        v.shown = None;
        v.images.clear();
        v.diff = DocDiff::default();
        let seq = v.seq;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    files::unpack(&path).map_err(|_| BROKEN)?;
                    match page_view::open_document_with(&path, pw) {
                        Ok(page_view::Opened::Doc(old)) => {
                            let diff = doc_diff(&old, &live, &annots);
                            Ok((old, diff))
                        }
                        Ok(page_view::Opened::Locked(_)) => Err(page_view::PASSWORD_TEXT),
                        Err(e) => Err(e),
                    }
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(v) = app.versions.as_mut().filter(|v| v.seq == seq) else {
                    return;
                };
                match res {
                    Ok((old, diff)) => {
                        v.page = v.page.min(old.sizes.len().saturating_sub(1));
                        v.shown = Some(old);
                        v.diff = diff;
                        app.render_version_page(cx);
                    }
                    Err(e) => v.message = Some(format!("{BROKEN}。{e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_version_page(&mut self, cx: &mut Context<Self>) {
        let Some(v) = &self.versions else {
            return;
        };
        let (page, seq) = (v.page, v.seq);
        let Some(doc) = v.shown.as_ref().filter(|_| !v.images.contains_key(&page)) else {
            return;
        };
        let render = Arc::clone(&doc.render);
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { render(page, 1.5).map(|p| to_image(&p)) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(v) = app.versions.as_mut().filter(|v| v.seq == seq) else {
                    return;
                };
                match r {
                    Ok(image) => {
                        v.images.insert(page, Arc::new(image));
                    }
                    Err(_) => v.message = Some(BROKEN.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_version_page(&mut self, page: usize, cx: &mut Context<Self>) {
        let Some(v) = &mut self.versions else {
            return;
        };
        if v.shown.as_ref().is_some_and(|d| page < d.sizes.len()) {
            v.page = page;
            self.render_version_page(cx);
            cx.notify();
        }
    }

    /// 上書きして戻せる状態か。
    fn can_restore(&self) -> bool {
        !self.panels.reader && self.lock.is_none()
    }

    /// 「全部この版に戻す」: 確かめてから、いまの内容の控えを取り、版のバイト列をそのまま書く。
    /// 署名があれば先に知らせる。ファイル操作の履歴に入るので ⌘Z でも戻せる。
    fn restore_version(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_restore() {
            return;
        }
        let Some(from) = self
            .versions
            .as_ref()
            .and_then(|v| Some(v.items.get(v.selected?)?.0.clone()))
        else {
            return;
        };
        // 未保存・外での変更・保存中はここで断る（理由は帯と右の欄に出る）。
        let Some(path) = self.page_ready(cx) else {
            return;
        };
        let pw = self.password.clone();
        let page = self.versions.as_ref().map_or(0, |v| v.page);
        self.saving = true;
        self.error = None;
        cx.spawn_in(window, async move |this, cx| {
            let src = path.clone();
            let prep = cx
                .background_executor()
                .spawn(async move { prepare_restore(&src, &from, pw) })
                .await;
            let done = |this: &gpui::WeakEntity<Self>, cx: &mut gpui::AsyncWindowContext, why| {
                let _ = this.update(cx, |app, cx| {
                    app.saving = false;
                    app.error = why;
                    cx.notify();
                });
            };
            let p = match prep {
                Ok(p) => p,
                Err(t) => return done(&this, cx, Some(t)),
            };
            let detail = if p.signed {
                format!("{SIGNED_WARNING}{ASK_DETAIL}")
            } else {
                ASK_DETAIL.to_string()
            };
            let answer = this.update_in(cx, |_, window, cx| {
                window.prompt(
                    gpui::PromptLevel::Warning,
                    if p.signed { SIGNED_TITLE } else { ASK },
                    Some(&detail),
                    &[
                        gpui::PromptButton::ok("戻す"),
                        gpui::PromptButton::cancel("やめる"),
                    ],
                    cx,
                )
            });
            let go = match answer {
                Ok(a) => a.await == Ok(0),
                Err(_) => false,
            };
            if !go {
                return done(&this, cx, None);
            }
            let (current, target) = (Arc::clone(&p.current), Arc::clone(&p.doc.bytes));
            let r = cx
                .background_executor()
                .spawn(async move { commit(&path, &current, &target, true) })
                .await;
            let _ = this.update(cx, |app, cx| match r {
                Ok(()) => {
                    // ⌘Z は、戻す直前のファイルの中身に戻る。
                    app.base = Some(p.current);
                    app.versions = None;
                    app.page_done(Ok(Some(p.doc)), page, cx);
                    app.annot.status = Some(RESTORED);
                }
                Err(t) => {
                    app.saving = false;
                    app.error = Some(t);
                    app.external_now(cx);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// 「写しとして開く」: 控えを選んだ場所へ写し、新しいウィンドウで開く（控えは書き換えない）。
    fn open_version_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self
            .versions
            .as_ref()
            .and_then(|v| Some(v.items.get(v.selected?)?.0.clone()))
        else {
            return;
        };
        let Some(current) = self.path.clone() else {
            return;
        };
        let stem = current
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned());
        let name = format!("{} の控え.pdf", stem.unwrap_or_default());
        let dir = current.parent().map(Path::to_path_buf).unwrap_or_default();
        let rx = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(to))) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |app, window, cx| {
                match copy_version(&from, &current, autosave::pdf_path(to)) {
                    Ok(to) => {
                        app.close_versions(window, cx);
                        cx.defer(move |cx| {
                            crate::open_window(Some(to), cx);
                        });
                    }
                    Err(e) => {
                        if let Some(v) = &mut app.versions {
                            v.message = Some(e.into());
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn versions_key(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = e.keystroke.modifiers;
        let Some(v) = &self.versions else {
            return;
        };
        let count = v.shown.as_ref().map_or(0, |d| d.sizes.len());
        let page = v.page;
        match e.keystroke.key.as_str() {
            "escape" => self.close_versions(window, cx),
            "tab" if m.shift => window.focus_prev(cx),
            "tab" => window.focus_next(cx),
            // ボタンを押すのは GPUI。
            "enter" | "space" if !self.focus.is_focused(window) => return,
            "up" | "left" | "pageup" => self.pick_version_page(page.saturating_sub(1), cx),
            "down" | "right" | "pagedown" => self.pick_version_page(page + 1, cx),
            "home" => self.pick_version_page(0, cx),
            "end" => self.pick_version_page(count.saturating_sub(1), cx),
            _ => {}
        }
        cx.stop_propagation();
        cx.notify();
    }

    // mutants: untested — GPUI の要素の組み立て
    pub(crate) fn versions_view(&self, v: &Versions, cx: &mut Context<Self>) -> gpui::Div {
        let labels: Vec<SharedString> =
            v.items.iter().map(|(_, t)| ago(v.now, *t).into()).collect();
        let when = v
            .selected
            .and_then(|i| labels.get(i))
            .map(|w| format!("{w}の控え（読むだけ）"));
        let file = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let bar = div()
            .flex_none()
            .h(px(36.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .bg(theme::PANEL)
            .border_b_1()
            .border_color(theme::BORDER)
            .child(format!("{file} — 前の版をのぞく"))
            .child(
                div()
                    .text_color(theme::TEXT_MUTED)
                    .child(when.unwrap_or_default()),
            )
            .child(div().flex_1())
            .child(
                panel::button("versions-close", "✕ 閉じる（Esc）")
                    .on_click(cx.listener(|app, _, w, cx| app.close_versions(w, cx))),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.version_list(v, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .min_h_0()
                            .overflow_hidden()
                            .p_3()
                            .child(version_paper(v)),
                    )
                    .child(self.version_panel(v, cx)),
            )
            .child(timeline(labels, v.selected, APP, Self::pick_version, cx))
    }

    // mutants: untested — GPUI の要素の組み立て
    fn version_list(&self, v: &Versions, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let mut col = div()
            .id("version-pages")
            .w(px(LIST_W))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .p_1()
            .overflow_y_scroll()
            .bg(theme::PANEL)
            .border_r_1()
            .border_color(theme::BORDER)
            .text_sm();
        for (i, d) in v.diff.pages.iter().enumerate() {
            let mark = match d.now_at {
                None => "（いまは無い）",
                Some(_) if !d.is_same() => "●",
                Some(_) => "",
            };
            let on = i == v.page;
            let name = format!("{}ページ {mark}", i + 1);
            col = col.child(
                button(("vpage", i), name.clone())
                    .flex_none()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .when(on, |d| d.bg(APP.tint))
                    .text_color(theme::muted_on(on))
                    .child(name)
                    .on_click(cx.listener(move |app, _, _, cx| app.pick_version_page(i, cx))),
            );
        }
        col
    }

    // mutants: untested — GPUI の要素の組み立て
    fn version_panel(&self, v: &Versions, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let mut col = div()
            .id("versions-panel")
            .w(px(crate::ui_layout::RIGHT_W))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .overflow_y_scroll()
            .bg(theme::PANEL)
            .border_l_1()
            .border_color(theme::BORDER)
            .text_sm()
            .text_color(theme::TEXT)
            .child(
                div()
                    .font_weight(gpui::FontWeight::BOLD)
                    .child("この時／いま"),
            );
        if v.items.is_empty() {
            return col
                .child(div().child(EMPTY))
                .child(panel::hint(EMPTY_DETAIL));
        }
        let why = v.message.clone().or(self.error.map(String::from));
        if let Some(m) = why {
            col = col.child(div().text_xs().text_color(theme::ERROR).child(m));
        }
        if v.shown.is_none() {
            if v.message.is_none() {
                col = col.child(panel::hint("比べています…"));
            }
            return col;
        }
        col = col.child(panel::heading("このページ"));
        if let Some(d) = v.diff.pages.get(v.page) {
            match d.now_at {
                None => col = col.child(panel::hint("このページは、いまはありません")),
                Some(_) if d.is_same() => col = col.child(panel::hint("いまと同じです")),
                Some(j) => {
                    if j != v.page {
                        col = col.child(panel::hint(format!("いまは{}ページ目", j + 1)));
                    }
                    if d.content {
                        col =
                            col.child(panel::hint("ページの中身（文字・大きさ・向き）が違います"));
                    }
                }
            }
            for a in &d.annots {
                col = col.child(compare(a.title.clone(), &a.then, &a.now));
            }
        }
        if !v.diff.only_now.is_empty() {
            let names: Vec<String> = v
                .diff
                .only_now
                .iter()
                .map(|i| (i + 1).to_string())
                .collect();
            col = col.child(panel::hint(format!(
                "この版に無いページ（いまの番号）: {}",
                names.join("、")
            )));
        }
        col = col.child(panel::heading("この版"));
        if self.can_restore() {
            col = col.child(
                button::normal("restore-all", "全部この版に戻す", APP)
                    .on_click(cx.listener(|app, _, w, cx| app.restore_version(w, cx))),
            );
        }
        col.child(
            button::normal("open-copy", "写しとして開く", APP)
                .on_click(cx.listener(|app, _, w, cx| app.open_version_copy(w, cx))),
        )
    }
}

struct Restore {
    /// いまのファイルの中身。
    current: Arc<Vec<u8>>,
    /// 戻す版。
    doc: Doc,
    signed: bool,
}

/// 戻す前の確かめ（裏で呼ぶ）。開けない版は書かない。
fn prepare_restore(
    path: &Path,
    from: &Path,
    pw: Option<zeroize::Zeroizing<String>>,
) -> Result<Restore, &'static str> {
    let current = Arc::new(read_pdf(path)?);
    let signed = step_breaks_signature(
        &current,
        pw.as_ref().map(|p| p.as_str()),
        &Limits::default(),
    )
    .map_err(|_| BROKEN)?;
    files::unpack(from).map_err(|_| BROKEN)?;
    let data = Arc::new(read_pdf(from).map_err(|_| BROKEN)?);
    let doc = match pw {
        Some(p) => page_view::document_with_password(data, p).ok(),
        None => page_view::document(data).ok(),
    }
    .ok_or(BROKEN)?;
    Ok(Restore {
        current,
        doc,
        signed,
    })
}

fn copy_version(from: &Path, current: &Path, to: PathBuf) -> Result<PathBuf, &'static str> {
    let in_backups = autosave::backup_dir().is_some_and(|d| to.parent() == Some(d.as_path()));
    if files::same_file(current, &to) || in_backups {
        return Err(SAME_PATH);
    }
    let bytes = files::unpack(from)
        .and_then(|()| std::fs::read(from))
        .map_err(|_| BROKEN)?;
    // 先にあるファイルは、控えが取れたときだけ差し替える。
    let known = files::Stamp::read(&to);
    if to.exists() {
        autosave::make_backup(&to).map_err(|_| autosave::ERR_BACKUP)?;
    }
    match files::write_unless_changed(&to, known, ppew_ui::files::Existing::BackedUp, |f| {
        f.write_all(&bytes)
    }) {
        Ok(files::Saved::Done(_)) => Ok(to),
        _ => Err(autosave::ERR_SAVE),
    }
}

/// 中央: この版のページ。いまと違う注釈を枠で示す。
// mutants: untested — GPUI の要素の組み立て
fn version_paper(v: &Versions) -> gpui::AnyElement {
    let shown = v
        .shown
        .as_ref()
        .and_then(|d| Some((d, v.images.get(&v.page)?.clone())));
    let Some((doc, image)) = shown else {
        let text = match &v.message {
            Some(m) => m.clone(),
            None if v.items.is_empty() => format!("{EMPTY}。{EMPTY_DETAIL}"),
            None => "読み込み中…".into(),
        };
        return notice::message(notice::Kind::Info, text).into_any_element();
    };
    let g = doc.geoms[v.page];
    let geom = annotate_ui::PageGeom {
        origin: g.origin,
        width: g.width,
        height: g.height,
        rotation: g.rotation,
    };
    let marks: Vec<[f32; 4]> = v.diff.pages.get(v.page).map_or_else(Vec::new, |d| {
        d.annots
            .iter()
            .filter_map(|a| a.rect.map(|r| geom.rect_to_display(r)))
            .collect()
    });
    let (w, h) = geom.display_size();
    let overlay = canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            // 画像（縦横比を保って中央）と同じ置き方にする。
            let (bw, bh): (f32, f32) = (bounds.size.width.into(), bounds.size.height.into());
            let scale = (bw / w.max(1.0)).min(bh / h.max(1.0));
            let (l, t) = ((bw - w * scale) / 2.0, (bh - h * scale) / 2.0);
            for r in &marks {
                let origin = bounds.origin + point(px(l + r[0] * scale), px(t + r[1] * scale));
                let area = size(px((r[2] - r[0]) * scale), px((r[3] - r[1]) * scale));
                let mut q = gpui::outline(
                    Bounds::new(origin, area),
                    gpui::rgb(0xd9480f),
                    BorderStyle::Solid,
                );
                q.border_widths = px(2.).into();
                window.paint_quad(q);
            }
        },
    )
    .absolute()
    .size_full();
    div()
        .size_full()
        .relative()
        .overflow_hidden()
        .child(
            img(image)
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .object_fit(ObjectFit::Contain),
        )
        .child(overlay)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sign_ui::tests::{tiny_pdf, tmp_dir};
    use ppew_pdfcore::pages::PageDoc;

    fn doc(bytes: &[u8]) -> Doc {
        page_view::document(Arc::new(bytes.to_vec())).unwrap()
    }

    fn note(page: usize, text: &str) -> Annotation {
        Annotation {
            page,
            rect: [10.0, 10.0, 30.0, 30.0],
            contents: text.into(),
            ..Default::default()
        }
    }

    #[test]
    fn versions_align_pages() {
        assert_eq!(
            align(&[1, 2, 3], &[1, 2, 3]),
            [0, 1, 2].map(|j| Some((j, true)))
        );
        // 1枚挿入した・1枚消した・中身を変えた。
        assert_eq!(
            align(&[1, 2], &[9, 1, 2]),
            [Some((1, true)), Some((2, true))]
        );
        assert_eq!(
            align(&[1, 2, 3], &[1, 3]),
            [Some((0, true)), None, Some((1, true))]
        );
        assert_eq!(
            align(&[1, 2, 3], &[1, 7, 3]),
            [Some((0, true)), Some((1, false)), Some((2, true))]
        );
    }

    #[test]
    fn versions_pages_and_annots() {
        let one = tiny_pdf();
        let mut two = PageDoc::open(&one, &Limits::default()).unwrap();
        two.insert_blank(0, 101.0, 200.0).unwrap();
        let two = two.into_bytes().unwrap();
        // いまは先頭に1ページ増え、元のページに付箋が付いた。
        let added = [Entry::new(note(1, "確認"))];
        let d = doc_diff(&doc(&one), &doc(&two), &added);
        assert_eq!(d.only_now, [0]);
        assert_eq!(d.pages[0].now_at, Some(1));
        assert!(!d.pages[0].content);
        assert_eq!(d.pages[0].annots.len(), 1);
        assert_eq!(d.pages[0].annots[0].title, "付箋（この版に無い）");
        assert!(doc_diff(&doc(&one), &doc(&one), &[]).pages[0].is_same());

        let id = (7, 0);
        let then = [Entry::existing(id, note(0, "前"))];
        let now = [Entry::existing(id, note(0, "後"))];
        let changed = annot_diffs(&then, 0, &now, 0);
        assert_eq!(changed.len(), 1);
        assert_eq!(
            (changed[0].then.as_str(), changed[0].now.as_str()),
            ("前", "後")
        );
        assert!(annot_diffs(&then, 0, &then, 0).is_empty());
    }

    /// 全部戻す: 先にいまの内容の控えを足し、版のバイト列を書く。元の控えは変わらない。
    #[test]
    fn versions_restore_keeps_backups() {
        let dir = tmp_dir("versions-restore");
        let path = dir.join("a.pdf");
        let old = tiny_pdf();
        std::fs::write(&path, &old).unwrap();
        let kept = autosave::make_backup(&path).unwrap();
        let mut new = PageDoc::open(&old, &Limits::default()).unwrap();
        new.insert_blank(1, 101.0, 200.0).unwrap();
        let new = new.into_bytes().unwrap();
        std::fs::write(&path, &new).unwrap();

        let p = prepare_restore(&path, &kept, None).ok().unwrap();
        assert!(!p.signed);
        commit(&path, &p.current, &p.doc.bytes, true).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), old);
        assert_eq!(std::fs::read(&kept).unwrap(), old, "控えは変わらない");
        let all = files::versions_of(&autosave::backup_dir().unwrap(), &path).unwrap();
        assert!(
            all.iter().any(|(p, _)| std::fs::read(p).unwrap() == new),
            "戻す前の内容の控え"
        );
        // 開けない版は書かない。
        std::fs::write(dir.join("broken"), b"not a pdf").unwrap();
        assert!(prepare_restore(&path, &dir.join("broken"), None).is_err());
    }

    /// 「写しとして開く」: 先にあるファイルは、控えを取ってから差し替える。
    #[test]
    fn versions_copy_backs_up_the_file_it_replaces() {
        let dir = tmp_dir("versions-copy");
        let (from, current, to) = (dir.join("v"), dir.join("a.pdf"), dir.join("there.pdf"));
        std::fs::write(&from, tiny_pdf()).unwrap();
        std::fs::write(&current, b"current").unwrap();
        std::fs::write(&to, b"mine").unwrap();
        copy_version(&from, &current, to.clone()).unwrap();
        let kept = files::versions_of(&autosave::backup_dir().unwrap(), &to).unwrap();
        assert!(
            kept.iter()
                .any(|(p, _)| std::fs::read(p).unwrap() == b"mine")
        );
        assert_eq!(std::fs::read(&to).unwrap(), tiny_pdf());
    }
}

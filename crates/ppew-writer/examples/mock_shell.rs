//! 見本: 新しい Writer の画面を押して試す（見本の文字だけ。ファイルは読まず、書き出しもしない）。
use gpui::{
    App, Bounds, BoxShadow, Context, Div, FocusHandle, FontWeight, Hsla, KeyDownEvent,
    SharedString, Stateful, StyledText, TextRun, Window, WindowBounds, WindowOptions, deferred,
    div, font, prelude::*, px, rgb, rgba, size,
};
use ppew_ui::command_palette::{self, Entry, Palette, is_palette_key};
use ppew_ui::line_input::LineInput;
use ppew_ui::menu::{menu, menu_anchor, menu_row, menu_row_off, menu_sep};
use ppew_ui::notice::{self, Kind};
use ppew_ui::shell::{self, spacer, text};
use ppew_ui::theme::{self, WRITER};
use ppew_ui::{button, dialog::dialog, icon, side, start};

const INK: u32 = 0x1d1d1f;
const HEAD: u32 = 0x24456f;
const SERIF: &str = "Hiragino Mincho ProN";
/// 1mm の画面上の大きさ（倍率 1 のとき）と、いちばん大きく見せるときの倍率。
const MM: f32 = 3.267;
const MAX_ZOOM: f32 = 1.2;
const NAV_W: f32 = 217.;
const SIDE_W: f32 = 273.;

const PAPERS: [(&str, f32, f32); 6] = [
    ("A4", 210., 297.),
    ("A5", 148., 210.),
    ("B5", 182., 257.),
    ("A3", 297., 420.),
    ("レター", 215.9, 279.4),
    ("はがき", 100., 148.),
];
/// 名前・説明・中身（書き出しの処理）がもうあるか。
const EXPORTS: [(&str, &str, bool); 7] = [
    ("PDF", "見た目そのままで配る", true),
    ("Word（.docx）", "Word で続きを書く", true),
    ("Markdown（.md）", "見出しと表を残した文字", true),
    ("文字だけ（.txt）", "書式なし", true),
    ("リッチテキスト（.rtf）", "ほかのワープロで開く", false),
    ("Web ページ（.html）", "ブラウザで見る", false),
    ("画像（.png）", "ページごとに1枚", false),
];

const STYLES: [(&str, &str); 4] = [
    ("標準", "ふつうの文"),
    ("見出し 1", "章の題"),
    ("見出し 2", "節の題"),
    ("引用", "ほかから引いた文"),
];
const FONTS: [(&str, &str); 3] = [
    ("ヒラギノ明朝", SERIF),
    ("ヒラギノ角ゴ", "Hiragino Sans"),
    ("丸ゴシック", "Hiragino Maru Gothic ProN"),
];
const COLORS: [(u32, &str); 6] = [
    (INK, "黒"),
    (HEAD, "紺"),
    (0xb3372c, "赤"),
    (0x2d6b48, "緑"),
    (0x8a5b00, "茶"),
    (0x5b6470, "灰"),
];

#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Insert,
    Export,
    Style,
    Font,
    Color,
}
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Text,
    Page,
}

/// ⌘K の候補（名前・アイコン・ショートカット）。
const COMMANDS: [(&str, &str, &str); 6] = [
    ("PDF に書き出す（ダイアログ）", icon::PDF, "⇧⌘E"),
    ("通知を出す（失敗）", icon::ERROR, ""),
    ("通知を出す（注意）", icon::WARNING, ""),
    ("通知を出す（知らせ）", icon::INFO, ""),
    ("見出しの一覧を開け閉めする", icon::TOC, "⌥⌘1"),
    ("起動画面を見る", icon::OPEN, "⌘N"),
];

struct Root {
    /// 画面全体と、重ねて出している物の焦点。
    base: FocusHandle,
    over: FocusHandle,
    palette: Option<(Palette, LineInput)>,
    dialog: bool,
    notice: Option<Kind>,
    start: bool,
    nav: bool,
    side: Option<Side>,
    menu: Option<Menu>,
    card: Option<usize>,
    style: usize,
    font: usize,
    color: usize,
    track: bool,
    pt: u32,
    paper: usize,
    landscape: bool,
    spread: bool,
    mirror: bool,
}

fn row() -> Div {
    div().flex().items_center()
}
fn ib(id: &'static str, d: &'static str, name: &'static str, on: bool) -> Stateful<Div> {
    shell::icon_button(id, d, name, on, WRITER)
}
/// 色・打ち消し・下線・地の色が混ざる文。
fn rich(face: &'static str, ink: u32, parts: &[(&str, u8)]) -> StyledText {
    let mut s = String::new();
    let mut runs = vec![];
    for (p, k) in parts {
        s.push_str(p);
        let c: Hsla = rgb([ink, 0xb3372c, 0x1d5bb8, ink][*k as usize]).into();
        runs.push(TextRun {
            len: p.len(),
            font: font(face),
            color: c,
            background_color: (*k == 3).then(|| rgb(0xfff0c9).into()),
            underline: (*k == 2).then(|| gpui::UnderlineStyle {
                thickness: px(1.),
                color: Some(c),
                wavy: false,
            }),
            strikethrough: (*k == 1).then(|| gpui::StrikethroughStyle {
                thickness: px(1.),
                color: Some(c),
            }),
        });
    }
    StyledText::new(s).with_runs(runs)
}
fn para(z: f32, parts: &[(&str, u8)]) -> Div {
    para_in(z, 11, SERIF, INK, parts)
}
fn para_in(z: f32, pt: u32, face: &'static str, ink: u32, parts: &[(&str, u8)]) -> Div {
    let s = 12.67 * z * pt as f32 / 11.;
    div()
        .relative()
        .text_size(px(s))
        .line_height(px(s * 1.9))
        .child(rich(face, ink, parts))
}
fn heading(z: f32, s: f32, t: &'static str) -> Div {
    text(t, s * z, rgb(HEAD))
        .line_height(px(s * z * 1.5))
        .mt(px(10. * z))
        .font_weight(FontWeight::BOLD)
}
fn entries() -> Vec<Entry<usize>> {
    COMMANDS
        .iter()
        .enumerate()
        .map(|(command, &(name, _, shortcut))| Entry {
            command,
            name: name.into(),
            keywords: "",
            shortcut,
        })
        .collect()
}

impl Root {
    /// 重ねて出している物を閉じて、焦点を画面に戻す。
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.palette = None;
        self.dialog = false;
        window.focus(&self.base, cx);
        cx.notify();
    }

    fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close(window, cx);
        let mut p = Palette::default();
        p.update(&entries(), "");
        self.palette = Some((p, LineInput::default()));
        window.focus(&self.over, cx);
    }

    fn run(&mut self, command: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.close(window, cx);
        match command {
            0 => {
                self.dialog = true;
                window.focus(&self.over, cx);
            }
            1 => self.notice = Some(Kind::Error),
            2 => self.notice = Some(Kind::Warn),
            3 => self.notice = Some(Kind::Info),
            4 => self.nav = !self.nav,
            _ => self.start = true,
        }
    }

    /// IME なしの見本の入力（本物のアプリは `EntityInputHandler` で受ける）。
    fn palette_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some((p, input)) = self.palette.as_mut() else {
            return;
        };
        let k = &e.keystroke;
        match k.key.as_str() {
            "escape" => self.close(window, cx),
            "up" => p.step(false),
            "down" => p.step(true),
            "enter" => {
                if let Some(c) = p.chosen() {
                    self.run(c, window, cx);
                }
            }
            "backspace" => {
                input.backspace();
                p.update(&entries(), input.text());
            }
            _ => {
                let Some(typed) = k.key_char.as_deref().filter(|_| !k.modifiers.secondary(cx))
                else {
                    return;
                };
                input.replace(None, typed);
                p.update(&entries(), input.text());
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn overlays(&self, root: Div, cx: &mut Context<Self>) -> Div {
        root.when_some(self.palette.as_ref(), |root, (p, input)| {
            let typed = if input.text().is_empty() {
                text("機能の名前を入れる", 13., theme::TEXT_MUTED)
            } else {
                text(format!("{}|", input.text()), 13., theme::TEXT)
            };
            root.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .track_focus(&self.over)
                    .on_key_down(cx.listener(Self::palette_key))
                    .child(command_palette::window_view(
                        p,
                        &entries(),
                        WRITER,
                        |c| COMMANDS.get(c).map(|x| x.1),
                        |_| None,
                        typed,
                        |s: &mut Self, c, window, cx| s.run(c, window, cx),
                        |s: &mut Self, window, cx| s.close(window, cx),
                        cx,
                    )),
            )
        })
        .when(self.dialog, |root| {
            let close = || cx.listener(|s: &mut Self, _: &gpui::ClickEvent, w, cx| s.close(w, cx));
            root.child(dialog(
                &self.over,
                "PDF に書き出しますか",
                div().child(
                    "同じ場所に「開館準備報告書.pdf」を作ります。同じ名前の PDF があれば置き換えます。",
                ),
                [
                    button::normal("d-cancel", "やめる", WRITER).on_click(close()),
                    button::primary("d-ok", "書き出す", WRITER).on_click(close()),
                ],
                cx.listener(|s, _, w, cx| s.close(w, cx)),
            ))
        })
    }

    fn banner(&self, kind: Kind, cx: &mut Context<Self>) -> Div {
        let (message, actions): (_, &[&'static str]) = match kind {
            Kind::Error => (
                "保存できませんでした。ディスクの空きを確かめて、もう一度保存してください。",
                &["もう一度保存"],
            ),
            Kind::Warn => (
                "別のアプリがこのファイルを変えたので、自動保存を止めました。どちらを残すか選んでください。",
                &["読み直す", "別名で保存"],
            ),
            Kind::Info => ("PDF に書き出しました。", &[]),
        };
        let done = || {
            cx.listener(|s: &mut Self, _: &gpui::ClickEvent, _, cx| {
                s.notice = None;
                cx.notify();
            })
        };
        notice::message(kind, message)
            .children(
                actions
                    .iter()
                    .enumerate()
                    .map(|(i, &a)| notice::action(("n-act", i), a, WRITER).on_click(done())),
            )
            .child(notice::close_button("n-close", "閉じる").on_click(done()))
    }

    fn start_view(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let back = || {
            cx.listener(|s: &mut Self, _: &gpui::ClickEvent, _, cx| {
                s.start = false;
                cx.notify();
            })
        };
        let recent = [
            ("開館準備報告書.docx", "~/Documents/図書室"),
            ("利用のきまり.docx", "~/Documents/図書室/案"),
            (
                "とても長い名前の打ち合わせの記録（2026年12月の分、みんなに配る前の下書き、直しの途中）.docx",
                "~/Documents/図書室/打ち合わせ/2026年度/下書き/まだ確かめていないもの",
            ),
        ];
        start::start_screen(
            &icon::WRITER_MARK,
            "PPEW Writer",
            button::primary("s-new", "新しく作る", WRITER).on_click(back()),
            button::normal("s-open", "開く", WRITER).on_click(back()),
            recent
                .into_iter()
                .enumerate()
                .map(|(i, (n, p))| start::recent_row(("recent", i), n, p, WRITER).on_click(back()))
                .collect(),
        )
    }

    /// 紙の右の余白の印。押すと、その1件だけ開く。
    fn mark(&self, i: usize, z: f32, tight: bool, cx: &mut Context<Self>) -> Div {
        let (who, when, kind, body) = [
            (
                "確認担当",
                "12月21日 10:12",
                "文字の変更",
                "約370万円 → 372.9万円",
            ),
            (
                "確認担当",
                "12月21日 10:15",
                "コメント",
                "いちばん割合が高い家具（97.5%）にも触れてはどうでしょう。",
            ),
            (
                "るりあ",
                "12月21日 15:40",
                "文字の追加と削除",
                "このうち30万円を図書の追加に、残りを棚と床の修理にあてます。",
            ),
        ][i];
        let on = self.card == Some(i);
        let glyph = if i == 1 { icon::COMMENT } else { icon::HISTORY };
        let card = div()
            .absolute()
            .top(px(if tight { 34. } else { 0. }))
            .map(|d| if tight { d.right_0() } else { d.left(px(38.)) })
            .w(px(236.))
            .p(px(11.))
            .rounded(px(6.))
            .border_1()
            .border_color(theme::BORDER)
            .bg(theme::PANEL)
            .shadow(vec![
                BoxShadow::new(px(0.), px(8.), rgba(0x00000066).into()).blur_radius(px(24.)),
            ])
            .occlude()
            .text_color(theme::TEXT)
            .font_family(theme::UI_FONT)
            .line_height(px(18.))
            .child(
                row()
                    .gap(px(8.))
                    .child(text(who, 12., theme::TEXT).font_weight(FontWeight::BOLD))
                    .child(text(when, 11., theme::TEXT_MUTED)),
            )
            .child(text(
                kind,
                11.,
                if i == 1 { theme::WARN } else { WRITER.accent },
            ))
            .child(div().mt(px(2.)).text_size(px(12.)).child(body));
        div()
            .absolute()
            .top_0()
            .right(px(-83. * z - 38.))
            .child(
                shell::icon_button(("mark", i), glyph, kind, on, WRITER).on_click(cx.listener(
                    move |s, _, _, cx| {
                        s.card = (s.card != Some(i)).then_some(i);
                        cx.notify();
                    },
                )),
            )
            .when(on, |d| d.child(deferred(card)))
    }

    fn page(
        &self,
        second: bool,
        w: f32,
        h: f32,
        z: f32,
        tight: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        // とじる側（見開きの内側）を広くする。
        let (l, r) = match (self.mirror, second) {
            (false, _) => (83., 83.),
            (true, false) => (66., 100.),
            (true, true) => (100., 66.),
        };
        let page = div()
            .flex_none()
            .w(px(w))
            .h(px(h))
            .pl(px(l * z))
            .pr(px(r * z))
            .pt(px(40. * z))
            .flex()
            .flex_col()
            .gap(px(9. * z))
            .bg(rgb(0xffffff))
            .text_color(rgb(INK))
            .shadow(vec![
                BoxShadow::new(px(0.), px(6.), rgba(0x00000066).into()).blur_radius(px(28.)),
            ])
            .child(
                row()
                    .justify_between()
                    .child(text("開館準備報告書", 9.5 * z, rgb(0x5b6470)))
                    .child(text("海辺の図書室 準備会", 9.5 * z, rgb(0x5b6470))),
            );
        if second {
            return page
                .child(heading(z, 19., "3　建物と設備"))
                .child(heading(z, 14.3, "3.1　部屋のつくり"))
                .child(para(z, &[("入口の近くに子どもの本の棚を置き、奥に机と椅子を並べました。窓の側は、海を見ながら座って読める場所にしています。", 0)]))
                .child(heading(z, 14.3, "3.2　設備"))
                .child(para(z, &[("照明は明るさを変えられる物に替えました。案内用のタブレットは入口に1台あります。", 0)]));
        }
        let cols = [
            "区分|予算|実績|残り|使った割合",
            "内装|950,000|919,000|31,000|96.7%",
            "家具|1,000,000|975,200|24,800|97.5%",
            "設備|600,000|493,800|106,200|82.3%",
            "図書|1,400,000|1,146,600|253,400|81.9%",
            "広報|250,000|194,000|56,000|77.6%",
            "合計|4,200,000|3,728,600|471,400|88.8%",
        ];
        let table = div()
            .relative()
            .border_t_2()
            .border_b_2()
            .border_color(rgb(HEAD))
            .text_size(px(10.8 * z))
            .children(cols.into_iter().enumerate().map(|(i, r)| {
                row()
                    .h(px(25.6 * z))
                    .when(i == 0, |s| s.bg(rgb(0xe6eef9)))
                    .when(i == 0 || i == 6, |s| s.font_weight(FontWeight::BOLD))
                    .when(i > 0, |s| {
                        s.border_t_1()
                            .border_color(rgb(if i == 6 { HEAD } else { 0xd5d9df }))
                    })
                    .children(r.split('|').enumerate().map(|(j, c)| {
                        div()
                            .flex_1()
                            .px(px(8.6 * z))
                            .flex()
                            .when(j > 0, |s| s.justify_end())
                            .child(c)
                    }))
            }))
            .child(self.mark(1, z, tight, cx));
        page.child(heading(z, 19., "2　予算と実績"))
            .child(
                para_in(z, self.pt, FONTS[self.font].1, COLORS[self.color].0, &[("予算は420万円、実績は", 0), ("約370万円", 1), ("372.9万円", 2), ("でした。使った割合は88.8%で、", 0), ("5つの区分すべてが予算の中に収まりました", 3), ("。区分ごとの金額は表1のとおりです。", 0)])
                    .child(self.mark(0, z, tight, cx)),
            )
            .child(
                row()
                    .justify_center()
                    .child(text("表1　区分ごとの予算と実績（円）", 10.4 * z, rgb(INK))),
            )
            .child(table)
            .child(heading(z, 14.3, "2.1　区分ごとの使いみち"))
            .child(para(z, &[("内装は床の張り替えと壁の塗装に、手すりと段差の工事を足しました。家具は本棚14台、閲覧テーブル4台、椅子16脚が中心です。図書は児童書320冊を含む835冊と、雑誌12誌の定期購読にあてています。", 0)]))
            .child(heading(z, 14.3, "2.2　残りの使いみち"))
            .child(
                para(z, &[("残りは47.1万円です。", 0), ("このうち30万円を図書の追加に、残りを棚と床の修理にあてます。", 2), ("使いみちは未定です。", 1)])
                    .child(self.mark(2, z, tight, cx)),
            )
            .child(para(z, &[("棚の空きは全体の2割ほどあります。来館した人の希望を聞いてから選ぶため、追加の購入は1月のふり返りの後に始めます。", 0)]))
    }

    fn tools(&self, narrow: bool, cx: &mut Context<Self>) -> Div {
        let toggle = |m: Menu| {
            cx.listener(move |s: &mut Self, _: &gpui::ClickEvent, window, cx| {
                let open = s.menu != Some(m);
                s.close(window, cx);
                if open {
                    s.menu = Some(m);
                    window.focus(&s.over, cx);
                }
            })
        };
        let dismiss = || cx.listener(|s: &mut Self, _: &(), window, cx| s.close(window, cx));
        let pick = |command: usize| {
            cx.listener(move |s: &mut Self, _: &gpui::ClickEvent, window, cx| {
                s.run(command, window, cx)
            })
        };
        let step = |d: i32| {
            cx.listener(move |s: &mut Self, _: &gpui::ClickEvent, _, cx| {
                s.pt = s.pt.saturating_add_signed(d).clamp(1, 400);
                cx.notify();
            })
        };
        let open_side = |k: Side| {
            cx.listener(move |s: &mut Self, _: &gpui::ClickEvent, _, cx| {
                s.side = (s.side != Some(k)).then_some(k);
                cx.notify();
            })
        };
        let set = |f: fn(&mut Self, usize), i: usize| {
            cx.listener(move |s: &mut Self, _: &gpui::ClickEvent, window, cx| {
                f(s, i);
                s.close(window, cx);
            })
        };
        shell::tool_bar()
            .child(
                ib("nav", icon::TOC, "見出しの一覧", self.nav).on_click(cx.listener(
                    |s, _, _, cx| {
                        s.nav = !s.nav;
                        cx.notify();
                    },
                )),
            )
            .child(shell::sep())
            .child(menu_anchor(
                side::drop(
                    "style",
                    "段落の種類",
                    format!("スタイル：{}", STYLES[self.style].0),
                    WRITER,
                )
                .w(px(148.))
                .h(px(30.))
                .flex_none()
                .tooltip(shell::tip("段落の種類（見出し・ふつうの文など）を選ぶ"))
                .on_click(toggle(Menu::Style)),
                (self.menu == Some(Menu::Style)).then(|| {
                    menu(&self.over, 230., dismiss()).children(STYLES.into_iter().enumerate().map(
                        |(i, (a, b))| {
                            menu_row(("st", i), a, b).on_click(set(|s, i| s.style = i, i))
                        },
                    ))
                }),
            ))
            .child(menu_anchor(
                side::drop("font", "書体", FONTS[self.font].0, WRITER)
                    .w(px(124.))
                    .h(px(30.))
                    .ml(px(4.))
                    .flex_none()
                    .tooltip(shell::tip("書体"))
                    .on_click(toggle(Menu::Font)),
                (self.menu == Some(Menu::Font)).then(|| {
                    menu(&self.over, 200., dismiss()).children(FONTS.into_iter().enumerate().map(
                        |(i, (a, face))| {
                            menu_row(("fo", i), a, "")
                                .font_family(face)
                                .on_click(set(|s, i| s.font = i, i))
                        },
                    ))
                }),
            ))
            .child(shell::stepper(
                format!("{} pt", self.pt),
                shell::zoom_button("pt-", icon::MINUS, "文字を 1pt 小さく", WRITER)
                    .on_click(step(-1)),
                shell::zoom_button("pt+", icon::PLUS, "文字を 1pt 大きく", WRITER)
                    .on_click(step(1)),
            ))
            .child(ib("b", icon::BOLD, "太字", false))
            .child(ib("i", icon::ITALIC, "斜体", false))
            .child(ib("u", icon::UNDERLINE, "下線", false))
            .child(menu_anchor(
                ib("color", icon::FORMAT, "文字の色", false)
                    .relative()
                    .child(
                        // 暗い地でも見えるように、いまの色の線に枠を付ける。
                        div()
                            .absolute()
                            .bottom(px(1.))
                            .left(px(6.))
                            .w(px(16.))
                            .h(px(5.))
                            .border_1()
                            .border_color(theme::EDGE)
                            .bg(rgb(COLORS[self.color].0)),
                    )
                    .on_click(toggle(Menu::Color)),
                (self.menu == Some(Menu::Color)).then(|| {
                    menu(&self.over, 176., dismiss()).child(row().p(px(4.)).gap(px(6.)).children(
                        COLORS.into_iter().enumerate().map(|(i, (c, n))| {
                            side::swatch(("co", i), rgb(c), n, i == self.color, WRITER)
                                .on_click(set(|s, i| s.color = i, i))
                        }),
                    ))
                }),
            ))
            .child(ib("bl", icon::BULLETS, "箇条書き", false))
            .child(ib("al", icon::ALIGN_LEFT, "そろえ", false))
            .child(shell::sep())
            .child(menu_anchor(
                shell::tool("insert", icon::PLUS, "挿入", false, WRITER)
                    .on_click(toggle(Menu::Insert)),
                (self.menu == Some(Menu::Insert)).then(|| {
                    let item =
                        |i: usize, a| menu_row(("in", i), a, "").on_click(toggle(Menu::Insert));
                    menu(&self.over, 200., dismiss())
                        .child(item(0, "表"))
                        .child(item(1, "画像"))
                        .child(item(2, "脚注"))
                        .child(item(3, "目次"))
                        .child(menu_sep())
                        .child(item(4, "コメント"))
                        .child(item(5, "改ページ"))
                }),
            ))
            .child(
                shell::tool(
                    "page",
                    icon::PAGES,
                    "ページ",
                    self.side == Some(Side::Page),
                    WRITER,
                )
                .on_click(open_side(Side::Page)),
            )
            .child(
                shell::tool("track", icon::HISTORY, "変更を記録", self.track, WRITER).on_click(
                    cx.listener(|s, _, _, cx| {
                        s.track = !s.track;
                        cx.notify();
                    }),
                ),
            )
            .child(spacer())
            .child(
                shell::search_box("search", WRITER)
                    .when(narrow, |b| b.w(px(148.)))
                    .on_click(cx.listener(|s, _, window, cx| s.open_palette(window, cx))),
            )
            .child(menu_anchor(
                shell::tool("export", icon::PDF, "書き出し", false, WRITER)
                    .on_click(toggle(Menu::Export)),
                (self.menu == Some(Menu::Export)).then(|| {
                    let mut m = menu(&self.over, 330., dismiss());
                    for (i, (a, b, ready)) in EXPORTS.into_iter().enumerate() {
                        m = if ready {
                            // 見本で中身があるのは PDF だけ。ほかは閉じるだけ。
                            let row = menu_row(("ex", i), a, b);
                            m.child(if i == 0 {
                                row.on_click(pick(0))
                            } else {
                                row.on_click(toggle(Menu::Export))
                            })
                        } else {
                            m.child(menu_row_off(a, "まだ使えません"))
                        };
                    }
                    m
                }),
            ))
            .child(
                ib(
                    "side",
                    icon::PANEL_RIGHT,
                    "段落の細かい設定",
                    self.side == Some(Side::Text),
                )
                .on_click(open_side(Side::Text)),
            )
    }

    fn side_panel(&self, k: Side, cx: &mut Context<Self>) -> Div {
        let head = side::tabs()
            .child(
                side::tab("t1", "段落", k == Side::Text, WRITER).on_click(cx.listener(
                    |s, _, _, cx| {
                        s.side = Some(Side::Text);
                        cx.notify();
                    },
                )),
            )
            .child(
                side::tab("t2", "ページ", k == Side::Page, WRITER).on_click(cx.listener(
                    |s, _, _, cx| {
                        s.side = Some(Side::Page);
                        cx.notify();
                    },
                )),
            )
            .child(spacer())
            .child(
                ib("close", icon::CLOSE, "閉じる", false).on_click(cx.listener(|s, _, _, cx| {
                    s.side = None;
                    cx.notify();
                })),
            );
        let two = |a: Stateful<Div>, b: Stateful<Div>| row().flex_1().gap(px(6.)).child(a).child(b);
        if k == Side::Text {
            // 道具バーにある物（書体・大きさ・色・太字・そろえ）は、ここに重ねて置かない。
            return side::panel().child(head).child(
                side::section("段落")
                    .child(side::row(
                        "行間",
                        side::number("ln", "行間", "", "1.9", "倍", WRITER),
                    ))
                    .child(side::row(
                        "前後",
                        two(
                            side::number("bf", "前", "前", "0", "pt", WRITER),
                            side::number("af", "後", "後", "8", "pt", WRITER),
                        ),
                    ))
                    .child(side::row(
                        "字下げ",
                        two(
                            side::number("in", "左の字下げ", "左", "0", "字", WRITER),
                            side::number("fi", "1行目の字下げ", "1行目", "0", "字", WRITER),
                        ),
                    )),
            );
        }
        let pick2 = |id: &'static str, a, b, on: bool, set: fn(&mut Self, bool)| {
            side::pick()
                .child(
                    side::pick_item((id, 0usize), a, !on, WRITER).on_click(cx.listener(
                        move |s, _, _, cx| {
                            set(s, false);
                            cx.notify();
                        },
                    )),
                )
                .child(
                    side::pick_item((id, 1usize), b, on, WRITER).on_click(cx.listener(
                        move |s, _, _, cx| {
                            set(s, true);
                            cx.notify();
                        },
                    )),
                )
        };
        let mm: [SharedString; 2] = {
            let (_, w, h) = PAPERS[self.paper];
            let (w, h) = if self.landscape { (h, w) } else { (w, h) };
            [w.to_string().into(), h.to_string().into()]
        };
        let [w, h] = mm;
        side::panel()
            .child(head)
            .child(
                side::section("紙")
                    .child(div().flex().flex_wrap().gap(px(6.)).children(
                        PAPERS.into_iter().enumerate().map(|(i, (n, _, _))| {
                            let on = self.paper == i;
                            button::button(("paper", i), n)
                                .h(px(28.))
                                .w(px(76.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(5.))
                                .bg(if on { WRITER.tint } else { theme::BACKGROUND })
                                .child(text(n, 12., if on { WRITER.accent } else { theme::TEXT }))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.paper = i;
                                    cx.notify();
                                }))
                        }),
                    ))
                    .child(side::row(
                        "幅 × 高さ",
                        two(
                            side::number(
                                "pw",
                                "紙の幅",
                                "",
                                text(w, 12., theme::TEXT),
                                "mm",
                                WRITER,
                            ),
                            side::number(
                                "ph",
                                "紙の高さ",
                                "",
                                text(h, 12., theme::TEXT),
                                "mm",
                                WRITER,
                            ),
                        ),
                    ))
                    .child(side::row(
                        "向き",
                        pick2("ori", "縦", "横", self.landscape, |s, v| s.landscape = v),
                    )),
            )
            .child(
                side::section("見せ方")
                    .child(side::row(
                        "並べ方",
                        pick2("spr", "1ページ", "見開き", self.spread, |s, v| {
                            s.spread = v
                        }),
                    ))
                    .child(
                        side::toggle("mir", "とじる側の余白を広くする", self.mirror, WRITER)
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.mirror = !s.mirror;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                side::section("余白")
                    .child(side::row(
                        "上下",
                        two(
                            side::number("mt", "上の余白", "上", "25", "mm", WRITER),
                            side::number("mb", "下の余白", "下", "25", "mm", WRITER),
                        ),
                    ))
                    .child(side::row(
                        "左右",
                        two(
                            side::number("ml", "左の余白", "左", "25", "mm", WRITER),
                            side::number("mr", "右の余白", "右", "25", "mm", WRITER),
                        ),
                    )),
            )
    }

    fn outline(&self) -> Div {
        let items = [
            ("1  はじめに", 0),
            ("1.1  準備を始めた理由", 1),
            ("1.2  進め方", 1),
            ("2  予算と実績", 2),
            ("2.1  区分ごとの使いみち", 1),
            ("2.2  残りの使いみち", 1),
            ("3  建物と設備", 0),
            ("3.1  部屋のつくり", 1),
            ("3.2  設備", 1),
            ("4  これから", 0),
            ("4.1  手伝いのお願い", 1),
        ];
        div()
            .flex_none()
            .w(px(NAV_W))
            .p(px(8.))
            .bg(theme::PANEL)
            .border_r_1()
            .border_color(theme::BORDER)
            .children(items.into_iter().enumerate().map(|(i, (s, k))| {
                row()
                    .id(("nav", i))
                    .h(px(30.))
                    .pl(px(if k == 1 { 22. } else { 8. }))
                    .rounded(px(5.))
                    .hover(|s| s.bg(theme::HOVER))
                    .when(k == 2, |s| s.bg(WRITER.tint))
                    .child(
                        text(s, 12., if k == 2 { WRITER.accent } else { theme::TEXT })
                            .when(k != 1, |s| s.font_weight(FontWeight::BOLD)),
                    )
            }))
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = shell::title_bar(&icon::WRITER_MARK, "開館準備報告書.docx")
            .child(shell::save_state(icon::CHECK, "保存済み", false))
            .child(spacer())
            .child(ib("undo", icon::UNDO, "元に戻す（⌘Z）", false))
            .child(ib("redo", icon::REDO, "やり直す（⇧⌘Z）", false))
            .child(
                shell::mode_switch()
                    .child(shell::mode("edit", icon::PEN, "編集", true, WRITER))
                    .child(shell::mode("read", icon::EYE, "閲覧", false, WRITER)),
            );

        let root = shell::root()
            .track_focus(&self.base)
            .on_key_down(cx.listener(|s, e: &KeyDownEvent, window, cx| {
                let m = &e.keystroke.modifiers;
                if !s.dialog && is_palette_key(&e.keystroke.key, m.secondary(cx), m.shift) {
                    s.open_palette(window, cx);
                }
            }))
            .child(if self.start {
                shell::title_bar(&icon::WRITER_MARK, "PPEW Writer")
            } else {
                title
            });
        if self.start {
            return self.overlays(root.child(self.start_view(cx)), cx);
        }

        let (_, mut w, mut h) = PAPERS[self.paper];
        if self.landscape {
            (w, h) = (h, w);
        }
        let room = f32::from(window.viewport_size().width)
            - if self.nav { NAV_W } else { 0. }
            - if self.side.is_some() { SIDE_W } else { 0. };
        let n = if self.spread { 2. } else { 1. };
        // 左右に印の分（48ずつ）を空けて、入るいちばん大きい倍率にする。
        let z = ((room - 96. - 2. * (n - 1.)) / (w * MM * n)).min(MAX_ZOOM);
        let (pw, ph) = (w * MM * z, h * MM * z);
        let tight = room - pw * n < 2. * 290.;
        let center = div()
            .id("center")
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .justify_center()
                    .gap(px(2.))
                    .py(px(24.))
                    .child(self.page(false, pw, ph, z, tight, cx))
                    .when(self.spread, |d| {
                        d.child(self.page(true, pw, ph, z, tight, cx))
                    }),
            );

        let foot = shell::status_bar()
            .child("3 / 5ページ")
            .child("1,222文字")
            .child(if self.track {
                "変更を記録中"
            } else {
                "変更は記録していません"
            })
            .child(spacer())
            .child(format!("{}%", (z * 78.6).round()));

        let root = root
            .child(self.tools(window.viewport_size().width < px(1360.), cx))
            .when_some(self.notice, |d, kind| d.child(self.banner(kind, cx)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(self.nav, |d| d.child(self.outline()))
                    .child(center)
                    .when_some(self.side, |d, k| d.child(self.side_panel(k, cx))),
            )
            .child(foot);
        self.overlays(root, cx)
    }
}

fn main() {
    // 画面を撮るときに、始めの状態を名前で選ぶ:
    // page / spread / export / comment / palette / dialog / notice / start
    let start = std::env::args().nth(1).unwrap_or_default();
    gpui_platform::application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
        let r = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(shell::titlebar_options("PPEW Writer 見本")),
                ..Default::default()
            },
            |window, cx| {
                let root = cx.new(|cx| Root {
                    base: cx.focus_handle(),
                    over: cx.focus_handle(),
                    palette: None,
                    dialog: false,
                    notice: (start == "notice").then_some(Kind::Warn),
                    start: start == "start",
                    nav: false,
                    side: matches!(&*start, "page" | "spread").then_some(Side::Page),
                    menu: (start == "export").then_some(Menu::Export),
                    card: (start == "comment").then_some(1),
                    style: 0,
                    font: 0,
                    color: 0,
                    track: true,
                    pt: 11,
                    paper: 0,
                    landscape: start == "page",
                    spread: start == "spread",
                    mirror: start == "spread",
                });
                root.update(cx, |s, cx| {
                    window.focus(&s.base, cx);
                    match &*start {
                        "palette" => s.open_palette(window, cx),
                        "dialog" => s.run(0, window, cx),
                        "export" => window.focus(&s.over, cx),
                        _ => {}
                    }
                });
                root
            },
        );
        if let Err(e) = r {
            eprintln!("画面を開けません: {e}");
        }
        cx.activate(true);
    });
}

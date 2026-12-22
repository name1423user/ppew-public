//! 見本: 新しい Writer の画面を押して試す（見本の文字だけ。ファイルは読まず、書き出しもしない）。
use gpui::{
    App, Bounds, BoxShadow, Context, Div, ElementId, FontWeight, Hsla, SharedString, Stateful,
    StyledText, TextRun, Window, WindowBounds, WindowOptions, deferred, div, font, prelude::*, px,
    rgb, rgba, size,
};
use ppew_ui::shell::{self, spacer, text};
use ppew_ui::theme::{self, WRITER};
use ppew_ui::{button::button, icon, side};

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

#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Insert,
    Export,
    Style,
}
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Text,
    Page,
}

struct Root {
    nav: bool,
    side: Option<Side>,
    menu: Option<Menu>,
    card: Option<usize>,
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
fn rich(parts: &[(&str, u8)]) -> StyledText {
    let mut s = String::new();
    let mut runs = vec![];
    for (p, k) in parts {
        s.push_str(p);
        let c: Hsla = rgb([INK, 0xb3372c, 0x1d5bb8, INK][*k as usize]).into();
        runs.push(TextRun {
            len: p.len(),
            font: font(SERIF),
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
fn para(z: f32, pt: u32, parts: &[(&str, u8)]) -> Div {
    let s = 12.67 * z * pt as f32 / 11.;
    div()
        .relative()
        .text_size(px(s))
        .line_height(px(s * 1.9))
        .child(rich(parts))
}
fn heading(z: f32, s: f32, t: &'static str) -> Div {
    text(t, s * z, rgb(HEAD))
        .line_height(px(s * z * 1.5))
        .mt(px(10. * z))
        .font_weight(FontWeight::BOLD)
}
fn menu_box(w: f32) -> Div {
    div()
        .absolute()
        .top(px(34.))
        .w(px(w))
        .p(px(6.))
        .rounded(px(8.))
        .border_1()
        .border_color(theme::BORDER)
        .bg(theme::RAISE)
        .shadow(vec![
            BoxShadow::new(px(0.), px(12.), rgba(0x00000080).into()).blur_radius(px(32.)),
        ])
        .occlude()
}
fn menu_row(id: impl Into<ElementId>, label: &'static str, note: &'static str) -> Stateful<Div> {
    button(id)
        .flex()
        .items_center()
        .h(px(30.))
        .px(px(9.))
        .gap(px(12.))
        .rounded(px(5.))
        .hover(|s| s.bg(theme::HOVER))
        .child(text(label, 12., theme::TEXT))
        .child(spacer())
        .child(text(note, 11., theme::TEXT_MUTED))
}

impl Root {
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
                .child(para(z, 11, &[("入口の近くに子どもの本の棚を置き、奥に机と椅子を並べました。窓の側は、海を見ながら座って読める場所にしています。", 0)]))
                .child(heading(z, 14.3, "3.2　設備"))
                .child(para(z, 11, &[("照明は明るさを変えられる物に替えました。案内用のタブレットは入口に1台あります。", 0)]));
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
                para(z, self.pt, &[("予算は420万円、実績は", 0), ("約370万円", 1), ("372.9万円", 2), ("でした。使った割合は88.8%で、", 0), ("5つの区分すべてが予算の中に収まりました", 3), ("。区分ごとの金額は表1のとおりです。", 0)])
                    .child(self.mark(0, z, tight, cx)),
            )
            .child(
                row()
                    .justify_center()
                    .child(text("表1　区分ごとの予算と実績（円）", 10.4 * z, rgb(INK))),
            )
            .child(table)
            .child(heading(z, 14.3, "2.1　区分ごとの使いみち"))
            .child(para(z, 11, &[("内装は床の張り替えと壁の塗装に、手すりと段差の工事を足しました。家具は本棚14台、閲覧テーブル4台、椅子16脚が中心です。図書は児童書320冊を含む835冊と、雑誌12誌の定期購読にあてています。", 0)]))
            .child(heading(z, 14.3, "2.2　残りの使いみち"))
            .child(
                para(z, 11, &[("残りは47.1万円です。", 0), ("このうち30万円を図書の追加に、残りを棚と床の修理にあてます。", 2), ("使いみちは未定です。", 1)])
                    .child(self.mark(2, z, tight, cx)),
            )
            .child(para(z, 11, &[("棚の空きは全体の2割ほどあります。来館した人の希望を聞いてから選ぶため、追加の購入は1月のふり返りの後に始めます。", 0)]))
    }

    fn tools(&self, cx: &mut Context<Self>) -> Div {
        let toggle = |m: Menu| {
            cx.listener(move |s: &mut Self, _: &gpui::ClickEvent, _, cx| {
                s.menu = (s.menu != Some(m)).then_some(m);
                cx.notify();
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
        let styles = [
            ("標準", "ふつうの文"),
            ("見出し 1", "章の題"),
            ("見出し 2", "節の題"),
            ("引用", "ほかから引いた文"),
        ];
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
            .child(
                div()
                    .relative()
                    .child(
                        side::drop("style", "スタイル：標準", WRITER)
                            .w(px(136.))
                            .h(px(30.))
                            .flex_none()
                            .tooltip(shell::tip("段落の種類（見出し・ふつうの文など）を選ぶ"))
                            .on_click(toggle(Menu::Style)),
                    )
                    .when(self.menu == Some(Menu::Style), |d| {
                        d.child(deferred(menu_box(230.).children(
                            styles.into_iter().enumerate().map(|(i, (a, b))| {
                                menu_row(("st", i), a, b).on_click(toggle(Menu::Style))
                            }),
                        )))
                    }),
            )
            .child(
                row()
                    .mx(px(4.))
                    .h(px(30.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(theme::BORDER)
                    .bg(theme::BACKGROUND)
                    .child(
                        shell::zoom_button("pt-", icon::MINUS, "文字を 1pt 小さく", WRITER)
                            .on_click(step(-1)),
                    )
                    .child(
                        text(format!("{} pt", self.pt), 12., theme::TEXT)
                            .w(px(44.))
                            .flex()
                            .justify_center(),
                    )
                    .child(
                        shell::zoom_button("pt+", icon::PLUS, "文字を 1pt 大きく", WRITER)
                            .on_click(step(1)),
                    ),
            )
            .child(ib("b", icon::BOLD, "太字", false))
            .child(ib("i", icon::ITALIC, "斜体", false))
            .child(ib("u", icon::UNDERLINE, "下線", false))
            .child(ib("bl", icon::BULLETS, "箇条書き", false))
            .child(ib("al", icon::ALIGN_LEFT, "そろえ", false))
            .child(shell::sep())
            .child(
                div()
                    .relative()
                    .child(
                        shell::tool("insert", icon::PLUS, "挿入", false, WRITER)
                            .on_click(toggle(Menu::Insert)),
                    )
                    .when(self.menu == Some(Menu::Insert), |d| {
                        d.child(deferred(
                            menu_box(200.).children(
                                ["表", "画像", "脚注", "目次", "コメント", "改ページ"]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, a)| {
                                        menu_row(("in", i), a, "").on_click(toggle(Menu::Insert))
                                    }),
                            ),
                        ))
                    }),
            )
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
            .child(spacer())
            .child(shell::search_box("search", WRITER))
            .child(
                div()
                    .relative()
                    .child(
                        shell::tool("export", icon::PDF, "書き出し", false, WRITER)
                            .on_click(toggle(Menu::Export)),
                    )
                    .when(self.menu == Some(Menu::Export), |d| {
                        d.child(deferred(menu_box(370.).right_0().children(
                            EXPORTS.into_iter().enumerate().map(|(i, (a, b, ready))| {
                                menu_row(("ex", i), a, b)
                                    .when(!ready, |r| r.child(text("これから", 11., theme::WARN)))
                                    .on_click(toggle(Menu::Export))
                            }),
                        )))
                    }),
            )
            .child(
                ib(
                    "side",
                    icon::PANEL_RIGHT,
                    "細かい書式",
                    self.side == Some(Side::Text),
                )
                .on_click(open_side(Side::Text)),
            )
    }

    fn side_panel(&self, k: Side, cx: &mut Context<Self>) -> Div {
        let head = side::tabs()
            .child(
                side::tab("t1", "文字と段落", k == Side::Text, WRITER).on_click(cx.listener(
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
            // 道具バーにある物（スタイル・大きさ・太字・そろえ）は、ここに重ねて置かない。
            let colors = [
                (0x1d1d1f, "黒"),
                (0x24456f, "紺"),
                (0xb3372c, "赤"),
                (0x2d6b48, "緑"),
                (0x8a5b00, "茶"),
                (0x5b6470, "灰"),
            ];
            return side::panel()
                .child(head)
                .child(
                    side::section("文字")
                        .child(side::row(
                            "書体",
                            side::drop("font", "Noto Serif JP", WRITER),
                        ))
                        .child(side::row(
                            "色",
                            row()
                                .gap(px(5.))
                                .children(colors.into_iter().enumerate().map(|(i, (c, n))| {
                                    side::swatch(("color", i), rgb(c), n, i == 0, WRITER)
                                })),
                        )),
                )
                .child(
                    side::section("段落")
                        .child(side::row(
                            "行間",
                            side::number("ln", "", "1.9", "倍", WRITER),
                        ))
                        .child(side::row(
                            "前後",
                            two(
                                side::number("bf", "前", "0", "pt", WRITER),
                                side::number("af", "後", "8", "pt", WRITER),
                            ),
                        ))
                        .child(side::row(
                            "字下げ",
                            two(
                                side::number("in", "左", "0", "字", WRITER),
                                side::number("fi", "1行目", "0", "字", WRITER),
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
                            button(("paper", i))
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
                            side::number("pw", "", text(w, 12., theme::TEXT), "mm", WRITER),
                            side::number("ph", "", text(h, 12., theme::TEXT), "mm", WRITER),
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
                            side::number("mt", "上", "25", "mm", WRITER),
                            side::number("mb", "下", "25", "mm", WRITER),
                        ),
                    ))
                    .child(side::row(
                        "左右",
                        two(
                            side::number("ml", "左", "25", "mm", WRITER),
                            side::number("mr", "右", "25", "mm", WRITER),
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
            .child("変更を記録中")
            .child(spacer())
            .child(format!("{}%", (z * 78.6).round()));

        shell::root()
            .child(title)
            .child(self.tools(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(self.nav, |d| d.child(self.outline()))
                    .child(center)
                    .when_some(self.side, |d, k| d.child(self.side_panel(k, cx))),
            )
            .child(foot)
    }
}

fn main() {
    // 画面を撮るときに、始めの状態を名前で選ぶ: page / spread / export / comment
    let start = std::env::args().nth(1).unwrap_or_default();
    gpui_platform::application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
        let r = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(shell::titlebar_options("PPEW Writer 見本")),
                ..Default::default()
            },
            |_, cx| {
                cx.new(|_| Root {
                    nav: false,
                    side: matches!(&*start, "page" | "spread").then_some(Side::Page),
                    menu: (start == "export").then_some(Menu::Export),
                    card: (start == "comment").then_some(1),
                    pt: 11,
                    paper: 0,
                    landscape: start == "page",
                    spread: start == "spread",
                    mirror: start == "spread",
                })
            },
        );
        if let Err(e) = r {
            eprintln!("画面を開けません: {e}");
        }
        cx.activate(true);
    });
}

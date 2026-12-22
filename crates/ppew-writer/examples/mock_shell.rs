//! 試作: モックアップの Writer の編集画面を GPUI で描く（見本の文字だけ。ファイルは読まない）。
use gpui::{
    App, Bounds, BoxShadow, Context, Div, FontWeight, Hsla, StyledText, TextRun, Window,
    WindowBounds, WindowOptions, div, font, prelude::*, px, rgb, rgba, size,
};
use ppew_ui::icon;
use ppew_ui::shell::{self, spacer, text};
use ppew_ui::side;
use ppew_ui::theme::{self, WRITER};

const INK: u32 = 0x1d1d1f;
const HEAD: u32 = 0x24456f;
const SERIF: &str = "Hiragino Mincho ProN";

fn row() -> Div {
    div().flex().items_center()
}
fn t(s: &'static str, z: f32, c: u32) -> Div {
    text(s, z, rgb(c))
}
/// 道具バーのアイコンだけのボタン。
fn ib(id: &'static str, d: &'static str, name: &'static str) -> gpui::Stateful<Div> {
    shell::icon_button(id, d, name, false, WRITER)
}
fn tool(id: &'static str, d: &'static str, label: &'static str, on: bool) -> gpui::Stateful<Div> {
    shell::tool(id, d, label, on, WRITER)
}
/// 紙の中の文字（位置はモックアップの実測）。
fn at(x: f32, y: f32) -> Div {
    div().absolute().left(px(x - 231.)).top(px(y - 109.))
}
/// 色・打ち消し・下線・地の色が混ざる段落。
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
fn para(y: f32, parts: &[(&str, u8)]) -> Div {
    at(313.9, y)
        .w(px(522.))
        .text_size(px(12.67))
        .line_height(px(24.05))
        .child(rich(parts))
}
fn heading(y: f32, z: f32, s: &'static str) -> Div {
    at(313.9, y).child(t(s, z, HEAD).font_weight(FontWeight::BOLD))
}
fn card(
    y: f32,
    who: &'static str,
    when: &'static str,
    kind: &'static str,
    kc: gpui::Rgba,
    body: &'static str,
) -> Div {
    div()
        .absolute()
        .left(px(929.))
        .top(px(y))
        .w(px(224.))
        .p(px(10.))
        .rounded(px(6.))
        .border_1()
        .border_color(theme::BORDER)
        .bg(theme::PANEL)
        .child(
            row()
                .gap(px(8.))
                .child(text(who, 12., theme::TEXT).font_weight(FontWeight::BOLD))
                .child(text(when, 11., theme::TEXT_MUTED)),
        )
        .child(text(kind, 11., kc).mt(px(2.)))
        .child(
            div()
                .mt(px(2.))
                .text_size(px(12.))
                .line_height(px(19.2))
                .child(body),
        )
}

struct Root;
impl Render for Root {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let title = shell::title_bar(&icon::WRITER_MARK, "開館準備報告書.docx")
            .child(shell::save_state(icon::CHECK, "保存済み", false))
            .child(spacer())
            .child(
                row()
                    .child(ib("undo", icon::UNDO, "元に戻す（⌘Z）"))
                    .child(ib("redo", icon::REDO, "やり直す（⇧⌘Z）")),
            )
            .child(
                shell::mode_switch()
                    .child(shell::mode("edit", icon::PEN, "編集", true, WRITER))
                    .child(shell::mode("read", icon::EYE, "閲覧", false, WRITER)),
            );

        let tools = shell::tool_bar()
            .child(
                side::drop("style-tool", "標準", WRITER)
                    .w(px(112.))
                    .h(px(30.))
                    .flex_none()
                    .px(px(9.)),
            )
            .child(ib("b", icon::BOLD, "太字").ml(px(4.)))
            .child(ib("i", icon::ITALIC, "斜体"))
            .child(ib("u", icon::UNDERLINE, "下線"))
            .child(ib("s", icon::STRIKE, "打ち消し線"))
            .child(ib("f", icon::FILL, "塗りの色"))
            .child(shell::sep())
            .child(ib("bl", icon::BULLETS, "箇条書き"))
            .child(ib("nl", icon::NUMBERS, "番号付き"))
            .child(ib("al", icon::ALIGN_LEFT, "そろえ"))
            .child(shell::sep())
            .child(tool("tb", icon::TABLE, "表", false))
            .child(tool("im", icon::IMAGE, "画像", false))
            .child(tool("fn", icon::NOTE, "脚注", false))
            .child(tool("tc", icon::TOC, "目次", false))
            .child(shell::sep())
            .child(tool("tr", icon::HISTORY, "変更履歴", true))
            .child(tool("cm", icon::COMMENT, "コメント", false))
            .child(spacer())
            .child(shell::search_box("search", WRITER))
            .child(tool("pdf", icon::PDF, "PDF", false));

        let nav = div()
            .flex_none()
            .w(px(217.))
            .p(px(8.))
            .pt(px(12.))
            .bg(theme::PANEL)
            .border_r_1()
            .border_color(theme::BORDER)
            .child(
                text("見出し", 12., theme::TEXT_MUTED)
                    .px(px(8.))
                    .mb(px(8.))
                    .font_weight(FontWeight::MEDIUM),
            )
            .children(
                [
                    ("1  はじめに", 0),
                    ("1.1  準備を始めた理由", 1),
                    ("1.2  進め方", 1),
                    ("2  予算と実績", 0),
                    ("2.1  区分ごとの使いみち", 2),
                    ("2.2  残りの使いみち", 1),
                    ("3  建物と設備", 0),
                    ("3.1  部屋のつくり", 1),
                    ("3.2  設備", 1),
                    ("4  これから", 0),
                    ("4.1  手伝いのお願い", 1),
                ]
                .into_iter()
                .enumerate()
                .map(|(i, (s, k))| {
                    row()
                        .id(i)
                        .h(px(30.))
                        .pl(px(if k == 0 { 8. } else { 22. }))
                        .rounded(px(5.))
                        .hover(|s| s.bg(theme::HOVER))
                        .when(k == 2, |s| s.bg(WRITER.tint))
                        .child(
                            text(s, 12., if k == 2 { WRITER.accent } else { theme::TEXT })
                                .when(k == 0, |s| s.font_weight(FontWeight::BOLD)),
                        )
                }),
            );

        let cols = [
            "区分|予算|実績|残り|使った割合",
            "内装|950,000|919,000|31,000|96.7%",
            "家具|1,000,000|975,200|24,800|97.5%",
            "設備|600,000|493,800|106,200|82.3%",
            "図書|1,400,000|1,146,600|253,400|81.9%",
            "広報|250,000|194,000|56,000|77.6%",
            "合計|4,200,000|3,728,600|471,400|88.8%",
        ];
        let table = at(313.9, 312.1)
            .w(px(520.1))
            .border_t_2()
            .border_b_2()
            .border_color(rgb(HEAD))
            .text_size(px(10.8))
            .text_color(rgb(INK))
            .children(cols.into_iter().enumerate().map(|(i, r)| {
                div()
                    .flex()
                    .h(px(25.6))
                    .items_center()
                    .when(i == 0, |s| s.bg(rgb(0xe6eef9)))
                    .when(i == 0 || i == 6, |s| s.font_weight(FontWeight::BOLD))
                    .when(i > 0 && i < 6, |s| {
                        s.border_t_1().border_color(rgb(0xd5d9df))
                    })
                    .when(i == 6, |s| s.border_t_1().border_color(rgb(HEAD)))
                    .children(r.split('|').enumerate().map(|(j, c)| {
                        div()
                            .w(px(104.))
                            .px(px(8.6))
                            .flex()
                            .when(j > 0, |s| s.justify_end())
                            .child(c)
                    }))
            }));
        let shadow = BoxShadow::new(px(0.), px(6.), rgba(0x00000066).into()).blur_radius(px(28.));
        let paper = div().absolute().left(px(14.)).top(px(24.)).w(px(686.)).h(px(970.)).bg(rgb(0xffffff)).text_color(rgb(INK)).shadow(vec![shadow])
            .child(at(313.9, 150.5).child(t("開館準備報告書", 9.5, 0x5b6470)))
            .child(at(746.4, 150.5).child(t("海辺の図書室 準備会", 9.5, 0x5b6470)))
            .child(heading(192.4, 19., "2　予算と実績"))
            .child(para(232.5, &[("予算は420万円、実績は", 0), ("約370万円", 1), ("372.9万円", 2), ("でした。使った割合は88.8%で、", 0), ("5つの区分すべてが予算の中に収まりました", 3), ("。区分ごとの金額は表1のとおりです。", 0)]))
            .child(at(493.3, 290.2).child(t("表1　区分ごとの予算と実績（円）", 10.4, INK).font_weight(FontWeight::MEDIUM)))
            .child(table)
            .child(heading(511.7, 14.3, "2.1　区分ごとの使いみち"))
            .child(at(296.7, 540.6).w(px(2.6)).h(px(68.8)).rounded(px(2.)).bg(rgb(0x4b7fd0)))
            .child(para(538.5, &[("内装は床の張り替えと壁の塗装に、手すりと段差の工事を足しました。家具は本棚14台、閲覧テーブル4台、椅子16脚が中心です。図書は児童書320冊を含む835冊と、雑誌12誌の定期購読にあてています。", 0)]))
            .child(heading(629.2, 14.3, "2.2　残りの使いみち"))
            .child(para(656.3, &[("残りは47.1万円です。", 0), ("このうち30万円を図書の追加に、残りを棚と床の修理にあてます。", 2), ("使いみちは未定です。", 1)]))
            .child(para(711., &[("棚の空きは全体の2割ほどあります。来館した人の希望を聞いてから選ぶため、追加の購入は1月のふり返りの後に始めます。", 0)]));
        let center = div()
            .flex_1()
            .min_w_0()
            .relative()
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .left(px(14.))
                    .top_0()
                    .w(px(686.))
                    .h(px(4.))
                    .bg(rgb(0xffffff)),
            )
            .child(paper)
            .child(
                div()
                    .absolute()
                    .left(px(-217.))
                    .top(px(-85.))
                    .child(card(
                        231.,
                        "確認担当",
                        "12月21日 10:12",
                        "文字の変更",
                        WRITER.accent,
                        "約370万円 → 372.9万円",
                    ))
                    .child(card(
                        315.,
                        "確認担当",
                        "12月21日 10:15",
                        "コメント",
                        theme::WARN,
                        "いちばん割合が高い家具（97.5%）にも触れてはどうでしょう。",
                    ))
                    .child(card(
                        655.,
                        "るりあ",
                        "12月21日 15:40",
                        "文字の追加",
                        WRITER.accent,
                        "このうち30万円を図書の追加に、残りを棚と床の修理にあてます。",
                    ))
                    .child(card(
                        758.,
                        "るりあ",
                        "12月21日 15:41",
                        "文字の削除",
                        WRITER.accent,
                        "使いみちは未定です。",
                    )),
            );

        let swatches = [
            (0x1d1d1f, "黒"),
            (0x24456f, "紺"),
            (0xb3372c, "赤"),
            (0x2d6b48, "緑"),
            (0x8a5b00, "茶"),
            (0x5b6470, "灰"),
        ];
        let align = [
            (icon::ALIGN_LEFT, "左そろえ"),
            (icon::ALIGN_CENTER, "中央そろえ"),
            (icon::ALIGN_RIGHT, "右そろえ"),
            (icon::ALIGN_JUSTIFY, "両端そろえ"),
        ];
        let size_row = row()
            .gap(px(2.))
            .child(
                side::number("size", "", "11", "pt", WRITER)
                    .flex_none()
                    .w(px(78.))
                    .mr(px(4.)),
            )
            .child(ib("b2", icon::BOLD, "太字"))
            .child(ib("i2", icon::ITALIC, "斜体"))
            .child(ib("u2", icon::UNDERLINE, "下線"));
        let side = side::panel()
            .child(
                side::tabs()
                    .child(side::tab("t-text", "文字と段落", true, WRITER))
                    .child(side::tab("t-page", "ページ設定", false, WRITER))
                    .child(spacer())
                    .child(ib("panel", icon::PANEL_RIGHT, "右の欄を閉じる")),
            )
            .child(
                side::section("スタイル").child(row().child(side::drop("style", "標準", WRITER))),
            )
            .child(
                side::section("文字")
                    .child(side::row(
                        "書体",
                        side::drop("font", "Noto Serif JP", WRITER),
                    ))
                    .child(side::row("大きさ", size_row))
                    .child(side::row(
                        "色",
                        row()
                            .gap(px(5.))
                            .children(swatches.into_iter().enumerate().map(|(i, (c, name))| {
                                side::swatch(("color", i), rgb(c), name, false, WRITER)
                            })),
                    )),
            )
            .child(
                side::section("段落")
                    .child(side::row(
                        "そろえ",
                        row().children(align.into_iter().enumerate().map(|(i, (d, name))| {
                            shell::icon_button(("align", i), d, name, i == 3, WRITER).size(px(28.))
                        })),
                    ))
                    .child(side::row(
                        "行間",
                        side::number("line", "", "1.9", "倍", WRITER),
                    ))
                    .child(side::row(
                        "前後",
                        row()
                            .flex_1()
                            .gap(px(6.))
                            .child(side::number("before", "前", "0", "pt", WRITER))
                            .child(side::number("after", "後", "8", "pt", WRITER)),
                    ))
                    .child(side::row(
                        "字下げ",
                        row()
                            .flex_1()
                            .gap(px(6.))
                            .child(side::number("indent", "左", "0", "字", WRITER))
                            .child(side::number("first", "1行目", "0", "字", WRITER)),
                    )),
            );

        let foot = shell::status_bar()
            .child("3 / 5ページ")
            .child("1,222文字")
            .child(
                row()
                    .gap(px(6.))
                    .child(div().size(px(7.)).rounded_full().bg(WRITER.accent))
                    .child(text("変更を記録中", 12., theme::TEXT)),
            )
            .child(spacer())
            .child(
                row()
                    .gap(px(2.))
                    .child(shell::zoom_button("zoom-out", icon::MINUS, "縮小", WRITER))
                    .child(
                        text("86%", 12., theme::TEXT_MUTED)
                            .w(px(40.))
                            .flex()
                            .justify_center(),
                    )
                    .child(shell::zoom_button("zoom-in", icon::PLUS, "拡大", WRITER)),
            );

        shell::root()
            .child(title)
            .child(tools)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(nav)
                    .child(center)
                    .child(side),
            )
            .child(foot)
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
        let r = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(shell::titlebar_options("PPEW UI 試作")),
                ..Default::default()
            },
            |_, cx| cx.new(|_| Root),
        );
        if let Err(e) = r {
            eprintln!("画面を開けません: {e}");
        }
        cx.activate(true);
    });
}

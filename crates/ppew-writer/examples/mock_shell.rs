//! 試作: モックアップの Writer の編集画面を GPUI で描く（見本の文字だけ。ファイルは読まない）。
use gpui::{
    App, Bounds, BoxShadow, Context, Div, FontWeight, Hsla, StyledText, TextRun, Window,
    WindowBounds, WindowOptions, div, font, point, prelude::*, px, rgb, rgba, size, svg,
};

const DESK: u32 = 0x151413;
const PANEL: u32 = 0x1f1d1c;
const HOVER: u32 = 0x363330;
const LINE: u32 = 0x35322f;
const TEXT: u32 = 0xefebe6;
const MUTE: u32 = 0xaaa39b;
const WARN: u32 = 0xe9c558;
const AC: u32 = 0x86b2f5;
const TINT: u32 = 0x25324a;
const INK: u32 = 0x1d1d1f;
const HEAD: u32 = 0x24456f;
const SERIF: &str = "Hiragino Mincho ProN";

fn icon(d: &str, s: f32, c: u32) -> gpui::Svg {
    let x = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="{d}"/></svg>"##
    );
    svg()
        .data(x.as_bytes())
        .size(px(s))
        .flex_none()
        .text_color(rgb(c))
}
fn layer(body: &str, c: u32, a: f32) -> gpui::Svg {
    let x = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32" fill="none">{body}</svg>"##
    );
    let mut h: Hsla = rgb(c).into();
    h.a = a;
    svg()
        .data(x.as_bytes())
        .absolute()
        .top_0()
        .left_0()
        .size(px(18.))
        .text_color(h)
}
fn row() -> Div {
    div().flex().items_center()
}
fn t(s: &'static str, z: f32, c: u32) -> Div {
    div()
        .text_size(px(z))
        .text_color(rgb(c))
        .whitespace_nowrap()
        .child(s)
}
fn sep() -> Div {
    div()
        .w(px(1.))
        .h(px(20.))
        .mx(px(5.))
        .flex_none()
        .bg(rgb(LINE))
}
fn tool(id: &'static str, d: &str, label: &'static str, on: bool) -> gpui::Stateful<Div> {
    let c = if on { AC } else { TEXT };
    row()
        .id(id)
        .h(px(30.))
        .gap(px(6.))
        .px(px(if label.is_empty() { 7. } else { 9. }))
        .rounded(px(5.))
        .when(on, |s| s.bg(rgb(TINT)))
        .hover(|s| s.bg(rgb(HOVER)))
        .child(icon(d, 16., c))
        .when(!label.is_empty(), |s| s.child(t(label, 12., c)))
}
fn field() -> Div {
    row()
        .h(px(28.))
        .px(px(8.))
        .gap(px(4.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(LINE))
        .bg(rgb(DESK))
}
fn num(l: &'static str, v: &'static str, u: &'static str) -> Div {
    field()
        .flex_1()
        .child(t(l, 11., MUTE))
        .child(div().flex_1())
        .child(t(v, 12., TEXT))
        .child(t(u, 11., MUTE))
}
fn drop(s: &'static str) -> Div {
    field()
        .flex_1()
        .justify_between()
        .child(t(s, 12., TEXT))
        .child(icon("M4.5 6.5L8 10l3.5-3.5", 12., MUTE))
}
fn prop(l: &'static str, body: Div) -> Div {
    row()
        .min_h(px(28.))
        .gap(px(8.))
        .child(t(l, 12., MUTE).w(px(64.)).flex_none())
        .child(body.flex_1())
}
fn sec(title: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .pt(px(14.))
        .pb(px(16.))
        .px(px(16.))
        .border_b_1()
        .border_color(rgb(LINE))
        .child(t(title, 12., TEXT).font_weight(FontWeight::BOLD))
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
    kc: u32,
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
        .border_color(rgb(LINE))
        .bg(rgb(PANEL))
        .child(
            row()
                .gap(px(8.))
                .child(t(who, 12., TEXT).font_weight(FontWeight::BOLD))
                .child(t(when, 11., MUTE)),
        )
        .child(t(kind, 11., kc).mt(px(2.)))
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
        let title = row().flex_none().h(px(38.)).pl(px(86.)).pr(px(10.)).gap(px(12.)).bg(rgb(PANEL))
            .child(row().gap(px(8.))
                .child(div().relative().size(px(18.)).flex_none()
                    .child(layer(r##"<path d="M5 2h16l6 6v22H5z" fill="#000"/>"##, AC, 1.))
                    .child(layer(r##"<path d="M21 2v6h6z" fill="#000"/>"##, 0x171311, 0.38))
                    .child(layer(r##"<path d="M10 13h12M10 18.5h12M10 24h7" stroke="#000" stroke-width="2.6"/>"##, 0x171311, 1.)))
                .child(t("開館準備報告書.docx", 13., TEXT).font_weight(FontWeight::MEDIUM)))
            .child(row().gap(px(5.)).child(icon("M3 8.5L6.5 12L13 4.5", 12., MUTE)).child(t("保存済み", 12., MUTE)))
            .child(div().flex_1())
            .child(row().child(tool("undo", "M5.5 3L2.5 6l3 3M2.5 6H10a3.5 3.5 0 0 1 0 7H6", "", false))
                .child(tool("redo", "M10.5 3l3 3l-3 3M13.5 6H6a3.5 3.5 0 0 0 0 7h4", "", false)))
            .child(row().h(px(26.)).p(px(2.)).rounded(px(6.)).bg(rgb(DESK))
                .child(row().h(px(22.)).px(px(10.)).gap(px(5.)).rounded(px(4.)).bg(rgb(HOVER)).child(icon("M3 13l.6-2.8L11 2.8l2.2 2.2l-7.4 7.4zM9.6 4.2l2.2 2.2", 13., TEXT)).child(t("編集", 12., TEXT)))
                .child(row().h(px(22.)).px(px(10.)).gap(px(5.)).child(icon("M1.5 8S4 3.5 8 3.5S14.5 8 14.5 8S12 12.5 8 12.5S1.5 8 1.5 8zM10 8a2 2 0 1 1-4 0a2 2 0 0 1 4 0z", 13., MUTE)).child(t("閲覧", 12., MUTE))));

        let tools = row().flex_none().h(px(47.)).px(px(10.)).gap(px(2.)).bg(rgb(PANEL)).border_b_1().border_color(rgb(LINE))
            .child(field().w(px(112.)).h(px(30.)).flex_none().px(px(10.)).justify_between().child(t("標準", 12., TEXT)).child(icon("M4.5 6.5L8 10l3.5-3.5", 12., MUTE)))
            .child(tool("b", "M5 3h3.7a2.4 2.4 0 0 1 0 4.8H5zM5 7.8h4.3a2.6 2.6 0 0 1 0 5.2H5z", "", false).ml(px(4.)))
            .child(tool("i", "M7 3h5M4 13h5M9.7 3L6.3 13", "", false))
            .child(tool("u", "M4.5 2.5V7a3.5 3.5 0 0 0 7 0V2.5M3.5 13.5h9", "", false))
            .child(tool("s", "M2.5 8h11M11 4.7C10.6 3.5 9.5 3 8 3C6.3 3 5 3.8 5 5.2C5 6.5 6 7.2 8 8c2 .7 3.2 1.4 3.2 2.8C11.2 12.2 9.8 13 8 13s-3-.6-3.3-2", "", false))
            .child(tool("f", "M7.5 2L2.5 7l5 5l5-5zM2.5 7h10M14 10.5c-.8 1.1-1.2 1.7-1.2 2.2a1.2 1.2 0 0 0 2.4 0c0-.5-.4-1.1-1.2-2.2z", "", false))
            .child(sep())
            .child(tool("bl", "M6 4h8M6 8h8M6 12h8M2.5 4h.01M2.5 8h.01M2.5 12h.01", "", false))
            .child(tool("nl", "M6.5 4h7.5M6.5 8h7.5M6.5 12h7.5M2 3l1-.6V6M2 9.8h1.8L2 12.2h2", "", false))
            .child(tool("al", "M2 3.5h12M2 6.5h8M2 9.5h12M2 12.5h6", "", false))
            .child(sep())
            .child(tool("tb", "M2 3h12v10H2zM2 6.4h12M2 9.7h12M6.5 3v10", "表", false))
            .child(tool("im", "M2 3h12v10H2zM2 11l3.5-3.5L9 11l2-2l3 3M10.7 5.8a.9.9 0 1 0 .01 0", "画像", false))
            .child(tool("fn", "M2 3h12M2 6h7M12 6v5M12 6l1.5 0M2 9h7M2 12h5", "脚注", false))
            .child(tool("tc", "M2 3.5h7M2 8h7M2 12.5h7M12 3.5h2M12 8h2M12 12.5h2", "目次", false))
            .child(sep())
            .child(tool("tr", "M3 3.2V6h2.8M3.2 6A5.5 5.5 0 1 1 2.5 8.5M8 5v3.3l2.3 1.4", "変更履歴", true))
            .child(tool("cm", "M2 3h12v8H7.5L4.5 13.5V11H2z", "コメント", false))
            .child(div().flex_1())
            .child(field().w(px(208.)).h(px(30.)).mx(px(6.)).pl(px(10.)).gap(px(8.)).child(icon("M11.5 7a4.5 4.5 0 1 1-9 0a4.5 4.5 0 0 1 9 0zM10.4 10.4L14 14", 14., MUTE)).child(t("機能を検索", 12., MUTE).flex_1()).child(t("⌘K", 11., MUTE)))
            .child(tool("pdf", "M9 2H4v12h8V5zM9 2v3h3M8 7.5v4M6.3 10L8 11.7L9.7 10", "PDF", false));

        let nav = div()
            .flex_none()
            .w(px(217.))
            .p(px(8.))
            .pt(px(12.))
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(LINE))
            .child(
                t("見出し", 12., MUTE)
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
                        .hover(|s| s.bg(rgb(HOVER)))
                        .when(k == 2, |s| s.bg(rgb(TINT)))
                        .child(
                            t(s, 12., if k == 2 { AC } else { TEXT })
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
                        AC,
                        "約370万円 → 372.9万円",
                    ))
                    .child(card(
                        315.,
                        "確認担当",
                        "12月21日 10:15",
                        "コメント",
                        WARN,
                        "いちばん割合が高い家具（97.5%）にも触れてはどうでしょう。",
                    ))
                    .child(card(
                        655.,
                        "るりあ",
                        "12月21日 15:40",
                        "文字の追加",
                        AC,
                        "このうち30万円を図書の追加に、残りを棚と床の修理にあてます。",
                    ))
                    .child(card(
                        758.,
                        "るりあ",
                        "12月21日 15:41",
                        "文字の削除",
                        AC,
                        "使いみちは未定です。",
                    )),
            );

        let side = div().flex_none().w(px(273.)).bg(rgb(PANEL)).border_l_1().border_color(rgb(LINE))
            .child(row().h(px(41.)).pl(px(10.)).pr(px(10.)).border_b_1().border_color(rgb(LINE))
                .child(row().h_full().px(px(8.)).border_b_2().border_color(rgb(AC)).child(t("文字と段落", 12., TEXT).font_weight(FontWeight::BOLD)))
                .child(t("ページ設定", 12., MUTE).px(px(8.))).child(div().flex_1())
                .child(icon("M2 3h12v10H2zM10 3v10", 16., TEXT)))
            .child(sec("スタイル").child(row().child(drop("標準"))))
            .child(sec("文字")
                .child(prop("書体", row().child(drop("Noto Serif JP"))))
                .child(prop("大きさ", row().gap(px(2.)).child(num("", "11", "pt").flex_none().w(px(78.)))
                    .child(tool("b2", "M5 3h3.7a2.4 2.4 0 0 1 0 4.8H5zM5 7.8h4.3a2.6 2.6 0 0 1 0 5.2H5z", "", false).ml(px(4.)))
                    .child(tool("i2", "M7 3h5M4 13h5M9.7 3L6.3 13", "", false))
                    .child(tool("u2", "M4.5 2.5V7a3.5 3.5 0 0 0 7 0V2.5M3.5 13.5h9", "", false))))
                .child(prop("色", row().gap(px(5.)).children([0x1d1d1f, 0x24456f, 0xb3372c, 0x2d6b48, 0x8a5b00, 0x5b6470].map(|c| div().size(px(20.)).rounded(px(4.)).border_1().border_color(rgb(0x77706a)).bg(rgb(c)))))))
            .child(sec("段落")
                .child(prop("そろえ", row().children([("M2 3.5h12M2 6.5h8M2 9.5h12M2 12.5h6", false), ("M2 3.5h12M4 6.5h8M2 9.5h12M5 12.5h6", false), ("M2 3.5h12M6 6.5h8M2 9.5h12M8 12.5h6", false), ("M2 3.5h12M2 6.5h12M2 9.5h12M2 12.5h12", true)]
                    .map(|(d, on)| row().size(px(28.)).justify_center().rounded(px(5.)).when(on, |s| s.bg(rgb(TINT))).child(icon(d, 16., if on { AC } else { TEXT }))))))
                .child(prop("行間", row().child(num("", "1.9", "倍"))))
                .child(prop("前後", row().gap(px(6.)).child(num("前", "0", "pt")).child(num("後", "8", "pt"))))
                .child(prop("字下げ", row().gap(px(6.)).child(num("左", "0", "字")).child(num("1行目", "0", "字")))));

        let foot = row()
            .flex_none()
            .h(px(29.))
            .pl(px(16.))
            .pr(px(12.))
            .gap(px(16.))
            .bg(rgb(PANEL))
            .border_t_1()
            .border_color(rgb(LINE))
            .child(t("3 / 5ページ", 12., MUTE))
            .child(t("1,222文字", 12., MUTE))
            .child(
                row()
                    .gap(px(6.))
                    .child(div().size(px(7.)).rounded_full().bg(rgb(AC)))
                    .child(t("変更を記録中", 12., TEXT)),
            )
            .child(div().flex_1())
            .child(icon("M3 8h10", 12., TEXT))
            .child(t("86%", 12., MUTE))
            .child(icon("M8 3v10M3 8h10", 12., TEXT));

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(DESK))
            .text_color(rgb(TEXT))
            .font_family("Hiragino Sans")
            .text_size(px(13.))
            .line_height(px(18.))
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
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("PPEW UI 試作".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(14.), px(12.))),
                }),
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

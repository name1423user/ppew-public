//! 道具バー。グラフ・ピボットを選んだときは、その道具だけを足す。
//! 同じ操作は右の欄に置かない（docs/UI-DESIGN.md）。
// mutants: untested — GPUI の要素の組み立て（使えるかどうかは command_palette、桁と合計の式は format_panel でテスト済み）

use gpui::{ClickEvent, Context, SharedString, div, prelude::*, px};
use ppew_sml::{HAlign, Precision, VAlign};
use ppew_ui::button::button;
use ppew_ui::menu::{menu, menu_anchor, menu_bar, menu_row, menu_row_off, menu_sep};
use ppew_ui::shell::{self, spacer, text};
use ppew_ui::{icon, side, theme};

use super::{APP, Menu};
use crate::chart_edit::NewKind;
use crate::command_palette::{self as cp, Command, SWATCH_NAMES};
use crate::format_panel::{
    BORDER_TARGETS, Field, Flag, FormatCmd, LINE_STYLES, Mixed, NumKind, SWATCHES,
};
use crate::precision_ui;
use crate::sheet_view::Book;
use crate::structure::StructCmd;
use crate::{Phase, SheetsApp, theme as sheet_theme};

/// この幅より狭いときと、道具が増えるときは検索の窓を縮める。
const NARROW: f32 = 1440.0;

const FONTS: [&str; 11] = [
    "Yu Gothic",
    "Meiryo",
    "MS PGothic",
    "MS PMincho",
    "Calibri",
    "Arial",
    "Times New Roman",
    "BIZ UDPGothic",
    "Zen Maru Gothic",
    "Carlito",
    "Caladea",
];

impl SheetsApp {
    /// 機能を呼ぶメニューの1行。使えないときは理由を出す。
    pub(super) fn command_row(
        &self,
        id: (&'static str, usize),
        label: impl Into<SharedString>,
        c: Command,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        // いま効いている書式には印を付ける。
        let (why, on) = match &self.phase {
            Phase::Ready(b) => {
                let ctx = cp::Ctx::of(b);
                let on = c
                    .format_cmd()
                    .zip(ctx.ins.as_ref())
                    .is_some_and(|(f, i)| i.pressed(&f));
                (cp::available(c, &ctx).err(), on)
            }
            _ => (None, false),
        };
        match why {
            None => menu_row(id, label, if on { "✓" } else { "" })
                .on_click(cx.listener(move |v, _, w, cx| {
                    v.close_menu(w, cx);
                    v.run_command(c, w, cx);
                }))
                .into_any_element(),
            Some(why) => menu_row_off(label, why).into_any_element(),
        }
    }

    /// 開いていればメニューの箱を返す。中身は `fill` で足す。
    pub(super) fn dropdown(
        &self,
        m: Menu,
        width: f32,
        cx: &mut Context<Self>,
        fill: impl FnOnce(&Self, gpui::Div, &mut Context<Self>) -> gpui::Div,
    ) -> Option<gpui::Div> {
        (self.menu == Some(m)).then(|| {
            let close = cx.listener(|v: &mut Self, _: &(), w, cx| v.close_menu(w, cx));
            fill(self, menu(&self.over, width, close), cx)
        })
    }

    fn opener(
        &self,
        m: Menu,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
        cx.listener(move |v, _: &ClickEvent, w, cx| v.toggle_menu(m, w, cx))
    }

    fn runner(
        &self,
        c: Command,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
        cx.listener(move |v, _: &ClickEvent, w, cx| v.run_command(c, w, cx))
    }

    /// 書体・表示形式の一覧から直接当てる項目。
    fn format_row(
        &self,
        id: (&'static str, usize),
        label: &'static str,
        cmd: FormatCmd,
        editable: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        if !editable {
            return menu_row_off(label, cp::NOT_EDITABLE).into_any_element();
        }
        menu_row(id, label, "")
            .on_click(cx.listener(move |v, _, w, cx| {
                v.close_menu(w, cx);
                v.run_format(&cmd, cx);
            }))
            .into_any_element()
    }

    /// 色見本と「自動」「なし」。
    fn colors(
        &self,
        id: &'static str,
        now: Option<Option<u32>>,
        none: &'static str,
        command: fn(Option<u32>) -> Command,
        cx: &mut Context<Self>,
    ) -> [gpui::AnyElement; 2] {
        let mut row = div().flex().flex_wrap().p(px(4.)).gap(px(8.));
        for (i, c) in SWATCHES.into_iter().enumerate() {
            let cmd = command(Some(c));
            row = row.child(
                side::swatch(
                    (id, i),
                    sheet_theme::rgb(c),
                    SWATCH_NAMES[i],
                    now == Some(Some(c)),
                    APP,
                )
                .on_click(cx.listener(move |v, _, w, cx| {
                    v.close_menu(w, cx);
                    v.run_command(cmd, w, cx);
                })),
            );
        }
        [
            row.into_any_element(),
            self.command_row((id, SWATCHES.len()), none, command(None), cx),
        ]
    }

    pub(super) fn tool_bar(
        &self,
        b: &Book,
        width: f32,
        side_open: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let ctx = cp::Ctx::of(b);
        let ins = ctx.ins.as_ref();
        let editable = ins.is_some();
        // 使えない道具は薄くする（押すと理由が通知に出る）。
        let dim = |d: gpui::Stateful<gpui::Div>, c: Command| {
            d.when(cp::available(c, &ctx).is_err(), |d| d.opacity(0.4))
        };
        fn same<T: Clone>(m: &Mixed<T>) -> Option<T> {
            match m {
                Mixed::Same(v) => Some(v.clone()),
                Mixed::Mixed => None,
            }
        }
        let font = match ins.and_then(|i| same(&i.font_name)) {
            Some(f) if f.is_empty() => "指定なし".to_string(),
            Some(f) => f,
            None => "—".to_string(),
        };
        let size = ins
            .and_then(|i| same(&i.size))
            .map_or_else(|| "— pt".to_string(), |s| format!("{s} pt"));
        let align = ins.and_then(|i| same(&i.h_align));
        let align_icon = match align {
            Some(HAlign::Center) => icon::ALIGN_CENTER,
            Some(HAlign::Right) => icon::ALIGN_RIGHT,
            _ => icon::ALIGN_LEFT,
        };
        let text_color = ins.and_then(|i| same(&i.text_color));
        let fill = ins.and_then(|i| same(&i.fill));
        let pick = b.border_pick;
        let chart = b.chart_index().is_some();
        // 未対応の種類のグラフは、種類を変えられない（削除だけ）。
        let spec = b.selected_spec();
        let pivot = b.pivot_here().is_some();

        let picture = b.picture_selected();
        let mut bar = menu_bar(shell::tool_bar())
            .child(menu_anchor(
                shell::icon_button("tb-font", icon::TEXT, "書体", false, APP)
                    .w(px(132.))
                    .justify_between()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .child(font.clone()),
                    )
                    .child(icon::icon(icon::DOWN, 12., theme::TEXT_MUTED))
                    .on_click(self.opener(Menu::Font, cx)),
                self.dropdown(Menu::Font, 220., cx, |v, mut m, cx| {
                    for (i, f) in FONTS.into_iter().enumerate() {
                        let cmd = FormatCmd::FontName(f.to_string());
                        m = m.child(v.format_row(("font", i), f, cmd, editable, cx));
                    }
                    m.child(menu_sep()).child(v.command_row(
                        ("font", FONTS.len()),
                        "名前を入力…",
                        Command::Field(Field::FontName),
                        cx,
                    ))
                }),
            ))
            .child(shell::stepper_with(
                match b.field.as_ref().filter(|f| f.field == Field::BarSize) {
                    Some(open) => crate::input_children(
                        ppew_ui::button::button_as(
                            "tb-size",
                            gpui::Role::TextInput,
                            "文字の大きさ",
                        )
                        .aria_value(open.input.text().to_string())
                        .flex()
                        .items_center()
                        .justify_center()
                        .border_color(sheet_theme::SELECT_BORDER),
                        &open.input,
                        self.field_bounds.clone(),
                    ),
                    None => dim(
                        ppew_ui::button::button_as(
                            "tb-size",
                            gpui::Role::TextInput,
                            "文字の大きさ",
                        )
                        .aria_value(size.clone())
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(text(size, 12., theme::TEXT))
                        .tooltip(shell::tip("文字の大きさ（押して打てる）")),
                        Command::Field(Field::BarSize),
                    )
                    .on_click(self.runner(Command::Field(Field::BarSize), cx)),
                }
                .min_w(px(44.))
                .h_full()
                .text_size(px(12.))
                .overflow_hidden()
                .whitespace_nowrap(),
                dim(
                    shell::zoom_button("tb-smaller", icon::MINUS, "文字を小さく", APP),
                    Command::FontStep(false),
                )
                .on_click(self.runner(Command::FontStep(false), cx)),
                dim(
                    shell::zoom_button("tb-larger", icon::PLUS, "文字を大きく", APP),
                    Command::FontStep(true),
                )
                .on_click(self.runner(Command::FontStep(true), cx)),
            ));
        for (id, glyph, name, flag) in [
            ("tb-bold", icon::BOLD, "太字", Flag::Bold),
            ("tb-italic", icon::ITALIC, "斜体", Flag::Italic),
            ("tb-underline", icon::UNDERLINE, "下線", Flag::Underline),
        ] {
            let c = Command::Flag(flag);
            let now = ins.is_some_and(|i| i.pressed(&FormatCmd::Toggle(flag)));
            bar = bar.child(
                dim(shell::icon_button(id, glyph, name, now, APP), c).on_click(self.runner(c, cx)),
            );
        }
        bar = bar
            .child(menu_anchor(
                shell::icon_button("tb-color", icon::FORMAT, "文字の色", false, APP)
                    .on_click(self.opener(Menu::TextColor, cx)),
                self.dropdown(Menu::TextColor, 196., cx, |v, m, cx| {
                    m.children(v.colors("color", text_color, "自動", Command::TextColor, cx))
                }),
            ))
            .child(menu_anchor(
                shell::icon_button("tb-fill", icon::FILL, "塗りつぶし", false, APP)
                    .on_click(self.opener(Menu::Fill, cx)),
                self.dropdown(Menu::Fill, 196., cx, |v, m, cx| {
                    m.children(v.colors("fill", fill, "なし", Command::Fill, cx))
                }),
            ))
            .child(menu_anchor(
                shell::icon_button("tb-border", icon::BORDER, "罫線", false, APP)
                    .on_click(self.opener(Menu::Border, cx)),
                self.dropdown(Menu::Border, 232., cx, |v, mut m, cx| {
                    for (i, (t, label)) in BORDER_TARGETS.into_iter().enumerate() {
                        m = m.child(v.command_row(("border", i), label, Command::Border(t), cx));
                    }
                    // 線の種類と色は、選んでも閉じない（続けて付ける場所を押す）。
                    m = m.child(menu_sep());
                    let mut styles = div().flex().flex_wrap().gap(px(2.));
                    for (i, (st, label)) in LINE_STYLES.into_iter().enumerate() {
                        styles = styles.child(
                            button(("line", i), label)
                                .px(px(6.))
                                .py(px(3.))
                                .rounded(px(5.))
                                .text_size(px(11.))
                                .when(pick.style == st, |d| d.bg(APP.tint))
                                .hover(|s| s.bg(theme::HOVER))
                                .child(label)
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    v.run_command(Command::LineStyle(st), w, cx)
                                })),
                        );
                    }
                    let mut colors = div().flex().flex_wrap().p(px(4.)).gap(px(8.));
                    for (i, c) in SWATCHES.into_iter().enumerate() {
                        colors = colors.child(
                            side::swatch(
                                ("line-color", i),
                                sheet_theme::rgb(c),
                                SWATCH_NAMES[i],
                                pick.color == c,
                                APP,
                            )
                            .on_click(cx.listener(
                                move |v, _, w, cx| v.run_command(Command::LineColor(c), w, cx),
                            )),
                        );
                    }
                    m.child(styles).child(colors)
                }),
            ))
            .child(menu_anchor(
                shell::icon_button("tb-align", align_icon, "そろえ・結合", false, APP)
                    .on_click(self.opener(Menu::Align, cx)),
                self.dropdown(Menu::Align, 240., cx, |v, mut m, cx| {
                    for (i, (label, c)) in [
                        ("横：標準", Command::HAlign(HAlign::General)),
                        ("左にそろえる", Command::HAlign(HAlign::Left)),
                        ("中央にそろえる", Command::HAlign(HAlign::Center)),
                        ("右にそろえる", Command::HAlign(HAlign::Right)),
                        ("上にそろえる", Command::VAlign(VAlign::Top)),
                        ("上下の中央", Command::VAlign(VAlign::Center)),
                        ("下にそろえる", Command::VAlign(VAlign::Bottom)),
                        ("折り返して全体を表示", Command::Flag(Flag::Wrap)),
                        ("セルを結合", Command::Merge),
                        ("結合を解除", Command::Unmerge),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        m = m.child(v.command_row(("align", i), label, c, cx));
                    }
                    m
                }),
            ))
            .child(shell::sep())
            .child(menu_anchor(
                shell::tool("tb-numfmt", icon::NUMBERS, "表示形式", false, APP)
                    .on_click(self.opener(Menu::NumFmt, cx)),
                self.dropdown(Menu::NumFmt, 240., cx, |v, mut m, cx| {
                    for (i, k) in NumKind::ALL.into_iter().enumerate() {
                        m = m.child(v.command_row(("num", i), k.label(), Command::NumFmt(k), cx));
                    }
                    m.child(menu_sep()).child(v.command_row(
                        ("num", NumKind::ALL.len()),
                        "書式コードを入力…",
                        Command::Field(Field::NumFmt),
                        cx,
                    ))
                }),
            ));
        for (id, label, name, up) in [
            ("tb-dec-more", ".00+", "小数の桁を増やす", true),
            ("tb-dec-less", ".00−", "小数の桁を減らす", false),
        ] {
            let c = Command::Decimals(up);
            bar = bar.child(
                dim(button(id, name), c)
                    .flex_none()
                    .px(px(4.))
                    .h(px(30.))
                    .flex()
                    .items_center()
                    .rounded(px(5.))
                    .text_size(px(11.))
                    .hover(|s| s.bg(theme::HOVER))
                    .focus_visible(|s| s.border_color(APP.accent))
                    .tooltip(shell::tip(name))
                    .child(label)
                    .on_click(self.runner(c, cx)),
            );
        }
        bar = bar
            .child(
                dim(
                    shell::icon_button("tb-sum", icon::SUM, "合計", false, APP),
                    Command::AutoSum,
                )
                .on_click(self.runner(Command::AutoSum, cx)),
            )
            .child(shell::sep())
            .child(menu_anchor(
                shell::tool("tb-insert", icon::PLUS, "挿入", false, APP)
                    .on_click(self.opener(Menu::Insert, cx)),
                self.dropdown(Menu::Insert, 340., cx, |v, mut m, cx| {
                    m = m
                        .child(v.command_row(
                            ("ins", 0),
                            "行を挿入",
                            Command::Struct(StructCmd::InsertRows),
                            cx,
                        ))
                        .child(v.command_row(
                            ("ins", 1),
                            "列を挿入",
                            Command::Struct(StructCmd::InsertCols),
                            cx,
                        ))
                        .child(menu_sep());
                    for (i, k) in NewKind::ALL.into_iter().enumerate() {
                        let label = format!("グラフ：{}", k.label());
                        m = m.child(v.command_row(("chart", i), label, Command::AddChart(k), cx));
                    }
                    m = m.child(v.command_row(("ins", 3), "画像…", Command::InsertPicture, cx));
                    m.child(menu_sep()).child(v.command_row(
                        ("ins", 2),
                        "ピボットテーブル",
                        Command::AddPivot,
                        cx,
                    ))
                }),
            ))
            .child(menu_anchor(
                shell::tool("tb-data", icon::FILTER, "データ", b.has_filter(), APP)
                    .on_click(self.opener(Menu::Data, cx)),
                self.dropdown(Menu::Data, 320., cx, |v, mut m, cx| {
                    for (i, (label, c)) in [
                        ("昇順に並べ替え", Command::SortAsc),
                        ("降順に並べ替え", Command::SortDesc),
                        ("フィルターの切り替え", Command::ToggleFilter),
                        ("条件付き書式…", Command::OpenRules(false)),
                        ("入力規則…", Command::OpenRules(true)),
                        ("データの掃除…", Command::CleanData),
                        ("この数字はどこから", Command::Explain),
                        ("試し書き…", Command::WhatIf),
                        ("枠を固定", Command::Freeze),
                        ("固定を解除", Command::Unfreeze),
                        ("出す前の点検…", Command::Preflight),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        m = m.child(v.command_row(("data", i), label, c, cx));
                    }
                    let now = b.precision();
                    m = m.child(menu_sep()).child(
                        shell::text("計算の見せ方（本全体）", 11., theme::TEXT_MUTED).px(px(10.)),
                    );
                    for (id, p) in [
                        ("precision-excel", Precision::Excel),
                        ("precision-exact", Precision::ExactView),
                    ] {
                        let check = if now == p { "✓" } else { "" };
                        m = m.child(menu_row(id, precision_ui::label(p), check).on_click(
                            cx.listener(move |v, _, w, cx| {
                                v.close_menu(w, cx);
                                v.run_command(Command::Precision(p), w, cx);
                            }),
                        ));
                    }
                    for line in precision_ui::ABOUT_TEXT.split_inclusive('。') {
                        m = m.child(shell::text(line, 11., theme::TEXT_MUTED).px(px(10.)));
                    }
                    m
                }),
            ));
        if chart {
            bar = bar.child(shell::sep());
            if let Some(spec) = &spec {
                let now = NewKind::of(&spec.kind);
                bar = bar.child(menu_anchor(
                    shell::icon_button("tb-chart", icon::CHART, "グラフの種類", false, APP)
                        .on_click(self.opener(Menu::ChartKind, cx)),
                    self.dropdown(Menu::ChartKind, 180., cx, |_, mut m, cx| {
                        for (i, k) in NewKind::ALL.into_iter().enumerate() {
                            let mark = if now == Some(k) { "✓" } else { "" };
                            let c = Command::ChartKind(k);
                            m = m.child(menu_row(("kind", i), k.label(), mark).on_click(
                                cx.listener(move |v, _, w, cx| {
                                    v.close_menu(w, cx);
                                    v.run_command(c, w, cx);
                                }),
                            ));
                        }
                        m
                    }),
                ));
            }
            if !picture {
                bar = bar.child(
                    shell::icon_button("tb-chart-panel", icon::PEN, "グラフの設定", false, APP)
                        .on_click(cx.listener(|v, _, w, cx| v.show_panel(w, cx))),
                );
            }
            let delete = if picture {
                "画像を削除"
            } else {
                "グラフを削除"
            };
            bar = bar.child(
                shell::icon_button("tb-chart-delete", icon::TRASH, delete, false, APP)
                    .on_click(self.runner(Command::ChartDelete, cx)),
            );
        } else if pivot {
            bar = bar
                .child(shell::sep())
                .child(
                    dim(
                        shell::icon_button(
                            "tb-pivot-refresh",
                            icon::ROTATE,
                            "ピボットを更新",
                            false,
                            APP,
                        ),
                        Command::RefreshPivot,
                    )
                    .on_click(self.runner(Command::RefreshPivot, cx)),
                )
                .child(
                    shell::icon_button("tb-pivot-panel", icon::PIVOT, "ピボットの欄", false, APP)
                        .on_click(cx.listener(|v, _, w, cx| v.show_panel(w, cx))),
                );
        }
        let search = shell::search_box("tb-search", APP)
            .when(width < NARROW || chart || pivot, |d| d.w(px(150.)))
            .on_click(cx.listener(|v, _, w, cx| v.toggle_palette(w, cx)));
        bar.child(spacer())
            .child(search)
            .child(menu_anchor(
                shell::icon_button("tb-export", icon::PDF, "書き出し", false, APP)
                    .child(text("書き出し", 12., theme::TEXT))
                    .on_click(self.opener(Menu::Export, cx)),
                self.dropdown(Menu::Export, 260., cx, |v, m, cx| {
                    m.child(v.command_row(("export", 0), "PDF に書き出す…", Command::ExportPdf, cx))
                        .child(v.command_row(
                            ("export", 1),
                            "印刷の設定…",
                            Command::PrintSettings,
                            cx,
                        ))
                }),
            ))
            .child(
                shell::icon_button("tb-side", icon::PANEL_RIGHT, "右の欄", side_open, APP)
                    .on_click(self.runner(Command::TogglePanel, cx)),
            )
    }
}

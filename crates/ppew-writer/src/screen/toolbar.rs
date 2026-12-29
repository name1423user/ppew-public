//! 道具バーと、表・画像の中にいるときの帯。同じ操作は右の欄に置かない（docs/UI-DESIGN.md）。
// mutants: untested — GPUI の要素の組み立て（決まりは toolbar_state・command_palette でテスト済み）

use gpui::{ClickEvent, Context, Rgba, Window, div, prelude::*, px, rgb};
use ppew_ui::button::button;
use ppew_ui::menu::{menu, menu_anchor, menu_bar, menu_row, menu_row_off, menu_scroll, menu_sep};
use ppew_ui::shell::{self, spacer, text};
use ppew_ui::{icon, side, theme};
use ppew_wml::model::Align;

use super::{APP, Menu};
use crate::command_palette::Command;
use crate::run_style_ui::{self, Choice};
use crate::styles_ui::{self, ListKind};
use crate::table_ui::{Dir, TableCmd};
use crate::text_input::{ALIGN_ITEMS, IN_CELL};
use crate::toolbar_state::{self, Val, points};
use crate::ui_layout::SideTab;
use crate::{WriterApp, image_ui, table_ui, ui_layout};

/// 大きさの一覧（pt）。
const SIZES_PT: [u32; 7] = [9, 10, 12, 14, 18, 24, 36];
/// この幅より狭い窓では検索の窓を縮める。
const NARROW: f32 = 1360.0;

/// 「書体：…」「スタイル：…」の欄の中身。
fn named(label: &str, v: &Val<Option<String>>, unset: &str) -> String {
    match v {
        Val::One(Some(x)) => format!("{label}：{x}"),
        Val::Mixed => format!("{label}：混在"),
        _ => format!("{label}：{unset}"),
    }
}

fn hex(color: &str) -> Rgba {
    rgb(u32::from_str_radix(color, 16).unwrap_or(0))
}

/// 道具バーの選ぶ欄。
fn field(id: &'static str, value: String, w: f32, tip: &'static str) -> gpui::Stateful<gpui::Div> {
    side::drop(id, tip, value, APP)
        .flex_none()
        .w(px(w))
        .h(px(30.))
        .mr(px(4.))
        .tooltip(shell::tip(tip))
}

impl WriterApp {
    fn opener(
        &self,
        m: Menu,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |v, _: &ClickEvent, w, cx| v.toggle_menu(m, w, cx))
    }

    /// 開いていればプルダウンの箱を返す。中身は `fill` で足す。
    fn dropdown(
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

    fn run_style_choice(&mut self, c: Choice, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menu(window, cx);
        self.act(cx, |t| t.set_run_style(&c));
    }

    fn style_menu(&self, width: f32, max_h: f32, cx: &mut Context<Self>) -> Option<gpui::Div> {
        self.dropdown(Menu::Style, width, cx, |v, m, cx| {
            let Some(o) = v.open.as_ref() else { return m };
            let doc = o.input.editor().document();
            let choices = styles_ui::choices(doc);
            let cur = match &v.sel_state().style {
                Val::One(s) => s.clone(),
                _ => None,
            };
            let mut list = menu_scroll("style-list", max_h).track_scroll(&v.menu_list);
            for (i, (id, _)) in choices.iter().enumerate() {
                let on = cur.as_deref() == Some(id.as_str());
                let id = id.clone();
                list = list.child(
                    menu_row(
                        ("st", i),
                        styles_ui::label(&choices, i),
                        if on { "✓" } else { "" },
                    )
                    .when_some(v.menu_rows.get(i), |d, h| d.track_focus(h))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        let id = id.clone();
                        v.close_menu(w, cx);
                        v.act(cx, move |t| {
                            t.edit_selection(|e, a, b| e.apply_style(a, b, Some(&id)));
                        })
                    })),
                );
            }
            // 行が無いと空の箱だけになる。
            if choices.is_empty() {
                list = list.child(menu_row_off("スタイルがありません", ""));
            }
            m.child(list)
        })
    }

    fn unset_font(&self) -> String {
        let doc = self.open.as_ref().map(|o| o.input.editor().document());
        doc.map(toolbar_state::unset_font).unwrap_or_default()
    }

    fn font_menu(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        self.dropdown(Menu::Font, 200., cx, |v, mut m, cx| {
            let cur = v.sel_state().font.clone();
            let fonts = std::iter::once(None).chain(run_style_ui::FONTS.into_iter().map(Some));
            for (i, f) in fonts.enumerate() {
                let f = f.map(String::from);
                let on = cur == Val::One(f.clone());
                m = m.child(
                    menu_row(
                        ("fo", i),
                        f.clone()
                            .unwrap_or_else(|| format!("既定（{}）", v.unset_font())),
                        if on { "✓" } else { "" },
                    )
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.run_style_choice(Choice::Font(f.clone()), w, cx);
                    })),
                );
            }
            m
        })
    }

    fn size_menu(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        self.dropdown(Menu::Size, 160., cx, |v, mut m, cx| {
            let cur = v.sel_state().size;
            for (i, pt) in SIZES_PT.into_iter().enumerate() {
                let on = cur == Val::One(pt * 2);
                m = m.child(
                    menu_row(("sz", i), format!("{pt} pt"), if on { "✓" } else { "" }).on_click(
                        cx.listener(move |v, _, w, cx| {
                            v.run_style_choice(Choice::Size(Some(pt * 2)), w, cx);
                        }),
                    ),
                );
            }
            m.child(menu_sep())
                .child(menu_row("sz-none", "既定に戻す", "").on_click(cx.listener(
                    |v, _, w, cx| {
                        v.run_style_choice(Choice::Size(None), w, cx);
                    },
                )))
        })
    }

    fn color_menu(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        self.dropdown(Menu::Color, 176., cx, |v, m, cx| {
            let cur = v.sel_state().color.clone();
            let mut row = div().flex().p(px(4.)).gap(px(8.));
            for (i, (name, code)) in run_style_ui::COLORS.into_iter().enumerate() {
                let on = cur == Val::One(Some(code.to_string()));
                row = row.child(side::swatch(("co", i), hex(code), name, on, APP).on_click(
                    cx.listener(move |v, _, w, cx| {
                        v.run_style_choice(Choice::Color(Some(code.to_string())), w, cx);
                    }),
                ));
            }
            m.child(row).child(
                menu_row("co-none", "既定の色に戻す", "").on_click(cx.listener(|v, _, w, cx| {
                    v.run_style_choice(Choice::Color(None), w, cx);
                })),
            )
        })
    }

    fn insert_menu(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        self.dropdown(Menu::Insert, 360., cx, |v, mut m, cx| {
            let items = [
                ("表", Command::InsertTable),
                ("画像…", Command::InsertImage),
                ("脚注…", Command::InsertFootnote),
                ("文末脚注…", Command::InsertEndnote),
                ("目次", Command::InsertToc),
                ("目次を更新", Command::UpdateToc),
            ];
            for (i, (label, c)) in items.into_iter().enumerate() {
                m = m.child(v.command_row(("in", i), label, false, c, cx));
            }
            let captions = [
                ("図の図表番号", Command::FigureCaption),
                ("表の図表番号", Command::TableCaption),
                ("図表番号を振り直す", Command::UpdateCaptions),
            ];
            for (i, (label, c)) in captions.into_iter().enumerate() {
                m = m.child(v.command_row(("cap", i), label, false, c, cx));
            }
            let broken = v.sel_state().para.page_break_before == Some(true);
            let break_label = if broken {
                "この段落の前の改ページを外す"
            } else {
                "改ページ（この段落の前）"
            };
            let page_break = if v.ctx().in_cell {
                menu_row_off(break_label, IN_CELL).into_any_element()
            } else {
                menu_row("in-break", break_label, "")
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.close_menu(w, cx);
                        v.act(cx, |t| {
                            t.set_para(crate::text_input::Para::PageBreakBefore(!broken));
                        });
                    }))
                    .into_any_element()
            };
            m.child(menu_sep())
                .child(v.command_row(("in", 6), "コメント…", false, Command::AddComment, cx))
                .child(page_break)
                .child(v.command_row(
                    ("tidy-menu", 0),
                    "見出しを整える",
                    false,
                    Command::TidyHeadings,
                    cx,
                ))
                .child(menu_sep())
                .child(v.command_row(("in", 7), "ページ番号", false, Command::Field(0), cx))
                .child(v.command_row(("in", 8), "総ページ数", false, Command::Field(1), cx))
                .child(menu_sep())
                .child(v.command_row(
                    ("in", 9),
                    "表の数字をつないで貼り付ける",
                    false,
                    Command::PasteLinked,
                    cx,
                ))
                .child(v.command_row(
                    ("in", 10),
                    "つながった数字を確かめる",
                    false,
                    Command::CheckLinks,
                    cx,
                ))
        })
    }

    fn export_menu(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        self.dropdown(Menu::Export, 320., cx, |v, mut m, cx| {
            let items = [
                ("PDF（見た目そのまま）", Command::ExportPdf),
                ("Word（.docx）", Command::Export(0)),
                ("Markdown（.md）", Command::Export(1)),
                ("文字だけ（.txt）", Command::Export(2)),
                ("リッチテキスト（.rtf）", Command::Export(3)),
                ("Web ページ（.html）", Command::Export(4)),
                ("PNG 画像（ページごと）", Command::ExportPng),
            ];
            for (i, (label, c)) in items.into_iter().enumerate() {
                m = m.child(v.command_row(("ex", i), label, false, c, cx));
            }
            m
        })
    }

    fn runner(
        &self,
        c: Command,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |v, _: &ClickEvent, w, cx| v.run_command(c, w, cx))
    }

    fn stepper(
        &self,
        up: bool,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |v, _: &ClickEvent, w, cx| {
            let next = run_style_ui::step(Some(v.sel_state().first_size), up);
            v.run_style_choice(Choice::Size(Some(next)), w, cx);
        })
    }

    pub(super) fn tool_bar(&self, width: f32, height: f32, cx: &mut Context<Self>) -> gpui::Div {
        let s = &self.sel_state();
        let tracking = self.open.as_ref().is_some_and(|o| o.input.is_tracking());
        let style = self.open.as_ref().map_or_else(Default::default, |o| {
            let choices = styles_ui::choices(o.input.editor().document());
            match &s.style {
                Val::One(Some(id)) => Some(
                    choices
                        .iter()
                        .position(|c| &c.0 == id)
                        .map_or_else(|| id.clone(), |i| styles_ui::label(&choices, i)),
                ),
                Val::Mixed => Some("混在".to_string()),
                // 既定のスタイルが無い文書の段落は、Word と同じく「標準」。
                Val::One(None) => Some("標準".to_string()),
                Val::None => None,
            }
        });
        let style = format!("スタイル：{}", style.as_deref().unwrap_or("—"));
        let unset = self.unset_font();
        let size = match s.size {
            Val::One(h) => format!("{} pt", points(h)),
            Val::Mixed => "混在".to_string(),
            Val::None => "— pt".to_string(),
        };
        // いまの色の線。混在のときは出さない。
        let color_line = match &s.color {
            Val::Mixed => None,
            Val::One(Some(c)) => Some(hex(c)),
            _ => Some(rgb(0x000000)),
        };
        let align_icon = match s.align {
            Some(Align::Center) => icon::ALIGN_CENTER,
            Some(Align::Right) => icon::ALIGN_RIGHT,
            Some(Align::Justify | Align::Distribute) => icon::ALIGN_JUSTIFY,
            _ => icon::ALIGN_LEFT,
        };
        let list_icon = if s.list == Some(ListKind::Number) {
            icon::NUMBERS
        } else {
            icon::BULLETS
        };
        let max_h = (height - 160.).max(120.);
        let narrow = width < NARROW;

        menu_bar(shell::tool_bar())
            .child(
                shell::icon_button("tb-nav", icon::TOC, "見出しの一覧", self.outline_open, APP)
                    .on_click(self.runner(Command::ToggleOutline, cx)),
            )
            .child(shell::sep())
            .child(menu_anchor(
                field(
                    "tb-style",
                    style,
                    160.,
                    "段落のスタイル（見出し・本文など）",
                )
                .on_click(self.opener(Menu::Style, cx)),
                self.style_menu(230., max_h, cx),
            ))
            .child(menu_anchor(
                field("tb-font", named("書体", &s.font, &unset), 140., "書体")
                    .on_click(self.opener(Menu::Font, cx)),
                self.font_menu(cx),
            ))
            .child(shell::stepper_with(
                ppew_ui::button::button_as("tb-size", gpui::Role::TextInput, "文字の大きさ")
                    .aria_value(size.clone())
                    .flex()
                    .items_center()
                    .justify_center()
                    .min_w(px(44.))
                    .h_full()
                    .child(text(size, 12., theme::TEXT))
                    .tooltip(shell::tip("文字の大きさ（押して打てる）"))
                    .on_click(cx.listener(|v, _, w, cx| {
                        v.close_menu(w, cx);
                        w.focus(&v.focus, cx);
                        v.open_value(crate::value_ui::Field::FontSize, cx);
                    })),
                shell::zoom_button("pt-down", icon::MINUS, "文字を 1pt 小さく", APP)
                    .on_click(self.stepper(false, cx)),
                shell::zoom_button("pt-up", icon::PLUS, "文字を 1pt 大きく", APP)
                    .on_click(self.stepper(true, cx)),
            ))
            .child(menu_anchor(
                shell::zoom_button("pt-list", icon::DOWN, "大きさの一覧", APP)
                    .h(px(30.))
                    .on_click(self.opener(Menu::Size, cx)),
                self.size_menu(cx),
            ))
            .child(
                shell::icon_button("tb-bold", icon::BOLD, "太字（⌘B）", s.bold, APP)
                    .on_click(self.runner(Command::Bold, cx)),
            )
            .child(
                shell::icon_button("tb-italic", icon::ITALIC, "斜体（⌘I）", s.italic, APP)
                    .on_click(self.runner(Command::Italic, cx)),
            )
            .child(
                shell::icon_button("tb-under", icon::UNDERLINE, "下線（⌘U）", s.underline, APP)
                    .on_click(self.runner(Command::Effect(0), cx)),
            )
            .child(menu_anchor(
                shell::icon_button("tb-color", icon::FORMAT, "文字の色", false, APP)
                    .relative()
                    .when_some(color_line, |b, c| {
                        b.child(
                            // 暗い地でも見えるように、いまの色の線に枠を付ける。
                            div()
                                .absolute()
                                .bottom(px(1.))
                                .left(px(6.))
                                .w(px(16.))
                                .h(px(5.))
                                .border_1()
                                .border_color(theme::EDGE)
                                .bg(c),
                        )
                    })
                    .on_click(self.opener(Menu::Color, cx)),
                self.color_menu(cx),
            ))
            .child(menu_anchor(
                shell::icon_button(
                    "tb-list",
                    list_icon,
                    "箇条書き・番号",
                    s.list.is_some(),
                    APP,
                )
                .on_click(self.opener(Menu::List, cx)),
                self.dropdown(Menu::List, 230., cx, |v, mut m, cx| {
                    let cur = v.sel_state().list;
                    for (i, label) in crate::command_palette::LIST_ITEMS.into_iter().enumerate() {
                        let on = (i == 0 && cur == Some(ListKind::Bullet))
                            || (i == 1 && cur == Some(ListKind::Number));
                        m = m.child(v.command_row(("li", i), label, on, Command::List(i), cx));
                    }
                    m
                }),
            ))
            .child(menu_anchor(
                shell::icon_button("tb-align", align_icon, "そろえ", false, APP)
                    .on_click(self.opener(Menu::Align, cx)),
                self.dropdown(Menu::Align, 200., cx, |v, mut m, cx| {
                    let now = v.sel_state().align;
                    for (i, (label, a)) in ALIGN_ITEMS.into_iter().enumerate() {
                        let on = now == Some(a);
                        m = m.child(v.command_row(("al", i), label, on, Command::Align(i), cx));
                    }
                    m
                }),
            ))
            .child(shell::sep())
            .child(menu_anchor(
                shell::tool("tb-insert", icon::PLUS, "挿入", false, APP)
                    .on_click(self.opener(Menu::Insert, cx)),
                self.insert_menu(cx),
            ))
            .child(
                shell::tool(
                    "tb-page",
                    icon::PAGES,
                    "ページ",
                    self.side == Some(SideTab::Page),
                    APP,
                )
                .on_click(cx.listener(|v, _, _, cx| v.toggle_side(SideTab::Page, cx))),
            )
            .child(
                shell::tool("tb-track", icon::HISTORY, "変更を記録", tracking, APP)
                    .on_click(self.runner(Command::ToggleTracking, cx)),
            )
            .child(spacer())
            .child(
                shell::search_box("tb-search", APP)
                    .when(narrow, |b| b.w(px(148.)))
                    .on_click(cx.listener(|v, _, w, cx| {
                        v.close_menu(w, cx);
                        v.palette = Some(v.new_palette());
                    })),
            )
            .child(menu_anchor(
                shell::tool("tb-export", icon::PDF, "書き出し", false, APP)
                    .on_click(self.opener(Menu::Export, cx)),
                self.export_menu(cx),
            ))
            .child(
                shell::icon_button(
                    "tb-side",
                    icon::PANEL_RIGHT,
                    "段落の細かい設定",
                    self.side == Some(SideTab::Para),
                    APP,
                )
                .on_click(cx.listener(|v, _, _, cx| v.toggle_side(SideTab::Para, cx))),
            )
    }

    /// 表・画像の中にいるときの、その道具の帯。
    pub(super) fn object_bar(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let table = self.table_target();
        let image = self.image_target();
        if table.is_none() && image.is_none() {
            return None;
        }
        let doc = self.open.as_ref()?.input.editor().document();
        let mut bar = menu_bar(div())
            .flex_none()
            .flex()
            .items_center()
            .h(px(ui_layout::OBJECT_BAR_H))
            .px(px(10.))
            .gap(px(4.))
            .bg(theme::PANEL)
            .border_b_1()
            .border_color(theme::BORDER);
        let label = |s: &'static str| text(s, 12., APP.accent).mr(px(6.));
        let menu_button =
            |id: &'static str, glyph, name: &'static str, on| shell::tool(id, glyph, name, on, APP);
        if let Some((b, sel)) = table {
            let (rows, cols) = table_ui::dims(doc, b).unwrap_or((0, 0));
            bar = bar.child(label("表"));
            let arrows = [
                (icon::UP, "上のセル", Dir::Up),
                (icon::DOWN, "下のセル", Dir::Down),
                (icon::LEFT, "左のセル", Dir::Left),
                (icon::RIGHT, "右のセル", Dir::Right),
            ];
            for (i, (glyph, name, d)) in arrows.into_iter().enumerate() {
                bar = bar.child(
                    button(("cell", i), name)
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(26.))
                        .rounded(px(5.))
                        .hover(|s| s.bg(theme::HOVER))
                        .child(icon::icon(glyph, 14., theme::TEXT))
                        .tooltip(shell::tip(name))
                        .on_click(cx.listener(move |v, _, _, cx| v.move_cell(d, cx))),
                );
            }
            bar = bar
                .child(text(
                    format!(
                        "{}行{}列のセル（全{rows}行{cols}列）",
                        sel.row + 1,
                        sel.col + 1
                    ),
                    12.,
                    theme::TEXT_MUTED,
                ))
                .child(menu_anchor(
                    menu_button("tc-rows", icon::TABLE, "行と列", false)
                        .on_click(self.opener(Menu::TableRows, cx)),
                    self.dropdown(Menu::TableRows, 240., cx, |v, mut m, cx| {
                        for (i, (name, _)) in table_ui::ITEMS.iter().enumerate().take(12) {
                            let name = name.trim_start_matches("表: ");
                            m = m.child(v.command_row(
                                ("tr", i),
                                name,
                                false,
                                Command::Table(i),
                                cx,
                            ));
                        }
                        m
                    }),
                ))
                .child(menu_anchor(
                    menu_button("tc-look", icon::FILL, "塗りと罫線", false)
                        .on_click(self.opener(Menu::TableLook, cx)),
                    self.dropdown(Menu::TableLook, 240., cx, |v, mut m, cx| {
                        let doc = v.open.as_ref().map(|o| o.input.editor().document());
                        let now = doc.and_then(|d| table_ui::fill_at(d, b, sel));
                        let mut row = div().flex().p(px(4.)).gap(px(8.));
                        let mut rest = vec![];
                        for (i, (name, cmd)) in table_ui::ITEMS.iter().enumerate().skip(12) {
                            let name = name.trim_start_matches("表: ");
                            let fill = match cmd {
                                TableCmd::Fill(f) => table_ui::FILLS.get(*f).and_then(|f| f.1),
                                _ => None,
                            };
                            if let Some(code) = fill {
                                let on = now == Some(code);
                                row = row.child(
                                    side::swatch(("tk", i), hex(code), name, on, APP).on_click(
                                        cx.listener(move |v, _, w, cx| {
                                            v.pick(Command::Table(i), w, cx);
                                        }),
                                    ),
                                );
                            } else {
                                let c = Command::Table(i);
                                rest.push(v.command_row(("tk", i), name, false, c, cx));
                            }
                        }
                        m = m.child(row).children(rest);
                        m
                    }),
                ));
        }
        if let Some((b, r)) = image {
            if table.is_some() {
                bar = bar.child(shell::sep());
            }
            bar = bar.child(label("画像"));
            let info = image_ui::info(doc, b, r);
            let wrap = info.as_ref().map(|i| i.2.clone());
            if let Some((w, h, _)) = info {
                let cm = |e: u64| e as f64 / 360_000.0;
                for (i, shown) in [(7, ("幅", w)), (8, ("高さ", h))] {
                    let label = format!("{} {:.1} cm", shown.0, cm(shown.1));
                    bar = bar.child(self.value_drop(i, label, cx).flex_none().w(px(104.)));
                }
                bar = bar.child(
                    shell::tool(
                        "im-ratio",
                        icon::LOCK,
                        "縦横の比を保つ",
                        self.keep_ratio,
                        APP,
                    )
                    .on_click(self.runner(Command::KeepRatio, cx)),
                );
            }
            for (i, glyph, name) in [(0usize, icon::PLUS, "拡大"), (1, icon::MINUS, "縮小")] {
                bar = bar.child(
                    shell::tool(("im-size", i), glyph, name, false, APP).on_click(
                        cx.listener(move |v, _, w, cx| v.run_command(Command::Image(i), w, cx)),
                    ),
                );
            }
            // 開いた文書の画像は、回り込みは変えられない（動かすだけ）。
            let new_image = matches!(doc.body.get(b), Some(ppew_wml::model::Block::Paragraph(p))
                if p.runs.get(r).is_some_and(|x| x.new_image.is_some()));
            let wrap_name = image_ui::WRAPS
                .iter()
                .find(|w| Some(&w.1) == wrap.as_ref())
                .map_or("", |w| w.0);
            bar = bar.child(menu_anchor(
                field(
                    "im-wrap",
                    format!("配置：{wrap_name}"),
                    140.,
                    "回り込みと移動",
                )
                .on_click(self.opener(Menu::Wrap, cx)),
                self.dropdown(Menu::Wrap, 220., cx, move |v, mut m, cx| {
                    for (i, (name, cmd)) in image_ui::ITEMS.iter().enumerate().skip(2) {
                        if matches!(cmd, image_ui::ImageCmd::Wrap(_)) && !new_image {
                            continue;
                        }
                        let on = image_ui::WRAPS
                            .get(i - 2)
                            .is_some_and(|w| Some(&w.1) == wrap.as_ref());
                        let name = name.trim_start_matches("画像: ");
                        m = m.child(v.command_row(("wr", i), name, on, Command::Image(i), cx));
                    }
                    m
                }),
            ));
            let runs = image_ui::images_in(doc, b);
            if runs.len() > 1 {
                for (i, glyph, name, forward) in [
                    (0usize, icon::LEFT, "前の画像", false),
                    (1, icon::RIGHT, "次の画像", true),
                ] {
                    let to = image_ui::cycle(&runs, Some(r), forward);
                    bar = bar.child(shell::tool(("im-go", i), glyph, name, false, APP).on_click(
                        cx.listener(move |v, _, _, cx| {
                            v.image_run = to;
                            cx.notify();
                        }),
                    ));
                }
            }
        }
        Some(bar)
    }
}

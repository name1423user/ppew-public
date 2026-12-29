//! 道具バーと、選んだ物に合わせた帯。同じ操作は右の欄に置かない（docs/UI-DESIGN.md）。
// mutants: untested — GPUI の要素の組み立て（使えるかどうかは command_palette でテスト済み）

use gpui::{ClickEvent, Context, Window, div, prelude::*, px};
use ppew_core::edit::{ShapeAddr, TextPos, TextTarget, text_body};
use ppew_core::model::{Align, Color, Fill, RunProps, ShapeKind};
use ppew_slides::command_palette::{self as cp, Command, InsertCmd, TextCmd};
use ppew_slides::insert::{ChartPreset, ShapePreset, TABLE_MAX};
use ppew_slides::inspector::{self as ins, COLORS, FONTS, PanelKind, TableAction};
use ppew_slides::selection_transform::Align as ShapeAlign;
use ppew_slides::text_editing::{self as te, Toggle};
use ppew_ui::menu::{menu, menu_anchor, menu_bar, menu_row, menu_scroll, menu_sep};
use ppew_ui::shell::{self, spacer, text};
use ppew_ui::{icon, side, theme};

use super::{APP, Menu};
use crate::viewer::line::LineTarget;
use crate::viewer::panel::{rgba, single, table_range};
use crate::viewer::text::text_targets;
use crate::viewer::{Doc, Viewer};

/// この幅より狭い窓では検索の窓を縮める。
const NARROW: f32 = 1360.0;

const TEXT_ALIGNS: [(Align, &str, &str); 4] = [
    (Align::Left, "左にそろえる", icon::ALIGN_LEFT),
    (Align::Center, "中央にそろえる", icon::ALIGN_CENTER),
    (Align::Right, "右にそろえる", icon::ALIGN_RIGHT),
    (Align::Justify, "両端にそろえる", icon::ALIGN_JUSTIFY),
];

/// 道具バーに出す、今の文字の書式。文字が無ければ `None`。
struct TextState {
    props: RunProps,
    align: Align,
    bullet: bool,
}

fn text_state(doc: &Doc) -> Option<TextState> {
    let (target, at, props) = match &doc.text {
        Some(ed) => (
            ed.target.clone(),
            ed.selection().0.paragraph,
            ed.current_props(&doc.presentation),
        ),
        None => {
            let target = text_targets(doc).into_iter().next()?;
            let props = te::props_at(text_body(&doc.presentation, &target)?, TextPos::default());
            (target, 0, props)
        }
    };
    let para = text_body(&doc.presentation, &target).and_then(|b| b.paragraphs.get(at));
    Some(TextState {
        props: props.unwrap_or_default(),
        align: para.map_or(Align::Left, |p| p.align),
        bullet: para.is_some_and(|p| p.bullet.is_some()),
    })
}

/// レイアウトの名前（無名は番号）。
pub(super) fn layout_name(doc: &Doc, i: usize) -> String {
    let name = doc.presentation.layouts.get(i).map_or("", |l| &l.name);
    ppew_slides::slide_ops::layout_label(name, i)
}

/// 色見本と「なし」。`run` に色の番号を渡す。
fn palette_of(
    prefix: &'static str,
    now: Option<Color>,
    none: Option<&'static str>,
    cx: &mut Context<Viewer>,
    run: fn(Option<usize>) -> Command,
) -> Vec<gpui::AnyElement> {
    let mut row = div().flex().flex_wrap().p(px(4.)).gap(px(8.));
    for (i, (name, c)) in COLORS.iter().enumerate() {
        row = row.child(
            side::swatch((prefix, i), rgba(*c), name, now == Some(*c), APP)
                .on_click(cx.listener(move |v, _, w, cx| v.pick(run(Some(i)), w, cx))),
        );
    }
    let mut out = vec![row.into_any_element()];
    if let Some(none) = none {
        out.push(
            menu_row((prefix, COLORS.len()), none, "")
                .on_click(cx.listener(move |v, _, w, cx| v.pick(run(None), w, cx)))
                .into_any_element(),
        );
    }
    out
}

fn heading(label: &'static str) -> gpui::Div {
    text(label, 11., theme::TEXT_MUTED).px(px(10.)).py(px(3.))
}

impl Viewer {
    fn opener(
        &self,
        m: Menu,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |v, _: &ClickEvent, w, cx| v.toggle_menu(m, w, cx))
    }

    fn runner(
        &self,
        c: Command,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |v, _: &ClickEvent, w, cx| v.run_command(c, w, cx))
    }

    /// 開いていればプルダウンの箱を返す。中身は `fill` で足す。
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

    pub(super) fn tool_bar(
        &self,
        doc: &Doc,
        width: f32,
        height: f32,
        side_open: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let state = text_state(doc);
        // 文字を選んでいない間は、書式の道具を薄くする（押すと理由が出る）。
        let off = self.command_ctx().is_none_or(|x| {
            cp::available(Command::Text(TextCmd::Toggle(Toggle::Bold)), &x).is_err()
        });
        let dim = |d: gpui::Stateful<gpui::Div>| d.when(off, |d| d.opacity(0.4));
        let props = state.as_ref().map(|s| &s.props);
        let font = props.map(|p| {
            if p.east_asian_font.is_empty() {
                p.latin_font.as_str()
            } else {
                p.east_asian_font.as_str()
            }
        });
        let font_label = match font {
            Some("") => "書体：指定なし".to_string(),
            Some(f) => format!("書体：{f}"),
            None => "書体：—".to_string(),
        };
        let now_size = props.map_or_else(String::new, |p| (f64::from(p.size) / 100.0).to_string());
        let size = props.map_or_else(|| "— pt".to_string(), |_| format!("{now_size} pt"));
        let typing = matches!(
            &self.line,
            Some(line) if matches!(line.target, LineTarget::Size { .. })
        );
        let size_box = ppew_ui::button::button_as("tb-size", gpui::Role::TextInput, "文字の大きさ")
            .aria_value(match &self.line {
                Some(line) if typing => line.input.text().to_string(),
                _ => size.clone(),
            })
            .flex()
            .items_center()
            .justify_center()
            .min_w(px(44.))
            .h_full()
            .text_size(px(12.))
            .whitespace_nowrap();
        let size_box = if typing {
            size_box
                .border_color(APP.accent)
                .child(self.line_view("", cx))
        } else {
            size_box
                .child(text(size, 12., theme::TEXT))
                .tooltip(shell::tip("文字の大きさ（押して打てる）"))
                .on_click(cx.listener(move |v, _, w, cx| {
                    v.close_menu(w, cx);
                    w.focus(&v.focus, cx);
                    v.open_size(now_size.clone(), cx);
                }))
        };
        let align_icon = TEXT_ALIGNS
            .iter()
            .find(|a| state.as_ref().is_some_and(|s| s.align == a.0))
            .map_or(icon::ALIGN_LEFT, |a| a.2);
        let max_h = (height - 160.).max(120.);
        let has_layouts = !doc.presentation.layouts.is_empty();
        let now_font = font.map(str::to_string);
        let now_color = props.map(|p| p.color);
        let now_align = state.as_ref().map(|s| s.align);

        menu_bar(shell::tool_bar())
            .child(
                shell::icon_button(
                    "tb-list",
                    icon::PANEL_LEFT,
                    "スライド一覧",
                    self.panels.list,
                    APP,
                )
                .on_click(self.runner(Command::ToggleList, cx)),
            )
            .child(shell::sep())
            .child(menu_anchor(
                shell::tool("tb-add", icon::PLUS, "スライドを足す", false, APP).on_click(
                    if has_layouts {
                        Box::new(self.opener(Menu::AddSlide, cx))
                            as Box<dyn Fn(&ClickEvent, &mut Window, &mut gpui::App)>
                    } else {
                        Box::new(self.runner(Command::AddSlide(None), cx))
                    },
                ),
                self.dropdown(Menu::AddSlide, 260., cx, |v, m, cx| {
                    let mut list = menu_scroll("add-list", max_h).child(v.command_row(
                        ("add", 0),
                        if ppew_slides::slide_ops::default_layout(&doc.presentation, doc.current)
                            == doc.slide().and_then(|s| s.layout)
                        {
                            "今のスライドと同じ"
                        } else {
                            "既定（タイトルと本文）"
                        },
                        false,
                        Command::AddSlide(None),
                        cx,
                    ));
                    list = list.child(menu_sep()).child(heading("レイアウトを選ぶ"));
                    for i in 0..doc.presentation.layouts.len() {
                        list = list.child(v.command_row(
                            ("add", i + 1),
                            layout_name(doc, i),
                            false,
                            Command::AddSlide(Some(i)),
                            cx,
                        ));
                    }
                    m.child(list)
                }),
            ))
            .child(menu_anchor(
                shell::tool("tb-insert", icon::SHAPE, "挿入", false, APP)
                    .on_click(self.opener(Menu::Insert, cx)),
                self.insert_menu(max_h, cx),
            ))
            .child(shell::sep())
            .child(menu_anchor(
                dim(side::drop("tb-font", "書体", font_label, APP))
                    .flex_none()
                    .w(px(150.))
                    .h(px(30.))
                    .mr(px(4.))
                    .tooltip(shell::tip("書体"))
                    .on_click(self.opener(Menu::Font, cx)),
                self.dropdown(Menu::Font, 220., cx, |v, mut m, cx| {
                    for (i, f) in FONTS.iter().enumerate() {
                        let on = now_font.as_deref() == Some(f);
                        let c = Command::Text(TextCmd::Font(i));
                        m = m.child(v.command_row(("fo", i), *f, on, c, cx));
                    }
                    m
                }),
            ))
            .child(
                div()
                    .when(off, |d| d.opacity(0.4))
                    .child(shell::stepper_with(
                        size_box,
                        shell::zoom_button("pt-down", icon::MINUS, "文字を 1pt 小さく", APP)
                            .on_click(self.runner(Command::Text(TextCmd::Grow(false)), cx)),
                        shell::zoom_button("pt-up", icon::PLUS, "文字を 1pt 大きく", APP)
                            .on_click(self.runner(Command::Text(TextCmd::Grow(true)), cx)),
                    )),
            )
            .child(dim(shell::icon_button(
                "tb-bold",
                icon::BOLD,
                "太字",
                props.is_some_and(|p| p.bold),
                APP,
            )
            .on_click(
                self.runner(Command::Text(TextCmd::Toggle(Toggle::Bold)), cx),
            )))
            .child(dim(shell::icon_button(
                "tb-italic",
                icon::ITALIC,
                "斜体",
                props.is_some_and(|p| p.italic),
                APP,
            )
            .on_click(
                self.runner(Command::Text(TextCmd::Toggle(Toggle::Italic)), cx),
            )))
            .child(dim(shell::icon_button(
                "tb-under",
                icon::UNDERLINE,
                "下線",
                props.is_some_and(|p| p.underline),
                APP,
            )
            .on_click(
                self.runner(Command::Text(TextCmd::Toggle(Toggle::Underline)), cx),
            )))
            .child(menu_anchor(
                dim(
                    shell::icon_button("tb-color", icon::FORMAT, "文字の色", false, APP)
                        .relative()
                        .when_some(now_color, |b, c| {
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
                                    .bg(rgba(c)),
                            )
                        })
                        .on_click(self.opener(Menu::Color, cx)),
                ),
                self.dropdown(Menu::Color, 190., cx, |_, m, cx| {
                    m.children(palette_of("co", now_color, None, cx, |i| {
                        Command::Text(TextCmd::Color(i.unwrap_or(0)))
                    }))
                }),
            ))
            .child(menu_anchor(
                dim(
                    shell::icon_button("tb-align", align_icon, "文字のそろえ", false, APP)
                        .on_click(self.opener(Menu::Align, cx)),
                ),
                self.dropdown(Menu::Align, 200., cx, |v, mut m, cx| {
                    for (i, (a, label, _)) in TEXT_ALIGNS.into_iter().enumerate() {
                        let on = now_align == Some(a);
                        let c = Command::Text(TextCmd::Align(a));
                        m = m.child(v.command_row(("ta", i), label, on, c, cx));
                    }
                    m
                }),
            ))
            .child(spacer())
            .child(
                shell::search_box("tb-search", APP)
                    .when(width < NARROW, |b| b.w(px(148.)))
                    .on_click(cx.listener(|v, _, w, cx| {
                        v.close_menu(w, cx);
                        v.toggle_palette(cx);
                    })),
            )
            .child(menu_anchor(
                shell::tool("tb-show", icon::PLAY, "スライドショー", false, APP)
                    .on_click(self.opener(Menu::Show, cx)),
                self.dropdown(Menu::Show, 260., cx, |v, mut m, cx| {
                    for (i, (label, c)) in [
                        ("最初から", Command::StartShow),
                        ("今のスライドから", Command::StartShowHere),
                        ("発表者ツール", Command::StartPresenter),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        m = m.child(v.command_row(("sh", i), label, false, c, cx));
                    }
                    m
                }),
            ))
            .child(menu_anchor(
                shell::tool("tb-export", icon::PDF, "書き出し", false, APP)
                    .on_click(self.opener(Menu::Export, cx)),
                self.dropdown(Menu::Export, 260., cx, |v, mut m, cx| {
                    for (i, (label, c)) in [
                        ("PDF", Command::ExportPdf),
                        ("PowerPoint（.pptx）の写し", Command::ExportCopy),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        m = m.child(v.command_row(("ex", i), label, false, c, cx));
                    }
                    m
                }),
            ))
            .child(
                shell::icon_button("tb-side", icon::PANEL_RIGHT, "右の欄", side_open, APP)
                    .on_click(self.runner(Command::TogglePanel, cx)),
            )
    }

    fn insert_menu(&self, max_h: f32, cx: &mut Context<Self>) -> Option<gpui::Div> {
        self.dropdown(Menu::Insert, 260., cx, |v, m, cx| {
            let insert = Command::Insert;
            let mut list = menu_scroll("insert-list", max_h)
                .child(v.command_row(
                    ("in", 0),
                    "テキストボックス",
                    false,
                    insert(InsertCmd::Text),
                    cx,
                ))
                .child(v.command_row(("in", 1), "画像…", false, insert(InsertCmd::Image), cx))
                .child(v.command_row(("in", 2), "コメント", false, Command::AddComment, cx))
                .child(menu_sep())
                .child(v.table_grid(cx));
            list = list.child(menu_sep()).child(heading("図形"));
            for (i, p) in ShapePreset::ALL.into_iter().enumerate() {
                let c = insert(InsertCmd::Shape(p));
                list = list.child(v.command_row(("in-shape", i), p.label(), false, c, cx));
            }
            list = list.child(menu_sep()).child(heading("グラフ"));
            for (i, p) in ChartPreset::ALL.into_iter().enumerate() {
                let c = insert(InsertCmd::Chart(p));
                list = list.child(v.command_row(("in-chart", i), p.label(), false, c, cx));
            }
            m.child(list)
        })
    }

    /// 表の大きさをマス目で選ぶ。なぞって（または矢印で）大きさを決め、押して（Enter で）入れる。
    fn table_grid(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let (pr, pc) = self.table_pick;
        let label = if pr == 0 {
            "表（マス目で大きさを選ぶ）".to_string()
        } else {
            format!("表: {pr}行×{pc}列")
        };
        let mut grid = div()
            .id("table-grid")
            .debug_selector(|| "table-grid".into())
            .track_focus(&self.grid)
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(3.))
            .px(px(10.))
            .py(px(4.))
            .rounded(px(5.))
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(|s| s.border_color(theme::FOCUS))
            .on_key_down(cx.listener(|v, e: &gpui::KeyDownEvent, w, cx| {
                let (r, c) = v.table_pick;
                let next = match e.keystroke.key.as_str() {
                    "right" => (r.max(1), (c + 1).min(TABLE_MAX)),
                    "left" => (r.max(1), c.saturating_sub(1).max(1)),
                    "down" if r < TABLE_MAX => (r + 1, c.max(1)),
                    // 一番上の行の ↑ は、メニューの前の項目へ抜ける。
                    "up" if r > 1 => (r - 1, c),
                    "enter" | "space" if r > 0 => {
                        cx.stop_propagation();
                        v.pick(Command::Insert(InsertCmd::Table(r, c)), w, cx);
                        return;
                    }
                    _ => return,
                };
                cx.stop_propagation();
                v.table_pick = next;
                cx.notify();
            }))
            .child(text(label, 11., theme::TEXT_MUTED).py(px(2.)));
        for r in 1..=TABLE_MAX {
            let mut row = div().flex().gap(px(3.));
            for c in 1..=TABLE_MAX {
                let on = r <= pr && c <= pc;
                row = row.child(
                    ppew_ui::a11y::named(
                        div().id(("table-size", r * 100 + c)),
                        gpui::Role::Button,
                        format!("表 {r}行×{c}列"),
                    )
                    .debug_selector(move || format!("table-size-{}", r * 100 + c))
                    .size(px(20.))
                    .rounded(px(3.))
                    .border_1()
                    .border_color(if on { APP.accent } else { theme::EDGE })
                    .bg(if on { APP.tint } else { theme::BACKGROUND })
                    .cursor_pointer()
                    .on_mouse_move(cx.listener(move |v, _, _, cx| {
                        if v.table_pick != (r, c) {
                            v.table_pick = (r, c);
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.pick(Command::Insert(InsertCmd::Table(r, c)), w, cx)
                    })),
                );
            }
            grid = grid.child(row);
        }
        grid
    }

    /// 選んだ物に合わせた帯。何も選んでいないときも空の帯を出す
    /// （出たり消えたりすると紙がずれて、押した所とポインターが合わなくなる）。
    pub(super) fn object_bar(&self, doc: &Doc, cx: &mut Context<Self>) -> gpui::Div {
        let mut bar = menu_bar(
            div()
                .flex_none()
                .flex()
                .items_center()
                .h(px(40.))
                .px(px(10.))
                .gap(px(4.))
                .bg(theme::PANEL)
                .border_b_1()
                .border_color(theme::BORDER),
        );
        let kind = ins::panel_kind(doc.slide(), &doc.selection);
        if kind == PanelKind::Slide || doc.text.as_ref().is_some_and(|e| e.target.is_notes()) {
            return bar;
        }
        let shape = single(kind).and_then(|i| doc.slide()?.shapes.get(i));
        let label = match kind {
            PanelKind::Shape(_) => "図形",
            PanelKind::Text(_) => "文字",
            PanelKind::Table(_) => "表",
            PanelKind::Chart(_) => "グラフ",
            PanelKind::Multi => "複数",
            _ => "選んだ物",
        };
        bar = bar.child(text(label, 12., APP.accent).mr(px(6.)));
        if let Some(s) = text_state(doc) {
            bar = bar.child(
                shell::tool("ob-bullet", icon::BULLETS, "箇条書き", s.bullet, APP)
                    .on_click(self.runner(Command::Text(TextCmd::Bullet), cx)),
            );
        }
        // 塗りと線は、複数選んでいれば最初の図形の今の値を出して、すべてに当てる。
        let geometry =
            doc.selection
                .shapes
                .iter()
                .find_map(|&i| match &doc.slide()?.shapes.get(i)?.kind {
                    ShapeKind::Geometry(g) => Some(g),
                    _ => None,
                });
        if let Some(g) = geometry {
            let fill = ins::solid(g.fill.as_ref());
            let note = match &g.fill {
                Some(Fill::LinearGradient { .. }) => Some("今はグラデーション"),
                Some(Fill::Image(_)) => Some("今は画像"),
                _ => None,
            };
            let line = g.line.as_ref().map(|l| l.color);
            bar = bar
                .child(menu_anchor(
                    shell::tool("ob-fill", icon::FILL, "塗り", false, APP)
                        .on_click(self.opener(Menu::Fill, cx)),
                    self.dropdown(Menu::Fill, 190., cx, |_, m, cx| {
                        m.children(note.map(heading)).children(palette_of(
                            "fill",
                            fill,
                            Some("塗りなし"),
                            cx,
                            Command::Fill,
                        ))
                    }),
                ))
                .child(menu_anchor(
                    shell::tool("ob-line", icon::BORDER, "線", false, APP)
                        .on_click(self.opener(Menu::Line, cx)),
                    self.dropdown(Menu::Line, 190., cx, |_, m, cx| {
                        m.children(palette_of("line", line, Some("線なし"), cx, Command::Line))
                    }),
                ));
        }
        if let PanelKind::Table(index) = kind
            && let Some(range) = table_range(doc, index)
        {
            let (r0, c0, r1, c1) = ins::bounds(range);
            let span = |a: usize, b: usize| {
                if a == b {
                    format!("{}", a + 1)
                } else {
                    format!("{}〜{}", a + 1, b + 1)
                }
            };
            let cell_fill = match shape.map(|s| &s.kind) {
                Some(ShapeKind::Table(t)) => t
                    .rows
                    .get(r0)
                    .and_then(|r| r.cells.get(c0))
                    .and_then(|c| ins::solid(c.fill.as_ref())),
                _ => None,
            };
            bar = bar
                .child(
                    text(
                        format!("対象のセル: {}行・{}列目", span(r0, r1), span(c0, c1)),
                        12.,
                        theme::TEXT_MUTED,
                    )
                    .mr(px(6.)),
                )
                .child(menu_anchor(
                    shell::tool("ob-rows", icon::TABLE, "行と列", false, APP)
                        .on_click(self.opener(Menu::Rows, cx)),
                    self.dropdown(Menu::Rows, 260., cx, |v, mut m, cx| {
                        for (i, a) in TableAction::BUTTONS.into_iter().enumerate() {
                            if a == TableAction::Merge {
                                m = m.child(menu_sep());
                            }
                            m = m.child(v.command_row(
                                ("tr", i),
                                a.label(),
                                false,
                                Command::Table(a),
                                cx,
                            ));
                        }
                        m
                    }),
                ))
                .child(menu_anchor(
                    shell::tool("ob-cell", icon::FILL, "セルの塗り", false, APP)
                        .on_click(self.opener(Menu::CellFill, cx)),
                    self.dropdown(Menu::CellFill, 190., cx, |_, m, cx| {
                        m.children(palette_of(
                            "cell",
                            cell_fill,
                            Some("塗りなし"),
                            cx,
                            |i| Command::Table(TableAction::Fill(i)),
                        ))
                    }),
                ));
        }
        if let PanelKind::Chart(_) = kind {
            bar = bar.child(
                shell::tool("ob-chart", icon::CHART, "データを編集", false, APP)
                    .on_click(self.runner(Command::EditChart, cx)),
            );
        }
        bar.child(menu_anchor(
            shell::tool("ob-arrange", icon::ALIGN_LEFT, "配置", false, APP)
                .on_click(self.opener(Menu::Arrange, cx)),
            self.dropdown(Menu::Arrange, 220., cx, |v, mut m, cx| {
                for (i, a) in ShapeAlign::ALL.into_iter().enumerate() {
                    m = m.child(v.command_row(("ar", i), a.label(), false, Command::Align(a), cx));
                }
                m
            }),
        ))
    }
}

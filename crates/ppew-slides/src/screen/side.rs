//! 右の欄（「書式」「動き」「コメント」）。道具バーと帯にある操作はここに置かない。
// mutants: untested — GPUI の要素の組み立て（決まりは inspector・animation_panel でテスト済み）

use gpui::{ClickEvent, Context, div, prelude::*, px};
use ppew_core::edit::ShapeAddr;
use ppew_core::model::{ChartKind, Color, Fill, Line, ShapeKind, TransitionKind};
use ppew_slides::animation_panel as ap;
use ppew_slides::command_palette::Command;
use ppew_slides::inspector::{
    self as ins, COLORS, Field, PanelKind, TransitionChoice, chart_grid, chart_of,
};
use ppew_slides::slide_ops::SLIDE_SIZES;
use ppew_slides::ui::layout::{self as ly, SideTab};
use ppew_ui::menu::menu_bar;
use ppew_ui::menu::{menu_anchor, menu_row};
use ppew_ui::shell::{self, spacer, text};
use ppew_ui::{button, icon, side, theme};

use super::toolbar::layout_name;
use super::{APP, Menu};
use crate::viewer::animation::shape_id_of;
use crate::viewer::line::LineTarget;
use crate::viewer::panel::{rgba, single, table_range};
use crate::viewer::{Doc, Viewer};

fn note(s: impl Into<gpui::SharedString>) -> gpui::Div {
    div()
        .text_size(px(11.))
        .text_color(theme::TEXT_MUTED)
        .child(s.into())
}

impl Viewer {
    pub(super) fn side_panel(&self, doc: &Doc, tab: SideTab, cx: &mut Context<Self>) -> gpui::Div {
        let go = |to: SideTab| {
            cx.listener(move |v: &mut Self, _: &ClickEvent, _, cx| v.show_tab(to, cx))
        };
        let head = side::tabs()
            .child(
                side::tab("tab-format", "書式", tab == SideTab::Format, APP)
                    .on_click(go(SideTab::Format)),
            )
            .child(
                side::tab("tab-motion", "動き", tab == SideTab::Motion, APP)
                    .on_click(go(SideTab::Motion)),
            )
            .child(
                side::tab("tab-comments", "コメント", tab == SideTab::Comments, APP)
                    .on_click(go(SideTab::Comments)),
            )
            .child(spacer())
            .child(
                shell::icon_button("side-close", icon::CLOSE, "右の欄を閉じる", false, APP)
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.commit_field(cx);
                        v.close_line(cx);
                        v.panels.close();
                        ly::save(v.panels);
                        cx.notify();
                    })),
            );
        // コメントの一覧は自分で送る（印を押した時に該当へ送るため）。
        let body = match tab {
            SideTab::Comments => self.comments_body(doc, cx).into_any_element(),
            _ => div()
                .id("side-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(match tab {
                    SideTab::Motion => self.motion_sections(doc, cx),
                    _ => {
                        let mut sections = self.format_sections(doc, cx);
                        if let Some(s) = self.linked_section(doc, cx) {
                            sections.insert(0, s);
                        }
                        sections
                    }
                })
                .into_any_element(),
        };
        menu_bar(side::panel()).h_full().child(head).child(body)
    }

    /// 閲覧モードの右の欄（コメントの一覧だけ。書き換えの入口は出さない。AC-042）。
    pub(super) fn reader_side(&self, doc: &Doc, cx: &mut Context<Self>) -> gpui::Div {
        menu_bar(side::panel())
            .h_full()
            .child(self.comments_body(doc, cx))
    }

    fn comments_body(&self, doc: &Doc, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        self.comments_section(doc, cx)
            .id("comments-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.comment_scroll)
            .px(px(16.))
            .py(px(8.))
            .text_size(px(12.))
    }

    /// 数値の欄。押すと入力欄になり、Enter で当てる（Esc で取り消し）。
    #[allow(clippy::too_many_arguments)]
    fn field_box(
        &self,
        id: String,
        field: Field,
        label: &'static str,
        unit: &'static str,
        shape: usize,
        slide: usize,
        value: String,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let active = self.field_active(field, shape);
        // 文字の欄は今の文を直せるように入れておく。数値の欄は空から打ち直す。
        let initial = if field == Field::AltText {
            value.clone()
        } else {
            String::new()
        };
        let shown = match &self.line {
            Some(line) if active => line.input.text().to_string(),
            _ => value.clone(),
        };
        let content = if active {
            // 長い文は左へ逃がし、末尾のキャレットを見せる。
            div()
                .min_w_0()
                .flex()
                .justify_end()
                .overflow_hidden()
                .child(self.line_view(&value, cx).flex_shrink_0())
        } else {
            div().min_w_0().truncate().child(value)
        };
        let name = match field {
            Field::AltText => "代替テキスト",
            Field::Chart { .. } => "グラフの値",
            _ => label,
        };
        side::number(
            gpui::SharedString::from(id),
            name,
            label,
            content,
            unit,
            APP,
        )
        .aria_value(shown)
        .when(active, |b| b.border_color(APP.accent))
        .on_click(cx.listener(move |v, _, _, cx| {
            if !v.field_active(field, shape) {
                v.open_line(
                    LineTarget::Field {
                        field,
                        slide,
                        shape,
                    },
                    &initial,
                    cx,
                )
            }
        }))
    }

    fn format_sections(&self, doc: &Doc, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let kind = ins::panel_kind(doc.slide(), &doc.selection);
        if doc.text.as_ref().is_some_and(|e| e.target.is_notes()) {
            return vec![side::section("ノート").child(note("文字の書式は上の道具バーで変えます"))];
        }
        if kind == PanelKind::Slide {
            return self.slide_sections(doc, cx);
        }
        let Some(index) = single(kind) else {
            return vec![side::section("複数の物").child(note("そろえるのは上の帯の「配置」です"))];
        };
        let mut pos = side::section("位置と大きさ");
        let fields = Field::POSITION.map(|f| {
            let value = ins::field_value(&doc.presentation, doc.current, index, f);
            self.field_box(
                format!("pos-{}", f.label()),
                f,
                f.label(),
                "cm",
                index,
                doc.current,
                value,
                cx,
            )
        });
        let mut fields = fields.into_iter();
        while let Some(a) = fields.next() {
            pos = pos.child(div().flex().gap(px(6.)).child(a).children(fields.next()));
        }
        let mut out = vec![pos];
        match kind {
            PanelKind::Table(_) => out.extend(self.table_size_section(doc, index, cx)),
            PanelKind::Chart(_) => out.push(self.chart_section(doc, index, cx)),
            _ => {}
        }
        match doc
            .slide()
            .and_then(|s| s.shapes.get(index))
            .map(|s| &s.kind)
        {
            Some(ShapeKind::Geometry(g)) => out.push(self.line_section(g.line.as_ref(), cx)),
            Some(ShapeKind::Table(t)) => {
                out.push(self.table_style_section(t.first_row, t.band_row, cx));
            }
            Some(ShapeKind::Picture(_)) => out.push(self.alt_text_section(doc, index, cx)),
            _ => {}
        }
        out
    }

    fn line_section(&self, line: Option<&Line>, cx: &mut Context<Self>) -> gpui::Div {
        let section = side::section("線の種類");
        let Some(line) = line else {
            return section.child(note("線がありません。上の帯の「線」で色を選んでください"));
        };
        let mut pick = side::pick();
        for (i, (dash, label)) in ins::DASHES.into_iter().enumerate() {
            pick = pick.child(
                side::pick_item(("dash", i), label, line.dash == dash, APP)
                    .on_click(cx.listener(move |v, _, _, cx| v.set_dash(dash, cx))),
            );
        }
        section.child(div().flex().child(pick))
    }

    fn table_style_section(
        &self,
        first_row: bool,
        band_row: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let toggle = |id: &'static str, label: &str, on: bool, first: bool, band: bool| {
            let mark = if on { "✓ " } else { "" };
            div().flex().child(
                button::normal(id, format!("{mark}{label}"), APP)
                    .on_click(cx.listener(move |v, _, _, cx| v.set_table_style(first, band, cx))),
            )
        };
        side::section("表の見出しと縞")
            .child(toggle(
                "tbl-first-row",
                "1行目を見出しにする",
                first_row,
                !first_row,
                band_row,
            ))
            .child(toggle(
                "tbl-band-row",
                "1行おきに塗る",
                band_row,
                first_row,
                !band_row,
            ))
            .child(note(
                "この画面と PDF の見た目は変わりません。PowerPoint では表にスタイルがあるときに反映されます",
            ))
    }

    fn alt_text_section(&self, doc: &Doc, index: usize, cx: &mut Context<Self>) -> gpui::Div {
        let f = Field::AltText;
        let value = ins::field_value(&doc.presentation, doc.current, index, f);
        side::section(f.label())
            .child(div().flex().child(self.field_box(
                "alt-text".into(),
                f,
                "",
                "",
                index,
                doc.current,
                value,
                cx,
            )))
            .child(note(
                "画像の内容を文で書きます。Enter で反映します（空にすると消えます）",
            ))
    }

    fn table_size_section(
        &self,
        doc: &Doc,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let range = table_range(doc, index)?;
        let addr = ShapeAddr::top(doc.current, index);
        let mut section = side::section("選んだ列と行");
        for f in [Field::ColumnWidth, Field::RowHeight] {
            let value = ins::table_len_value(&doc.presentation, &addr, range, f);
            section = section.child(div().flex().child(self.field_box(
                format!("tlen-{}", f.label()),
                f,
                f.label(),
                "cm",
                index,
                doc.current,
                value,
                cx,
            )));
        }
        Some(section.child(note("Shift+クリックでセルの範囲を選べます")))
    }

    fn chart_section(&self, doc: &Doc, index: usize, cx: &mut Context<Self>) -> gpui::Div {
        let addr = ShapeAddr::top(doc.current, index);
        let section = side::section("グラフのデータ");
        let chart = match chart_of(&doc.presentation, &addr) {
            Ok(c) => c,
            Err(why) => return section.child(note(why)),
        };
        let grid = chart_grid(chart);
        // 右の欄に収まる幅で、系列は2つずつの表に分けて下へ並べる（横に送らない）。
        let cell_w = px(82.);
        let name = |s: String| {
            div()
                .w(px(68.))
                .flex_none()
                .text_size(px(11.))
                .text_color(theme::TEXT_MUTED)
                .child(s)
        };
        let mut table = div().flex().flex_col().gap(px(10.));
        for first in (0..grid.headers.len().max(1)).step_by(2) {
            let mut block = div().flex().flex_col().gap(px(2.)).child(
                div()
                    .flex()
                    .gap(px(2.))
                    .child(name(String::new()))
                    .children(
                        grid.headers
                            .iter()
                            .skip(first)
                            .take(2)
                            .map(|h| name(h.clone()).w(cell_w)),
                    ),
            );
            for (r, (label, cells)) in grid.rows.iter().enumerate() {
                let mut line = div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(name(label.clone()));
                for (c, cell) in cells.iter().enumerate().skip(first).take(2) {
                    let value = cell.value.map(ins::format_num).unwrap_or_default();
                    line = line.child(div().flex().w(cell_w).flex_none().child(self.field_box(
                        format!("chart-{r}-{c}"),
                        cell.field,
                        "",
                        "",
                        index,
                        doc.current,
                        value,
                        cx,
                    )));
                }
                block = block.child(line);
            }
            table = table.child(block);
        }
        let (legend, grid_on) = (chart.show_legend, !chart.hide_gridlines);
        let mut options = side::pick().child(
            side::pick_item(("chart-legend", 0usize), "凡例を出す", legend, APP).on_click(
                cx.listener(move |v, _, _, cx| v.set_chart_options(index, !legend, grid_on, cx)),
            ),
        );
        // 円グラフには軸が無い
        if chart.kind != ChartKind::Pie {
            options = options.child(
                side::pick_item(("chart-grid-lines", 0usize), "目盛りの線", grid_on, APP).on_click(
                    cx.listener(move |v, _, _, cx| {
                        v.set_chart_options(index, legend, !grid_on, cx)
                    }),
                ),
            );
        }
        section
            .child(div().flex().child(options))
            .child(note("値を押して打ちます。Enter で下、Tab で隣へ"))
            .child(table)
    }

    /// 何も選んでいないとき: スライドの背景・レイアウト・大きさ。
    fn slide_sections(&self, doc: &Doc, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let background = doc.slide().and_then(|s| s.background.as_ref());
        let now = ins::solid(background);
        let kind = match background {
            Some(Fill::Solid(_)) => "今の背景: 単色",
            Some(Fill::LinearGradient { .. }) => "今の背景: グラデーション",
            Some(Fill::Image(_)) => "今の背景: 画像",
            None => "今の背景: なし（白）",
        };
        let mut colors = div().flex().flex_wrap().gap(px(6.));
        for (i, (name, c)) in COLORS.iter().enumerate() {
            let c: Color = *c;
            colors = colors.child(
                side::swatch(("bg", i), rgba(c), name, now == Some(c), APP)
                    .on_click(cx.listener(move |v, _, _, cx| v.set_background(Some(i), cx))),
            );
        }
        let mut out = vec![
            side::section("背景").child(colors).child(note(kind)).child(
                div().flex().child(
                    button::normal("bg-none", "背景なし", APP)
                        .on_click(cx.listener(|v, _, _, cx| v.set_background(None, cx))),
                ),
            ),
        ];
        let pres = &doc.presentation;
        let layout = if pres.layouts.is_empty() {
            side::section("レイアウト").child(note("この資料にはレイアウトの一覧がありません"))
        } else {
            let at = doc.slide().and_then(|s| s.layout);
            let name = doc
                .slide()
                .and_then(|s| ins::layout_name(pres, s))
                .unwrap_or_else(|| "なし".into());
            let list = self.dropdown(Menu::Layout, 240., cx, |v, m, cx| {
                let mut list = ppew_ui::menu::menu_scroll("layout-list", 320.);
                for i in 0..pres.layouts.len() {
                    let on = if at == Some(i) { "✓" } else { "" };
                    list = list.child(menu_row(("ly", i), layout_name(doc, i), on).on_click(
                        cx.listener(move |v, _, w, cx| {
                            v.close_menu(w, cx);
                            v.set_layout(i, cx);
                        }),
                    ));
                }
                let _ = v;
                m.child(list)
            });
            side::section("レイアウト").child(
                div().flex().child(menu_anchor(
                    side::drop("layout", "レイアウト", name, APP)
                        .w(px(240.))
                        .on_click(cx.listener(|v, _, w, cx| v.toggle_menu(Menu::Layout, w, cx))),
                    list,
                )),
            )
        };
        out.push(layout);
        let (w, h) = doc.size();
        let cm = |e: i64| ins::format_cm(ppew_core::model::Emu(e));
        out.push(
            side::section("大きさ")
                .child(self.slide_size_menu(doc, cx))
                .child(side::row(
                    "幅×高さ",
                    text(format!("{} × {} cm", cm(w), cm(h)), 12., theme::TEXT),
                ))
                .child(note("全部のスライドの中身を縮尺して中央に置きます")),
        );
        out
    }

    fn slide_size_menu(&self, doc: &Doc, cx: &mut Context<Self>) -> gpui::Div {
        let now = SLIDE_SIZES
            .iter()
            .position(|(_, s)| *s == doc.presentation.slide_size);
        let name = now
            .and_then(|i| SLIDE_SIZES.get(i))
            .map_or("ユーザー設定", |(n, _)| n);
        let list = self.dropdown(Menu::SlideSize, 240., cx, |_, mut m, cx| {
            for (i, (name, _)) in SLIDE_SIZES.iter().enumerate() {
                let on = now == Some(i);
                m = m.child(self.command_row(
                    ("slide-size", i),
                    *name,
                    on,
                    Command::SlideSize(i),
                    cx,
                ));
            }
            m
        });
        div().flex().child(menu_anchor(
            side::drop("slide-size", "スライドの大きさ", name.to_string(), APP)
                .w(px(240.))
                .on_click(cx.listener(|v, _, w, cx| v.toggle_menu(Menu::SlideSize, w, cx))),
            list,
        ))
    }

    fn motion_sections(&self, doc: &Doc, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        vec![
            self.transition_section(doc, cx),
            self.animation_section(doc, cx),
        ]
    }

    fn transition_section(&self, doc: &Doc, cx: &mut Context<Self>) -> gpui::Div {
        let now = doc.slide().and_then(|s| s.transition.as_ref());
        let mut pick = side::pick();
        for c in TransitionChoice::ALL {
            pick = pick.child(
                side::pick_item(("transition", c as usize), c.label(), c.is(now), APP)
                    .on_click(cx.listener(move |v, _, _, cx| v.set_transition(c, cx))),
            );
        }
        let mut section = side::section("画面切り替え").child(div().flex().child(pick));
        if matches!(now.map(|t| &t.kind), Some(TransitionKind::Other(_))) {
            section = section
                .child(note(format!("今の切り替え: {}", ins::transition_name(now))))
                .child(note(ins::TRANSITION_UNSUPPORTED));
        }
        if let Some(dir) = ins::transition_direction(now) {
            let mut pick = side::pick();
            for x in ins::DIRECTIONS {
                pick = pick.child(
                    side::pick_item(
                        ("transition-dir", x as usize),
                        ins::direction_label(x),
                        x == dir,
                        APP,
                    )
                    .on_click(cx.listener(move |v, _, _, cx| v.set_transition_direction(x, cx))),
                );
            }
            section = section.child(div().flex().child(pick));
        }
        if now.is_some() {
            let f = Field::TransitionDuration;
            section = section.child(div().flex().child(self.field_box(
                "transition-duration".into(),
                f,
                f.label(),
                "秒",
                0,
                doc.current,
                ins::transition_duration(now),
                cx,
            )));
        }
        if !matches!(now.map(|t| &t.kind), Some(TransitionKind::Other(_))) {
            section = section.child(
                div().flex().child(
                    button::normal("transition-all", "すべてのスライドに使う", APP)
                        .on_click(cx.listener(|v, _, _, cx| v.transition_to_all(cx))),
                ),
            );
        }
        section
    }

    /// 効果の一覧。行を押すと、その1件の開始・種類・遅れ・長さ・順番が開く。
    fn animation_section(&self, doc: &Doc, cx: &mut Context<Self>) -> gpui::Div {
        let rows = ap::rows(doc.slide());
        let slide = doc.current;
        let mut section = side::section(ap::HEADING);
        if rows.is_empty() {
            section = section.child(note(ap::EMPTY));
        }
        for r in rows {
            let i = r.index;
            let open = self.anim_open == Some(i);
            let mut item = div().flex().flex_col().gap(px(4.)).child(
                button::button(("anim-row", i), format!("{}. {}", i + 1, r.shape))
                    .flex()
                    .flex_col()
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(5.))
                    .when(open, |b| b.bg(APP.tint))
                    .hover(|s| s.bg(theme::HOVER))
                    .child(div().truncate().text_size(px(12.)).child(format!(
                        "{}. {}",
                        i + 1,
                        r.shape
                    )))
                    .child(note(format!(
                        "{}・{}・遅れ {:.1}秒・長さ {:.1}秒",
                        r.kind,
                        r.start,
                        f64::from(r.delay_ms) / 1000.0,
                        f64::from(r.duration_ms) / 1000.0
                    )))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.anim_open = (v.anim_open != Some(i)).then_some(i);
                        cx.notify();
                    })),
            );
            if r.unsupported {
                item = item.child(note(ap::UNSUPPORTED));
            }
            if open {
                let cycle =
                    |id: &'static str, label: String, t: ap::Tweak, cx: &mut Context<Self>| {
                        button::normal((id, i), label, APP)
                            .tooltip(shell::tip("押すと次に切り替わる"))
                            .on_click(
                                cx.listener(move |v, _, _, cx| v.tweak_animation(slide, i, t, cx)),
                            )
                    };
                let step = |id: &'static str, glyph, name, t: ap::Tweak, cx: &mut Context<Self>| {
                    shell::zoom_button((id, i), glyph, name, APP).on_click(
                        cx.listener(move |v, _, _, cx| v.tweak_animation(slide, i, t, cx)),
                    )
                };
                let delay = shell::stepper(
                    format!("{:.1}秒", f64::from(r.delay_ms) / 1000.0),
                    step(
                        "anim-delay-down",
                        icon::MINUS,
                        "遅れを短く",
                        ap::Tweak::Delay(false),
                        cx,
                    ),
                    step(
                        "anim-delay-up",
                        icon::PLUS,
                        "遅れを長く",
                        ap::Tweak::Delay(true),
                        cx,
                    ),
                );
                let duration = shell::stepper(
                    format!("{:.1}秒", f64::from(r.duration_ms) / 1000.0),
                    step(
                        "anim-len-down",
                        icon::MINUS,
                        "長さを短く",
                        ap::Tweak::Duration(false),
                        cx,
                    ),
                    step(
                        "anim-len-up",
                        icon::PLUS,
                        "長さを長く",
                        ap::Tweak::Duration(true),
                        cx,
                    ),
                );
                let mut order = div().flex().gap(px(4.));
                if r.can_up {
                    order = order.child(
                        shell::icon_button(("anim-up", i), icon::UP, "順番を前へ", false, APP)
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.anim_open = Some(i - 1);
                                v.move_animation(slide, i, true, cx)
                            })),
                    );
                }
                if r.can_down {
                    order = order.child(
                        shell::icon_button(("anim-down", i), icon::DOWN, "順番を後へ", false, APP)
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.anim_open = Some(i + 1);
                                v.move_animation(slide, i, false, cx)
                            })),
                    );
                }
                order = order.child(spacer()).child(
                    shell::icon_button(("anim-delete", i), icon::TRASH, "効果を削除", false, APP)
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.anim_open = None;
                            v.delete_animation(slide, i, cx)
                        })),
                );
                item = item
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.))
                            .child(cycle(
                                "anim-start",
                                format!("開始: {}", r.start),
                                ap::Tweak::Start,
                                cx,
                            ))
                            .child(cycle("anim-kind", r.kind.clone(), ap::Tweak::Kind, cx)),
                    )
                    .child(side::row("遅れ", delay))
                    .child(side::row("長さ", duration))
                    .child(order);
            }
            section = section.child(item);
        }
        let kind = ins::panel_kind(doc.slide(), &doc.selection);
        let Some(id) = shape_id_of(doc.slide(), kind) else {
            return section.child(note(ap::ADD_HINT));
        };
        let list = self.dropdown(Menu::Effect, 240., cx, |_, mut m, cx| {
            for (n, c) in ap::CHOICES.into_iter().enumerate() {
                m = m.child(menu_row(("fx", n), c.label, "").on_click(cx.listener(
                    move |v, _, w, cx| {
                        v.close_menu(w, cx);
                        v.add_animation(slide, id, c, cx);
                    },
                )));
            }
            m
        });
        section.child(
            div().flex().child(menu_anchor(
                button::normal("anim-add", "効果を足す", APP)
                    .on_click(cx.listener(|v, _, w, cx| v.toggle_menu(Menu::Effect, w, cx))),
                list,
            )),
        )
    }
}

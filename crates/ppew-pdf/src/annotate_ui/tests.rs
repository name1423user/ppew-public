use super::*;

fn geom() -> PageGeom {
    PageGeom {
        origin: [0.0, 0.0],
        width: 200.0,
        height: 100.0,
        rotation: 0,
    }
}

fn drag(tool: Tool, a: [f32; 2], b: [f32; 2]) -> Draft {
    let mut d = Draft::begin(Some(tool), Mode::Edit, 0, a).unwrap();
    d.update(b);
    d
}

fn line(x0: f64, x1: f64, base: f64) -> TextLine {
    TextLine {
        turn: 0,
        cells: Vec::new(),
        text: "t".into(),
        x0,
        x1,
        baseline: base,
        font_size: 10.0,
    }
}

#[test]
fn annotate_ui_no_tool_or_reader_does_nothing() {
    assert!(Draft::begin(None, Mode::Edit, 0, [1.0, 1.0]).is_none());
    assert!(Draft::begin(Some(Tool::Square), Mode::Reader, 0, [1.0, 1.0]).is_none());
    assert_eq!(toggle(Some(Tool::Ink), Tool::Ink), None);
    assert_eq!(toggle(None, Tool::Ink), Some(Tool::Ink));
}

#[test]
fn annotate_ui_min_size_boundary() {
    let ok = drag(Tool::Square, [10.0, 10.0], [14.0, 14.0]).finish(&geom(), &[]);
    assert!(ok.is_some());
    assert!(
        drag(Tool::Square, [10.0, 10.0], [13.5, 14.0])
            .finish(&geom(), &[])
            .is_none()
    );
    assert!(
        drag(Tool::Square, [10.0, 10.0], [14.0, 13.5])
            .finish(&geom(), &[])
            .is_none()
    );
    // 線は長さ。
    assert!(
        drag(Tool::Line, [0.0, 0.0], [4.0, 0.0])
            .finish(&geom(), &[])
            .is_some()
    );
    assert!(
        drag(Tool::Arrow, [0.0, 0.0], [3.5, 0.0])
            .finish(&geom(), &[])
            .is_none()
    );
}

#[test]
fn annotate_ui_rect_to_user_flips_y() {
    let c = drag(Tool::Square, [10.0, 20.0], [30.0, 50.0])
        .finish(&geom(), &[])
        .unwrap();
    assert_eq!(c.annotation.rect, [10.0, 50.0, 30.0, 80.0]);
    assert_eq!(c.annotation.kind, AnnotationKind::Square);
    // 逆向きのドラッグでも同じ。
    let c2 = drag(Tool::Square, [30.0, 50.0], [10.0, 20.0])
        .finish(&geom(), &[])
        .unwrap();
    assert_eq!(c2.annotation.rect, c.annotation.rect);
}

#[test]
fn annotate_ui_rotation_and_origin() {
    let mut g = PageGeom {
        origin: [10.0, 20.0],
        width: 200.0,
        height: 100.0,
        rotation: 0,
    };
    assert_eq!(g.point_to_user([0.0, 0.0]), [10.0, 120.0]);
    g.rotation = 90;
    assert_eq!(g.display_size(), (100.0, 200.0));
    assert_eq!(g.point_to_user([0.0, 0.0]), [10.0, 20.0]);
    assert_eq!(g.point_to_user([100.0, 0.0]), [10.0, 120.0]);
    assert_eq!(g.point_to_user([0.0, 200.0]), [210.0, 20.0]);
    g.rotation = 180;
    assert_eq!(g.point_to_user([200.0, 0.0]), [10.0, 20.0]);
    g.rotation = 270;
    assert_eq!(g.point_to_user([100.0, 200.0]), [10.0, 20.0]);
    assert_eq!(g.point_to_user([0.0, 200.0]), [10.0, 120.0]);
    assert_eq!(g.point_to_user([100.0, 0.0]), [210.0, 20.0]);
}

#[test]
fn annotate_ui_drag_outside_page_clamps() {
    let b = PageBox {
        page: 0,
        x: 50.0,
        y: 10.0,
        w: 400.0,
        h: 200.0,
    };
    // 倍率 2、表示 200x100 pt。ページの左上の外・右下の外。
    assert_eq!(
        to_display(&b, (200.0, 100.0), 0.0, 0.0, (0.0, 0.0)),
        [0.0, 0.0]
    );
    assert_eq!(
        to_display(&b, (200.0, 100.0), 0.0, 0.0, (900.0, 900.0)),
        [200.0, 100.0]
    );
    assert_eq!(
        to_display(&b, (200.0, 100.0), 0.0, 20.0, (250.0, 70.0)),
        [100.0, 40.0]
    );
    assert!(box_at(&[b], 0.0, 0.0, (49.0, 20.0)).is_none());
    assert!(box_at(&[b], 0.0, 0.0, (50.0, 10.0)).is_some());
}

#[test]
fn annotate_ui_ink_thinning() {
    let pts = [[0.0, 0.0], [0.5, 0.0], [1.0, 0.0], [1.2, 0.0]];
    let t = thin(&pts, INK_MIN_DIST);
    assert_eq!(t, vec![[0.0, 0.0], [1.0, 0.0], [1.2, 0.0]]);
    let mut d = Draft::begin(Some(Tool::Ink), Mode::Edit, 0, [0.0, 0.0]).unwrap();
    d.update([0.5, 0.0]);
    assert_eq!(d.points.len(), 1);
    d.update([0.75, 0.0]);
    assert_eq!(d.points.len(), 2);
    let c = d.finish(&geom(), &[]).unwrap();
    assert_eq!(c.strokes[0].len(), 2);
    assert_eq!(c.annotation.kind, AnnotationKind::Ink);
    // 点だけ（クリック）は作らない。
    let d = Draft::begin(Some(Tool::Ink), Mode::Edit, 0, [5.0, 5.0]).unwrap();
    assert!(d.finish(&geom(), &[]).is_none());
}

#[test]
fn annotate_ui_markup_uses_text_lines_else_rect() {
    let lines = [line(10.0, 100.0, 20.0), line(10.0, 100.0, 40.0)];
    // 2行にまたがる: 最初の行は左をドラッグの x、最後の行は右をドラッグの x で切る。
    let c = drag(Tool::Marker, [30.0, 15.0], [60.0, 38.0])
        .finish(&geom(), &lines)
        .unwrap();
    assert_eq!(c.quads.len(), 2);
    assert_eq!(c.quads[0][0], 30.0);
    assert_eq!(c.quads[1][2], 60.0);
    assert_eq!(c.annotation.kind, AnnotationKind::Highlight);
    // 行の無い場所は矩形。高さも要る。
    let c = drag(Tool::Underline, [150.0, 60.0], [180.0, 70.0])
        .finish(&geom(), &lines)
        .unwrap();
    assert_eq!(c.quads.len(), 1);
    assert!(
        drag(Tool::StrikeOut, [150.0, 60.0], [180.0, 63.5])
            .finish(&geom(), &lines)
            .is_none()
    );
    // 幅が最小未満は何もしない。
    assert!(
        drag(Tool::Marker, [30.0, 15.0], [33.5, 18.0])
            .finish(&geom(), &lines)
            .is_none()
    );
    assert!(
        drag(Tool::Marker, [30.0, 15.0], [34.0, 18.0])
            .finish(&geom(), &lines)
            .is_some()
    );
}

#[test]
fn annotate_ui_note_stays_inside_page_and_makes_op() {
    let mut d = Draft::begin(Some(Tool::Note), Mode::Edit, 0, [199.0, 99.0]).unwrap();
    d.update([199.0, 99.0]);
    let c = d.finish(&geom(), &[]).unwrap();
    assert_eq!(c.annotation.rect, [176.0, 0.0, 200.0, 24.0]);
    let mut m = ppew_pdfcore::model::Model::empty();
    m.pages
        .push(ppew_pdfcore::model::Page::new(0, 0, 200.0, 100.0).unwrap());
    let mut h = ppew_pdfcore::edit::History::new();
    h.apply(&mut m, c.op()).unwrap();
    assert_eq!(m.annotations.len(), 1);
    assert!(h.undo(&mut m).unwrap());
    assert!(m.annotations.is_empty());
}

#[test]
fn annotate_ui_state_commit_sets_dirty_only_when_created() {
    let mut st = AnnotState::default();
    st.init_pages(&[(200.0, 100.0)]);
    st.tool = Some(Tool::Square);
    st.draft = drag_draft(&st, [10.0, 10.0], [13.0, 30.0]);
    assert!(!st.commit(&geom()));
    assert!(!st.dirty);
    st.draft = drag_draft(&st, [10.0, 10.0], [20.0, 30.0]);
    assert!(st.commit(&geom()));
    assert!(st.dirty && st.draft.is_none());
    assert_eq!(st.model.annotations.len(), 1);
}

fn drag_draft(st: &AnnotState, a: [f32; 2], b: [f32; 2]) -> Option<Draft> {
    let mut d = Draft::begin(st.tool, Mode::Edit, 0, a)?;
    d.update(b);
    Some(d)
}

// ---- PD-M3-2f: 選択・移動・削除・スタイル ----

fn add_square(st: &mut AnnotState, a: [f32; 2], b: [f32; 2]) {
    st.init_pages(&[(200.0, 100.0)]);
    let c = drag(Tool::Square, a, b).finish(&geom(), &[]).unwrap();
    assert!(st.history.apply(&mut st.model, c.op()).is_ok());
}

fn state_with_square() -> AnnotState {
    let mut st = AnnotState::default();
    add_square(&mut st, [10.0, 20.0], [30.0, 50.0]); // 用紙 [10,50,30,80]
    st
}

#[test]
fn annotate_ui_hit_test_boundary_and_topmost() {
    let mut st = state_with_square();
    let g = geom();
    let hit = |st: &AnnotState, p| hit_test(&st.model.annotations, &g, 0, p);
    assert_eq!(hit(&st, [20.0, 30.0]), Some(0));
    // 余白ちょうど（3pt）は当たり、超えると外れ。
    assert_eq!(hit(&st, [33.0, 30.0]), Some(0));
    assert_eq!(hit(&st, [33.5, 30.0]), None);
    assert_eq!(hit(&st, [7.0, 30.0]), Some(0));
    assert_eq!(hit(&st, [6.5, 30.0]), None);
    // 別のページは当たらない。
    assert_eq!(hit_test(&st.model.annotations, &g, 1, [20.0, 30.0]), None);
    // 重なっていたら後に作ったもの。
    let c = drag(Tool::Square, [15.0, 25.0], [25.0, 45.0])
        .finish(&g, &[])
        .unwrap();
    st.history.apply(&mut st.model, c.op()).unwrap();
    assert_eq!(hit(&st, [20.0, 30.0]), Some(1));
}

#[test]
fn annotate_ui_moved_rect_stays_in_page() {
    let g = geom(); // 200x100
    let r = [10.0, 50.0, 30.0, 80.0];
    // 表示で右へ 5・下へ 10 → 用紙は右 5・下 -10。
    assert_eq!(
        moved_rect(&g, r, [0.0, 0.0], [5.0, 10.0]),
        [15.0, 40.0, 35.0, 70.0]
    );
    // 左へ出ようとしたら 0 で止まる（ちょうど 0 まで）。
    assert_eq!(
        moved_rect(&g, r, [0.0, 0.0], [-10.0, 0.0]),
        [0.0, 50.0, 20.0, 80.0]
    );
    assert_eq!(
        moved_rect(&g, r, [0.0, 0.0], [-10.5, 0.0]),
        [0.0, 50.0, 20.0, 80.0]
    );
    // 右・上の端。
    assert_eq!(
        moved_rect(&g, r, [0.0, 0.0], [500.0, -500.0]),
        [180.0, 70.0, 200.0, 100.0]
    );
    // ページより大きい矩形は左下に合わせる。
    assert_eq!(
        moved_rect(&g, [0.0, 0.0, 300.0, 50.0], [0.0, 0.0], [9.0, 0.0]),
        [0.0, 0.0, 300.0, 50.0]
    );
}

#[test]
fn annotate_ui_point_to_display_inverts() {
    for rotation in [0, 90, 180, 270] {
        let g = PageGeom {
            origin: [10.0, 20.0],
            width: 200.0,
            height: 100.0,
            rotation,
        };
        let (dw, dh) = g.display_size();
        let p = [dw * 0.3, dh * 0.7];
        let back = g.point_to_display(g.point_to_user(p));
        assert!((back[0] - p[0]).abs() < 1e-3 && (back[1] - p[1]).abs() < 1e-3);
    }
}

#[test]
fn annotate_ui_stepped_range() {
    assert_eq!(stepped(1.0, 0.5, WIDTH_MIN, WIDTH_MAX), 1.5);
    assert_eq!(stepped(0.5, -0.5, WIDTH_MIN, WIDTH_MAX), WIDTH_MIN);
    assert_eq!(stepped(20.0, 0.5, WIDTH_MIN, WIDTH_MAX), WIDTH_MAX);
    assert_eq!(stepped(1.0, -0.1, OPACITY_MIN, 1.0), 0.9);
    assert_eq!(stepped(0.1, -0.1, OPACITY_MIN, 1.0), OPACITY_MIN);
    assert_eq!(stepped(0.9, 0.1, OPACITY_MIN, 1.0), 1.0);
}

#[test]
fn annotate_ui_select_move_undo() {
    let mut st = state_with_square();
    let g = geom();
    assert!(!st.select_at(Mode::Edit, &g, 0, [150.0, 90.0]));
    assert_eq!(st.selected, None);
    assert!(st.select_at(Mode::Edit, &g, 0, [20.0, 30.0]));
    assert_eq!(st.selected, Some(0));
    // 動かしていない（MIN_MOVE 未満）なら操作にしない。
    st.drag([20.5, 30.0]);
    assert!(!st.drop_move(Mode::Edit, &g));
    assert!(st.select_at(Mode::Edit, &g, 0, [20.0, 30.0]));
    st.drag([25.0, 30.0]);
    assert!(st.drop_move(Mode::Edit, &g));
    assert_eq!(st.model.annotations[0].value.rect, [15.0, 50.0, 35.0, 80.0]);
    assert!(st.undo(Mode::Edit));
    assert_eq!(st.model.annotations[0].value.rect, [10.0, 50.0, 30.0, 80.0]);
    assert!(st.redo(Mode::Edit));
    assert_eq!(st.model.annotations[0].value.rect, [15.0, 50.0, 35.0, 80.0]);
}

#[test]
fn annotate_ui_delete_and_undo_selection() {
    let mut st = state_with_square();
    let g = geom();
    st.select_at(Mode::Edit, &g, 0, [20.0, 30.0]);
    assert!(st.delete_selected(Mode::Edit));
    assert_eq!(st.selected, None);
    assert!(st.model.annotations.is_empty());
    assert!(!st.delete_selected(Mode::Edit));
    assert!(st.undo(Mode::Edit));
    assert_eq!(st.model.annotations.len(), 1);
    // 作成を戻すと選びが外れる。
    st.selected = Some(0);
    assert!(st.undo(Mode::Edit));
    assert_eq!(st.selected, None);
}

#[test]
fn annotate_ui_reader_mode_refuses_edits() {
    let mut st = state_with_square();
    let g = geom();
    assert!(!st.select_at(Mode::Reader, &g, 0, [20.0, 30.0]));
    st.selected = Some(0);
    assert!(!st.delete_selected(Mode::Reader));
    assert!(!st.set_color(Mode::Reader, [0.0, 0.0, 1.0]));
    assert!(!st.nudge_width(Mode::Reader, 0.5));
    assert!(!st.undo(Mode::Reader));
    assert_eq!(st.model.annotations.len(), 1);
}

#[test]
fn annotate_ui_style_ops() {
    let mut st = state_with_square();
    st.dirty = false;
    st.selected = Some(0);
    assert!(st.set_color(Mode::Edit, [0.0, 0.0, 1.0]));
    assert_eq!(st.model.annotations[0].value.color, [0.0, 0.0, 1.0]);
    assert!(st.nudge_width(Mode::Edit, 0.5));
    assert!(st.nudge_opacity(Mode::Edit, -0.1));
    assert_eq!(style_of(&st.model.annotations[0].value), (1.5, 0.9));
    assert!(st.dirty);
    // 下限で止まる（透明度 0.1 の次は動かない値のまま成功する）。
    for _ in 0..20 {
        st.nudge_opacity(Mode::Edit, -0.1);
    }
    assert_eq!(style_of(&st.model.annotations[0].value).1, OPACITY_MIN);
}

fn model_with(pages: &[usize]) -> AnnotState {
    let mut st = AnnotState::default();
    st.init_pages(&[(200.0, 200.0), (200.0, 200.0)]);
    for &p in pages {
        let mut d = Draft::begin(Some(Tool::Square), Mode::Edit, 0, [10.0, 10.0]).unwrap();
        d.page = p;
        d.update([50.0, 50.0]);
        let g = PageGeom {
            origin: [0.0, 0.0],
            width: 200.0,
            height: 200.0,
            rotation: 0,
        };
        st.draft = Some(d);
        assert!(st.commit(&g));
    }
    st
}

#[test]
fn annotate_ui_select_step_cycles_current_page_only() {
    let mut st = model_with(&[0, 1, 0]);
    assert!(!st.select_step(Mode::Reader, 0, true));
    assert!(st.select_step(Mode::Edit, 0, true));
    assert_eq!(st.selected, Some(0));
    assert!(st.select_step(Mode::Edit, 0, true));
    assert_eq!(st.selected, Some(2));
    assert!(st.select_step(Mode::Edit, 0, true));
    assert_eq!(st.selected, Some(0));
    assert!(st.select_step(Mode::Edit, 0, false));
    assert_eq!(st.selected, Some(2));
    // 選びが無いとき、後ろ向きは最後から。
    st.selected = None;
    assert!(st.select_step(Mode::Edit, 0, false));
    assert_eq!(st.selected, Some(2));
    // 注釈の無いページ。
    assert!(!model_with(&[0]).select_step(Mode::Edit, 1, true));
}

#[test]
fn annotate_ui_nudge_moves_by_delta_and_stops_at_page_edge() {
    let g = PageGeom {
        origin: [0.0, 0.0],
        width: 200.0,
        height: 200.0,
        rotation: 0,
    };
    let mut st = model_with(&[0]);
    st.selected = Some(0);
    let before = st.model.annotations[0].value.rect;
    assert!(st.nudge_selected(Mode::Edit, &g, 1.0, 0.0));
    let after = st.model.annotations[0].value.rect;
    assert_eq!(after[0], before[0].min(before[2]) + 1.0);
    // 下向きは PDF の y が減る。
    assert!(st.nudge_selected(Mode::Edit, &g, 0.0, 10.0));
    assert_eq!(st.model.annotations[0].value.rect[1], after[1] - 10.0);
    // 左端を超えては動かない。
    assert!(st.nudge_selected(Mode::Edit, &g, -1000.0, 0.0));
    assert_eq!(st.model.annotations[0].value.rect[0], 0.0);
    assert!(!st.nudge_selected(Mode::Edit, &g, -1000.0, 0.0));
    assert!(!st.nudge_selected(Mode::Saving, &g, 1.0, 0.0));
}

#[test]
fn annotate_ui_text_and_note_wait_for_body() {
    let mut st = AnnotState::default();
    st.init_pages(&[(200.0, 100.0)]);
    let commit = |st: &mut AnnotState, tool| {
        st.tool = Some(tool);
        st.draft = drag_draft(st, [10.0, 10.0], [60.0, 40.0]);
        assert!(st.commit(&geom()));
        assert!(st.pending.is_some() && st.model.annotations.is_empty() && !st.dirty);
    };
    // 空の「文字」は作らない。
    commit(&mut st, Tool::Text);
    assert!(!st.confirm_text(Mode::Edit));
    assert!(st.pending.is_none() && st.model.annotations.is_empty());
    // 閲覧中は適用せず、入力を残す。
    commit(&mut st, Tool::Text);
    st.pending.as_mut().unwrap().input.replace(None, "本文");
    assert!(!st.confirm_text(Mode::Reader));
    assert!(st.pending.is_some());
    assert!(st.confirm_text(Mode::Edit));
    assert_eq!(st.model.annotations[0].value.contents, "本文");
    assert!(st.pending.is_none() && st.dirty);
    // 押しただけでも本文の入力待ちになる。
    st.tool = Some(Tool::Text);
    st.draft = drag_draft(&st, [10.0, 10.0], [10.0, 10.0]);
    assert!(st.commit(&geom()));
    assert!(st.pending.as_ref().is_some_and(|p| p.fit.is_some()));
    st.pending = None;
    // 空の付箋は作る。
    st.saved();
    commit(&mut st, Tool::Note);
    assert!(st.confirm_text(Mode::Edit));
    assert_eq!(st.model.annotations.len(), 1);
}

#[test]
fn annotate_ui_stamp_uses_selected_kind() {
    let mut st = AnnotState::default();
    st.init_pages(&[(200.0, 100.0)]);
    st.tool = Some(Tool::Stamp);
    st.stamp = 6;
    st.draft = drag_draft(&st, [10.0, 10.0], [60.0, 40.0]);
    assert!(st.commit(&geom()));
    let a = &st.model.annotations[0].value;
    assert_eq!(
        (a.stamp.as_str(), a.contents.as_str()),
        ("Confidential", "")
    );
    assert_eq!(title_of(a), "CONFIDENTIAL");
}

#[test]
fn annot_dates_are_japan_time() {
    // 2023-11-14 22:13:20 UTC は日本の 15 日。
    let d = pdf_date(1_700_000_000);
    assert_eq!(d, "D:20231115071320+09'00'");
    assert_eq!(date_label(&d).as_deref(), Some("11月15日"));
    assert_eq!(date_label("D:2023"), None);
    assert_eq!(parse_number("１２．５ pt"), Some(12.5));
    assert_eq!(parse_number("40％"), Some(40.0));
    assert_eq!(parse_number("あ"), None);
}

#[test]
fn annotate_ui_preview_draws_the_drawn_shape_not_a_filled_box() {
    let g = geom();
    let made = |t, a, b| drag(t, a, b).finish(&g, &[]).unwrap().annotation;
    let shape = |t| {
        let a = made(t, [10.0, 10.0], [50.0, 30.0]);
        preview(&a, a.rect, &g).unwrap()
    };
    let filled = |v: &[Prim]| v.iter().any(|p| matches!(p, Prim::Fill(_)));
    for t in [
        Tool::Square,
        Tool::Circle,
        Tool::Line,
        Tool::Arrow,
        Tool::Underline,
        Tool::StrikeOut,
    ] {
        assert!(!filled(&shape(t)), "{t:?}");
    }
    assert!(filled(&shape(Tool::Marker)));
    assert_eq!(
        shape(Tool::Underline),
        [Prim::Stroke(vec![[10.0, 30.0], [50.0, 30.0]])]
    );
    assert_eq!(
        shape(Tool::Line),
        [Prim::Stroke(vec![[10.0, 10.0], [50.0, 30.0]])]
    );
    assert_eq!(shape(Tool::Arrow).len(), 2);
    // 移動中は形ごと動く。
    let a = made(Tool::Line, [10.0, 10.0], [50.0, 30.0]);
    let [l, b, r, t] = a.rect;
    assert_eq!(
        preview(&a, [l + 5.0, b, r + 5.0, t], &g).unwrap(),
        [Prim::Stroke(vec![[15.0, 10.0], [55.0, 30.0]])]
    );
}

#[test]
fn annotate_ui_thick_line_is_hit_along_the_line_only() {
    let mut st = state_with_square();
    let g = geom();
    let a = &mut st.model.annotations[0].value;
    a.kind = AnnotationKind::Line;
    // 太さ 20 の横線。/Rect は矢じりの分だけ上下に大きい。
    a.rect = [0.0, 0.0, 300.0, 260.0];
    a.style = Some(ppew_pdfcore::save::ShapeStyle {
        width: 20.0,
        opacity: 1.0,
        dash: None,
        fill: None,
    });
    a.geometry = Geometry::Line {
        from: [130.0, 130.0],
        to: [170.0, 130.0],
        end: LineEnding::None,
    };
    let hit = |st: &AnnotState, user: [f32; 2]| {
        let p = g.rect_to_display([user[0], user[1], user[0], user[1]]);
        hit_test(&st.model.annotations, &g, 0, [p[0], p[1]])
    };
    assert_eq!(hit(&st, [150.0, 142.0]), Some(0));
    assert_eq!(hit(&st, [150.0, 160.0]), None);
    assert_eq!(hit(&st, [90.0, 130.0]), None);
}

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

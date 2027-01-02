//! 表のセルの当たり判定と枠（M3-T06）。
//!
//! 座標は表の枠の座標（図形の左上が原点、回転・反転の前、単位はポイント）。セルの境界は描画
//! （`Builder::table`）と同じ計算なので、セルの文字は [`table_cell_rect`] の大きさで
//! [`layout_text_box`](super::layout_text_box) に渡し、点から左上を引いて当たり判定すればよい。

use super::caret::TextRect;
use super::{prefix_sums, pt};
use crate::display_list::Point;
use crate::edit::cell_owner;
use crate::model::{Color, Table, TextBody};
use std::borrow::Cow;

/// 点を含むセル（結合されていれば起点の行・列）。表の外なら `None`。
pub fn table_cell_at(table: &Table, at: Point) -> Option<(usize, usize)> {
    let col_x = prefix_sums(table.column_widths.iter().map(|w| pt(*w)));
    let row_y = prefix_sums(table.rows.iter().map(|r| pt(r.height)));
    let index = |edges: &[f32], v: f32| edges.windows(2).position(|w| w[0] <= v && v < w[1]);
    let (r, c) = (index(&row_y, at.y)?, index(&col_x, at.x)?);
    // 結合の決まりを満たさない表（壊れたファイル）でも、覆われていないセルは選べるようにする。
    cell_owner(table, r, c).or_else(|| {
        let cell = table.rows.get(r)?.cells.get(c)?;
        (!cell.merged).then_some((r, c))
    })
}

/// セル（起点）の枠。結合されていれば覆う範囲全体。描画と同じく、表の外へはみ出す span は端で止める。
pub fn table_cell_rect(table: &Table, row: usize, col: usize) -> Option<TextRect> {
    let cell = table.rows.get(row)?.cells.get(col)?;
    let col_x = prefix_sums(table.column_widths.iter().map(|w| pt(*w)));
    let row_y = prefix_sums(table.rows.iter().map(|r| pt(r.height)));
    let edge = |v: &[f32], i: usize| v.get(i).or(v.last()).copied().unwrap_or(0.0);
    let (x0, x1) = (
        edge(&col_x, col),
        edge(&col_x, col + cell.grid_span.max(1) as usize),
    );
    let (y0, y1) = (
        edge(&row_y, row),
        edge(&row_y, row + cell.row_span.max(1) as usize),
    );
    Some(TextRect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

/// 様式の見出しのセルか（`table_text` と塗りで同じ判定を使う）。
fn accented(table: &Table, row: usize, col: usize) -> bool {
    table.style.is_some_and(|s| {
        (table.first_row && row == 0)
            || (s.last_row && row + 1 == table.rows.len())
            || (s.first_col && col == 0)
    })
}

/// 様式で塗る色。セル自身の塗りがあるときは使わない。
pub(crate) fn style_fill(table: &Table, row: usize, col: usize) -> Option<Color> {
    let s = table.style?;
    if accented(table, row, col) {
        return Some(s.accent);
    }
    let body_row = row.saturating_sub(usize::from(table.first_row));
    Some(if table.band_row && body_row % 2 == 0 {
        s.band
    } else {
        s.base
    })
}

/// 画面に出すセルの文字。様式の見出し（1行目など）は、色の指定の無い（黒の）文字を白の太字にする。
// shortcut: 文字に黒を明示していても白になる。困ったら読み込みで「指定なし」を持つ。
pub fn table_text(table: &Table, row: usize, col: usize) -> Option<Cow<'_, TextBody>> {
    let body = &table.rows.get(row)?.cells.get(col)?.text;
    if !accented(table, row, col) {
        return Some(Cow::Borrowed(body));
    }
    let mut body = body.clone();
    for p in &mut body.paragraphs {
        let end = std::iter::once(&mut p.end_props);
        for props in p.runs.iter_mut().map(|r| &mut r.props).chain(end) {
            if props.color == Color::BLACK {
                props.color = Color::rgb(255, 255, 255);
                props.bold = true;
            }
        }
    }
    Some(Cow::Owned(body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display_list::Size;
    use crate::edit::TextPos;
    use crate::layout::{FontSystem, layout_text_box};
    use crate::model::{Emu, Paragraph, Run, TableCell, TableRow, TextBody};

    fn pt_emu(v: i64) -> Emu {
        Emu(v * Emu::PER_POINT)
    }

    fn cell(text: &str) -> TableCell {
        TableCell {
            text: TextBody {
                insets: [pt_emu(7), pt_emu(4), pt_emu(7), pt_emu(4)],
                wrap: true,
                paragraphs: vec![Paragraph {
                    line_spacing: 1.0,
                    runs: vec![Run {
                        text: text.into(),
                        ..Run::default()
                    }],
                    ..Paragraph::default()
                }],
                ..TextBody::default()
            },
            grid_span: 1,
            row_span: 1,
            ..TableCell::default()
        }
    }

    /// 2×2。上の行は横に結合（起点 "結合"）。列幅 100pt・200pt、行の高さ 30pt・40pt。
    fn table() -> Table {
        let mut top = cell("結合");
        top.grid_span = 2;
        Table {
            style: None,
            band_row: false,
            first_row: false,
            column_widths: vec![pt_emu(100), pt_emu(200)],
            column_sources: vec![],
            rows: vec![
                TableRow {
                    height: pt_emu(30),
                    source: None,
                    cells: vec![
                        top,
                        TableCell {
                            merged: true,
                            ..cell("")
                        },
                    ],
                },
                TableRow {
                    height: pt_emu(40),
                    source: None,
                    cells: vec![cell("左"), cell("右下")],
                },
            ],
        }
    }

    #[test]
    fn tab_moves_to_the_next_inch() {
        let mut fonts = FontSystem::new();
        let body = cell("a\tb").text;
        let size = Size {
            width: 400.0,
            height: 40.0,
        };
        let laid = layout_text_box(&mut fonts, &body, size);
        let b = laid.caret(TextPos {
            paragraph: 0,
            offset: 2,
        });
        // 左の余白 7pt + 1インチ
        assert!((b.x - 79.0).abs() < 0.5, "{b:?}");
    }

    #[test]
    fn long_word_breaks_inside_the_cell() {
        let mut fonts = FontSystem::new();
        let body = cell(&"a".repeat(80)).text;
        let size = Size {
            width: 100.0,
            height: 30.0,
        };
        let laid = layout_text_box(&mut fonts, &body, size);
        let end = laid.caret(TextPos {
            paragraph: 0,
            offset: 80,
        });
        assert!(end.x <= 100.0 && end.y > 20.0, "{end:?}");
    }

    #[test]
    fn table_cell_hit_test() {
        let t = table();
        let at = |x, y| table_cell_at(&t, Point { x, y });
        assert_eq!(at(0.0, 0.0), Some((0, 0)));
        assert_eq!(at(250.0, 10.0), Some((0, 0))); // 覆われたセル → 起点
        assert_eq!(at(99.9, 30.0), Some((1, 0)));
        assert_eq!(at(100.0, 69.9), Some((1, 1)));
        assert_eq!(at(300.0, 10.0), None);
        assert_eq!(at(-0.1, 10.0), None);
        assert_eq!(at(10.0, 70.0), None);
        let r = table_cell_rect(&t, 0, 0);
        assert_eq!(
            r,
            Some(TextRect {
                x: 0.0,
                y: 0.0,
                width: 300.0,
                height: 30.0
            })
        );
        assert_eq!(
            table_cell_rect(&t, 1, 1),
            Some(TextRect {
                x: 100.0,
                y: 30.0,
                width: 200.0,
                height: 40.0
            })
        );
        assert_eq!(table_cell_rect(&t, 2, 0), None);
    }

    /// 結合の決まりを満たさない表でも、覆われていないセルは選べ、覆われたセルは選べない。
    #[test]
    fn table_cell_hit_test_broken_table() {
        let mut t = table();
        t.rows[0].cells[0].grid_span = 1; // 起点が無いのに覆われたセルが残る
        t.rows[1].cells.pop(); // 行のセルが足りない
        let at = |x, y| table_cell_at(&t, Point { x, y });
        assert_eq!(at(10.0, 10.0), Some((0, 0)));
        assert_eq!(at(150.0, 10.0), None);
        assert_eq!(at(150.0, 40.0), None);
    }

    #[test]
    fn table_cell_text_uses_text_box_layout() {
        let t = table();
        let mut fonts = FontSystem::bundled_only();
        let Some(r) = table_cell_rect(&t, 1, 1) else {
            panic!("セルの枠が無い");
        };
        let body = &t.rows[1].cells[1].text;
        let lay = layout_text_box(
            &mut fonts,
            body,
            Size {
                width: r.width,
                height: r.height,
            },
        );
        assert_eq!(lay.paragraph_count(), 1);
        let len = "右下".len();
        assert_eq!(lay.paragraph_len(0), len);
        // 表の座標の点 → セルの左上を引いて当たり判定。セルの右端は文字の終わり、左端は頭。
        let local = |x: f32, y: f32| Point {
            x: x - r.x,
            y: y - r.y,
        };
        assert_eq!(
            lay.hit_test(local(r.x + r.width - 1.0, r.y + 10.0)),
            TextPos {
                paragraph: 0,
                offset: len
            }
        );
        assert_eq!(
            lay.hit_test(local(r.x + 1.0, r.y + 10.0)),
            TextPos::default()
        );
        // カーソルは余白の内側で、セルの中に収まる。
        let caret = lay.caret(TextPos {
            paragraph: 0,
            offset: len,
        });
        assert!(caret.x > 7.0 && caret.x < r.width - 7.0, "{caret:?}");
        assert!(
            caret.y >= 4.0 && caret.y + caret.height <= r.height,
            "{caret:?}"
        );
    }
}

//! SH-M5-1m-h: mutants（run 47115660078）の ppew-sml の missed のうち、公開の操作を通して確かめるもの
//! （オートフィル・ピボット・書式・フィルターで隠した行・関数の引数の数）。

use ppew_sml::*;

const LAST_ROW: i32 = 1_048_576;
const LAST_COL: i32 = 16_384;

fn fill(from: CellRange, to: CellRange) -> Edit {
    Edit::AutoFill { sheet: 0, from, to }
}

/// 向きの決まらない形・逆さの元の範囲は断る（何も書かない）。
#[test]
fn mut_autofill_refuses_odd_shapes_and_reversed_ranges() {
    let mut wb = new_workbook().unwrap();
    wb.set_input(0, 2, 2, "1").unwrap();
    let bad = Err("オートフィルの範囲が正しくありません".to_string());
    // 左上へ広げる・下だけ縮めて左へ広げる・右だけ縮めて上へ広げる
    for (from, to) in [
        ((2, 2, 2, 2), (1, 1, 2, 2)),
        ((2, 2, 3, 2), (1, 1, 2, 2)),
        ((2, 2, 2, 3), (1, 1, 2, 2)),
        // 元の範囲の上下が逆
        ((2, 1, 1, 1), (2, 1, 3, 1)),
    ] {
        assert_eq!(wb.apply(fill(from, to)), bad, "{from:?} → {to:?}");
    }
    assert_eq!(wb.cell_input(0, 1, 1), "");
    assert_eq!(wb.cell_input(0, 1, 2), "");
    assert_eq!(wb.cell_input(0, 2, 1), "");
    assert_eq!(wb.cell_input(0, 2, 2), "1");
}

/// 右へ広げる連続は元の右隣から始まり、埋める先の右端まで届く（元のセルは上書きしない）。
#[test]
fn mut_autofill_right_starts_next_to_the_source_and_reaches_the_end() {
    let mut wb = new_workbook().unwrap();
    wb.set_input(0, 1, 1, "1").unwrap();
    wb.set_input(0, 1, 2, "2").unwrap();
    wb.apply(fill((1, 1, 1, 2), (1, 1, 1, 5))).unwrap();
    let got: Vec<String> = (1..=5).map(|c| wb.cell_input(0, 1, c)).collect();
    assert_eq!(got, ["1", "2", "3", "4", "5"]);
}

/// 縮めて消す範囲の上限: ちょうど（2列 x 524,288 行）は消し、1つ超え（17列 x 61,681 行）は断る。
#[test]
fn mut_autofill_shrink_clear_limit_exact_and_one_over() {
    let mut wb = new_workbook().unwrap();
    wb.set_input(0, 3, 1, "x").unwrap();
    let half = LAST_ROW / 2;
    wb.apply(fill((1, 1, half + 1, 2), (1, 1, 1, 2))).unwrap();
    assert_eq!(wb.cell_input(0, 3, 1), "");
    wb.set_input(0, 3, 1, "y").unwrap();
    assert_eq!(17 * 61_681, PASTE_MAX_CELLS + 1);
    let e = wb
        .apply(fill((1, 1, 61_682, 17), (1, 1, 1, 17)))
        .unwrap_err();
    assert!(e.contains("広すぎ"), "{e}");
    assert_eq!(wb.cell_input(0, 3, 1), "y");
}

/// 縦の配置だけを変える書式でも当たり、画面の書式で「中央」と読める。
#[test]
fn mut_format_vertical_center_alone_is_applied() {
    let mut wb = new_workbook().unwrap();
    wb.apply(Edit::SetFormat {
        sheet: 0,
        range: (2, 2, 2, 2),
        change: FormatChange {
            v_align: Some(VAlign::Center),
            ..FormatChange::default()
        },
    })
    .unwrap();
    let f = wb.cell_style(0, 1, 1);
    assert_eq!(
        (f.v_align, f.h_align, f.wrap),
        (VAlign::Center, HAlign::General, false)
    );
}

/// オートフィルターで隠した行は、手で高さを決めた行と同じく広げない行（0 始まり）。
#[test]
fn mut_fixed_rows_include_rows_hidden_by_the_filter() {
    let mut wb = new_workbook().unwrap();
    for (r, v) in [(1, "k"), (2, "a"), (3, "b"), (4, "a"), (5, "c")] {
        wb.set_input(0, r, 1, v).unwrap();
    }
    wb.apply(Edit::SetAutoFilter {
        sheet: 0,
        range: (1, 1, 5, 1),
    })
    .unwrap();
    wb.apply(Edit::SetFilterColumn {
        sheet: 0,
        col: 1,
        cond: Some(FilterCond::Values {
            values: vec!["a".into()],
            blanks: false,
        }),
    })
    .unwrap();
    // 1 始まりの 3・5 行目（b・c）が隠れる
    assert_eq!(wb.fixed_rows(0), vec![2, 4]);
}

/// くり返す引数のまとまりが3つ、前に1つの関数: 1+3k 個だけ通す。
#[test]
fn mut_function_accepts_counts_repeats_after_the_fixed_args() {
    const ARGS: &[ArgInfo] = &[
        ArgInfo {
            name: "a",
            optional: false,
            repeat: false,
        },
        ArgInfo {
            name: "b",
            optional: true,
            repeat: true,
        },
        ArgInfo {
            name: "c",
            optional: true,
            repeat: true,
        },
        ArgInfo {
            name: "d",
            optional: true,
            repeat: true,
        },
    ];
    let f = FunctionInfo {
        name: "X",
        args: ARGS,
    };
    let ok: Vec<usize> = (0..=8).filter(|&k| f.accepts(k)).collect();
    assert_eq!(ok, vec![1, 4, 7]);
}

/// A1:B3（見出し K・V、a=1・b=2）のブック。
fn pivot_book() -> Workbook {
    let mut wb = new_workbook().unwrap();
    for (r, c, v) in [
        (1, 1, "K"),
        (1, 2, "V"),
        (2, 1, "a"),
        (2, 2, "1"),
        (3, 1, "b"),
        (3, 2, "2"),
    ] {
        wb.set_input(0, r, c, v).unwrap();
    }
    wb
}

fn sum_v() -> DataField {
    DataField {
        name: "合計 / V".into(),
        field: 1,
        subtotal: Subtotal::Sum,
    }
}

/// 行=K・値=V の合計（`pages` があれば行は無しでフィルターに K）を `dest` に作る。
fn add_pivot(source_sheet: u32, dest: PivotDest, pages: Vec<PageField>) -> Edit {
    Edit::AddPivot {
        source_sheet,
        source: (1, 1, 3, 2),
        dest,
        rows: if pages.is_empty() {
            vec![AxisField::Field(0)]
        } else {
            vec![]
        },
        cols: vec![],
        pages,
        data: vec![sum_v()],
    }
}

fn at(row: i32, col: i32) -> PivotDest {
    PivotDest::Cell { sheet: 0, row, col }
}

/// シートの下端・右端にちょうど収まる表は置け、1つはみ出す表は断る。
#[test]
fn mut_pivot_edge_exact_and_one_over() {
    let mut wb = pivot_book();
    wb.apply(add_pivot(0, at(5, 5), vec![])).unwrap();
    let (t, l, b, r) = wb.pivots(0)[0].location;
    let (h, w) = (b - t + 1, r - l + 1);
    assert!(h >= 2 && w >= 2, "{:?}", (h, w));
    wb.undo().unwrap();
    assert!(wb.pivots(0).is_empty());
    let edge = Err("ピボットテーブルがシートの端を超えるため置けません".to_string());
    assert_eq!(
        wb.apply(add_pivot(0, at(LAST_ROW - h + 2, 5), vec![])),
        edge
    );
    assert_eq!(
        wb.apply(add_pivot(0, at(5, LAST_COL - w + 2), vec![])),
        edge
    );
    wb.apply(add_pivot(0, at(LAST_ROW - h + 1, 5), vec![]))
        .unwrap();
    assert_eq!(
        wb.pivots(0)[0].location,
        (LAST_ROW - h + 1, 5, LAST_ROW, 4 + w)
    );
    wb.apply(add_pivot(0, at(5, LAST_COL - w + 1), vec![]))
        .unwrap();
    assert_eq!(
        wb.pivots(0)[1].location,
        (5, LAST_COL - w + 1, 4 + h, LAST_COL)
    );
}

/// フィルター1つは表の2つ上の行に置く: 表が3行目からなら置け、2行目からは断る。
#[test]
fn mut_pivot_filter_needs_a_row_above() {
    let mut wb = pivot_book();
    let pages = || {
        vec![PageField {
            field: 0,
            item: None,
        }]
    };
    assert_eq!(
        wb.apply(add_pivot(0, at(2, 5), pages())),
        Err(
            "フィルターを置く場所がありません。ピボットテーブルの上に行を空けてください"
                .to_string()
        )
    );
    wb.apply(add_pivot(0, at(3, 5), pages())).unwrap();
    assert_eq!(wb.pivots(0)[0].location.0, 3);
    assert_eq!(wb.value(0, 1, 5), Value::Text("K".into()));
    assert_eq!(wb.value(0, 1, 6), Value::Text("(すべて)".into()));
}

/// 新しいシートを元のデータのシートより後ろに足しても、元のシートの番号は変わらない。
#[test]
fn mut_pivot_new_sheet_after_the_source_reads_the_same_sheet() {
    let mut wb = new_workbook().unwrap();
    wb.apply(Edit::AddSheet {
        at: 1,
        name: Some("S2".into()),
    })
    .unwrap();
    for (r, c, v) in [
        (1, 1, "K"),
        (1, 2, "V"),
        (2, 1, "a"),
        (2, 2, "1"),
        (3, 1, "b"),
        (3, 2, "2"),
    ] {
        wb.set_input(1, r, c, v).unwrap();
    }
    wb.apply(add_pivot(
        1,
        PivotDest::NewSheet { at: 2, name: None },
        vec![],
    ))
    .unwrap();
    let src = CacheSource::Range {
        sheet: "S2".into(),
        range: "A1:B3".into(),
    };
    assert_eq!(wb.pivots(2)[0].cache.source, src);
}

/// 元のデータの大きさの上限（レコード数 x 列数 ≤ 1,000 万）: ちょうどは大きさで断らず（見出しが空で断る）、
/// 1つ超えは大きすぎで断る。行・列とも 2 から始めて、引き算と足し算の取り違えも捕まえる。
#[test]
fn mut_pivot_source_size_exact_and_one_over() {
    let mut wb = new_workbook().unwrap();
    let add = |source| Edit::AddPivot {
        source_sheet: 0,
        source,
        dest: PivotDest::NewSheet { at: 0, name: None },
        rows: vec![],
        cols: vec![],
        pages: vec![],
        data: vec![],
    };
    // B2:K1000002 は 10 列 x 1,000,000 件
    let e = wb.apply(add((2, 2, 1_000_002, 11))).unwrap_err();
    assert!(e.contains("フィールド名が正しくありません"), "{e}");
    // B2:L909093 は 11 列 x 909,091 件 = 10,000,001
    assert_eq!(
        wb.apply(add((2, 2, 909_093, 12))),
        Err("元のデータが大きすぎるため作成できません".to_string())
    );
    assert_eq!(wb.sheet_names().len(), 1);
}

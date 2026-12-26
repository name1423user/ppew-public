//! SH-M5-4c・4c2: 最終行・最終列に届かない広い範囲の書式（A1:Z<n>）。4c2 からセルを作らずに
//! 「範囲の書式」（長方形）で持つ。同じ操作を、長方形で持つブックと今までどおりセルを作るブック
//! （`set_wide_min_cells(i64::MAX)`）に当てて、読み出し・保存して開き直した結果が同じかを確かめる。
//! 速さは `PPEW_WIDE_ROWS=100000 cargo test -p ppew-sml --release --test wide_format -- --ignored --nocapture`。
#![allow(clippy::disallowed_methods)]
use std::time::Instant;

use ppew_sml::*;

fn fixture() -> Vec<u8> {
    std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/5000rows.xlsx"
    ))
    .unwrap()
}

/// A1:Z`rows` を太字にして保存し、開き直す。各段の時間を出す。
fn bold_and_save(rows: i32) -> Workbook {
    let orig = fixture();
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    let cells_before = wb.non_empty_cells(0).count();
    // 計測用: PPEW_WIDE_OLD=1 で前のやり方（セルを作る）、PPEW_WIDE_STOP=apply|save でそこまで
    let old = std::env::var_os("PPEW_WIDE_OLD").is_some();
    let stop = std::env::var("PPEW_WIDE_STOP").unwrap_or_default();
    if old {
        wb.set_wide_min_cells(i64::MAX);
    }
    let t = Instant::now();
    let a = wb
        .apply(Edit::SetFormat {
            sheet: 0,
            range: (1, 1, rows, 26),
            change: FormatChange {
                bold: Some(true),
                ..Default::default()
            },
        })
        .unwrap();
    let applied = t.elapsed();
    let uniq: std::collections::HashSet<_> = a.cells.iter().collect();
    assert_eq!(uniq.len(), a.cells.len());
    if stop == "apply" {
        println!("A1:Z{rows} 太字: apply {applied:?}");
        return wb;
    }
    if !old {
        // セルを作らない: 変わったセルは元からあるセル（5000rows.xlsx は A〜J の 5000 行）だけ
        assert_eq!(a.cells.len(), rows.min(5000) as usize * 10);
        assert_eq!(wb.non_empty_cells(0).count(), cells_before);
    }
    let t = Instant::now();
    let out = save_xlsx_preserving(&orig, &wb).unwrap();
    let saved = t.elapsed();
    if stop == "save" {
        println!("A1:Z{rows} 太字: apply {applied:?}、保存 {saved:?}");
        return wb;
    }
    // 外部のツール（openpyxl）で確かめる用に書き出す
    if let Some(p) = std::env::var_os("PPEW_WIDE_OUT") {
        std::fs::write(p, &out).unwrap();
    }
    let t = Instant::now();
    let again = open_xlsx_bytes(&out).unwrap();
    println!(
        "A1:Z{rows} 太字: apply {:?}、保存 {:?}（{} KB）、開き直す {:?}",
        applied,
        saved,
        out.len() / 1024,
        t.elapsed()
    );
    again
}

fn check(wb: &Workbook, rows: i32) {
    let r = rows as u32;
    for (row, col) in [(0, 0), (0, 25), (r / 2, 13), (r - 1, 0), (r - 1, 25)] {
        assert!(wb.cell_style(0, row, col).bold, "({row}, {col})");
    }
    assert!(!wb.cell_style(0, r, 0).bold, "範囲の下");
    assert!(!wb.cell_style(0, 0, 26).bold, "範囲の右");
    // 中身は残る（5000rows.xlsx の F1）
    assert_eq!(wb.cell_input(0, 1, 6), "=A1+B1");
}

#[test]
fn wide_bold_range_saves_and_reopens() {
    let wb = bold_and_save(6000);
    check(&wb, 6000);
}

#[test]
#[ignore]
fn wide_bold_range_perf() {
    let rows = std::env::var("PPEW_WIDE_ROWS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100_000);
    let wb = bold_and_save(rows);
    if std::env::var_os("PPEW_WIDE_STOP").is_none() {
        check(&wb, rows);
    }
}

// ---- 長方形で持つブックと、セルを作るブックを比べる ----

/// 長方形で持つ範囲のセルの数の下限（試験では小さくして、狭い範囲で両方の道を通す）。
const MIN: i64 = 100;

fn pair() -> (Vec<u8>, Workbook, Workbook) {
    let orig = fixture();
    let mut cells = open_xlsx_bytes(&orig).unwrap();
    cells.set_wide_min_cells(i64::MAX);
    let mut wide = open_xlsx_bytes(&orig).unwrap();
    wide.set_wide_min_cells(MIN);
    (orig, cells, wide)
}

/// 比べる範囲（0 始まり）: 行 0〜539、列 0〜19。
fn same(cells: &Workbook, wide: &Workbook, what: &str) {
    assert_eq!(cells.sheet_names(), wide.sheet_names(), "{what}");
    for sheet in 0..cells.sheet_names().len() as u32 {
        assert_eq!(
            cells.sheet_dims(sheet),
            wide.sheet_dims(sheet),
            "{what}: 使用範囲 {sheet}"
        );
        assert_eq!(
            cells.styled_cells(sheet),
            wide.styled_cells(sheet),
            "{what}: 塗り・罫線だけのセル {sheet}"
        );
        assert_eq!(cells.merges(sheet), wide.merges(sheet), "{what}");
        for r in 0..540u32 {
            for c in 0..20u32 {
                let (a, b) = (cells.cell_style(sheet, r, c), wide.cell_style(sheet, r, c));
                assert_eq!(a, b, "{what}: 書式 {sheet} ({r}, {c})");
                let (ri, ci) = (r as i32 + 1, c as i32 + 1);
                assert_eq!(
                    cells.cell_text(sheet, ri, ci),
                    wide.cell_text(sheet, ri, ci),
                    "{what}: 表示 {sheet} ({r}, {c})"
                );
            }
        }
    }
    assert_eq!(
        cells.edited_rows(),
        wide.edited_rows(),
        "{what}: 編集した行"
    );
}

/// 両方を保存して開き直し、同じか。長方形で持つ側の保存も返す。
fn same_saved(orig: &[u8], cells: &Workbook, wide: &Workbook, what: &str) -> Vec<u8> {
    let a = save_xlsx_preserving(orig, cells).unwrap();
    let b = save_xlsx_preserving(orig, wide).unwrap();
    let (ra, rb) = (open_xlsx_bytes(&a).unwrap(), open_xlsx_bytes(&b).unwrap());
    same(&ra, &rb, &format!("{what}（保存して開き直す）"));
    b
}

fn apply_both(cells: &mut Workbook, wide: &mut Workbook, e: Edit) {
    let a = cells.apply(e.clone());
    let b = wide.apply(e.clone());
    assert_eq!(a.is_ok(), b.is_ok(), "{e:?}: {a:?} / {b:?}");
    same(cells, wide, &format!("{e:?}"));
}

fn fmt(sheet: u32, range: CellRange, change: FormatChange) -> Edit {
    Edit::SetFormat {
        sheet,
        range,
        change,
    }
}

fn boxed() -> FormatChange {
    FormatChange {
        bold: Some(true),
        fill: Some(Some(0xFFEE00)),
        border: Some(BorderChange {
            target: BorderTarget::Outline,
            line: Some((LineStyle::Thin, 0x112233)),
        }),
        ..Default::default()
    }
}

fn italic() -> FormatChange {
    FormatChange {
        italic: Some(true),
        num_fmt: Some(NUM_FMT_PERCENT.to_string()),
        ..Default::default()
    }
}

/// 長方形の上に、いろいろな操作を当てる（全部の後で元に戻す・やり直すも比べる）。
fn edits() -> Vec<Edit> {
    let input = |row, col, text: &str| Edit::SetInput {
        sheet: 0,
        row,
        col,
        text: text.to_string(),
    };
    vec![
        // 長方形で持つ（B2:N300。A〜J はセルがあり、K〜N は無い）
        fmt(0, (2, 2, 300, 14), boxed()),
        // 重なる広い範囲（前の長方形を切って書式を重ねる）
        fmt(0, (100, 5, 500, 16), italic()),
        // 文字の大きさ・折り返し（空のセルでも行の高さに効く）
        fmt(
            0,
            (310, 3, 400, 12),
            FormatChange {
                size: Some(18),
                wrap: Some(true),
                ..Default::default()
            },
        ),
        // 長方形の中に入力（数値の書式を引き継ぐ）・消す・数式
        input(10, 12, "0.5"),
        input(11, 12, "=L10*2"),
        Edit::SetInputs {
            sheet: 0,
            cells: vec![(12, 12, "x".into()), (10, 12, String::new())],
        },
        // 狭い範囲の書式（長方形をセルにしてから）
        fmt(
            0,
            (20, 11, 22, 13),
            FormatChange {
                size: Some(20),
                ..Default::default()
            },
        ),
        // 列全体・行全体の書式（長方形の書式も変える）
        fmt(
            0,
            (1, 13, 1_048_576, 13),
            FormatChange {
                underline: Some(true),
                ..Default::default()
            },
        ),
        fmt(
            0,
            (50, 1, 50, 16_384),
            FormatChange {
                fill: Some(Some(0x00AA00)),
                ..Default::default()
            },
        ),
        // 貼り付け（コピー・切り取り）・オートフィル・並べ替え・結合
        Edit::Paste {
            from_sheet: 0,
            from: (290, 11, 302, 14),
            sheet: 0,
            to: (520, 1, 520, 1),
            kind: PasteKind::All,
            cut: false,
        },
        Edit::Paste {
            from_sheet: 0,
            from: (30, 12, 31, 13),
            sheet: 0,
            to: (510, 14, 510, 14),
            kind: PasteKind::All,
            cut: true,
        },
        Edit::AutoFill {
            sheet: 0,
            from: (40, 11, 41, 12),
            to: (40, 11, 45, 12),
        },
        input(65, 12, "z"),
        Edit::Sort {
            sheet: 0,
            range: (60, 10, 70, 14),
            keys: vec![SortKey {
                col: 10,
                descending: true,
            }],
            header: false,
        },
        Edit::Merge {
            sheet: 0,
            range: (80, 12, 81, 13),
        },
        // 行・列の挿入削除（長方形を動かす・切る）
        Edit::InsertRows {
            sheet: 0,
            at: 150,
            count: 3,
        },
        Edit::DeleteRows {
            sheet: 0,
            at: 298,
            count: 10,
        },
        Edit::InsertColumns {
            sheet: 0,
            at: 12,
            count: 2,
        },
        Edit::DeleteColumns {
            sheet: 0,
            at: 2,
            count: 1,
        },
        // シートの並びが変わる（長方形のシート番号を付け直す）
        Edit::AddSheet {
            at: 0,
            name: Some("前".into()),
        },
        fmt(1, (5, 5, 200, 9), boxed()),
        Edit::MoveSheet { sheet: 0, to: 1 },
        // 動的配列のこぼれ（長方形のシートでは長方形をセルにしてやり直す）
        Edit::SetInput {
            sheet: 0,
            row: 200,
            col: 12,
            text: "=SEQUENCE(4)".into(),
        },
    ]
}

#[test]
fn wide_format_matches_cell_by_cell_through_edits_undo_redo_and_save() {
    let (orig, mut cells, mut wide) = pair();
    let base = save_xlsx_preserving(&orig, &wide).unwrap();
    let list = edits();
    let n = |wb: &Workbook| {
        (0..wb.sheet_names().len() as u32)
            .map(|s| wb.non_empty_cells(s).count())
            .sum::<usize>()
    };
    let (last, rest) = list.split_last().unwrap();
    for e in rest {
        apply_both(&mut cells, &mut wide, e.clone());
        // 保存は行・列の挿入削除の後で比べる（挿入削除とシートの操作は一緒に保存できない）
        if matches!(e, Edit::DeleteColumns { .. }) {
            same_saved(&orig, &cells, &wide, &format!("{e:?}"));
        }
    }
    // 長方形で持つ側は、セルにした所（入力・貼り付けなど）のほかはセルを作っていない
    assert!(n(&wide) + 2_000 < n(&cells), "{} / {}", n(&wide), n(&cells));
    // こぼれたら長方形をセルにしてやり直す
    apply_both(&mut cells, &mut wide, last.clone());
    assert_eq!(n(&wide), n(&cells));
    // 動的配列は保存を断る（SH-M5-1 の決め）ので、こぼれの前までを保存で比べる
    cells.undo().unwrap();
    wide.undo().unwrap();
    same(&cells, &wide, "こぼれを戻す");
    let fresh = |wb: &Workbook| open_bytes(&save_xlsx_new(wb).unwrap()).unwrap();
    same(&fresh(&cells), &fresh(&wide), "新しい .xlsx");
    // 1歩ずつ元に戻して比べる
    for i in (0..list.len() - 1).rev() {
        let a = cells.undo().unwrap();
        let b = wide.undo().unwrap();
        assert_eq!(a.is_some(), b.is_some());
        same(&cells, &wide, &format!("元に戻す {i}: {:?}", list[i]));
    }
    // 全部戻すと、保存は開いた時と同じバイト列
    assert_eq!(save_xlsx_preserving(&orig, &wide).unwrap(), base);
    assert_eq!(save_xlsx_preserving(&orig, &cells).unwrap(), base);
    // やり直す（最後の形で比べる）
    for e in &list {
        let a = cells.redo().unwrap();
        let b = wide.redo().unwrap();
        assert_eq!(a.map(|a| a.structure), b.map(|b| b.structure), "{e:?}");
    }
    same(&cells, &wide, "全部やり直す");
}

/// 下限ちょうどは長方形、1つ少ないとセルを作る。
#[test]
fn wide_format_threshold_exact_and_one_below() {
    let orig = fixture();
    // K1:T10 は 100 セル（どれも元はセルが無い）
    for (min, created) in [(100, 0), (101, 100)] {
        let mut wb = open_xlsx_bytes(&orig).unwrap();
        wb.set_wide_min_cells(min);
        let before = wb.non_empty_cells(0).count();
        let a = wb.apply(fmt(0, (1, 11, 10, 20), boxed())).unwrap();
        assert_eq!(a.cells.len(), created, "下限 {min}");
        assert_eq!(wb.non_empty_cells(0).count(), before + created);
        assert!(wb.cell_style(0, 9, 19).bold);
        assert!(!wb.cell_style(0, 10, 19).bold);
        // 外枠: 右下の角は下と右、内側は罫線なし
        let f = wb.cell_style(0, 9, 19);
        assert!(f.bottom.is_some() && f.right.is_some() && f.top.is_none());
        assert!(wb.cell_style(0, 4, 14).bottom.is_none());
        assert_eq!(wb.cell_style(0, 4, 14).fill, Some(0xFFEE00));
    }
}

/// 保存の XML: 長方形の所に、空のセル（書式番号だけ）が書かれる。
#[test]
fn wide_format_writes_empty_styled_cells() {
    let orig = fixture();
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    wb.set_wide_min_cells(MIN);
    wb.apply(fmt(0, (5001, 1, 5010, 12), boxed())).unwrap();
    assert_eq!(wb.sheet_dims(0), (5010, 12));
    let out = save_xlsx_preserving(&orig, &wb).unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(out)).unwrap();
    let mut xml = String::new();
    std::io::Read::read_to_string(
        &mut z.by_name("xl/worksheets/sheet1.xml").unwrap(),
        &mut xml,
    )
    .unwrap();
    let row = |n: i32| {
        let start = xml.find(&format!("<row r=\"{n}\"")).unwrap();
        let end = start + xml[start..].find("</row>").unwrap();
        xml[start..end].to_string()
    };
    let r = row(5005);
    assert_eq!(r.matches("<c ").count(), 12, "{r}");
    assert!(r.contains("<c r=\"A5005\" s=\"") && r.contains("<c r=\"L5005\" s=\""));
    assert!(!r.contains("<v>"), "中身は書かない: {r}");
    assert!(!xml.contains("<row r=\"5011\""));
    // 元からあった行（5000 行目）は触らない
    assert!(!row(5000).contains(" s=\""));
}

/// 条件付き書式の差分は、長方形の書式を元に数える（セルを作るやり方と同じ）。
#[test]
fn wide_format_conditional_format_diff_matches() {
    let (_orig, mut cells, mut wide) = pair();
    apply_both(&mut cells, &mut wide, fmt(0, (1, 11, 10, 20), boxed()));
    let rule = |formula: &str, italic| CfRuleSpec::Formula {
        formula: formula.to_string(),
        style: CfStyle {
            fill: None,
            text_color: Some(0xFF0000),
            bold: None,
            italic,
            underline: None,
        },
    };
    for (formula, italic) in [("TRUE", Some(true)), ("FALSE", None)] {
        apply_both(
            &mut cells,
            &mut wide,
            Edit::AddCondFormat {
                sheet: 0,
                ranges: vec![(1, 9, 12, 22)],
                rule: rule(formula, italic),
            },
        );
    }
    for r in 0..13 {
        for c in 7..23 {
            let (a, b) = (
                cells.conditional_format(0, r, c),
                wide.conditional_format(0, r, c),
            );
            assert_eq!(a, b, "({r}, {c})");
        }
    }
    // 長方形の中（L5）: 太字は長方形の書式のまま、条件付き書式は文字色と斜体だけ
    let d = wide.conditional_format(0, 4, 11).unwrap();
    assert_eq!(
        (d.text_color, d.italic, d.bold),
        (Some(0xFF0000), Some(true), None)
    );
    assert!(wide.cell_style(0, 4, 11).bold);
}

/// 長方形の数の上限: ちょうど（4096）は長方形、1つ超え（4097）は今までどおりセルを作る。
#[test]
fn wide_format_rect_cap_exact_and_one_over() {
    // B1:B5000（罫線を変えないので端では切らない）を、行の書式のある行で切る。離れた行の書式
    // 1 本ごとに +2（その行と次の行で切る）、最後の 5000 行目は +1。2, 4, 6, …, 4094 行目で 4095 片
    let base: Vec<i32> = std::iter::once(2).chain((4..=4094).step_by(2)).collect();
    for (extra, rects) in [(5000, 4096usize), (4998, 4097)] {
        let book = || {
            let mut wb = new_workbook().unwrap();
            wb.set_wide_min_cells(100);
            for &r in base.iter().chain([&extra]) {
                wb.apply(fmt(0, (r, 1, r, 16_384), boxed())).unwrap();
            }
            wb
        };
        let (mut wide, mut cells) = (book(), book());
        cells.set_wide_min_cells(i64::MAX);
        let a = wide.apply(fmt(0, (1, 2, 5000, 2), italic())).unwrap();
        cells.apply(fmt(0, (1, 2, 5000, 2), italic())).unwrap();
        let made = wide.non_empty_cells(0).count();
        if rects <= 4096 {
            assert_eq!((made, a.cells.len()), (0, 0), "{rects}");
            assert_eq!(wide.range_formats(0).len(), rects);
        } else {
            assert_eq!((made, a.cells.len()), (5000, 5000), "{rects}");
            assert!(wide.range_formats(0).is_empty());
        }
        for r in [0u32, 1, 2, 3, 4093, 4094, 4997, 4998, 4999, 5000] {
            for c in 0..3 {
                assert_eq!(
                    wide.cell_style(0, r, c),
                    cells.cell_style(0, r, c),
                    "({r}, {c})"
                );
            }
        }
    }
}

/// 範囲の書式の一覧（画面が空のセルの文字の大きさで行を広げる用）。
#[test]
fn wide_format_range_formats_lists_rects() {
    let orig = fixture();
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    wb.set_wide_min_cells(MIN);
    assert!(wb.range_formats(0).is_empty());
    wb.apply(fmt(
        0,
        (5001, 2, 5100, 4),
        FormatChange {
            size: Some(20),
            ..Default::default()
        },
    ))
    .unwrap();
    let list = wb.range_formats(0);
    assert_eq!(list.len(), 1);
    let (r0, c0, r1, c1, f) = &list[0];
    assert_eq!((*r0, *c0, *r1, *c1, f.size), (5000, 1, 5099, 3, 20.0));
    wb.undo().unwrap();
    assert!(wb.range_formats(0).is_empty());
}

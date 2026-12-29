//! SH-M3-7a（PLAN sheets M3-T05、AC-014）: オートフィル（フィルハンドル）と ⌘D・⌘R。
use ppew_sml::*;

const LAST_ROW: i32 = 1_048_576;

fn read(name: &str) -> Vec<u8> {
    let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(p).unwrap()
}

/// 見本に空のシート「S」を足したブックと、S の番号。
fn book() -> (Workbook, u32) {
    let mut wb = open_xlsx_bytes(&read("preserve_parts.xlsx")).unwrap();
    let n = wb.sheet_names().len() as u32;
    wb.apply(Edit::AddSheet {
        at: n,
        name: Some("S".into()),
    })
    .unwrap();
    (wb, n)
}

fn set(wb: &mut Workbook, s: u32, r: i32, c: i32, t: &str) {
    wb.set_input(s, r, c, t).unwrap();
}

fn fill(s: u32, from: CellRange, to: CellRange) -> Edit {
    Edit::AutoFill { sheet: s, from, to }
}

/// 列 `c` の行 `r0..=r1` の入力。
fn col(wb: &Workbook, s: u32, c: i32, r0: i32, r1: i32) -> Vec<String> {
    (r0..=r1).map(|r| wb.cell_input(s, r, c)).collect()
}

fn row(wb: &Workbook, s: u32, r: i32, c0: i32, c1: i32) -> Vec<String> {
    (c0..=c1).map(|c| wb.cell_input(s, r, c)).collect()
}

/// セルの書式（1 始まり）。
fn style(wb: &Workbook, s: u32, r: i32, c: i32) -> CellFmt {
    wb.cell_style(s, (r - 1) as u32, (c - 1) as u32)
}

fn num(wb: &Workbook, s: u32, r: i32, c: i32) -> f64 {
    match wb.value(s, r, c) {
        Value::Number(n) => n,
        v => panic!("({r},{c}) は数値でない: {v:?}"),
    }
}

#[test]
fn autofill_numbers_two_step_and_one_copies() {
    let (mut wb, s) = book();
    // AC-014「1, 2」
    set(&mut wb, s, 1, 1, "1");
    set(&mut wb, s, 2, 1, "2");
    wb.apply(fill(s, (1, 1, 2, 1), (1, 1, 6, 1))).unwrap();
    assert_eq!(col(&wb, s, 1, 1, 6), ["1", "2", "3", "4", "5", "6"]);
    // 1セルの数値は写すだけ
    set(&mut wb, s, 1, 2, "7");
    wb.apply(fill(s, (1, 2, 1, 2), (1, 2, 3, 2))).unwrap();
    assert_eq!(col(&wb, s, 2, 1, 3), ["7", "7", "7"]);
    // 等差でない3つは最小二乗の直線（Excel の線形の連続）: 1, 3, 4 → 5.66…, 7.16…
    set(&mut wb, s, 1, 3, "1");
    set(&mut wb, s, 2, 3, "3");
    set(&mut wb, s, 3, 3, "4");
    wb.apply(fill(s, (1, 3, 3, 3), (1, 3, 5, 3))).unwrap();
    assert!((num(&wb, s, 4, 3) - 17.0 / 3.0).abs() < 1e-12);
    assert!((num(&wb, s, 5, 3) - 43.0 / 6.0).abs() < 1e-12);
    // 小数の誤差を残さない
    set(&mut wb, s, 1, 4, "0.1");
    set(&mut wb, s, 2, 4, "0.2");
    wb.apply(fill(s, (1, 4, 2, 4), (1, 4, 4, 4))).unwrap();
    assert_eq!(num(&wb, s, 3, 4), 0.3);
    assert_eq!(num(&wb, s, 4, 4), 0.4);
}

#[test]
fn autofill_up_and_left_go_backwards() {
    let (mut wb, s) = book();
    set(&mut wb, s, 5, 1, "1");
    set(&mut wb, s, 6, 1, "2");
    wb.apply(fill(s, (5, 1, 6, 1), (2, 1, 6, 1))).unwrap();
    assert_eq!(col(&wb, s, 1, 2, 6), ["-2", "-1", "0", "1", "2"]);
    set(&mut wb, s, 10, 5, "Item 5");
    set(&mut wb, s, 10, 6, "Item 6");
    wb.apply(fill(s, (10, 5, 10, 6), (10, 2, 10, 6))).unwrap();
    assert_eq!(
        row(&wb, s, 10, 2, 6),
        ["Item 2", "Item 3", "Item 4", "Item 5", "Item 6"]
    );
    // 上へ広げるときの繰り返しは元の下端から（a, b を上へ → b, a の順に上がる）
    set(&mut wb, s, 20, 8, "a");
    set(&mut wb, s, 21, 8, "b");
    wb.apply(fill(s, (20, 8, 21, 8), (17, 8, 21, 8))).unwrap();
    assert_eq!(col(&wb, s, 8, 17, 21), ["b", "a", "b", "a", "b"]);
}

#[test]
fn autofill_one_cell_up_and_left_go_backwards() {
    let (mut wb, s) = book();
    // AC-014 の4例を1セル（「1, 2」は2セル）から上・左へ。1つ前へ戻る
    set(&mut wb, s, 5, 1, "月");
    wb.apply(fill(s, (5, 1, 5, 1), (3, 1, 5, 1))).unwrap();
    assert_eq!(col(&wb, s, 1, 3, 5), ["土", "日", "月"]);
    set(&mut wb, s, 10, 5, "月");
    wb.apply(fill(s, (10, 5, 10, 5), (10, 3, 10, 5))).unwrap();
    assert_eq!(row(&wb, s, 10, 3, 5), ["土", "日", "月"]);

    wb.apply(Edit::SetFormat {
        sheet: s,
        range: (5, 2, 5, 2),
        change: FormatChange {
            num_fmt: Some("yyyy/m/d".into()),
            ..Default::default()
        },
    })
    .unwrap();
    set(&mut wb, s, 5, 2, "46023"); // 2026/1/1
    wb.apply(fill(s, (5, 2, 5, 2), (3, 2, 5, 2))).unwrap();
    let up: Vec<f64> = (3..=5).map(|r| num(&wb, s, r, 2)).collect();
    assert_eq!(up, [46021.0, 46022.0, 46023.0]);
    assert_eq!(
        col(&wb, s, 2, 3, 5),
        ["2025/12/30", "2025/12/31", "2026/1/1"]
    );
    assert_eq!(style(&wb, s, 3, 2).num_fmt, "yyyy/m/d");
    wb.apply(Edit::SetFormat {
        sheet: s,
        range: (12, 5, 12, 5),
        change: FormatChange {
            num_fmt: Some("yyyy/m/d".into()),
            ..Default::default()
        },
    })
    .unwrap();
    set(&mut wb, s, 12, 5, "46023");
    wb.apply(fill(s, (12, 5, 12, 5), (12, 3, 12, 5))).unwrap();
    let left: Vec<f64> = (3..=5).map(|c| num(&wb, s, 12, c)).collect();
    assert_eq!(left, [46021.0, 46022.0, 46023.0]);

    // 「1, 2」（2セル）を左へ
    set(&mut wb, s, 14, 5, "1");
    set(&mut wb, s, 14, 6, "2");
    wb.apply(fill(s, (14, 5, 14, 6), (14, 2, 14, 6))).unwrap();
    assert_eq!(row(&wb, s, 14, 2, 6), ["-2", "-1", "0", "1", "2"]);

    // 数式: 上・左へ参照がずれる
    set(&mut wb, s, 20, 4, "=C20+$A$1");
    wb.apply(fill(s, (20, 4, 20, 4), (18, 4, 20, 4))).unwrap();
    assert_eq!(
        col(&wb, s, 4, 18, 20),
        ["=C18+$A$1", "=C19+$A$1", "=C20+$A$1"]
    );
    set(&mut wb, s, 22, 4, "=D21*2");
    wb.apply(fill(s, (22, 4, 22, 4), (22, 2, 22, 4))).unwrap();
    assert_eq!(row(&wb, s, 22, 2, 4), ["=B21*2", "=C21*2", "=D21*2"]);

    // 数字入りの文字も1つずつ戻る（0 未満は絶対値で書く）。1セルの数値は写すだけ
    set(&mut wb, s, 5, 3, "Item 1");
    wb.apply(fill(s, (5, 3, 5, 3), (2, 3, 5, 3))).unwrap();
    assert_eq!(
        col(&wb, s, 3, 2, 5),
        ["Item 2", "Item 1", "Item 0", "Item 1"]
    );
    set(&mut wb, s, 5, 7, "7");
    wb.apply(fill(s, (5, 7, 5, 7), (3, 7, 5, 7))).unwrap();
    assert_eq!(col(&wb, s, 7, 3, 5), ["7", "7", "7"]);
}

#[test]
fn autofill_weekdays_and_months_wrap() {
    let (mut wb, s) = book();
    // AC-014「月」: 1セルでも曜日として進み、土の次は日
    set(&mut wb, s, 1, 1, "月");
    wb.apply(fill(s, (1, 1, 1, 1), (1, 1, 8, 1))).unwrap();
    assert_eq!(
        col(&wb, s, 1, 1, 8),
        ["月", "火", "水", "木", "金", "土", "日", "月"]
    );
    set(&mut wb, s, 1, 2, "金曜日");
    wb.apply(fill(s, (1, 2, 1, 2), (1, 2, 3, 2))).unwrap();
    assert_eq!(col(&wb, s, 2, 1, 3), ["金曜日", "土曜日", "日曜日"]);
    // 12月の次は1月（13月にしない）
    set(&mut wb, s, 1, 3, "11月");
    wb.apply(fill(s, (1, 3, 1, 3), (1, 3, 3, 3))).unwrap();
    assert_eq!(col(&wb, s, 3, 1, 3), ["11月", "12月", "1月"]);
    // 英語は大文字小文字を見本に合わせ、2つなら差で進む
    set(&mut wb, s, 1, 4, "Sat");
    wb.apply(fill(s, (1, 4, 1, 4), (1, 4, 3, 4))).unwrap();
    assert_eq!(col(&wb, s, 4, 1, 3), ["Sat", "Sun", "Mon"]);
    set(&mut wb, s, 1, 5, "JANUARY");
    set(&mut wb, s, 2, 5, "MARCH");
    wb.apply(fill(s, (1, 5, 2, 5), (1, 5, 4, 5))).unwrap();
    assert_eq!(col(&wb, s, 5, 1, 4), ["JANUARY", "MARCH", "MAY", "JULY"]);
    set(&mut wb, s, 1, 6, "monday");
    wb.apply(fill(s, (1, 6, 1, 6), (1, 6, 2, 6))).unwrap();
    assert_eq!(wb.cell_input(s, 2, 6), "tuesday");
}

#[test]
fn autofill_numbered_text() {
    let (mut wb, s) = book();
    set(&mut wb, s, 1, 1, "第1回");
    wb.apply(fill(s, (1, 1, 1, 1), (1, 1, 3, 1))).unwrap();
    assert_eq!(col(&wb, s, 1, 1, 3), ["第1回", "第2回", "第3回"]);
    // 先頭の 0 の桁を保つ
    set(&mut wb, s, 1, 2, "Item 08");
    wb.apply(fill(s, (1, 2, 1, 2), (1, 2, 3, 2))).unwrap();
    assert_eq!(col(&wb, s, 2, 1, 3), ["Item 08", "Item 09", "Item 10"]);
    // 2つなら差で
    set(&mut wb, s, 1, 3, "No.10");
    set(&mut wb, s, 2, 3, "No.20");
    wb.apply(fill(s, (1, 3, 2, 3), (1, 3, 4, 3))).unwrap();
    assert_eq!(col(&wb, s, 3, 1, 4), ["No.10", "No.20", "No.30", "No.40"]);
    // 数字の無い文字は写すだけ
    set(&mut wb, s, 1, 4, "abc");
    wb.apply(fill(s, (1, 4, 1, 4), (1, 4, 2, 4))).unwrap();
    assert_eq!(wb.cell_input(s, 2, 4), "abc");
}

#[test]
fn autofill_dates_by_day_and_month() {
    let (mut wb, s) = book();
    let date = FormatChange {
        num_fmt: Some("yyyy/m/d".into()),
        ..Default::default()
    };
    wb.apply(Edit::SetFormat {
        sheet: s,
        range: (1, 1, 2, 3),
        change: date,
    })
    .unwrap();
    // AC-014「2026/1/1」: 1セルは1日ずつ（46023 = 2026/1/1）
    set(&mut wb, s, 1, 1, "46023");
    wb.apply(fill(s, (1, 1, 1, 1), (1, 1, 4, 1))).unwrap();
    assert_eq!(num(&wb, s, 4, 1), 46026.0);
    assert_eq!(wb.cell_text(s, 4, 1), "2026/1/4");
    assert_eq!(style(&wb, s, 4, 1).num_fmt, "yyyy/m/d");
    // 日が同じ2つは月ずつ。1/31 は月末にそろう（2026/1/31, 2026/3/31 → 5/31, 7/31）
    set(&mut wb, s, 1, 2, "46023"); // 2026/1/1
    set(&mut wb, s, 2, 2, "46054"); // 2026/2/1
    wb.apply(fill(s, (1, 2, 2, 2), (1, 2, 4, 2))).unwrap();
    assert_eq!(wb.cell_text(s, 3, 2), "2026/3/1");
    assert_eq!(wb.cell_text(s, 4, 2), "2026/4/1");
    set(&mut wb, s, 1, 3, "46053"); // 2026/1/31
    set(&mut wb, s, 2, 3, "46081"); // 2026/2/28 は日が違うので日ずつ（28 日）
    wb.apply(fill(s, (1, 3, 2, 3), (1, 3, 3, 3))).unwrap();
    assert_eq!(num(&wb, s, 3, 3), 46109.0);
    // 月ずつで月末を超えるときは、その月の末日。次は最初の日からの月数で数える
    // （2025/12/31, 2026/1/31 → 2/28, 3/31）
    wb.apply(Edit::SetFormat {
        sheet: s,
        range: (10, 4, 13, 4),
        change: FormatChange {
            num_fmt: Some("yyyy/m/d".into()),
            ..Default::default()
        },
    })
    .unwrap();
    set(&mut wb, s, 10, 4, "46022");
    set(&mut wb, s, 11, 4, "46053");
    wb.apply(fill(s, (10, 4, 11, 4), (10, 4, 13, 4))).unwrap();
    assert_eq!(num(&wb, s, 12, 4), 46081.0);
    assert_eq!(num(&wb, s, 13, 4), 46112.0);
    // 日付の書式でない数値は月ずつにしない
    set(&mut wb, s, 10, 5, "46022");
    set(&mut wb, s, 11, 5, "46053");
    wb.apply(fill(s, (10, 5, 11, 5), (10, 5, 12, 5))).unwrap();
    assert_eq!(num(&wb, s, 12, 5), 46084.0);
}

#[test]
fn autofill_formula_shifts_refs() {
    let (mut wb, s) = book();
    // AC-014「数式」
    for r in 1..=4 {
        set(&mut wb, s, r, 1, &r.to_string());
    }
    set(&mut wb, s, 1, 2, "=A1*$A$1+1");
    wb.apply(fill(s, (1, 2, 1, 2), (1, 2, 4, 2))).unwrap();
    assert_eq!(
        col(&wb, s, 2, 1, 4),
        ["=A1*$A$1+1", "=A2*$A$1+1", "=A3*$A$1+1", "=A4*$A$1+1"]
    );
    assert_eq!(num(&wb, s, 4, 2), 5.0);
    // 右へ
    set(&mut wb, s, 6, 1, "=A1+B1");
    wb.apply(fill(s, (6, 1, 6, 1), (6, 1, 6, 3))).unwrap();
    assert_eq!(row(&wb, s, 6, 1, 3), ["=A1+B1", "=B1+C1", "=C1+D1"]);
    // 上へ出てシートの外を指す参照は #REF!
    set(&mut wb, s, 2, 5, "=E1");
    wb.apply(fill(s, (2, 5, 2, 5), (1, 5, 2, 5))).unwrap();
    assert_eq!(wb.cell_input(s, 1, 5), "=#REF!");
}

#[test]
fn autofill_mixed_range_each_run_and_line() {
    let (mut wb, s) = book();
    // 列 A: 1, 2, x, 第1回 → 数の連続・写すだけ・数字入りの文字がそれぞれ続く
    set(&mut wb, s, 1, 1, "1");
    set(&mut wb, s, 2, 1, "2");
    set(&mut wb, s, 3, 1, "x");
    set(&mut wb, s, 4, 1, "第1回");
    // 列 B: 月, =A1（列ごとに別）
    set(&mut wb, s, 1, 2, "月");
    set(&mut wb, s, 2, 2, "=A1");
    wb.apply(fill(s, (1, 1, 4, 2), (1, 1, 12, 2))).unwrap();
    assert_eq!(
        col(&wb, s, 1, 5, 12),
        ["3", "4", "x", "第2回", "5", "6", "x", "第3回"]
    );
    assert_eq!(
        col(&wb, s, 2, 5, 12),
        ["火", "=A5", "", "", "水", "=A9", "", ""]
    );
    // 数値1つと空のセル（2つ以上の元の中の1つの数値は1ずつ進む）
    set(&mut wb, s, 1, 4, "10");
    wb.apply(fill(s, (1, 4, 2, 4), (1, 4, 6, 4))).unwrap();
    assert_eq!(col(&wb, s, 4, 1, 6), ["10", "", "11", "", "12", ""]);
}

#[test]
fn autofill_copies_format() {
    let (mut wb, s) = book();
    set(&mut wb, s, 1, 1, "1");
    set(&mut wb, s, 2, 1, "2");
    wb.apply(Edit::SetFormat {
        sheet: s,
        range: (1, 1, 1, 1),
        change: FormatChange {
            bold: Some(true),
            ..Default::default()
        },
    })
    .unwrap();
    wb.apply(fill(s, (1, 1, 2, 1), (1, 1, 5, 1))).unwrap();
    let bold: Vec<bool> = (1..=5).map(|r| style(&wb, s, r, 1).bold).collect();
    assert_eq!(bold, [true, false, true, false, true]);
}

#[test]
fn autofill_shrink_clears_contents_keeps_format() {
    let (mut wb, s) = book();
    for r in 1..=4 {
        set(&mut wb, s, r, 1, &r.to_string());
    }
    wb.apply(Edit::SetFormat {
        sheet: s,
        range: (4, 1, 4, 1),
        change: FormatChange {
            bold: Some(true),
            ..Default::default()
        },
    })
    .unwrap();
    wb.apply(fill(s, (1, 1, 4, 1), (1, 1, 2, 1))).unwrap();
    assert_eq!(col(&wb, s, 1, 1, 4), ["1", "2", "", ""]);
    assert!(style(&wb, s, 4, 1).bold);
    wb.undo().unwrap().unwrap();
    assert_eq!(col(&wb, s, 1, 1, 4), ["1", "2", "3", "4"]);
    // 横に縮める
    set(&mut wb, s, 6, 1, "a");
    set(&mut wb, s, 6, 2, "b");
    set(&mut wb, s, 6, 3, "c");
    wb.apply(fill(s, (6, 1, 6, 3), (6, 1, 6, 1))).unwrap();
    assert_eq!(row(&wb, s, 6, 1, 3), ["a", "", ""]);
}

#[test]
fn autofill_refuses_bad_shapes_and_merges() {
    let (mut wb, s) = book();
    set(&mut wb, s, 1, 1, "1");
    // 2方向・ずれた範囲は断る
    for to in [(1, 1, 3, 3), (2, 1, 3, 1), (1, 2, 1, 3)] {
        let e = wb.apply(fill(s, (1, 1, 1, 1), to)).unwrap_err();
        assert!(e.contains("範囲が正しくありません"), "{e}");
    }
    // 同じ範囲は何もしない（履歴に積まない）
    let before = wb.can_undo();
    let a = wb.apply(fill(s, (1, 1, 1, 1), (1, 1, 1, 1))).unwrap();
    assert!(a.cells.is_empty());
    assert_eq!(wb.can_undo(), before);
    // 埋める先・元に結合があれば断る（何も変えない）
    wb.apply(Edit::Merge {
        sheet: s,
        range: (3, 1, 3, 2),
    })
    .unwrap();
    let e = wb.apply(fill(s, (1, 1, 1, 1), (1, 1, 4, 1))).unwrap_err();
    assert!(e.contains("結合"), "{e}");
    assert_eq!(wb.cell_input(s, 2, 1), "");
    let e = wb.apply(fill(s, (3, 1, 3, 2), (3, 1, 5, 2))).unwrap_err();
    assert!(e.contains("結合"), "{e}");
}

#[test]
fn autofill_limit_exact_and_one_over() {
    let (mut wb, s) = book();
    // 空の1セルから: 列全体の残り（1,048,575 セル）と、2列で上限ちょうど・1つ超え
    wb.apply(fill(s, (1, 1, 1, 1), (1, 1, LAST_ROW, 1)))
        .unwrap();
    // 2列 x 524,288 行の元から下へ 524,288 行 x 2 = 1,048,576（ちょうど）
    let half = LAST_ROW / 2;
    wb.apply(fill(s, (1, 3, half, 4), (1, 3, LAST_ROW, 4)))
        .unwrap();
    // 2列 x 524,287 行の元から下へ 524,289 行 x 2 = 1,048,578（超え）
    let e = wb
        .apply(fill(s, (1, 5, half - 1, 6), (1, 5, LAST_ROW, 6)))
        .unwrap_err();
    assert!(e.contains("広すぎ"), "{e}");
    // 縮めて消す範囲も同じ上限
    let e = wb
        .apply(fill(s, (1, 7, LAST_ROW, 8), (1, 7, 1, 8)))
        .unwrap_err();
    assert!(e.contains("広すぎ"), "{e}");
    assert_eq!(PASTE_MAX_CELLS, LAST_ROW as u64);
}

#[test]
fn autofill_is_one_undo_step() {
    let (mut wb, s) = book();
    set(&mut wb, s, 1, 1, "1");
    set(&mut wb, s, 2, 1, "2");
    set(&mut wb, s, 1, 2, "=A1*10");
    set(&mut wb, s, 4, 1, "old");
    let a = wb.apply(fill(s, (1, 1, 2, 2), (1, 1, 5, 2))).unwrap();
    assert_eq!(
        a.cells,
        // B4 は元（B2）も先も空なので書かない
        [(s, 3, 1), (s, 3, 2), (s, 4, 1), (s, 5, 1), (s, 5, 2)]
    );
    assert_eq!(num(&wb, s, 5, 2), 50.0);
    let u = wb.undo().unwrap().unwrap();
    assert_eq!(u.cells, a.cells);
    assert_eq!(col(&wb, s, 1, 3, 5), ["", "old", ""]);
    assert_eq!(col(&wb, s, 2, 3, 5), ["", "", ""]);
    // 1つ前は入力の歩
    assert_eq!(wb.cell_input(s, 1, 2), "=A1*10");
    wb.redo().unwrap().unwrap();
    assert_eq!(col(&wb, s, 1, 3, 5), ["3", "4", "5"]);
    assert_eq!(col(&wb, s, 2, 3, 5), ["=A3*10", "", "=A5*10"]);
}

#[test]
fn autofill_fill_down_and_right_copy_without_series() {
    let (mut wb, s) = book();
    set(&mut wb, s, 1, 1, "1");
    set(&mut wb, s, 1, 2, "=A1+1");
    set(&mut wb, s, 1, 3, "第1回");
    // ⌘D: 先頭の行を写す（連続にしない、参照はずれる）
    wb.apply(Edit::fill_down(s, (1, 1, 3, 3))).unwrap();
    assert_eq!(row(&wb, s, 3, 1, 3), ["1", "=A3+1", "第1回"]);
    // 1行だけなら1つ上の行を写す
    wb.apply(Edit::fill_down(s, (4, 1, 4, 2))).unwrap();
    assert_eq!(row(&wb, s, 4, 1, 2), ["1", "=A4+1"]);
    // ⌘R
    set(&mut wb, s, 10, 1, "Mon");
    wb.apply(Edit::fill_right(s, (10, 1, 10, 3))).unwrap();
    assert_eq!(row(&wb, s, 10, 1, 3), ["Mon", "Mon", "Mon"]);
    wb.apply(Edit::fill_right(s, (10, 4, 10, 4))).unwrap();
    assert_eq!(wb.cell_input(s, 10, 4), "Mon");
    // 1行目・A列で1つだけなら何もしない
    let a = wb.apply(Edit::fill_down(s, (1, 5, 1, 5))).unwrap();
    assert!(a.cells.is_empty());
    let a = wb.apply(Edit::fill_right(s, (20, 1, 20, 1))).unwrap();
    assert!(a.cells.is_empty());
    // ⌘D は1歩で戻る
    wb.undo().unwrap().unwrap();
    assert_eq!(wb.cell_input(s, 10, 4), "");
}

#[test]
fn autofill_typed_date_goes_by_day() {
    let (mut wb, s) = book();
    // AC-014: 打った日付から（月をまたいでも日付として進み、書式も写る）
    set(&mut wb, s, 1, 1, "2026/1/30");
    assert_eq!(wb.value(s, 1, 1), Value::Number(46052.0));
    wb.apply(fill(s, (1, 1, 1, 1), (1, 1, 4, 1))).unwrap();
    let got: Vec<f64> = (2..=4).map(|r| num(&wb, s, r, 1)).collect();
    assert_eq!(got, [46053.0, 46054.0, 46055.0]);
    let fmt = style(&wb, s, 1, 1).num_fmt;
    assert!((2..=4).all(|r| style(&wb, s, r, 1).num_fmt == fmt));
}

#[test]
fn autofill_fill_down_merges_like_paste() {
    // ⌘D は貼り付けと同じ: 先頭の行に丸ごと入る結合は繰り返して写り、一部に掛かる結合は断る
    let (mut wb, s) = book();
    set(&mut wb, s, 1, 1, "x");
    wb.apply(Edit::Merge {
        sheet: s,
        range: (1, 1, 1, 2),
    })
    .unwrap();
    wb.apply(Edit::fill_down(s, (1, 1, 3, 2))).unwrap();
    let mut m = wb.merges(s);
    m.sort();
    assert_eq!(m, [(0, 0, 0, 1), (1, 0, 1, 1), (2, 0, 2, 1)]); // 0 始まり
    assert_eq!(wb.cell_input(s, 3, 1), "x");
    wb.apply(Edit::Merge {
        sheet: s,
        range: (5, 2, 5, 3),
    })
    .unwrap();
    let e = wb.apply(Edit::fill_down(s, (4, 1, 5, 2))).unwrap_err();
    assert!(e.contains("結合"), "{e}");
}

#[test]
fn long_numbers_in_text_count_up_exactly() {
    let (mut wb, s) = book();
    set(&mut wb, s, 1, 1, "T20261229000000001");
    set(&mut wb, s, 1, 2, "伝票123456789012345678");
    wb.apply(fill(s, (1, 1, 1, 2), (1, 1, 4, 2))).unwrap();
    assert_eq!(
        col(&wb, s, 1, 2, 4),
        [
            "T20261229000000002",
            "T20261229000000003",
            "T20261229000000004"
        ]
    );
    assert_eq!(
        col(&wb, s, 2, 2, 4),
        [
            "伝票123456789012345679",
            "伝票123456789012345680",
            "伝票123456789012345681"
        ]
    );
    // 40桁は整数に持てないので断る（同じ番号を並べない）
    set(&mut wb, s, 1, 3, &format!("N{}", "9".repeat(40)));
    let e = wb.apply(fill(s, (1, 3, 1, 3), (1, 3, 3, 3))).unwrap_err();
    assert!(e.starts_with("番号の桁が多すぎる"), "{e}");
    assert_eq!(wb.cell_input(s, 2, 3), "");
}

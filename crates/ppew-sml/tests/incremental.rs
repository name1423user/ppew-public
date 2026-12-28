//! 依存するセルだけの再計算（AC-009）が、全部を計算した結果と同じになること。
use ironcalc::base::Model;

const COLS: i32 = 8;
const ROWS: i32 = 60;

fn put(m: &mut Model, sheet: u32, row: i32, col: i32, text: &str) {
    m.set_user_input(sheet, row, col, text.to_string()).unwrap();
}

fn values(m: &Model) -> Vec<String> {
    let mut out = Vec::new();
    for sheet in 0..2 {
        for row in 1..=ROWS + 2 {
            for col in 1..=COLS + 2 {
                let v = m.get_formatted_cell_value(sheet, row, col).unwrap();
                out.push(format!("{sheet}!R{row}C{col}={v}"));
            }
        }
    }
    out
}

fn formula(rnd: &mut impl FnMut(i32) -> i32) -> String {
    let cell = |rnd: &mut dyn FnMut(i32) -> i32| {
        let col = char::from(b'A' + rnd(COLS) as u8);
        format!("{col}{}", 1 + rnd(ROWS))
    };
    let (a, b, c) = (cell(rnd), cell(rnd), cell(rnd));
    match rnd(20) {
        0 => format!("={a}+{b}"),
        1 => format!("=SUM({a}:{b})"),
        2 => format!("=IF({a}>5,{b},{c})"),
        3 => "=SUM(A:A)".to_string(),
        4 => format!("=SUMIF(A1:A10,\">3\",{b})"),
        5 => format!("=VLOOKUP({a},$A$1:$B$9,2,FALSE)"),
        6 => format!("=INDIRECT(\"{a}\")*2"),
        7 => format!("=SUM(OFFSET({a},1,0,2,2))"),
        8 => "=total+1".to_string(),
        9 => format!("=SUM(A1:INDEX(B1:B9,{}))", 1 + rnd(9)),
        10 => format!("=Sheet2!{a}+1"),
        11 => format!("=SUBTOTAL(9,{a}:{b})"),
        12 => format!("=LET(x,{a},x*x)"),
        13 => format!("=ISFORMULA({a})"),
        14 => format!("=COUNTIFS(A1:A10,\">1\",B1:B10,\"<9\")+{a}"),
        15 => format!("=SUMIFS(C1:C5,A1:A10,{a})"),
        16 => format!("=@A1:A9+{b}"),
        _ => format!("={a}-{b}*2"),
    }
}

/// 乱数で式と値を入れ替えながら、毎回、全部を計算した写しと見比べる。
#[test]
fn incremental_matches_full_evaluation() {
    for seed in 1..=60u64 {
        let mut state = seed;
        let mut rnd = move |n: i32| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            ((state >> 33) % n as u64) as i32
        };
        let mut m = Model::new_empty("book", "en", "UTC", "en").unwrap();
        m.new_sheet();
        m.new_defined_name("total", None, "Sheet1!$C$1").unwrap();
        for i in 0..100 {
            let (row, col) = (1 + rnd(ROWS), 1 + rnd(COLS));
            put(&mut m, rnd(2) as u32, row, col, &format!("{}", i % 11));
        }
        // 式が少ない本ほど、一部だけを計算する道を通る
        for _ in 0..4 + seed % 30 {
            let (row, col, f) = (1 + rnd(ROWS), 1 + rnd(COLS), formula(&mut rnd));
            put(&mut m, 0, row, col, &f);
        }
        m.evaluate();
        for step in 0..60 {
            let sheet = u32::from(rnd(5) == 0);
            let (row, col) = (1 + rnd(ROWS), 1 + rnd(COLS));
            let text = match rnd(5) {
                0 => formula(&mut rnd),
                1 => String::new(),
                _ => format!("{}", rnd(12)),
            };
            let before = values(&m);
            put(&mut m, sheet, row, col, &text);
            let affected = m.affected_by(&[(sheet, row, col)]);
            m.evaluate_changed(&[(sheet, row, col)]);
            let mut full = Model::from_workbook(m.workbook.clone(), "en").unwrap();
            full.evaluate();
            assert_eq!(
                values(&m),
                values(&full),
                "seed {seed} step {step}: {sheet}!R{row}C{col} = {text}"
            );
            // 値の変わったセルは、必ず `affected_by`（保存で古い値を残さない目印）に入る
            for (i, (b, a)) in before.iter().zip(values(&m)).enumerate() {
                let i = i as i32;
                let (row, col) = (i / (COLS + 2), i % (COLS + 2) + 1);
                let cell = ((row / (ROWS + 2)) as u32, row % (ROWS + 2) + 1, col);
                assert!(
                    *b == a || affected.certain.contains(&cell) || affected.unsure.contains(&cell),
                    "seed {seed} step {step}: {text} で {b} が {a}"
                );
            }
        }
    }
}

type Case = (
    &'static [(&'static str, &'static str)],
    &'static str,
    &'static str,
);

/// 参照先が式の形から分からない・広がる・循環する場合を1つずつ。
#[test]
fn hidden_reads_spills_and_cycles() {
    // (最初の式, 変えるセル, 入れる値)
    let cases: &[Case] = &[
        (&[("B1", "=INDIRECT(\"A1\")+1")], "A1", "5"),
        (&[("B1", "=SUM(OFFSET(C1,0,-2))")], "A1", "5"),
        (&[("B1", "=SUM(C1:INDEX(E1:E9,3))"), ("C1", "1")], "D2", "5"),
        // 条件の範囲が合計の範囲より小さく書かれている（C3 も読まれる）
        (
            &[
                ("B1", "=SUMIF(C1:C2,\">0\",D1:D3)"),
                ("C1", "1"),
                ("D3", "4"),
            ],
            "C3",
            "1",
        ),
        // 広がる先をふさいでいたセルを消す
        (
            &[
                ("C1", "1"),
                ("C2", "2"),
                ("C3", "3"),
                ("B3", "9"),
                ("B1", "=C1:C3"),
                ("E1", "=B2*10"),
            ],
            "B3",
            "",
        ),
        (
            &[("B1", "=C1+1"), ("C1", "=D1"), ("E1", "=B1")],
            "D1",
            "=B1",
        ),
        (&[("B1", "=C1+1"), ("C1", "=B1"), ("E1", "=B1")], "C1", "3"),
    ];
    for (start, cell, text) in cases {
        let at = |a1: &str| {
            let col = i32::from(a1.as_bytes()[0] - b'A') + 1;
            (a1[1..].parse::<i32>().unwrap(), col)
        };
        let mut m = Model::new_empty("book", "en", "UTC", "en").unwrap();
        m.new_sheet();
        // 一部だけを計算する道を通るように、関係ない式を足しておく
        for row in 20..30 {
            put(&mut m, 0, row, 8, "=1+1");
        }
        for (a1, text) in *start {
            let (row, col) = at(a1);
            put(&mut m, 0, row, col, text);
        }
        m.evaluate();
        let (row, col) = at(cell);
        put(&mut m, 0, row, col, text);
        m.evaluate_changed(&[(0, row, col)]);
        let mut full = Model::from_workbook(m.workbook.clone(), "en").unwrap();
        full.evaluate();
        assert_eq!(values(&m), values(&full), "{start:?} {cell} = {text:?}");
    }
}

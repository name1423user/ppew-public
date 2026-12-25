//! 再計算の計測（手で回す）:
//! `cargo test -p ppew-sml --release --test recalc_bench -j 2 -- --ignored --nocapture`
use ppew_sml::{Edit, Validation, ValidationKind, Workbook, new_workbook};
use std::time::Instant;

/// 5,000行×20列。1行あたり定数14・数式6（行内の式、前の行からの鎖、列全体の SUM が数個）。
fn table() -> Workbook {
    let mut wb = new_workbook().unwrap();
    let mut cells = Vec::new();
    for r in 1..=5000i32 {
        for c in 1..=14 {
            cells.push((r, c, format!("{}", (r * 7 + c) % 101)));
        }
        cells.push((r, 15, format!("=A{r}+B{r}*C{r}")));
        cells.push((r, 16, format!("=SUM(A{r}:N{r})")));
        cells.push((r, 17, format!("=IF(O{r}>100,\"大\",\"小\")")));
        let prev = if r == 1 {
            "0".to_string()
        } else {
            format!("R{}", r - 1)
        };
        cells.push((r, 18, format!("={prev}+A{r}")));
        cells.push((r, 19, format!("=P{r}/(N{r}+1)")));
        cells.push((r, 20, format!("=VLOOKUP(A{r},$A$1:$B$50,2,FALSE)")));
    }
    for c in ["O", "P", "R", "S"] {
        cells.push((
            5001,
            cells.len() as i32 % 14 + 1,
            format!("=SUM({c}1:{c}5000)"),
        ));
    }
    wb.apply(Edit::SetInputs { sheet: 0, cells }).unwrap();
    wb
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn measure(n: usize, mut f: impl FnMut(usize)) -> f64 {
    median(
        (0..n)
            .map(|i| {
                let t = Instant::now();
                f(i);
                t.elapsed().as_secs_f64() * 1000.0
            })
            .collect(),
    )
}

#[test]
#[ignore]
fn recalc_bench() {
    let mut wb = table();
    let input = measure(21, |i| {
        wb.set_input(0, (i as i32 * 211) % 5000 + 1, 1, &format!("{i}"))
            .unwrap();
    });
    let calc = measure(21, |_| wb.recalculate().unwrap());
    let circ = measure(21, |_| {
        std::hint::black_box(wb.circular_cells());
    });
    let read = measure(21, |_| {
        std::hint::black_box(wb.formula_cells());
    });
    let copy = measure(5, |_| {
        std::hint::black_box(wb.save_copy().is_ok());
    });
    // A列に「整数 0〜1000」の規則。判定は入力のたびに画面が呼ぶ。
    let rule = Validation::new(vec![(1, 1, 5000, 1)], ValidationKind::Whole);
    wb.apply(Edit::AddValidation {
        sheet: 0,
        rule: Validation {
            value1: "0".into(),
            value2: "1000".into(),
            ..rule
        },
    })
    .unwrap();
    let check = measure(11, |i| {
        std::hint::black_box(wb.check_input(0, i as i32 + 1, 1, "2000"));
    });
    let undo = measure(11, |_| {
        wb.undo().unwrap();
    });
    println!(
        "set_input {input:.1} ms / recalculate {calc:.1} ms / circular_cells {circ:.1} ms / formula_cells {read:.1} ms / save_copy {copy:.1} ms / check_input {check:.3} ms / undo {undo:.1} ms"
    );
}

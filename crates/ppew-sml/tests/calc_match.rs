//! POC-001: IronCalc の再計算結果が Excel の保存値（`<v>`）と合うか。
//! 自作見本は不一致 0、PPEW_FIXTURES の実物は不一致率 1% 未満で合格。

use ppew_sml::{Value, open_xlsx_bytes};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        // Excel は有効 15 桁で保存するので相対 1e-9 で比べる。
        (Value::Number(x), Value::Number(y)) => {
            (x - y).abs() <= 1e-9 * x.abs().max(y.abs()).max(1.0)
        }
        _ => a == b,
    }
}

/// `NAME(` の NAME を大文字で集める（文字列リテラルの中は数えない）。
fn functions(formula: &str) -> Vec<String> {
    let (mut out, mut cur, mut in_str) = (Vec::new(), String::new(), false);
    for c in formula.chars().chain(std::iter::once(' ')) {
        if c == '"' {
            in_str = !in_str;
            cur.clear();
        } else if in_str {
        } else if c.is_ascii_alphanumeric() || c == '.' || c == '_' {
            cur.push(c);
        } else {
            if c == '(' && !cur.is_empty() {
                out.push(cur.to_ascii_uppercase());
            }
            cur.clear();
        }
    }
    out.sort();
    out.dedup();
    out
}

/// (数式セル数, 不一致数, 関数ごとの (数式セル数, 不一致数)) を返し、不一致を標準出力に出す。
fn compare(path: &Path) -> (usize, usize, BTreeMap<String, (usize, usize)>) {
    let bytes = std::fs::read(path).expect("見本を読めない");
    let mut wb = open_xlsx_bytes(&bytes).expect("見本を開けない");
    let saved = wb.formula_cells();
    wb.recalculate().expect("再計算で panic");
    let fresh = wb.formula_cells();
    assert_eq!(saved.len(), fresh.len());
    let names = wb.sheet_names();
    let mut per_fn: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut bad = 0;
    for (s, f) in saved.iter().zip(&fresh) {
        let ok = same(&s.value, &f.value);
        let mut fns = functions(&s.formula);
        if fns.is_empty() {
            fns.push("(演算子のみ)".into());
        }
        for n in fns {
            let e = per_fn.entry(n).or_default();
            e.0 += 1;
            e.1 += usize::from(!ok);
        }
        if !ok {
            bad += 1;
            println!(
                "  不一致 {}!R{}C{} ={} Excel={:?} IronCalc={:?}",
                names[s.sheet as usize], s.row, s.col, s.formula, s.value, f.value
            );
        }
    }
    (saved.len(), bad, per_fn)
}

fn report(path: &Path) -> (usize, usize) {
    println!("{}", path.display());
    let (total, bad, per_fn) = compare(path);
    println!("  数式セル {total} / 不一致 {bad}");
    for (name, (n, b)) in per_fn.iter().filter(|(_, (_, b))| *b > 0) {
        println!("  関数 {name}: 不一致 {b} / {n}");
    }
    (total, bad)
}

#[test]
fn calc_basic_matches_exactly() {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/calc_basic.xlsx");
    let (total, bad) = report(&p);
    assert_eq!(total, 12);
    assert_eq!(bad, 0);
}

#[test]
fn comparison_detects_a_difference() {
    // 比較そのものが効いていること: 保存値を書き換えた数式は不一致になる。
    assert!(same(&Value::Number(1.0), &Value::Number(1.0 + 1e-12)));
    assert!(!same(&Value::Number(1.0), &Value::Number(1.001)));
    assert!(!same(&Value::Text("a".into()), &Value::Error("a".into())));
    assert_eq!(functions(r#"IF(A1>0,SUM(B1:B2),"X(")"#), ["IF", "SUM"]);
}

#[test]
fn real_fixtures_under_one_percent() {
    let Some(dir) = std::env::var_os("PPEW_FIXTURES") else {
        println!("PPEW_FIXTURES が無いので飛ばす");
        return;
    };
    let dir = PathBuf::from(dir);
    let dir = if dir.join("sheets").is_dir() {
        dir.join("sheets")
    } else {
        dir
    };
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    files.retain(|p| p.extension().is_some_and(|e| e == "xlsx"));
    files.sort();
    let (mut total, mut bad) = (0, 0);
    for f in &files {
        let (t, b) = report(f);
        total += t;
        bad += b;
    }
    println!("合計: 数式セル {total} / 不一致 {bad}");
    assert!(bad * 100 < total.max(1), "不一致率が 1% 以上");
}

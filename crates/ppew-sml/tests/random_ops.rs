//! 操作を無作為に混ぜて、保存して開き直しても中身が変わらないことを確かめる。
//! 途中でも保存して開き直し、そのまま操作を続ける。種（seed）で再現できる。回数は `PPEW_FUZZ_N`
//! （既定 200）で増やし、`PPEW_FUZZ_SEED` で1つだけ回す。`PPEW_FUZZ_BASE` で元の .xlsx を替えられる。
//!
//! 残っている差（中身は消えない）: 無いシートを指す数式（`=Sheet1!A1`）は、ずらした参照や `#REF!`
//! が保存されず元の文字になることがある（12,000 通りで 4 件）。
#![allow(clippy::disallowed_methods)]

use std::fmt::Write as _;
use std::sync::Arc;

use ppew_sml::*;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn n(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn row(&mut self) -> i32 {
        1 + self.n(12) as i32
    }
    fn col(&mut self) -> i32 {
        1 + self.n(6) as i32
    }
    fn range(&mut self) -> CellRange {
        let (r, c) = (self.row(), self.col());
        (r, c, r + self.n(5) as i32, c + self.n(3) as i32)
    }
    fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[self.n(xs.len() as u64) as usize]
    }
}

const TEXTS: [&str; 16] = [
    "",
    "10",
    "-3.5",
    "りんご",
    "営業部",
    "=A1+B2",
    "=SUM(A1:A5)",
    "=Sheet1!A1",
    "12/2",
    "9:30",
    " <a&b> \"q\" ",
    "1,200",
    "50%",
    "TRUE",
    "2行\nの文字",
    "=IF(B1>0,\"可\",\"\")",
];

fn edit(r: &mut Rng, wb: &Workbook) -> Edit {
    let sheets = wb.sheet_names().len() as u32;
    let sheet = r.n(u64::from(sheets)) as u32;
    let (at, count) = (r.row(), 1 + r.n(2) as i32);
    let c = r.col();
    if r.n(10) == 0 {
        return picture_edit(r, wb, sheet);
    }
    match r.n(34) {
        0..=7 => Edit::SetInput {
            sheet,
            row: r.row(),
            col: r.col(),
            text: r.pick(&TEXTS).into(),
        },
        8 => Edit::InsertRows { sheet, at, count },
        9 => Edit::DeleteRows { sheet, at, count },
        10 => Edit::InsertColumns {
            sheet,
            at: c,
            count,
        },
        11 => Edit::DeleteColumns {
            sheet,
            at: c,
            count,
        },
        12 => Edit::SetFormat {
            sheet,
            range: match r.n(5) {
                0 => (1, c, 1_048_576, c),
                1 => (at, 1, at, 16_384),
                _ => r.range(),
            },
            change: match r.n(7) {
                0 => FormatChange {
                    bold: Some(r.n(2) == 0),
                    ..Default::default()
                },
                1 => FormatChange {
                    num_fmt: Some(r.pick(&["#,##0", "0%", "yyyy/m/d", "@", "general"]).into()),
                    ..Default::default()
                },
                2 => FormatChange {
                    fill: Some(r.pick(&[None, Some(0xFF0000), Some(0x1F4E78)])),
                    ..Default::default()
                },
                3 => FormatChange {
                    wrap: Some(true),
                    ..Default::default()
                },
                4 => FormatChange {
                    size: Some(8 + r.n(20) as i32),
                    ..Default::default()
                },
                5 => FormatChange {
                    text_color: Some(Some(0x00AA00)),
                    italic: Some(true),
                    ..Default::default()
                },
                _ => FormatChange {
                    h_align: Some(HAlign::Center),
                    underline: Some(true),
                    ..Default::default()
                },
            },
        },
        13 => Edit::Merge {
            sheet,
            range: r.range(),
        },
        14 => Edit::Unmerge {
            sheet,
            range: r.range(),
        },
        15 => Edit::Sort {
            sheet,
            range: r.range(),
            keys: vec![SortKey {
                col: c,
                descending: r.n(2) == 0,
            }],
            header: r.n(2) == 0,
        },
        16 => Edit::SetAutoFilter {
            sheet,
            range: r.range(),
        },
        17 => Edit::SetFilterColumn {
            sheet,
            col: c,
            cond: match r.n(3) {
                0 => None,
                1 => Some(FilterCond::Values {
                    values: vec!["10".into(), "りんご".into()],
                    blanks: r.n(2) == 0,
                }),
                _ => Some(FilterCond::Number(NumberFilter::Gt(0.0))),
            },
        },
        18 => Edit::ClearAutoFilter { sheet },
        19 => Edit::SetColumnWidth {
            sheet,
            first: c,
            last: c + r.n(2) as i32,
            width: 1.0 + r.n(40) as f64,
        },
        20 => Edit::SetRowHeight {
            sheet,
            first: at,
            last: at + r.n(2) as i32,
            height: 5.0 + r.n(60) as f64,
        },
        21 => Edit::HideRows {
            sheet,
            first: at,
            last: at + r.n(2) as i32,
            hidden: r.n(3) != 0,
        },
        22 => Edit::HideColumns {
            sheet,
            first: c,
            last: c,
            hidden: r.n(3) != 0,
        },
        23 => match r.n(5) {
            0 => Edit::AddSheet {
                at: r.n(u64::from(sheets) + 1) as u32,
                name: None,
            },
            1 => Edit::DeleteSheet { sheet },
            2 => Edit::RenameSheet {
                sheet,
                name: r.pick(&["集計", "a b", "x'y", "データ", "A1"]).into(),
            },
            3 => Edit::DuplicateSheet { sheet },
            _ => Edit::MoveSheet {
                sheet,
                to: r.n(u64::from(sheets)) as u32,
            },
        },
        24 | 25 => {
            let from = r.range();
            let (row, col) = (r.row(), r.col());
            Edit::Paste {
                from_sheet: r.n(u64::from(sheets)) as u32,
                from,
                sheet,
                to: (row, col, row, col),
                kind: r.pick(&[PasteKind::All, PasteKind::Values, PasteKind::Formats]),
                cut: r.n(3) == 0,
            }
        }
        26 => {
            let (r0, c0, r1, c1) = r.range();
            Edit::AutoFill {
                sheet,
                from: (r0, c0, r1, c1),
                to: if r.n(2) == 0 {
                    (r0, c0, r1 + 1 + r.n(4) as i32, c1)
                } else {
                    (r0, c0, r1, c1 + 1 + r.n(2) as i32)
                },
            }
        }
        27 => Edit::SetFreeze {
            sheet,
            rows: r.n(3) as i32,
            cols: r.n(2) as i32,
        },
        28 => Edit::AddCondFormat {
            sheet,
            ranges: vec![r.range()],
            rule: if r.n(2) == 0 {
                CfRuleSpec::DataBar {
                    color: 0x638EC6,
                    show_value: true,
                }
            } else {
                CfRuleSpec::ColorScale {
                    colors: vec![0xF8696B, 0x63BE7B],
                }
            },
        },
        29 => Edit::DeleteCondFormat { sheet, index: 0 },
        30 => {
            let mut rule = Validation::new(vec![r.range()], ValidationKind::List);
            rule.value1 = "\"可,否\"".into();
            Edit::AddValidation { sheet, rule }
        }
        31 => Edit::DeleteValidation { sheet, index: 0 },
        32 => Edit::AddPivot {
            source_sheet: r.n(u64::from(sheets)) as u32,
            source: (1, 1, 6 + r.n(5) as i32, 3),
            dest: PivotDest::NewSheet {
                at: sheet,
                name: None,
            },
            rows: vec![AxisField::Field(0)],
            cols: vec![],
            pages: vec![],
            data: vec![DataField {
                name: "合計".into(),
                field: r.n(3) as u32,
                subtotal: Subtotal::Sum,
            }],
        },
        _ => Edit::SetInputs {
            sheet,
            cells: (1..=3)
                .flat_map(|c| (1..=4).map(move |row| (row, c)))
                .map(|(row, col)| (row, col, r.pick(&TEXTS).into()))
                .collect(),
        },
    }
}

/// 写真の追加・移動・削除。
fn picture_edit(r: &mut Rng, wb: &Workbook, sheet: u32) -> Edit {
    let list = wb.chart_anchors(sheet);
    let index = r.n(list.len().max(1) as u64) as usize;
    let from = CellAnchor {
        row: r.row(),
        col: r.col(),
        row_off: 0,
        col_off: 0,
    };
    let (cx, cy) = (1 + r.n(2_000_000) as i64, 1 + r.n(2_000_000) as i64);
    let one = ChartAnchor::OneCell { from, cx, cy };
    match r.n(4) {
        0 => Edit::DeleteChart { sheet, index },
        1 => Edit::MoveChart {
            sheet,
            index,
            anchor: match list.get(index) {
                Some(ChartAnchor::TwoCell { .. }) => ChartAnchor::TwoCell { from, to: from },
                _ => one,
            },
        },
        _ => {
            // ヘッダだけ読む 1x1 の PNG。末尾の長さで中身を区別する
            let mut data = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01".to_vec();
            data.resize(data.len() + r.n(3) as usize, 0);
            Edit::AddPicture {
                sheet,
                anchor: one,
                data: data.into(),
            }
        }
    }
}

/// 保存の前後で変わってはいけないもの。
fn snapshot(wb: &Workbook) -> String {
    let mut s = String::new();
    for (i, name) in wb.sheet_names().iter().enumerate() {
        let i = i as u32;
        let _ = writeln!(s, "## {name}");
        for row in 1..=30 {
            for col in 1..=12 {
                let input = wb.cell_input(i, row, col);
                let value = wb.value(i, row, col);
                let style = wb.cell_style(i, row as u32 - 1, col as u32 - 1);
                let plain = wb.cell_style(i, 500, 500);
                let style = (style != plain).then_some(style);
                if !input.is_empty() || style.is_some() {
                    let _ = writeln!(s, "{row},{col} {input:?} {value:?} {style:?}");
                }
            }
        }
        let mut merges = wb.merges(i);
        merges.sort_unstable();
        let _ = writeln!(s, "merge {merges:?}");
        let _ = writeln!(s, "widths {:?}", wb.col_widths(i));
        let _ = writeln!(s, "fixed {:?}", wb.fixed_rows(i));
        // フィルターで隠した行と手で隠した行は、ファイルでは区別できない（Excel も同じ）
        let f = wb.auto_filter(i).map(|f| (f.range, &f.columns));
        let _ = writeln!(s, "filter {f:?}");
        let _ = writeln!(
            s,
            "cf {:?}",
            wb.cond_formats(i)
                .iter()
                .map(|c| (c.sqref.clone(), c.kind))
                .collect::<Vec<_>>()
        );
        let _ = writeln!(s, "dv {:?}", wb.validations(i));
        for c in wb.charts(i) {
            if let ChartContent::Picture(p) = c.content {
                let _ = writeln!(s, "pic {:?} {}", c.anchor, p.data.len());
            }
        }
    }
    s
}

fn diff(a: &str, b: &str) -> String {
    let (a, b): (Vec<_>, Vec<_>) = (a.lines().collect(), b.lines().collect());
    let at = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let show = |v: &[&str]| {
        v.iter()
            .skip(at)
            .take(3)
            .copied()
            .collect::<Vec<_>>()
            .join(" / ")
    };
    let sheet = a[..at].iter().rev().find(|l| l.starts_with("## "));
    format!(
        "{sheet:?}\n  保存前: {}\n  開き直し: {}",
        show(&a),
        show(&b)
    )
}

enum Base {
    New,
    File(Arc<[u8]>),
}

fn open(base: &Base) -> Workbook {
    match base {
        Base::New => {
            let mut wb = new_workbook().expect("新規");
            wb.set_save_target(SaveTarget::New);
            wb
        }
        Base::File(b) => {
            let mut wb = open_xlsx_bytes(b).expect("開く");
            wb.set_save_target(SaveTarget::Preserving(b.clone()));
            wb
        }
    }
}

/// 1回分。失敗したら（何が起きたか）を返す。
fn run(base: &Base, seed: u64) -> Result<(), String> {
    let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut wb = open(base);
    let mut current = match base {
        Base::New => None,
        Base::File(b) => Some(b.clone()),
    };
    let mut log = Vec::new();
    let steps = 1 + r.n(40);
    for _ in 0..steps {
        match r.n(16) {
            // 保存して開き直し、そのまま続ける
            2 => {
                log.push("保存して開き直し".to_string());
                let next: Arc<[u8]> = save(&current, &wb)
                    .and_then(|b| check(&wb, b))
                    .map_err(|e| fail(seed, &log, e))?
                    .into();
                wb = open(&Base::File(next.clone()));
                current = Some(next);
            }
            0 => {
                log.push("Undo".to_string());
                let _ = wb.undo();
            }
            1 => {
                log.push("Redo".to_string());
                let _ = wb.redo();
            }
            _ => {
                let e = edit(&mut r, &wb);
                if wb.apply(e.clone()).is_ok() {
                    log.push(format!("{e:?}"));
                }
            }
        }
    }
    save(&current, &wb)
        .and_then(|b| check(&wb, b))
        .map_err(|e| fail(seed, &log, e))?;
    Ok(())
}

fn fail(seed: u64, log: &[String], what: String) -> String {
    format!("seed {seed}: {what}\n  操作: {}", log.join("\n        "))
}

fn save(original: &Option<Arc<[u8]>>, wb: &Workbook) -> Result<Vec<u8>, String> {
    match original {
        None => save_xlsx_new(wb),
        Some(b) => save_xlsx_preserving(b, wb),
    }
    .map_err(|e| format!("保存できない {e:?}"))
}

fn check(wb: &Workbook, saved: Vec<u8>) -> Result<Vec<u8>, String> {
    let again = open_xlsx_bytes(&saved).map_err(|e| format!("開き直せない {e:?}"))?;
    if let Ok(p) = std::env::var("PPEW_FUZZ_DUMP") {
        let _ = std::fs::write(p, &saved);
    }
    let (a, b) = (snapshot(wb), snapshot(&again));
    if a != b {
        return Err(diff(&a, &b));
    }
    Ok(saved)
}

fn fuzz(base: &Base) {
    let n: u64 = std::env::var("PPEW_FUZZ_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(200);
    // 同じ種類の失敗は1つにまとめて出す
    let mut found = std::collections::BTreeMap::new();
    let only = std::env::var("PPEW_FUZZ_SEED")
        .ok()
        .and_then(|v| v.parse::<u64>().ok());
    for seed in (1..=n).filter(|s| only.is_none_or(|o| o == *s)) {
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(base, seed)));
        let msg = match out {
            Ok(Ok(())) => continue,
            Ok(Err(m)) => m,
            Err(_) => format!("seed {seed}: panic"),
        };
        let key: String = msg
            .lines()
            .take(4)
            .collect::<Vec<_>>()
            .join(" ")
            .split_once(": ")
            .map_or(String::new(), |x| x.1.into())
            .chars()
            .filter(|c| !c.is_ascii_digit())
            .take(40)
            .collect();
        let slot = found.entry(key).or_insert((0, msg.clone()));
        slot.0 += 1;
        if msg.len() < slot.1.len() {
            slot.1 = msg;
        }
    }
    let report: Vec<String> = found
        .values()
        .map(|(n, m)| format!("[{n} 回] {m}"))
        .collect();
    assert!(report.is_empty(), "{}", report.join("\n\n"));
}

#[test]
fn random_ops_on_a_new_book() {
    fuzz(&Base::New);
}

#[test]
fn random_ops_on_an_existing_book() {
    let path = std::env::var("PPEW_FUZZ_BASE").unwrap_or_else(|_| {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/struct_save.xlsx"
        )
        .into()
    });
    let bytes = std::fs::read(path).expect("見本");
    fuzz(&Base::File(bytes.into()));
}

/// 共有の式の元のセル（C1）を消しても、従うセル（C2・C3）の式は残る。
#[test]
fn clearing_a_shared_formula_master_keeps_the_others() {
    let bytes: Arc<[u8]> = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/struct_save.xlsx"
    ))
    .expect("見本")
    .into();
    let mut wb = open(&Base::File(bytes.clone()));
    wb.set_input(0, 1, 3, "").expect("消す");
    let again = open_xlsx_bytes(&save_xlsx_preserving(&bytes, &wb).expect("保存")).expect("開く");
    assert_eq!(again.cell_input(0, 2, 3), "=A2*2");
    assert_eq!(again.cell_input(0, 3, 3), "=A3*2");
}

/// ほかのシートを指す式のセルを打ち直してから、そのシートの名前を変えても保存できる。
#[test]
fn overwritten_cross_sheet_formula_does_not_block_saving() {
    let bytes: Arc<[u8]> = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/struct_save.xlsx"
    ))
    .expect("見本")
    .into();
    let mut wb = open(&Base::File(bytes.clone()));
    wb.set_input(0, 4, 2, "5").expect("打ち直す");
    wb.apply(Edit::RenameSheet {
        sheet: 1,
        name: "改名".into(),
    })
    .expect("名前");
    let again = open_xlsx_bytes(&save_xlsx_preserving(&bytes, &wb).expect("保存")).expect("開く");
    assert_eq!(again.cell_input(0, 4, 2), "5");
}

//! 行・列の挿入削除とシートの操作を、どの順で何度混ぜても保存できる（D-179）。
//! 見本 struct_save.xlsx（Data・Other）に、Data を指す条件付き書式・入力規則・名前の式を Other へ足して使う。
//! 参照先は、試験の中で別に計算した位置（`Track`）と XML の文字を比べる。
#![allow(clippy::disallowed_methods)]

use ppew_core::package::{Limits, open_package_bytes};
use ppew_sml::*;
use std::collections::BTreeMap;
use std::sync::Arc;

type Parts = BTreeMap<String, Vec<u8>>;

const OTHER: &str = "/xl/worksheets/sheet2.xml";
const CHART: &str = "/xl/charts/chart1.xml";

fn parts(bytes: &[u8]) -> Parts {
    let pkg = open_package_bytes(bytes.to_vec(), &Limits::default()).expect("開けない");
    let names: Vec<String> = pkg.part_names().map(str::to_string).collect();
    names
        .into_iter()
        .map(|n| (n.clone(), pkg.read_part(&n).expect("部品を読めない")))
        .collect()
}

fn zip(p: &Parts) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, d) in p {
        let o = zip::write::SimpleFileOptions::default();
        z.start_file(n.trim_start_matches('/'), o).unwrap();
        std::io::Write::write_all(&mut z, d).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn text(p: &Parts, name: &str) -> String {
    let b = p.get(name).unwrap_or_else(|| panic!("{name} が無い"));
    String::from_utf8(b.clone()).expect("UTF-8")
}

fn orig() -> Arc<[u8]> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/struct_save.xlsx"
    );
    let mut p = parts(&std::fs::read(path).expect("見本を読めない"));
    let x = text(&p, OTHER)
        .replace(
            "</sheetData>",
            concat!(
                r#"<row r="3"><c r="B3"><f>Total*2</f><v>10</v></c></row></sheetData>"#,
                r#"<conditionalFormatting sqref="A1:B2"><cfRule type="expression" dxfId="0" priority="1">"#,
                r#"<formula>A1&gt;SUM(Data!$A$1:$A$5)</formula></cfRule></conditionalFormatting>"#,
                r#"<dataValidations count="1"><dataValidation type="list" sqref="C1:C3" imeMode="off">"#,
                r#"<formula1>Data!$A$1:$A$5</formula1></dataValidation></dataValidations>"#
            ),
        );
    p.insert(OTHER.into(), x.into_bytes());
    zip(&p).into()
}

fn open(o: &Arc<[u8]>) -> Workbook {
    let mut wb = open_xlsx_bytes(o).unwrap();
    wb.set_save_target(SaveTarget::Preserving(o.clone()));
    wb
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    InsertRow,
    DeleteRow,
    InsertCol,
    InsertInOther,
    InsertInNew,
    DeleteInNew,
    Add,
    Duplicate,
    DeleteData,
    DeleteOther,
    RenameData,
    RenameOther,
    MoveData,
    Type,
    Undo,
    Redo,
}
use Op::*;

const ALL: [Op; 16] = [
    InsertRow,
    DeleteRow,
    InsertCol,
    InsertInOther,
    InsertInNew,
    DeleteInNew,
    Add,
    Duplicate,
    DeleteData,
    DeleteOther,
    RenameData,
    RenameOther,
    MoveData,
    Type,
    Undo,
    Redo,
];

/// 開いた時のシートの今の名前と、Data の A1:A5 の今の位置（最初の行, 最後の行, 列）。
#[derive(Debug, Clone, PartialEq)]
struct Track {
    data: Option<String>,
    other: Option<String>,
    rows: (i32, i32),
    col: i32,
    /// 最後に足した・複製したシートの名前。
    new: Option<String>,
}

struct Run {
    wb: Workbook,
    now: Track,
    undo: Vec<Track>,
    redo: Vec<Track>,
}

impl Run {
    fn new(o: &Arc<[u8]>) -> Run {
        let now = Track {
            data: Some("Data".into()),
            other: Some("Other".into()),
            rows: (1, 5),
            col: 1,
            new: None,
        };
        Run {
            wb: open(o),
            now,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    fn at(&self, name: &Option<String>) -> Option<u32> {
        let names = self.wb.sheet_names();
        let i = names.iter().position(|n| Some(n) == name.as_ref())?;
        Some(i as u32)
    }

    /// 当てる。相手のシートが無ければ何もしない。
    fn go(&mut self, op: Op) {
        match op {
            Undo => {
                assert_eq!(self.wb.undo().unwrap().is_some(), !self.undo.is_empty());
                if let Some(t) = self.undo.pop() {
                    self.redo.push(std::mem::replace(&mut self.now, t));
                }
                return;
            }
            Redo => {
                assert_eq!(self.wb.redo().unwrap().is_some(), !self.redo.is_empty());
                if let Some(t) = self.redo.pop() {
                    self.undo.push(std::mem::replace(&mut self.now, t));
                }
                return;
            }
            _ => {}
        }
        let (data, other, new) = (
            self.at(&self.now.data),
            self.at(&self.now.other),
            self.at(&self.now.new),
        );
        let last = self.wb.sheet_names().len() as u32 - 1;
        let mut t = self.now.clone();
        let row = |sheet, insert, at| match insert {
            true => Edit::InsertRows {
                sheet,
                at,
                count: 1,
            },
            false => Edit::DeleteRows {
                sheet,
                at,
                count: 1,
            },
        };
        // Data の A2 にあたる行（A1:A5 の途中。コメント・表の見出しには掛からない）
        let mid = t.rows.0 + 1;
        let edit = match op {
            InsertRow => data.map(|s| {
                t.rows.1 += 1;
                row(s, true, mid)
            }),
            // 途中の行が残り3行になったら止める（4行目のコメントを消さない）
            DeleteRow => data.filter(|_| t.rows.1 - t.rows.0 >= 4).map(|s| {
                t.rows.1 -= 1;
                row(s, false, mid)
            }),
            InsertCol => data.map(|sheet| {
                t.col += 1;
                Edit::InsertColumns {
                    sheet,
                    at: 1,
                    count: 1,
                }
            }),
            InsertInOther => other.map(|s| row(s, true, 1)),
            InsertInNew => new.map(|s| row(s, true, 2)),
            DeleteInNew => new.map(|s| row(s, false, 2)),
            Add => Some(Edit::AddSheet { at: 0, name: None }),
            Duplicate => data.map(|sheet| Edit::DuplicateSheet { sheet }),
            DeleteData => data.filter(|_| last > 0).map(|sheet| {
                t.data = None;
                Edit::DeleteSheet { sheet }
            }),
            DeleteOther => other.filter(|_| last > 0).map(|sheet| {
                t.other = None;
                Edit::DeleteSheet { sheet }
            }),
            RenameData => data.map(|sheet| {
                let name = match t.data.as_deref() {
                    Some("売上 表") => "Data",
                    _ => "売上 表",
                };
                t.data = Some(name.into());
                Edit::RenameSheet {
                    sheet,
                    name: name.into(),
                }
            }),
            RenameOther => other.map(|sheet| {
                // 元の Data の名前を奪う（空いていれば）
                let name = match t.data.as_deref() {
                    Some("Data") => "O'ther",
                    _ => "Data",
                };
                t.other = Some(name.into());
                Edit::RenameSheet {
                    sheet,
                    name: name.into(),
                }
            }),
            MoveData => data.filter(|_| last > 0).map(|s| Edit::MoveSheet {
                sheet: s,
                to: if s == last { 0 } else { last },
            }),
            Type => data.map(|sheet| Edit::SetInput {
                sheet,
                row: t.rows.1 + 5,
                col: t.col,
                text: "=A1+1".into(),
            }),
            Undo | Redo => None,
        };
        let Some(edit) = edit else { return };
        // 同じ名前への変更などは積まれない。名前がぶつかる改名は断られる（何も変わらない）
        let before = self.wb.sheet_names();
        match self.wb.apply(edit.clone()) {
            Ok(_) => {}
            Err(e) if e.contains("同じ名前") => {
                assert_eq!(self.wb.sheet_names(), before);
                return;
            }
            Err(e) => panic!("{edit:?} を断った: {e}"),
        }
        if matches!(op, Add | Duplicate) {
            let names = self.wb.sheet_names();
            t.new = names.into_iter().find(|n| !before.contains(n));
        }
        if matches!(op, Type | RenameOther) && self.wb.sheet_names() == before && op != Type {
            return;
        }
        // 同じ入力をもう一度しても1歩として積まれる
        self.undo.push(std::mem::replace(&mut self.now, t));
        self.redo.clear();
    }

    fn check(&self, o: &Arc<[u8]>, seq: &[Op]) {
        let out = save_xlsx_preserving(o, &self.wb).unwrap_or_else(|e| panic!("{seq:?}: {e:?}"));
        let back = open_xlsx_bytes(&out).unwrap_or_else(|e| panic!("{seq:?}: {e:?}"));
        let wb = &self.wb;
        assert_eq!(back.sheet_names(), wb.sheet_names(), "{seq:?}");
        for s in 0..wb.sheet_names().len() as u32 {
            let (rows, cols) = wb.sheet_dims(s);
            assert_eq!(back.sheet_dims(s), (rows, cols), "{seq:?} シート {s}");
            for r in 1..=rows {
                for c in 1..=cols {
                    let at = format!("{seq:?} シート {s} の {r} 行 {c} 列");
                    assert_eq!(back.cell_input(s, r, c), wb.cell_input(s, r, c), "{at}");
                    assert_eq!(back.value(s, r, c), wb.value(s, r, c), "{at}");
                }
            }
            assert_eq!(back.merges(s), wb.merges(s), "{seq:?} {s}");
            assert_eq!(back.cond_formats(s), wb.cond_formats(s), "{seq:?} {s}");
            assert_eq!(back.validations(s), wb.validations(s), "{seq:?} {s}");
            assert_eq!(back.col_widths(s), wb.col_widths(s), "{seq:?} {s}");
            assert_eq!(back.row_heights(s), wb.row_heights(s), "{seq:?} {s}");
            assert_eq!(back.charts(s).len(), wb.charts(s).len(), "{seq:?} {s}");
        }
        self.check_parts(o, &parts(&out), seq);
        if let Some(d) = std::env::var_os("PPEW_DUMP_TMP") {
            self.dump(std::path::Path::new(&d), &out, seq);
        }
    }

    /// XML の中の、セルの外の参照と、触っていない部品。
    fn check_parts(&self, o: &Arc<[u8]>, p: &Parts, seq: &[Op]) {
        let was = parts(o);
        let t = &self.now;
        let col = ["A", "B", "C", "D", "E", "F", "G", "H", "I", "J"][t.col as usize - 1];
        let quoted = t.data.as_ref().map(|n| match n.as_str() {
            "Data" => "Data".to_string(),
            n => format!("'{n}'"),
        });
        let range = quoted.as_ref().map_or("#REF!".into(), |q| {
            format!("{q}!${col}${}:${col}${}", t.rows.0, t.rows.1)
        });
        if t.other.is_some() {
            let x = text(p, OTHER);
            assert!(
                x.contains(&format!("<formula1>{range}</formula1>")),
                "{seq:?}\n{x}"
            );
            assert!(
                x.contains(&format!("SUM({range})</formula>")),
                "{seq:?}\n{x}"
            );
            assert!(x.contains(r#"imeMode="off""#), "{seq:?}\n{x}");
        } else {
            assert!(!p.contains_key(OTHER), "{seq:?}");
        }
        let book = text(p, "/xl/workbook.xml");
        if let Some(q) = &quoted {
            let x = text(p, CHART);
            assert!(x.contains(&format!("<c:f>{range}</c:f>")), "{seq:?}\n{x}");
            let total = format!(
                r#"<definedName name="Total">{q}!${col}${}</definedName>"#,
                t.rows.1
            );
            assert!(book.contains(&total), "{seq:?}\n{book}");
            // Data だけの部品は残る
            for n in ["/xl/tables/table1.xml", "/xl/comments1.xml"] {
                assert!(p.contains_key(n), "{seq:?} {n}");
            }
        } else {
            for n in [CHART, "/xl/tables/table1.xml", "/xl/comments1.xml"] {
                assert!(!p.contains_key(n), "{seq:?} {n}");
            }
        }
        // 書き換えてよいもの以外は元のバイト
        let may = [
            "/xl/workbook.xml",
            "/xl/_rels/workbook.xml.rels",
            "/[Content_Types].xml",
            "/xl/calcChain.xml",
            "/xl/worksheets/sheet1.xml",
            OTHER,
            CHART,
            "/xl/comments1.xml",
            "/xl/drawings/vmlDrawing1.vml",
            "/xl/tables/table1.xml",
            "/xl/drawings/drawing1.xml",
        ];
        for (n, d) in &was {
            if !may.contains(&n.as_str()) && p.contains_key(n) {
                assert_eq!(p.get(n), Some(d), "{seq:?} {n} が変わった");
            }
        }
        assert!(p.contains_key("/xl/styles.xml"), "{seq:?}");
    }

    /// openpyxl で読み比べる用（.xlsx と、シート名・番地・入力の並び）。
    fn dump(&self, dir: &std::path::Path, out: &[u8], seq: &[Op]) {
        let name: Vec<String> = seq.iter().map(|o| format!("{o:?}")).collect();
        let name = name.join("-");
        std::fs::write(dir.join(format!("{name}.xlsx")), out).unwrap();
        let mut tsv = String::new();
        for (s, n) in (0u32..).zip(self.wb.sheet_names()) {
            let (rows, cols) = self.wb.sheet_dims(s);
            for r in 1..=rows {
                for c in 1..=cols {
                    let v = self.wb.cell_input(s, r, c);
                    tsv.push_str(&format!("{n}\t{r}\t{c}\t{v}\n"));
                }
            }
        }
        std::fs::write(dir.join(format!("{name}.tsv")), tsv).unwrap();
    }

    /// 全部元に戻すと、元の部品そのまま。
    fn undo_all(&mut self, o: &Arc<[u8]>, seq: &[Op]) {
        while self.wb.can_undo() {
            self.go(Undo);
        }
        let out = save_xlsx_preserving(o, &self.wb).unwrap();
        assert_eq!(parts(&out), parts(o), "{seq:?}");
    }
}

fn run(o: &Arc<[u8]>, seq: &[Op]) {
    let mut r = Run::new(o);
    for op in seq {
        r.go(*op);
    }
    r.check(o, seq);
    r.undo_all(o, seq);
}

/// 2つの操作の全部の順番。
#[test]
fn mixed_ops_every_pair_saves() {
    let o = orig();
    for a in ALL {
        for b in ALL {
            run(&o, &[a, b]);
        }
    }
}

/// 3つの操作の順番。普段は 7 通りに 1 つ、`--ignored` で全部（約2分）。
#[test]
fn mixed_ops_triples_save() {
    triples(7);
}

#[test]
#[ignore = "全部の順番は約2分かかる。保存を変えたときに回す"]
fn mixed_ops_every_triple_saves() {
    triples(1);
}

fn triples(step: usize) {
    let o = orig();
    let n = ALL.len();
    std::thread::scope(|s| {
        for t in 0..4 {
            let o = &o;
            s.spawn(move || {
                for i in (0..n * n * n).step_by(step).skip(t).step_by(4) {
                    run(o, &[ALL[i / n / n], ALL[i / n % n], ALL[i % n]]);
                }
            });
        }
    });
}

/// 長い並び（決まった種の乱数）。途中でも毎回保存できる。
#[test]
fn mixed_ops_long_sequences_save_at_every_step() {
    let o = orig();
    let mut x = 20_261_223u32;
    for _ in 0..60 {
        let mut r = Run::new(&o);
        let mut seq = Vec::new();
        for _ in 0..12 {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let op = ALL[(x >> 16) as usize % ALL.len()];
            seq.push(op);
            r.go(op);
            r.check(&o, &seq);
        }
        r.undo_all(&o, &seq);
    }
}

/// 頼まれた並び。
#[test]
fn mixed_ops_named_orders_save() {
    let o = orig();
    for seq in [
        &[InsertRow, Add][..],
        &[Add, InsertRow],
        &[Duplicate, DeleteData, DeleteInNew],
        &[Duplicate, InsertInNew, DeleteOther, InsertRow],
        &[RenameData, InsertRow, RenameOther, InsertInOther],
        &[InsertRow, Add, Undo, Undo, Redo, Redo, DeleteRow],
        &[InsertCol, MoveData, DeleteData, Undo, InsertRow],
        // 消したシートの calcChain の関係の Id を、足したシートが使い回す
        &[InsertCol, DeleteOther, Duplicate, Duplicate],
    ] {
        run(&o, seq);
    }
}

/// ほかの見本（グラフ・ピボット・印刷設定・外部参照・x14 など）に、書式なども混ぜて当てる。
/// どの操作も「始める前に断る」か「保存して開き直すと同じ」のどちらか。
#[test]
fn mixed_ops_on_every_fixture_save_or_refuse() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures");
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".xlsx") && n != "5000rows.xlsx")
        .collect();
    names.sort();
    // 多く試すときは PPEW_ROUNDS=40 など（本数を変えると並びも変わる）
    let rounds = std::env::var("PPEW_ROUNDS").map_or(4, |v| v.parse().unwrap());
    let mut x: u32 = rounds;
    let mut next = move |n: u32| {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (x >> 16) % n
    };
    let mut refused: BTreeMap<String, usize> = BTreeMap::new();
    let mut done = 0;
    for name in &names {
        let o: Arc<[u8]> = std::fs::read(format!("{dir}/{name}")).unwrap().into();
        for _ in 0..rounds {
            let mut wb = open(&o);
            let mut log = vec![name.clone()];
            for i in 0..10 {
                let n = wb.sheet_names().len() as u32;
                let sheet = next(n);
                let (r, c) = (next(6) as i32 + 1, next(5) as i32 + 1);
                let range = (r, c, r + 2, c + 1);
                let edit = match next(20) {
                    0 | 1 => Edit::InsertRows {
                        sheet,
                        at: r,
                        count: 2,
                    },
                    2 => Edit::DeleteRows {
                        sheet,
                        at: r,
                        count: 1,
                    },
                    3 => Edit::InsertColumns {
                        sheet,
                        at: c,
                        count: 1,
                    },
                    4 => Edit::DeleteColumns {
                        sheet,
                        at: c,
                        count: 1,
                    },
                    5 => Edit::AddSheet {
                        at: next(n + 1),
                        name: None,
                    },
                    6 | 7 => Edit::DuplicateSheet { sheet },
                    8 => Edit::DeleteSheet { sheet },
                    9 => Edit::RenameSheet {
                        sheet,
                        name: format!("名前 {i}"),
                    },
                    10 => Edit::MoveSheet { sheet, to: next(n) },
                    11 => Edit::SetInput {
                        sheet,
                        row: r,
                        col: c,
                        text: "=A1+1".into(),
                    },
                    12 => Edit::SetFormat {
                        sheet,
                        range,
                        change: FormatChange {
                            bold: Some(true),
                            ..Default::default()
                        },
                    },
                    13 => Edit::SetFormat {
                        sheet,
                        range: (1, c, 1_048_576, c),
                        change: FormatChange {
                            italic: Some(true),
                            ..Default::default()
                        },
                    },
                    14 => Edit::SetColumnWidth {
                        sheet,
                        first: c,
                        last: c,
                        width: 22.0,
                    },
                    15 => Edit::HideRows {
                        sheet,
                        first: r,
                        last: r,
                        hidden: true,
                    },
                    16 => Edit::Merge {
                        sheet,
                        range: (r + 20, c, r + 21, c + 1),
                    },
                    17 => Edit::SetFreeze {
                        sheet,
                        rows: r,
                        cols: c,
                    },
                    18 => Edit::SetAutoFilter {
                        sheet,
                        range: (1, 1, 4, 2),
                    },
                    _ => {
                        if next(2) == 0 {
                            wb.undo().unwrap();
                        } else {
                            wb.redo().unwrap();
                        }
                        log.push("undo/redo".into());
                        same(&o, &wb, &log);
                        continue;
                    }
                };
                log.push(format!("{edit:?}"));
                match wb.apply(edit) {
                    Ok(_) => done += 1,
                    Err(e) => *refused.entry(e).or_default() += 1,
                }
                same(&o, &wb, &log);
            }
            while wb.can_undo() {
                wb.undo().unwrap();
            }
            let out = save_xlsx_preserving(&o, &wb).unwrap();
            assert_eq!(parts(&out), parts(&o), "{log:?}");
        }
    }
    println!("当てた {done}、断った {refused:#?}");
}

fn same(o: &Arc<[u8]>, wb: &Workbook, log: &[String]) {
    let out = save_xlsx_preserving(o, wb).unwrap_or_else(|e| panic!("{log:#?}: {e:?}"));
    let back = open_xlsx_bytes(&out).unwrap_or_else(|e| panic!("{log:#?}: {e:?}"));
    assert_eq!(back.sheet_names(), wb.sheet_names(), "{log:#?}");
    for s in 0..wb.sheet_names().len() as u32 {
        for r in 1..=30 {
            for c in 1..=12 {
                let at = format!("{log:#?} シート {s} の {r} 行 {c} 列");
                assert_eq!(back.cell_input(s, r, c), wb.cell_input(s, r, c), "{at}");
                assert_eq!(back.value(s, r, c), wb.value(s, r, c), "{at}");
                let bold = |w: &Workbook| {
                    let f = w.cell_style(s, r as u32 - 1, c as u32 - 1);
                    (f.bold, f.italic)
                };
                assert_eq!(bold(&back), bold(wb), "{at}");
            }
        }
        assert_eq!(back.merges(s), wb.merges(s), "{log:#?} {s}");
        assert_eq!(
            back.cond_formats(s).len(),
            wb.cond_formats(s).len(),
            "{log:#?} {s}"
        );
        assert_eq!(back.validations(s), wb.validations(s), "{log:#?} {s}");
        assert_eq!(back.auto_filter(s), wb.auto_filter(s), "{log:#?} {s}");
        assert_eq!(back.freeze_panes(s), wb.freeze_panes(s), "{log:#?} {s}");
        assert_eq!(back.col_widths(s), wb.col_widths(s), "{log:#?} {s}");
        assert_eq!(back.charts(s).len(), wb.charts(s).len(), "{log:#?} {s}");
    }
}

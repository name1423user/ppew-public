//! 空きマスを1つ直して保存すると、ほかのマスの値・式・型は何も変わらない。
//! 毎回変わる式（TODAY・NOW・RAND など）とそれを使う式は除く。
//! 手元の本でも回す: `PPEW_UNCHANGED_DIR=<フォルダ> cargo test -p ppew-sml --test unchanged`
//! （番地とファイル名だけを出し、中身は出さない）。

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{Cursor, Read, Write};

use ppew_sml::*;

const VOLATILE: [&str; 5] = ["TODAY(", "NOW(", "RAND(", "RANDBETWEEN(", "RANDARRAY("];

type Pos = (u32, i32, i32);

fn name((sheet, row, col): Pos) -> String {
    format!("{sheet}!{}{row}", letters(col))
}

fn letters(mut col: i32) -> String {
    let mut s = String::new();
    while col > 0 {
        s.insert(0, char::from(b'A' + ((col - 1) % 26) as u8));
        col = (col - 1) / 26;
    }
    s
}

fn cells(wb: &Workbook) -> BTreeSet<Pos> {
    (0u32..)
        .zip(wb.sheet_names())
        .flat_map(|(s, _)| {
            wb.cell_values(s)
                .map(move |((r, c), _)| (s, r as i32 + 1, c as i32 + 1))
        })
        .collect()
}

/// 毎回変わる関数の式と、それを（間接にでも）参照する式。
fn volatile_cells(wb: &Workbook) -> HashSet<Pos> {
    let formulas = wb.formula_cells();
    let mut out: HashSet<Pos> = formulas
        .iter()
        .filter(|f| {
            let text = f.formula.to_ascii_uppercase();
            VOLATILE.iter().any(|v| text.contains(v))
        })
        .map(|f| (f.sheet, f.row, f.col))
        .collect();
    if out.is_empty() {
        return out;
    }
    let limits = ExplainLimits {
        sources: usize::MAX,
        used_by: 0,
        scan: 0,
        matched: 0,
    };
    let refs: Vec<(Pos, Vec<Area>)> = formulas
        .iter()
        .map(|f| {
            let e = wb.explain_with(f.sheet, f.row, f.col, &limits);
            (
                (f.sheet, f.row, f.col),
                e.sources.into_iter().map(|s| s.area).collect(),
            )
        })
        .collect();
    loop {
        let added: Vec<Pos> = refs
            .iter()
            .filter(|(p, areas)| {
                !out.contains(p)
                    && areas.iter().any(|a| {
                        out.iter().any(|&(s, r, c)| {
                            s == a.sheet
                                && (a.row1..=a.row2).contains(&r)
                                && (a.col1..=a.col2).contains(&c)
                        })
                    })
            })
            .map(|(p, _)| *p)
            .collect();
        if added.is_empty() {
            return out;
        }
        out.extend(added);
    }
}

/// シートの部品ごとの、番地 → `<c>` の要素そのもの。
fn raw_cells(bytes: &[u8]) -> BTreeMap<(String, String), String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
    let mut out = BTreeMap::new();
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).expect("entry");
        let part = f.name().expect("name").into_owned();
        if !part.starts_with("xl/worksheets/") || !part.ends_with(".xml") {
            continue;
        }
        let mut xml = String::new();
        f.read_to_string(&mut xml).expect("utf-8");
        // 要素の接頭辞は保存で外れる（D-212）ので、外してから比べる
        if let Some(prefix) = xml
            .split_once(":worksheet ")
            .and_then(|(head, _)| head.rsplit_once('<'))
            .map(|(_, p)| p.to_string())
        {
            xml = xml
                .replace(&format!("<{prefix}:"), "<")
                .replace(&format!("</{prefix}:"), "</");
        }
        for piece in xml.split("<c ").skip(1) {
            let Some(gt) = piece.find('>') else { continue };
            let end = match piece[..gt].ends_with('/') {
                true => gt + 1,
                false => piece.find("</c>").map_or(piece.len(), |e| e + 4),
            };
            let tag = format!(" {}", &piece[..gt]);
            if let Some(r) = tag.split(" r=\"").nth(1).and_then(|s| s.split('"').next()) {
                out.insert((part.clone(), r.to_string()), piece[..end].to_string());
            }
        }
    }
    out
}

/// 変わったマスの番地（`値` は開き直した値・式・型、`XML` は保存した `<c>`）。
fn changed_cells(src: &[u8]) -> Result<Vec<String>, String> {
    let open = |b: &[u8]| open_bytes(b).map_err(|e| format!("開けない: {e:?}"));
    let before = open(src)?;
    // 使っている範囲の2つ先（どの式も読まない空きマス。行全体・列全体の参照にも入りにくい）
    let dims = before.sheet_dims(0);
    let (row, col) = ((dims.0 + 2).min(1_048_576), (dims.1 + 2).min(16_384));
    let edited = (0, row, col);
    let mut wb = open(src)?;
    wb.set_input(0, row, col, "7")
        .map_err(|e| format!("入力できない: {e:?}"))?;
    let out = save_xlsx_preserving(src, &wb).map_err(|e| format!("保存できない: {e:?}"))?;
    let after = open(&out)?;

    let mut skip = volatile_cells(&before);
    skip.insert(edited);
    let mut diffs = Vec::new();
    if before.sheet_names() != after.sheet_names() {
        diffs.push("シートの並び".to_string());
    }
    for &p in cells(&before).union(&cells(&after)) {
        if !skip.contains(&p)
            && (before.value(p.0, p.1, p.2) != after.value(p.0, p.1, p.2)
                || before.cell_input(p.0, p.1, p.2) != after.cell_input(p.0, p.1, p.2))
        {
            diffs.push(format!("値 {}", name(p)));
        }
    }
    // 番地だけで除く（シートが違う同じ番地も除く）
    let skip: HashSet<String> = skip
        .iter()
        .map(|&(_, r, c)| format!("{}{r}", letters(c)))
        .collect();
    let (old, new) = (raw_cells(src), raw_cells(&out));
    let keys: BTreeSet<_> = old.keys().chain(new.keys()).collect();
    for k in keys {
        if !skip.contains(&k.1) && old.get(k) != new.get(k) {
            diffs.push(format!("XML {} {}", k.0, k.1));
        }
    }
    Ok(diffs)
}

/// 新しい表の sheet1 の sheetData を差し替えた .xlsx。
fn book(rows: &str) -> Vec<u8> {
    let base = save_xlsx_new(&new_workbook().expect("new")).expect("save");
    let mut src = zip::ZipArchive::new(Cursor::new(base)).expect("zip");
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..src.len() {
        let mut f = src.by_index(i).expect("entry");
        let part = f.name().expect("name").into_owned();
        let mut body = String::new();
        f.read_to_string(&mut body).expect("read");
        if part == "xl/worksheets/sheet1.xml" {
            let a = body.find("<sheetData").expect("sheetData");
            let b = a + body[a..].find('>').expect(">") + 1;
            let end = if body[..b].ends_with("/>") {
                b
            } else {
                body.find("</sheetData>").expect("end") + "</sheetData>".len()
            };
            body.replace_range(a..end, &format!("<sheetData>{rows}</sheetData>"));
        }
        out.start_file(part, zip::write::SimpleFileOptions::default())
            .expect("start");
        out.write_all(body.as_bytes()).expect("write");
    }
    out.finish().expect("finish").into_inner()
}

#[test]
fn editing_an_empty_cell_changes_no_other_cell() {
    let src = book(concat!(
        r#"<row r="1"><c r="A1"><v>1</v></c><c r="B1"><v>2</v></c>"#,
        r#"<c r="C1" t="str"><f>" x"&amp;""</f><v xml:space="preserve"> x</v></c>"#,
        r#"<c r="D1" t="str"><f>""</f><v/></c>"#,
        r#"<c r="E1"><f>SUM(OFFSET(A1:B2,0,0,1,))</f><v>3</v></c>"#,
        r#"<c r="F1"><f>SUM(OFFSET(A1:B2,0,0,,))</f><v>10</v></c>"#,
        r#"<c r="G1"><f>SUMIF(A1:A3,C10:D10,B1)</f><v>1.5</v></c>"#,
        r#"<c r="H1"><f>VLOOKUP(4,A:B,2,FALSE)</f><v>3</v></c>"#,
        r#"<c r="I1"><f>RAND()</f><v>0.5</v></c><c r="J1"><f>I1*2</f><v>1</v></c>"#,
        r#"<c r="K1"><f>J1+A1</f><v>2</v></c></row>"#,
        r#"<row r="2"><c r="A2"><v>4</v></c><c r="B2"><v>3</v></c></row>"#,
    ));
    let diffs = on_calc_stack(|| changed_cells(&src))
        .expect("no panic")
        .expect("round trip");
    assert!(diffs.is_empty(), "{diffs:?}");
}

#[test]
fn every_book_in_the_folder_changes_no_other_cell() {
    let Ok(dir) = std::env::var("PPEW_UNCHANGED_DIR") else {
        return;
    };
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .expect("folder")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "xlsx"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty());
    let mut bad = 0;
    for p in &paths {
        let src = std::fs::read(p).expect("read");
        let result = on_calc_stack(|| changed_cells(&src))
            .unwrap_or_else(|_| Err("計算が止まった".to_string()));
        let file = p.file_name().unwrap_or_default().to_string_lossy();
        match result {
            Ok(d) if d.is_empty() => eprintln!("{file}: 変化なし"),
            Ok(d) => {
                bad += 1;
                eprintln!("{file}: {}件 {:?}", d.len(), &d[..d.len().min(30)]);
            }
            Err(e) => {
                bad += 1;
                eprintln!("{file}: {e}");
            }
        }
    }
    assert_eq!(bad, 0, "{}冊中", paths.len());
}

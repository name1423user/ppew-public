//! AC-029: 壊れた・危ないファイルを開いても落ちず、Result で断る。バイト列はテスト内で組む。

use ppew_core::package::OpenError as PkgErr;
use ppew_sml::{
    OpenError, SmlLimits, Value, check_formula, on_calc_stack, open_xlsx_bytes,
    open_xlsx_bytes_with,
};
use std::io::{Cursor, Read, Write};
use zip::write::SimpleFileOptions;

fn base() -> Vec<u8> {
    let p = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/calc_basic.xlsx"
    );
    std::fs::read(p).expect("見本を読めない")
}

/// 見本の部品を `edit` で差し替え・追加した zip を作る。
fn build(edit: impl FnOnce(&mut Vec<(String, Vec<u8>)>)) -> Vec<u8> {
    build_from(base(), edit)
}

/// `orig` の部品を `edit` で差し替え・追加した zip を作る。
fn build_from(orig: Vec<u8>, edit: impl FnOnce(&mut Vec<(String, Vec<u8>)>)) -> Vec<u8> {
    let mut z = zip::ZipArchive::new(Cursor::new(orig)).expect("zip");
    let mut parts = Vec::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).expect("entry");
        let mut d = Vec::new();
        f.read_to_end(&mut d).expect("read");
        parts.push((f.name().expect("name").into_owned(), d));
    }
    edit(&mut parts);
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, d) in parts {
        w.start_file(n, SimpleFileOptions::default())
            .expect("start");
        w.write_all(&d).expect("write");
    }
    w.finish().expect("finish").into_inner()
}

fn with_sheet(sheet_data: &str, extra: &str) -> Vec<u8> {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">{extra}<sheetData>{sheet_data}</sheetData></worksheet>"#
    );
    build(|p| {
        for (n, d) in p.iter_mut() {
            if n == "xl/worksheets/sheet1.xml" {
                *d = xml.clone().into_bytes();
            }
        }
    })
}

fn err(bytes: &[u8]) -> Option<OpenError> {
    open_xlsx_bytes(bytes).err()
}

#[test]
fn base_opens() {
    assert!(err(&base()).is_none());
}

#[test]
fn empty_garbage_and_text_with_xlsx_extension() {
    for b in [&b""[..], b"hello,world\n1,2\n", b"PK\x03\x04", &[0u8; 64]] {
        assert!(matches!(
            err(b),
            Some(OpenError::Package(PkgErr::InvalidZip))
        ));
    }
}

#[test]
fn truncated_and_bitflipped_never_panic() {
    let b = base();
    for n in (0..b.len()).step_by(7) {
        assert!(err(&b[..n]).is_some(), "切り詰め {n}");
    }
    for i in (0..b.len()).step_by(11) {
        let mut c = b.clone();
        c[i] ^= 0xFF;
        let _ = err(&c); // 開けても断ってもよい。落ちないこと
    }
}

#[test]
fn zip_bomb_by_ratio() {
    // 2 MiB のゼロ（圧縮後は数KB）: 1 MiB 超で展開率 100 倍超
    let bomb = build(|p| p.push(("xl/bomb.bin".into(), vec![0u8; 2 << 20])));
    assert!(bomb.len() < 20_000);
    assert!(matches!(
        err(&bomb),
        Some(OpenError::Package(PkgErr::RatioTooHigh))
    ));
}

#[test]
fn entry_count_exact_and_one_over() {
    let n_base = 7;
    let make = |total: usize| {
        build(|p| {
            for i in 0..total - n_base {
                p.push((format!("xl/extra/{i}.bin"), vec![]));
            }
        })
    };
    assert!(err(&make(10_000)).is_none());
    assert!(matches!(
        err(&make(10_001)),
        Some(OpenError::Package(PkgErr::TooManyParts))
    ));
}

#[test]
fn dtd_and_broken_xml_rejected() {
    let dtd = build(|p| {
        for (n, d) in p.iter_mut() {
            if n == "xl/sharedStrings.xml" {
                *d = br#"<?xml version="1.0"?><!DOCTYPE x [<!ENTITY a "b">]><sst/>"#.to_vec();
            }
        }
    });
    assert!(matches!(
        err(&dtd),
        Some(OpenError::Package(PkgErr::DtdForbidden))
    ));
    assert!(err(&with_sheet("<row r=\"1\"><c r=\"A1\"", "")).is_some());
}

#[test]
fn rows_exact_and_one_over() {
    let ok = with_sheet(r#"<row r="1048576"><c r="A1048576"><v>1</v></c></row>"#, "");
    assert!(err(&ok).is_none());
    for r in ["1048577", "99999999999999999999999999"] {
        let bad = with_sheet(&format!(r#"<row r="{r}"><c r="A1"><v>1</v></c></row>"#), "");
        assert!(matches!(err(&bad), Some(OpenError::TooManyRows)), "{r}");
    }
    let bad = with_sheet(r#"<row r="1"><c r="A1048577"><v>1</v></c></row>"#, "");
    assert!(matches!(err(&bad), Some(OpenError::TooManyRows)));
}

#[test]
fn cols_exact_and_one_over() {
    let ok = with_sheet(r#"<row r="1"><c r="XFD1"><v>1</v></c></row>"#, "");
    assert!(err(&ok).is_none());
    let bad = with_sheet(r#"<row r="1"><c r="XFE1"><v>1</v></c></row>"#, "");
    assert!(matches!(err(&bad), Some(OpenError::TooManyCols)));
    let bad = with_sheet(r#"<row r="1"><c r="ZZZZZZZZZZZZZZZZZZZZZ1"/></row>"#, "");
    assert!(matches!(err(&bad), Some(OpenError::TooManyCols)));
}

#[test]
fn dimension_exact_and_one_over() {
    let d = |r: &str| with_sheet("", &format!(r#"<dimension ref="{r}"/>"#));
    assert!(err(&d("A1:XFD1048576")).is_none());
    assert!(matches!(
        err(&d("A1:XFD1048577")),
        Some(OpenError::TooManyRows)
    ));
    assert!(matches!(
        err(&d("A1:XFE1048576")),
        Some(OpenError::TooManyCols)
    ));
}

#[test]
fn cells_exact_and_one_over() {
    let l = SmlLimits {
        max_cells: 3,
        ..SmlLimits::default()
    };
    let cells = |n: usize| {
        let c: String = (1..=n)
            .map(|i| format!(r#"<c r="A{i}"><v>1</v></c>"#))
            .collect();
        with_sheet(&format!(r#"<row r="1">{c}</row>"#), "")
    };
    assert!(open_xlsx_bytes_with(&cells(3), &l).is_ok());
    assert!(matches!(
        open_xlsx_bytes_with(&cells(4), &l).err(),
        Some(OpenError::TooManyCells)
    ));
}

#[test]
fn shared_strings_exact_and_one_over() {
    let l = SmlLimits {
        max_cells: 2,
        ..SmlLimits::default()
    };
    // シートを空にして sst だけを見る
    let only_sst = |n: usize| {
        let si = "<si><t>x</t></si>".repeat(n);
        build(|p| {
            for (nm, d) in p.iter_mut() {
                if nm == "xl/sharedStrings.xml" {
                    *d = format!(
                        r#"<?xml version="1.0"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">{si}</sst>"#
                    )
                    .into_bytes();
                } else if nm == "xl/worksheets/sheet1.xml" {
                    *d = br#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/></worksheet>"#.to_vec();
                }
            }
        })
    };
    assert!(open_xlsx_bytes_with(&only_sst(2), &l).is_ok());
    assert!(matches!(
        open_xlsx_bytes_with(&only_sst(3), &l).err(),
        Some(OpenError::TooManyCells)
    ));
}

fn formula_sheet(f: &str) -> Vec<u8> {
    with_sheet(
        &format!(r#"<row r="1"><c r="A1"><f>{f}</f><v>0</v></c></row>"#),
        "",
    )
}

#[test]
fn formula_depth_exact_and_one_over() {
    let nest = |n: usize| format!("{}1{}", "(".repeat(n), ")".repeat(n));
    assert!(err(&formula_sheet(&nest(64))).is_none());
    assert!(matches!(
        err(&formula_sheet(&nest(65))),
        Some(OpenError::FormulaTooComplex)
    ));
    // 数万段でも落ちない
    assert!(matches!(
        err(&formula_sheet(&nest(50_000))),
        Some(OpenError::FormulaTooComplex)
    ));
}

#[test]
fn formula_length_exact_and_one_over() {
    // 演算子の上限に掛からない形で 8192 文字
    let exact = format!("SUM({}1)", "1,".repeat(4093));
    assert_eq!(exact.len(), 8192);
    assert!(!matches!(
        err(&formula_sheet(&exact)),
        Some(OpenError::FormulaTooComplex)
    ));
    let over = format!("{exact},");
    assert!(matches!(
        err(&formula_sheet(&over)),
        Some(OpenError::FormulaTooComplex)
    ));
}

#[test]
fn formula_ops_exact_and_one_over() {
    let l = SmlLimits {
        max_formula_ops: 3,
        ..SmlLimits::default()
    };
    let open = |f: &str| open_xlsx_bytes_with(&formula_sheet(f), &l).err();
    // 2項の演算子・単項のマイナス・%・連結（XML では &amp;）・比較（&lt; &gt;）を同じに数える
    for (exact, over) in [
        ("1+1-1*1", "1+1-1*1/1"),
        ("---1", "----1"),
        ("1%%%", "1%%%%"),
        ("1&amp;1&amp;1&amp;1", "1&amp;1&amp;1&amp;1&amp;1"),
        ("1&lt;1&gt;1=1", "1&lt;&gt;1&gt;=1"),
    ] {
        assert!(open(exact).is_none(), "{exact}");
        assert!(
            matches!(open(over), Some(OpenError::FormulaTooComplex)),
            "{over}"
        );
    }
    // 文字列リテラルの中は数えない。入力の先頭の `=` も数えない
    assert!(open("LEN(&quot;++++++&quot;)+1").is_none());
    assert!(check_formula("=1+1+1+1", &l).is_ok());
    assert!(check_formula("=1+1+1+1+1", &l).is_err());
    // 既定は 1,024
    assert_eq!(SmlLimits::default().max_formula_ops, 4095);
}

#[test]
fn cond_format_formulas_are_checked() {
    let l = SmlLimits {
        max_formula_ops: 3,
        ..SmlLimits::default()
    };
    let cf = |rule: &str| {
        let b = with_sheet(
            r#"<row r="1"><c r="A1"><v>1</v></c></row>"#,
            &format!(r#"<conditionalFormatting sqref="A1">{rule}</conditionalFormatting>"#),
        );
        open_xlsx_bytes_with(&b, &l).err()
    };
    let expr = |f: &str| {
        format!(
            r#"<cfRule type="expression" dxfId="0" priority="1"><formula>{f}</formula></cfRule>"#
        )
    };
    assert!(cf(&expr("A1+1+1+1")).is_none());
    assert!(matches!(
        cf(&expr("A1+1+1+1+1")),
        Some(OpenError::FormulaTooComplex)
    ));
    let scale = |v: &str| {
        format!(
            r#"<cfRule type="colorScale" priority="1"><colorScale><cfvo type="formula" val="{v}"/><cfvo type="max"/><color rgb="FFFF0000"/><color rgb="FF00FF00"/></colorScale></cfRule>"#
        )
    };
    assert!(cf(&scale("1+1+1+1")).is_none());
    assert!(matches!(
        cf(&scale("1+1+1+1+1")),
        Some(OpenError::FormulaTooComplex)
    ));
}

/// 上限ちょうどの数式は大きなスタックのスレッド（on_calc_stack）で開く・入力・計算・捨てる。
/// テストのスレッド（2MB）では debug で約 280 段からあふれる。
#[test]
fn formula_ops_at_default_limit_run_on_calc_stack() {
    let n = SmlLimits::default().max_formula_ops;
    let r = on_calc_stack(|| {
        let sum = format!("{}1", "1+".repeat(n));
        let mut wb = open_xlsx_bytes(&formula_sheet(&sum)).expect("ちょうどは開ける");
        wb.recalculate().expect("計算");
        let mut got = vec![wb.value(0, 1, 1)];
        // 入れ子 64 段の式は、長さの上限に入る足し算の数にする
        let m = 3903.min(n - 64);
        let nest = format!(
            "{}1{}{}",
            "SUM(-".repeat(64),
            "+1".repeat(m),
            ")".repeat(64)
        );
        for (i, f) in [
            format!("={}1", "-".repeat(n)),
            format!("=1{}", "%".repeat(n)),
            format!("={nest}"),
            format!("=1{}", "&1".repeat(n)),
        ]
        .iter()
        .enumerate()
        {
            wb.set_input(0, 2 + i as i32, 1, f)
                .expect("ちょうどは入力できる");
            got.push(wb.value(0, 2 + i as i32, 1));
        }
        let over = format!("={}1", "-".repeat(n + 1));
        let refused = wb.set_input(0, 9, 1, &over).is_err();
        let sum_over = format!("{}1", "1+".repeat(n + 1));
        let open_over = open_xlsx_bytes(&formula_sheet(&sum_over)).err();
        drop(wb);
        (got, refused, open_over)
    })
    .expect("計算のスレッド");
    assert_eq!(r.0[0], Value::Number((n + 1) as f64));
    assert_eq!(r.0[1], Value::Number(-1.0)); // 4,095 個のマイナスは奇数
    assert!(matches!(r.0[2], Value::Number(v) if v == 0.01f64.powi(n as i32)));
    // 内側は -1 に 3903 を足して 3902、外の 63 回の SUM(- で符号が変わる
    assert_eq!(r.0[3], Value::Number(-3902.0));
    assert_eq!(r.0[4], Value::Text("1".repeat(n + 1)));
    assert!(r.1, "1つ超えは入力を断る");
    assert!(matches!(r.2, Some(OpenError::FormulaTooComplex)));
}

#[test]
fn calc_stack_reports_panic() {
    assert!(on_calc_stack(|| 7).is_ok_and(|v| v == 7));
    assert!(on_calc_stack(|| -> u8 { panic!("x") }).is_err());
}

#[test]
fn parens_inside_string_literal_not_counted() {
    let s = format!("LEN(&quot;{}&quot;)", "(".repeat(100));
    assert!(err(&formula_sheet(&s)).is_none());
}

#[test]
fn typed_formula_limits() {
    let mut wb = open_xlsx_bytes(&base()).expect("開ける");
    let nest = |n: usize| format!("={}1{}", "(".repeat(n), ")".repeat(n));
    assert!(wb.set_input(0, 20, 1, &nest(64)).is_ok());
    assert!(wb.set_input(0, 21, 1, &nest(65)).is_err());
    assert!(wb.set_input(0, 22, 1, &nest(100_000)).is_err());
}

#[test]
fn external_links_are_not_followed() {
    let b = build(|p| {
        p.push((
            "xl/externalLinks/externalLink1.xml".into(),
            br#"<externalLink xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"/>"#
                .to_vec(),
        ));
        p.push((
            "xl/externalLinks/_rels/externalLink1.xml.rels".into(),
            br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLinkPath" Target="http://127.0.0.1:9/x.xlsx" TargetMode="External"/></Relationships>"#.to_vec(),
        ));
    });
    assert!(err(&b).is_none());
}

// ---- 保存（SH-M5-5s1）: 意地の悪い XML でも panic せず、編集を落とさない ----

fn sheet_part(out: &[u8], name: &str) -> Vec<u8> {
    let mut z = zip::ZipArchive::new(Cursor::new(out)).expect("zip");
    let mut d = Vec::new();
    z.by_name(name)
        .expect("part")
        .read_to_end(&mut d)
        .expect("read");
    d
}

/// A1 を 42 にして保存した .xlsx を返す。
fn save_with_a1(orig: &[u8]) -> Vec<u8> {
    let mut wb = open_xlsx_bytes(orig).expect("開ける");
    wb.set_input(0, 1, 1, "42").expect("入力できる");
    ppew_sml::save_xlsx_preserving(orig, &wb).expect("保存できる")
}

/// A1 を 42 にして保存し、開き直した A1 の文字と保存したシートの XML を返す。
fn edit_a1_and_save(orig: &[u8]) -> (String, String) {
    let out = save_with_a1(orig);
    let again = open_xlsx_bytes(&out).expect("開き直せる");
    let xml = String::from_utf8(sheet_part(&out, "xl/worksheets/sheet1.xml")).expect("UTF-8");
    (again.cell_text(0, 1, 1), xml)
}

const ROW1: &str = r#"<row r="1"><c r="A1"><v>10</v></c></row>"#;

#[test]
fn save_close_tag_in_comment_before_sheet_data_does_not_panic() {
    // 前は `</sheetData>` を先頭から探し、コメント内のものを拾って範囲が逆になり panic した
    let (a1, xml) = edit_a1_and_save(&with_sheet(ROW1, "<!-- </sheetData> -->"));
    assert_eq!(a1, "42");
    assert!(
        xml.contains(concat!(
            r#"<!-- </sheetData> --><sheetData><row r="1"><c r="A1"><v>42</v></c></row>"#,
            "</sheetData>"
        )),
        "{xml}"
    );
}

#[test]
fn save_sheet_data_in_comment_does_not_swallow_edit() {
    // 前はコメント内の `<sheetData/>` を開いてそこへ書き、編集が消えた
    let (a1, xml) = edit_a1_and_save(&with_sheet(
        ROW1,
        "<!-- <sheetData/> --><?x <sheetData/> ?>",
    ));
    assert_eq!(a1, "42");
    assert!(
        xml.contains("<!-- <sheetData/> --><?x <sheetData/> ?><sheetData><row r=\"1\">"),
        "{xml}"
    );
}

#[test]
fn save_rows_and_cells_in_comments_are_skipped() {
    let data = concat!(
        r#"<!-- <row r="1"><c r="A1"><v>0</v></c></row> -->"#,
        r#"<row r="1"><!-- <c r="A1"></c> --><c r="A1" t="inlineStr"><is><t><![CDATA[</c></row>]]></t></is></c></row>"#
    );
    let (a1, xml) = edit_a1_and_save(&with_sheet(data, ""));
    assert_eq!(a1, "42");
    assert!(
        xml.contains(concat!(
            r#"<sheetData><!-- <row r="1"><c r="A1"><v>0</v></c></row> -->"#,
            r#"<row r="1"><!-- <c r="A1"></c> --><c r="A1"><v>42</v></c></row></sheetData>"#
        )),
        "{xml}"
    );
}

#[test]
fn save_unclosed_comment_is_an_error_not_a_panic() {
    // 開けるが保存で範囲を決められない形は Err（Broken）で返す
    let mut wb = open_xlsx_bytes(&with_sheet(ROW1, "")).expect("開ける");
    wb.set_input(0, 1, 1, "42").expect("入力できる");
    let bad = with_sheet(ROW1, "<!-- ");
    assert!(matches!(
        ppew_sml::save_xlsx_preserving(&bad, &wb),
        Err(ppew_sml::SaveError::Broken(_))
    ));
}

#[test]
fn save_chartsheet_before_worksheet_keeps_sheet_numbers() {
    // グラフシートは IronCalc のシートにならない。前は部品の並びが1つずれ、グラフシートへ書こうとした
    const CHART: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?><chartsheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetViews><sheetView workbookViewId="0"/></sheetViews></chartsheet>"#;
    let orig = build(|p| {
        for (n, d) in p.iter_mut() {
            let s = String::from_utf8(d.clone()).expect("UTF-8");
            let s = match n.as_str() {
                "xl/workbook.xml" => s.replace(
                    "<sheets>",
                    r#"<sheets><sheet name="Chart1" sheetId="9" r:id="rId9"/>"#,
                ).replace(
                    "</sheets>",
                    r#"</sheets><definedNames><definedName name="_xlnm.Print_Area" localSheetId="1">Sheet1!$B$2:$C$3</definedName></definedNames>"#,
                ),
                "xl/_rels/workbook.xml.rels" => s.replace(
                    "</Relationships>",
                    r#"<Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chartsheet" Target="chartsheets/sheet1.xml"/></Relationships>"#,
                ),
                "[Content_Types].xml" => s.replace(
                    "</Types>",
                    r#"<Override PartName="/xl/chartsheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.chartsheet+xml"/></Types>"#,
                ),
                _ => continue,
            };
            *d = s.into_bytes();
        }
        p.push(("xl/chartsheets/sheet1.xml".into(), CHART.to_vec()));
    });
    let wb = open_xlsx_bytes(&orig).expect("開ける");
    assert_eq!(wb.sheet_names(), ["Sheet1"]);
    // localSheetId="1" は <sheets> の2つ目（グラフシートも数える）＝ Sheet1
    assert_eq!(wb.print_setup(0).print_area, Some((1, 1, 2, 2)));
    let (a1, xml) = edit_a1_and_save(&orig);
    assert_eq!(a1, "42");
    assert!(xml.contains(r#"<c r="A1"><v>42</v></c>"#), "{xml}");
    assert_eq!(
        sheet_part(&save_with_a1(&orig), "xl/chartsheets/sheet1.xml"),
        CHART
    );
}

// ---- SH-M5-5s2: IronCalc が読む部品を同じ解決規則で全部見る ----

const RT: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// 見本の部品の文字を `edit(名前, 中身)` で書き換え、`add` を足す。
fn patched(edit: impl Fn(&str, String) -> String, add: &[(&str, &[u8])]) -> Vec<u8> {
    build(|p| {
        for (n, d) in p.iter_mut() {
            let s = String::from_utf8(d.clone()).expect("UTF-8");
            *d = edit(n, s).into_bytes();
        }
        for (n, d) in add {
            p.push((n.to_string(), d.to_vec()));
        }
    })
}

/// 1 行に `n` セルのシート。
fn sheet_of(n: usize) -> Vec<u8> {
    let c: String = (1..=n)
        .map(|i| format!(r#"<c r="A{i}"><v>1</v></c>"#))
        .collect();
    format!(r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1">{c}</row></sheetData></worksheet>"#).into_bytes()
}

fn open_l(b: &[u8], l: &SmlLimits) -> Option<OpenError> {
    open_xlsx_bytes_with(b, l).err()
}

fn cells(n: u64) -> SmlLimits {
    SmlLimits {
        max_cells: n,
        ..SmlLimits::default()
    }
}

fn is_broken(e: Option<OpenError>) -> bool {
    matches!(e, Some(OpenError::Xlsx(_)))
}

fn rels_edit(n: &str, s: String, from: &str, to: &str) -> String {
    match n {
        "xl/_rels/workbook.xml.rels" => s.replace(from, to),
        _ => s,
    }
}

#[test]
fn h1_sheet_outside_xl_worksheets_is_scanned() {
    // 前は xl/worksheets/ の下だけを見ていた。IronCalc は `/` 始まりの Target をそのまま読む
    let s = sheet_of(4);
    let b = patched(
        |n, s| {
            rels_edit(
                n,
                s,
                "Target=\"worksheets/sheet1.xml\"",
                "Target=\"/data/worksheets/s.xml\"",
            )
        },
        &[("data/worksheets/s.xml", &s)],
    );
    assert!(open_l(&b, &cells(4)).is_none());
    assert!(matches!(
        open_l(&b, &cells(3)),
        Some(OpenError::TooManyCells)
    ));
}

#[test]
fn h1_sheet_path_without_worksheets_folder_is_refused_not_panicked() {
    let s = sheet_of(1);
    let b = patched(
        |n, s| rels_edit(n, s, "Target=\"worksheets/sheet1.xml\"", "Target=\"s.xml\""),
        &[("xl/s.xml", &s)],
    );
    assert!(is_broken(err(&b)));
}

#[test]
fn h1_prefixed_target_does_not_fool_the_guard() {
    // x:Target は IronCalc が見ない。見るのは接頭辞の無い Target（30セルのシート）
    let s = sheet_of(30);
    let b = patched(
        |n, s| {
            rels_edit(
                n,
                s,
                "Target=\"worksheets/sheet1.xml\"",
                "x:Target=\"worksheets/sheet1.xml\" Target=\"worksheets/big.xml\"",
            )
            .replace("<Relationships ", "<Relationships xmlns:x=\"urn:x\" ")
        },
        &[("xl/worksheets/big.xml", &s)],
    );
    assert!(open_l(&b, &cells(30)).is_none());
    assert!(matches!(
        open_l(&b, &cells(29)),
        Some(OpenError::TooManyCells)
    ));
}

#[test]
fn h1_missing_relationship_is_refused_not_panicked() {
    let b = patched(
        |n, s| match n {
            "xl/workbook.xml" => s.replace("r:id=\"rId1\"", "r:id=\"rId77\""),
            _ => s,
        },
        &[],
    );
    assert!(is_broken(err(&b)));
}

/// 2つ目のシート（r:id は `rid`）と、関係 `extra_rel` を足したブック。
fn two_sheets(extra_rel: &str, rid: &str) -> Vec<u8> {
    patched(
        |n, s| match n {
            "xl/workbook.xml" => s.replace(
                "</sheets>",
                &format!(r#"<sheet name="S2" sheetId="2" r:id="{rid}"/></sheets>"#),
            ),
            "xl/_rels/workbook.xml.rels" => {
                s.replace("</Relationships>", &format!("{extra_rel}</Relationships>"))
            }
            _ => s,
        },
        &[],
    )
}

#[test]
fn h2_same_part_for_two_sheets_is_refused() {
    // 同じ関係を2つのシートが指す（検査は1回、IronCalc は2回読む）
    assert!(is_broken(err(&two_sheets("", "rId1"))));
    // 別の関係が同じ部品を指す（大文字小文字違いも同じ部品）
    for t in [
        "worksheets/sheet1.xml",
        "worksheets/Sheet1.xml",
        "/xl/worksheets/sheet1.xml",
    ] {
        let rel = format!(r#"<Relationship Id="rId9" Type="{RT}/worksheet" Target="{t}"/>"#);
        assert!(is_broken(err(&two_sheets(&rel, "rId9"))), "{t}");
    }
    // 関係の Id の重複（IronCalc は後勝ち）
    let dup = format!(
        r#"<Relationship Id="rId1" Type="{RT}/worksheet" Target="worksheets/sheet1.xml"/>"#
    );
    assert!(is_broken(err(&two_sheets(&dup, "rId1"))));
}

/// グラフシートの `<sheet>` を `k` 個足し、`</sheets>` の後に `names` を置いたブック
/// （グラフシートは IronCalc が読まないので部品は要らない）。
fn with_chart_sheets(k: usize, names: &str) -> Vec<u8> {
    patched(
        |n, s| {
            match n {
            "xl/workbook.xml" => {
                let extra: String = (0..k)
                    .map(|i| format!(r#"<sheet name="C{i}" sheetId="{}" r:id="rId9"/>"#, 100 + i))
                    .collect();
                s.replace("</sheets>", &format!("{extra}</sheets>{names}"))
            }
            "xl/_rels/workbook.xml.rels" => s.replace(
                "</Relationships>",
                &format!(r#"<Relationship Id="rId9" Type="{RT}/chartsheet" Target="chartsheets/c.xml"/></Relationships>"#),
            ),
            _ => s,
        }
        },
        &[],
    )
}

#[test]
fn h2_sheet_count_exact_and_one_over() {
    let l = SmlLimits {
        max_sheets: 3,
        ..SmlLimits::default()
    };
    assert!(open_l(&with_chart_sheets(2, ""), &l).is_none());
    assert!(matches!(
        open_l(&with_chart_sheets(3, ""), &l),
        Some(OpenError::TooManySheets)
    ));
}

fn names(fs: &[&str], local: &str) -> String {
    let n: String = fs
        .iter()
        .enumerate()
        .map(|(i, f)| format!(r#"<definedName name="n{i}"{local}>{f}</definedName>"#))
        .collect();
    format!("<definedNames>{n}</definedNames>")
}

#[test]
fn h2_sheets_times_names_exact_and_one_over() {
    // シート 2（Sheet1 とグラフシート）× 名前 15 = 30。セルは 20
    let b = with_chart_sheets(1, &names(&["Sheet1!$A$1"; 15], ""));
    assert!(open_l(&b, &cells(30)).is_none());
    assert!(matches!(
        open_l(&b, &cells(29)),
        Some(OpenError::TooManySheets)
    ));
}

#[test]
fn h4_defined_name_formula_exact_and_one_over() {
    let l = SmlLimits {
        max_formula_depth: 2,
        ..SmlLimits::default()
    };
    let with = |f: &str| with_chart_sheets(0, &names(&[f], ""));
    assert!(open_l(&with("((1))"), &l).is_none());
    assert!(matches!(
        open_l(&with("(((1)))"), &l),
        Some(OpenError::FormulaTooComplex)
    ));
    assert!(matches!(
        open_l(&with("<![CDATA[(((1)))]]>"), &l),
        Some(OpenError::FormulaTooComplex)
    ));
    // 数万段でも落ちない（IronCalc が名前を読み直す前に断る）
    let deep = format!("{}1{}", "(".repeat(50_000), ")".repeat(50_000));
    assert!(matches!(
        err(&with(&deep)),
        Some(OpenError::FormulaTooComplex)
    ));
}

#[test]
fn h4_local_sheet_id_out_of_range_is_refused_not_panicked() {
    // localSheetId は全 <sheet> の番号（グラフシートも数える）。2つなら 1 まで
    let with = |i: usize| {
        with_chart_sheets(
            1,
            &names(&["Sheet1!$A$1"], &format!(r#" localSheetId="{i}""#)),
        )
    };
    assert!(err(&with(1)).is_none());
    assert!(is_broken(err(&with(2))));
}

#[test]
fn h4_names_without_worksheets_are_refused_not_panicked() {
    let b = patched(
        |n, s| {
            match n {
            "xl/workbook.xml" => s.replace("r:id=\"rId1\"", "r:id=\"rId9\"").replace(
                "</sheets>",
                r#"</sheets><definedNames><definedName name="a">1</definedName></definedNames>"#,
            ),
            "xl/_rels/workbook.xml.rels" => s.replace(
                "</Relationships>",
                &format!(r#"<Relationship Id="rId9" Type="{RT}/chartsheet" Target="chartsheets/c.xml"/></Relationships>"#),
            ),
            _ => s,
        }
        },
        &[],
    );
    assert!(is_broken(err(&b)));
}

#[test]
fn h3_array_formula_area_counts_even_when_empty() {
    // 起点の <c> 1つ + 範囲 A1:A3 の 3 = 4。シートの他のセルは無い
    let b = with_sheet(
        r#"<row r="1"><c r="A1"><f t="array" ref="A1:A3"/></c></row>"#,
        "",
    );
    assert!(open_l(&b, &cells(4)).is_none());
    assert!(matches!(
        open_l(&b, &cells(3)),
        Some(OpenError::TooManyCells)
    ));
    let all = with_sheet(
        r#"<row r="1"><c r="A1"><f t="array" ref="A1:XFD1048576"/></c></row>"#,
        "",
    );
    assert!(matches!(err(&all), Some(OpenError::TooManyCells)));
}

#[test]
fn merged_area_counts() {
    let m = |r: &str| {
        let xml = format!(
            r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/><mergeCells count="1"><mergeCell ref="{r}"/></mergeCells></worksheet>"#
        );
        patched(
            |n, s| match n {
                "xl/worksheets/sheet1.xml" => xml.clone(),
                _ => s,
            },
            &[],
        )
    };
    assert!(open_l(&m("A1:B2"), &cells(4)).is_none());
    assert!(matches!(
        open_l(&m("A1:B2"), &cells(3)),
        Some(OpenError::TooManyCells)
    ));
    assert!(matches!(
        err(&m("A1:XFD1048576")),
        Some(OpenError::TooManyCells)
    ));
}

#[test]
fn cdata_formula_is_measured() {
    let nest = |n: usize| format!("<![CDATA[{}1{}]]>", "(".repeat(n), ")".repeat(n));
    assert!(err(&formula_sheet(&nest(64))).is_none());
    assert!(matches!(
        err(&formula_sheet(&nest(65))),
        Some(OpenError::FormulaTooComplex)
    ));
}

/// styles.xml の根の直下に `k` 段の入れ子を足す（根が1段目なので深さは 1 + k）。
fn deep_styles(k: usize) -> Vec<u8> {
    patched(
        |n, s| match n {
            "xl/styles.xml" => s.replacen(
                "<fonts",
                &format!("{}{}<fonts", "<x>".repeat(k), "</x>".repeat(k)),
                1,
            ),
            _ => s,
        },
        &[],
    )
}

#[test]
fn m2_xml_depth_exact_and_one_over() {
    let l = SmlLimits {
        max_xml_depth: 21,
        ..SmlLimits::default()
    };
    assert!(open_l(&deep_styles(20), &l).is_none());
    assert!(matches!(
        open_l(&deep_styles(21), &l),
        Some(OpenError::XmlTooDeep)
    ));
    // 既定の上限でも、スタックがあふれる前に断る
    assert!(matches!(
        err(&deep_styles(100_000)),
        Some(OpenError::XmlTooDeep)
    ));
}

#[test]
fn m2_parts_found_by_ironcalc_rules_are_checked() {
    // シートの関係の comments は、IronCalc が Target の先頭2文字を "xl" に置き換えて読む（拡張子は問わない）
    let rels = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{RT}/comments" Target="../c.bin"/></Relationships>"#
    );
    let with_comments = |body: &[u8]| {
        patched(
            |_, s| s,
            &[
                ("xl/worksheets/_rels/sheet1.xml.rels", rels.as_bytes()),
                ("xl/c.bin", body),
            ],
        )
    };
    let dtd = br#"<?xml version="1.0"?><!DOCTYPE x [<!ENTITY a "b">]><comments/>"#;
    assert!(matches!(
        err(&with_comments(dtd)),
        Some(OpenError::Package(PkgErr::DtdForbidden))
    ));
    let deep = format!(
        "<comments>{}{}</comments>",
        "<x>".repeat(300),
        "</x>".repeat(300)
    );
    assert!(matches!(
        err(&with_comments(deep.as_bytes())),
        Some(OpenError::XmlTooDeep)
    ));
    // Id の無い関係でも IronCalc は comments を読む
    let no_id = patched(
        |_, s| s,
        &[
            (
                "xl/worksheets/_rels/sheet1.xml.rels",
                rels.replace("Id=\"rId1\" ", "").as_bytes(),
            ),
            ("xl/c.bin", deep.as_bytes()),
        ],
    );
    assert!(matches!(err(&no_id), Some(OpenError::XmlTooDeep)));
    // DTD はどの XML 部品でも（IronCalc が読まない部品でも）断る
    let other = patched(|_, s| s, &[("customXml/item1.xml", dtd)]);
    assert!(matches!(
        err(&other),
        Some(OpenError::Package(PkgErr::DtdForbidden))
    ));
}

#[test]
fn save_name_on_sheet_after_chartsheet_follows_row_insert() {
    // localSheetId="1" はグラフシートの次の Sheet1。前は IronCalc のシート番号として引き、名前を見失っていた
    let b = patched(
        |n, s| {
            match n {
            "xl/workbook.xml" => s
                .replace(
                    "<sheets>",
                    r#"<sheets><sheet name="Chart1" sheetId="9" r:id="rId9"/>"#,
                )
                .replace(
                    "</sheets>",
                    r#"</sheets><definedNames><definedName name="Top" localSheetId="1">Sheet1!$A$2</definedName></definedNames>"#,
                ),
            "xl/_rels/workbook.xml.rels" => s.replace(
                "</Relationships>",
                &format!(r#"<Relationship Id="rId9" Type="{RT}/chartsheet" Target="chartsheets/sheet1.xml"/></Relationships>"#),
            ),
            _ => s,
        }
        },
        &[(
            "xl/chartsheets/sheet1.xml",
            br#"<chartsheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"/>"#,
        )],
    );
    let mut wb = open_xlsx_bytes(&b).expect("開ける");
    wb.apply(ppew_sml::Edit::InsertRows {
        sheet: 0,
        at: 1,
        count: 1,
    })
    .expect("行を挿入");
    let out = ppew_sml::save_xlsx_preserving(&b, &wb).expect("保存");
    let book = String::from_utf8(sheet_part(&out, "xl/workbook.xml")).expect("UTF-8");
    assert!(
        book.contains(r#"<definedName name="Top" localSheetId="1">Sheet1!$A$3</definedName>"#),
        "{book}"
    );
}

/// 2つのストリームだけの OLE2（512 バイトのセクター: 0 ディレクトリ、1 FAT、2・3 ストリーム）。
/// office_oxide-0.1.17 lib.rs の試験の組み方と同じ。
fn two_stream_cfb(name1: &str, name2: &str) -> Vec<u8> {
    const NO_ENTRY: u32 = 0xFFFF_FFFF;
    const END: u32 = 0xFFFF_FFFE;
    let put = |f: &mut [u8], at: usize, v: &[u8]| f[at..at + v.len()].copy_from_slice(v);
    let mut f = vec![0u8; 512 + 4 * 512];
    put(&mut f, 0, &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    put(&mut f, 0x18, &0x003Eu16.to_le_bytes());
    put(&mut f, 0x1A, &3u16.to_le_bytes());
    put(&mut f, 0x1C, &0xFFFEu16.to_le_bytes());
    put(&mut f, 0x1E, &9u16.to_le_bytes());
    put(&mut f, 0x20, &6u16.to_le_bytes());
    put(&mut f, 0x2C, &1u32.to_le_bytes()); // FAT のセクター数
    put(&mut f, 0x30, &0u32.to_le_bytes()); // ディレクトリの始まり
    put(&mut f, 0x38, &4096u32.to_le_bytes());
    put(&mut f, 0x3C, &END.to_le_bytes());
    put(&mut f, 0x44, &END.to_le_bytes());
    put(&mut f, 0x4C, &1u32.to_le_bytes()); // DIFAT[0] = FAT はセクター 1
    for i in 1..109 {
        put(&mut f, 0x4C + i * 4, &NO_ENTRY.to_le_bytes());
    }
    let entry = |f: &mut [u8], at: usize, name: &str, ty: u8, child: u32, start: u32, size: u32| {
        let utf16: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        put(f, at, &utf16);
        put(f, at + 0x40, &((utf16.len() + 2) as u16).to_le_bytes());
        f[at + 0x42] = ty;
        f[at + 0x43] = 1;
        put(f, at + 0x44, &NO_ENTRY.to_le_bytes());
        put(f, at + 0x48, &NO_ENTRY.to_le_bytes());
        put(f, at + 0x4C, &child.to_le_bytes());
        put(f, at + 0x74, &start.to_le_bytes());
        put(f, at + 0x78, &size.to_le_bytes());
    };
    entry(&mut f, 512, "Root Entry", 5, 1, END, 0);
    entry(&mut f, 640, name1, 2, NO_ENTRY, 2, 4);
    entry(&mut f, 768, name2, 2, NO_ENTRY, 3, 4);
    put(&mut f, 640 + 0x48, &2u32.to_le_bytes()); // 1 の右の兄弟が 2
    let fat = 1024;
    for (i, v) in [END, 0xFFFF_FFFD, END, END].iter().enumerate() {
        put(&mut f, fat + i * 4, &v.to_le_bytes());
    }
    for i in 4..128 {
        put(&mut f, fat + i * 4, &NO_ENTRY.to_le_bytes());
    }
    put(&mut f, 1536, b"data");
    put(&mut f, 2048, b"data");
    f
}

/// SH-M5-5u4: パスワード付き（OLE2 の EncryptionInfo と EncryptedPackage）は Encrypted で断る。
#[test]
fn encrypted_ooxml_is_refused_as_encrypted() {
    let enc = two_stream_cfb("EncryptionInfo", "EncryptedPackage");
    // 拡張子に関係なく先頭バイトで判定する（.xlsx として渡しても）
    assert!(matches!(
        ppew_sml::open_bytes(&enc),
        Err(OpenError::Encrypted)
    ));
    assert!(matches!(
        ppew_sml::open_xls_bytes(&enc),
        Err(OpenError::Encrypted)
    ));
    assert_eq!(
        ppew_sml::MSG_ENCRYPTED,
        "パスワード付きのファイルにはまだ対応していません"
    );
    // 片方だけ・関係ない名前は Encrypted にしない（.xls として読む。読めなければ Xls）
    for (a, b) in [
        ("EncryptionInfo", "Other"),
        ("Other", "EncryptedPackage"),
        ("Workbook", "Other"),
    ] {
        let r = ppew_sml::open_bytes(&two_stream_cfb(a, b)).err();
        assert!(!matches!(r, Some(OpenError::Encrypted)), "{a} {b}: {r:?}");
    }
}

// ---- SH-M5-5s3: ピボットの文字の複製（H5）と置き場所の大きさ（M4） ----

/// pivot_basic.xlsx の部品 `name` の文字を `from` → `to` に置き換えた zip。
fn pivot_with(name: &str, from: &str, to: &str) -> Vec<u8> {
    let p = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/pivot_basic.xlsx"
    );
    let orig = std::fs::read(p).expect("見本を読めない");
    build_from(orig, |parts| {
        let (_, d) = parts.iter_mut().find(|(n, _)| n == name).expect("部品");
        let s = String::from_utf8(d.clone()).expect("UTF-8");
        assert!(s.contains(from), "{name} に {from} が無い");
        *d = s.replace(from, to).into_bytes();
    })
}

/// Pivot シートで読めた表の名前と、ピボットの警告の有無。
fn pivot_names(b: &[u8], l: &SmlLimits) -> (Vec<String>, bool) {
    let wb = open_xlsx_bytes_with(b, l).expect("開ける");
    let names = wb.pivots(1).iter().map(|t| t.name.clone()).collect();
    let warned = wb.warnings().iter().any(|w| w.contains("ピボット"));
    (names, warned)
}

const BOTH: [&str; 2] = ["PivotTable1", "PivotTable2"];

fn table1_at(r: &str) -> Vec<u8> {
    pivot_with(
        "xl/pivotTables/pivotTable1.xml",
        r#"<location ref="A3:F6""#,
        &format!(r#"<location ref="{r}""#),
    )
}

#[test]
fn m4_pivot_location_area_exact_and_one_over() {
    let b = table1_at("A3:J102"); // 10 列×100 行
    assert_eq!(
        pivot_names(&b, &cells(1000)),
        (BOTH.map(String::from).to_vec(), false)
    );
    // 同じキャッシュの表2 が残る＝キャッシュではなく置き場所で落ちた
    assert_eq!(
        pivot_names(&b, &cells(999)),
        (vec!["PivotTable2".into()], true)
    );
}

#[test]
fn m4_pivot_location_rows_and_cols_exact_and_one_over() {
    let rows = |n| SmlLimits {
        max_rows: n,
        ..SmlLimits::default()
    };
    let cols = |n| SmlLimits {
        max_cols: n,
        ..SmlLimits::default()
    };
    let b = table1_at("A3:F1000");
    assert_eq!(pivot_names(&b, &rows(1000)).0, BOTH.to_vec());
    assert_eq!(
        pivot_names(&b, &rows(999)),
        (vec!["PivotTable2".into()], true)
    );
    let b = table1_at("A3:Z6");
    assert_eq!(pivot_names(&b, &cols(26)).0, BOTH.to_vec());
    assert_eq!(
        pivot_names(&b, &cols(25)),
        (vec!["PivotTable2".into()], true)
    );
}

#[test]
fn m4_pivot_location_broken_or_beyond_i32_is_skipped_not_panicked() {
    for r in [
        "A3:XFD2147483648", // 行 i32::MAX は 1 始まりにすると i32 を超える
        "A2147483649:B2147483650",
        "A3:ZZZZZZZZZZZZZZ6", // 列の文字の桁あふれ
        "A0:B2",
        "3A:F6",
        "",
    ] {
        let b = table1_at(r);
        assert_eq!(
            pivot_names(&b, &SmlLimits::default()),
            (vec!["PivotTable2".into()], true),
            "{r}"
        );
    }
}

/// 共有項目 East を `east` 文字、West を `west` 文字にする（レコードは East×3・West×2、
/// ほかに `<x>` で写す文字は Apple×3・Pear×2 の 23 バイト）。
fn long_items(east: usize, west: usize) -> Vec<u8> {
    let e = "E".repeat(east);
    let w = "W".repeat(west);
    let p = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/pivot_basic.xlsx"
    );
    let orig = std::fs::read(p).expect("見本を読めない");
    build_from(orig, |parts| {
        let name = "xl/pivotCache/pivotCacheDefinition1.xml";
        let (_, d) = parts.iter_mut().find(|(n, _)| n == name).expect("部品");
        let s = String::from_utf8(d.clone()).expect("UTF-8");
        let to = format!(r#"<s v="{e}"/><s v="{w}"/>"#);
        *d = s.replace(r#"<s v="East"/><s v="West"/>"#, &to).into_bytes();
    })
}

#[test]
fn h5_pivot_copied_text_exact_and_one_over() {
    // max_cells 100 → 写せる文字は 1600 バイト
    let exact = long_items(525, 1); // 3×525 + 2×1 + 23 = 1600
    let over = long_items(524, 3); // 3×524 + 2×3 + 23 = 1601
    assert_eq!(
        pivot_names(&exact, &cells(100)),
        (BOTH.map(String::from).to_vec(), false)
    );
    let wb = open_xlsx_bytes_with(&exact, &cells(100)).expect("開ける");
    let rec = &wb.pivots(1)[0].cache.records;
    assert_eq!(rec[0][0], ppew_sml::CacheValue::Text("E".repeat(525)));
    assert_eq!(rec[1][0], ppew_sml::CacheValue::Text("W".into()));
    // キャッシュごと読まないので両方の表が消える（ファイルは開く）
    assert_eq!(pivot_names(&over, &cells(100)), (vec![], true));
}

// ---- SH-M5-5s11: ハイパーリンク・名前の長さ・写すバイト・結合の数・シートの r:id ----

/// A1 に値が1つ、`<hyperlinks>` に `links` を置いたシート（シートの関係 `rels` があれば足す）。
fn with_links(links: &str, rels: Option<&str>) -> Vec<u8> {
    let sheet = format!(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="{RT}"><sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData><hyperlinks>{links}</hyperlinks></worksheet>"#
    );
    let rels = rels.map(|r| {
        format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{r}</Relationships>"#)
    });
    let add: Vec<(&str, &[u8])> = match &rels {
        Some(r) => vec![("xl/worksheets/_rels/sheet1.xml.rels", r.as_bytes())],
        None => vec![],
    };
    patched(
        |n, s| match n {
            "xl/worksheets/sheet1.xml" => sheet.clone(),
            _ => s,
        },
        &add,
    )
}

fn link_rel(target: &str) -> String {
    format!(
        r#"<Relationship Id="rId1" Type="{RT}/hyperlink" Target="{target}" TargetMode="External"/>"#
    )
}

#[test]
fn s11_hyperlink_area_counts_like_ironcalc() {
    // セル A1 の1つ + 範囲の面積。IronCalc が1セルずつに写すのは 10,000 まで（超えると左上の1つ）
    let at = |r: &str| {
        with_links(
            &format!(r#"<hyperlink ref="{r}" location="Sheet1!A1"/>"#),
            None,
        )
    };
    let b = at("A1:B2");
    assert!(open_l(&b, &cells(5)).is_none());
    assert!(matches!(
        open_l(&b, &cells(4)),
        Some(OpenError::TooManyCells)
    ));
    let b = at("A1:A10000");
    assert!(open_l(&b, &cells(10_001)).is_none());
    assert!(matches!(
        open_l(&b, &cells(10_000)),
        Some(OpenError::TooManyCells)
    ));
    // 広すぎる範囲は1つずつ: A1 + 3 = 4（共有文字列の3つも max_cells で見るので 3 で比べる）
    let wide: String = ["A1:A10001", "A2:XFD1048576", "B1:B10001"]
        .map(|r| format!(r#"<hyperlink ref="{r}" location="x"/>"#))
        .concat();
    let b = with_links(&wide, None);
    assert!(open_l(&b, &cells(4)).is_none());
    assert!(matches!(
        open_l(&b, &cells(3)),
        Some(OpenError::TooManyCells)
    ));
    // 読めない ref は最大（10,000）で数える（通った先は IronCalc が誤りにする）
    let b = at("?");
    assert!(is_broken(open_l(&b, &cells(10_001))));
    assert!(matches!(
        open_l(&b, &cells(10_000)),
        Some(OpenError::TooManyCells)
    ));
    // 小さなファイルで 1万セル×1万個（前は全部通り、IronCalc が 1 億セル分を写した）
    let many: String = (1..=10_000)
        .map(|i| format!(r#"<hyperlink ref="A{i}:B5000" location="x"/>"#))
        .collect();
    assert!(matches!(
        err(&with_links(&many, None)),
        Some(OpenError::TooManyCells)
    ));
}

#[test]
fn s11_hyperlink_text_length_exact_and_one_over() {
    // 文字数で数える（2,083 字の日本語は 6,249 バイト）
    let tip = |n: usize| {
        let t = "あ".repeat(n);
        with_links(
            &format!(r#"<hyperlink ref="A1" location="x" tooltip="{t}"/>"#),
            None,
        )
    };
    assert!(err(&tip(2083)).is_none());
    assert!(is_broken(err(&tip(2084))));
    let loc = |n: usize| {
        let t = "あ".repeat(n);
        with_links(&format!(r#"<hyperlink ref="A1" location="{t}"/>"#), None)
    };
    assert!(err(&loc(2083)).is_none());
    assert!(is_broken(err(&loc(2084))));
    let target = |n: usize| {
        let t = format!("http://e/{}", "a".repeat(n - 9));
        with_links(r#"<hyperlink ref="A1" r:id="rId1"/>"#, Some(&link_rel(&t)))
    };
    // 関係の Target は長さで断らず写す量の予算だけで見る（5s19 M-2）
    assert!(err(&target(2083)).is_none());
    assert!(err(&target(2084)).is_none());
    assert!(err(&target(65_536)).is_none());
}

#[test]
fn s11_hyperlink_copied_bytes_exact_and_one_over() {
    let copy = |n: u64| SmlLimits {
        max_copy_bytes: n,
        ..SmlLimits::default()
    };
    // 10 セル ×（location 9 + 1）= 100 バイト
    let b = with_links(r#"<hyperlink ref="A1:A10" location="Sheet1!A1"/>"#, None);
    assert!(open_l(&b, &copy(100)).is_none());
    assert!(matches!(
        open_l(&b, &copy(99)),
        Some(OpenError::TooManyCells)
    ));
    // r:id のものは関係の Target（8）+ tooltip（3）+ 1 = 12 を2セル = 24
    let b = with_links(
        r#"<hyperlink ref="A1:B1" r:id="rId1" tooltip="tip"/>"#,
        // 短い別の関係があっても最長の Target で数える
        Some(&format!(
            r#"{}<Relationship Id="rId2" Type="{RT}/printerSettings" Target="../p.bin"/>"#,
            link_rel("http://x")
        )),
    );
    assert!(open_l(&b, &copy(24)).is_none());
    assert!(matches!(
        open_l(&b, &copy(23)),
        Some(OpenError::TooManyCells)
    ));
    // ハイパーリンクでない関係の長い Target は数えない（IronCalc が写さない）
    let b = with_links(
        r#"<hyperlink ref="A1:B1" r:id="rId1" tooltip="tip"/>"#,
        Some(&format!(
            r#"{}<Relationship Id="rId2" Type="{RT}/printerSettings" Target="../{}.bin"/>"#,
            link_rel("http://x"),
            "p".repeat(5000)
        )),
    );
    assert!(open_l(&b, &copy(24)).is_none());
    assert!(matches!(
        open_l(&b, &copy(23)),
        Some(OpenError::TooManyCells)
    ));
}

#[test]
fn s19_link_cells_default_one_over() {
    // 既定 100 万: 1万セル×100 個 + A1 の1つで 1つ超え（ちょうどは guard の単体試験）
    assert_eq!(SmlLimits::default().max_link_cells, 1_000_000);
    let many: String = (0..100)
        .map(|_| r#"<hyperlink ref="A1:A10000" location="x"/>"#)
        .collect::<String>()
        + r#"<hyperlink ref="B1" location="x"/>"#;
    let l = SmlLimits {
        max_cells: u64::MAX,
        ..SmlLimits::default()
    };
    assert!(matches!(
        open_l(&with_links(&many, None), &l),
        Some(OpenError::TooManyCells)
    ));
}

/// workbook.xml の `from` を `to` に書き換えたブック。
fn book_edit(from: &str, to: &str) -> Vec<u8> {
    patched(
        |n, s| match n {
            "xl/workbook.xml" => s.replace(from, to),
            _ => s,
        },
        &[],
    )
}

#[test]
fn s11_sheet_and_defined_name_length_exact_and_one_over() {
    let sheet = |n: usize| book_edit("name=\"Sheet1\"", &format!("name=\"{}\"", "シ".repeat(n)));
    // 31 字を超えても開く（5s19 L-1）が、255 バイトを超えたら断る（数式のセルごとに名前を写すため。5s25 H-1）
    let too_long = |e| matches!(e, Some(OpenError::Xlsx(m)) if m == "名前か文字が長すぎる");
    assert!(err(&sheet(31)).is_none());
    assert!(err(&sheet(32)).is_none());
    assert!(err(&sheet(85)).is_none());
    assert!(too_long(err(&sheet(86))));
    assert!(too_long(err(&sheet(1000))));
    let ascii = |n: usize| book_edit("name=\"Sheet1\"", &format!("name=\"{}\"", "s".repeat(n)));
    assert!(err(&ascii(255)).is_none());
    assert!(too_long(err(&ascii(256))));
    let name = |n: usize| {
        book_edit(
            "</sheets>",
            &format!(
                r#"</sheets><definedNames><definedName name="{}">1</definedName></definedNames>"#,
                "n".repeat(n)
            ),
        )
    };
    assert!(err(&name(255)).is_none());
    assert!(err(&name(256)).is_none());
}

#[test]
fn s11_name_bytes_times_worksheets_exact_and_one_over() {
    let copy = |n: u64| SmlLimits {
        max_copy_bytes: n,
        ..SmlLimits::default()
    };
    // ワークシート 2 つ ×（"Sheet1" 6 + "S2" 2 + 名前 "n0" 2 + 数式 "1" 1）= 22
    let rel =
        format!(r#"<Relationship Id="rId9" Type="{RT}/worksheet" Target="worksheets/s2.xml"/>"#);
    let s2 = sheet_of(1);
    let b = patched(
        |n, s| {
            match n {
            "xl/workbook.xml" => s.replace(
                "</sheets>",
                r#"<sheet name="S2" sheetId="2" r:id="rId9"/></sheets><definedNames><definedName name="n0">1</definedName></definedNames>"#,
            ),
            "xl/_rels/workbook.xml.rels" => {
                s.replace("</Relationships>", &format!("{rel}</Relationships>"))
            }
            _ => s,
        }
        },
        &[("xl/worksheets/s2.xml", &s2)],
    );
    assert!(open_l(&b, &copy(22)).is_none());
    assert!(matches!(
        open_l(&b, &copy(21)),
        Some(OpenError::TooManySheets)
    ));
}

/// `n` 個の結合（重ならない）を置いたシート。
fn with_merges(n: usize) -> Vec<u8> {
    let m: String = (1..=n)
        .map(|i| format!(r#"<mergeCell ref="A{i}:B{i}"/>"#))
        .collect();
    let sheet = format!(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/><mergeCells>{m}</mergeCells></worksheet>"#
    );
    patched(
        |n, s| match n {
            "xl/worksheets/sheet1.xml" => sheet.clone(),
            _ => s,
        },
        &[],
    )
}

#[test]
fn s11_merges_per_sheet_exact_and_one_over() {
    let l = SmlLimits {
        max_merges: 3,
        ..SmlLimits::default()
    };
    assert!(open_l(&with_merges(3), &l).is_none());
    assert!(matches!(
        open_l(&with_merges(4), &l),
        Some(OpenError::TooManyCells)
    ));
    // 既定（10 万）の1つ超えは IronCalc の2乗の読み込みの前に断る
    assert!(matches!(
        err(&with_merges(100_001)),
        Some(OpenError::TooManyCells)
    ));
}

#[test]
fn s19_merge_work_exact_and_one_over() {
    let l = |n| SmlLimits {
        max_merge_work: n,
        ..SmlLimits::default()
    };
    assert!(open_l(&with_merges(3), &l(9)).is_none());
    assert!(matches!(
        open_l(&with_merges(3), &l(8)),
        Some(OpenError::TooManyCells)
    ));
    // 既定 20 億: 44,721² ≦ 20 億 < 44,722²（通る側は IronCalc が 10 億回比べるので試さない）
    assert_eq!(SmlLimits::default().max_merge_work, 2_000_000_000);
    assert!(matches!(
        err(&with_merges(44_722)),
        Some(OpenError::TooManyCells)
    ));
}

#[test]
fn s11_sheet_with_two_id_attributes_is_refused() {
    // 保存は局所名 id で部品を引く。IronCalc（名前空間の r:id）と別のシートを指しうる
    let b = book_edit(
        r#"r:id="rId1""#,
        r#"xmlns:z="urn:z" z:id="rId9" r:id="rId1""#,
    );
    assert!(is_broken(err(&b)));
    let b = book_edit(r#"r:id="rId1""#, r#"id="rId9" r:id="rId1""#);
    assert!(is_broken(err(&b)));
}

/// 条件付き書式（`sqref` の範囲に `rules` 個の規則）を置いたシート。
fn with_cf(sqref: &str, rules: usize) -> Vec<u8> {
    let r = r#"<cfRule type="expression" dxfId="0" priority="1"><formula>TRUE</formula></cfRule>"#
        .repeat(rules);
    let sheet = format!(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/><conditionalFormatting sqref="{sqref}">{r}</conditionalFormatting></worksheet>"#
    );
    patched(
        |n, s| match n {
            "xl/worksheets/sheet1.xml" => sheet.clone(),
            _ => s,
        },
        &[],
    )
}

#[test]
fn s12_cf_area_exact_and_one_over() {
    let l = |n| SmlLimits {
        max_cf_cells: n,
        ..SmlLimits::default()
    };
    // 規則 3 つ × A1:B5（10）= 30
    let b = with_cf("A1:B5", 3);
    assert!(open_l(&b, &l(30)).is_none());
    assert!(matches!(open_l(&b, &l(29)), Some(OpenError::TooManyCells)));
    // 既定は 1 億（列全体を 95 本）。シート全体（逆向きに書いても）は IronCalc が評価する前に断る
    assert_eq!(SmlLimits::default().max_cf_cells, 100_000_000);
    assert!(matches!(
        err(&with_cf("XFD1048576:A1", 1)),
        Some(OpenError::TooManyCells)
    ));
}

#[test]
fn s12_pivot_budget_is_one_for_all_tables_exact_and_one_over() {
    // pivot_basic のキャッシュ1つ（共有項目 9 + レコード 5×フィールド 5 = 34）を表2つ（各フィールド 5 と、
    // 表の中の要素 19・13）が使う = 76。セルの数（guard も max_cells で見る）に掛からないよう sheetData を空にする
    let orig = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/pivot_basic.xlsx"
    ))
    .expect("見本を読めない");
    let b = build_from(orig, |p| {
        for (n, d) in p.iter_mut() {
            if n.starts_with("xl/worksheets/sheet") {
                let s = String::from_utf8(d.clone()).expect("UTF-8");
                let (Some(a), Some(z)) = (s.find("<sheetData"), s.find("</sheetData>")) else {
                    continue;
                };
                *d = format!("{}<sheetData/>{}", &s[..a], &s[z + 12..]).into_bytes();
            }
        }
    });
    let open = |n| open_xlsx_bytes_with(&b, &cells(n)).expect("開けない");
    let wb = open(76);
    assert_eq!((wb.pivots(1).len(), wb.warnings().len()), (2, 0));
    let wb = open(75);
    assert_eq!(wb.pivots(1).len(), 1);
    assert!(wb.warnings().iter().any(|w| w.contains("ピボットテーブル")));
}

// ---- SH-M5-5s13: 入力規則の名前・グラフの数・参照の番号 ----

/// calc_basic に名前 `names`（名前, 中身）と、F1 のリストの入力規則（`formula1`）を足す。
fn list_book(names: &[(String, String)], formula1: &str) -> Vec<u8> {
    let defs: String = names
        .iter()
        .map(|(n, f)| format!(r#"<definedName name="{n}">{f}</definedName>"#))
        .collect();
    let dv = format!(
        r#"<dataValidations count="1"><dataValidation type="list" showErrorMessage="1" sqref="F1"><formula1>{formula1}</formula1></dataValidation></dataValidations>"#
    );
    patched(
        |n, s| match n {
            "xl/workbook.xml" => s.replace(
                "</sheets>",
                &format!("</sheets><definedNames>{defs}</definedNames>"),
            ),
            "xl/worksheets/sheet1.xml" => s.replace("</sheetData>", &format!("</sheetData>{dv}")),
            _ => s,
        },
        &[],
    )
}

/// N1 → N2 → … → N`depth` → 範囲 の名前の鎖。
fn name_chain(depth: usize, target: &str) -> Vec<(String, String)> {
    (1..=depth)
        .map(|i| {
            let to = if i == depth {
                target.to_string()
            } else {
                format!("N{}", i + 1)
            };
            (format!("N{i}"), to)
        })
        .collect()
}

#[test]
fn s13_list_name_depth_exact_and_one_over() {
    use ppew_sml::LIST_NAME_DEPTH;
    let items = |depth| {
        let wb = open_xlsx_bytes(&list_book(&name_chain(depth, "Sheet1!$A$5:$A$7"), "N1"))
            .expect("開けない");
        (
            wb.list_items(0, 1, 6),
            wb.check_input(0, 1, 6, "9").is_some(),
        )
    };
    let s = |v: &[&str]| Some(v.iter().map(|t| t.to_string()).collect::<Vec<_>>());
    assert_eq!(items(LIST_NAME_DEPTH), (s(&["1", "2", "3"]), true));
    // 1段超えは候補を出さず、判定もしない（候補を出せない形のリストと同じ）
    assert_eq!(items(LIST_NAME_DEPTH + 1), (None, false));
}

#[test]
fn s13_list_name_cycle_is_not_followed_forever() {
    let names = vec![
        ("N1".to_string(), "N2".to_string()),
        ("N2".to_string(), "N1".to_string()),
    ];
    let wb = open_xlsx_bytes(&list_book(&names, "N1")).expect("開けない");
    assert_eq!(wb.list_items(0, 1, 6), None);
    assert!(wb.check_input(0, 1, 6, "x").is_none());
}

#[test]
fn s13_list_over_whole_column_reads_only_cells_with_values() {
    // C 列は C2=30・C9=2024 だけ。列まるごと（約 105 万行）を1セルずつ見ない
    let wb = open_xlsx_bytes(&list_book(&[], "$C$1:$C$1048576")).expect("開けない");
    assert_eq!(
        wb.list_items(0, 1, 6),
        Some(vec!["30".to_string(), "2024".to_string()])
    );
    assert!(wb.check_input(0, 1, 6, "2024").is_none());
    assert!(wb.check_input(0, 1, 6, "31").is_some());
}

#[test]
fn s13_chart_reference_past_i32_is_refused_not_overflowed() {
    let wb = ppew_sml::new_workbook().expect("新しい本");
    let sheet = wb.sheet_names().first().cloned().expect("シート");
    // 行 2^31（i32 に +1 すると溢れる）と、列 2^31（FXSHRXX）
    for r in ["A2147483648", "FXSHRXX1", "A2147483647", "A1048577", "XFE1"] {
        assert_eq!(wb.range_texts(&format!("{sheet}!{r}")), None, "{r}");
    }
    assert_eq!(
        wb.range_texts(&format!("{sheet}!XFD1048576")),
        Some(vec![String::new()])
    );
}

fn sheet_charts_book() -> Vec<u8> {
    std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/sheet_charts.xlsx"
    ))
    .expect("見本を読めない")
}

fn chart_count(wb: &ppew_sml::Workbook) -> usize {
    (0..wb.sheet_names().len() as u32)
        .map(|s| wb.charts(s).len())
        .sum()
}

fn zip_part(b: &[u8], name: &str) -> Vec<u8> {
    let mut z = zip::ZipArchive::new(Cursor::new(b)).expect("zip");
    let mut f = z.by_name(name).expect("部品");
    let mut d = Vec::new();
    f.read_to_end(&mut d).expect("read");
    d
}

#[test]
fn s13_chart_count_exact_and_one_over_keeps_the_rest_on_save() {
    use ppew_sml::{MSG_TOO_MANY_CHARTS, save_xlsx_preserving};
    let orig = sheet_charts_book();
    let all = chart_count(&open_xlsx_bytes(&orig).expect("開けない"));
    assert!(all >= 2);
    let open = |n| {
        let l = SmlLimits {
            max_charts: n,
            ..SmlLimits::default()
        };
        open_xlsx_bytes_with(&orig, &l).expect("開けない")
    };
    let wb = open(all);
    assert_eq!((chart_count(&wb), wb.warnings().len()), (all, 0));
    let mut wb = open(all - 1);
    assert_eq!(chart_count(&wb), all - 1);
    assert_eq!(wb.warnings(), [MSG_TOO_MANY_CHARTS.to_string()]);
    // 読まなかったグラフも保存で消えない（drawing と chart の部品は元のまま）
    wb.set_input(0, 1, 1, "7").expect("入力");
    let saved = save_xlsx_preserving(&orig, &wb).expect("保存");
    for p in [
        "xl/drawings/drawing1.xml",
        "xl/drawings/drawing2.xml",
        "xl/drawings/_rels/drawing1.xml.rels",
        "xl/drawings/_rels/drawing2.xml.rels",
        "xl/charts/chart10.xml",
        "xl/charts/chart11.xml",
    ] {
        assert_eq!(zip_part(&saved, p), zip_part(&orig, p), "{p}");
    }
    assert_eq!(
        chart_count(&open_xlsx_bytes(&saved).expect("開き直せない")),
        all
    );
}

#[test]
fn s13_chart_bytes_exact_and_one_over() {
    use ppew_sml::{ChartContent, MSG_TOO_MANY_CHARTS};
    let orig = sheet_charts_book();
    let open = |n| {
        let l = SmlLimits {
            max_chart_bytes: n,
            ..SmlLimits::default()
        };
        open_xlsx_bytes_with(&orig, &l).expect("開けない")
    };
    let full = open(u64::MAX);
    let broken = |wb: &ppew_sml::Workbook| {
        (0..wb.sheet_names().len() as u32)
            .flat_map(|s| wb.charts(s))
            .filter(|c| c.content == ChartContent::Broken)
            .count()
    };
    // 警告の出ない一番小さい枠を探す（＝全部の見積もりの合計ちょうど）
    let (mut lo, mut hi) = (0u64, 1u64 << 32);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if open(mid).warnings().is_empty() {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    let exact = open(lo);
    assert!(exact.warnings().is_empty());
    for s in 0..full.sheet_names().len() as u32 {
        assert_eq!(exact.charts(s), full.charts(s));
    }
    // 1つ超え: 最後に読むグラフだけが枠になり、数は変わらない
    let over = open(lo - 1);
    assert_eq!(over.warnings(), [MSG_TOO_MANY_CHARTS.to_string()]);
    assert_eq!(chart_count(&over), chart_count(&full));
    assert_eq!(broken(&over), broken(&full) + 1);
}

#[test]
fn s13_chart_bytes_exact_value_for_broken_frames() {
    use ppew_sml::{ChartContent, MSG_TOO_MANY_CHARTS};
    // drawing の関係を全部外すと、どのグラフも部品の無い枠（見積もりは 1 つ 256）になる
    let orig = build_from(sheet_charts_book(), |p| {
        for (n, d) in p.iter_mut() {
            if n.starts_with("xl/drawings/_rels/") {
                *d = br#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"/>"#.to_vec();
            }
        }
    });
    let open = |n| {
        let l = SmlLimits {
            max_chart_bytes: n,
            ..SmlLimits::default()
        };
        open_xlsx_bytes_with(&orig, &l).expect("開けない")
    };
    let warned = |n| {
        open(n)
            .warnings()
            .contains(&MSG_TOO_MANY_CHARTS.to_string())
    };
    let full = open(u64::MAX);
    let n = chart_count(&full) as u64;
    assert!(n > 0);
    for s in 0..full.sheet_names().len() as u32 {
        // 部品の無い写真は、表示できない写真の枠
        assert!(full.charts(s).iter().all(|c| match &c.content {
            ChartContent::Picture(p) => p.format.is_none(),
            c => *c == ChartContent::Broken,
        }));
    }
    assert!(!warned(256 * n));
    assert!(warned(256 * n - 1));
}

#[test]
fn non_xml_parts_are_not_read_as_xml() {
    // 印刷設定などの XML でない部品（先頭に 0 のバイト）は XML として読まない
    let b = build(|p| {
        p.push((
            "xl/printerSettings/printerSettings1.bin".to_string(),
            vec![0u8; 16],
        ))
    });
    assert!(err(&b).is_none());
}

#[test]
fn s25_nested_conditional_formatting_is_refused() {
    // 前は内側の終わりで数えが閉じ、外の規則 2 つ×10 セルを数えずに上限 0 でも開いた
    let sheet = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/><conditionalFormatting sqref="A1:A10"><conditionalFormatting sqref="A1"></conditionalFormatting><cfRule type="expression" dxfId="0" priority="1"><formula>TRUE</formula></cfRule><cfRule type="expression" dxfId="0" priority="2"><formula>TRUE</formula></cfRule></conditionalFormatting></worksheet>"#;
    let b = patched(
        |n, s| match n {
            "xl/worksheets/sheet1.xml" => sheet.to_string(),
            _ => s,
        },
        &[],
    );
    let l = SmlLimits {
        max_cf_cells: 0,
        ..SmlLimits::default()
    };
    assert!(is_broken(open_l(&b, &l)));
}

#[test]
fn s25_cf_sqref_is_upper_cased_like_ironcalc_exact_and_one_over() {
    let l = |n| SmlLimits {
        max_cf_cells: n,
        ..SmlLimits::default()
    };
    // `ﬄ` は IronCalc が FFL（4,224 列）と読む。A1:FFL2 = 8,448（前は読めずに 0 と数えた）
    let b = with_cf("A1:ﬄ2", 1);
    assert!(open_l(&b, &l(8448)).is_none());
    assert!(matches!(
        open_l(&b, &l(8447)),
        Some(OpenError::TooManyCells)
    ));
}

/// 名前 ab・cd と、ab を使う数式 2 つのブック。
fn name_work_book() -> Vec<u8> {
    let sheet = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><f>ab+1</f></c><c r="A2"><f>ab*ab</f></c></row></sheetData></worksheet>"#;
    patched(
        |n, s| {
            match n {
            "xl/worksheets/sheet1.xml" => sheet.to_string(),
            "xl/workbook.xml" => s.replace(
                "</sheets>",
                r#"</sheets><definedNames><definedName name="ab">1</definedName><definedName name="cd">Sheet1!$A$1</definedName></definedNames>"#,
            ),
            _ => s,
        }
        },
        &[],
    )
}

#[test]
fn s25_name_work_exact_and_one_over() {
    let l = |n| SmlLimits {
        max_name_work: n,
        ..SmlLimits::default()
    };
    // 識別子 ab が 3 つ（バイト＋1 で 9）×名前 2 ＋ 識別子 3 ×名前の（バイト＋1）6 = 36
    let b = name_work_book();
    assert!(open_l(&b, &l(36)).is_none());
    assert!(matches!(open_l(&b, &l(35)), Some(OpenError::TooManySheets)));
    assert_eq!(SmlLimits::default().max_name_work, 2_000_000_000);
}

#[test]
fn s25_quote_in_sheet_name_does_not_hide_names() {
    // シート名 x" を `'x"'!A1` と書いた後の ab 2 つ（バイト＋1 で 6）×名前 1 ＋ 2 ×名前 ab の 3 = 12。
    // 前は `"` で文字列が始まったことにして ab を数えず、上限 11 でも開いた
    let sheet = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>1</v></c><c r="A2"><f>'x"'!A1+ab+ab</f></c></row></sheetData></worksheet>"#;
    let b = patched(
        |n, s| match n {
            "xl/worksheets/sheet1.xml" => sheet.to_string(),
            "xl/workbook.xml" => s.replace("name=\"Sheet1\"", "name=\"x&quot;\"").replace(
                "</sheets>",
                r#"</sheets><definedNames><definedName name="ab">1</definedName></definedNames>"#,
            ),
            _ => s,
        },
        &[],
    );
    let l = |n| SmlLimits {
        max_name_work: n,
        ..SmlLimits::default()
    };
    assert!(open_l(&b, &l(12)).is_none());
    assert!(matches!(open_l(&b, &l(11)), Some(OpenError::TooManySheets)));
}

#[test]
fn s25_defined_name_count_exact_and_one_over() {
    let l = |n| SmlLimits {
        max_names: n,
        ..SmlLimits::default()
    };
    let b = name_work_book();
    assert!(open_l(&b, &l(2)).is_none());
    assert!(matches!(open_l(&b, &l(1)), Some(OpenError::TooManySheets)));
}

// ---- SH-M5-5s26 H-5: 保存で解析する入力規則・グラフの式も開く時点で見る ----

fn struct_book(dv: &str, chart_f: &str) -> Vec<u8> {
    let p = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/struct_save.xlsx"
    );
    let orig = std::fs::read(p).expect("見本を読めない");
    build_from(orig, |parts| {
        for (n, d) in parts.iter_mut() {
            let s = String::from_utf8(d.clone()).expect("UTF-8");
            *d = match n.as_str() {
                "xl/worksheets/sheet1.xml" => s.replace(
                    "<formula1>$A$1:$A$5</formula1>",
                    &format!("<formula1>$A$1:$A$5</formula1><formula2>{dv}</formula2>"),
                ),
                "xl/charts/chart1.xml" => s.replace(
                    "<c:f>Data!$A$1:$A$5</c:f>",
                    &format!("<c:f>{chart_f}</c:f>"),
                ),
                _ => s,
            }
            .into_bytes();
        }
    })
}

#[test]
fn s26_validation_and_chart_formulas_exact_and_one_over() {
    let l = SmlLimits {
        max_formula_depth: 3,
        ..SmlLimits::default()
    };
    let nest = |n: usize| format!("{}1{}", "(".repeat(n), ")".repeat(n));
    let ok = "Data!$A$1:$A$5";
    assert!(open_l(&struct_book(&nest(3), ok), &l).is_none());
    assert!(matches!(
        open_l(&struct_book(&nest(4), ok), &l),
        Some(OpenError::FormulaTooComplex)
    ));
    let chart = |n: usize| format!("{}Data!$A$1:$A$5{}", "(".repeat(n), ")".repeat(n));
    assert!(open_l(&struct_book("1", &chart(3)), &l).is_none());
    assert!(matches!(
        open_l(&struct_book("1", &chart(4)), &l),
        Some(OpenError::FormulaTooComplex)
    ));
    // 演算子の数も
    let ops = SmlLimits {
        max_formula_ops: 3,
        ..SmlLimits::default()
    };
    assert!(open_l(&struct_book("1+1+1+1", ok), &ops).is_none());
    assert!(matches!(
        open_l(&struct_book("1+1+1+1+1", ok), &ops),
        Some(OpenError::FormulaTooComplex)
    ));
}

/// 深い括弧の式を緩めた上限で開き、行を挿入して保存すると、テストのスレッド（2MB）でも落ちずに Err。
#[test]
fn s26_deep_validation_and_chart_formulas_refuse_save_not_crash() {
    let deep = format!("{}1{}", "(".repeat(4_000), ")".repeat(4_000));
    let deep_ref = format!("{}Data!$A$1:$A$5{}", "(".repeat(4_000), ")".repeat(4_000));
    let loose = SmlLimits {
        max_formula_depth: 10_000,
        ..SmlLimits::default()
    };
    for b in [
        struct_book(&deep, "Data!$A$1:$A$5"),
        struct_book("1", &deep_ref),
    ] {
        assert!(matches!(err(&b), Some(OpenError::FormulaTooComplex)));
        let mut wb = open_xlsx_bytes_with(&b, &loose).expect("緩めた上限なら開ける");
        wb.apply(ppew_sml::Edit::InsertRows {
            sheet: 0,
            at: 2,
            count: 1,
        })
        .expect("挿入");
        assert!(ppew_sml::save_xlsx_preserving(&b, &wb).is_err());
    }
}

/// 見本の chart1 の plotArea に、兄弟 `n` 個と、題の a:p が `n / 3` 個ある縦軸を足した本。
fn big_axis_book(n: usize) -> Vec<u8> {
    let ps = "<a:p><a:r><a:t>x</a:t></a:r></a:p>".repeat(n / 3);
    let sibs = "<c:x/>".repeat(n);
    let axis = format!(
        r#"{sibs}<c:valAx><c:axPos val="l"/><c:title><c:tx><c:rich>{ps}</c:rich></c:tx></c:title></c:valAx></c:plotArea>"#
    );
    // 同じ文字の繰り返しは圧縮率の上限に掛かるので、無圧縮で詰め直す
    let mut z = zip::ZipArchive::new(Cursor::new(sheet_charts_book())).expect("zip");
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for i in 0..z.len() {
        let mut f = z.by_index(i).expect("entry");
        let mut d = Vec::new();
        f.read_to_end(&mut d).expect("read");
        let name = f.name().expect("name").into_owned();
        if name == "xl/charts/chart1.xml" {
            d = String::from_utf8_lossy(&d)
                .replace("</c:plotArea>", &axis)
                .into_bytes();
        }
        w.start_file(name, stored).expect("start");
        w.write_all(&d).expect("write");
    }
    w.finish().expect("finish").into_inner()
}

fn y_titles(wb: &ppew_sml::Workbook) -> Vec<usize> {
    (0..wb.sheet_names().len() as u32)
        .flat_map(|s| (0..wb.charts(s).len()).filter_map(move |i| wb.chart_spec(s, i)))
        .filter_map(|c| c.y_title.map(|t| t.len()))
        .collect()
}

#[test]
fn s22_open_big_chart_reads_axis_title_in_linear_time() {
    // 要素およそ 20 万のグラフの部品を開いて縦軸の題を読む（題の a:p ごとの全走査で 2 乗にならない）
    let wb = open_xlsx_bytes(&big_axis_book(100_000)).expect("開けない");
    assert_eq!(y_titles(&wb), vec![100_000 / 3 * 2 - 1]);
    // 25k と 100k を交互に5回測ってそれぞれの最小（ほかの試験の負荷の波で比が膨らまないように）
    let (small, big) = (big_axis_book(25_000), big_axis_book(100_000));
    let time = |b: &[u8]| {
        let t = std::time::Instant::now();
        std::hint::black_box(open_xlsx_bytes(b).expect("開けない"));
        t.elapsed().as_secs_f64()
    };
    let (mut s, mut l) = (f64::MAX, f64::MAX);
    for _ in 0..5 {
        s = s.min(time(&small));
        l = l.min(time(&big));
    }
    let ratio = l / s.max(1e-9);
    assert!(ratio < 8.0, "開く時間が 2 乗に近い（比 {ratio:.1}）");
}

/// openpyxl はコメントの関係を絶対パスで書く。IronCalc がそのままでは開けないので直してから渡す。
#[test]
fn absolute_comment_target_from_openpyxl_opens() {
    let rels = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="c" Type="{RT}/comments" Target="/xl/comments/comment1.xml"/></Relationships>"#
    );
    let b = build(|p| {
        p.push(("xl/worksheets/_rels/sheet1.xml.rels".into(), rels.into()));
        p.push(("xl/comments/comment1.xml".into(), br#"<?xml version="1.0"?><comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><authors><author>a</author></authors><commentList><comment ref="A1" authorId="0"><text><t>note</t></text></comment></commentList></comments>"#.to_vec()));
    });
    let e = err(&b);
    assert!(e.is_none(), "{e:?}");
}

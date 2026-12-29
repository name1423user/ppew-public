//! M2-T01: 形式の判定、.xls の読み込み、.xlsm の保持。

use ppew_core::package::{Limits, open_package_bytes};
use ppew_sml::{
    Format, OpenError, Value, detect_format, open_bytes, open_xls_bytes, open_xlsx_bytes,
    save_xlsx_preserving,
};
use std::io::{Cursor, Read, Write};

fn fixture(name: &str) -> Vec<u8> {
    let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(p).expect("見本を読めない")
}

#[test]
fn detects_by_magic_not_extension() {
    assert_eq!(
        detect_format(&fixture("mini.xls")).expect("判定"),
        Format::Ole2
    );
    assert_eq!(
        detect_format(&fixture("preserve_parts.xlsx")).expect("判定"),
        Format::Zip
    );
    for bad in [&b""[..], b"PK", b"a,b\n1,2\n", b"\xd0\xcf\x11\xe0"] {
        assert!(matches!(detect_format(bad), Err(OpenError::UnknownFormat)));
        assert!(matches!(open_bytes(bad), Err(OpenError::UnknownFormat)));
    }
}

#[test]
fn reads_minimal_xls_values_and_warns() {
    let wb = open_bytes(&fixture("mini.xls")).expect("開けない");
    assert_eq!(wb.sheet_names(), vec!["Data".to_string()]);
    assert_eq!(wb.value(0, 1, 1), Value::Number(42.0));
    assert_eq!(wb.value(0, 1, 2), Value::Text("hi".into()));
    // 文字の "=1" は数式として評価されない。
    assert_eq!(wb.value(0, 2, 1), Value::Text("=1".into()));
    assert!(wb.formula_cells().is_empty());
    assert!(wb.warnings().iter().any(|w| w.contains("別名保存")));
}

#[test]
fn broken_ole2_is_refused_not_panicked() {
    let good = fixture("mini.xls");
    // ヘッダーだけ、途中で切れたもの、ディレクトリを壊したもの、マジックだけ。
    let mut dir_broken = good.clone();
    dir_broken[1024..1536].fill(0xFF);
    let mut magic_only = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    magic_only.resize(600, 0);
    for bad in [good[..512].to_vec(), dir_broken, magic_only] {
        let r = open_xls_bytes(&bad);
        assert!(
            matches!(r, Err(OpenError::Xls(_))),
            "{} bytes: {:?}",
            bad.len(),
            r.map(|w| w.sheet_names())
        );
    }
    // 途中で切れたものは、読めた分（ここでは空）だけ開き、壊れの警告が固定の3行より多く付く。
    let wb = open_xls_bytes(&good[..1500]).expect("途中切れは警告つきで開く");
    assert_eq!(wb.value(0, 1, 1), Value::Empty);
    assert!(wb.warnings().len() > 3, "{:?}", wb.warnings());
}

/// preserve_parts.xlsx（vbaProject.bin つき）の本体の内容種別を macroEnabled にして .xlsm にする。
fn xlsm() -> Vec<u8> {
    let src = fixture("preserve_parts.xlsx");
    let mut zin = zip::ZipArchive::new(Cursor::new(src)).expect("zip");
    let mut zout = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zin.len() {
        let mut f = zin.by_index(i).expect("部品");
        let name = f.name().expect("名前").to_string();
        let mut data = Vec::new();
        f.read_to_end(&mut data).expect("読めない");
        if name == "[Content_Types].xml" {
            let s = String::from_utf8(data).expect("UTF-8").replace(
                "spreadsheetml.sheet.main+xml",
                "ms-excel.sheet.macroEnabled.main+xml",
            );
            data = s.into_bytes();
        }
        zout.start_file(name, zip::write::SimpleFileOptions::default())
            .expect("書き込み");
        zout.write_all(&data).expect("書き込み");
    }
    zout.finish().expect("閉じる").into_inner()
}

fn part(bytes: &[u8], name: &str) -> Vec<u8> {
    let pkg = open_package_bytes(bytes.to_vec(), &Limits::default()).expect("開けない");
    pkg.read_part(name).expect("部品が無い")
}

#[test]
fn xlsm_keeps_macro_parts_and_content_type() {
    let orig = xlsm();
    assert_eq!(detect_format(&orig).expect("判定"), Format::Zip);
    let mut wb = open_bytes(&orig).expect("開けない");
    wb.set_input(0, 3, 1, "5").expect("入力できない");
    let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
    for name in ["/xl/vbaProject.bin", "/xl/_rels/workbook.xml.rels"] {
        assert_eq!(part(&orig, name), part(&out, name), "{name} が変わった");
    }
    assert_eq!(
        part(&out, "/xl/vbaProject.bin"),
        b"\xd0\xcf\x11\xe0forma-dummy-vba"
    );
    let ct = String::from_utf8(part(&out, "/[Content_Types].xml")).expect("UTF-8");
    assert!(ct.contains("ms-excel.sheet.macroEnabled.main+xml"), "{ct}");
    assert!(ct.contains("ms-office.vbaProject"), "{ct}");
    open_xlsx_bytes(&out).expect("開き直せない");
}

#[test]
fn cell_accessors_and_bounds() {
    let mut wb = open_bytes(&fixture("mini.xls")).expect("開けない");
    // 使用範囲: A1=42, B1="hi", A2="=1" → 2 行 2 列。
    assert_eq!(wb.sheet_dims(0), (2, 2));
    assert_eq!(wb.sheet_dims(9), (0, 0));
    assert_eq!(wb.cell_text(0, 1, 1), "42");
    assert_eq!(wb.cell_input(0, 1, 2), "hi");
    // 文字の "=1" は数式ではなく文字。
    assert_eq!(wb.cell_text(0, 2, 1), "=1");
    wb.set_input(0, 3, 1, "=A1+1").expect("入力");
    assert_eq!(wb.sheet_dims(0), (3, 2));
    assert_eq!(wb.cell_input(0, 3, 1), "=A1+1");
    assert_eq!(wb.cell_text(0, 3, 1), "43");
    // 最終行・最終列は入力でき、その外・0 は空文字で panic しない。
    wb.set_input(0, 1_048_576, 16_384, "z").expect("最終セル");
    assert_eq!(wb.sheet_dims(0), (1_048_576, 16_384));
    assert_eq!(wb.cell_text(0, 1_048_576, 16_384), "z");
    for (r, c) in [(0, 1), (1, 0), (-1, -1), (1_048_577, 1), (1, 16_385)] {
        assert_eq!(wb.cell_text(0, r, c), "");
        assert_eq!(wb.cell_input(0, r, c), "");
    }
    assert_eq!(wb.cell_text(7, 1, 1), "");
    assert_eq!(wb.cell_text(0, 5, 5), "");
}

#[test]
fn sheet_dims_of_xlsx() {
    let wb = open_bytes(&fixture("preserve_parts.xlsx")).expect("開けない");
    assert_eq!(wb.sheet_dims(0), (2, 2));
    assert_eq!(wb.sheet_dims(1), (1, 1));
}

mod csv_tests {
    use ppew_sml::*;

    fn sjis(s: &str) -> Vec<u8> {
        encoding_rs::SHIFT_JIS.encode(s).0.into_owned()
    }
    fn open(b: &[u8]) -> (Workbook, CsvSaveInfo) {
        open_csv_bytes(b, &CsvOptions::default()).expect("開けない")
    }
    fn t(s: &str) -> Value {
        Value::Text(s.into())
    }

    /// 名簿の CSV の前にシートが入っても（ピボットは左に作る）、CSV には開いた中身を書く。
    #[test]
    fn csv_saves_its_own_sheet_even_when_another_comes_first() {
        let (mut wb, info) =
            open_csv_bytes(b"a,b\r\n1,2\r\n", &CsvOptions::default()).expect("開く");
        wb.apply(Edit::AddSheet { at: 0, name: None })
            .expect("前に足す");
        wb.set_input(0, 1, 1, "別のシート").expect("入力");
        assert_eq!(
            save_csv_checked(&wb, &info).expect("保存"),
            b"a,b\r\n1,2\r\n"
        );
        wb.apply(Edit::DeleteSheet { sheet: 1 }).expect("消す");
        assert!(save_csv_checked(&wb, &info).is_err());
    }

    #[test]
    fn utf8_bom_sjis_detection() {
        let (wb, i) = open("名前,数\nあ,1\n".as_bytes());
        assert_eq!((i.encoding, i.delimiter), (CsvEncoding::Utf8, b','));
        assert_eq!(wb.value(0, 2, 1), t("あ"));
        assert_eq!(wb.value(0, 2, 2), Value::Number(1.0));
        let (wb, i) = open(&[b"\xEF\xBB\xBF".as_slice(), "あ,2".as_bytes()].concat());
        assert_eq!(i.encoding, CsvEncoding::Utf8Bom);
        assert_eq!(wb.value(0, 1, 1), t("あ"));
        let (wb, i) = open(&sjis("名前,数\nあ,1\n"));
        assert_eq!(i.encoding, CsvEncoding::ShiftJis);
        assert_eq!(wb.value(0, 2, 1), t("あ"));
    }

    #[test]
    fn undecidable_needs_encoding() {
        // UTF-8 でも Shift_JIS でもない（0xFF 0xFF は SJIS で不正）。
        let r = open_csv_bytes(b"a,\xFF\xFF\n", &CsvOptions::default());
        assert!(matches!(r, Err(OpenError::NeedEncoding)));
        // 明示した文字コードで読めなければ同じ。
        let r = open_csv_bytes(
            &sjis("あ"),
            &CsvOptions {
                encoding: Some(CsvEncoding::Utf8),
                ..Default::default()
            },
        );
        assert!(matches!(r, Err(OpenError::NeedEncoding)));
    }

    #[test]
    fn tsv_quotes_newlines_and_ragged_rows() {
        let (wb, i) = open(b"a\tb\n\"x\ty\"\t\"l1\nl2\"\n1");
        assert_eq!(i.delimiter, b'\t');
        assert_eq!(wb.value(0, 2, 1), t("x\ty"));
        assert_eq!(wb.value(0, 2, 2), t("l1\nl2"));
        assert_eq!(wb.value(0, 3, 1), Value::Number(1.0));
        let (wb, _) = open(b"\"he said \"\"hi\"\"\",2");
        assert_eq!(wb.value(0, 1, 1), t("he said \"hi\""));
    }

    #[test]
    fn formulas_stay_text_and_numbers_are_conservative() {
        let (wb, _) = open(b"=1+1,+5,-5,@x,007,12345678901234567890,1.50,-1.5,1e3\n");
        assert_eq!(wb.value(0, 1, 1), t("=1+1"));
        assert!(wb.formula_cells().is_empty());
        assert_eq!(wb.value(0, 1, 2), t("+5"));
        assert_eq!(wb.value(0, 1, 3), Value::Number(-5.0));
        assert_eq!(wb.value(0, 1, 4), t("@x"));
        assert_eq!(wb.value(0, 1, 5), t("007"));
        assert_eq!(wb.value(0, 1, 6), t("12345678901234567890"));
        assert_eq!(wb.value(0, 1, 7), Value::Number(1.5));
        assert_eq!(wb.value(0, 1, 8), Value::Number(-1.5));
        assert_eq!(wb.value(0, 1, 9), t("1e3"));
        let info = CsvSaveInfo {
            encoding: CsvEncoding::Utf8,
            delimiter: b',',
            replaced: 0,
            truncated: false,
            sheet_id: 1,
            newline: "\r\n",
        };
        assert_eq!(
            String::from_utf8(save_csv(&wb, &info)).expect("utf8"),
            "=1+1,+5,-5,@x,007,12345678901234567890,1.50,-1.5,1e3\r\n"
        );
    }

    #[test]
    fn row_limit_exact_and_one_over() {
        let o = CsvOptions::default();
        let (wb, _) = open_csv_bytes_limited(b"1\n2\n3\n", &o, 3).expect("開く");
        assert!(wb.warnings().is_empty());
        assert_eq!(wb.value(0, 3, 1), Value::Number(3.0));
        let (wb, _) = open_csv_bytes_limited(b"1\n2\n3\n4\n", &o, 3).expect("開く");
        assert_eq!(
            wb.warnings(),
            ["行が多すぎるため、4行目以降は読み込んでいません"]
        );
        assert_eq!(wb.value(0, 3, 1), Value::Number(3.0));
        assert_eq!(wb.value(0, 4, 1), Value::Empty);
        let (_, info) = open_csv_bytes_limited(b"1\n2\n3\n", &o, 3).expect("開く");
        assert!(!info.truncated);
        let (_, info) = open_csv_bytes_limited(b"1\n2\n3\n4\n", &o, 3).expect("開く");
        assert!(info.truncated);
    }

    #[test]
    fn save_round_trips_encoding_and_delimiter() {
        let cases = [
            (
                "a,\"b,c\",\"q\"\"\"\r\n1,\"l1\nl2\",あ\r\n"
                    .as_bytes()
                    .to_vec(),
                CsvEncoding::Utf8,
                b',',
            ),
            (
                [b"\xEF\xBB\xBF".as_slice(), "あ\tい\r\n1\t2\r\n".as_bytes()].concat(),
                CsvEncoding::Utf8Bom,
                b'\t',
            ),
            (sjis("名前;数\r\nあ;1\r\n"), CsvEncoding::ShiftJis, b';'),
        ];
        for (src, enc, d) in cases {
            let (wb, info) = open(&src);
            assert_eq!((info.encoding, info.delimiter), (enc, d));
            assert_eq!(save_csv(&wb, &info), src);
        }
    }

    #[test]
    fn formula_saves_result_and_warning_text() {
        let (mut wb, info) = open(b"1,2\n");
        wb.set_input(0, 1, 3, "=A1+B1").expect("入力");
        assert_eq!(save_csv(&wb, &info), b"1,2,3\n");
        assert_eq!(
            csv_save_warning(&wb).as_deref(),
            Some("書式や追加したシートは保存されません")
        );
    }

    fn with(enc: Option<CsvEncoding>, replace: bool) -> CsvOptions {
        CsvOptions {
            encoding: enc,
            replace_invalid: replace,
            ..Default::default()
        }
    }

    #[test]
    fn csv_chosen_encoding_reads_and_round_trips() {
        let cases: [(&str, CsvEncoding, &'static encoding_rs::Encoding); 6] = [
            (
                "名前,数\r\nあ,1\r\n",
                CsvEncoding::ShiftJis,
                encoding_rs::SHIFT_JIS,
            ),
            (
                "名前,数\r\n漢字,1\r\n",
                CsvEncoding::EucJp,
                encoding_rs::EUC_JP,
            ),
            (
                "名字,数\r\n汉字,1\r\n",
                CsvEncoding::Gb18030,
                encoding_rs::GB18030,
            ),
            (
                "名字,數\r\n漢字,1\r\n",
                CsvEncoding::Big5,
                encoding_rs::BIG5,
            ),
            (
                "이름,수\r\n한글,1\r\n",
                CsvEncoding::EucKr,
                encoding_rs::EUC_KR,
            ),
            (
                "café,n\r\nnaïve,1\r\n",
                CsvEncoding::Windows1252,
                encoding_rs::WINDOWS_1252,
            ),
        ];
        for (text, enc, e) in cases {
            let src = e.encode(text).0.into_owned();
            let (wb, info) = open_csv_bytes(&src, &with(Some(enc), false)).expect("開く");
            assert_eq!(
                info,
                CsvSaveInfo {
                    encoding: enc,
                    delimiter: b',',
                    replaced: 0,
                    truncated: false,
                    sheet_id: 1,
                    newline: "\r\n",
                }
            );
            assert!(wb.warnings().is_empty());
            let row2 = text.split("\r\n").nth(1).and_then(|l| l.split(',').next());
            assert_eq!(wb.value(0, 2, 1), t(row2.expect("2行目")), "{enc:?}");
            assert_eq!(wb.value(0, 2, 2), Value::Number(1.0));
            assert_eq!(save_csv(&wb, &info), src, "{enc:?}");
            assert!(check_csv_overwrite(&info).is_ok());
        }
        assert_eq!(CsvEncoding::ALL.len(), 8);
        assert_eq!(CsvEncoding::ShiftJis.label(), "Shift_JIS");
    }

    #[test]
    fn csv_replaces_invalid_bytes_with_warning() {
        // 3行目の 0xFF 0xFF は UTF-8 でも Shift_JIS でも読めない
        let src = b"a,b\r\n=1+1,2\r\nx\xFF\xFFy,3\r\n";
        assert!(matches!(
            open_csv_bytes(src, &with(None, false)),
            Err(OpenError::NeedEncoding)
        ));
        let (wb, info) = open_csv_bytes(src, &with(None, true)).expect("開く");
        assert_eq!(
            info,
            CsvSaveInfo {
                encoding: CsvEncoding::Utf8,
                delimiter: b',',
                replaced: 2,
                truncated: false,
                sheet_id: 1,
                newline: "\r\n",
            }
        );
        assert_eq!(wb.value(0, 3, 1), t("x\u{FFFD}\u{FFFD}y"));
        assert_eq!(wb.value(0, 2, 1), t("=1+1"));
        assert!(wb.formula_cells().is_empty());
        assert_eq!(
            wb.warnings(),
            ["読めない文字を2文字「\u{FFFD}」に置き換えました（最初は3行目あたり）"]
        );
        // 文字コードを選んで置き換え（Shift_JIS で 0xFF は読めない）
        let mut sj = encoding_rs::SHIFT_JIS.encode("あ\nい").0.into_owned();
        sj.insert(0, 0xFF);
        let (wb, info) =
            open_csv_bytes(&sj, &with(Some(CsvEncoding::ShiftJis), true)).expect("開く");
        assert_eq!((info.encoding, info.replaced), (CsvEncoding::ShiftJis, 1));
        assert_eq!(wb.value(0, 1, 1), t("\u{FFFD}あ"));
        assert_eq!(wb.value(0, 2, 1), t("い"));
        assert_eq!(
            wb.warnings(),
            ["読めない文字を1文字「\u{FFFD}」に置き換えました（最初は1行目あたり）"]
        );
        // 最初に置き換えた行を数える（2行目と4行目）
        let (wb, _) = open_csv_bytes(b"a\n\xFF\nb\n\xFE\n", &with(None, true)).expect("開く");
        assert_eq!(
            wb.warnings(),
            ["読めない文字を2文字「\u{FFFD}」に置き換えました（最初は2行目あたり）"]
        );
        // 置き換えなしで読めるなら置き換えの指定があっても警告は出ない
        let (wb, info) = open_csv_bytes("あ".as_bytes(), &with(None, true)).expect("開く");
        assert_eq!(info.replaced, 0);
        assert!(wb.warnings().is_empty());
    }

    #[test]
    fn csv_overwrite_refused_after_replacement() {
        let (_, info) =
            open_csv_bytes(b"\xFF", &with(Some(CsvEncoding::Utf8), true)).expect("開く");
        assert_eq!(info.replaced, 1);
        assert!(matches!(
            check_csv_overwrite(&info),
            Err(SaveError::Unsupported(m)) if m == MSG_CSV_REPLACED
        ));
        assert_eq!(
            MSG_CSV_REPLACED,
            "読めない文字を置き換えて開いた CSV には上書きしません（元の文字が失われます）。別名で保存してください"
        );
    }
}

#[test]
fn csv_keeps_the_line_ending() {
    for nl in ["\n", "\r\n", "\r"] {
        let text = ["a,b", "", "\"x\ny\",c", ""].join(nl);
        let (mut wb, info) =
            ppew_sml::open_csv_bytes(text.as_bytes(), &ppew_sml::CsvOptions::default()).unwrap();
        wb.set_input(0, 1, 1, "z").unwrap();
        let out = ppew_sml::save_csv(&wb, &info);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            text.replacen('a', "z", 1),
            "{nl:?}"
        );
    }
}

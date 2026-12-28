//! 危ない・壊れた入力のテスト（AC-023〜025, 028）。見本はすべてテストの中でバイト列として作る。

use super::*;
use std::error::Error;
use std::io::Write;
use std::sync::Arc;
use zip::CompressionMethod;
use zip::write::{SimpleFileOptions, ZipWriter};

type TestResult = Result<(), Box<dyn Error>>;

// ---- 生の zip を組み立てる道具（ライブラリでは作れない不正な zip を作るため） ----

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[derive(Clone)]
struct RawEntry {
    name: Vec<u8>,
    central_name: Option<Vec<u8>>,
    data: Vec<u8>,
    method: u16,
    flags: u16,
    declared_size: Option<u32>,
    crc: Option<u32>,
}

fn raw(name: &str, data: &[u8]) -> RawEntry {
    RawEntry {
        name: name.as_bytes().to_vec(),
        central_name: None,
        data: data.to_vec(),
        method: 0,
        flags: 0x0800,
        declared_size: None,
        crc: None,
    }
}

fn build_raw(entries: &[RawEntry]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for e in entries {
        let offset = out.len() as u32;
        let crc = e.crc.unwrap_or_else(|| crc32(&e.data));
        let csize = e.data.len() as u32;
        let usize_ = e.declared_size.unwrap_or(csize);
        let header = |sig: u32, name: &[u8], central: bool| {
            let mut h = Vec::new();
            h.extend_from_slice(&sig.to_le_bytes());
            if central {
                h.extend_from_slice(&20u16.to_le_bytes());
            }
            h.extend_from_slice(&20u16.to_le_bytes());
            h.extend_from_slice(&e.flags.to_le_bytes());
            h.extend_from_slice(&e.method.to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes()); // 時刻
            h.extend_from_slice(&0x21u16.to_le_bytes()); // 日付
            h.extend_from_slice(&crc.to_le_bytes());
            h.extend_from_slice(&csize.to_le_bytes());
            h.extend_from_slice(&usize_.to_le_bytes());
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes()); // 拡張
            if central {
                h.extend_from_slice(&[0; 6]); // 注釈・ディスク・内部属性
                h.extend_from_slice(&0u32.to_le_bytes()); // 外部属性
                h.extend_from_slice(&offset.to_le_bytes());
            }
            h.extend_from_slice(name);
            h
        };
        out.extend(header(0x0403_4b50, &e.name, false));
        out.extend_from_slice(&e.data);
        central.extend(header(
            0x0201_4b50,
            e.central_name.as_deref().unwrap_or(&e.name),
            true,
        ));
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend(central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// zip ライブラリで deflate 圧縮の zip を作る。
fn build_deflated(entries: &[(&str, Vec<u8>)]) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, data) in entries {
        w.start_file(*name, opts)?;
        w.write_all(data)?;
    }
    Ok(w.finish()?.into_inner())
}

const CT: &str = r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#;

fn small() -> Limits {
    Limits {
        max_total_size: 1 << 20,
        max_part_size: 256 << 10,
        max_ratio: 100,
        ratio_min_size: 64 << 10,
        max_parts: 10,
        max_xml_part_size: 128 << 10,
    }
}

fn open(bytes: Vec<u8>) -> Result<Package, OpenError> {
    open_package_bytes(bytes, &small())
}

fn assert_open_err(bytes: Vec<u8>, want: fn(&OpenError) -> bool) {
    match open(bytes) {
        Ok(_) => panic!("開けてはいけない"),
        Err(e) => {
            assert!(want(&e), "想定外の失敗: {e:?}");
            assert!(
                e.to_string()
                    .starts_with("このファイルは開けません（理由: ")
            );
        }
    }
}

/// 開けるが、部品を読むと失敗する。
fn assert_read_err(bytes: Vec<u8>, part: &str, want: fn(&OpenError) -> bool) -> TestResult {
    let pkg = open(bytes)?;
    match pkg.read_part(part) {
        Ok(_) => panic!("読めてはいけない"),
        Err(e) => assert!(want(&e), "想定外の失敗: {e:?}"),
    }
    Ok(())
}

// ---- 正常 ----

#[test]
fn opens_small_valid_package() -> TestResult {
    let mut dir = raw("ppt/", b"");
    dir.name = b"ppt/".to_vec();
    let bytes = build_raw(&[
        raw("[Content_Types].xml", CT.as_bytes()),
        raw("_rels/.rels", b"<Relationships/>"),
        dir,
        raw(
            "ppt/presentation.xml",
            b"<p:presentation xmlns:p=\"urn:p\"/>",
        ),
        raw("ppt/media/image%201.png", b"\x89PNG"),
    ]);
    let pkg = open(bytes.clone())?;
    assert_eq!(pkg.raw_bytes(), bytes.as_slice());
    let names: Vec<_> = pkg.part_names().collect();
    assert_eq!(
        names,
        [
            "/[Content_Types].xml",
            "/_rels/.rels",
            "/ppt/presentation.xml",
            "/ppt/media/image 1.png"
        ]
    );
    assert!(pkg.contains("/PPT/Presentation.XML"));
    assert_eq!(pkg.part_size("/ppt/media/image 1.png"), Some(4));
    let target = resolve_target("/", "ppt/presentation.xml")?;
    assert_eq!(
        pkg.read_xml_part(&target)?,
        b"<p:presentation xmlns:p=\"urn:p\"/>"
    );
    let img = resolve_target("/ppt/presentation.xml", "media/image%201.png")?;
    assert_eq!(pkg.read_part(&img)?, b"\x89PNG");
    Ok(())
}

#[test]
fn opens_deflated_package_from_file() -> TestResult {
    let bytes = build_deflated(&[
        ("[Content_Types].xml", CT.as_bytes().to_vec()),
        ("ppt/slides/slide1.xml", b"<sld/>".repeat(100)),
    ])?;
    let path = std::env::temp_dir().join(format!("ppew-package-{}.zip", std::process::id()));
    std::fs::write(&path, &bytes)?;
    let result = open_package(&path, &Limits::default());
    std::fs::remove_file(&path)?;
    let pkg = result?;
    assert_eq!(pkg.read_part("/ppt/slides/slide1.xml")?.len(), 600);
    Ok(())
}

// ---- 壊れた zip（AC-028） ----

#[test]
fn rejects_empty_input() {
    assert_open_err(Vec::new(), |e| matches!(e, OpenError::InvalidZip));
}

#[test]
fn rejects_garbage() {
    let junk: Vec<u8> = (0..4096u32).map(|i| (i * 31 % 251) as u8).collect();
    assert_open_err(junk, |e| matches!(e, OpenError::InvalidZip));
}

#[test]
fn rejects_truncated_zip() {
    let bytes = build_raw(&[raw("[Content_Types].xml", CT.as_bytes())]);
    let half = bytes.get(..bytes.len() / 2).unwrap_or_default().to_vec();
    assert_open_err(half, |e| matches!(e, OpenError::InvalidZip));
}

#[test]
fn rejects_zip_with_cut_end_record() {
    let mut bytes = build_raw(&[raw("[Content_Types].xml", CT.as_bytes())]);
    bytes.truncate(bytes.len() - 5);
    assert_open_err(bytes, |e| matches!(e, OpenError::InvalidZip));
}

#[test]
fn rejects_mismatched_local_header() {
    let mut e = raw("ppt/a.xml", b"<a/>");
    e.central_name = Some(b"ppt/b.xml".to_vec());
    assert_open_err(build_raw(&[e]), |e| matches!(e, OpenError::InvalidZip));
}

#[test]
fn rejects_encrypted_part() {
    let mut e = raw("ppt/a.xml", b"<a/>");
    e.flags |= 1;
    assert_open_err(build_raw(&[e]), |e| matches!(e, OpenError::InvalidZip));
}

#[test]
fn rejects_unknown_compression_method() -> TestResult {
    let mut e = raw("ppt/a.xml", b"<a/>");
    e.method = 99;
    // 開く時点で拒否されても、読む時点で拒否されてもよい。落ちないことが大事。
    if let Ok(pkg) = open(build_raw(&[e])) {
        assert!(pkg.read_part("/ppt/a.xml").is_err());
    }
    Ok(())
}

#[test]
fn rejects_part_larger_than_declared() -> TestResult {
    let mut e = raw("ppt/a.xml", b"<aaaaaaaa/>");
    e.declared_size = Some(3);
    assert_read_err(build_raw(&[e]), "/ppt/a.xml", |e| {
        matches!(e, OpenError::CorruptPart)
    })
}

#[test]
fn rejects_part_smaller_than_declared() -> TestResult {
    let mut e = raw("ppt/a.xml", b"<a/>");
    e.declared_size = Some(400);
    assert_read_err(build_raw(&[e]), "/ppt/a.xml", |e| {
        matches!(e, OpenError::CorruptPart)
    })
}

#[test]
fn rejects_bad_crc() -> TestResult {
    let mut e = raw("ppt/a.xml", b"<a/>");
    e.crc = Some(0xDEAD_BEEF);
    assert_read_err(build_raw(&[e]), "/ppt/a.xml", |e| {
        matches!(e, OpenError::CorruptPart)
    })
}

#[test]
fn rejects_corrupted_deflate_data() -> TestResult {
    let data: Vec<u8> = (0..2000u32).map(|i| (i % 7) as u8 + b'a').collect();
    let mut bytes = build_deflated(&[("ppt/a.xml", data)])?;
    // 圧縮データの中ほどを壊す（ローカルヘッダ 30 + 名前 9 バイトの後）。
    for b in bytes.iter_mut().skip(45).take(8) {
        *b ^= 0x5A;
    }
    if let Ok(pkg) = open(bytes) {
        assert!(pkg.read_part("/ppt/a.xml").is_err());
    }
    Ok(())
}

#[test]
fn reports_missing_part() -> TestResult {
    let pkg = open(build_raw(&[raw("a.xml", b"<a/>")]))?;
    assert!(matches!(
        pkg.read_part("/b.xml"),
        Err(OpenError::PartNotFound)
    ));
    Ok(())
}

#[test]
fn reports_missing_file_as_io_error() {
    let r = open_package("/nonexistent/ppew/none.pptx", &Limits::default());
    assert!(matches!(r, Err(OpenError::Io(_))));
}

// ---- zip 爆弾（AC-023） ----

#[test]
fn rejects_zip_bomb_part() -> TestResult {
    let mut limits = small();
    limits.max_ratio = 10_000;
    let bytes = build_deflated(&[("ppt/bomb.xml", vec![0u8; 512 << 10])])?;
    let r = open_package_bytes(bytes, &limits);
    assert!(matches!(r, Err(OpenError::PartTooLarge)), "{r:?}");
    Ok(())
}

#[test]
fn rejects_high_ratio_part() -> TestResult {
    let bytes = build_deflated(&[("ppt/bomb.xml", vec![0u8; 200 << 10])])?;
    assert_open_err(bytes, |e| matches!(e, OpenError::RatioTooHigh));
    Ok(())
}

#[test]
fn rejects_high_ratio_overall() -> TestResult {
    // 1部品ずつは展開率の対象外の大きさでも、全体で100倍を超えれば拒否する。
    let parts: Vec<(String, Vec<u8>)> = (0..9)
        .map(|i| (format!("ppt/p{i}.xml"), vec![b' '; 60 << 10]))
        .collect();
    let refs: Vec<(&str, Vec<u8>)> = parts.iter().map(|(n, d)| (n.as_str(), d.clone())).collect();
    assert_open_err(build_deflated(&refs)?, |e| {
        matches!(e, OpenError::RatioTooHigh)
    });
    Ok(())
}

#[test]
fn rejects_total_over_limit() -> TestResult {
    let parts: Vec<(String, Vec<u8>)> = (0..6)
        .map(|i| (format!("p{i}.bin"), vec![0u8; 200 << 10]))
        .collect();
    let refs: Vec<(&str, Vec<u8>)> = parts.iter().map(|(n, d)| (n.as_str(), d.clone())).collect();
    let mut limits = small();
    limits.max_ratio = 1_000_000;
    let r = open_package_bytes(build_deflated(&refs)?, &limits);
    assert!(matches!(r, Err(OpenError::TotalTooLarge)), "{r:?}");
    Ok(())
}

#[test]
fn rejects_file_larger_than_total_limit() {
    let mut limits = small();
    limits.max_total_size = 100;
    let bytes = build_raw(&[raw("a.bin", &[1u8; 200])]);
    let r = open_package_bytes(bytes, &limits);
    assert!(matches!(r, Err(OpenError::TotalTooLarge)), "{r:?}");
}

#[test]
fn rejects_too_many_parts() {
    let entries: Vec<RawEntry> = (0..11)
        .map(|i| raw(&format!("p{i}.xml"), b"<a/>"))
        .collect();
    assert_open_err(build_raw(&entries), |e| {
        matches!(e, OpenError::TooManyParts)
    });
}

#[test]
fn rejects_lying_entry_count_before_parsing() {
    let mut bytes = build_raw(&[raw("a.xml", b"<a/>")]);
    let n = bytes.len();
    for i in [n - 12, n - 14] {
        if let Some(b) = bytes.get_mut(i..i + 2) {
            b.copy_from_slice(&60_000u16.to_le_bytes());
        }
    }
    let r = open_package_bytes(bytes, &Limits::default());
    assert!(matches!(r, Err(OpenError::TooManyParts)), "{r:?}");
}

// ---- 部品名（AC-025） ----

fn bad_name(name: &str) {
    let bytes = build_raw(&[raw("[Content_Types].xml", CT.as_bytes()), raw(name, b"x")]);
    match open(bytes) {
        Err(OpenError::InvalidPartName) => {}
        other => panic!("{name:?}: {other:?}"),
    }
}

#[test]
fn rejects_parent_dir_name() {
    bad_name("../../evil.xml");
}

#[test]
fn rejects_absolute_name() {
    bad_name("/etc/passwd");
}

#[test]
fn rejects_backslash_traversal_name() {
    bad_name("ppt\\..\\..\\evil.xml");
}

#[test]
fn rejects_drive_letter_name() {
    bad_name("C:/Windows/evil.xml");
}

#[test]
fn rejects_percent_encoded_traversal_name() {
    bad_name("ppt/%2e%2e/%2E%2E/evil.xml");
}

#[test]
fn rejects_non_utf8_name() {
    let mut e = raw("x", b"x");
    e.name = b"ppt/\xff\xfe.xml".to_vec();
    match open(build_raw(&[e])) {
        Err(OpenError::InvalidPartName) | Err(OpenError::InvalidZip) => {}
        other => panic!("{other:?}"),
    }
}

#[test]
fn rejects_exact_duplicate_names() {
    let bytes = build_raw(&[raw("ppt/a.xml", b"<a/>"), raw("ppt/a.xml", b"<b/>")]);
    assert_open_err(bytes, |e| matches!(e, OpenError::DuplicatePartName));
}

#[test]
fn rejects_case_insensitive_duplicate_names() {
    let bytes = build_raw(&[raw("ppt/a.xml", b"<a/>"), raw("PPT/A.XML", b"<b/>")]);
    assert_open_err(bytes, |e| matches!(e, OpenError::DuplicatePartName));
}

#[test]
fn rejects_encoded_duplicate_names() {
    let bytes = build_raw(&[raw("ppt/a b.xml", b"<a/>"), raw("ppt/a%20b.xml", b"<b/>")]);
    assert_open_err(bytes, |e| matches!(e, OpenError::DuplicatePartName));
}

// ---- XML（AC-024） ----

#[test]
fn rejects_xml_part_with_dtd() -> TestResult {
    let xml = br#"<?xml version="1.0"?><!DOCTYPE a [<!ENTITY b "bbbbbbbb"><!ENTITY c "&b;&b;&b;&b;">]><a>&c;</a>"#;
    let pkg = open(build_raw(&[raw("ppt/slides/slide1.xml", xml)]))?;
    assert!(matches!(
        pkg.read_xml_part("/ppt/slides/slide1.xml"),
        Err(OpenError::DtdForbidden)
    ));
    Ok(())
}

#[test]
fn rejects_broken_xml_part() -> TestResult {
    let pkg = open(build_raw(&[raw("ppt/slides/slide1.xml", b"<p:sld <<")]))?;
    assert!(matches!(
        pkg.read_xml_part("/ppt/slides/slide1.xml"),
        Err(OpenError::InvalidXml)
    ));
    Ok(())
}

// ---- 落ちないこと（AC-028。fuzz の簡易版） ----

fn open_and_read_all(bytes: Vec<u8>) {
    if let Ok(pkg) = open(bytes) {
        let names: Vec<String> = pkg.part_names().map(str::to_owned).collect();
        for n in names {
            let _ = pkg.read_xml_part(&n);
        }
    }
}

#[test]
fn never_panics_on_any_truncation() -> TestResult {
    let bytes = build_deflated(&[
        ("[Content_Types].xml", CT.as_bytes().to_vec()),
        ("ppt/slides/slide1.xml", b"<sld/>".repeat(50)),
    ])?;
    for len in 0..bytes.len() {
        open_and_read_all(bytes.get(..len).unwrap_or_default().to_vec());
    }
    Ok(())
}

#[test]
fn never_panics_on_random_mutations() -> TestResult {
    let base = build_deflated(&[
        ("[Content_Types].xml", CT.as_bytes().to_vec()),
        ("ppt/slides/slide1.xml", b"<sld/>".repeat(50)),
    ])?;
    let mut seed = 0x1234_5678u64;
    let mut next = || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize
    };
    for _ in 0..2000 {
        let mut bytes = base.clone();
        for _ in 0..(next() % 4 + 1) {
            let i = next() % bytes.len();
            if let Some(b) = bytes.get_mut(i) {
                *b = next() as u8;
            }
        }
        open_and_read_all(bytes);
    }
    Ok(())
}

// ---- 上限の境界（ちょうどは通し、1つ超えは拒否する） ----

#[test]
fn accepts_file_exactly_at_total_limit_and_rejects_one_over() {
    let bytes = build_raw(&[raw("a.bin", &[1u8; 200])]);
    let mut limits = small();
    limits.max_total_size = bytes.len() as u64;
    assert!(open_package_bytes(bytes.clone(), &limits).is_ok());
    // 展開後の合計は上限内でも、ファイル自体が1バイト超えれば拒否する。
    limits.max_total_size -= 1;
    let r = open_package_bytes(bytes, &limits);
    assert!(matches!(r, Err(OpenError::TotalTooLarge)), "{r:?}");
}

#[test]
fn accepts_exactly_max_parts() {
    let entries: Vec<RawEntry> = (0..10)
        .map(|i| raw(&format!("p{i}.xml"), b"<a/>"))
        .collect();
    assert!(open(build_raw(&entries)).is_ok());
}

#[test]
fn accepts_part_exactly_at_part_limit() -> TestResult {
    let bytes = build_raw(&[raw("a.bin", &vec![7u8; 256 << 10])]);
    let pkg = open(bytes)?;
    assert_eq!(pkg.part_size("/a.bin"), Some(256 << 10));
    let mut e = raw("a.bin", &[7u8; 16]);
    e.declared_size = Some((256 << 10) + 1);
    let mut limits = small();
    limits.max_ratio = 1_000_000;
    let r = open_package_bytes(build_raw(&[e]), &limits);
    assert!(matches!(r, Err(OpenError::PartTooLarge)), "{r:?}");
    Ok(())
}

#[test]
fn accepts_total_exactly_at_total_limit() -> TestResult {
    let parts: Vec<(String, Vec<u8>)> = (0..4)
        .map(|i| (format!("p{i}.bin"), vec![0u8; 256 << 10]))
        .collect();
    let refs: Vec<(&str, Vec<u8>)> = parts.iter().map(|(n, d)| (n.as_str(), d.clone())).collect();
    let mut limits = small();
    limits.max_ratio = 1_000_000;
    assert!(open_package_bytes(build_deflated(&refs)?, &limits).is_ok());
    Ok(())
}

#[test]
fn accepts_ratio_exactly_at_limit_and_rejects_one_over() {
    let mut limits = small();
    limits.max_ratio = 4;
    limits.ratio_min_size = 1;
    let entry = |declared| {
        let mut e = raw("a.bin", &[1u8; 100]);
        e.declared_size = Some(declared);
        build_raw(&[e])
    };
    assert!(open_package_bytes(entry(400), &limits).is_ok());
    let r = open_package_bytes(entry(401), &limits);
    assert!(matches!(r, Err(OpenError::RatioTooHigh)), "{r:?}");
}

#[test]
fn empty_file_is_a_part_and_contains_is_exact() -> TestResult {
    let pkg = open(build_raw(&[raw("ppt/empty.bin", b"")]))?;
    assert_eq!(pkg.part_names().collect::<Vec<_>>(), ["/ppt/empty.bin"]);
    assert!(pkg.contains("/ppt/empty.bin"));
    assert!(!pkg.contains("/ppt/other.bin"));
    Ok(())
}

// ---- 終端レコードの宣言（max_declared_entries） ----

/// 終端レコード（注釈なし）の末尾からの位置 `from_end` に `value` を書く。
fn patch_eocd(bytes: &mut [u8], from_end: usize, value: &[u8]) {
    let i = bytes.len() - from_end;
    if let Some(b) = bytes.get_mut(i..i + value.len()) {
        b.copy_from_slice(value);
    }
}

#[test]
fn rejects_lying_count_in_either_field() {
    for from_end in [14, 12] {
        let mut bytes = build_raw(&[raw("a.xml", b"<a/>")]);
        patch_eocd(&mut bytes, from_end, &60_000u16.to_le_bytes());
        let r = open_package_bytes(bytes, &Limits::default());
        assert!(
            matches!(r, Err(OpenError::TooManyParts)),
            "{from_end}: {r:?}"
        );
    }
}

#[test]
fn zip64_marker_counts_central_headers() {
    // 項目数・中央ディレクトリの大きさ・位置のどれか1つが最大値なら、署名を数えて判定する。
    let markers: [(usize, &[u8]); 4] = [
        (14, &[0xFF; 2]),
        (12, &[0xFF; 2]),
        (10, &[0xFF; 4]),
        (6, &[0xFF; 4]),
    ];
    for (from_end, value) in markers {
        let mut many = build_raw(&[raw("a.bin", &b"PK\x01\x02".repeat(11))]);
        patch_eocd(&mut many, from_end, value);
        let r = open(many);
        assert!(
            matches!(r, Err(OpenError::TooManyParts)),
            "{from_end}: {r:?}"
        );

        let mut few = build_raw(&[raw("a.bin", b"x")]);
        patch_eocd(&mut few, from_end, value);
        let r = open(few);
        assert!(
            !matches!(r, Err(OpenError::TooManyParts)),
            "{from_end}: {r:?}"
        );
    }
}

fn with_comment(mut bytes: Vec<u8>, len: u16) -> Vec<u8> {
    patch_eocd(&mut bytes, 2, &len.to_le_bytes());
    bytes.extend(std::iter::repeat_n(b'c', usize::from(len)));
    bytes
}

#[test]
fn finds_end_record_behind_longest_comment() {
    let mut bytes = build_raw(&[raw("a.xml", b"<a/>")]);
    patch_eocd(&mut bytes, 12, &60_000u16.to_le_bytes());
    let r = open_package_bytes(with_comment(bytes, u16::MAX), &Limits::default());
    assert!(matches!(r, Err(OpenError::TooManyParts)), "{r:?}");
}

#[test]
fn ignores_end_signature_outside_search_window() -> TestResult {
    // 部品の末尾に偽の終端レコード（6万項目と宣言）を置き、探す範囲（末尾 65562 バイト）の
    // すぐ外（末尾から 65590 バイト）に来るよう注釈の長さを合わせる。
    let mut fake = b"PK\x05\x06\0\0\0\0".to_vec();
    fake.extend_from_slice(&60_000u16.to_le_bytes());
    fake.extend_from_slice(&60_000u16.to_le_bytes());
    fake.extend_from_slice(&[0; 10]);
    // 偽の位置 = 注釈 + 終端 22 + 中央 (46 + 5) + 偽 22
    let bytes = with_comment(build_raw(&[raw("a.bin", &fake)]), 65_495);
    let pkg = open(bytes)?;
    assert_eq!(pkg.read_part("/a.bin")?, fake);
    Ok(())
}

// ---- 理由の文言 ----

#[test]
fn error_reason_and_source() {
    let e = OpenError::TooManyParts;
    assert_eq!(e.reason(), "中の部品の数が多すぎます");
    assert_eq!(
        e.to_string(),
        "このファイルは開けません（理由: 中の部品の数が多すぎます）"
    );
    assert!(e.source().is_none());
    let io = OpenError::from(std::io::Error::other("x"));
    assert_eq!(io.source().map(|s| s.to_string()).as_deref(), Some("x"));
}

// ---- XML 部品の上限・入れ子の上限 ----

#[test]
fn xml_part_limit_exact_and_one_over() -> TestResult {
    let limit = small().max_xml_part_size as usize;
    let ok = vec![b'a'; limit];
    let over = vec![b'a'; limit + 1];
    let pkg = open(build_raw(&[raw("ok.xml", &ok), raw("over.xml", &over)]))?;
    assert_eq!(pkg.read_xml_part("/ok.xml")?.len(), limit);
    assert!(matches!(
        pkg.read_xml_part("/over.xml"),
        Err(OpenError::PartTooLarge)
    ));
    // XML として読まなければ部品の上限だけが効く（画像などは大きくてよい）
    assert_eq!(pkg.read_part("/over.xml")?.len(), limit + 1);
    Ok(())
}

#[test]
fn nested_limits_shrink_to_outer_rest() -> TestResult {
    let pkg = open(build_raw(&[raw("a.bin", &[0u8; 1000])]))?;
    let n = pkg.nested_limits();
    // 合計の残り（1 MiB − 1000）は1部品の上限（256 KiB）より大きいので部品の上限になる
    assert_eq!(n.max_total_size, small().max_part_size);
    assert_eq!(n.max_part_size, small().max_part_size);
    assert_eq!(n.max_xml_part_size, small().max_xml_part_size);
    assert_eq!(n.max_parts, small().max_parts);

    let mut limits = small();
    limits.max_total_size = 1500;
    let pkg = open_package_bytes(build_raw(&[raw("a.bin", &[0u8; 1000])]), &limits)?;
    let n = pkg.nested_limits();
    assert_eq!(n.max_total_size, 500);
    assert_eq!(n.max_part_size, 500);
    assert_eq!(n.max_xml_part_size, 500);
    Ok(())
}

// ---- 共有で開く・読む（D-105） ----

#[test]
fn read_part_shared_matches_read_part() -> TestResult {
    let data: Vec<u8> = (0..3000u32).map(|i| (i % 13) as u8).collect();
    let pkg = open(build_deflated(&[
        ("ppt/a.bin", data.clone()),
        ("e.bin", Vec::new()),
    ])?)?;
    assert_eq!(&pkg.read_part_shared("/ppt/a.bin")?[..], &data[..]);
    assert_eq!(pkg.read_part_shared("/PPT/A.BIN")?.len(), data.len());
    assert!(pkg.read_part_shared("/e.bin")?.is_empty());
    assert!(matches!(
        pkg.read_part_shared("/none.bin"),
        Err(OpenError::PartNotFound)
    ));
    Ok(())
}

#[test]
fn read_part_shared_rejects_corrupt_parts() -> TestResult {
    let mut longer = raw("ppt/a.xml", b"<aaaaaaaa/>");
    longer.declared_size = Some(3);
    let mut shorter = raw("ppt/b.xml", b"<a/>");
    shorter.declared_size = Some(400);
    let mut crc = raw("ppt/c.xml", b"<a/>");
    crc.crc = Some(0xDEAD_BEEF);
    let pkg = open(build_raw(&[longer, shorter, crc]))?;
    for part in ["/ppt/a.xml", "/ppt/b.xml", "/ppt/c.xml"] {
        let r = pkg.read_part_shared(part);
        assert!(matches!(r, Err(OpenError::CorruptPart)), "{part}: {r:?}");
    }
    Ok(())
}

/// 1部品の上限ちょうどは共有でも読め、1つ超えは開く時点で断る。
#[test]
fn read_part_shared_exact_part_limit_and_one_over() -> TestResult {
    let limit = small().max_part_size as usize;
    let pkg = open(build_raw(&[raw("a.bin", &vec![7u8; limit])]))?;
    let got = pkg.read_part_shared("/a.bin")?;
    assert_eq!(got.len(), limit);
    assert!(got.iter().all(|&b| b == 7));

    let mut e = raw("a.bin", &[7u8; 16]);
    e.declared_size = Some(limit as u32 + 1);
    let mut limits = small();
    limits.max_ratio = 1_000_000;
    let r = open_package_shared(Arc::new(build_raw(&[e])), &limits);
    assert!(matches!(r, Err(OpenError::PartTooLarge)), "{r:?}");
    Ok(())
}

/// 合計の上限ちょうどは共有でも開け、1バイト超えは断る。断っても呼ぶ側のバイト列は残り、
/// 開いた `Package` を捨てれば写さずに `Vec` に戻せる。
#[test]
fn open_package_shared_exact_total_limit_and_one_over() -> TestResult {
    let bytes = Arc::new(build_raw(&[raw("a.bin", &[1u8; 200])]));
    let mut limits = small();
    limits.max_total_size = bytes.len() as u64;
    let pkg = open_package_shared(Arc::clone(&bytes), &limits)?;
    assert_eq!(pkg.raw_bytes(), &bytes[..]);
    assert_eq!(pkg.read_part_shared("/a.bin")?.len(), 200);
    drop(pkg);
    assert_eq!(Arc::strong_count(&bytes), 1);

    limits.max_total_size -= 1;
    let before = bytes.to_vec();
    let r = open_package_shared(Arc::clone(&bytes), &limits);
    assert!(matches!(r, Err(OpenError::TotalTooLarge)), "{r:?}");
    let back = Arc::try_unwrap(bytes).map_err(|_| "まだ共有されている")?;
    assert_eq!(back, before);
    Ok(())
}

/// 壊れた zip で失敗しても、呼ぶ側のバイト列はそのまま戻せる。
#[test]
fn open_package_shared_failure_keeps_bytes() -> TestResult {
    let bytes = Arc::new(b"not a zip at all".to_vec());
    let r = open_package_shared(Arc::clone(&bytes), &small());
    assert!(matches!(r, Err(OpenError::InvalidZip)), "{r:?}");
    let back = Arc::try_unwrap(bytes).map_err(|_| "まだ共有されている")?;
    assert_eq!(back, b"not a zip at all");
    Ok(())
}

#[test]
fn read_part_drops_the_bom_of_xml_parts_only() -> TestResult {
    let data = b"\xEF\xBB\xBF<a/>".to_vec();
    let pkg = open(build_deflated(&[
        ("w/a.xml", data.clone()),
        ("w/a.bin", data.clone()),
    ])?)?;
    assert_eq!(pkg.read_part("/w/a.xml")?, b"<a/>");
    assert_eq!(pkg.read_part("/w/a.bin")?, data);
    Ok(())
}

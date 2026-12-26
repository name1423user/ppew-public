//! 表の上の写真の追加・移動・削除と保存（`cargo test -p ppew-sml picture_`）。画像はこの中の自作の 1x1 の PNG。
#![allow(clippy::disallowed_methods)]

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::sync::Arc;

use ppew_sml::*;

/// 1x1 の PNG。`tag` を後ろに足すと、別の中身の画像になる。
fn png(tag: u8) -> Arc<[u8]> {
    let mut d = vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
        0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8,
        0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0, 0x00, 0x00, 0x00,
        0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    d.push(tag);
    d.into()
}

fn cell(row: i32, col: i32) -> CellAnchor {
    CellAnchor {
        row,
        col,
        row_off: 0,
        col_off: 0,
    }
}

fn one(row: i32, col: i32) -> ChartAnchor {
    ChartAnchor::OneCell {
        from: cell(row, col),
        cx: 952_500,
        cy: 476_250,
    }
}

fn add(wb: &mut Workbook, sheet: u32, anchor: ChartAnchor, data: Arc<[u8]>) {
    wb.apply(Edit::AddPicture {
        sheet,
        anchor,
        data,
    })
    .expect("足せない");
}

/// 写真だけの（位置, 中身の長さ, 形式）。
fn pictures(wb: &Workbook, sheet: u32) -> Vec<(ChartAnchor, usize, Option<&'static str>)> {
    wb.charts(sheet)
        .into_iter()
        .filter_map(|c| match c.content {
            ChartContent::Picture(p) => Some((c.anchor, p.data.len(), p.format)),
            _ => None,
        })
        .collect()
}

fn entries(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
    let mut out = BTreeMap::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).expect("部品");
        let name = f.name().expect("名前").to_string();
        let mut data = Vec::new();
        f.read_to_end(&mut data).expect("読めない");
        out.insert(name, data);
    }
    out
}

fn rezip(e: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in e {
        z.start_file(name.as_str(), zip::write::SimpleFileOptions::default())
            .expect("始め");
        z.write_all(data).expect("書き");
    }
    z.finish().expect("閉じ").into_inner()
}

fn media(bytes: &[u8]) -> Vec<String> {
    let names = entries(bytes).into_keys();
    names.filter(|n| n.starts_with("xl/media/")).collect()
}

fn text(bytes: &[u8], name: &str) -> String {
    String::from_utf8(entries(bytes).remove(name).expect(name)).expect("UTF-8")
}

/// 開いて、往復保存の元にする。
fn open(bytes: &[u8]) -> Workbook {
    let mut wb = open_xlsx_bytes(bytes).expect("開けない");
    wb.set_save_target(SaveTarget::Preserving(bytes.to_vec().into()));
    wb
}

fn save(orig: &[u8], wb: &Workbook) -> Vec<u8> {
    let out = save_xlsx_preserving(orig, wb).expect("保存できない");
    if let Ok(dir) = std::env::var("PPEW_SML_DUMP") {
        std::fs::write(format!("{dir}/picture.xlsx"), &out).expect("書けない");
    }
    out
}

/// drawing の無いブック。
fn plain() -> Vec<u8> {
    let mut wb = new_workbook().expect("新規");
    wb.set_input(0, 1, 1, "1").expect("入力");
    save_xlsx_new(&wb).expect("保存")
}

/// 写真が1つあるブック（drawing1 がある）。
fn with_one() -> Vec<u8> {
    let base = plain();
    let mut wb = open(&base);
    add(&mut wb, 0, one(5, 2), png(0));
    save(&base, &wb)
}

#[test]
fn picture_add_saves_and_reopens() {
    let base = plain();
    let mut wb = open(&base);
    add(&mut wb, 0, one(5, 2), png(0));
    add(&mut wb, 0, one(8, 2), png(0));
    add(&mut wb, 0, one(11, 2), png(1));
    let want = pictures(&wb, 0);
    assert_eq!(want[0], (one(5, 2), png(0).len(), Some("png")));
    let out = save(&base, &wb);
    // 同じ中身は1つ
    assert_eq!(media(&out), ["xl/media/image1.png", "xl/media/image2.png"]);
    let ct = text(&out, "[Content_Types].xml");
    assert_eq!(ct.matches("Extension=\"png\"").count(), 1, "{ct}");
    assert!(text(&out, "xl/drawings/drawing1.xml").contains("noChangeAspect=\"1\""));
    assert_eq!(pictures(&open(&out), 0), want);
    // 新しい .xlsx として書いても同じ
    let fresh = save_xlsx_new(&wb).expect("保存");
    assert_eq!(pictures(&open(&fresh), 0), want);
}

#[test]
fn picture_untouched_parts_keep_their_bytes() {
    let base = with_one();
    let mut wb = open(&base);
    wb.set_input(0, 2, 2, "3").expect("入力");
    let (a, b) = (entries(&base), entries(&save(&base, &wb)));
    for name in [
        "xl/drawings/drawing1.xml",
        "xl/drawings/_rels/drawing1.xml.rels",
        "xl/media/image1.png",
    ] {
        assert_eq!(a[name], b[name], "{name}");
    }
}

#[test]
fn picture_move_delete_undo() {
    let base = with_one();
    let mut wb = open(&base);
    wb.apply(Edit::MoveChart {
        sheet: 0,
        index: 0,
        anchor: one(2, 3),
    })
    .expect("移動");
    assert_eq!(pictures(&open(&save(&base, &wb)), 0)[0].0, one(2, 3));
    wb.apply(Edit::DeleteChart { sheet: 0, index: 0 })
        .expect("削除");
    let out = save(&base, &wb);
    assert_eq!(pictures(&open(&out), 0), []);
    assert_eq!(media(&out), Vec::<String>::new());
    assert!(!text(&out, "xl/drawings/_rels/drawing1.xml.rels").contains("image"));
    wb.undo().expect("戻す");
    wb.undo().expect("戻す");
    assert_eq!(entries(&save(&base, &wb)), entries(&base));
}

#[test]
fn picture_bad_data_changes_nothing() {
    let mut wb = new_workbook().expect("新規");
    let add = |wb: &mut Workbook, data: &[u8]| {
        wb.apply(Edit::AddPicture {
            sheet: 0,
            anchor: one(1, 1),
            data: data.into(),
        })
    };
    let err = |r: Result<_, String>| r.map(|_| ()).expect_err("断るはず");
    assert_eq!(
        err(add(&mut wb, b"<svg/>")),
        ppew_core::image::MSG_IMAGE_FORMAT
    );
    assert_eq!(
        err(add(&mut wb, b"\x89PNG")),
        ppew_core::image::MSG_IMAGE_BROKEN
    );
    assert!(wb.charts(0).is_empty());
}

#[test]
fn picture_shared_relation_stays_until_the_last_use() {
    // 2つのアンカーが同じ r:id を指す drawing
    let base = with_one();
    let mut e = entries(&base);
    let d = String::from_utf8(e["xl/drawings/drawing1.xml"].clone()).expect("UTF-8");
    let from = d.find("<xdr:oneCellAnchor>").expect("アンカー");
    let to = d.find("</xdr:wsDr>").expect("終わり");
    let twice = format!("{}{}{}", &d[..to], &d[from..to], &d[to..]);
    e.insert("xl/drawings/drawing1.xml".into(), twice.into_bytes());
    let base = rezip(&e);
    let mut wb = open(&base);
    assert_eq!(pictures(&wb, 0).len(), 2);
    wb.apply(Edit::DeleteChart { sheet: 0, index: 0 })
        .expect("削除");
    let out = save(&base, &wb);
    assert_eq!(pictures(&open(&out), 0), pictures(&wb, 0));
    assert_eq!(media(&out), ["xl/media/image1.png"]);
    wb.apply(Edit::DeleteChart { sheet: 0, index: 0 })
        .expect("削除");
    assert_eq!(media(&save(&base, &wb)), Vec::<String>::new());
}

/// 行・列の挿入削除と写真の操作を一緒に保存しても、二重にずれない。
#[test]
fn picture_with_inserted_and_deleted_lines() {
    let rows = |at| Edit::InsertRows {
        sheet: 0,
        at,
        count: 2,
    };
    let check = |base: &[u8], wb: &Workbook, sheet: u32| {
        let back = open(&save(base, wb));
        assert_eq!(pictures(&back, sheet), pictures(wb, sheet));
    };
    for base in [plain(), with_one()] {
        // 追加 → 行挿入
        let mut wb = open(&base);
        add(&mut wb, 0, one(10, 4), png(1));
        wb.apply(rows(1)).expect("挿入");
        assert_eq!(pictures(&wb, 0).last().map(|p| p.0), Some(one(12, 4)));
        check(&base, &wb, 0);
        // 行挿入 → 追加
        let mut wb = open(&base);
        wb.apply(rows(1)).expect("挿入");
        add(&mut wb, 0, one(10, 4), png(1));
        check(&base, &wb, 0);
    }
    let base = with_one();
    // 移動 + 列削除
    let mut wb = open(&base);
    wb.apply(Edit::MoveChart {
        sheet: 0,
        index: 0,
        anchor: one(7, 6),
    })
    .expect("移動");
    wb.apply(Edit::DeleteColumns {
        sheet: 0,
        at: 1,
        count: 2,
    })
    .expect("列削除");
    assert_eq!(pictures(&wb, 0)[0].0, one(7, 4));
    check(&base, &wb, 0);
    // 削除 + 行挿入
    let mut wb = open(&base);
    wb.apply(Edit::DeleteChart { sheet: 0, index: 0 })
        .expect("削除");
    wb.apply(rows(1)).expect("挿入");
    check(&base, &wb, 0);
    // 複製したシート（複製の後に挿入し、写しに足す）
    let mut wb = open(&base);
    wb.apply(Edit::DuplicateSheet { sheet: 0 }).expect("複製");
    wb.apply(Edit::InsertRows {
        sheet: 1,
        at: 1,
        count: 3,
    })
    .expect("挿入");
    add(&mut wb, 1, one(2, 2), png(1));
    assert_eq!(pictures(&wb, 1)[0].0, one(8, 2));
    check(&base, &wb, 0);
    check(&base, &wb, 1);
}

#[test]
fn picture_of_a_copy_survives_deleting_the_source_sheet() {
    let base = with_one();
    let mut wb = open(&base);
    wb.apply(Edit::DuplicateSheet { sheet: 0 }).expect("複製");
    wb.apply(Edit::DeleteSheet { sheet: 0 }).expect("削除");
    let out = save(&base, &wb);
    assert_eq!(media(&out), ["xl/media/image1.png"]);
    assert_eq!(pictures(&open(&out), 0), pictures(&wb, 0));
}

/// Excel の既定（twoCellAnchor・editAs="oneCell"・spPr に大きさ）の写真。
#[test]
fn picture_that_does_not_stretch() {
    let base = plain();
    let mut wb = open(&base);
    let two = ChartAnchor::TwoCell {
        from: cell(5, 2),
        to: cell(9, 4),
    };
    add(&mut wb, 0, two, png(0));
    let mut e = entries(&save(&base, &wb));
    let d = String::from_utf8(e["xl/drawings/drawing1.xml"].clone())
        .expect("UTF-8")
        .replace(
            "<xdr:twoCellAnchor>",
            "<xdr:twoCellAnchor editAs=\"oneCell\">",
        )
        .replace(
            "<a:ext cx=\"0\" cy=\"0\"/>",
            "<a:ext cx=\"952500\" cy=\"476250\"/>",
        );
    e.insert("xl/drawings/drawing1.xml".into(), d.clone().into_bytes());
    let base = rezip(&e);
    let mut wb = open(&base);
    assert_eq!(pictures(&wb, 0)[0].0, one(5, 2));
    // 何も変えなければ XML は元のまま
    assert_eq!(text(&save(&base, &wb), "xl/drawings/drawing1.xml"), d);
    // 列幅を変えたシートでは、伸びない置き方に書き直す
    wb.apply(Edit::SetColumnWidth {
        sheet: 0,
        first: 2,
        last: 2,
        width: 30.0,
    })
    .expect("幅");
    let out = save(&base, &wb);
    let new = text(&out, "xl/drawings/drawing1.xml");
    assert!(!new.contains("twoCellAnchor"), "{new}");
    assert!(new.contains("<xdr:oneCellAnchor>"), "{new}");
    let pic = |s: &str| s[s.find("<xdr:pic").unwrap()..s.find("<xdr:clientData").unwrap()].into();
    let (a, b): (String, String) = (pic(&d), pic(&new));
    assert_eq!(a, b);
    assert_eq!(pictures(&open(&out), 0), pictures(&wb, 0));
}

#[test]
fn picture_bytes_limit_exact_and_one_over() {
    let base = with_one();
    let open = |n| {
        let l = SmlLimits {
            max_chart_bytes: n,
            ..SmlLimits::default()
        };
        open_xlsx_bytes_with(&base, &l).expect("開けない")
    };
    // 中身の長さ + 枠の 256
    let exact = png(0).len() as u64 + 256;
    assert_eq!(pictures(&open(exact), 0)[0].2, Some("png"));
    assert!(open(exact).warnings().is_empty());
    let over = open(exact - 1);
    assert_eq!(pictures(&over, 0), [(one(5, 2), 0, None)]);
    assert_eq!(over.warnings(), [MSG_TOO_MANY_CHARTS.to_string()]);
}

#[test]
fn picture_is_not_part_of_csv() {
    let (mut wb, info) = open_csv_bytes(b"a,b\n1,2\n", &CsvOptions::default()).expect("開けない");
    let before = save_csv(&wb, &info);
    add(&mut wb, 0, one(1, 1), png(0));
    assert_eq!(save_csv(&wb, &info), before);
}

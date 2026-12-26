//! 部品の追加・削除ができる保存（`save_with_parts_to_vec`、D-058）。
#![allow(clippy::disallowed_methods)]

mod common;

use ppew_core::package::{Limits, Package, open_package, open_package_bytes};
use ppew_ooxml::{PartChanges, SaveError, save_with_changes_to_vec, save_with_parts_to_vec};

const CT: &str = "/[Content_Types].xml";
const CHART: &str = "/ppt/charts/chart99.xml";
const CHART_CT: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";

fn pkg() -> Package {
    open_package(common::fixture("basic.pptx"), &Limits::default()).unwrap()
}

fn ct_text(p: &Package) -> String {
    String::from_utf8(p.read_part(CT).unwrap()).unwrap()
}

/// 元の目次に chart99 の Override を足したもの。
fn ct_with_chart(p: &Package) -> Vec<u8> {
    ct_text(p)
        .replace(
            "</Types>",
            &format!(r#"<Override PartName="{CHART}" ContentType="{CHART_CT}"/></Types>"#),
        )
        .into_bytes()
}

fn assert_same_parts(a: &Package, b: &Package, skip: &[&str]) {
    for name in a.part_names() {
        if skip.iter().any(|s| s.eq_ignore_ascii_case(name)) {
            continue;
        }
        assert_eq!(
            a.read_part(name).unwrap(),
            b.read_part(name).unwrap(),
            "{name}"
        );
    }
}

#[test]
fn added_part_round_trips_with_override() {
    let p = pkg();
    let mut changes = PartChanges::new();
    changes.insert(CHART.to_owned(), b"<c:chartSpace/>".to_vec());
    changes.insert(CT.to_owned(), ct_with_chart(&p));
    let out = open_package_bytes(
        save_with_parts_to_vec(&p, &changes, &[]).unwrap(),
        &Limits::default(),
    )
    .unwrap();
    assert_eq!(out.read_part(CHART).unwrap(), b"<c:chartSpace/>");
    assert!(ct_text(&out).contains(&format!(r#"PartName="{CHART}" ContentType="{CHART_CT}""#)));
    assert_same_parts(&p, &out, &[CT]);
}

#[test]
fn removed_part_goes_with_its_override() {
    let p = pkg();
    let gone = "/ppt/tableStyles.xml";
    assert!(ct_text(&p).contains(r#"PartName="/ppt/tableStyles.xml""#));
    // 大文字小文字の違いは同じ部品として扱う
    let out =
        save_with_parts_to_vec(&p, &PartChanges::new(), &["/PPT/TableStyles.xml".into()]).unwrap();
    let out = open_package_bytes(out, &Limits::default()).unwrap();
    assert!(!out.contains(gone));
    assert!(!ct_text(&out).contains("tableStyles"));
    assert_eq!(out.part_names().count() + 1, p.part_names().count());
    assert_same_parts(&out, &p, &[CT]);
}

#[test]
fn nothing_removed_keeps_content_types_bytes() {
    let p = pkg();
    let out = save_with_parts_to_vec(&p, &PartChanges::new(), &[]).unwrap();
    let out = open_package_bytes(out, &Limits::default()).unwrap();
    assert_same_parts(&p, &out, &[]);
}

#[test]
fn added_part_without_content_type_is_refused() {
    let p = pkg();
    let mut changes = PartChanges::new();
    changes.insert("/ppt/charts/chart99.zzz".to_owned(), b"x".to_vec());
    let r = save_with_parts_to_vec(&p, &changes, &[]);
    assert!(matches!(r, Err(SaveError::Unsupported(_))));
    // 拡張子の Default があれば Override は要らない（.xml は basic.pptx に Default がある）
    let mut changes = PartChanges::new();
    changes.insert("/ppt/extra/data.XML".to_owned(), b"<a/>".to_vec());
    assert!(save_with_parts_to_vec(&p, &changes, &[]).is_ok());
}

#[test]
fn bad_inputs_are_refused() {
    let p = pkg();
    let none = PartChanges::new();
    for name in [CT, "/_rels/.rels", "/[CONTENT_TYPES].XML"] {
        let r = save_with_parts_to_vec(&p, &none, &[name.into()]);
        assert!(matches!(r, Err(SaveError::Unsupported(_))), "{name}");
    }
    // 無い部品の削除はエラー
    let r = save_with_parts_to_vec(&p, &none, &["/ppt/nothing.xml".into()]);
    assert!(matches!(r, Err(SaveError::UnknownPart)));
    // 書き直す部品の削除
    let mut changes = PartChanges::new();
    changes.insert("/ppt/tableStyles.xml".to_owned(), b"<a/>".to_vec());
    let r = save_with_parts_to_vec(&p, &changes, &["/ppt/TABLESTYLES.xml".into()]);
    assert!(matches!(r, Err(SaveError::Unsupported(_))));
    // パッケージの外を指す名前・大文字小文字だけ違う重複
    for bad in [
        "/ppt/../evil.xml",
        "/../evil.xml",
        "ppt/evil.xml",
        "/ppt/a%2Fb.xml",
    ] {
        let mut changes = PartChanges::new();
        changes.insert(bad.to_owned(), b"<a/>".to_vec());
        let r = save_with_parts_to_vec(&p, &changes, &[]);
        assert!(matches!(r, Err(SaveError::Unsupported(_))), "{bad}");
    }
    // バックスラッシュは区切りとして正規化した名前で書く
    let mut changes = PartChanges::new();
    changes.insert("/ppt\\new.xml".to_owned(), b"<a/>".to_vec());
    let out = save_with_parts_to_vec(&p, &changes, &[]).unwrap();
    let out = open_package_bytes(out, &Limits::default()).unwrap();
    assert_eq!(out.read_part("/ppt/new.xml").unwrap(), b"<a/>");
    let mut changes = PartChanges::new();
    changes.insert("/ppt/x.xml".to_owned(), b"<a/>".to_vec());
    changes.insert("/PPT/X.xml".to_owned(), b"<b/>".to_vec());
    let r = save_with_parts_to_vec(&p, &changes, &[]);
    assert!(matches!(r, Err(SaveError::Unsupported(_))));
}

#[test]
fn save_with_changes_still_refuses_new_parts() {
    let p = pkg();
    let mut changes = PartChanges::new();
    changes.insert(CHART.to_owned(), b"<c:chartSpace/>".to_vec());
    changes.insert(CT.to_owned(), ct_with_chart(&p));
    let r = save_with_changes_to_vec(&p, &changes);
    assert!(matches!(r, Err(SaveError::UnknownPart)));
}

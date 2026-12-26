//! UX-03（D-167）: つながった数字の部品を .pptx に足して、読み戻し、書き直す。
#![allow(clippy::disallowed_methods)]

use ppew_core::links::Link;
use ppew_core::model::Presentation;
use ppew_core::package::{Limits, Package, open_package};
use ppew_ooxml::{load_links, load_presentation, save_presentation_linked};

fn open(path: &std::path::Path) -> (Package, Presentation) {
    let pkg = open_package(path, &Limits::default()).unwrap();
    let pres = load_presentation(&pkg).unwrap();
    (pkg, pres)
}

#[test]
fn links_survive_save_and_reopen() {
    let dir = std::env::temp_dir().join(format!("ppew-links-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let first = dir.join("a.pptx");
    let second = dir.join("b.pptx");
    let third = dir.join("c.pptx");
    ppew_ooxml::save_presentation_new(
        &Presentation::default(),
        &first,
        ppew_core::fsio::Existing::Own,
    )
    .unwrap();
    let (pkg, pres) = open(&first);
    assert!(load_links(&pkg).is_empty());

    let mut link = Link {
        file: "表.xlsx".into(),
        sheet: "予算".into(),
        cell: "B3".into(),
        value: "100".into(),
        place: "/ppt/slides/slide1.xml#2".into(),
    };
    let save = |pkg: &Package, pres: &Presentation, link: &Link, to: &std::path::Path| {
        let links = std::slice::from_ref(link);
        save_presentation_linked(
            pkg,
            pres,
            pres,
            Some(links),
            to,
            ppew_core::fsio::Existing::Own,
            |_| Ok(()),
        )
        .unwrap();
    };
    save(&pkg, &pres, &link, &second);
    let (pkg, pres) = open(&second);
    assert_eq!(load_links(&pkg), vec![link.clone()]);

    link.value = "200".into();
    save(&pkg, &pres, &link, &third);
    let (pkg, _) = open(&third);
    assert_eq!(load_links(&pkg), vec![link]);
    let ours = pkg
        .part_names()
        .filter(|n| n.to_ascii_lowercase().contains("ppewlinks"));
    assert_eq!(ours.count(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

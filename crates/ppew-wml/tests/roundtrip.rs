use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::save::roundtrip_bytes;
use std::path::{Path, PathBuf};

fn check(path: &Path) {
    let before = std::fs::read(path).unwrap();
    let after = roundtrip_bytes(before.clone()).unwrap();
    let (a, b) = (
        open_package_bytes(before, &Limits::default()).unwrap(),
        open_package_bytes(after, &Limits::default()).unwrap(),
    );
    let names: Vec<_> = a.part_names().collect();
    assert_eq!(names.len(), b.part_names().count(), "{path:?}");
    for n in names {
        assert_eq!(
            a.read_part(n).unwrap(),
            b.read_part(n).unwrap(),
            "{path:?} {n}"
        );
    }
}

fn docx_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return vec![];
    };
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "docx"))
        .collect()
}

#[test]
fn roundtrip_own_fixtures() {
    let own = docx_in(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures"));
    assert!(own.len() >= 4);
    own.iter().for_each(|p| check(p));
}

#[test]
fn roundtrip_external_fixtures() {
    let Ok(dir) = std::env::var("PPEW_FIXTURES") else {
        return;
    };
    docx_in(Path::new(&dir)).iter().for_each(|p| check(p));
}

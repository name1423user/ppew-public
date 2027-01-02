use ppew_pdfcore::load::Limits;

use super::*;
use crate::sign_ui::tests::{job, make_p12, tiny_pdf, tmp_dir};

fn pages(bytes: &[u8]) -> usize {
    PageDoc::open(bytes, &Limits::default())
        .unwrap()
        .page_count()
}

fn typed(mut d: Dialog, by_: SplitBy, text: &str) -> Dialog {
    if let Kind::Split { by, .. } = &mut d.kind {
        *by = by_;
    }
    d.input.replace(None, text);
    d
}

#[test]
fn merge_dialog_reads_ranges_and_counts() {
    assert_eq!(parse_ranges("1-3, 5", 9), Some(vec![0..3, 4..5]));
    assert_eq!(parse_ranges("1-3,4-", 9), Some(vec![0..3, 3..9]));
    // ページ数が分からない・超えた開始は受け付けない。
    assert_eq!(parse_ranges("4-", 0), None);
    assert_eq!(parse_ranges("10-", 9), None);
    for bad in ["", "0", "3-1", "1,", "a", "1-2-3"] {
        assert_eq!(parse_ranges(bad, 9), None, "{bad}");
    }
    let split = || Dialog::split("a.pdf".into());
    let full = typed(split(), SplitBy::Ranges, "１ー２、４");
    assert_eq!(
        full.job(),
        Ok(Job::Ranges("a.pdf".into(), vec![0..2, 3..4]))
    );
    assert_eq!(
        typed(split(), SplitBy::Every, "3").job(),
        Ok(Job::Every("a.pdf".into(), 3))
    );
    assert_eq!(typed(split(), SplitBy::Every, "0").job(), Err(COUNT_TEXT));
    assert_eq!(Dialog::merge(vec!["a.pdf".into()]).job(), Err(FEW_TEXT));
}

#[test]
fn merge_dialog_moves_files_within_bounds() {
    let mut f: Vec<PathBuf> = vec!["a".into(), "b".into()];
    move_file(&mut f, 0, false);
    move_file(&mut f, 1, true);
    move_file(&mut f, 9, false);
    assert_eq!(f, [PathBuf::from("a"), "b".into()]);
    move_file(&mut f, 1, false);
    assert_eq!(f, [PathBuf::from("b"), "a".into()]);
}

#[test]
fn merge_dialog_merges_splits_and_never_overwrites() {
    let dir = tmp_dir("merge_dialog");
    let a = dir.join("a.pdf");
    std::fs::write(&a, tiny_pdf()).unwrap();
    let merged = run(&Job::Merge {
        files: vec![a.clone(), a.clone()],
        options: Default::default(),
    })
    .unwrap();
    assert!(!merged.breaks_signature);
    assert_eq!(pages(&merged.outputs[0].1), 2);

    assert_eq!(write_merged(&a, b"x"), Err(MERGE_EXISTS_TEXT));
    assert_eq!(std::fs::read(&a).unwrap(), tiny_pdf());
    let two = dir.join("two.pdf");
    std::fs::write(&two, &merged.outputs[0].1).unwrap();
    assert_eq!(
        run(&Job::Ranges(two.clone(), std::iter::once(0..3).collect())).unwrap_err(),
        OUTSIDE_TEXT
    );
    let parts = run(&Job::Every(two, 1)).unwrap().outputs;
    assert_eq!(parts.len(), 2);

    // 2つ目の名前が先にあれば、1つ目も作らない。
    std::fs::write(dir.join(&parts[1].0), b"keep").unwrap();
    assert_eq!(write_all(&dir, &parts), Err(EXISTS_TEXT));
    assert!(!dir.join(&parts[0].0).exists());
    assert_eq!(std::fs::read(dir.join(&parts[1].0)).unwrap(), b"keep");
    std::fs::remove_file(dir.join(&parts[1].0)).unwrap();
    write_all(&dir, &parts).unwrap();
    assert_eq!(pages(&std::fs::read(dir.join(&parts[0].0)).unwrap()), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn merge_dialog_warns_when_any_input_is_signed() {
    let dir = tmp_dir("merge_dialog_signed");
    let plain = dir.join("plain.pdf");
    std::fs::write(&plain, tiny_pdf()).unwrap();
    std::fs::write(dir.join("a.pdf"), tiny_pdf()).unwrap();
    let made = make_p12(3600);
    let j = job(&dir, &made, &made.password);
    let signed = j.path.clone();
    crate::sign_ui::sign_and_write(j).unwrap();

    let merged = run(&Job::Merge {
        files: vec![plain.clone(), signed.clone()],
        options: Default::default(),
    })
    .unwrap();
    assert!(merged.breaks_signature);
    assert!(run(&Job::Every(signed, 1)).unwrap().breaks_signature);
    assert!(!run(&Job::Every(plain, 1)).unwrap().breaks_signature);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn merge_dialog_counts_pages_and_checks_the_destination() {
    let dir = tmp_dir("merge_dialog_dest");
    let a = dir.join("a.pdf");
    std::fs::write(&a, tiny_pdf()).unwrap();
    let mut d = Dialog::merge(vec![a.clone(), a.clone()]);
    assert_eq!((d.total_pages(), d.uncounted().len()), (None, 2));
    d.counts.insert(a.clone(), page_count(&a));
    assert_eq!(d.total_pages(), Some(2));
    assert_eq!(page_count(&dir.join("no.pdf")), None);

    assert_eq!(d.destination(), Ok(dir.join("結合.pdf")));
    d.input = Default::default();
    assert_eq!(d.destination(), Err(NAME_TEXT));
    d.input.replace(None, "a");
    assert_eq!(d.destination(), Err(MERGE_EXISTS_TEXT));
    d.input.replace(None, ".v2");
    assert_eq!(d.destination(), Ok(dir.join("a.v2.pdf")));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn pressing_the_same_arrow_twice_moves_the_same_file_twice() {
    let names = |f: &[PathBuf]| {
        f.iter()
            .map(|p| p.display().to_string())
            .collect::<String>()
    };
    let mut files: Vec<PathBuf> = ["a", "b", "c"].into_iter().map(PathBuf::from).collect();
    let r = move_again(&mut files, None, 0, true);
    let r = move_again(&mut files, Some(r), 0, true);
    assert_eq!(names(&files), "bca");
    // 端まで来たら何もしない。別のボタンはその行のファイルを動かす。
    let r = move_again(&mut files, Some(r), 0, true);
    assert_eq!(names(&files), "bca");
    move_again(&mut files, Some(r), 1, false);
    assert_eq!(names(&files), "cba");
}

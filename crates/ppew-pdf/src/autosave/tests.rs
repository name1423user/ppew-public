use super::*;
use crate::annotate_ui::{AnnotState, Draft, PageGeom, Tool};
use crate::reader_mode::Mode;
use crate::sign_ui::tests::{tiny_pdf, tmp_dir};
use ppew_pdfcore::save::load_annotations;

fn job(path: &Path, base: Option<Arc<Vec<u8>>>, st: &AnnotState, backup: bool) -> Job {
    Job {
        path: path.to_path_buf(),
        base,
        known: Stamp::read(path),
        model: st.model.clone(),
        values: Vec::new(),
        sizes: Vec::new(),
        backup,
        password: None,
    }
}

fn square() -> AnnotState {
    let mut st = AnnotState::default();
    st.init_pages(&[(595.0, 842.0)]);
    let mut d = Draft::begin(Some(Tool::Square), Mode::Edit, 0, [10.0, 10.0]).unwrap();
    d.update([50.0, 50.0]);
    st.draft = Some(d);
    assert!(st.commit(&PageGeom {
        origin: [0.0, 0.0],
        width: 595.0,
        height: 842.0,
        rotation: 0,
    }));
    st
}

fn backups(path: &Path) -> Vec<Vec<u8>> {
    let key = files::file_key(path);
    // 控えを一度も作っていなければ、フォルダも無い。
    files::list(&backup_dir().unwrap())
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, k, _)| *k == key)
        .map(|(p, _, _)| std::fs::read(p).unwrap())
        .collect()
}

#[test]
fn autosave_atomic_undo_after_save_writes_the_original_again() {
    let dir = tmp_dir("autosave_undo");
    let path = dir.join("a.pdf");
    let original = tiny_pdf();
    std::fs::write(&path, &original).unwrap();
    let mut st = square();
    let first = run(job(&path, None, &st, true)).unwrap();
    let saved = std::fs::read(&path).unwrap();
    assert!(saved.len() > original.len() && saved.starts_with(&original));
    assert_eq!(backups(&path), vec![original.clone()]);
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        1,
        "一時ファイルが残らない"
    );
    // 保存の後も元に戻せる。
    assert!(st.undo(Mode::Edit));
    run(job(&path, Some(first.base), &st, false)).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn autosave_atomic_edits_annotations_already_in_the_file_once() {
    let dir = tmp_dir("autosave_existing");
    let path = dir.join("a.pdf");
    std::fs::write(&path, tiny_pdf()).unwrap();
    run(job(&path, None, &square(), false)).unwrap();
    let opened = std::fs::read(&path).unwrap();
    // 開き直すと、ファイルの注釈がモデルに入って選べる。
    let doc = crate::page_view::document(Arc::new(opened.clone())).unwrap();
    let mut st = AnnotState::default();
    st.init_pages(&doc.sizes);
    st.model.annotations = doc.annotations.clone();
    let g = PageGeom {
        origin: [0.0, 0.0],
        width: 595.0,
        height: 842.0,
        rotation: 0,
    };
    let count = |bytes: &[u8]| load_annotations(bytes, &Limits::default()).unwrap();
    assert!(st.select_at(Mode::Edit, &g, 0, [30.0, 30.0]));
    st.moving = None;
    assert!(st.nudge_selected(Mode::Edit, &g, 100.0, 0.0));
    let first = run(job(&path, Some(doc.bytes.clone()), &st, false)).unwrap();
    // 2回保存しても増えず、動いた位置は1回分。
    let again = run(job(&path, Some(first.base), &st, false)).unwrap();
    let saved = count(&std::fs::read(&path).unwrap());
    assert_eq!(saved.len(), 1);
    assert_eq!(
        saved[0].value.rect[0],
        doc.annotations[0].value.rect[0] + 100.0
    );
    assert!(st.delete_selected(Mode::Edit));
    let gone = run(job(&path, Some(again.base), &st, false)).unwrap();
    assert!(count(&std::fs::read(&path).unwrap()).is_empty());
    // 元に戻せば、開いた時点の内容に戻る。
    assert!(st.undo(Mode::Edit));
    assert!(st.undo(Mode::Edit));
    run(job(&path, Some(gone.base), &st, false)).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), opened);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn autosave_atomic_refuses_outside_changes_and_missing_file() {
    let dir = tmp_dir("autosave_outside");
    let path = dir.join("a.pdf");
    std::fs::write(&path, tiny_pdf()).unwrap();
    let st = square();
    let stale = job(&path, None, &st, true);
    std::fs::write(&path, b"theirs").unwrap();
    assert_eq!(run(stale).err(), Some(CHANGED_TEXT));
    assert_eq!(std::fs::read(&path).unwrap(), b"theirs");
    std::fs::remove_file(&path).unwrap();
    assert_eq!(run(job(&path, None, &st, false)).err(), Some(CHANGED_TEXT));
    assert!(!path.exists());
    assert_eq!(
        replace(&path, None, Existing::Own, b"x"),
        Err(Fail::Changed)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn autosave_atomic_keeps_ten_backups() {
    let dir = tmp_dir("autosave_ten");
    let path = dir.join("a.pdf");
    for i in 0..11u8 {
        std::fs::write(&path, [i]).unwrap();
        make_backup(&path).unwrap();
        // 控えの名前はミリ秒。
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let mut kept = backups(&path);
    kept.sort();
    assert_eq!(kept, (1..11u8).map(|i| vec![i]).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn external_change_close_saves_waits_or_asks() {
    use External::{Changed, Missing, None as Same};
    assert_eq!(
        close_action(false, false, false, Changed, true),
        CloseStep::Close
    );
    assert_eq!(
        close_action(false, true, false, Same, false),
        CloseStep::Wait
    );
    assert_eq!(
        close_action(true, false, false, Same, false),
        CloseStep::Save
    );
    for (reader, external, failed) in [
        (false, Changed, false),
        (false, Missing, false),
        (true, Same, false),
        (false, Same, true),
    ] {
        assert!(matches!(
            close_action(true, false, reader, external, failed),
            CloseStep::Ask(_)
        ));
    }
    assert!(can_overwrite(Changed, false));
    assert!(!can_overwrite(Changed, true) && !can_overwrite(Missing, false));
    assert_eq!(pdf_path("a".into()), PathBuf::from("a.pdf"));
}

#[test]
fn external_change_overwrite_keeps_their_version_as_a_backup() {
    let dir = tmp_dir("external_overwrite");
    let path = dir.join("a.pdf");
    let original = tiny_pdf();
    std::fs::write(&path, &original).unwrap();
    let mut watcher = files::Watcher::new(Stamp::read(&path));
    std::fs::write(&path, b"theirs").unwrap();
    assert!(watcher.check(Stamp::read(&path)));
    assert_eq!(watcher.state(), External::Changed);
    // 「このまま上書き」: 外の版を知っている形にして、控えを取って書く。
    let base = Some(Arc::new(original.clone()));
    run(job(&path, base, &square(), true)).unwrap();
    assert_eq!(backups(&path), vec![b"theirs".to_vec()]);
    assert!(std::fs::read(&path).unwrap().starts_with(&original));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn external_change_save_as_leaves_their_file_and_backs_up_the_destination() {
    let dir = tmp_dir("external_save_as");
    let (path, dest) = (dir.join("a.pdf"), dir.join("b.pdf"));
    let original = tiny_pdf();
    std::fs::write(&path, b"theirs").unwrap();
    std::fs::write(&dest, b"old b").unwrap();
    let base = Some(Arc::new(original.clone()));
    save_to(job(&path, base, &square(), false), &dest).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"theirs");
    assert!(std::fs::read(&dest).unwrap().starts_with(&original));
    assert_eq!(backups(&dest), vec![b"old b".to_vec()]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn print_copy_has_the_unsaved_annotation_and_leaves_the_file() {
    let dir = std::env::temp_dir().join(format!("ppew-pdf-print-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (path, out) = (dir.join("a.pdf"), dir.join("print.pdf"));
    let original = crate::page_view::tests::tiny_pdf();
    std::fs::write(&path, &original).unwrap();
    print_copy(&job(&path, None, &square(), true), &out).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let printed = std::fs::read(&out).unwrap();
    assert!(printed.len() > original.len() && printed.starts_with(&original[..]));
    std::fs::remove_dir_all(dir).unwrap();
}

/// 書くと開ける大きさ（128MB）を超える内容は、控えも取らずに断る。ちょうどは書く。
#[test]
fn a_result_over_the_open_limit_is_refused_before_writing() {
    let dir = tmp_dir("too_large");
    let path = dir.join("a.pdf");
    let dest = dir.join("b.pdf");
    std::fs::write(&path, b"original").unwrap();
    let max = Limits::default().max_input_bytes;
    let st = AnnotState::default();
    let over = || Some(Arc::new(vec![0; max + 1]));
    assert_eq!(
        run(job(&path, over(), &st, true)).err(),
        Some(ERR_TOO_LARGE)
    );
    assert_eq!(
        save_to(job(&path, over(), &st, false), &dest).err(),
        Some(ERR_TOO_LARGE)
    );
    let known = Stamp::read(&path);
    assert_eq!(
        replace(&path, known, Existing::Opened, &vec![0; max + 1]),
        Err(Fail::TooLarge)
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"original");
    assert!(!dest.exists() && backups(&path).is_empty());
    assert!(replace(&path, known, Existing::Opened, &vec![0; max]).is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

use super::*;
use crate::annotate_ui::{AnnotState, Draft, PageGeom, Tool};
use crate::reader_mode::Mode;
use crate::sign_ui::tests::{tiny_pdf, tmp_dir};

fn job(path: &Path, base: Option<Arc<Vec<u8>>>, st: &AnnotState, backup: bool) -> Job {
    Job {
        path: path.to_path_buf(),
        base,
        known: Stamp::read(path),
        model: st.model.clone(),
        values: Vec::new(),
        backup,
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
    files::list(&backup_dir().unwrap())
        .unwrap()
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
    assert_eq!(replace(&path, None, b"x"), Err(Fail::Changed));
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

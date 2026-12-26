//! 保存先のファイルの扱い（一時ファイル・シンボリックリンク・権限・差し替え直前の確認）。
#![allow(clippy::disallowed_methods)]

mod common;

use std::fs;
use std::path::Path;

use ppew_core::package::{Limits, Package, open_package};
use ppew_ooxml::{
    SaveError, load_presentation, save_presentation_new, save_presentation_with, save_unchanged,
};

fn pkg() -> Package {
    open_package(common::fixture("basic.pptx"), &Limits::default()).unwrap()
}

/// フォルダの中のファイル名（一時ファイルが残っていないかを見る）。
fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn before_replace_sees_finished_temp_and_can_cancel() {
    let dir = common::temp_dir("save_before_replace");
    let out = dir.join("a.pptx");
    fs::write(&out, b"original").unwrap();
    let pkg = pkg();
    let base = load_presentation(&pkg).unwrap();

    // 取りやめると元のまま・一時ファイルも残らない
    let r = save_presentation_with(
        &pkg,
        &base,
        &base,
        &out,
        ppew_core::fsio::Existing::Own,
        |tmp| {
            // Mac では /var が /private/var への別名なので、実体のパスで比べる
            assert_eq!(
                tmp.parent().map(|p| p.canonicalize().unwrap()),
                Some(dir.canonicalize().unwrap())
            );
            assert_eq!(
                fs::read(tmp).unwrap(),
                fs::read(common::fixture("basic.pptx")).unwrap()
            );
            Err(SaveError::Io(std::io::Error::other("changed")))
        },
    );
    assert!(matches!(r, Err(SaveError::Io(_))));
    assert_eq!(fs::read(&out).unwrap(), b"original");
    assert_eq!(names(&dir), ["a.pptx"]);

    // 一時ファイルの形（更新時刻と大きさ）は差し替えの後もそのまま
    let mut seen = None;
    save_presentation_with(
        &pkg,
        &base,
        &base,
        &out,
        ppew_core::fsio::Existing::Own,
        |tmp| {
            let m = fs::metadata(tmp)?;
            seen = Some((m.modified()?, m.len()));
            Ok(())
        },
    )
    .unwrap();
    let m = fs::metadata(&out).unwrap();
    assert_eq!(seen, Some((m.modified().unwrap(), m.len())));
    assert_eq!(names(&dir), ["a.pptx"]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rejects_directory_target() {
    let dir = common::temp_dir("save_dir_target");
    let sub = dir.join("sub.pptx");
    fs::create_dir(&sub).unwrap();
    assert!(matches!(
        save_unchanged(&pkg(), &sub, ppew_core::fsio::Existing::Own),
        Err(SaveError::Io(_))
    ));
    assert!(sub.is_dir());
    assert_eq!(names(&dir), ["sub.pptx"]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn new_file_is_created_and_no_temp_left() {
    let dir = common::temp_dir("save_new_file");
    let out = dir.join("new.pptx");
    let pres = load_presentation(&pkg()).unwrap();
    save_presentation_new(&pres, &out, ppew_core::fsio::Existing::Own).unwrap();
    open_package(&out, &Limits::default()).unwrap();
    assert_eq!(names(&dir), ["new.pptx"]);
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    fn mode(p: &Path) -> u32 {
        fs::metadata(p).unwrap().permissions().mode() & 0o7777
    }

    #[test]
    fn keeps_permissions() {
        let dir = common::temp_dir("save_keeps_perms");
        let out = dir.join("a.pptx");
        fs::write(&out, b"original").unwrap();
        fs::set_permissions(&out, fs::Permissions::from_mode(0o640)).unwrap();
        save_unchanged(&pkg(), &out, ppew_core::fsio::Existing::Own).unwrap();
        assert_eq!(mode(&out), 0o640);
        // 新しいファイルは本人だけが読み書きできる
        let fresh = dir.join("b.pptx");
        save_unchanged(&pkg(), &fresh, ppew_core::fsio::Existing::Own).unwrap();
        assert_eq!(mode(&fresh), 0o600);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn saves_through_symlink_and_keeps_link() {
        let dir = common::temp_dir("save_symlink");
        let real_dir = dir.join("real");
        fs::create_dir(&real_dir).unwrap();
        let real = real_dir.join("deck.pptx");
        fs::write(&real, b"original").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o644)).unwrap();
        let link = dir.join("link.pptx");
        symlink(&real, &link).unwrap();
        let pkg = pkg();
        let base = load_presentation(&pkg).unwrap();
        let mut tmp_dir = None;
        save_presentation_with(
            &pkg,
            &base,
            &base,
            &link,
            ppew_core::fsio::Existing::Own,
            |tmp| {
                tmp_dir = tmp.parent().map(Path::to_path_buf);
                Ok(())
            },
        )
        .unwrap();
        // 一時ファイルは指す先のフォルダに作る（rename を同じファイルシステムの中で行う）
        assert_eq!(tmp_dir, Some(fs::canonicalize(&real_dir).unwrap()));
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            fs::read(&real).unwrap(),
            fs::read(common::fixture("basic.pptx")).unwrap()
        );
        assert_eq!(mode(&real), 0o644);
        assert_eq!(names(&real_dir), ["deck.pptx"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_dangling_symlink_and_special_files() {
        let dir = common::temp_dir("save_dangling");
        let link = dir.join("link.pptx");
        symlink(dir.join("missing.pptx"), &link).unwrap();
        assert!(matches!(
            save_unchanged(&pkg(), &link, ppew_core::fsio::Existing::Own),
            Err(SaveError::Io(_))
        ));
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(!dir.join("missing.pptx").exists());
        assert!(matches!(
            save_unchanged(&pkg(), "/dev/null", ppew_core::fsio::Existing::Own),
            Err(SaveError::Io(_))
        ));
        assert_eq!(names(&dir), ["link.pptx"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn plain_save_presentation_keeps_permissions() {
        let dir = common::temp_dir("save_pres_perms");
        let out = dir.join("a.pptx");
        fs::write(&out, b"x").unwrap();
        fs::set_permissions(&out, fs::Permissions::from_mode(0o604)).unwrap();
        let pkg = pkg();
        let base = load_presentation(&pkg).unwrap();
        ppew_ooxml::save_presentation(&pkg, &base, &base, &out, ppew_core::fsio::Existing::Own)
            .unwrap();
        assert_eq!(mode(&out), 0o604);
        let _ = fs::remove_dir_all(&dir);
    }
}

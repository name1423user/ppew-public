//! 外での変更の検知（PLAN M4-T03、AC-020）の決まり。ウィンドウなしでテストできる。
//!
//! - 開いているファイルの更新時刻と大きさを `POLL`（1秒）ごとに見る（新しい依存を足さない）。
//! - 自分の保存の後は、差し替える直前の一時ファイルの更新時刻と大きさを「知っている形」として覚え直す（誤認しない。D-018）。
//! - 違っていたら知らせ、選ぶ（読み直す / このまま上書き / 別名で保存。Sheets と同じ。D-059 (2)・D-067）まで
//!   自動保存も手での保存も止める。「このまま上書き」は外の版の控えを取ってから書く（`backup_for_overwrite`）。
//! - 読み直す前に書いていない編集があれば聞く（D-073。`RELOAD_ASK`・`ReloadChoice`）。
//! - ファイルが消えた・名前が変わった（読めない）ときも止めて、別名での保存だけを出す。
//!   同じ形で戻ってきたら（いったん名前を変えて戻すアプリ）知らせを消して再開する。
//!
//! - `Stamp`・`Watcher` は Sheets と共用で `ppew_ui::files` に移した（ここから出し直す）。
//!
//! shortcut: 更新時刻と大きさだけで比べる。時刻の刻みが粗い場所（FAT の2秒）で同じ大きさに
//! 同じ秒のうちに書き換えられると見逃す。困ったら内容のハッシュを足す。

use std::cell::Cell;
use std::path::Path;
#[cfg(test)]
use std::{
    fs,
    time::{Duration, SystemTime},
};

use ppew_ooxml::SaveError;

pub use ppew_ui::files::{
    External, MSG_CHANGED, MSG_MISSING, POLL, Saved, Stamp, Watcher, same_file,
};

pub const RELOAD: &str = "読み直す";
pub const OVERWRITE: &str = "このまま上書き";
pub const SAVE_AS: &str = "別名で保存";
/// 読み直す前に聞くときの文言（Sheets の autosave.rs と同じ。SPEC に文言が無いので仮。D-073）。
pub const RELOAD_ASK: &str = "読み直すと、保存していない変更は消えます";
pub const RELOAD_DETAIL: &str =
    "外で変わった版を開き直すため、この画面での変更は消えます。残すなら別名で保存してください";
pub const DISCARD_RELOAD: &str = "保存せずに読み直す";
pub const CANCEL: &str = "やめる";
/// 外の版の控えを作れなかった（SPEC に文言が無いので仮）。
pub const MSG_OVERWRITE_NO_BACKUP: &str =
    "外で変わった版の控えを作れないため、上書きしませんでした。別名で保存してください";
/// 問いのボタン（別名で保存・捨てて読み直す・やめる）。
pub const RELOAD_BUTTONS: [&str; 3] = [SAVE_AS, DISCARD_RELOAD, CANCEL];

/// 読み直す前の問いの答え。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReloadChoice {
    /// 別名で保存してから、元の場所を読み直す。
    SaveAs,
    /// 編集を捨てて読み直す。
    Discard,
    Cancel,
}

/// 「このまま上書き」を出すか: 外で変わった（消えたのではない）・元の形式に上書きしてよい
/// （.ppt から開いた・パッケージの無い資料は上書きしない。D-012）。
pub fn can_overwrite(state: External, legacy: bool, has_package: bool) -> bool {
    state.can_reload() && !legacy && has_package
}

/// 「このまま上書き」の前に外の版の控えを取る（控えなしで上書きしない）。上書きしてよい形を返す。
/// 控えを取る間に外でまた変わったら、控えた版と違うので上書きしない（`MSG_CHANGED`）。
pub fn backup_for_overwrite(
    path: &Path,
    backup: impl FnOnce(&Path) -> bool,
) -> Result<Option<Stamp>, &'static str> {
    let before = Stamp::read(path);
    if before.is_none() {
        return Err(MSG_MISSING);
    }
    if !backup(path) {
        return Err(MSG_OVERWRITE_NO_BACKUP);
    }
    if Stamp::read(path) != before {
        return Err(MSG_CHANGED);
    }
    Ok(before)
}

/// 控えが取れた後: 外の版を知っている形として覚え直し、自動保存の止めを解く（次の保存で上書きする）。
pub fn overwrite(
    watcher: &mut Watcher,
    autosave: &mut crate::autosave::Autosave,
    now: Option<Stamp>,
) {
    watcher.saved(now);
    autosave.hold(None);
}
/// 外で変わっていたので差し替えをやめた印（`save_unless_changed` の中だけで使う）。
fn changed_outside() -> SaveError {
    SaveError::Io(std::io::Error::other(MSG_CHANGED))
}

/// 外での変更を上書きしないように保存する（D-018）。書く前に一度見て、変わっていれば書かない。
/// さらに一時ファイルを書き切った後・差し替える直前（`save` に渡す確かめ）にもう一度見て、
/// 変わっていれば差し替えずにやめる（一時ファイルは保存の側が消す）。
/// `save` は確かめを `ppew_ooxml::save_presentation_with` の `before_replace` に渡すこと。
/// 書いた後の形は一時ファイルから取る（差し替え（rename）で更新時刻と大きさは変わらない）ので、
/// 差し替えた後に外で書かれた分を自分の保存と取り違えない。
/// shortcut: 確かめてから rename するまでの間（マイクロ秒）の変更は防げない。
pub fn save_unless_changed(
    known: Option<Stamp>,
    path: &Path,
    save: impl FnOnce(&dyn Fn(&Path) -> Result<(), SaveError>) -> Result<(), SaveError>,
) -> Result<Saved, SaveError> {
    let now = Stamp::read(path);
    if now != known {
        return Ok(Saved::External(now));
    }
    if crate::autosave::locked(path) {
        return Err(SaveError::Io(std::io::ErrorKind::PermissionDenied.into()));
    }
    let external = Cell::new(None);
    let written = Cell::new(None);
    let check = |tmp: &Path| {
        let now = Stamp::read(path);
        if now != known {
            external.set(Some(now));
            return Err(changed_outside());
        }
        written.set(Some(Stamp::read(tmp)));
        Ok(())
    };
    let result = save(&check);
    if let Some(now) = external.get() {
        return Ok(Saved::External(now));
    }
    result?;
    // 確かめが呼ばれなかった（`before_replace` に渡し忘れ）ときは、差し替えた後の形を読む。
    Ok(Saved::Done(
        written.get().unwrap_or_else(|| Stamp::read(path)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autosave::Autosave;
    use ppew_core::model::Presentation;
    use ppew_core::package::{Limits, Package, open_package_bytes};
    use std::path::PathBuf;
    use std::time::Instant;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ppew-external-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/basic.pptx")
    }

    fn load(path: &Path) -> (Package, Presentation) {
        let bytes = fs::read(path).unwrap();
        let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
        let pres = ppew_ooxml::load_presentation(&pkg).unwrap();
        (pkg, pres)
    }

    fn moved(base: &Presentation) -> Presentation {
        let mut p = base.clone();
        let s = p
            .slides
            .iter_mut()
            .flat_map(|s| s.shapes.iter_mut())
            .find(|s| !s.inherited)
            .unwrap();
        s.transform.rect.x.0 += 12700;
        p
    }

    /// `POLL` ごとに見る見張りを裏で回し、知らせが出るまでの時間を測る。
    fn time_to_detect(path: &Path, change: impl FnOnce()) -> Duration {
        let mut w = Watcher::new(Stamp::read(path));
        let p = path.to_path_buf();
        let (tx, rx) = std::sync::mpsc::channel();
        let poll = std::thread::spawn(move || {
            for _ in 0..10 {
                if w.check(Stamp::read(&p)) {
                    let _ = tx.send((Instant::now(), w.state()));
                    return;
                }
                std::thread::sleep(POLL);
            }
        });
        std::thread::sleep(Duration::from_millis(100));
        let t0 = Instant::now();
        change();
        let (at, state) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        poll.join().unwrap();
        assert_ne!(state, External::None);
        at - t0
    }

    #[test]
    fn external_change_detected_within_three_seconds() {
        let dir = tmp("detect");
        let f = dir.join("a.pptx");
        fs::write(&f, b"one").unwrap();
        let took = time_to_detect(&f, || fs::write(&f, b"other app").unwrap());
        assert!(took <= Duration::from_secs(3), "{took:?}");
        // 同じ大きさでも更新時刻が変われば気づく。
        let mut w = Watcher::new(Stamp::read(&f));
        let file = fs::File::options().write(true).open(&f).unwrap();
        file.set_modified(SystemTime::now() + Duration::from_secs(5))
            .unwrap();
        assert!(w.check(Stamp::read(&f)));
        assert_eq!(w.state(), External::Changed);
        assert_eq!(w.state().message(), Some(MSG_CHANGED));
        assert!(w.state().can_reload());
        // 書き戻されても、選ぶまで知らせは消さない。
        assert!(!w.check(w.known()));
        assert_eq!(w.state(), External::Changed);
    }

    #[test]
    fn external_change_missing_and_renamed() {
        let dir = tmp("missing");
        let f = dir.join("a.pptx");
        fs::write(&f, b"one").unwrap();
        let took = time_to_detect(&f, || fs::remove_file(&f).unwrap());
        assert!(took <= Duration::from_secs(3), "{took:?}");
        fs::write(&f, b"one").unwrap();
        let mut w = Watcher::new(Stamp::read(&f));
        let g = dir.join("b.pptx");
        fs::rename(&f, &g).unwrap();
        assert!(w.check(Stamp::read(&f)));
        assert_eq!(w.state(), External::Missing);
        assert_eq!(w.state().message(), Some(MSG_MISSING));
        assert!(!w.state().can_reload(), "消えたファイルは読み直せない");
        // 同じ形で戻ってきたら再開。
        fs::rename(&g, &f).unwrap();
        assert!(w.check(Stamp::read(&f)));
        assert_eq!(w.state(), External::None);
        // 消えた後に別の中身で現れたら「変更あり」。
        fs::remove_file(&f).unwrap();
        w.check(Stamp::read(&f));
        fs::write(&f, b"something else").unwrap();
        w.check(Stamp::read(&f));
        assert_eq!(w.state(), External::Changed);
    }

    #[test]
    fn external_change_ignores_own_save() {
        let dir = tmp("own");
        let f = dir.join("a.pptx");
        fs::copy(fixture(), &f).unwrap();
        let (pkg, base) = load(&f);
        let pres = moved(&base);
        let mut w = Watcher::new(Stamp::read(&f));
        for _ in 0..2 {
            let r = save_unless_changed(w.known(), &f, |check| {
                ppew_ooxml::save_presentation_with(
                    &pkg,
                    &base,
                    &pres,
                    &f,
                    ppew_ui::files::Existing::Own,
                    check,
                )
            })
            .unwrap();
            let Saved::Done(after) = r else {
                panic!("自分の保存を外の変更と見た");
            };
            assert_ne!(after, Stamp::read(&dir.join("none")));
            w.saved(after);
            assert!(!w.check(Stamp::read(&f)), "自分の保存は外の変更ではない");
            assert_eq!(w.state(), External::None);
        }
        // 一時ファイルが残っていない。
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    }

    /// 一時ファイルを書き切った後・差し替える前に外で書き換えられたら、差し替えをやめる。
    #[test]
    fn external_change_between_write_and_replace() {
        let dir = tmp("race");
        let f = dir.join("a.pptx");
        fs::copy(fixture(), &f).unwrap();
        let (pkg, base) = load(&f);
        let pres = moved(&base);
        let mut w = Watcher::new(Stamp::read(&f));
        let r = save_unless_changed(w.known(), &f, |check| {
            ppew_ooxml::save_presentation_with(
                &pkg,
                &base,
                &pres,
                &f,
                ppew_ui::files::Existing::Own,
                |tmp: &Path| {
                    assert!(tmp.exists(), "書き切った一時ファイルが渡る");
                    fs::write(&f, b"other app wrote meanwhile").unwrap();
                    check(tmp)
                },
            )
        })
        .unwrap();
        let Saved::External(now) = r else {
            panic!("外の変更を上書きした");
        };
        assert_eq!(now, Stamp::read(&f));
        assert_eq!(fs::read(&f).unwrap(), b"other app wrote meanwhile");
        assert_eq!(
            fs::read_dir(&dir).unwrap().count(),
            1,
            "一時ファイルを残さない"
        );
        assert!(w.check(now));
        assert_eq!(w.state(), External::Changed);
    }

    /// 書いた後の形は一時ファイルから取り、差し替えた後のファイルの形と一致する（誤検知しない）。
    #[test]
    fn external_change_stamp_taken_from_temp_matches_replaced() {
        let dir = tmp("tmpstamp");
        let f = dir.join("a.pptx");
        fs::copy(fixture(), &f).unwrap();
        let (pkg, base) = load(&f);
        let pres = moved(&base);
        let r = save_unless_changed(Stamp::read(&f), &f, |check| {
            ppew_ooxml::save_presentation_with(
                &pkg,
                &base,
                &pres,
                &f,
                ppew_ui::files::Existing::Own,
                check,
            )
        })
        .unwrap();
        let Saved::Done(after) = r else {
            panic!("自分の保存を外の変更と見た");
        };
        assert!(after.is_some());
        assert_eq!(after, Stamp::read(&f));
    }

    #[test]
    fn external_change_stops_autosave_until_choice() {
        let dir = tmp("stop");
        let f = dir.join("a.pptx");
        fs::copy(fixture(), &f).unwrap();
        let (pkg, base) = load(&f);
        let pres = moved(&base);
        let t0 = Instant::now();
        let mut a = Autosave::new(false);
        a.backup_done(true);
        let mut w = Watcher::new(Stamp::read(&f));
        a.edited(t0);
        // 別のアプリが書き換えた。
        fs::write(&f, b"other app").unwrap();
        assert!(w.check(Stamp::read(&f)));
        a.hold(w.state().message());
        assert!(
            !a.due(t0 + Duration::from_secs(60)),
            "選ぶまで自動保存しない"
        );
        // 保存中に気づいた（書く直前に見て書かなかった）: 保存済みにはしない。
        a.begin();
        a.cancelled();
        assert!(a.dirty());
        assert!(!a.saving());
        assert_eq!(a.manual_allowed(), Err(MSG_CHANGED), "⌘S でも上書きしない");
        assert_eq!(a.stopped(), Some(MSG_CHANGED));
        // 見張りの1秒の間に変わっても、書く直前に見て上書きしない。
        let known = Watcher::new(Stamp::read(&fixture())).known();
        let r = save_unless_changed(known, &f, |_| panic!("書いてはいけない")).unwrap();
        let Saved::External(now) = r else {
            panic!("外の変更を上書きした");
        };
        assert_eq!(now, Stamp::read(&f));
        assert_eq!(fs::read(&f).unwrap(), b"other app");

        // 別名で保存: 新しい先へ書き、そこを見張り直して再開する。
        let g = dir.join("a のコピー.pptx");
        let token = a.begin();
        ppew_ooxml::save_presentation(&pkg, &base, &pres, &g, ppew_ui::files::Existing::Own)
            .unwrap();
        w.saved(Stamp::read(&g));
        a.hold(w.state().message());
        assert_eq!(a.finished(token, Ok(())), None);
        assert_eq!(a.stopped(), None);
        assert!(!a.dirty());
        assert_eq!(
            fs::read(&f).unwrap(),
            b"other app",
            "元のファイルは外の中身のまま"
        );
        let (_, saved) = load(&g);
        assert_eq!(saved.slides.len(), pres.slides.len());
        assert!(!w.check(Stamp::read(&g)));
        a.edited(t0 + Duration::from_secs(61));
        assert!(
            a.due(t0 + Duration::from_secs(63)),
            "別名保存の後は自動保存する"
        );
    }

    #[test]
    fn external_change_reload_takes_new_package_and_base() {
        let dir = tmp("reload");
        let f = dir.join("a.pptx");
        fs::copy(fixture(), &f).unwrap();
        let (pkg, base) = load(&f);
        // 別のアプリが図形を動かして保存した。
        let theirs = moved(&base);
        let mut w = Watcher::new(Stamp::read(&f));
        let other = dir.join("other.pptx");
        ppew_ooxml::save_presentation(&pkg, &base, &theirs, &other, ppew_ui::files::Existing::Own)
            .unwrap();
        fs::rename(&other, &f).unwrap();
        assert!(w.check(Stamp::read(&f)));
        // 読み直す: 開き直したときと同じ道（Package と base を新しく持つ。D-015）。
        let opened = crate::open::open_first(&f).unwrap();
        assert_eq!(opened.presentation, theirs);
        let new_pkg = opened.package.unwrap();
        let w = Watcher::new(Stamp::read(&f));
        assert_eq!(w.state(), External::None);
        let a = Autosave::new(false);
        assert_eq!(a.stopped(), None);
        // 新しい base と Package で保存すると、外の変更を残したまま書ける。
        let mut mine = opened.presentation.clone();
        mine.slides[0].shapes.retain(|s| s.inherited);
        let r = save_unless_changed(w.known(), &f, |check| {
            ppew_ooxml::save_presentation_with(
                &new_pkg,
                &theirs,
                &mine,
                &f,
                ppew_ui::files::Existing::Own,
                check,
            )
        })
        .unwrap();
        assert!(matches!(r, Saved::Done(_)));
        let (_, back) = load(&f);
        assert_eq!(back.slides[0].shapes, mine.slides[0].shapes);
    }

    #[test]
    fn external_change_reload_buttons() {
        assert_eq!(
            RELOAD_BUTTONS,
            ["別名で保存", "保存せずに読み直す", "やめる"]
        );
        assert_eq!(
            [RELOAD, OVERWRITE, SAVE_AS],
            ["読み直す", "このまま上書き", "別名で保存"],
            "Sheets と同じ3つ"
        );
    }

    #[test]
    fn external_change_can_overwrite() {
        assert!(can_overwrite(External::Changed, false, true));
        assert!(!can_overwrite(External::None, false, true));
        assert!(
            !can_overwrite(External::Missing, false, true),
            "消えたファイルには書かない"
        );
        assert!(
            !can_overwrite(External::Changed, true, true),
            ".ppt は上書きしない"
        );
        assert!(!can_overwrite(External::Changed, false, false));
    }

    /// 「このまま上書き」: 外の版の控えを取ってから、自分の編集で上書きする。控えが無ければ書かない。
    #[test]
    fn external_change_overwrite_backs_up_theirs_then_writes_mine() {
        let dir = tmp("overwrite");
        let f = dir.join("a.pptx");
        fs::copy(fixture(), &f).unwrap();
        let (pkg, base) = load(&f);
        let mine = moved(&base);
        let mut a = Autosave::new(false);
        a.backup_done(true);
        let mut w = Watcher::new(Stamp::read(&f));
        a.edited(Instant::now());
        // 別のアプリが書き換えた。
        fs::write(&f, b"other app").unwrap();
        assert!(w.check(Stamp::read(&f)));
        a.hold(w.state().message());
        assert!(can_overwrite(w.state(), false, true));

        // 控えを作れない: 上書きしない（止めたまま）。
        assert_eq!(
            backup_for_overwrite(&f, |_| false),
            Err(MSG_OVERWRITE_NO_BACKUP)
        );
        assert_eq!(a.manual_allowed(), Err(MSG_CHANGED));
        // 控えを取る間にまた変わった: 控えた版と違うので上書きしない。
        assert_eq!(
            backup_for_overwrite(&f, |p| fs::write(p, b"again, longer").is_ok()),
            Err(MSG_CHANGED)
        );
        // 消えた: 上書きしない。
        let gone = dir.join("gone.pptx");
        assert_eq!(backup_for_overwrite(&gone, |_| true), Err(MSG_MISSING));

        // 控えを取れた: 外の版が控えに残り、自分の編集で上書きできる。
        let backups = dir.join("backups");
        let now = backup_for_overwrite(&f, |p| {
            crate::autosave::backup_in(&backups, p, SystemTime::now(), "slides", "pptx").is_ok()
        })
        .unwrap();
        assert_eq!(now, Stamp::read(&f));
        overwrite(&mut w, &mut a, now);
        assert_eq!(w.state(), External::None);
        assert_eq!(a.stopped(), None);
        assert!(a.manual_allowed().is_ok());
        let token = a.begin();
        let r = save_unless_changed(w.known(), &f, |check| {
            ppew_ooxml::save_presentation_with(
                &pkg,
                &base,
                &mine,
                &f,
                ppew_ui::files::Existing::Own,
                check,
            )
        })
        .unwrap();
        let Saved::Done(after) = r else {
            panic!("控えを取った外の版を上書きできなかった");
        };
        w.saved(after);
        assert_eq!(a.finished(token, Ok(())), None);
        assert!(!a.dirty());
        let (_, back) = load(&f);
        assert_eq!(back, mine);
        let kept: Vec<_> = fs::read_dir(&backups)
            .unwrap()
            .map(|e| fs::read(e.unwrap().path()).unwrap())
            .collect();
        assert_eq!(kept, vec![b"again, longer".to_vec()], "外の版を控えに残す");
        assert!(!w.check(Stamp::read(&f)), "自分の上書きは外の変更ではない");
    }

    /// 別名保存の画面で元と同じ場所を選んだら「このまま上書き」と同じ流れに回す（同じ場所の判定）。
    #[test]
    fn external_change_save_as_same_place() {
        use crate::autosave::pptx_path;
        let dir = tmp("sameplace");
        let f = dir.join("a.pptx");
        fs::write(&f, b"other app").unwrap();
        // 選択画面の名前は .pptx に揃えてから比べる。書き方が違っても同じ場所。
        assert!(same_file(&f, &pptx_path(dir.join(".").join("a"))));
        let copy = dir.join("a のコピー.pptx");
        assert!(!same_file(&f, &copy), "まだ無い先はふつうの別名保存");
        fs::write(&copy, b"other app").unwrap();
        assert!(!same_file(&f, &copy), "中身が同じでも別のファイル");
        // .ppt から開いた資料は .pptx で書くので、元の .ppt と同じ場所にはならない。
        let ppt = dir.join("b.ppt");
        fs::write(&ppt, b"x").unwrap();
        assert!(!same_file(&ppt, &pptx_path(ppt.clone())));
        // 元が消えた: 控えに取る版が無いので、ふつうに書く。
        fs::remove_file(&f).unwrap();
        assert!(!same_file(&f, &f));
    }
}

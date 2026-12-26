//! 落ちたときの stderr と手元の記録（security L2）。既定の表示は落ちた理由の文（資料の文字が混ざりうる）を
//! 出すので、場所と短い固定文だけを扱う。各アプリの `main` の最初で `install_panic_hook` を呼ぶ。
//!
//! 記録はアプリのデータのフォルダの `crash.log`（日時・版・場所）。hook は `catch_unwind` で拾う panic でも
//! 呼ばれるので、次の起動の知らせは `crash.new` の印で持ち、正常に終えた回の印は消す。

use ppew_core::fsio;
use std::fs;
use std::io::{self, Write};
use std::panic::Location;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::App;

const LOG: &str = "crash.log";
const MARK: &str = "crash.new";
/// 記録がこれを超えたら作り直す。
const MAX_LOG: u64 = 64 * 1024;

static DIR: OnceLock<PathBuf> = OnceLock::new();
static PANICKED: AtomicBool = AtomicBool::new(false);

/// stderr に出す1行。落ちた理由の文（payload）は読まない。
pub fn panic_text(loc: Option<&Location<'_>>) -> String {
    match loc {
        Some(l) => format!("内部エラーで止まりました（{}:{}）", l.file(), l.line()),
        None => "内部エラーで止まりました".into(),
    }
}

// mutants: untested — プロセス全体の hook なので、テストで入れると他のテストの失敗の表示を消す（中身は panic_text・record でテスト）
pub fn install_panic_hook(dir: Option<PathBuf>) {
    if let Some(d) = dir {
        let _ = DIR.set(d);
    }
    std::panic::set_hook(Box::new(|info| {
        eprintln!("{}", panic_text(info.location()));
        PANICKED.store(true, Ordering::SeqCst);
        // 落ちる途中なので、書けなくても何もできない。
        if let Some(dir) = DIR.get() {
            let _ = record(dir, info.location(), SystemTime::now());
        }
    }));
}

/// UTC の `2026-01-02 03:04:05`（日付の部品を足さないための自前の計算）。
fn utc(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, s) = (secs / 86_400, secs % 86_400);
    // Howard Hinnant の civil_from_days（1970 年以降だけ）。
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}",
        s / 3600,
        s / 60 % 60,
        s % 60
    )
}

fn record(dir: &Path, loc: Option<&Location<'_>>, now: SystemTime) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let log = dir.join(LOG);
    if fs::metadata(&log).is_ok_and(|m| m.len() > MAX_LOG) {
        fsio::remove_file(&log)?;
    }
    let place = loc.map_or_else(
        || "場所不明".into(),
        |l| format!("{}:{}", l.file(), l.line()),
    );
    let mut f = fsio::append_own(&log)?;
    writeln!(
        f,
        "{} UTC 版 {} {place}",
        utc(now),
        crate::about::VERSION.trim()
    )?;
    fsio::write_scratch(&dir.join(MARK), b"")
}

/// 印があれば消して、知らせの文を返す。
fn take(dir: &Path) -> Option<String> {
    fsio::remove_file(dir.join(MARK)).ok()?;
    Some(format!(
        "前回、内部エラーで止まりました。記録: {}",
        dir.join(LOG).display()
    ))
}

/// 起動画面に出す知らせ。最初に起動画面を出した回だけ。
pub(crate) fn notice() -> Option<&'static str> {
    static SHOWN: OnceLock<Option<String>> = OnceLock::new();
    // この回の panic を「前回」と言わない。
    if SHOWN.get().is_none() && PANICKED.load(Ordering::SeqCst) {
        return None;
    }
    SHOWN
        .get_or_init(|| DIR.get().and_then(|d| take(d)))
        .as_deref()
}

/// 正常に終えるときは、この回に付いた印を消す（拾えた panic だった）。
pub(crate) fn clear_on_quit(cx: &mut App) {
    cx.on_app_quit(|_| {
        if PANICKED.load(Ordering::SeqCst)
            && let Some(d) = DIR.get()
        {
            let _ = fsio::remove_file(d.join(MARK));
        }
        std::future::ready(())
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_has_place_only() {
        let here = Location::caller();
        let t = panic_text(Some(here));
        assert!(t.contains(&format!("{}:{}", here.file(), here.line())));
        assert!(t.starts_with("内部エラーで止まりました（"));
        assert_eq!(panic_text(None), "内部エラーで止まりました");
    }

    #[test]
    fn record_keeps_place_only_and_notifies_once() {
        let dir = std::env::temp_dir().join(format!("ppew-crash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(take(&dir), None);
        let now = UNIX_EPOCH + std::time::Duration::from_secs(951_868_799);
        let here = Location::caller();
        record(&dir, Some(here), now).unwrap();
        let log = fs::read_to_string(dir.join(LOG)).unwrap();
        assert_eq!(
            log,
            format!(
                "2000-02-29 23:59:59 UTC 版 {} {}:{}\n",
                crate::about::VERSION.trim(),
                here.file(),
                here.line()
            )
        );
        assert!(take(&dir).unwrap().contains(LOG));
        assert_eq!(take(&dir), None);
        // 上限を超えたら作り直す。
        fs::write(dir.join(LOG), vec![b'x'; MAX_LOG as usize + 1]).unwrap();
        record(&dir, None, now).unwrap();
        assert!(fs::metadata(dir.join(LOG)).unwrap().len() < 100);
        fs::remove_dir_all(&dir).unwrap();
    }
}

//! 控えの2か所目と、控えが開けるかの確認（D-208）。
//!
//! 利用者が選んだフォルダ（外付けのディスク・iCloud など）の `PPEW控え/` に、保存のたびに最新の写し
//! `<名前> [印].<拡張子>`（そのまま開ける）を置き、控えを作るたびに `versions/` にも控えを置く。
//! 書くのは裏のスレッドで、選んだ場所が無い・遅い・書けない時も本体の保存は止めない。
//! 設定は4アプリ共通の `PPEW/mirror.txt`。[`start`] を呼ぶまで何もしない（テストは利用者の場所に触れない）。
//!
//! shortcut: 書けなかった分は、次の保存の時にまとめて書き直す。アプリを閉じると忘れる。

use std::collections::{BTreeSet, HashSet};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime};
use std::{fs, thread};

use gpui::{
    App, Bounds, Context, FocusHandle, PathPromptOptions, Render, TitlebarOptions, Window,
    WindowBounds, WindowOptions, div, prelude::*, px, size,
};
use ppew_core::fsio;
use ppew_core::package::{Limits, open_package_bytes};

use crate::dialog::dialog;
use crate::{backup_store, button, files, theme};

pub const LABEL: &str = "控えの2か所目を選ぶ…";
const TITLE: &str = "控えの2か所目";
const SUB: &str = "PPEW控え";
/// 控えの確認の間隔。
const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// 中身がその形式として開けるか（拡張子は小文字）。
pub type Opens = fn(&[u8], &str) -> bool;

enum Job {
    /// 保存した本体。
    Saved(PathBuf),
    /// 作った控え（控え, 元, アプリ名, 拡張子）。
    Backup(PathBuf, PathBuf, String, String),
}

struct State {
    config: PathBuf,
    accent: theme::AppColor,
    jobs: Sender<Job>,
}

static STATE: OnceLock<State> = OnceLock::new();
/// 裏で書いている・待っている数。終了の前にこれが 0 になるのを少し待つ。
static BUSY: Mutex<usize> = Mutex::new(0);
/// まだ画面に出していない知らせ。
static WARNING: Mutex<Option<String>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn warn(text: String) {
    eprintln!("{text}");
    *lock(&WARNING) = Some(text);
}

fn send(job: Job) {
    if let Some(s) = STATE.get() {
        *lock(&BUSY) += 1;
        if s.jobs.send(job).is_err() {
            *lock(&BUSY) -= 1;
        }
    }
}

fn saved(path: &Path) {
    send(Job::Saved(path.to_path_buf()));
}

pub(crate) fn backup(copy: &Path, original: &Path, app: &str, ext: &str) {
    send(Job::Backup(
        copy.to_path_buf(),
        original.to_path_buf(),
        app.into(),
        ext.into(),
    ));
}

/// 選んであるフォルダ。
fn chosen(config: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(config).ok()?;
    let text = text.trim_end_matches(['\r', '\n']);
    (!text.is_empty()).then(|| PathBuf::from(text))
}

/// `root` の下に1件書く。`root` が無い時は作らない（外したディスクの名前で内蔵の側に作らないように）。
fn copy(root: &Path, job: &Job) -> io::Result<()> {
    if !root.is_dir() {
        return Err(io::Error::from(io::ErrorKind::NotFound));
    }
    let dir = root.join(SUB);
    let gone = |p: &Path| p.starts_with(&dir) || !p.exists();
    match job {
        Job::Saved(path) => {
            // 2か所目の中のファイルは写さない。消えたファイルは写すものが無い。
            if gone(path) {
                return Ok(());
            }
            fs::create_dir_all(&dir)?;
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let key = files::file_key(path);
            let mut file = format!("{} [{}]", fsio::cut(&stem, fsio::STEM_MAX), &key[..8]);
            if let Some(ext) = path.extension() {
                file = format!("{file}.{}", ext.to_string_lossy());
            }
            fsio::copy_own(path, &dir.join(file))
        }
        Job::Backup(from, original, app, ext) => {
            // 同じ中身の控えに置き換わって消えた時は、後の分が並んでいる。
            if gone(from) {
                return Ok(());
            }
            let bytes = backup_store::read(from)?;
            let versions = dir.join("versions");
            files::keep_backup(&versions, original, SystemTime::now(), app, ext, |dest| {
                fsio::write_own(dest, |f| f.write_all(&bytes))
            })
            .map(drop)
        }
    }
}

fn work(config: &Path, jobs: std::sync::mpsc::Receiver<Job>) {
    let mut waiting: Vec<Job> = Vec::new();
    // 同じ失敗を保存のたびに知らせない。
    let mut told = false;
    for job in jobs {
        let mut todo = std::mem::take(&mut waiting);
        todo.push(job);
        if let Some(root) = chosen(config) {
            for job in todo {
                if let Err(e) = copy(&root, &job) {
                    if !told {
                        let why = if root.is_dir() {
                            e.to_string()
                        } else {
                            "フォルダが見つかりません".into()
                        };
                        warn(format!(
                            "控えの2か所目（{}）に書けませんでした。元のファイルは保存できています。（{why}）",
                            root.display()
                        ));
                        told = true;
                    }
                    let same =
                        |w: &Job| matches!((w, &job), (Job::Saved(a), Job::Saved(b)) if a == b);
                    if !waiting.iter().any(same) {
                        waiting.push(job);
                    }
                }
            }
            if waiting.is_empty() {
                told = false;
            }
        }
        *lock(&BUSY) -= 1;
    }
}

/// [`Opens`] の決まり。zip の形式は全部の部品を読む（CRC も確かめる）。
/// パスワード付き・古い形式（OLE）と、文字だけの形式は開けるものとする。
pub fn opens(bytes: &[u8], ext: &str) -> bool {
    match ext {
        "docx" | "docm" | "xlsx" | "xlsm" | "pptx" => {
            bytes.starts_with(&[0xd0, 0xcf, 0x11, 0xe0])
                || open_package_bytes(bytes.to_vec(), &Limits::default())
                    .is_ok_and(|p| p.part_names().all(|n| p.read_part(n).is_ok()))
        }
        "pdf" => bytes.starts_with(b"%PDF"),
        _ => true,
    }
}

/// `dir` の控えのうち開けないもの。
fn broken(dir: &Path, opens: Opens) -> Vec<PathBuf> {
    let Ok(all) = files::list(dir) else {
        return Vec::new();
    };
    all.into_iter()
        .map(|(path, _, _)| path)
        .filter(|path| {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            match backup_store::read(path) {
                Ok(bytes) => !opens(&bytes, &ext.to_ascii_lowercase()),
                // 調べている間に片付いた控えは数えない。
                Err(_) => path.exists(),
            }
        })
        .collect()
}

/// 前の確認から1日たっていれば確かめる。新しく見つけた壊れた控えがあれば知らせる文を返す。
/// 印のファイルには知らせ済みの控えを書く（同じ物を毎日知らせない）。
fn check(backups: &Path, config: &Path, opens: Opens, now: SystemTime) -> Option<String> {
    let mark = backups.join(".checked");
    let fresh = fs::metadata(&mark)
        .and_then(|m| m.modified())
        // 印の時刻が `now` より少し先のことがある（書いた直後・時計の直し）。前後どちらも1日以内なら見ない。
        .is_ok_and(|t| now.duration_since(t).unwrap_or_else(|e| e.duration()) < CHECK_EVERY);
    if fresh || !backups.is_dir() {
        return None;
    }
    let told: HashSet<String> = fs::read_to_string(&mark)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect();
    let mut bad = broken(backups, opens);
    if let Some(root) = chosen(config) {
        bad.extend(broken(&root.join(SUB).join("versions"), opens));
    }
    let all: BTreeSet<String> = bad.iter().map(|p| p.display().to_string()).collect();
    let text = all.iter().cloned().collect::<Vec<_>>().join("\n");
    if let Err(e) = fsio::write_own(&mark, |f| f.write_all(text.as_bytes())) {
        eprintln!("控えの確認の記録を書けませんでした: {e}");
    }
    let new = all.iter().find(|p| !told.contains(*p))?;
    Some(format!(
        "開けない控えが {} 個あります。元のファイルを保存し直すと、新しい控えができます。（{new}）",
        all.len()
    ))
}

/// 4アプリの `main` から1回呼ぶ。`backups` はそのアプリの控えのフォルダ。
// mutants: untested — 利用者の場所と GPUI の配線（中身は copy・check でテスト）
pub fn start(backups: Option<PathBuf>, accent: theme::AppColor, opens: Opens, cx: &mut App) {
    let Some(backups) = backups else { return };
    let Some(base) = backups.parent().and_then(Path::parent) else {
        return;
    };
    let config = base.join("PPEW").join("mirror.txt");
    let (jobs, rx) = channel();
    let state = State {
        config: config.clone(),
        accent,
        jobs,
    };
    if STATE.set(state).is_err() {
        return;
    }
    fsio::on_saved(saved);
    let at = config.clone();
    thread::spawn(move || work(&at, rx));
    thread::spawn(move || {
        if let Some(text) = check(&backups, &config, opens, SystemTime::now()) {
            warn(text);
        }
    });
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            if let Some(text) = lock(&WARNING).take() {
                cx.update(|cx| show(Some(text), cx));
            }
        }
    })
    .detach();
    // 終了の時の保存も写し終えるまで少し待つ（全部の終了の処理が保存した後に動く）。
    cx.on_app_quit(|_| async {
        let end = Instant::now() + Duration::from_secs(5);
        while *lock(&BUSY) > 0 && Instant::now() < end {
            thread::sleep(Duration::from_millis(20));
        }
    })
    .detach();
}

/// 2か所目を選ぶ窓を出す（メニュー・コマンド検索から）。
pub fn open(cx: &mut App) {
    show(None, cx);
}

/// 開いていれば閉じる（終了の前に呼ぶ）。
pub fn close(cx: &mut App) {
    for w in cx.windows() {
        if let Some(h) = w.downcast::<MirrorView>() {
            let _ = h.update(cx, |_, window, _| window.remove_window());
        }
    }
}

fn show(warning: Option<String>, cx: &mut App) {
    if STATE.get().is_none() {
        return;
    }
    for w in cx.windows() {
        if let Some(h) = w.downcast::<MirrorView>() {
            let _ = h.update(cx, |v, window, cx| {
                v.warning = warning.clone().or(v.warning.take());
                window.activate_window();
                cx.notify();
            });
            return;
        }
    }
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(480.), px(320.)),
                cx,
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some(TITLE.into()),
                ..Default::default()
            }),
            // 知らせは、打っている途中の窓から焦点を奪わない。
            focus: warning.is_none(),
            is_resizable: false,
            ..Default::default()
        },
        |window, cx| {
            let view = cx.new(|cx| MirrorView {
                warning,
                focus: cx.focus_handle(),
            });
            window.focus(&view.read(cx).focus.clone(), cx);
            view
        },
    );
    if let Err(e) = opened {
        eprintln!("ウィンドウを開けませんでした: {e:#}");
    }
}

fn set(folder: Option<&Path>) {
    let Some(s) = STATE.get() else { return };
    let text = match folder.map(Path::to_str) {
        Some(Some(t)) => t,
        Some(None) => return warn("この名前のフォルダは使えません".into()),
        None => "",
    };
    let done = s
        .config
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fsio::write_own(&s.config, |f| f.write_all(text.as_bytes())));
    if let Err(e) = done {
        warn(format!("控えの2か所目の設定を書けませんでした（{e}）"));
    }
}

pub struct MirrorView {
    warning: Option<String>,
    focus: FocusHandle,
}

impl Render for MirrorView {
    // mutants: untested — GPUI の要素の組み立て
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(state) = STATE.get() else {
            return div();
        };
        let now = chosen(&state.config).map_or_else(
            || "使っていません。控えはこのパソコンの中だけです。".to_string(),
            |p| format!("いまの場所: {}", p.display()),
        );
        let body = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(self.warning.clone().map(|w| div().text_color(theme::ERROR).child(w)))
            .child(now)
            .child("外付けのディスクや iCloud のフォルダを選ぶと、保存のたびにそこにも写しを置きます。");
        let choose = button::primary("mirror-choose", "フォルダを選ぶ…", state.accent).on_click(
            cx.listener(|_, _, _, cx| {
                let rx = cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: None,
                });
                cx.spawn(async move |view, cx| {
                    if let Ok(Ok(Some(paths))) = rx.await
                        && let Some(dir) = paths.first()
                    {
                        set(Some(dir));
                        let _ = view.update(cx, |v: &mut MirrorView, cx| {
                            v.warning = None;
                            cx.notify();
                        });
                    }
                })
                .detach();
            }),
        );
        let stop = button::normal("mirror-stop", "使わない", state.accent).on_click(cx.listener(
            |v, _, _, cx| {
                set(None);
                v.warning = None;
                cx.notify();
            },
        ));
        let ok = button::normal("mirror-close", "閉じる", state.accent)
            .on_click(|_, window, _| window.remove_window());
        div().size_full().bg(theme::BACKGROUND).child(dialog(
            &self.focus,
            TITLE,
            body,
            vec![stop, ok, choose],
            |_, window, _| window.remove_window(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ppew-mirror-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn copies_latest_and_versions_and_never_creates_the_chosen_folder() {
        let d = temp("copy");
        let file = d.join("a.txt");
        fs::write(&file, "one").unwrap();
        let root = d.join("disk");
        let job = Job::Saved(file.clone());
        assert!(copy(&root, &job).is_err());
        assert!(!root.exists());
        fs::create_dir(&root).unwrap();
        copy(&root, &job).unwrap();
        fs::write(&file, "two").unwrap();
        copy(&root, &job).unwrap();
        let latest = root
            .join(SUB)
            .join(format!("a [{}].txt", &files::file_key(&file)[..8]));
        assert_eq!(fs::read(&latest).unwrap(), b"two");
        // 2か所目の中のファイルは写し直さない。
        copy(&root, &Job::Saved(latest.clone())).unwrap();
        assert_eq!(fs::read_dir(root.join(SUB)).unwrap().count(), 1);
        let job = Job::Backup(file.clone(), file.clone(), "w".into(), "txt".into());
        copy(&root, &job).unwrap();
        assert_eq!(
            files::versions_of(&root.join(SUB).join("versions"), &file)
                .unwrap()
                .len(),
            1
        );
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn check_reports_a_broken_backup_once_a_day_and_once_per_file() {
        let d = temp("check");
        let backups = d.join("backups");
        let file = d.join("a.pdf");
        fs::write(&file, "%PDF-1.7").unwrap();
        files::backup_in(&backups, &file, SystemTime::now(), "w", "pdf").unwrap();
        let config = d.join("mirror.txt");
        let now = SystemTime::now();
        assert_eq!(check(&backups, &config, opens, now), None);
        fs::write(&files::list(&backups).unwrap()[0].0, "junk").unwrap();
        assert_eq!(
            check(&backups, &config, opens, now),
            None,
            "1日たつまで見ない"
        );
        let later = now + CHECK_EVERY * 2;
        assert!(
            check(&backups, &config, opens, later)
                .unwrap()
                .contains("1 個")
        );
        assert_eq!(
            check(&backups, &config, opens, later + CHECK_EVERY * 2),
            None
        );
        assert!(!opens(b"PK\x03\x04broken", "docx"));
        fs::remove_dir_all(&d).unwrap();
    }
}

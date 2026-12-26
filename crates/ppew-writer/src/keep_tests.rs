//! データが消えないかの見張り。人の操作を種つき乱数で混ぜ、画面の本文（`mem`）・最後に残せた本文（`saved`）・
//! ディスクの本文（`disk`）を突き合わせる。あわせて、書き込みの失敗と強制終了をわざと起こす。
//! 回数は `PPEW_FUZZ_SEEDS`（既定 12）、始める種は `PPEW_FROM`。使う人のフォルダには触らない（`recent::env`）。

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use ppew_wml::model::Document;
use ppew_wml::save::save_new;

use crate::WriterApp;
use crate::autosave::{self, Autosave, DELAY, External, MSG_NO_BACKUP};
use crate::external_change::Choice;
use crate::testkit::Win;
use crate::text_input::TextInput;

struct Rng(u64);

impl Rng {
    fn n(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

/// このスレッドの、アプリの設定フォルダ（テストでは一時フォルダ）。
fn app_dir() -> PathBuf {
    crate::recent::app_dir_with(crate::recent::env).unwrap()
}

/// 種・テストごとの作業フォルダ。設定フォルダ（控え・下書き・退避）も空にする。
fn fresh(name: &str) -> PathBuf {
    let _ = std::fs::remove_dir_all(app_dir());
    let d = std::env::temp_dir().join(format!("ppew-keep-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// ディスク（か画面）の本文。.md は空の段落を残せないので空の行を除き、.txt は末尾の空の行を除いて比べる
/// （最後の改行は行の終わりとして扱う形式の決まり）。
fn norm(text: &str, path: Option<&Path>) -> String {
    if path.is_some_and(|p| p.extension().is_some_and(|e| e == "md")) {
        let lines: Vec<_> = text.lines().filter(|l| !l.is_empty()).collect();
        lines.join("\n")
    } else if path.is_some_and(|p| p.extension().is_some_and(|e| e == "txt")) {
        text.trim_end_matches('\n').into()
    } else {
        text.into()
    }
}

/// ファイルの本文。無ければ `None`。読めないのは失敗（壊れたファイル）。
fn read_text(path: &Path) -> Option<String> {
    if !path.exists() {
        return None;
    }
    let doc =
        autosave::read_version(path).unwrap_or_else(|e| panic!("読めない {}: {e}", path.display()));
    Some(TextInput::new(doc, false).text())
}

/// `text` を1段落ずつ持つファイルを、拡張子の形式で書く。
fn put(path: &Path, text: &str) {
    let bytes = if path.extension().is_some_and(|e| e == "docx") {
        let mut t = TextInput::new(Document::new_blank(), false);
        t.commit(text);
        save_new(t.editor().document()).unwrap()
    } else {
        text.as_bytes().to_vec()
    };
    std::fs::write(path, bytes).unwrap();
}

fn files_in(dir: &Path, keep: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
    all.map(|e| e.path()).filter(|p| keep(p)).collect()
}

fn drafts() -> Vec<PathBuf> {
    files_in(&app_dir().join("drafts"), |p| {
        p.extension().is_some_and(|e| e == "docx")
    })
}

fn window(path: Option<PathBuf>) -> Win<WriterApp> {
    let win = Win::open(1440., 900., |w, cx| {
        WriterApp::watch_close(w, cx);
        let blank = path.is_none();
        WriterApp::new(cx, blank, path)
    });
    win.read(|v| {
        assert!(v.open.is_some() && !v.loading, "開けない: {:?}", v.error);
    });
    win
}

/// 読み込みは別スレッドで走り、テストではスレッドごとに設定フォルダが違う（控えがこちらから見えない）。
/// 控えを確かめるテストは、このスレッドで開いて窓に載せる。
fn window_here(path: &Path) -> Win<WriterApp> {
    let mut win = window(None);
    let (doc, save) = Autosave::open(path.into()).unwrap();
    win.update(|v, _, cx| {
        let input = TextInput::new(doc, false);
        v.open = Some(crate::Open::new(save, Default::default(), input));
        v.need_focus = true;
        cx.notify();
    });
    win
}

struct State {
    text: String,
    path: Option<PathBuf>,
    dirty: bool,
    held: bool,
    external: External,
}

fn state(win: &Win<WriterApp>) -> State {
    win.read(|v| {
        let o = v.open.as_ref().unwrap();
        State {
            text: o.input.text(),
            path: o.save.path().map(PathBuf::from),
            dirty: o.save.dirty(o.input.rev),
            held: o.save.stopped().is_some() && o.save.path().is_some(),
            external: o.save.external(),
        }
    })
}

/// 手が `DELAY` 止まったことにして `tick`。印を後ろへずらすのは、アプリが「時が来る」と言うときだけ
/// （編集の印の付け忘れを隠さない）。
fn tick(win: &mut Win<WriterApp>) {
    win.update(|v, _, cx| {
        if let Some(o) = v.open.as_mut() {
            let (rev, later) = (o.input.rev, Instant::now() + DELAY);
            if o.save.due(rev, later) || o.save.draft_due(rev, later, false) {
                o.save.edited(rev, Instant::now() - DELAY);
            }
        }
        v.tick(cx);
    });
}

fn finish_autosave(win: &mut Win<WriterApp>) {
    win.update(|v, _, _| {
        if let Some(o) = v.open.as_mut() {
            o.save.wait();
        }
    });
}

struct Human {
    win: Option<Win<WriterApp>>,
    dir: PathBuf,
    ext: &'static str,
    /// アプリが最後に残せた（か開いた）本文。
    saved: String,
    /// いまの本体のファイルの本文（保存先があるとき）。
    disk: Option<String>,
    /// 保存先の無い書類の下書きの本文。
    draft: Option<String>,
    /// 外で書き換え・削除されて、まだ選んでいない。
    external: bool,
    files: usize,
    log: Vec<String>,
    seed: u64,
}

impl Drop for Human {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("seed={} ext={} 操作:", self.seed, self.ext);
            for (i, l) in self.log.iter().enumerate() {
                eprintln!("  {i} {l}");
            }
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Human {
    /// `seed % 8` で形式と、新しい書類から始めるかが決まる。
    fn new(name: &str, seed: u64) -> Self {
        let dir = fresh(&format!("{name}{seed}"));
        let ext = ["docx", "docx", "md", "txt"][(seed % 4) as usize];
        // .docx の半分は、一度も保存していない新しい書類から始める。
        let blank = ext == "docx" && seed % 8 < 4;
        let (path, text) = if blank {
            (None, String::new())
        } else {
            let p = dir.join(format!("start.{ext}"));
            put(&p, "abc\nあいう\nxyz");
            (Some(p), "abc\nあいう\nxyz".to_string())
        };
        let mut h = Self {
            win: Some(window(path.clone())),
            dir,
            ext,
            saved: text.clone(),
            disk: path.is_some().then_some(text),
            draft: None,
            external: false,
            files: 0,
            log: vec![],
            seed,
        };
        h.check("開いた直後");
        h.log.push(format!("開く {path:?}"));
        h
    }

    fn win(&mut self) -> &mut Win<WriterApp> {
        self.win.as_mut().unwrap()
    }

    fn state(&self) -> State {
        state(self.win.as_ref().unwrap())
    }

    /// 操作の後にいつも確かめること。
    fn check(&mut self, what: &str) {
        let s = self.state();
        let mem = norm(&s.text, s.path.as_deref());
        match &s.path {
            Some(p) => {
                let file = read_text(p).map(|t| norm(&t, Some(p)));
                if !s.dirty && !self.external {
                    assert_eq!(file.as_ref(), Some(&mem), "{what}: 保存済みなのに違う");
                    (self.disk, self.saved) = (file, mem);
                } else {
                    let want = self.disk.as_ref().map(|t| norm(t, Some(p)));
                    assert_eq!(file, want, "{what}: 保存していないのにファイルが変わった");
                }
                // 保存先のある文書の下書きは、書けない間と読み直しの前に残る。読めることだけ確かめる。
                for d in drafts() {
                    read_text(&d);
                    std::fs::remove_file(d).unwrap();
                }
            }
            None => {
                let d = drafts();
                assert!(d.len() <= 1, "{what}: {d:?}");
                let file = d.first().map(|p| read_text(p).unwrap());
                assert_eq!(file, self.draft, "{what}: 下書きが違う");
            }
        }
    }

    /// 窓を捨てて `path`（無ければ下書きか新しい書類）を開き直し、本文が `want` か確かめる。
    fn reopen(&mut self, path: Option<PathBuf>, want: &str, what: &str) {
        self.win = None;
        self.external = false;
        let gone = path.as_ref().is_some_and(|p| !p.exists());
        let (open, want) = match path {
            Some(p) if !gone => (Some(p), want.to_string()),
            // 消されたファイルは開けない。新しい書類から続ける。
            Some(_) => (None, String::new()),
            None => {
                let d = drafts();
                assert_eq!(d.len(), usize::from(self.draft.is_some()), "{what}: {d:?}");
                (d.into_iter().next(), want.to_string())
            }
        };
        let from_draft = open.as_deref().is_some_and(crate::drafts::is_draft);
        self.win = Some(window(open.clone()));
        let s = self.state();
        let path = if from_draft { None } else { open };
        assert_eq!(
            norm(&s.text, path.as_deref()),
            norm(&want, path.as_deref()),
            "{what}: 開き直すと違う"
        );
        self.disk = path.is_some().then(|| s.text.clone());
        if !from_draft {
            self.draft = None;
        }
        self.saved = norm(&s.text, path.as_deref());
    }

    /// 落ちる（何も後始末しない）→ 開き直す。
    fn crash(&mut self) {
        let s = self.state();
        let want = match &s.path {
            Some(_) => self.disk.clone().unwrap_or_default(),
            None => self.draft.clone().unwrap_or_default(),
        };
        self.reopen(s.path, &want, "落ちた後");
    }

    /// アプリ終了。編集は本体か退避先に残る。
    fn quit(&mut self) {
        let before = self.state();
        self.win().update(|v, _, _| v.flush_on_quit());
        let after = self.state();
        let Some(path) = after.path.clone() else {
            assert!(!before.dirty, "終了: 編集がどこにも書かれていない");
            return self.crash();
        };
        let moved = before.path != after.path;
        if before.dirty {
            let file = read_text(&path).map(|t| norm(&t, Some(&path)));
            assert_eq!(
                file,
                Some(norm(&before.text, Some(&path))),
                "終了: 残した中身が違う"
            );
            if self.external && !moved {
                panic!("終了: 外で変わったファイルに上書きした");
            }
        }
        if moved {
            self.draft = None;
            self.external = false;
        }
        let want = if before.dirty {
            before.text
        } else {
            read_text(&path).unwrap_or_default()
        };
        self.reopen(Some(path), &want, "終了の後");
    }

    fn close(&mut self) {
        let ok = self.win().cx.simulate_close();
        self.win().settle();
        self.check("閉じる");
        let s = self.state();
        if ok {
            let mem = norm(&s.text, s.path.as_deref());
            assert_eq!(mem, self.saved, "聞かずに閉じると消える");
            self.crash();
        } else {
            assert!(
                self.win().read(|v| v.close_ask.is_some()),
                "閉じないのに聞いていない"
            );
            self.win().keys("escape");
            assert!(self.win().read(|v| v.close_ask.is_none() && !v.closing));
            assert_eq!(self.state().text, s.text, "やめるで本文が変わった");
        }
    }

    fn edit(&mut self, r: &mut Rng) {
        self.edit_kind(r.n(9), r);
    }

    fn edit_kind(&mut self, k: usize, r: &mut Rng) {
        const CHARS: [&str; 10] = ["a", "k", "q", "z", "m", "あ", "い", "漢", "字", "ん"];
        self.log.push(format!("編集 {k}"));
        let w = self.win();
        let w_text = |r: &mut Rng| (0..=r.n(3)).map(|_| CHARS[r.n(10)]).collect::<String>();
        match k {
            0..=2 => {
                let t = w_text(r);
                let before = state(w).text;
                w.typ(&t);
                assert_ne!(state(w).text, before, "打っても変わらない");
            }
            3 => w.keys("backspace"),
            4 => w.keys("delete"),
            5 => w.keys("enter"),
            6 => w.keys("secondary-z"),
            _ => w.keys(["left", "right", "up", "down", "end", "home"][r.n(6)]),
        }
    }

    fn step(&mut self, r: &mut Rng) {
        let what = r.n(24);
        self.op(what, r);
    }

    /// 0..=9 と 21.. は編集、ほかは保存・終了まわり。
    fn op(&mut self, what: usize, r: &mut Rng) {
        match what {
            0..=9 => self.edit(r),
            10 | 11 => {
                self.log.push("tick".into());
                let s = self.state();
                let due = s.dirty && !s.held && s.external == External::None && !self.external;
                tick(self.win());
                // 半分は、裏で書いている間に打つ。
                let typed = r.n(2) == 0;
                if typed {
                    self.edit(r);
                }
                finish_autosave(self.win());
                if due {
                    match &s.path {
                        Some(p) => {
                            let file = read_text(p).map(|t| norm(&t, Some(p)));
                            assert_eq!(file, Some(norm(&s.text, Some(p))), "自動保存されていない");
                            self.disk = file.clone();
                            self.saved = file.unwrap();
                        }
                        None => {
                            self.draft = Some(s.text.clone());
                            self.saved = s.text.clone();
                        }
                    }
                } else if self.external {
                    // 外で変わったのに気づく。
                    tick(self.win());
                }
            }
            12 | 13 => {
                self.log.push("⌘S".into());
                let s = self.state();
                if s.path.is_some() {
                    self.win().keys("secondary-s");
                    if !s.held && !self.external {
                        assert!(!self.state().dirty, "⌘S で保存されない");
                    }
                }
            }
            14 => {
                let ext = if r.n(3) == 0 { "docx" } else { self.ext };
                self.save_as(ext, r.n(5) > 0);
            }
            15 => {
                self.log.push("閉じる→やめる".into());
                self.close();
            }
            16 => {
                self.log.push("落ちる".into());
                self.crash();
            }
            17 => {
                self.log.push("終了".into());
                self.quit();
            }
            18 => {
                if let Some(p) = self.state().path {
                    self.files += 1;
                    if r.n(4) == 0 {
                        self.log.push("外で消す".into());
                        let _ = std::fs::remove_file(&p);
                        self.disk = None;
                    } else {
                        self.log.push("外で書き換え".into());
                        let t = format!("ext{}{}", self.files, "e".repeat(self.files));
                        // 読み取り専用でも外のアプリは差し替えられる（root でないと上書きはできない）。印は残す。
                        let locked = std::fs::metadata(&p)
                            .ok()
                            .map(|m| m.permissions())
                            .filter(std::fs::Permissions::readonly);
                        if locked.is_some() {
                            std::fs::remove_file(&p).unwrap();
                        }
                        put(&p, &t);
                        if let Some(m) = locked {
                            std::fs::set_permissions(&p, m).unwrap();
                        }
                        self.disk = Some(t);
                    }
                    self.external = true;
                }
            }
            19 => {
                // 通知バーの選択肢（気づいていなければ出ない）。
                match self.state().external {
                    // 消されたのに窓がまだ気づいていない時の「読み直す」は、読み込みに失敗して何も変わらないので混ぜない。
                    External::Changed if self.disk.is_some() && r.n(2) == 0 => {
                        self.log.push("読み直す".into());
                        self.win()
                            .update(|v, w, cx| v.choose(Choice::Reload, w, cx));
                        self.external = false;
                        let text = self.state().text;
                        let p = self.state().path;
                        let disk = self.disk.clone().unwrap();
                        assert_eq!(
                            norm(&text, p.as_deref()),
                            norm(&disk, p.as_deref()),
                            "読み直し"
                        );
                        self.saved = norm(&text, p.as_deref());
                    }
                    External::Changed if !self.state().held => {
                        self.log.push("このまま上書き".into());
                        self.external = false;
                        self.win()
                            .update(|v, w, cx| v.choose(Choice::Overwrite, w, cx));
                        let s = self.state();
                        let p = s.path.unwrap();
                        let file = read_text(&p).map(|t| norm(&t, Some(&p)));
                        assert_eq!(file, Some(norm(&s.text, Some(&p))), "このまま上書き");
                        self.disk = file.clone();
                        self.saved = file.unwrap();
                    }
                    _ => {}
                }
            }
            // Windows は読み取り専用のファイルを差し替えられないので、Unix だけ。
            20 if cfg!(unix) => {
                if let Some(p) = self.state().path.filter(|p| p.exists()) {
                    let mut m = std::fs::metadata(&p).unwrap().permissions();
                    let on = !m.readonly();
                    self.log.push(format!("読み取り専用 {on}"));
                    m.set_readonly(on);
                    std::fs::set_permissions(&p, m).unwrap();
                }
            }
            _ => self.edit(r),
        }
        self.check("操作の後");
    }

    fn save_as(&mut self, ext: &str, answer: bool) {
        self.files += 1;
        let to = self.dir.join(format!("s{}.{ext}", self.files));
        self.log.push(format!("別名保存 {ext} 答える={answer}"));
        self.win().keys("secondary-shift-s");
        let chosen = to.clone();
        self.win()
            .cx
            .simulate_new_path_selection(move |_| answer.then_some(chosen));
        self.win().settle();
        if answer {
            // .md にできない要素があると先に聞く（「保存する」と答える）。
            if self.win().read(|v| v.md_ask.is_some()) {
                self.win().update(|v, w, cx| v.confirm_md(w, cx));
            }
            let s = self.state();
            assert_eq!(
                (s.path.as_ref(), s.dirty),
                (Some(&to), false),
                "別名保存できない"
            );
            self.external = false;
            self.draft = None;
        }
    }
}

fn env(key: &str, default: u64) -> u64 {
    std::env::var(key)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

#[test]
fn keep_random_operations() {
    let from = env("PPEW_FROM", 0);
    for seed in from..from + env("PPEW_FUZZ_SEEDS", 12) {
        let mut r = Rng(seed.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut h = Human::new("seed", seed);
        for _ in 0..60 {
            h.step(&mut r);
        }
    }
}

/// 全数の並びで使う操作。
const SHORT: [&str; 10] = [
    "打つ",
    "元に戻す",
    "tick",
    "⌘S",
    "別名保存",
    "閉じる",
    "終了",
    "落ちる",
    "外で書き換え",
    "通知の選択肢",
];

fn short(h: &mut Human, op: usize, r: &mut Rng) {
    match SHORT[op] {
        "打つ" => h.edit_kind(0, r),
        "元に戻す" => h.edit_kind(6, r),
        // 打つ・読み直すの分かれ目は種で固定（`Rng(1)` の最初の値）。
        "tick" => h.op(10, &mut Rng(1)),
        "⌘S" => h.op(12, r),
        "別名保存" => h.save_as(h.ext, true),
        "閉じる" => h.op(15, r),
        "終了" => h.op(17, r),
        "落ちる" => h.op(16, r),
        "外で書き換え" => h.op(18, &mut Rng(1)),
        _ => h.op(19, r),
    }
    h.check(SHORT[op]);
}

/// 長さ `PPEW_KEEP_DEPTH` の操作の並びを全通り（既定 2）、新しい書類と .docx の両方から。
#[test]
fn keep_all_short_sequences() {
    let depth = env("PPEW_KEEP_DEPTH", 2) as u32;
    for n in 0..SHORT.len().pow(depth) {
        for start in [0, 4] {
            let mut h = Human::new("all", start);
            let mut r = Rng(n as u64 * 8 + start + 1);
            let mut rest = n;
            for _ in 0..depth {
                short(&mut h, rest % SHORT.len(), &mut r);
                rest /= SHORT.len();
            }
        }
    }
}

/// 保存できないはずの場面で、元のファイルは変わらず、編集は画面に残り、閉じる前に聞き、終了で退避する。
fn survives_failed_save(win: &mut Win<WriterApp>, original: &Path, before: &[u8]) {
    let text = state(win).text;
    assert!(state(win).dirty);
    tick(win);
    finish_autosave(win);
    assert_eq!(std::fs::read(original).unwrap(), before);
    assert!(state(win).dirty, "書けていないのに保存済み");
    assert!(!win.cx.simulate_close(), "聞かずに閉じた");
    win.settle();
    win.keys("escape");
    assert_eq!(state(win).text, text);
}

fn quit_keeps(win: &mut Win<WriterApp>, original: &Path, before: &[u8]) {
    let text = state(win).text;
    win.update(|v, _, _| v.flush_on_quit());
    let to = state(win).path.unwrap();
    assert_ne!(to, original);
    assert_eq!(read_text(&to), Some(text));
    assert_eq!(std::fs::read(original).unwrap(), before);
}

#[test]
fn keep_save_as_onto_a_folder_or_an_unwritable_name_loses_nothing() {
    // 2つ目は名前の上限（255バイト）を超えて書けない（容量不足・権限なしの代わり）。
    let long = format!("{}.docx", "n".repeat(300));
    for target in ["folder.docx", long.as_str()] {
        let dir = fresh("saveas");
        let original = dir.join("a.docx");
        put(&original, "old");
        let before = std::fs::read(&original).unwrap();
        std::fs::create_dir_all(dir.join("folder.docx")).unwrap();
        let mut win = window(Some(original.clone()));
        win.typ("new");
        win.keys("secondary-shift-s");
        let to = dir.join(target);
        win.cx.simulate_new_path_selection(move |_| Some(to));
        win.settle();
        let s = state(&win);
        assert_eq!(
            (s.path.as_ref(), s.dirty),
            (Some(&original), true),
            "{target}"
        );
        assert!(
            win.read(|v| v.open.as_ref().unwrap().message.is_some()),
            "黙って失敗"
        );
        assert_eq!(std::fs::read(&original).unwrap(), before);
        assert_eq!(state(&win).text, "newold");
        // 本体は書けるので、その後の保存は通る。
        win.keys("secondary-s");
        assert_eq!(read_text(&original).as_deref(), Some("newold"));
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn keep_original_when_the_backup_cannot_be_made() {
    for ext in ["docx", "txt", "md"] {
        let dir = fresh("nobackup");
        let original = dir.join(format!("a.{ext}"));
        put(&original, "old");
        let before = std::fs::read(&original).unwrap();
        std::fs::create_dir_all(app_dir()).unwrap();
        std::fs::write(app_dir().join("backups"), b"not a folder").unwrap();
        let mut win = window_here(&original);
        assert_eq!(
            win.read(|v| v.open.as_ref().unwrap().save.stopped()),
            Some(MSG_NO_BACKUP)
        );
        win.typ("new");
        win.keys("secondary-s");
        survives_failed_save(&mut win, &original, &before);
        quit_keeps(&mut win, &original, &before);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn keep_a_new_document_when_its_draft_cannot_be_written() {
    let dir = fresh("nodraft");
    std::fs::create_dir_all(app_dir()).unwrap();
    std::fs::write(app_dir().join("drafts"), b"not a folder").unwrap();
    let mut win = window(None);
    win.typ("new");
    tick(&mut win);
    assert!(
        win.read(|v| v.open.as_ref().unwrap().message.is_some()),
        "黙って失敗"
    );
    assert!(!win.cx.simulate_close(), "聞かずに閉じた");
    win.settle();
    win.keys("escape");
    win.update(|v, _, _| v.flush_on_quit());
    let to = state(&win).path.expect("退避先");
    assert_eq!(read_text(&to).as_deref(), Some("new"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn keep_reopens_over_half_written_leftovers() {
    let dir = fresh("leftover");
    let original = dir.join("a.docx");
    put(&original, "old");
    let half = &std::fs::read(&original).unwrap()[..100];
    // 本体の一時ファイル・控えの書きかけ・下書きの書きかけ。
    let tmp = dir.join(".a.docx.ppew-0123456789abcdef.tmp");
    std::fs::write(&tmp, half).unwrap();
    for (folder, name) in [("backups", ".a.0.1.docx.partial"), ("drafts", "1-1-0.tmp")] {
        std::fs::create_dir_all(app_dir().join(folder)).unwrap();
        std::fs::write(app_dir().join(folder).join(name), half).unwrap();
    }
    assert!(crate::drafts::list().is_empty());
    let mut win = window_here(&original);
    assert_eq!(state(&win).text, "old");
    win.typ("new");
    win.keys("secondary-s");
    assert_eq!(read_text(&original).as_deref(), Some("newold"));
    let backups = app_dir().join("backups");
    let versions = ppew_ui::files::versions_of(&backups, &original).unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(read_text(&versions[0].0).as_deref(), Some("old"));
    let _ = std::fs::remove_dir_all(dir);
}

/// このスレッドの設定フォルダの控えに、`text` の版があるか。
fn backed_up(original: &Path, text: &str) -> bool {
    let all = ppew_ui::files::versions_of(&app_dir().join("backups"), original).unwrap();
    all.iter()
        .any(|(p, _)| read_text(p).as_deref() == Some(text))
}

#[test]
fn keep_edits_are_on_disk_while_autosave_is_stopped() {
    let dir = fresh("stopped");
    let original = dir.join("a.docx");
    put(&original, "old");
    let mut win = window(Some(original.clone()));
    put(&original, "other app");
    tick(&mut win);
    win.typ("mine");
    tick(&mut win);
    finish_autosave(&mut win);
    let copies = drafts().len() + files_in(&app_dir().join("recovered"), |_| true).len();
    assert_ne!(copies, 0, "打った分がディスクのどこにも無い");
}

#[test]
fn keep_the_other_apps_version_when_overwriting() {
    let dir = fresh("overwrite");
    let original = dir.join("a.docx");
    put(&original, "old");
    let mut win = window_here(&original);
    win.typ("mine");
    put(&original, "other app");
    tick(&mut win);
    win.update(|v, w, cx| v.choose(Choice::Overwrite, w, cx));
    assert!(backed_up(&original, "other app"));
}

#[test]
fn keep_my_edits_when_reloading() {
    let dir = fresh("reload");
    let original = dir.join("a.docx");
    put(&original, "old");
    let mut win = window_here(&original);
    win.typ("mine");
    put(&original, "other app");
    tick(&mut win);
    win.update(|v, w, cx| v.choose(Choice::Reload, w, cx));
    assert_eq!(state(&win).text, "other app");
    let kept = drafts();
    assert!(
        kept.iter()
            .any(|d| read_text(d).as_deref() == Some("mineold"))
    );
}

const KILL_FILE: &str = "PPEW_KEEP_KILL_FILE";

fn big(extra: &str) -> String {
    format!("{extra}{}", "line of text\n".repeat(1500))
}

/// `keep_killed_while_saving_leaves_a_whole_file` の子。環境変数が無ければ何もしない。
#[test]
fn keep_kill_child() {
    let Some(path) = std::env::var_os(KILL_FILE).map(PathBuf::from) else {
        return;
    };
    let (doc, mut save) = Autosave::open(path).unwrap();
    let mut input = TextInput::new(doc, false);
    // 親が読む合図。テストの出力の取り込みを避けて直接書く。
    use std::io::Write;
    writeln!(std::io::stdout(), "ready").unwrap();
    let started = Instant::now();
    // 親に止められなくても、いつまでも残らない。
    while started.elapsed() < Duration::from_secs(30) {
        input.commit("B");
        save.save(input.editor(), input.rev).unwrap();
        input.undo();
        save.save(input.editor(), input.rev).unwrap();
    }
}

/// 保存を繰り返すプロセスを、いろいろな時点で強制終了する。本体は前か後の丸ごとの版で、控えに元が残る。
#[test]
fn keep_killed_while_saving_leaves_a_whole_file() {
    let dir = fresh("kill");
    let mut r = Rng(SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
        | 1);
    for i in 0..env("PPEW_KILLS", 12) {
        let ext = ["docx", "docx", "txt", "md"][i as usize % 4];
        let original = dir.join(format!("k{i}.{ext}"));
        put(&original, &big(""));
        // .md は空の段落・末尾の改行を持たないので、開いた姿を基準にする。
        let a = read_text(&original).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["keep_tests::keep_kill_child", "--exact", "--nocapture"])
            .env(KILL_FILE, &original)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
        let ready = out
            .by_ref()
            .map_while(Result::ok)
            .any(|l| l.ends_with("ready"));
        std::thread::sleep(Duration::from_millis(r.n(700) as u64));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(ready, "子が始まらない");
        let now = read_text(&original).expect("本体が消えた");
        assert!(
            now == a || now == format!("B{a}"),
            "{ext} #{i}: 中途半端な中身"
        );
        let prefix = format!("ppew-writer-home-{}-", child.id());
        let homes = files_in(&std::env::temp_dir(), |p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(&prefix))
        });
        let home = homes.first().expect("子の控えの場所");
        let app = crate::recent::app_dir_with(|_| Some(home.into())).unwrap();
        let versions = ppew_ui::files::versions_of(&app.join("backups"), &original).unwrap();
        assert_eq!(
            read_text(&versions[0].0).as_ref(),
            Some(&a),
            "控えに元が無い"
        );
        for h in homes {
            let _ = std::fs::remove_dir_all(h);
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

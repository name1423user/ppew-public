//! データが消えないかの試験: 人の操作を種つき乱数で混ぜ、「手本」（画面の中身とディスクの中身）と突き合わせる。
//! `PPEW_FUZZ_SEEDS`（回数。既定 16）・`PPEW_FROM`（始める種）。失敗したら種と操作の並びを出す。
//!
//! 毎回確かめること:
//! - アプリがファイルを書き換えたら、読めて、画面の中身と同じ。外の版は「上書き」を選ぶまで書かない。
//! - 落ちて開き直すとディスクの中身が出る。自動保存・⌘S の後はディスク＝画面。
//! - 閉じる・終了で、聞かずに中身が消えない（書けないときは退避先に残る）。
//!
//! 後半はわざと壊す場面（書けない・差し替えられない・控えが作れない・書きかけが残る）。
//! 見ないもの: 書式・画像・グラフの値・ノート・コメント（中身の比較は図形の位置と文字だけ）。

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use gpui::Modifiers;
use ppew_core::model::{Presentation, ShapeKind, TextBody};

use super::{Phase, Viewer};
use crate::testkit::Win;

/// tests/random_ops.rs と同じ xorshift。`script` がある間はその値を順に返す（全数試験で選び方を決める）。
struct Rng(u64, Vec<usize>);

impl Rng {
    fn next(&mut self, n: usize) -> usize {
        if !self.1.is_empty() {
            return self.1.remove(0) % n.max(1);
        }
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

/// flow_tests の `root` と同じ場所にすること（`set_app_dir` は先に呼んだ方だけが効く）。
fn root() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ppew-slides-flow-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    ppew_slides::ui::recent::set_app_dir(dir.join("app"));
    dir
}

/// 中身の指紋: スライドごとの、自分の図形の位置と文字。
type Fp = Vec<Vec<String>>;

fn text_of(t: &TextBody) -> String {
    let p = t.paragraphs.iter();
    p.map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join("/")
}

fn fp(p: &Presentation) -> Fp {
    let slides = p.slides.iter();
    slides
        .map(|s| {
            let own = s.shapes.iter().filter(|s| !s.inherited);
            own.map(|s| {
                let r = s.transform.rect;
                let text = match &s.kind {
                    ShapeKind::Geometry(g) => g.text.as_ref().map(text_of).unwrap_or_default(),
                    ShapeKind::Table(t) => {
                        let cells = t.rows.iter().flat_map(|r| &r.cells);
                        cells
                            .map(|c| text_of(&c.text))
                            .collect::<Vec<_>>()
                            .join("|")
                    }
                    _ => String::new(),
                };
                format!("{},{},{},{} {text}", r.x.0, r.y.0, r.width.0, r.height.0)
            })
            .collect()
        })
        .collect()
}

fn load(path: &Path) -> Result<Fp, String> {
    let pkg = ppew_core::package::open_package(path, &Default::default())
        .map_err(|e| format!("開けない: {e}"))?;
    let pres = ppew_ooxml::load_presentation(&pkg).map_err(|e| format!("読めない: {e}"))?;
    Ok(fp(&pres))
}

fn files_in(dir: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    entries.map(|e| e.path()).filter(|p| p.is_file()).collect()
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

fn has_bytes(dir: &str, bytes: &[u8]) -> bool {
    files_in(&root().join(dir))
        .iter()
        .any(|p| std::fs::read(p).is_ok_and(|b| b == bytes))
}

fn open(path: Option<PathBuf>) -> Win<Viewer> {
    root();
    let mut win = Win::open(1600., 900., |w, cx| {
        Viewer::watch_close(w, cx);
        Viewer::new(path, false, w, cx)
    });
    win.update(|_, w, _| w.refresh());
    win
}

fn mem_of(win: &Win<Viewer>) -> Fp {
    win.read(|v| match &v.phase {
        Phase::Ready(d) => fp(&d.presentation),
        _ => panic!("資料が開いていない"),
    })
}

fn blank_draft(win: &Win<Viewer>) -> bool {
    win.read(|v| matches!(&v.phase, Phase::Ready(d) if d.draft.is_some() && d.blank()))
}

/// `original` の中身が、そのファイルか退避先（`recovered/<名前>（回復 …）`）に残っている。
fn kept(original: &Path, mem: &Fp) -> bool {
    if load(original).as_ref() == Ok(mem) {
        return true;
    }
    let stem = original.file_stem().unwrap().to_string_lossy().into_owned();
    files_in(&root().join("app/recovered")).iter().any(|p| {
        p.file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with(&stem))
            && load(p).as_ref() == Ok(mem)
    })
}

struct Session {
    win: Option<Win<Viewer>>,
    seed: u64,
    step: usize,
    path: PathBuf,
    draft: bool,
    /// このアプリが最後に書いた（または開いた）ディスクの中身。`None` は消えている。
    disk: Option<Vec<u8>>,
    /// 外で書き換えられ、まだ利用者が選んでいない。
    external: bool,
    read_only: bool,
    /// 開いた・保存した時点の指紋（これと画面が同じなら、捨ててよい）。
    clean: Fp,
    log: Vec<String>,
}

impl Session {
    fn win(&mut self) -> &mut Win<Viewer> {
        self.win.as_mut().unwrap()
    }

    fn mem(&mut self) -> Fp {
        mem_of(self.win())
    }

    /// ディスクの今の姿を手本にする（開いた・読み直した直後）。
    fn adopt(&mut self) {
        self.external = false;
        self.read_only = false;
        self.disk = std::fs::read(&self.path).ok();
        self.clean = self.mem();
        assert_eq!(
            load(&self.path).unwrap(),
            self.clean,
            "開いた中身がディスクと違う"
        );
    }

    /// 開き直す・作り直す。
    fn start(&mut self, path: Option<PathBuf>) {
        let new = path.is_none();
        self.win = None;
        let mut win = open(path);
        if new {
            win.press("new");
            win.cx.run_until_parked();
            win.settle();
        }
        let (path, draft) = win.read(|v| match &v.phase {
            Phase::Ready(d) => (d.path.clone(), d.draft.is_some()),
            _ => panic!("開けない"),
        });
        self.win = Some(win);
        self.path = path;
        self.draft = draft;
        self.adopt();
    }

    fn fresh(&mut self, r: &mut Rng) {
        if r.next(3) == 0 {
            self.log.push("新しい資料".into());
            self.start(None);
        } else {
            let path = root().join(format!("keep-{}-{}-.pptx", self.seed, self.step));
            std::fs::copy(fixture("animation.pptx"), &path).unwrap();
            self.log.push("写しを開く".into());
            self.start(Some(path));
        }
    }

    /// アプリがファイルを書き換えていたら、画面と同じ中身であること。
    fn check_disk(&mut self, overwrite_ok: bool) {
        let now = std::fs::read(&self.path).ok();
        if now == self.disk {
            return;
        }
        assert!(now.is_some(), "ファイルが消えた");
        assert!(
            !self.external || overwrite_ok,
            "外で変わった版を黙って上書きした"
        );
        let mem = self.mem();
        assert_eq!(load(&self.path).unwrap(), mem, "書いた中身が画面と違う");
        self.external = false;
        self.disk = now;
        self.clean = mem;
    }

    /// 書けるはずの状態なら、ディスク＝画面。
    fn must_be_saved(&mut self, why: &str) {
        if !self.external {
            let mem = self.mem();
            assert_eq!(
                load(&self.path).unwrap(),
                mem,
                "{why}の後も保存されていない"
            );
        }
    }

    /// 保存先を聞かれたら `to` と答える（`None` は取り消し）。
    fn answer_path(&mut self, to: Option<PathBuf>) {
        let win = self.win();
        assert!(win.cx.did_prompt_for_new_path(), "保存先を聞かれない");
        win.cx.simulate_new_path_selection(move |_| to);
        win.cx.run_until_parked();
    }

    fn new_name(&self) -> PathBuf {
        root().join(format!("keep-{}-{}-as-.pptx", self.seed, self.step))
    }

    /// 別名で `to` に書けた（窓は開いたまま）。
    fn moved_to(&mut self, to: PathBuf, mem: &Fp) {
        assert_eq!(&load(&to).unwrap(), mem, "別名保存の中身が違う");
        if !self.draft {
            assert_eq!(std::fs::read(&self.path).ok(), self.disk, "元を書き換えた");
        }
        self.path = to;
        self.draft = false;
        self.adopt();
    }

    /// 閉じようとする。
    fn close(&mut self, r: &mut Rng) {
        let mem = self.mem();
        let blank = blank_draft(self.win());
        if self.win().cx.simulate_close() {
            self.log.push("閉じる→閉じた".into());
            // 外で変わっただけで自分の変更が無ければ、閉じても失う物は無い。
            if !blank && mem != self.clean {
                assert!(
                    load(&self.path).as_ref() == Ok(&mem),
                    "聞かずに閉じて中身が消えた"
                );
                assert!(
                    !self.external || std::fs::read(&self.path).ok() == self.disk,
                    "閉じる時に外の版を上書きした"
                );
            }
            self.fresh(r);
            return;
        }
        self.win().settle();
        assert!(
            self.win().read(|v| v.close_ask.is_some()),
            "閉じないのに何も聞かない"
        );
        self.check_disk(false);
        match r.next(4) {
            0 => {
                self.log.push("閉じる→閉じない".into());
                self.win().press("dlg-cancel");
                assert_eq!(self.mem(), mem, "やめたのに中身が変わった");
            }
            1 => {
                self.log.push("閉じる→捨てる".into());
                let win = self.win();
                let at = win.find("dlg-discard").unwrap().center();
                win.cx.simulate_click(at, Modifiers::default());
                win.cx.run_until_parked();
                if !self.draft {
                    assert_eq!(
                        std::fs::read(&self.path).ok(),
                        self.disk,
                        "捨てたのに書いた"
                    );
                }
                self.fresh(r);
            }
            n => {
                let to = (n == 2).then(|| self.new_name());
                self.log.push(format!(
                    "閉じる→別名保存{}",
                    if n == 2 { "" } else { " 取消" }
                ));
                self.win().press("dlg-ok");
                self.answer_path(to.clone());
                match to {
                    Some(to) => {
                        assert_eq!(load(&to).unwrap(), mem, "別名保存の中身が違う");
                        assert!(self.win().cx.windows().is_empty(), "書けたのに閉じない");
                        self.fresh(r);
                    }
                    None => {
                        self.win().settle();
                        assert_eq!(self.mem(), mem);
                    }
                }
            }
        }
    }

    fn op(&mut self, r: &mut Rng) {
        let kind = r.next(22);
        self.act(kind, r);
    }

    fn act(&mut self, kind: usize, r: &mut Rng) {
        let reading = self.win().read(|v| v.reading());
        match kind {
            0..=2 if !reading => {
                let text: String = (0..1 + r.next(3))
                    .map(|_| ['a', 'b', 'あ', '1'][r.next(4)])
                    .collect();
                self.log.push(format!("打つ {text}"));
                let win = self.win();
                if !win.read(|v| v.editing()) {
                    win.update(|v, _, cx| v.insert(ppew_slides::insert::Insert::Text, cx));
                }
                win.typ(&text);
            }
            3 if !reading => {
                self.log.push("表を足す".into());
                self.win().update(|v, _, cx| {
                    v.insert(ppew_slides::insert::Insert::Table { rows: 2, cols: 2 }, cx)
                });
            }
            4 => {
                self.log.push("escape".into());
                self.win().keys("escape");
            }
            5 if !reading => {
                let n = r.next(8);
                let del = r.next(2) == 0;
                self.log.push(format!(
                    "図形 {n} を{}",
                    if del { "消す" } else { "動かす" }
                ));
                let win = self.win();
                win.keys("escape escape");
                win.update(|v, _, cx| {
                    if let Phase::Ready(d) = &mut v.phase {
                        let count = d.slide().map_or(0, |s| s.shapes.len());
                        if count > 0 {
                            d.selection.shapes = vec![n % count];
                            v.list_active = false;
                            cx.notify();
                        }
                    }
                });
                win.keys(if del { "delete" } else { "right" });
            }
            6 if !reading => {
                self.log.push("スライドを足す".into());
                self.win().update(|v, _, cx| v.add_slide(None, cx));
            }
            7 if !reading => {
                let n = r.next(5);
                self.log.push(format!("スライド {n} を消す"));
                let win = self.win();
                win.keys("escape escape");
                win.update(|v, _, cx| {
                    let count = match &v.phase {
                        Phase::Ready(d) => d.slides.len(),
                        _ => 0,
                    };
                    if count > 1 {
                        v.click_slide(n % count, false, false, cx);
                        v.list_active = true;
                    }
                });
                win.keys("delete");
            }
            8 => {
                let key = if r.next(3) == 0 {
                    "secondary-shift-z"
                } else {
                    "secondary-z"
                };
                self.log.push(key.into());
                self.win().keys(key);
            }
            9 => {
                // 自動保存の期限は本物の時計なので、実際に待つ。
                self.log.push("2秒待つ".into());
                std::thread::sleep(ppew_slides::autosave::DELAY + Duration::from_millis(20));
                let win = self.win();
                win.cx
                    .executor()
                    .advance_clock(ppew_slides::autosave::DELAY);
                win.settle();
                self.check_disk(false);
                if !self.read_only && !reading {
                    self.must_be_saved("自動保存");
                }
            }
            10 => {
                self.log.push("⌘S".into());
                self.win().keys("secondary-s");
                if self.win().cx.did_prompt_for_new_path() {
                    assert!(self.draft, "保存先がある資料で保存先を聞いた");
                    let mem = self.mem();
                    let to = (r.next(2) == 0).then(|| self.new_name());
                    self.answer_path(to.clone());
                    self.win().settle();
                    if let Some(to) = to {
                        self.moved_to(to, &mem);
                    }
                } else {
                    self.check_disk(false);
                    if !reading {
                        self.must_be_saved("⌘S ");
                        if !self.external {
                            self.read_only = false;
                        }
                    }
                }
            }
            11 if !reading => {
                let to = (r.next(3) != 0).then(|| self.new_name());
                self.log.push(format!(
                    "別名保存{}",
                    if to.is_some() { "" } else { " 取消" }
                ));
                self.win().update(|v, w, cx| v.save_as(w, cx));
                let mem = self.mem();
                self.answer_path(to.clone());
                self.win().settle();
                assert_eq!(self.mem(), mem);
                if let Some(to) = to {
                    self.moved_to(to, &mem);
                }
            }
            12 => self.close(r),
            13 => {
                self.log.push("落ちる→開き直す".into());
                let path = self.path.clone();
                let disk = std::fs::read(&path).ok();
                self.win = None;
                assert_eq!(std::fs::read(&path).ok(), disk, "落ちる時に書いた");
                if disk.is_none() {
                    return self.fresh(r);
                }
                if self.draft {
                    let drafts = ppew_slides::autosave::drafts();
                    assert!(
                        drafts.iter().any(|(p, _)| *p == path),
                        "控えが戻せる一覧に無い"
                    );
                }
                self.start(Some(path));
            }
            14 => {
                self.log.push("アプリ終了→開き直す".into());
                let mem = self.mem();
                let blank = blank_draft(self.win());
                let win = self.win();
                win.cx.cx.update(|cx| cx.shutdown());
                self.win = None;
                if !blank {
                    assert!(
                        mem == self.clean || kept(&self.path, &mem),
                        "終了で中身が消えた"
                    );
                    if self.external {
                        assert_eq!(
                            std::fs::read(&self.path).ok(),
                            self.disk,
                            "終了で外の版を上書き"
                        );
                    } else if !self.read_only {
                        assert_eq!(
                            load(&self.path).as_ref(),
                            Ok(&mem),
                            "終了で書けるのに書かない"
                        );
                    }
                }
                if self.path.exists() {
                    let path = self.path.clone();
                    self.start(Some(path));
                } else {
                    self.fresh(r);
                }
            }
            15 if !self.draft && !self.external => {
                // 外での書き換え（または削除）。見張りが気づく前に次の操作が来ることもある。
                let delete = r.next(3) == 0;
                self.log
                    .push(format!("外で{}", if delete { "削除" } else { "書き換え" }));
                if delete {
                    std::fs::remove_file(&self.path).unwrap();
                } else {
                    // 今と同じ中身を書くと「上書き」で何も変わらないので、もう一方の見本にする。
                    let basic = std::fs::read(fixture("basic.pptx")).unwrap();
                    let same = std::fs::read(&self.path).is_ok_and(|now| now == basic);
                    let other = if same { "animation.pptx" } else { "basic.pptx" };
                    std::fs::copy(fixture(other), &self.path).unwrap();
                }
                self.disk = std::fs::read(&self.path).ok();
                self.external = true;
                if r.next(2) == 0 {
                    self.log.push("見張りが気づく".into());
                    let win = self.win();
                    win.cx.executor().advance_clock(ppew_ui::files::POLL);
                    win.settle();
                    self.check_disk(false);
                }
            }
            16 if !self.draft && !reading && self.path.exists() => {
                self.log.push("読み直す".into());
                let mem = self.mem();
                let clean = self.clean.clone();
                self.win().update(|v, w, cx| v.reload(w, cx));
                if !self.win().read(|v| v.reload_ask) {
                    assert_eq!(mem, clean, "未保存の変更を聞かずに読み直した");
                    self.adopt();
                    return;
                }
                match r.next(3) {
                    0 => {
                        self.log.push("→やめる".into());
                        self.win().press("dlg-cancel");
                        assert_eq!(self.mem(), mem);
                    }
                    1 => {
                        self.log.push("→捨てる".into());
                        self.win().press("dlg-discard");
                        self.adopt();
                    }
                    _ => {
                        let to = self.new_name();
                        self.log.push("→別名保存".into());
                        self.win().press("dlg-ok");
                        self.answer_path(Some(to.clone()));
                        self.win().settle();
                        assert_eq!(load(&to).unwrap(), mem, "読み直し前の別名保存が違う");
                        self.adopt();
                    }
                }
            }
            17 if self.external && self.path.exists() => {
                self.log.push("このまま上書き".into());
                let theirs = self.disk.clone().unwrap();
                // 見張りが気づいてから押せる。
                let win = self.win();
                win.cx.executor().advance_clock(ppew_ui::files::POLL);
                win.settle();
                if !win.read(|v| v.can_overwrite()) {
                    return;
                }
                win.update(|v, _, cx| v.overwrite(cx));
                self.check_disk(true);
                self.must_be_saved("このまま上書き");
                assert!(!self.external, "上書きを選んだのに書かれない");
                self.read_only = false;
                assert!(has_bytes("app/backups", &theirs), "外の版の控えが無い");
            }
            18 => {
                self.log.push("閲覧モードの切り替え".into());
                self.win().update(|v, _, cx| v.toggle_reader(cx));
            }
            19 if !self.read_only && !self.draft => {
                self.log.push("書けない扱いになる".into());
                self.win().update(|v, _, _| {
                    if let Phase::Ready(d) = &mut v.phase {
                        d.autosave.read_only();
                    }
                });
                self.read_only = true;
            }
            _ => {}
        }
    }

    fn run(&mut self, steps: usize) {
        let mut r = Rng(
            self.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
            Vec::new(),
        );
        self.fresh(&mut r);
        for step in 1..=steps {
            self.step = step;
            self.op(&mut r);
            self.check_disk(false);
        }
    }
}

fn env(name: &str, default: u64) -> u64 {
    let v = std::env::var(name).ok().and_then(|v| v.parse().ok());
    v.unwrap_or(default)
}

/// `count` 個の仕事を並べて回し、落ちたものの「名前: 理由 / 操作の並び」を番号順に返す。
/// 待ち（自動保存の2秒）を重ねるためにスレッドを多めにする。
fn run_all(
    count: u64,
    threads: usize,
    job: impl Fn(u64, &mut Session) + Sync,
) -> Vec<(u64, String)> {
    let next = std::sync::atomic::AtomicU64::new(0);
    let failures = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= count {
                        break;
                    }
                    let mut s = Session {
                        win: None,
                        seed: i,
                        step: 0,
                        path: PathBuf::new(),
                        draft: false,
                        disk: None,
                        external: false,
                        read_only: false,
                        clean: Vec::new(),
                        log: Vec::new(),
                    };
                    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        job(i, &mut s);
                    }));
                    if let Err(e) = done {
                        let why = e
                            .downcast_ref::<String>()
                            .cloned()
                            .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                            .unwrap_or_default();
                        let why: String = why.chars().take(600).collect();
                        failures.lock().unwrap().push((
                            i,
                            format!(
                                "{}（{} 手目）: {why}\n  {}",
                                s.seed,
                                s.step,
                                s.log.join(" / ")
                            ),
                        ));
                    }
                }
            });
        }
    });
    let mut failures = failures.into_inner().unwrap();
    failures.sort();
    failures
}

fn report(failures: Vec<(u64, String)>) {
    let shown: Vec<&str> = failures.iter().take(10).map(|(_, f)| f.as_str()).collect();
    assert!(
        failures.is_empty(),
        "{} 件（先の 10 件）\n{}",
        failures.len(),
        shown.join("\n")
    );
}

#[test]
fn keep_random_operations_never_lose_data() {
    let (from, count) = (env("PPEW_FROM", 0), env("PPEW_FUZZ_SEEDS", 16));
    report(run_all(count, 8, |i, s| {
        s.seed = from + i;
        s.run(40);
    }));
}

/// 全数試験の操作: (`act` の番号, 中の選び方)。既定は先の6個（`PPEW_KEEP_OPS` で増やす）。
const SHORT: [(usize, &[usize]); 9] = [
    (0, &[0, 0]),  // 打つ
    (9, &[]),      // 2秒待つ
    (10, &[]),     // ⌘S
    (14, &[]),     // 終了→開き直す
    (13, &[]),     // 落ちる→開き直す
    (15, &[1, 1]), // 外で書き換え
    (12, &[0]),    // 閉じる→やめる
    (11, &[1]),    // 別名保存
    (8, &[1]),     // 元に戻す
];

/// 長さ N（`PPEW_KEEP_DEPTH`。既定 3）の並びを全通り（写しを開いた所から）。新しい資料の所からは
/// 長さ N-1。短い並びは長い並びの頭として全部通る。
#[test]
fn keep_all_short_sequences() {
    let depth = env("PPEW_KEEP_DEPTH", 3).max(1) as u32;
    let ops = env("PPEW_KEEP_OPS", 6).clamp(1, SHORT.len() as u64);
    let (copies, drafts) = (ops.pow(depth), ops.pow(depth - 1));
    eprintln!("全数: 長さ {depth}、操作 {ops}、{copies} + {drafts} 通り");
    report(run_all(copies + drafts, 32, |i, s| {
        let draft = i >= copies;
        // ファイル名が無作為の試験（同時に回る）と重ならないようにする。
        s.seed = 1_000_000 + i;
        // 0 は「新しい資料」、1 は「写しを開く」（`fresh` の選び方）。
        let mut r = Rng(1, vec![usize::from(!draft)]);
        s.fresh(&mut r);
        let mut rest = if draft { i - copies } else { i };
        for step in 1..=depth - u32::from(draft) {
            let (kind, script) = SHORT[(rest % ops) as usize];
            rest /= ops;
            s.step = step as usize;
            // 途中で作り直す時は写し（使い切った後は 1）。
            let mut r = Rng(1, [script, &[1; 4]].concat());
            s.act(kind, &mut r);
            s.check_disk(false);
        }
    }));
}

/// `chattr +i`（root でも書けない・差し替えられない）。効かない環境では `None`。
struct Immutable(PathBuf);

impl Immutable {
    fn set(path: &Path) -> Option<Self> {
        let ok = Command::new("chattr").arg("+i").arg(path).status();
        let guard = ok.is_ok_and(|s| s.success()).then(|| Self(path.into()));
        if guard.is_none() {
            eprintln!("chattr が使えないので、この場面は試していない");
        }
        guard
    }
}

impl Drop for Immutable {
    fn drop(&mut self) {
        let _ = Command::new("chattr").arg("-i").arg(&self.0).status();
    }
}

/// 専用のフォルダに写しを置いて開く。
fn desk(name: &str, file: &str) -> (Win<Viewer>, PathBuf, Vec<u8>) {
    let dir = root().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(file);
    std::fs::copy(fixture("animation.pptx"), &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    (open(Some(path.clone())), path, bytes)
}

fn type_something(win: &mut Win<Viewer>) -> Fp {
    win.update(|v, _, cx| v.insert(ppew_slides::insert::Insert::Text, cx));
    win.typ("keep");
    mem_of(win)
}

/// 書けなくなった後: ⌘S しても元は無傷、閉じようとすれば聞く。
fn asks_when_blocked(win: &mut Win<Viewer>, path: &Path, original: &[u8]) -> Fp {
    let mem = type_something(win);
    win.keys("secondary-s");
    assert_eq!(mem_of(win), mem);
    assert!(!win.cx.simulate_close(), "書けないのに聞かずに閉じる");
    win.settle();
    win.press("dlg-cancel");
    assert!(
        std::fs::read(path).is_ok_and(|b| b == original) || has_bytes("app/backups", original),
        "元の中身がどこにも無い"
    );
    mem
}

/// 上に加えて、終了すれば編集が退避先に残る。
fn survives_blocked_write(mut win: Win<Viewer>, path: &Path, original: &[u8]) {
    let mem = asks_when_blocked(&mut win, path, original);
    win.cx.cx.update(|cx| cx.shutdown());
    drop(win);
    assert!(kept(path, &mem), "終了で編集が消えた");
}

#[test]
fn keep_when_the_file_cannot_be_replaced() {
    // 一時ファイルは作れるが、差し替えで失敗する（別のアプリのロックの代わり）。
    let (win, path, bytes) = desk("keep-locked", "keep-locked-.pptx");
    let Some(_lock) = Immutable::set(&path) else {
        return;
    };
    survives_blocked_write(win, &path, &bytes);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert_eq!(
        files_in(path.parent().unwrap()).len(),
        1,
        "一時ファイルが残った"
    );
}

#[test]
fn keep_when_the_temp_file_cannot_be_made() {
    // フォルダに書けない（権限なし・容量不足で一時ファイルが作れない代わり）。
    let (win, path, bytes) = desk("keep-nodir", "keep-nodir-.pptx");
    let Some(_lock) = Immutable::set(path.parent().unwrap()) else {
        return;
    };
    survives_blocked_write(win, &path, &bytes);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn keep_when_the_file_becomes_a_folder() {
    let (win, path, bytes) = desk("keep-folder", "keep-folder-.pptx");
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    survives_blocked_write(win, &path, &bytes);
}

#[test]
fn keep_when_the_backup_cannot_be_made() {
    // 控えのフォルダはプロセスに1つなので、子プロセスで壊す（フォルダの場所にファイルを置く）。
    const CHILD: &str = "PPEW_KEEP_NO_BACKUP";
    if std::env::var_os(CHILD).is_none() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "viewer::keep_tests::keep_when_the_backup_cannot_be_made",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && log.contains("1 passed"), "{log}");
        return;
    }
    // 控えは開いた直後に作るので、開く前に壊す。
    std::fs::create_dir_all(root().join("app")).unwrap();
    std::fs::write(root().join("app/backups"), b"").unwrap();
    let (win, path, bytes) = desk("keep-nobackup", "keep-nobackup-.pptx");
    survives_blocked_write(win, &path, &bytes);
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "控えなしで上書きした");
}

/// 保存の裏の仕事を何個か進めた所で落としても、ファイルは前か後のどちらかの中身で開ける。
#[test]
fn keep_a_crash_at_any_stage_of_saving() {
    let (mut saw_old, mut saw_new) = (false, false);
    for ticks in 0..12 {
        let (mut win, path, _) = desk("keep-stage", &format!("keep-stage{ticks}-.pptx"));
        let old = load(&path).unwrap();
        type_something(&mut win);
        let new = mem_of(&win);
        assert_ne!(old, new);
        // `keys` は最後まで進めてしまうので、キーを配るだけにする。
        let key = gpui::Keystroke::parse(if cfg!(target_os = "macos") {
            "cmd-s"
        } else {
            "ctrl-s"
        })
        .unwrap();
        win.cx.update(|w, cx| w.dispatch_keystroke(key, cx));
        for _ in 0..ticks {
            win.cx.executor().tick();
        }
        drop(win);
        let now = load(&path).unwrap();
        assert!(now == old || now == new, "{ticks}: 前でも後でもない");
        (saw_old, saw_new) = (saw_old || now == old, saw_new || now == new);
    }
    assert!(saw_old && saw_new, "保存の前後の両方で落とせていない");
}

#[test]
fn keep_after_half_written_leftovers() {
    // 書いている途中で落ちた跡（半分の一時ファイルと控え）があっても、元が開ける。
    let (win, path, bytes) = desk("keep-leftover", "keep-leftover-.pptx");
    drop(win);
    let half = &bytes[..bytes.len() / 2];
    let dir = path.parent().unwrap();
    std::fs::write(
        dir.join(".keep-leftover-.pptx.ppew-0000000000000000.tmp"),
        half,
    )
    .unwrap();
    std::fs::create_dir_all(root().join("app/backups")).unwrap();
    std::fs::write(root().join("app/backups/.keep-leftover-.partial"), half).unwrap();
    let mut win = open(Some(path.clone()));
    assert_eq!(mem_of(&win), load(&path).unwrap());
    let mem = type_something(&mut win);
    win.keys("secondary-s");
    assert_eq!(load(&path).unwrap(), mem);
    assert!(has_bytes("app/backups", &bytes), "開いた時の控えが無い");
}

/// 退避は「元の名前（回復 時刻）」の一時ファイル（名前＋58 バイト）を作るので、元の名前が約 198 バイト
/// （日本語で 66 字）を超えると、書けない状態で終了した時に退避できず、編集が消える。
/// 211 バイトを超えると控えも作れないので、ふつうに開いて編集して終了するだけで消える。
#[test]
fn keep_when_the_name_is_long() {
    let file = format!("{}.pptx", "n".repeat(215));
    let (mut win, path, _) = desk("keep-long", &file);
    let mem = type_something(&mut win);
    win.cx.cx.update(|cx| cx.shutdown());
    drop(win);
    assert!(kept(&path, &mem), "終了で編集が消えた");
}

/// 開いたまま外で消されると、自分の変更が無ければ聞かずに閉じ、画面の中身はどこにも残らないことがある
/// （控えは開いた時点の版だけ）。
#[test]
fn keep_asks_before_closing_a_deleted_file() {
    let (mut win, path, _) = desk("keep-deleted", "keep-deleted-.pptx");
    std::fs::remove_file(&path).unwrap();
    win.cx.executor().advance_clock(ppew_ui::files::POLL);
    win.settle();
    assert!(!win.cx.simulate_close(), "聞かずに閉じた");
}

// ここから下は、コードを読んで挙がっていた穴の再現。

#[test]
fn keep_version_copy_backs_up_the_overwritten_file() {
    let (mut win, path, _) = desk("keep-copy", "keep-copy-.pptx");
    let theirs = std::fs::read(fixture("basic.pptx")).unwrap();
    let to = path.with_file_name("keep-copy-theirs.pptx");
    std::fs::write(&to, &theirs).unwrap();
    win.update(|v, w, cx| v.open_versions(w, cx));
    win.press("open-copy");
    let chosen = to.clone();
    win.cx.simulate_new_path_selection(move |_| Some(chosen));
    win.cx.run_until_parked();
    assert_ne!(std::fs::read(&to).unwrap(), theirs, "写しが書かれていない");
    assert!(has_bytes("app/backups", &theirs), "上書き前の控えが無い");
}

#[test]
fn keep_pdf_export_never_replaces_the_deck() {
    let (mut win, path, bytes) = desk("keep-pdf", "keep-pdf-.pptx");
    win.update(|v, w, cx| v.export_pdf(w, cx));
    let chosen = path.clone();
    win.cx.simulate_new_path_selection(move |_| Some(chosen));
    win.cx.run_until_parked();
    assert!(
        std::fs::read(&path).unwrap() == bytes,
        "資料が PDF の中身になった"
    );
}

#[test]
fn keep_saving_works_after_save_as_from_a_failed_backup() {
    let file = format!("{}.pptx", "n".repeat(215));
    let (mut win, path, _) = desk("keep-rearm", &file);
    let to = path.with_file_name("keep-rearm-.pptx");
    let chosen = to.clone();
    win.update(|v, w, cx| v.save_as(w, cx));
    win.cx.simulate_new_path_selection(move |_| Some(chosen));
    win.cx.run_until_parked();
    win.settle();
    let mem = type_something(&mut win);
    win.keys("secondary-s");
    assert_eq!(load(&to).unwrap(), mem, "⌘S が効かない");
}

//! データが消えないかの見張り。人の操作を種つき乱数で混ぜ、横に持つ手本（番地→入力の表）と比べる。
//!
//! 1. いつ落ちても、直前の控えか保存より後の中身に戻る（一度も保存していない新しい表も）。
//! 2. 保存して開き直したら中身が同じ。
//! 3. 中身が消える閉じ方は先に聞く（聞かずに閉じたなら、ディスクに最新の中身がある）。
//!
//! 無作為の回数は `PPEW_FUZZ_SEEDS`、始める種は `PPEW_FROM`。全数の深さは `PPEW_KEEP_DEPTH`。失敗すると種と操作の並びを出す。
//! 使う人のフォルダには書かない（テストでは `recent::app_dir` が `None`。控えは一時の場所を渡す）。
//!
//! 保存の裏の仕事は、何個か進めた所で落とす形で混ぜる（`crash_while_saving`）。
//!
//! shortcut: 見るのは1枚目のシートの 4×4 の入力だけ（書式・グラフ・追加のシートは混ぜない）。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::save_view::Intent;
use crate::testkit::Win;
use crate::{NEW_ARG, Phase, SheetsApp, autosave};

const N: usize = 4;
const STEPS: usize = 30;
const SEEDS: u64 = 36;
const TEXTS: [&str; 10] = [
    "1",
    "-3.5",
    "りんご",
    "営業部",
    "a,b",
    "x y",
    "\"q\"",
    "42",
    "=1+2",
    "=2*5",
];

/// 番地（行, 列。0 始まり）→ 入力。空のセルは持たない。
type Grid = BTreeMap<(usize, usize), String>;

struct Rng(u64);

impl Rng {
    fn n(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

/// 失敗したときに種と操作の並びを出す。
struct Log(u64, Vec<String>);

impl Log {
    /// `PPEW_TRACE` があれば、その場で出す（固まったときに場所が分かる）。
    fn push(&mut self, op: String) {
        if std::env::var_os("PPEW_TRACE").is_some() {
            eprintln!("{op}");
        }
        self.1.push(op);
    }
}

impl Drop for Log {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("--- PPEW_FROM={} PPEW_FUZZ_SEEDS=1", self.0);
            for (i, op) in self.1.iter().enumerate() {
                eprintln!("{i:3} {op}");
            }
        }
    }
}

fn grid_of(wb: &ppew_sml::Workbook) -> Grid {
    let mut g = Grid::new();
    for r in 0..=N {
        for c in 0..=N {
            let text = wb.cell_input(0, r as i32 + 1, c as i32 + 1);
            if !text.is_empty() {
                g.insert((r, c), text);
            }
        }
    }
    g
}

/// 無ければ `None`。開けないファイルは `Err`。
fn read_grid(path: &Path) -> Option<Result<Grid, String>> {
    path.is_file()
        .then(|| crate::sheet_view::load(path).map(|loaded| grid_of(&loaded.4.wb)))
}

fn holds(path: &Path, g: &Grid) -> bool {
    read_grid(path).is_some_and(|r| r.as_ref() == Ok(g))
}

fn is_text_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "csv" || e == "tsv")
}

/// そのファイルの形で残る中身（CSV・TSV は数式の結果だけ）。
fn kept_in(path: &Path, g: &Grid) -> Grid {
    let mut g = g.clone();
    if is_text_file(path) {
        for v in g.values_mut() {
            match v.as_str() {
                "=1+2" => *v = "3".into(),
                "=2*5" => *v = "10".into(),
                _ => {}
            }
        }
    }
    g
}

struct Run {
    log: Log,
    dir: PathBuf,
    /// いまの本のファイル（新しい表・控えから戻した表は `None`）。
    path: Option<PathBuf>,
    w: Option<Win<SheetsApp>>,
    model: Grid,
    undo: Vec<Grid>,
    redo: Vec<Grid>,
    /// 最後に自分で開いた・本体に書いた中身。
    base: Grid,
    /// 最後に必ず残ったと言える中身と、その後の中身。落ちたらこのどれかに戻る。
    since: Vec<Grid>,
    /// 外で書き換えられた（中身とバイト列）。消されたなら `None`。上書きするまで残ること。
    external: Option<Option<(Grid, Vec<u8>)>>,
    /// 保存先を書けない場所に向けている。
    gone: bool,
    files: usize,
    tsv: bool,
}

impl Run {
    fn w(&mut self) -> &mut Win<SheetsApp> {
        self.w.as_mut().unwrap()
    }

    fn drafts_dir(&self) -> PathBuf {
        self.dir.join("drafts")
    }

    fn drafts(&self) -> Vec<PathBuf> {
        let Ok(entries) = fs::read_dir(self.drafts_dir()) else {
            return Vec::new();
        };
        let mut v: Vec<_> = entries
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "xlsx"))
            .collect();
        v.sort();
        v
    }

    /// `open` が `None` なら新しい表。
    fn launch(&mut self, open: Option<PathBuf>) {
        let (backups, drafts) = (self.dir.join("backups"), self.drafts_dir());
        let arg = open.is_none().then(|| NEW_ARG.into());
        let w = Win::open(1280.0, 800.0, move |window, cx| {
            let mut v = SheetsApp::new(arg, window, cx);
            v.backups = Some(backups);
            v.drafts_dir = Some(drafts);
            if let Some(p) = open {
                v.open(p, window, cx);
            }
            v
        });
        assert!(
            w.read(|v| matches!(v.phase, Phase::Ready(_))),
            "開き直せない"
        );
        self.w = Some(w);
        self.undo.clear();
        self.redo.clear();
        self.gone = false;
    }

    fn app_grid(&mut self) -> Grid {
        self.w().read(|v| match &v.phase {
            Phase::Ready(b) => grid_of(&b.doc.as_ref().unwrap().wb),
            _ => panic!("表が開いていない"),
        })
    }

    /// いまの中身が丸ごとディスクにある（控え、または本体のファイル）。
    fn on_disk(&self) -> bool {
        self.drafts()
            .iter()
            .chain(self.path.iter())
            .any(|p| holds(p, &self.model))
    }

    /// 書いていない自分の編集があるなら、ディスクに丸ごと残っていること。
    fn must_be_on_disk(&mut self, when: &str) {
        if self.model != self.base {
            assert!(
                self.on_disk(),
                "{when}: ディスクに無い {:?} / 本体 {:?} / 控え {:?}",
                self.model,
                self.path
                    .as_ref()
                    .map(|p| (read_grid(p), fs::read(p).ok().filter(|_| is_text_file(p)))),
                self.drafts(),
            );
        }
        // 自動保存で本体に書けていれば、それが最後に自分で書いた中身。
        if self.external.is_none() && self.path.as_ref().is_some_and(|p| holds(p, &self.model)) {
            self.base = self.model.clone();
        }
        self.since = vec![self.model.clone()];
    }

    fn changed(&mut self, next: Grid) {
        if next != self.model {
            self.undo.push(std::mem::replace(&mut self.model, next));
            self.redo.clear();
            self.since.push(self.model.clone());
        }
    }

    fn put(&mut self, at: (usize, usize), text: Option<&str>) {
        let w = self.w();
        w.update(|v, _, cx| {
            if let Phase::Ready(b) = &mut v.phase {
                b.state.sel = at;
                b.sel.collapse();
            }
            cx.notify();
        });
        match text {
            Some(t) => {
                w.typ(t);
                w.keys("enter");
            }
            None => w.keys("delete"),
        }
        let mut next = self.model.clone();
        match text {
            Some(t) => next.insert(at, t.into()),
            None => next.remove(&at),
        };
        self.changed(next);
    }

    fn undo_redo(&mut self, redo: bool) {
        let keys = if redo {
            "secondary-shift-z"
        } else {
            "secondary-z"
        };
        self.w().keys(keys);
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some(g) = from.pop() {
            to.push(std::mem::replace(&mut self.model, g));
            self.since.push(self.model.clone());
        }
    }

    /// 自動保存は本物の時計も見るので、最後の編集を `DELAY` 前にする。
    fn age_edits(&mut self) {
        // 本体の穴を避ける: 書けない先に自動保存を走らせると再試行が止まらず、テストが終わらない
        // （`keep_autosave_does_not_spin_after_a_failed_write`）。
        if self.gone {
            return;
        }
        self.w().update(|v, _, _| {
            if let Phase::Ready(b) = &mut v.phase
                && let Some(f) = &mut b.file
                && f.autosave.dirty()
            {
                f.autosave.edited(Instant::now() - autosave::DELAY);
            }
        });
    }

    /// 手を止める。
    fn wait(&mut self) {
        for _ in 0..3 {
            self.age_edits();
            let w = self.w();
            w.cx.executor().advance_clock(autosave::DELAY);
            w.settle();
        }
        self.must_be_on_disk("手を止めた後");
    }

    /// 本体の `path` に書けたはず。
    fn saved(&mut self, path: PathBuf) {
        assert_eq!(
            read_grid(&path),
            Some(Ok(kept_in(&path, &self.model))),
            "保存したのに中身が違う: {path:?}"
        );
        // CSV に残らない中身（数式）はまだ本体に無い。
        if kept_in(&path, &self.model) == self.model {
            self.base = self.model.clone();
            self.since = vec![self.model.clone()];
        }
        self.path = Some(path);
        self.external = None;
    }

    /// 外で変えられたファイルが、そのままであること。
    fn outside_untouched(&self) {
        let (Some(outside), Some(path)) = (&self.external, &self.path) else {
            return;
        };
        assert_eq!(
            fs::read(path).ok(),
            outside.as_ref().map(|o| o.1.clone()),
            "選ぶ前に外の版を書き換えた"
        );
    }

    /// 保存先の選択画面に答える。
    /// `choice`: 0 はやめる、1 は無いフォルダ、2 は同じ名前のフォルダ、3 以上は書ける場所。
    fn answer_dialog(&mut self, choice: u64) {
        if !self.w().cx.did_prompt_for_new_path() {
            return;
        }
        self.files += 1;
        let name = format!("save{}.xlsx", self.files);
        let to = match choice {
            0 => None,
            // 書けない場所・書き込み先がフォルダ。
            1 => Some(self.dir.join("nowhere").join(name)),
            2 => {
                fs::create_dir_all(self.dir.join(&name)).unwrap();
                Some(self.dir.join(name))
            }
            _ => Some(self.dir.join(name)),
        };
        self.log.push(format!("  保存先 {choice} {to:?}"));
        let chosen = to.clone();
        self.w().cx.simulate_new_path_selection(|_| chosen);
        self.w().settle();
        if choice >= 3 {
            self.outside_untouched();
            self.gone = false;
            self.external = None;
            self.saved(to.unwrap());
        }
    }

    fn command_s(&mut self, choice: u64) {
        let writable = self.external.is_none() && !self.gone && self.path.is_some();
        self.w().keys("secondary-s");
        if self.w().cx.did_prompt_for_new_path() {
            self.answer_dialog(choice);
        } else if writable {
            self.saved(self.path.clone().unwrap());
        }
    }

    /// 控えの無い本の ⌘S は書かない。
    fn command_s_refused(&mut self) {
        self.w().keys("secondary-s");
        assert!(!self.w().cx.did_prompt_for_new_path());
    }

    fn save_as(&mut self, choice: u64) {
        self.w().update(|v, window, cx| {
            v.run_command(crate::command_palette::Command::SaveAs, window, cx)
        });
        self.answer_dialog(choice);
    }

    /// 保存・控えの裏の仕事を `ticks` 個だけ進めて落ちる。
    fn crash_while_saving(&mut self, ticks: u64) {
        self.age_edits();
        let w = self.w.as_mut().unwrap();
        w.view.update_in(&mut w.cx, |v, window, cx| {
            // 保存先の無い表は選択画面を出さず、控えの予約だけ進める。
            if matches!(&v.phase, Phase::Ready(b) if b.file.is_some()) {
                v.save_key(window, cx);
            }
        });
        w.cx.executor().advance_clock(autosave::DELAY);
        for _ in 0..ticks {
            w.cx.executor().tick();
        }
        self.restart();
    }

    /// 閉じようとする。聞かれたら「やめる」。聞かずに閉じたら開き直す。
    fn close(&mut self) {
        let w = self.w.as_mut().unwrap();
        let mut closed = w.view.update_in(&mut w.cx, |v, window, cx| {
            v.request_close(Intent::Window, window, cx)
        });
        if !closed {
            w.cx.run_until_parked();
            closed = w.cx.windows().is_empty();
        }
        if closed {
            self.log.push("  聞かずに閉じた".into());
            self.must_be_on_disk("聞かずに閉じた");
            self.restart();
            return;
        }
        w.settle();
        assert!(w.read(|v| v.close_ask.is_some()), "閉じもせず聞きもしない");
        w.press("close-cancel");
        assert!(w.read(|v| v.closing.is_none()));
    }

    /// 窓を捨てる（何も書かずに控えの握りを離す）。
    fn kill(&mut self) {
        let mut w = self.w.take().unwrap();
        w.view.update(&mut w.cx, |v, _| {
            v.autosave_task = None;
            v.draft_task = None;
            v.watch_task = None;
            v.phase = Phase::Start { error: None };
        });
    }

    /// 捨てて開き直す。控えと本体のうち、残っているはずの中身を持つ方を開く。
    fn restart(&mut self) {
        self.kill();
        let drafts = self.drafts();
        let mut found: Vec<(usize, PathBuf, Grid)> = Vec::new();
        for p in drafts.iter().chain(self.path.iter()) {
            let g = match read_grid(p) {
                Some(Ok(g)) => g,
                Some(Err(e)) => panic!("壊れて開けない {p:?}: {e}"),
                None => continue,
            };
            if let Some(i) = self.since.iter().rposition(|s| kept_in(p, s) == g) {
                found.push((i, p.clone(), g));
            } else if matches!(&self.external, Some(Some(o)) if o.0 == g)
                && self.since[0] == self.base
            {
                // 自分の残す分は本体にあった。それを外で書き換えられた。
                found.push((0, p.clone(), g));
            }
        }
        let best = found.into_iter().max_by_key(|f| f.0);
        if best.is_none() {
            // 本体に残した後で外のアプリに消されたのは、アプリの落ち度ではない。
            let nothing_of_mine = self.since[0].is_empty() && self.path.is_none();
            let removed_outside = matches!(self.external, Some(None)) && self.since[0] == self.base;
            assert!(
                nothing_of_mine || removed_outside,
                "戻せない: 残るはず {:?} / 控え {:?} / 本体 {:?}",
                self.since,
                drafts.iter().map(|p| read_grid(p)).collect::<Vec<_>>(),
                self.path.as_deref().and_then(read_grid),
            );
        }
        // 選ばなかった古い控えは、次の判定に混ぜない。
        for p in &drafts {
            if best.as_ref().is_none_or(|b| &b.1 != p) {
                fs::remove_file(p).unwrap();
            }
        }
        let (open, grid) = match best {
            Some((_, p, g)) => (Some(p), g),
            None => (None, Grid::new()),
        };
        self.log.push(format!("  開き直す {open:?}"));
        let draft = open
            .as_ref()
            .is_some_and(|p| p.parent() == Some(&self.drafts_dir()));
        // 控えから戻した表は名前の無い表。
        self.path = open.clone().filter(|_| !draft);
        self.external = None;
        self.launch(open);
        assert_eq!(self.app_grid(), grid, "開き直したら中身が違う");
        self.model = grid.clone();
        // 控えから戻した表は本体に無いので、閉じる前に聞くか控えが残ること。
        self.base = if draft { Grid::new() } else { grid.clone() };
        self.since = vec![grid];
    }

    fn quit(&mut self) {
        self.w().update(|v, _, _| v.flush_on_quit());
        self.must_be_on_disk("終了した後");
        self.restart();
    }

    /// 別のアプリが書き換える（`delete` なら消す）。
    fn change_outside(&mut self, delete: bool) {
        let Some(path) = self.path.clone().filter(|_| !self.gone) else {
            return;
        };
        if delete {
            let _ = fs::remove_file(&path);
            self.external = Some(None);
            return;
        }
        self.files += 1;
        let text = format!("外{}", self.files);
        let bytes = if is_text_file(&path) {
            format!("{text}\r\n").into_bytes()
        } else {
            let mut wb = ppew_sml::new_workbook().unwrap();
            wb.set_input(0, 1, 1, &text).unwrap();
            ppew_sml::save_xlsx_new(&wb).unwrap()
        };
        fs::write(&path, &bytes).unwrap();
        self.external = Some(Some((Grid::from([((0, 0), text)]), bytes)));
    }

    /// 帯の「このまま上書き」。外の版は控えに残ること。
    fn overwrite(&mut self) {
        let Some(Some((_, bytes))) = self.external.clone() else {
            return;
        };
        let w = self.w();
        w.cx.executor().advance_clock(autosave::POLL);
        w.settle();
        w.update(|v, _, cx| v.overwrite(cx));
        let backups = self.dir.join("backups");
        let path = self.path.clone().unwrap();
        let kept = ppew_ui::files::versions_of(&backups, &path)
            .unwrap()
            .into_iter()
            .any(|(p, _)| fs::read(p).is_ok_and(|b| b == bytes));
        assert!(kept, "上書きした外の版が控えに無い");
        self.external = None;
        self.saved(path);
    }

    /// 保存先を書けない場所に向ける／戻す。
    fn toggle_gone(&mut self) {
        let Some(path) = self.path.clone().filter(|_| self.external.is_none()) else {
            return;
        };
        self.gone = !self.gone;
        let to = if self.gone {
            self.dir.join("nowhere").join(path.file_name().unwrap())
        } else {
            path
        };
        self.w().update(move |v, _, cx| {
            if let Phase::Ready(b) = &mut v.phase
                && let Some(f) = &mut b.file
            {
                let now = autosave::Stamp::read(&to);
                f.path = to;
                match now {
                    Some(_) => f.saved(now),
                    // 見張りが「消えた」と気づいた状態にする（気づく前は上の穴で回り続ける）。
                    None => {
                        f.check(now);
                    }
                }
            }
            // 本物の見張りは、状態が変わると自動保存を予約し直す。
            v.schedule_autosave(cx);
            cx.notify();
        });
    }

    fn step(&mut self, r: &mut Rng) {
        let at = (r.n(N as u64) as usize, r.n(N as u64) as usize);
        let op = r.n(100);
        match op {
            0..=27 => {
                let mut t = TEXTS[r.n(TEXTS.len() as u64) as usize];
                // 本体の穴を避ける（`keep_tsv_splits_on_tabs_after_reopening`）。
                if self.tsv && t == "a,b" {
                    t = "x y";
                }
                self.log.push(format!("打つ {at:?} {t:?}"));
                self.put(at, Some(t));
            }
            28..=35 => {
                self.log.push(format!("消す {at:?}"));
                self.put(at, None);
            }
            36..=43 => {
                self.log.push("元に戻す".into());
                self.undo_redo(false);
            }
            44..=48 => {
                self.log.push("やり直す".into());
                self.undo_redo(true);
            }
            49..=62 => {
                self.log.push("手を止める".into());
                self.wait();
            }
            63..=70 => {
                self.log.push("⌘S".into());
                self.command_s(r.n(9));
            }
            71..=74 => {
                self.log.push("別名で保存".into());
                self.save_as(r.n(9));
            }
            75..=80 => {
                self.log.push("閉じようとする".into());
                self.close();
            }
            81..=84 => {
                self.log.push("落ちる".into());
                self.restart();
            }
            85..=87 => {
                let ticks = r.n(8);
                self.log
                    .push(format!("保存の途中で落ちる（{ticks} 個進めて）"));
                self.crash_while_saving(ticks);
            }
            88..=90 => {
                self.log.push("終了".into());
                self.quit();
            }
            91..=93 => {
                self.log.push("外で書き換える".into());
                self.change_outside(false);
            }
            94..=95 => {
                self.log.push("外で消す".into());
                self.change_outside(true);
            }
            96..=97 => {
                self.log.push("このまま上書き".into());
                self.overwrite();
            }
            _ => {
                self.log.push("保存先を書けなくする／戻す".into());
                self.toggle_gone();
            }
        }
        assert_eq!(self.app_grid(), self.model, "画面の本が手本と違う");
    }
}

/// `kind`: "new"・"xlsx"・"csv"・"tsv"。
fn start(seed: u64, kind: &str) -> Run {
    let dir = std::env::temp_dir().join(format!("ppew-keep-{seed}-{kind}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let mut initial = Grid::from([((0, 0), "1".to_string()), ((1, 1), "りんご".to_string())]);
    // 本体の穴を避ける: TSV は1行目にタブが無いと開き直しでカンマ区切りになる。触らない E1 を置いておく。
    if kind == "tsv" {
        initial.insert((0, 4), "z".into());
    }
    let path = (kind != "new").then(|| dir.join(format!("book.{kind}")));
    if let Some(p) = &path {
        let bytes = match kind {
            "csv" => "1,\r\n,りんご\r\n".as_bytes().to_vec(),
            "tsv" => "1\t\t\t\tz\r\n\tりんご\r\n".as_bytes().to_vec(),
            _ => {
                let mut wb = ppew_sml::new_workbook().unwrap();
                for (&(r, c), v) in &initial {
                    wb.set_input(0, r as i32 + 1, c as i32 + 1, v).unwrap();
                }
                ppew_sml::save_xlsx_new(&wb).unwrap()
            }
        };
        fs::write(p, bytes).unwrap();
    }
    let model = if path.is_some() { initial } else { Grid::new() };
    let mut run = Run {
        log: Log(seed, vec![format!("元の形: {kind}")]),
        dir,
        path: path.clone(),
        w: None,
        base: model.clone(),
        since: vec![model.clone()],
        model: model.clone(),
        undo: Vec::new(),
        redo: Vec::new(),
        external: None,
        gone: false,
        files: 0,
        tsv: kind == "tsv",
    };
    run.launch(path);
    assert_eq!(run.app_grid(), model, "開いた直後");
    run
}

fn finish(mut run: Run) {
    run.log.push("最後に落ちる".into());
    run.restart();
    run.kill();
    let _ = fs::remove_dir_all(&run.dir);
}

const SHORT_OPS: [&str; 9] = [
    "打つ",
    "手を止める",
    "⌘S",
    "別名で保存",
    "閉じようとする",
    "終了",
    "落ちる",
    "外で書き換える",
    "元に戻す",
];

fn env(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

#[test]
fn keep_contents_through_random_operations() {
    let from = env("PPEW_FROM", 1);
    for seed in from..from + env("PPEW_FUZZ_SEEDS", SEEDS) {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let kind = ["xlsx", "xlsx", "xlsx", "new", "csv", "tsv"][(seed % 6) as usize];
        let mut run = start(seed, kind);
        for _ in 0..STEPS {
            run.step(&mut r);
        }
        finish(run);
    }
}

/// 保存（控え → 作る → 一時ファイル → 差し替え）のどこで落ちても、元か新しい中身が開ける。
#[test]
fn keep_a_crash_at_any_stage_of_saving() {
    for (i, kind) in ["xlsx", "csv", "new"].into_iter().enumerate() {
        for ticks in 0..12 {
            let mut run = start(900_000 + i as u64 * 100 + ticks, kind);
            run.put((2, 2), Some("42"));
            run.crash_while_saving(ticks);
            finish(run);
        }
    }
}

/// 開いた直後、控えができる前に落ちても元のファイルはそのまま。
#[test]
fn keep_the_original_when_crashing_before_the_backup() {
    let run = start(910_000, "xlsx");
    let path = run.path.clone().unwrap();
    let before = fs::read(&path).unwrap();
    for ticks in 0..6 {
        let mut w = Win::open(1280.0, 800.0, |window, cx| SheetsApp::new(None, window, cx));
        let (p, backups) = (path.clone(), run.dir.join("backups"));
        w.view.update_in(&mut w.cx, |v, window, cx| {
            v.backups = Some(backups);
            v.open(p, window, cx);
        });
        for _ in 0..ticks {
            w.cx.executor().tick();
        }
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    finish(run);
}

/// 途中まで書いた一時ファイル（本体・控え・戻せる控え）が残っていても、前の中身が開ける。
#[test]
fn keep_contents_beside_half_written_temporaries() {
    let mut run = start(920_000, "xlsx");
    run.put((2, 2), Some("42"));
    run.wait();
    let path = run.path.clone().unwrap();
    fs::write(run.dir.join(".book.xlsx.0.tmp"), b"PK\x03\x04half").unwrap();
    fs::create_dir_all(run.dir.join("backups")).unwrap();
    fs::write(run.dir.join("backups/.book.partial"), b"PK").unwrap();
    fs::create_dir_all(run.drafts_dir()).unwrap();
    fs::write(run.drafts_dir().join("1-1-1.tmp"), b"PK").unwrap();
    run.restart();
    assert_eq!(run.path, Some(path));
    run.put((3, 3), Some("1"));
    run.wait();
    finish(run);
}

/// 控えの置き場が使えない: 上書きせず、編集は戻せる控えに残り、聞かずには閉じない。
#[test]
fn keep_the_original_when_no_backup_can_be_made() {
    let mut run = start(930_000, "xlsx");
    run.kill();
    let _ = fs::remove_dir_all(run.dir.join("backups"));
    fs::write(run.dir.join("backups"), b"not a folder").unwrap();
    let path = run.path.clone().unwrap();
    let before = fs::read(&path).unwrap();
    run.launch(Some(path.clone()));
    run.put((2, 2), Some("42"));
    run.command_s_refused();
    run.wait();
    run.close();
    run.quit();
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(run.model.get(&(2, 2)).map(String::as_str), Some("42"));
    finish(run);
}

/// 本体がフォルダに化けた・読み取り専用の印が付いた: 保存に失敗しても編集は残る。
#[test]
fn keep_edits_when_the_target_cannot_be_replaced() {
    let mut run = start(940_000, "xlsx");
    let path = run.path.clone().unwrap();
    run.put((2, 2), Some("42"));
    fs::remove_file(&path).unwrap();
    fs::create_dir_all(path.join("x")).unwrap();
    run.external = Some(None);
    run.w().keys("secondary-s");
    run.wait();
    assert!(path.join("x").is_dir());
    run.close();
    run.quit();
    assert_eq!(run.model.get(&(2, 2)).map(String::as_str), Some("42"));
    finish(run);
}

/// 戻せる控えも作れない（置き場がファイル）: 本体に書けない編集は、聞かずには閉じない。
#[test]
fn keep_asking_when_no_draft_can_be_written() {
    let mut run = start(950_000, "new");
    fs::write(run.drafts_dir(), b"not a folder").unwrap();
    run.put((0, 0), Some("42"));
    let w = run.w();
    w.cx.executor().advance_clock(autosave::DELAY);
    w.settle();
    assert!(
        w.read(|v| matches!(&v.phase, Phase::Ready(b)
            if b.notice.as_ref().is_some_and(|n| n.contains("控え")))),
        "控えを作れないことを知らせる"
    );
    run.close();
    fs::remove_file(run.drafts_dir()).unwrap();
    run.kill();
}

/// データに関わる操作の、長さ `PPEW_KEEP_DEPTH` までの並びを全部試す（短い並びは長い並びの頭）。
#[test]
fn keep_all_short_sequences() {
    let depth = env("PPEW_KEEP_DEPTH", 2) as u32;
    let n = SHORT_OPS.len() as u64;
    let mut count = 0;
    for kind in ["xlsx", "new"] {
        for code in 0..n.pow(depth) {
            let mut run = start(1_000_000 + code, kind);
            let mut rest = code;
            for step in 0..depth {
                let op = (rest % n) as usize;
                rest /= n;
                run.log.push(SHORT_OPS[op].into());
                match op {
                    0 => run.put((0, 0), Some(&(step + 2).to_string())),
                    1 => run.wait(),
                    2 => run.command_s(3),
                    3 => run.save_as(3),
                    4 => run.close(),
                    5 => run.quit(),
                    6 => run.restart(),
                    7 => run.change_outside(false),
                    _ => run.undo_redo(false),
                }
                assert_eq!(run.app_grid(), run.model, "画面の本が手本と違う");
            }
            finish(run);
            count += 1;
        }
    }
    eprintln!("長さ {depth}: {count} 通り");
}

/// 容量不足などで書けなかった後は、次の編集まで（少なくとも間を置くまで）自動で書き直さない。
#[test]
#[ignore = "本体の穴: Autosave::wait が直前の失敗を見ず 0 を返すので、間を置かず再試行し続ける（autosave.rs の wait・finished）"]
fn keep_autosave_does_not_spin_after_a_failed_write() {
    let now = Instant::now();
    let mut a = autosave::Autosave::new(None);
    a.backup_done(true);
    a.edited(now);
    let later = now + autosave::DELAY;
    let token = a.begin().unwrap();
    let full = std::io::Error::from(std::io::ErrorKind::StorageFull);
    a.finished(token, Err(autosave::classify(&autosave::Fail::Io(full))));
    assert_ne!(a.wait(later), Some(std::time::Duration::ZERO));
}

/// TSV は、1行目が1列だけになっても、開き直してタブで分かれる。
#[test]
#[ignore = "本体の穴: ppew-sml csv.rs の sniff_delimiter が拡張子を見ず1行目の文字数で決めるので、タブの無い1行目はカンマ区切りになる"]
fn keep_tsv_splits_on_tabs_after_reopening() {
    let path = std::env::temp_dir().join(format!("ppew-keep-tsv-{}.tsv", std::process::id()));
    fs::write(&path, "1\r\n\tりんご\r\n").unwrap();
    let grid = read_grid(&path);
    let _ = fs::remove_file(&path);
    assert_eq!(
        grid.unwrap().unwrap().get(&(1, 1)).map(String::as_str),
        Some("りんご")
    );
}

/// 名前だけ違う別の .xlsx（中身は B2 の「りんご」など）を選択画面で選ぶ準備。
fn other_book(run: &Run) -> (PathBuf, Vec<u8>) {
    let other = run.dir.join("other.xlsx");
    let mut wb = ppew_sml::new_workbook().unwrap();
    wb.set_input(0, 1, 1, "ほかの本").unwrap();
    let bytes = ppew_sml::save_xlsx_new(&wb).unwrap();
    fs::write(&other, &bytes).unwrap();
    (other, bytes)
}

#[test]
#[ignore = "本体の穴: 別名で保存が、選んだ既存のファイルを控えなしで上書きする（save_view.rs の save_as・save_new）"]
fn keep_the_file_that_save_as_replaces() {
    let mut run = start(960_000, "xlsx");
    let (other, before) = other_book(&run);
    run.w()
        .update(|v, window, cx| v.run_command(crate::command_palette::Command::SaveAs, window, cx));
    let to = other.clone();
    run.w().cx.simulate_new_path_selection(|_| Some(to));
    run.w().settle();
    let backups = run.dir.join("backups");
    let kept = ppew_ui::files::versions_of(&backups, &other)
        .unwrap()
        .into_iter()
        .any(|(p, _)| fs::read(p).is_ok_and(|b| b == before));
    assert!(
        kept || fs::read(&other).unwrap() == before,
        "元の中身がどこにも無い"
    );
}

#[test]
#[ignore = "本体の穴: PDF の書き出し先に開いている元のファイルを選ぶと、中身が PDF になる（main.rs の export_pdf）"]
fn keep_the_original_when_exporting_pdf_onto_it() {
    let mut run = start(961_000, "xlsx");
    let path = run.path.clone().unwrap();
    let before = fs::read(&path).unwrap();
    run.w().update(|v, window, cx| v.export_pdf(window, cx));
    let to = path.clone();
    run.w().cx.simulate_new_path_selection(|_| Some(to));
    run.w().settle();
    assert!(
        fs::read(&path).unwrap() == before,
        "元のファイルが書き換わった"
    );
}

#[test]
#[ignore = "本体の穴: CSV の「全部この版に戻す」で、CSV に残らない数式が控えにも元に戻すにも残らない（versions_ui.rs の restore_all）"]
fn keep_csv_formulas_through_restoring_a_version() {
    let mut run = start(962_000, "csv");
    run.put((2, 2), Some("=1+2"));
    run.wait();
    let w = run.w();
    w.update(|v, window, cx| v.open_versions(window, cx));
    w.settle();
    w.press("restore-all");
    w.press("restore-ok");
    w.settle();
    // 戻した本が自動保存されるまで手を止める（保存が済むと戻せる控えは消える）。
    for _ in 0..3 {
        run.age_edits();
        let w = run.w();
        w.cx.executor().advance_clock(autosave::DELAY);
        w.settle();
    }
    run.w().keys("secondary-z");
    let back = run.app_grid().get(&(2, 2)).map(String::as_str) == Some("=1+2");
    let files = fs::read_dir(run.dir.join("backups"))
        .into_iter()
        .flatten()
        .map(|e| e.unwrap().path());
    let kept = files.chain(run.drafts()).any(|p| {
        fs::read(&p).is_ok_and(|b| b.windows(4).any(|x| x == b"=1+2"))
            || read_grid(&p).is_some_and(|g| g.is_ok_and(|g| g.values().any(|v| v == "=1+2")))
    });
    assert!(back || kept, "数式がどこにも無い");
}

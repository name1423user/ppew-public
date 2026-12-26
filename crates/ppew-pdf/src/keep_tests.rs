//! データが消えないかの試験: 人の操作を種つき乱数で混ぜ、「手本」（画面の中身とディスクの中身）と突き合わせる。
//! `PPEW_FUZZ_SEEDS`（回数。既定 12）・`PPEW_FROM`（始める種）・`PPEW_KEEP_DEPTH`（全数試験の長さ）。
//!
//! 毎回確かめること:
//! - アプリがファイルを書き換えたら、読めて、画面の中身と同じ。外の版は「上書き」を選ぶまで書かない。
//! - 落ちて開き直すとディスクの中身が出る。自動保存・⌘S の後はディスク＝画面。
//! - 閉じる・終了で、聞かずに中身が消えない（書けないときは退避先に残る）。
//!
//! 後半はわざと壊す場面（書けない・差し替えられない・控えが作れない・書きかけが残る）。
//! 見ないもの: 注釈の色と太さ・本文の書き換え・署名・OCR・添付（中身の比較は注釈の種類・位置・本文と欄の値）。
//! 窓の配線（閉じる・終了）は main.rs の `open_window` を写したもの（本物は利用者の設定フォルダに書く）。

use std::path::{Path, PathBuf};
use std::process::Command;

use gpui::{Context, Window};
use ppew_pdfcore::model::Change;
use ppew_pdfcore::save::Annotation;

use crate::annotate_ui::Tool;
use crate::testkit::Win;
use crate::{PdfApp, State, autosave};

/// ppew-slides の tests/random_ops.rs と同じ xorshift。`script` がある間はその値を順に返す。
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

/// 記入欄が2つの 300×300 pt の1ページ。
fn form_pdf(first: &str) -> Vec<u8> {
    let field = |name: &str, value: &str, y: u32| {
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T ({name}) /V ({value}) /Rect [20 {y} 200 {}] /DA (/Helv 10 Tf 0 g) >>",
            y + 20
        )
    };
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R 5 0 R] >> >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Annots [4 0 R 5 0 R] >>".to_string(),
        field("a", first, 200),
        field("b", "", 100),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    let n = objs.len() + 1;
    out.extend(format!("xref\n0 {n}\n0000000000 65535 f \n").bytes());
    for o in offs {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {n} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes());
    out
}

/// 中身の指紋: (注釈, 欄の値)。
type Fp = (Vec<String>, Vec<String>);

fn annot(a: &Annotation) -> String {
    let [x0, y0, x1, y1] = a.rect;
    format!(
        "{:?} p{} {x0:.0},{y0:.0},{x1:.0},{y1:.0} {}",
        a.kind, a.page, a.contents
    )
}

fn load(path: &Path) -> Result<Fp, String> {
    let data = std::fs::read(path).map_err(|e| format!("開けない: {e}"))?;
    let limits = Default::default();
    let annots = ppew_pdfcore::save::load_annotations(&data, &limits)
        .map_err(|e| format!("注釈が読めない: {e:?}"))?;
    let form = ppew_pdfcore::form::read_form(&data, &Default::default())
        .map_err(|e| format!("欄が読めない: {e:?}"))?;
    let mut annots: Vec<_> = annots.iter().map(|e| annot(&e.value)).collect();
    annots.sort();
    Ok((annots, form.fields.into_iter().map(|f| f.value).collect()))
}

fn mem_of(win: &Win<PdfApp>) -> Fp {
    win.read(|v| {
        assert!(matches!(v.state, State::Ready(_)), "資料が開いていない");
        let live = v.annot.model.annotations.iter();
        let mut annots: Vec<_> = live
            .filter(|e| e.change != Change::Deleted)
            .map(|e| annot(&e.value))
            .collect();
        annots.sort();
        let fields = (0..v.form.progress().1.max(2)).map(|i| v.form.value(i).to_string());
        (annots, fields.collect())
    })
}

fn files_in(dir: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    entries.map(|e| e.path()).filter(|p| p.is_file()).collect()
}

fn has_bytes(bytes: &[u8]) -> bool {
    files_in(&autosave::backup_dir().unwrap())
        .iter()
        .any(|p| std::fs::read(p).is_ok_and(|b| b == bytes))
}

/// `original` 自身か、退避先（`recovered/<名前>（回復 …）`）。
fn copies(original: &Path) -> Vec<PathBuf> {
    let stem = original.file_stem().unwrap().to_string_lossy().into_owned();
    let recovered = autosave::backup_dir().unwrap().with_file_name("recovered");
    let mut all: Vec<_> = files_in(&recovered)
        .into_iter()
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(&stem))
        })
        .collect();
    all.push(original.into());
    all
}

fn kept(original: &Path, mem: &Fp) -> bool {
    copies(original).iter().any(|p| load(p).as_ref() == Ok(mem))
}

fn kept_text(original: &Path, text: &str) -> bool {
    copies(original)
        .iter()
        .any(|p| load(p).is_ok_and(|f| f.0.iter().any(|a| a.ends_with(text))))
}

/// テストごとの空のフォルダ。
fn desk(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ppew-pdf-keep-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn open(path: &Path) -> Win<PdfApp> {
    let path = path.to_path_buf();
    Win::open(
        1280.,
        800.,
        move |window: &mut Window, cx: &mut Context<PdfApp>| {
            let mut app = PdfApp::new(Some(path.clone()), cx);
            app.use_settings(path.parent().unwrap().to_path_buf(), Some(&path));
            cx.on_focus_lost(window, |app, window, cx| window.focus(&app.focus, cx))
                .detach();
            cx.on_app_quit(|app, cx| {
                app.flush_on_quit(cx);
                async {}
            })
            .detach();
            let weak = cx.weak_entity();
            window.on_window_should_close(cx, move |window, cx| {
                weak.update(cx, |app, cx| app.should_close(window, cx))
                    .unwrap_or(true)
            });
            app
        },
    )
}

/// ページの上の点（左上から pt）。
fn on_page(win: &Win<PdfApp>, x: f32, y: f32) -> gpui::Point<gpui::Pixels> {
    win.read(|v| {
        let State::Ready(view) = &v.state else {
            panic!("開けていない");
        };
        let layout = view.layout();
        let b = &layout.boxes[0];
        let off = ((v.view_px.0 - layout.width) / 2.0).max(0.0) - view.scroll.0;
        let scale = b.w / view.doc.sizes[0].0;
        v.canvas_bounds.get().unwrap().origin
            + gpui::point(
                gpui::px(off + b.x + x * scale),
                gpui::px(b.y - view.scroll.1 + y * scale),
            )
    })
}

/// 打ちかけの文字の注釈を出して打つ（欄の無い右側を2回押す）。
fn start_memo(win: &mut Win<PdfApp>, x: f32, y: f32, text: &str) {
    win.update(|v, _, cx| {
        v.annot.tool = None;
        v.annot.selected = None;
        cx.notify();
    });
    let at = on_page(win, x, y);
    win.press_at(at);
    win.cx.simulate_event(gpui::MouseDownEvent {
        position: at,
        button: gpui::MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    win.settle();
    win.cx
        .simulate_mouse_up(at, gpui::MouseButton::Left, Default::default());
    win.settle();
    win.typ(text);
    // ページを回した後は欄に当たることがある。欄への打ち込みになったら確定しておく。
    win.update(|v, _, cx| {
        if v.annot.pending.is_none() {
            v.form_commit();
            cx.notify();
        }
    });
}

fn draw_square(win: &mut Win<PdfApp>, x: f32, y: f32) {
    win.update(|v, _, cx| {
        v.annot.tool = Some(Tool::Square);
        cx.notify();
    });
    let (from, to) = (on_page(win, x, y), on_page(win, x + 40., y + 25.));
    win.drag(from, to);
    win.update(|v, _, cx| {
        v.annot.tool = None;
        cx.notify();
    });
}

fn fill(win: &mut Win<PdfApp>, field: usize, text: &str) {
    win.update(|v, _, cx| {
        let mode = v.edit_mode();
        let _ = v.form.set_text(field, mode, text);
        v.form_flush();
        cx.notify();
    });
}

struct Session {
    win: Option<Win<PdfApp>>,
    seed: u64,
    step: usize,
    dir: PathBuf,
    path: PathBuf,
    /// このアプリが最後に書いた（または開いた）ディスクの中身。`None` は消えている。
    disk: Option<Vec<u8>>,
    /// 外で書き換えられ、まだ利用者が選んでいない。
    external: bool,
    /// 開いた・保存した時点の指紋（これと画面が同じなら、捨ててよい）。
    clean: Fp,
    log: Vec<String>,
}

impl Session {
    fn win(&mut self) -> &mut Win<PdfApp> {
        self.win.as_mut().unwrap()
    }

    fn mem(&mut self) -> Fp {
        mem_of(self.win())
    }

    fn adopt(&mut self) {
        self.external = false;
        self.disk = std::fs::read(&self.path).ok();
        self.clean = self.mem();
        assert_eq!(
            load(&self.path).unwrap(),
            self.clean,
            "開いた中身がディスクと違う"
        );
    }

    fn start(&mut self, path: PathBuf) {
        self.win = None;
        self.win = Some(open(&path));
        self.path = path;
        self.adopt();
    }

    fn fresh(&mut self) {
        let path = self.dir.join(format!(
            "keep-{}-{}-{}-.pdf",
            std::process::id(),
            self.seed,
            self.step
        ));
        std::fs::write(&path, form_pdf("old")).unwrap();
        self.log.push("写しを開く".into());
        self.start(path);
    }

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

    fn new_name(&self) -> PathBuf {
        self.dir.join(format!(
            "keep-{}-{}-{}-as-.pdf",
            std::process::id(),
            self.seed,
            self.step
        ))
    }

    fn answer_path(&mut self, to: Option<PathBuf>) {
        let win = self.win();
        assert!(win.cx.did_prompt_for_new_path(), "保存先を聞かれない");
        win.cx.simulate_new_path_selection(move |_| to);
        win.cx.run_until_parked();
    }

    /// 閉じようとする。`choice`: 0 やめる、1 捨てる、2 別名保存、3 別名保存を取り消す。
    fn close(&mut self, r: &mut Rng) {
        let mem = self.mem();
        let closed_now = self.win().cx.simulate_close();
        self.win().cx.run_until_parked();
        if closed_now || self.win().cx.windows().is_empty() {
            self.log.push("閉じる→閉じた".into());
            if mem != self.clean {
                assert!(
                    load(&self.path).as_ref() == Ok(&mem),
                    "聞かずに閉じて中身が消えた"
                );
            }
            if self.external {
                assert_eq!(
                    std::fs::read(&self.path).ok(),
                    self.disk,
                    "閉じる時に外の版を上書きした"
                );
            }
            self.fresh();
            return;
        }
        self.win().settle();
        self.check_disk(false);
        if !self.win().cx.has_pending_prompt() {
            self.log.push("閉じる→閉じない（問いなし）".into());
            assert_eq!(self.mem(), mem);
            return;
        }
        match r.next(4) {
            0 => {
                self.log.push("閉じる→やめる".into());
                self.win().cx.simulate_prompt_answer(autosave::CANCEL);
                self.win().settle();
                assert_eq!(self.mem(), mem, "やめたのに中身が変わった");
            }
            1 => {
                self.log.push("閉じる→捨てる".into());
                self.win().cx.simulate_prompt_answer(autosave::DISCARD);
                self.win().cx.run_until_parked();
                assert_eq!(
                    std::fs::read(&self.path).ok(),
                    self.disk,
                    "捨てたのに書いた"
                );
                self.fresh();
            }
            n => {
                let to = (n == 2).then(|| self.new_name());
                self.log.push(format!(
                    "閉じる→別名保存{}",
                    if n == 2 { "" } else { " 取消" }
                ));
                self.win().cx.simulate_prompt_answer(autosave::SAVE_AS);
                self.win().cx.run_until_parked();
                self.answer_path(to.clone());
                match to {
                    Some(to) => {
                        assert_eq!(load(&to).unwrap(), mem, "別名保存の中身が違う");
                        assert!(self.win().cx.windows().is_empty(), "書けたのに閉じない");
                        self.fresh();
                    }
                    None => {
                        self.win().settle();
                        assert_eq!(self.mem(), mem);
                    }
                }
            }
        }
    }

    fn quit(&mut self) {
        self.win().cx.cx.update(|cx| cx.shutdown());
        self.win = None;
    }

    fn reopen(&mut self) {
        if self.path.exists() {
            let path = self.path.clone();
            self.start(path);
        } else {
            self.fresh();
        }
    }

    fn act(&mut self, kind: usize, r: &mut Rng) {
        let reading = self.win().read(|v| v.panels.reader);
        match kind {
            0 if !reading => {
                let (x, y) = (20. + r.next(8) as f32 * 25., 20. + r.next(8) as f32 * 30.);
                self.log.push(format!("四角 {x},{y}"));
                draw_square(self.win(), x, y);
            }
            1 if !reading => {
                let (x, y) = (220. + r.next(3) as f32 * 15., 20. + r.next(8) as f32 * 30.);
                let text = format!("m{}", self.step);
                self.log.push(format!("文字の注釈 {text}"));
                start_memo(self.win(), x, y, &text);
                self.win().keys("secondary-enter");
            }
            2 if !reading => {
                let (i, text) = (r.next(2), ["x", "yz", "", "old"][r.next(4)]);
                self.log.push(format!("欄 {i} に {text:?}"));
                fill(self.win(), i, text);
            }
            3 if !reading => {
                let n = r.next(8);
                self.log.push(format!("注釈 {n} を消す"));
                let win = self.win();
                win.update(|v, _, cx| {
                    let listed = v.annot.listed();
                    if !listed.is_empty() {
                        v.annot.selected = Some(listed[n % listed.len()]);
                        cx.notify();
                    }
                });
                if win.read(|v| v.annot.selected.is_some()) {
                    win.keys("delete");
                }
            }
            4 => {
                let key = if r.next(3) == 0 {
                    "secondary-shift-z"
                } else {
                    "secondary-z"
                };
                self.log.push(key.into());
                self.win().keys(key);
            }
            5 => {
                self.log.push("2秒待つ".into());
                let win = self.win();
                win.cx.executor().advance_clock(ppew_ui::files::DELAY);
                win.settle();
                self.check_disk(false);
                if !reading {
                    self.must_be_saved("自動保存");
                }
            }
            6 => {
                self.log.push("⌘S".into());
                self.win().keys("secondary-s");
                self.check_disk(false);
                if !reading {
                    self.must_be_saved("⌘S ");
                }
            }
            7 => {
                let to = (r.next(3) != 0).then(|| self.new_name());
                self.log.push(format!(
                    "別名保存{}",
                    if to.is_some() { "" } else { " 取消" }
                ));
                self.win().update(|v, w, cx| v.save_as(false, w, cx));
                let mem = self.mem();
                self.answer_path(to.clone());
                self.win().settle();
                assert_eq!(self.mem(), mem);
                if let Some(to) = to {
                    assert_eq!(load(&to).unwrap(), mem, "別名保存の中身が違う");
                    assert_eq!(std::fs::read(&self.path).ok(), self.disk, "元を書き換えた");
                    self.path = to;
                    self.adopt();
                }
            }
            8 => self.close(r),
            9 => {
                self.log.push("落ちる→開き直す".into());
                let disk = std::fs::read(&self.path).ok();
                self.win = None;
                assert_eq!(std::fs::read(&self.path).ok(), disk, "落ちる時に書いた");
                self.reopen();
            }
            10 => {
                self.log.push("アプリ終了→開き直す".into());
                let mem = self.mem();
                let reading = self.win().read(|v| v.panels.reader);
                self.quit();
                assert!(
                    mem == self.clean || kept(&self.path, &mem),
                    "終了で中身が消えた"
                );
                if self.external || reading {
                    assert_eq!(
                        std::fs::read(&self.path).ok(),
                        self.disk,
                        "終了で外の版・閲覧中の元を上書き"
                    );
                } else {
                    assert_eq!(
                        load(&self.path).as_ref(),
                        Ok(&mem),
                        "終了で書けるのに書かない"
                    );
                }
                self.reopen();
            }
            11 if !self.external => {
                // 外での書き換え（または削除）。見張りが気づく前に次の操作が来ることもある。
                let delete = r.next(3) == 0;
                self.log
                    .push(format!("外で{}", if delete { "削除" } else { "書き換え" }));
                if delete {
                    std::fs::remove_file(&self.path).unwrap();
                } else {
                    // 毎回違う中身にする（同じ中身だと、書いたかを見分けられない）。
                    let theirs = format!("another app wrote this {}", self.step);
                    std::fs::write(&self.path, form_pdf(&theirs)).unwrap();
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
            12 if !reading && self.path.exists() => {
                self.log.push("読み直す".into());
                let mem = self.mem();
                let clean = self.clean.clone();
                self.win().update(|v, w, cx| v.reload(w, cx));
                if !self.win().cx.has_pending_prompt() {
                    assert_eq!(mem, clean, "未保存の変更を聞かずに読み直した");
                    self.adopt();
                    return;
                }
                match r.next(3) {
                    0 => {
                        self.log.push("→やめる".into());
                        self.win().cx.simulate_prompt_answer(autosave::CANCEL);
                        self.win().settle();
                        assert_eq!(self.mem(), mem);
                    }
                    1 => {
                        self.log.push("→捨てる".into());
                        self.win()
                            .cx
                            .simulate_prompt_answer(autosave::DISCARD_RELOAD);
                        self.win().settle();
                        self.adopt();
                    }
                    _ => {
                        let to = self.new_name();
                        self.log.push("→別名保存".into());
                        self.win().cx.simulate_prompt_answer(autosave::SAVE_AS);
                        self.win().cx.run_until_parked();
                        self.answer_path(Some(to.clone()));
                        self.win().settle();
                        let now = self.mem();
                        assert!(
                            mem.0.iter().all(|a| now.0.contains(a)),
                            "読み直し前の別名保存で注釈が消えた"
                        );
                        assert_eq!(load(&to).unwrap(), now, "読み直し前の別名保存が違う");
                        self.path = to;
                        self.adopt();
                    }
                }
            }
            13 if self.external && self.path.exists() => {
                self.log.push("このまま上書き".into());
                let theirs = self.disk.clone().unwrap();
                let win = self.win();
                win.cx.executor().advance_clock(ppew_ui::files::POLL);
                win.settle();
                win.update(|v, w, cx| v.overwrite(w, cx));
                self.check_disk(true);
                if !self.external {
                    assert!(has_bytes(&theirs), "外の版の控えが無い");
                } else {
                    assert!(reading, "上書きを選んだのに書かれない");
                }
            }
            14 => {
                self.log.push("閲覧モードの切り替え".into());
                self.win().update(|v, _, cx| v.toggle_reader(cx));
            }
            15 if !reading => {
                // 打ちかけ（未確定）の本文は、閉じる・終了・⌘S で失われない。
                let y = 20. + r.next(8) as f32 * 30.;
                let text = format!("p{}", self.step);
                self.log.push(format!("打ちかけ {text}"));
                start_memo(self.win(), 250., y, &text);
                if self.win().read(|v| v.annot.pending.is_none()) {
                    return;
                }
                match r.next(3) {
                    0 => {
                        self.log.push("→終了".into());
                        self.quit();
                        assert!(kept_text(&self.path, &text), "終了で打ちかけの本文が消えた");
                        self.reopen();
                    }
                    1 => {
                        self.log.push("→⌘S".into());
                        // 入力中の ⌘S は通さない作り。本文が入力欄に残ることを確かめてから確定する。
                        self.win().keys("secondary-s");
                        self.check_disk(false);
                        assert!(
                            self.win().read(|v| v.annot.pending.is_some()),
                            "⌘S で打ちかけが消えた"
                        );
                        self.win().keys("secondary-enter");
                    }
                    _ => {
                        self.log.push("→閉じる".into());
                        let closed = self.win().cx.simulate_close();
                        self.win().cx.run_until_parked();
                        if closed || self.win().cx.windows().is_empty() {
                            assert!(
                                kept_text(&self.path, &text),
                                "聞かずに閉じて打ちかけが消えた"
                            );
                            self.fresh();
                        } else {
                            if self.win().cx.has_pending_prompt() {
                                self.win().cx.simulate_prompt_answer(autosave::CANCEL);
                            }
                            self.win().settle();
                            let mem = self.mem();
                            assert!(
                                mem.0.iter().any(|a| a.ends_with(&text))
                                    || self.win().read(|v| v.annot.pending.is_some()),
                                "閉じるのをやめたら本文が消えた"
                            );
                        }
                    }
                }
            }
            16 if !reading => {
                // ページの操作はファイルを直接書き換える（未保存があれば断る）。
                self.log.push("ページを回す".into());
                let win = self.win();
                win.press("tab-page");
                win.press("page-card-0");
                win.press("sel-right");
                win.press("tab-annot");
            }
            _ => {}
        }
    }
}

fn env(name: &str, default: u64) -> u64 {
    let v = std::env::var(name).ok().and_then(|v| v.parse().ok());
    v.unwrap_or(default)
}

/// `count` 個の仕事を並べて回し、落ちたものの理由と操作の並びを番号順に返して落ちる。
fn run_all(name: &str, count: u64, job: impl Fn(u64, &mut Session) + Sync) {
    let dir = desk(name);
    let next = std::sync::atomic::AtomicU64::new(0);
    let failures = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= count {
                        break;
                    }
                    // 設定のフォルダ（最近使った一覧）は仕事ごとに分ける。
                    let dir = dir.join(i.to_string());
                    std::fs::create_dir_all(&dir).unwrap();
                    let mut s = Session {
                        win: None,
                        seed: i,
                        step: 0,
                        dir: dir.clone(),
                        path: PathBuf::new(),
                        disk: None,
                        external: false,
                        clean: Default::default(),
                        log: Vec::new(),
                    };
                    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        job(i, &mut s);
                    }));
                    match done {
                        Ok(()) => {
                            s.win = None;
                            let _ = std::fs::remove_dir_all(&dir);
                        }
                        Err(e) => {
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
                }
            });
        }
    });
    let mut failures = failures.into_inner().unwrap();
    failures.sort();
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
    let (from, count) = (env("PPEW_FROM", 0), env("PPEW_FUZZ_SEEDS", 12));
    run_all("random", count, |i, s| {
        s.seed = from + i;
        let mut r = Rng(s.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1, Vec::new());
        s.fresh();
        for step in 1..=40 {
            s.step = step;
            let kind = r.next(17);
            s.act(kind, &mut r);
            s.check_disk(false);
        }
    });
}

/// 全数試験の操作: (`act` の番号, 中の選び方)。既定は先の6個（`PPEW_KEEP_OPS` で増やす）。
const SHORT: [(usize, &[usize]); 11] = [
    (0, &[1, 1]),  // 四角
    (5, &[]),      // 2秒待つ
    (6, &[]),      // ⌘S
    (8, &[0]),     // 閉じる→やめる
    (10, &[]),     // 終了→開き直す
    (9, &[]),      // 落ちる→開き直す
    (11, &[1, 1]), // 外で書き換え
    (2, &[0, 0]),  // 欄に記入
    (7, &[1]),     // 別名保存
    (4, &[1]),     // 元に戻す
    (15, &[0, 0]), // 打ちかけ→終了
];

/// 長さ N（`PPEW_KEEP_DEPTH`。既定 3）の並びを全通り。短い並びは長い並びの頭として全部通る。
#[test]
fn keep_all_short_sequences() {
    let depth = env("PPEW_KEEP_DEPTH", 3) as u32;
    let ops = env("PPEW_KEEP_OPS", 6).clamp(1, SHORT.len() as u64);
    let sequences = ops.pow(depth);
    eprintln!("全数: 長さ {depth}、操作 {ops}、{sequences} 通り");
    run_all("short", sequences, |i, s| {
        s.fresh();
        let mut rest = i;
        for step in 1..=depth as usize {
            let (kind, script) = SHORT[(rest % ops) as usize];
            rest /= ops;
            s.step = step;
            let mut r = Rng(1, script.to_vec());
            s.act(kind, &mut r);
            s.check_disk(false);
        }
    });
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

fn prepared(name: &str, file: &str) -> (Win<PdfApp>, PathBuf, Vec<u8>) {
    let dir = desk(name);
    let path = dir.join(file);
    let bytes = form_pdf("old");
    std::fs::write(&path, &bytes).unwrap();
    (open(&path), path, bytes)
}

/// 書けない状態: ⌘S しても元は無傷、閉じようとすれば聞く。
fn asks_when_blocked(win: &mut Win<PdfApp>, path: &Path, original: &[u8]) -> Fp {
    fill(win, 0, "keep");
    let mem = mem_of(win);
    win.keys("secondary-s");
    assert_eq!(mem_of(win), mem);
    assert!(!win.cx.simulate_close(), "書けないのに聞かずに閉じる");
    win.settle();
    assert!(win.cx.has_pending_prompt(), "閉じる前に聞かない");
    win.cx.simulate_prompt_answer(autosave::CANCEL);
    win.settle();
    assert!(
        std::fs::read(path).is_ok_and(|b| b == original) || has_bytes(original),
        "元の中身がどこにも無い"
    );
    mem
}

fn survives_blocked_write(mut win: Win<PdfApp>, path: &Path, original: &[u8]) {
    let mem = asks_when_blocked(&mut win, path, original);
    win.cx.cx.update(|cx| cx.shutdown());
    drop(win);
    assert!(kept(path, &mem), "終了で編集が消えた");
}

#[test]
fn keep_when_the_file_cannot_be_replaced() {
    let (win, path, bytes) = prepared("locked", "keep-locked-.pdf");
    let Some(_lock) = Immutable::set(&path) else {
        return;
    };
    survives_blocked_write(win, &path, &bytes);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    let left = files_in(path.parent().unwrap());
    assert!(
        !left
            .iter()
            .any(|p| p.extension().is_some_and(|e| e == "tmp")),
        "一時ファイルが残った: {left:?}"
    );
}

#[test]
fn keep_when_the_temp_file_cannot_be_made() {
    let (win, path, bytes) = prepared("nodir", "keep-nodir-.pdf");
    let Some(_lock) = Immutable::set(path.parent().unwrap()) else {
        return;
    };
    survives_blocked_write(win, &path, &bytes);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn keep_when_the_file_becomes_a_folder() {
    let (mut win, path, _) = prepared("folder", "keep-folder-.pdf");
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir_all(&path).unwrap();
    fill(&mut win, 0, "keep");
    let mem = mem_of(&win);
    // 開いた時の控えはまだ無いので、画面の中身が残ることだけを確かめる。1回目は帯を出すだけのことがある。
    assert!(!win.cx.simulate_close(), "書けないのに聞かずに閉じる");
    win.settle();
    if win.cx.has_pending_prompt() {
        win.cx.simulate_prompt_answer(autosave::CANCEL);
        win.settle();
    }
    win.cx.cx.update(|cx| cx.shutdown());
    drop(win);
    assert!(kept(&path, &mem), "終了で編集が消えた");
}

#[test]
fn keep_when_the_backup_cannot_be_made() {
    // 控えのフォルダはプロセスに1つなので、子プロセスで壊す（フォルダの場所にファイルを置く）。
    const CHILD: &str = "PPEW_KEEP_NO_BACKUP";
    if std::env::var_os(CHILD).is_none() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "keep_tests::keep_when_the_backup_cannot_be_made"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && log.contains("1 passed"), "{log}");
        return;
    }
    let (win, path, bytes) = prepared("nobackup", "keep-nobackup-.pdf");
    let dir = autosave::backup_dir().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::write(&dir, b"").unwrap();
    survives_blocked_write(win, &path, &bytes);
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "控えなしで上書きした");
}

/// 保存の裏の仕事を何個か進めた所で落としても、ファイルは前か後のどちらかの中身で開ける。
#[test]
fn keep_a_crash_at_any_stage_of_saving() {
    let (mut saw_old, mut saw_new) = (false, false);
    for ticks in 0..12 {
        let (mut win, path, _) = prepared(&format!("stage{ticks}"), "keep-stage-.pdf");
        let old = load(&path).unwrap();
        fill(&mut win, 0, "keep");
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
    let (win, path, bytes) = prepared("leftover", "keep-leftover-.pdf");
    drop(win);
    let half = &bytes[..bytes.len() / 2];
    let dir = path.parent().unwrap();
    std::fs::write(
        dir.join(".keep-leftover-.pdf.ppew-0000000000000000.tmp"),
        half,
    )
    .unwrap();
    let backups = autosave::backup_dir().unwrap();
    std::fs::create_dir_all(&backups).unwrap();
    std::fs::write(backups.join(".keep-leftover-.partial"), half).unwrap();
    let mut win = open(&path);
    assert_eq!(mem_of(&win), load(&path).unwrap());
    fill(&mut win, 0, "keep");
    let mem = mem_of(&win);
    win.keys("secondary-s");
    assert_eq!(load(&path).unwrap(), mem);
    assert!(has_bytes(&bytes), "書く前の控えが無い");
}

/// ppew-slides の同じ名前の試験と同じ穴（退避先の一時ファイルの名前が 255 バイトを超える）。
#[test]
fn keep_when_the_name_is_long() {
    let file = format!("{}.pdf", "n".repeat(215));
    let (mut win, path, _) = prepared("long", &file);
    fill(&mut win, 0, "keep");
    let mem = mem_of(&win);
    win.cx.cx.update(|cx| cx.shutdown());
    drop(win);
    assert!(kept(&path, &mem), "終了で編集が消えた");
}

/// 「読み直す」は `PdfApp` を作り直して `settings_dir` を失うので、その後の退避は
/// 「最近使ったファイル」に載らず、次の起動で見つからない。
#[test]
fn keep_recovery_is_listed_after_reload() {
    let (mut win, path, _) = prepared("reload-list", "keep-reload-list-.pdf");
    win.update(|v, w, cx| v.reload(w, cx));
    fill(&mut win, 0, "keep");
    let Some(_lock) = Immutable::set(&path) else {
        return;
    };
    win.cx.cx.update(|cx| cx.shutdown());
    drop(win);
    let recent = crate::settings::recent(path.parent().unwrap());
    assert!(
        recent.iter().any(|p| p.to_string_lossy().contains("回復")),
        "退避したファイルが一覧に無い: {recent:?}"
    );
}

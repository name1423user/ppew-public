//! スライドショーの動画・音声の再生（M10、D-033）。
//!
//! - 状態の遷移（`next`）は AVFoundation に触れない純粋な関数。`Session` がスライドごとの項目を持ち、
//!   クリック・R・スライドを離れる・再生の終わり・失敗を状態機械に渡す。
//! - 再生器は `media_backend::Player`（macOS だけ AVPlayer。ほかの OS は作れない＝常に「再生できません」）。
//! - 再生器に渡すのはローカルの一時ファイルのパスだけ。外部を指す Media・部品が無い Media は項目にしない（AC-045）。
//!   埋め込みは Package から上限つきで読み、専用の一時ディレクトリに書く。`Session` を捨てると消える。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ppew_core::layout::{MEDIA_UNPLAYABLE_AUDIO, MEDIA_UNPLAYABLE_VIDEO};
use ppew_core::model::{MediaKind, Rect, Shape, ShapeKind, Slide};
use ppew_core::package::Package;

use crate::media_backend::{self, Health, Player};

/// 1つの動画・音声の再生の状態。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Stopped,
    Playing,
    Paused,
    /// 読めない・非対応・この OS では再生しない。ポスターの上に文言を出す。
    Unplayable,
}

/// 状態機械への入力。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// クリック（再生 ⇄ 一時停止）。
    Toggle,
    /// R: 先頭に戻して再生する。
    Restart,
    /// スライドを離れた。
    Leave,
    /// 最後まで再生した。
    Ended,
    /// 再生器が失敗した（または作れなかった）。
    Fail,
}

/// 再生器にしてほしいこと。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Play,
    Pause,
    /// 先頭に戻して再生する。
    Rewind,
    /// 止めて破棄する。
    Stop,
}

/// 状態の遷移。`Unplayable` はどの入力でも変わらない（動かすものが無い）。
pub fn next(state: State, event: Event) -> (State, Action) {
    use {Action as A, Event as E, State as S};
    match (state, event) {
        (S::Unplayable, _) => (S::Unplayable, A::None),
        (_, E::Fail) => (S::Unplayable, A::Stop),
        (S::Stopped | S::Paused, E::Toggle) => (S::Playing, A::Play),
        (S::Playing, E::Toggle) => (S::Paused, A::Pause),
        (_, E::Restart) => (S::Playing, A::Rewind),
        (S::Stopped, E::Leave | E::Ended) => (S::Stopped, A::None),
        (_, E::Leave) => (S::Stopped, A::Stop),
        (_, E::Ended) => (S::Stopped, A::Stop),
    }
}

/// ポスターの上に出す文言（`Unplayable` のときだけ）。
pub fn message(kind: MediaKind, state: State) -> Option<&'static str> {
    (state == State::Unplayable).then_some(match kind {
        MediaKind::Video => MEDIA_UNPLAYABLE_VIDEO,
        _ => MEDIA_UNPLAYABLE_AUDIO,
    })
}

/// 止まっている動画・音声の枠に出すヒント。
pub const HINT_PLAY: &str = "クリックで再生";
/// 一時停止中の枠に出す印。
pub const HINT_PAUSED: &str = "一時停止中（クリックで再開）";

/// 枠に出す文言（再生できないときの文言、止まっている・一時停止のときのヒント。再生中は無し）。
pub fn caption(kind: MediaKind, state: State) -> Option<&'static str> {
    match state {
        State::Stopped => Some(HINT_PLAY),
        State::Paused => Some(HINT_PAUSED),
        State::Playing => None,
        State::Unplayable => message(kind, state),
    }
}

/// 埋め込みの動画・音声を一時ファイルに出すときの上限（これを超える部品は再生しない）。
pub const MAX_MEDIA_BYTES: u64 = 512 * 1024 * 1024;

/// 動画か（音声は映像面を持たない）。
fn is_video(kind: MediaKind) -> bool {
    kind == MediaKind::Video
}

/// 部品の大きさが上限以内か（ちょうど上限は通す。大きさが分からなければ通さない）。
fn within_limit(size: Option<u64>) -> bool {
    size.is_some_and(|s| s <= MAX_MEDIA_BYTES)
}

/// スライドの上の1つの動画・音声。
pub struct Item {
    pub rect: Rect,
    pub kind: MediaKind,
    pub state: State,
    part: String,
    player: Option<Player>,
}

impl Item {
    pub fn player_mut(&mut self) -> Option<&mut Player> {
        // mutants: untested — 再生器（AVPlayer）が作れる環境でしか Some にならない。手動確認待ち
        self.player.as_mut()
    }

    fn apply(&mut self, event: Event) {
        let (state, action) = next(self.state, event);
        self.state = state;
        match action {
            Action::None => {}
            Action::Play => {
                if let Some(p) = &self.player {
                    p.play();
                }
            }
            Action::Pause => {
                if let Some(p) = &self.player {
                    p.pause();
                }
            }
            Action::Rewind => {
                if let Some(p) = &self.player {
                    p.rewind();
                }
            }
            Action::Stop => self.player = None,
        }
    }
}

/// スライドショー1回ぶんの再生の管理。
pub struct Session {
    package: Option<Arc<Package>>,
    dir: Option<PathBuf>,
    slide: Option<usize>,
    items: Vec<Item>,
    /// 最後に操作した項目（R の対象）。
    active: Option<usize>,
    files: u32,
}

impl Session {
    pub fn new(package: Option<Arc<Package>>) -> Self {
        Self {
            package,
            dir: None,
            slide: None,
            items: Vec::new(),
            active: None,
            files: 0,
        }
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn items_mut(&mut self) -> &mut [Item] {
        // mutants: untested — 描画のコールバックだけが使う（再生器が要る）。手動確認待ち
        &mut self.items
    }

    /// スライド `index` が出た。前のスライドの再生は止めて破棄する。同じスライドなら何もしない。
    pub fn enter(&mut self, index: usize, slide: &Slide) {
        if self.slide == Some(index) {
            return;
        }
        self.leave();
        self.slide = Some(index);
        collect(&slide.shapes, &mut self.items);
        // この OS に再生器が無ければ、出た時点から「再生できません」にする。
        if !media_backend::AVAILABLE {
            for it in &mut self.items {
                it.apply(Event::Fail);
            }
        }
    }

    /// スライドを離れた（または発表が終わった）。
    pub fn leave(&mut self) {
        for it in &mut self.items {
            it.apply(Event::Leave);
        }
        self.items.clear();
        self.active = None;
        self.slide = None;
    }

    /// クリック位置（スライドの EMU）に動画・音声があれば切り替えて `true`。無ければ `false`（次へ進む）。
    pub fn click(&mut self, x: f64, y: f64) -> bool {
        let Some(i) = self.items.iter().rposition(|it| contains(it.rect, x, y)) else {
            return false;
        };
        self.toggle(i);
        true
    }

    /// キー（k）: 最後に操作した項目（無ければ先頭）の再生 ⇄ 一時停止。動画・音声が無ければ `false`。
    pub fn toggle_active(&mut self) -> bool {
        let Some(i) = self
            .active
            .or_else(|| (!self.items.is_empty()).then_some(0))
        else {
            return false;
        };
        self.toggle(i);
        true
    }

    fn toggle(&mut self, i: usize) {
        self.active = Some(i);
        // 一時停止中でない・止まっているなら、初めて再生するときに再生器を作る。
        if self.items[i].player.is_none()
            && matches!(self.items[i].state, State::Stopped)
            && !self.open(i)
        {
            self.items[i].apply(Event::Fail);
            return;
        }
        self.items[i].apply(Event::Toggle);
    }

    /// R: 最後に操作した項目を先頭に戻して再生する。
    pub fn restart(&mut self) {
        let Some(i) = self.active else {
            return;
        };
        // mutants: untested — `||` は再生器が既にある状態（AVPlayer）でしか区別できない。手動確認待ち
        if self.items[i].player.is_none() && !self.open(i) {
            self.items[i].apply(Event::Fail);
            return;
        }
        self.items[i].apply(Event::Restart);
    }

    /// 再生器の様子を見て、終わり・失敗を状態に反映する。再生中のものがあれば `true`（描き直しが要る）。
    pub fn poll(&mut self) -> bool {
        let mut busy = false;
        for it in &mut self.items {
            let health = it.player.as_ref().map(Player::health);
            match health {
                // mutants: untested — 失敗の腕は再生器（AVPlayer）の状態が要る。手動確認待ち
                Some(Health::Failed) => it.apply(Event::Fail),
                // mutants: untested — 終わりの腕も同じ。手動確認待ち
                Some(Health::Ended) => it.apply(Event::Ended),
                _ => {}
            }
            busy |= it.state == State::Playing;
        }
        busy
    }

    /// 項目 `i` の部品を一時ファイルに出して再生器を作る。できなければ `false`。
    fn open(&mut self, i: usize) -> bool {
        // mutants: untested — AVPlayer（実機の主スレッドが要る）。一時ファイルへの書き出しは `stage_file` でテスト済み。手動確認待ち
        let Some(path) = self.stage_file(i) else {
            return false;
        };
        let video = is_video(self.items[i].kind);
        self.items[i].player = Player::open(&path, video);
        self.items[i].player.is_some()
    }

    /// 項目 `i` の部品を、上限を確かめて一時ディレクトリに書く。
    fn stage_file(&mut self, i: usize) -> Option<PathBuf> {
        let pkg = self.package.clone()?;
        let part = self.items[i].part.clone();
        if !within_limit(pkg.part_size(&part)) {
            return None;
        }
        let ext = extension(&part)?;
        let bytes = pkg.read_part(&part).ok()?;
        let dir = self.dir()?;
        self.files += 1;
        let path = dir.join(format!("{}.{ext}", self.files));
        ppew_ui::files::write_scratch(&path, &bytes).ok()?;
        Some(path)
    }

    fn dir(&mut self) -> Option<PathBuf> {
        if self.dir.is_none() {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let d =
                std::env::temp_dir().join(format!("ppew-slideshow-{}-{nanos}", std::process::id()));
            sweep_stale(&std::env::temp_dir(), STALE_AFTER);
            create_private_dir(&d).ok()?;
            self.dir = Some(d);
        }
        self.dir.clone()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.leave();
        if let Some(d) = &self.dir {
            let _ = ppew_ui::files::remove_dir_all(d);
        }
    }
}

const STALE_AFTER: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

/// 自分だけが読み書きできる一時ディレクトリを作る（unix は 0700）。
fn create_private_dir(d: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    let b = {
        let mut b = std::fs::DirBuilder::new();
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        b
    };
    #[cfg(not(unix))]
    let b = std::fs::DirBuilder::new();
    b.create(d)
}

/// クラッシュで残った `ppew-slideshow-*` を、`age` より古ければ消す。
/// シンボリックリンクと自分の pid のものは触らない。
fn sweep_stale(base: &Path, age: std::time::Duration) {
    let Ok(rd) = std::fs::read_dir(base) else {
        return;
    };
    let own = format!("ppew-slideshow-{}-", std::process::id());
    for e in rd.flatten() {
        let name = e.file_name();
        let Some(name) = name.to_str() else { continue };
        if !name.starts_with("ppew-slideshow-") || name.starts_with(&own) {
            continue;
        }
        let Ok(m) = std::fs::symlink_metadata(e.path()) else {
            continue;
        };
        let old = m
            .modified()
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|el| el >= age);
        if m.is_dir() && old {
            let _ = ppew_ui::files::remove_dir_all(e.path());
        }
    }
}

/// 再生してよい拡張子（小文字に直して一致したものだけ）。`.m3u8` など別の URL を取りに行く形式は通さない（AC-045）。
const ALLOWED_EXT: [&str; 8] = ["mp4", "m4v", "mov", "mp3", "m4a", "wav", "aac", "aif"];

/// 部品名の拡張子。許可リストに無い・無いときは `None`（再生不可）。
fn extension(part: &str) -> Option<&'static str> {
    let ext = part.rsplit_once('.')?.1.to_ascii_lowercase();
    ALLOWED_EXT.into_iter().find(|e| *e == ext)
}

fn contains(r: Rect, x: f64, y: f64) -> bool {
    let (rx, ry) = (r.x.0 as f64, r.y.0 as f64);
    x >= rx && y >= ry && x <= rx + r.width.0 as f64 && y <= ry + r.height.0 as f64
}

// shortcut: グループの中の動画・音声は扱わない（トップレベルの図形だけ）。必要になったら子を辿る。
fn collect(shapes: &[Shape], out: &mut Vec<Item>) {
    for s in shapes {
        let ShapeKind::Picture(p) = &s.kind else {
            continue;
        };
        let Some(m) = &p.media else {
            continue;
        };
        // 外部を指すものは再生器に届かせない（ポスターと外部の文言のまま）。
        if m.external {
            continue;
        }
        // 部品が無い・壊れたものは、最初から「再生できません」にする。
        let state = if m.part.is_some() {
            State::Stopped
        } else {
            State::Unplayable
        };
        out.push(Item {
            rect: s.transform.rect,
            kind: m.kind,
            state,
            part: m.part.clone().unwrap_or_default(),
            player: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::model::{Emu, Image, Media, Picture, SourceRef, Transform};

    #[test]
    fn is_video_only_for_video() {
        assert!(is_video(MediaKind::Video));
        assert!(!is_video(MediaKind::Audio));
    }

    #[test]
    fn sweep_stale_removes_only_old_own_named_dirs() {
        let base = std::env::temp_dir().join(format!("ppew-sweep-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let old = base.join("ppew-slideshow-1-1");
        let other = base.join("other-dir");
        std::fs::create_dir(&old).unwrap();
        std::fs::write(old.join("1.mp4"), b"x").unwrap();
        std::fs::create_dir(&other).unwrap();
        // 年齢 0 なら作ったばかりでも古い扱い。別名は残る。
        sweep_stale(&base, std::time::Duration::ZERO);
        assert!(!old.exists());
        assert!(other.exists());
        // 新しいもの（年齢の下限が大きい）は残る。
        let fresh = base.join("ppew-slideshow-2-2");
        std::fs::create_dir(&fresh).unwrap();
        sweep_stale(&base, STALE_AFTER);
        assert!(fresh.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn media_playback_transitions() {
        use {Action as A, Event as E, State as S};
        let cases = [
            (S::Stopped, E::Toggle, S::Playing, A::Play),
            (S::Playing, E::Toggle, S::Paused, A::Pause),
            (S::Paused, E::Toggle, S::Playing, A::Play),
            (S::Stopped, E::Restart, S::Playing, A::Rewind),
            (S::Playing, E::Restart, S::Playing, A::Rewind),
            (S::Paused, E::Restart, S::Playing, A::Rewind),
            (S::Playing, E::Leave, S::Stopped, A::Stop),
            (S::Paused, E::Leave, S::Stopped, A::Stop),
            (S::Stopped, E::Leave, S::Stopped, A::None),
            (S::Playing, E::Ended, S::Stopped, A::Stop),
            (S::Stopped, E::Ended, S::Stopped, A::None),
            (S::Playing, E::Fail, S::Unplayable, A::Stop),
            (S::Stopped, E::Fail, S::Unplayable, A::Stop),
        ];
        for (s, e, ns, na) in cases {
            assert_eq!(next(s, e), (ns, na), "{s:?} {e:?}");
        }
        for e in [E::Toggle, E::Restart, E::Leave, E::Ended, E::Fail] {
            assert_eq!(next(S::Unplayable, e), (S::Unplayable, A::None));
        }
    }

    #[test]
    fn media_playback_message() {
        assert_eq!(
            message(MediaKind::Video, State::Unplayable),
            Some(MEDIA_UNPLAYABLE_VIDEO)
        );
        assert_eq!(
            message(MediaKind::Audio, State::Unplayable),
            Some(MEDIA_UNPLAYABLE_AUDIO)
        );
        assert_eq!(message(MediaKind::Video, State::Playing), None);
    }

    #[test]
    fn caption_per_state() {
        let k = MediaKind::Video;
        assert_eq!(caption(k, State::Stopped), Some(HINT_PLAY));
        assert_eq!(caption(k, State::Paused), Some(HINT_PAUSED));
        assert_eq!(caption(k, State::Playing), None);
        assert_eq!(caption(k, State::Unplayable), Some(MEDIA_UNPLAYABLE_VIDEO));
        assert_eq!(
            caption(MediaKind::Audio, State::Unplayable),
            Some(MEDIA_UNPLAYABLE_AUDIO)
        );
    }

    #[test]
    fn collect_marks_partless_unplayable_and_skips_external() {
        let m = |external, part| media(external, part, MediaKind::Video);
        let mut out = Vec::new();
        collect(
            &[
                pic(0, Some(m(false, Some("/a.mp4")))),
                pic(1, Some(m(false, None))),
                pic(2, Some(m(true, None))),
            ],
            &mut out,
        );
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].state, State::Stopped);
        assert_eq!(out[1].state, State::Unplayable);
    }

    #[test]
    fn toggle_active_needs_an_item() {
        let mut s = with_items(None, vec![]);
        assert!(!s.toggle_active());
        let mut s = with_items(None, vec![item(State::Unplayable, "")]);
        assert!(s.toggle_active());
        assert_eq!(s.active, Some(0));
    }

    #[test]
    fn media_playback_extension() {
        assert_eq!(extension("/ppt/media/media1.mp4"), Some("mp4"));
        assert_eq!(extension("/ppt/media/x.MP4"), Some("mp4"));
        for e in ALLOWED_EXT {
            assert_eq!(extension(&format!("/a/b.{e}")), Some(e));
        }
        assert_eq!(extension("/a/x.m3u8"), None);
        assert_eq!(extension("/a/noext"), None);
        assert_eq!(extension("/a/b.abcdefgh"), None);
        assert_eq!(extension("/a/b.mp4x"), None);
        assert_eq!(extension("/a/x.m/../y"), None);
    }

    fn pic(x: i64, media: Option<Media>) -> Shape {
        Shape {
            id: 1,
            name: String::new(),
            transform: Transform {
                rect: Rect {
                    x: Emu(x),
                    y: Emu(0),
                    width: Emu(100),
                    height: Emu(100),
                },
                ..Transform::default()
            },
            kind: ShapeKind::Picture(Picture {
                shown: None,
                line: None,
                descr: String::new(),
                image: Image {
                    part: String::new(),
                    data: Arc::from(&b""[..]),
                },
                crop: [0; 4],
                shadow: None,
                media,
            }),
            source: SourceRef::default(),
            inherited: false,
            hyperlink: None,
            placeholder: None,
        }
    }

    fn media(external: bool, part: Option<&str>, kind: MediaKind) -> Media {
        Media {
            kind,
            part: part.map(str::to_owned),
            external,
        }
    }

    fn slide() -> Slide {
        Slide {
            shapes: vec![
                pic(
                    0,
                    Some(media(false, Some("/ppt/media/a.mp4"), MediaKind::Video)),
                ),
                pic(200, Some(media(true, None, MediaKind::Video))),
                pic(400, Some(media(false, None, MediaKind::Audio))),
                pic(600, None),
                pic(
                    800,
                    Some(media(false, Some("/ppt/media/b.mp3"), MediaKind::Audio)),
                ),
            ],
            ..Slide::default()
        }
    }

    #[test]
    fn media_playback_session_collects_non_external() {
        let mut s = Session::new(None);
        s.enter(0, &slide());
        let kinds: Vec<_> = s.items().iter().map(|i| (i.rect.x.0, i.kind)).collect();
        assert_eq!(
            kinds,
            [
                (0, MediaKind::Video),
                (400, MediaKind::Audio),
                (800, MediaKind::Audio)
            ]
        );
        // 同じスライドへの enter は作り直さない（状態を保つ）。
        s.items[0].state = State::Paused;
        s.enter(0, &slide());
        assert_eq!(s.items()[0].state, State::Paused);
        // 離れたら空。
        s.leave();
        assert!(s.items().is_empty());
    }

    #[test]
    fn media_playback_click_hit_and_unplayable() {
        let mut s = Session::new(None);
        s.enter(0, &slide());
        let unavailable = !media_backend::AVAILABLE;
        assert_eq!(
            s.items().iter().all(|i| i.state == State::Unplayable),
            unavailable
        );
        // 枠の外は進む操作に回す。枠の上は消費する。
        assert!(!s.click(300.0, 50.0));
        assert!(s.click(50.0, 50.0));
        // 一時ファイルを作る部品が無い（Package なし）ので、再生器が作れず「再生できません」。
        assert_eq!(s.items()[0].state, State::Unplayable);
        // 部品の無い項目は最初から「再生できません」。
        assert_eq!(s.items()[1].state, State::Unplayable);
        assert_eq!(
            s.items()[2].state,
            if unavailable {
                State::Unplayable
            } else {
                State::Stopped
            }
        );
        // 枠の境界を含む。
        assert!(s.click(100.0, 100.0));
        assert!(!s.click(101.0, 50.0));
        // 次のスライドに移ると作り直す。
        s.enter(1, &Slide::default());
        assert!(s.items().is_empty());
        assert!(!s.poll());
    }

    #[test]
    fn media_playback_restart_without_target_is_noop() {
        let mut s = Session::new(None);
        s.enter(0, &slide());
        s.restart();
        assert!(s.items().iter().all(|i| i.state != State::Playing));
    }

    fn media_pkg() -> (Arc<Package>, String) {
        use ppew_core::package::{Limits, open_package_bytes};
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/media_embedded.pptx");
        let pkg = open_package_bytes(std::fs::read(path).unwrap(), &Limits::default()).unwrap();
        let part = pkg
            .part_names()
            .find(|n| n.starts_with("/ppt/media/") && !n.ends_with(".png") && !n.ends_with(".jpeg"))
            .unwrap()
            .to_owned();
        (Arc::new(pkg), part)
    }

    fn item(state: State, part: &str) -> Item {
        Item {
            rect: Rect {
                x: Emu(0),
                y: Emu(0),
                width: Emu(100),
                height: Emu(100),
            },
            kind: MediaKind::Video,
            state,
            part: part.into(),
            player: None,
        }
    }

    fn with_items(pkg: Option<Arc<Package>>, items: Vec<Item>) -> Session {
        let mut s = Session::new(pkg);
        s.items = items;
        s
    }

    #[test]
    fn media_playback_limits() {
        assert_eq!(MAX_MEDIA_BYTES, 536_870_912);
        assert_eq!(STALE_AFTER.as_secs(), 24 * 3600);
        assert!(within_limit(Some(0)));
        assert!(within_limit(Some(MAX_MEDIA_BYTES)));
        assert!(!within_limit(Some(MAX_MEDIA_BYTES + 1)));
        assert!(!within_limit(None));
    }

    #[test]
    fn media_playback_stage_file_writes_numbered_private_files() {
        let (pkg, part) = media_pkg();
        let size = pkg.part_size(&part).unwrap();
        let mut s = with_items(
            Some(pkg),
            vec![
                item(State::Stopped, &part),
                item(State::Stopped, "/missing.mp4"),
            ],
        );
        let p1 = s.stage_file(0).unwrap();
        let p2 = s.stage_file(0).unwrap();
        let ext = extension(&part).unwrap();
        assert_eq!(
            p1.file_name().unwrap().to_str().unwrap(),
            format!("1.{ext}")
        );
        assert_eq!(
            p2.file_name().unwrap().to_str().unwrap(),
            format!("2.{ext}")
        );
        assert_eq!(std::fs::metadata(&p1).unwrap().len(), size);
        assert_eq!(p1.parent(), s.dir().as_deref());
        // 部品が無い・Package が無いときは作らない。
        assert!(s.stage_file(1).is_none());
        assert!(
            with_items(None, vec![item(State::Stopped, &part)])
                .stage_file(0)
                .is_none()
        );
        // 破棄すると一時ディレクトリごと消える。
        let dir = s.dir().unwrap();
        assert!(dir.is_dir());
        drop(s);
        assert!(!dir.exists());
    }

    #[test]
    fn media_playback_private_dir() {
        let d = std::env::temp_dir().join(format!("ppew-private-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        create_private_dir(&d).unwrap();
        assert!(d.is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&d).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
        // 既にあれば失敗（他人のディレクトリを使い回さない）。
        assert!(create_private_dir(&d).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn media_playback_click_and_restart_state_changes() {
        // 一時停止中のクリックは再生器を作り直さず、再生に戻す。
        let mut s = with_items(None, vec![item(State::Paused, "/x.mp4")]);
        assert!(s.click(50.0, 50.0));
        assert_eq!(s.items()[0].state, State::Playing);
        // 再生中のクリックは一時停止（再生器が無くても作り直しで失敗にしない）。
        assert!(s.click(50.0, 50.0));
        assert_eq!(s.items()[0].state, State::Paused);
        // 止まっていて作れないなら「再生できません」。
        let mut s = with_items(None, vec![item(State::Stopped, "/x.mp4")]);
        assert!(s.click(50.0, 50.0));
        assert_eq!(s.items()[0].state, State::Unplayable);
        // R: 対象があり、再生器が作れなければ「再生できません」。対象が無ければ何もしない。
        let mut s = with_items(None, vec![item(State::Paused, "/x.mp4")]);
        s.restart();
        assert_eq!(s.items()[0].state, State::Paused);
        s.active = Some(0);
        s.restart();
        assert_eq!(s.items()[0].state, State::Unplayable);
    }

    #[test]
    fn media_playback_poll_reports_playing() {
        let mut s = with_items(
            None,
            vec![
                item(State::Paused, "/x.mp4"),
                item(State::Stopped, "/y.mp4"),
            ],
        );
        assert!(!s.poll());
        s.items[1].state = State::Playing;
        assert!(s.poll());
        s.items[1].state = State::Paused;
        assert!(!s.poll());
    }
}

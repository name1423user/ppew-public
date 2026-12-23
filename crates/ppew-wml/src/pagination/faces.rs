//! 配置で使ったフォントの登録と、文書の指定から候補の並びを作る（WR-M2-16）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use parley::fontique::{Blob, Collection, CollectionOptions, SourceCache};
use ppew_core::display_list::FontData;
use ppew_core::layout::similar_families;

use super::lines::{BUNDLED_FONT, FAMILY, bundled_font_data};
use crate::model::Face;

static SYSTEM: AtomicBool = AtomicBool::new(false);

/// 端末のフォントも使う（アプリが起動時に呼ぶ）。呼ばなければ同梱フォントだけで、どの端末でも同じ結果になる。
pub fn use_system_fonts() {
    SYSTEM.store(true, Ordering::Relaxed);
    // 最初の配置（UI スレッドのこともある）を待たせないよう、裏で先に調べる。
    std::thread::spawn(system_sources);
}

/// 端末のフォントの一覧。プロセスで1回だけ調べる（足したフォントが見えるのは次の起動から）。
/// 調べている途中で呼んだスレッドは終わるまで待つ（同梱フォントだけで配置するとページ割りが変わる）。
fn system_sources() -> &'static Mutex<(Collection, SourceCache)> {
    static BASE: OnceLock<Mutex<(Collection, SourceCache)>> = OnceLock::new();
    BASE.get_or_init(|| Mutex::new((collection(true), SourceCache::new_shared())))
}

fn collection(system_fonts: bool) -> Collection {
    let mut c = Collection::new(CollectionOptions {
        shared: false,
        system_fonts,
    });
    c.register_fonts(Blob::new(Arc::new(BUNDLED_FONT)), None);
    c
}

/// 配置の道具に使うフォントの集まり（端末のフォントを使うときは `system_sources` の写し）。
pub(super) fn sources() -> (Collection, SourceCache) {
    if SYSTEM.load(Ordering::Relaxed) {
        system_sources()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    } else {
        (collection(false), SourceCache::default())
    }
}

/// 同梱以外のフォント（parley の Blob の番号, コレクション内の番号, 中身）。番号は並びの 1 始まり。
type Registry = Vec<(u64, u32, Arc<[u8]>)>;
static FACES: Mutex<Registry> = Mutex::new(Vec::new());

fn faces() -> MutexGuard<'static, Registry> {
    FACES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// フォントの番号。0 は同梱フォント。
pub(super) fn face_id(font: &parley::FontData) -> u32 {
    if std::ptr::eq(font.data.data().as_ptr(), BUNDLED_FONT.as_ptr()) {
        return 0;
    }
    let key = (font.data.id(), font.index);
    let mut all = faces();
    let at = all.iter().position(|f| (f.0, f.1) == key);
    let at = at.unwrap_or_else(|| {
        all.push((key.0, key.1, Arc::from(font.data.data())));
        all.len() - 1
    });
    at as u32 + 1
}

/// 番号のフォントのデータ（知らない番号は同梱フォント）。
pub fn face_data(id: u32) -> FontData {
    let found = id
        .checked_sub(1)
        .and_then(|i| faces().get(i as usize).map(|f| (f.2.clone(), f.1)));
    let (data, index) = found.unwrap_or_else(|| (bundled_font_data(), 0));
    FontData { data, index }
}

/// 文字ごとに先頭から順に探すファミリー名: 欧文の指定と似たもの、和文の指定と似たもの、同梱フォント。
pub(super) fn family_stack(face: &Face) -> Vec<&str> {
    let mut out: Vec<&str> = vec![];
    for name in [&face.latin, &face.east_asia].into_iter().flatten() {
        out.push(name.as_str());
        for similar in similar_families(name) {
            out.push(similar);
        }
    }
    out.push(FAMILY);
    out
}

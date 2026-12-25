//! フォントの用意と代わりのフォントの決定（AC-019）。

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};

use parley::fontique::{Blob, Collection, CollectionOptions, SourceCache};
use parley::{FontContext, LayoutContext};

use super::Ink;

/// 同梱の最後の砦（D-006）。どの端末でも同じ結果になるよう実行ファイルに埋め込む。
static BUNDLED_FONT: &[u8] = include_bytes!("../../../../assets/fonts/NotoSansJP-wght.ttf");

/// 同梱フォントのファミリー名。
pub const BUNDLED_FAMILY: &str = "Noto Sans JP";

/// 游明朝などの明朝が端末に無いときの行き先（AC-032）。
static BUNDLED_SERIF: &[u8] = include_bytes!("../../../../assets/fonts/NotoSerifJP-wght.ttf");

/// 端末のフォントの列挙は重いので、プロセスで1回だけ行い `FontSystem::new` は写しを取る。
/// `SourceCache` も共有し、どの `FontSystem` でも同じフォントが同じ番号（Blob の id）になるようにする。
/// shortcut: 起動した後に入れたフォントは再起動まで見えない。困ったら再読み込みの口を足す。
static SYSTEM: LazyLock<Mutex<FontContext>> = LazyLock::new(|| {
    let collection = Collection::new(CollectionOptions::default());
    Mutex::new(context(collection, SourceCache::new_shared()))
});

/// DisplayList に渡すフォントの写し。同じフォントは資料をまたいで1つだけ持つ（番号は Blob の id）。
static COPIES: LazyLock<Mutex<HashMap<u64, Weak<[u8]>>>> = LazyLock::new(Mutex::default);

fn context(mut collection: Collection, source_cache: SourceCache) -> FontContext {
    collection.register_fonts(Blob::new(Arc::new(BUNDLED_FONT)), None);
    collection.register_fonts(Blob::new(Arc::new(BUNDLED_SERIF)), None);
    FontContext {
        collection,
        source_cache,
    }
}

fn shared_copy(blob: &Blob<u8>) -> Arc<[u8]> {
    let mut copies = COPIES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(data) = copies.get(&blob.id()).and_then(Weak::upgrade) {
        return data;
    }
    let data: Arc<[u8]> = Arc::from(blob.data());
    copies.insert(blob.id(), Arc::downgrade(&data));
    data
}

/// 端末に無いフォントの「似たもの」の候補。左の名前に対して右を順に探す。
/// shortcut: よく使う和文・欧文の数種だけ。見本で足りない名前が出たら足す。
const SIMILAR: &[(&[&str], &[&str])] = &[
    (
        &[
            "游ゴシック",
            "Yu Gothic",
            "メイリオ",
            "Meiryo",
            "ＭＳ Ｐゴシック",
            "MS PGothic",
            "ＭＳ ゴシック",
            "MS Gothic",
            "Hiragino Sans",
            "ヒラギノ角ゴ ProN",
        ],
        &[
            "Hiragino Sans",
            "Hiragino Kaku Gothic ProN",
            "Yu Gothic",
            "Meiryo",
            "Noto Sans CJK JP",
        ],
    ),
    (
        &[
            "游明朝",
            "Yu Mincho",
            "ＭＳ 明朝",
            "MS Mincho",
            "ＭＳ Ｐ明朝",
            "MS PMincho",
            "Hiragino Mincho ProN",
        ],
        &[
            "Hiragino Mincho ProN",
            "Yu Mincho",
            "MS Mincho",
            "Noto Serif CJK JP",
            // 同梱（必ずある）。
            "Noto Serif JP",
        ],
    ),
    (
        &["Calibri"],
        &["Carlito", "Helvetica Neue", "Arial", "Liberation Sans"],
    ),
    (
        &["Cambria"],
        &["Caladea", "Georgia", "Times New Roman", "Liberation Serif"],
    ),
    (
        &["Arial", "Helvetica"],
        &["Arial", "Helvetica", "Liberation Sans"],
    ),
    (
        &["Times New Roman", "Times"],
        &["Times New Roman", "Times", "Liberation Serif"],
    ),
    (
        &["Menlo", "Consolas", "Courier New"],
        &[
            "Menlo",
            "Consolas",
            "Courier New",
            "Liberation Mono",
            "DejaVu Sans Mono",
        ],
    ),
];

/// 端末に無いフォントの代わりに探す名前（似たもの）。
pub fn similar_families(name: &str) -> impl Iterator<Item = &'static str> {
    SIMILAR
        .iter()
        .filter(move |(names, _)| names.iter().any(|n| n.eq_ignore_ascii_case(name)))
        .flat_map(|(_, c)| c.iter().copied())
}

/// 文字配置のためのフォント一式。アプリで1つ作って使い回す。
pub struct FontSystem {
    pub(crate) font_cx: FontContext,
    pub(crate) layout_cx: LayoutContext<Ink>,
    /// parley のフォント（Blob の番号）→ DisplayList に渡すデータ。コレクション内の番号が違っても中身は同じ。
    data: HashMap<u64, Arc<[u8]>>,
    /// 元の名前 → 実際に使う名前（同じ名前は2回調べない）。
    resolved: HashMap<String, String>,
    substitutions: BTreeMap<String, String>,
}

impl FontSystem {
    /// 端末のフォントと同梱フォントを使う（アプリ用）。
    pub fn new() -> Self {
        let system = SYSTEM.lock().unwrap_or_else(PoisonError::into_inner);
        Self::with_context(system.clone())
    }

    /// 同梱フォントだけを使う（テスト用。端末のフォントに左右されない）。
    pub fn bundled_only() -> Self {
        let collection = Collection::new(CollectionOptions {
            shared: false,
            system_fonts: false,
        });
        Self::with_context(context(collection, SourceCache::default()))
    }

    fn with_context(font_cx: FontContext) -> Self {
        Self {
            font_cx,
            layout_cx: LayoutContext::new(),
            data: HashMap::new(),
            resolved: HashMap::new(),
            substitutions: BTreeMap::new(),
        }
    }

    /// 資料のフォント名から、実際に使うファミリー名を決める。
    /// 端末にあればそのまま、無ければ似たもの（明朝は同梱の Noto Serif JP まで）、最後は同梱の Noto Sans JP。
    /// 代わりを使ったときは `substitutions` に記録する。空の名前は記録せず同梱フォントにする。
    pub fn resolve_family(&mut self, name: &str) -> String {
        if let Some(found) = self.resolved.get(name) {
            return found.clone();
        }
        let actual = if name.is_empty() {
            BUNDLED_FAMILY.to_string()
        } else if self.has_family(name) {
            name.to_string()
        } else {
            let candidates = similar_families(name);
            let mut pick = BUNDLED_FAMILY.to_string();
            for c in candidates {
                if self.has_family(c) {
                    pick = c.to_string();
                    break;
                }
            }
            self.substitutions.insert(name.to_string(), pick.clone());
            pick
        };
        self.resolved.insert(name.to_string(), actual.clone());
        actual
    }

    /// 代わりに使ったフォントの一覧（元の名前 → 実際に使った名前）。UI の「無いフォント」表示用。
    pub fn substitutions(&self) -> &BTreeMap<String, String> {
        &self.substitutions
    }

    fn has_family(&mut self, name: &str) -> bool {
        self.font_cx.collection.family_id(name).is_some()
    }

    /// parley のフォントを DisplayList 用のデータにする（1つのフォントは1回だけ写す）。
    pub(crate) fn font_data(&mut self, font: &parley::FontData) -> Arc<[u8]> {
        self.data
            .entry(font.data.id())
            .or_insert_with(|| shared_copy(&font.data))
            .clone()
    }
}

impl Default for FontSystem {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_mincho_falls_back_to_bundled_serif() {
        let mut fonts = FontSystem::bundled_only();
        assert_eq!(fonts.resolve_family("游明朝"), "Noto Serif JP");
        assert_eq!(fonts.resolve_family("MS Mincho"), "Noto Serif JP");
        assert_eq!(fonts.resolve_family("游ゴシック"), BUNDLED_FAMILY);
        assert_eq!(fonts.substitutions()["游明朝"], "Noto Serif JP");
    }

    #[test]
    fn font_copy_is_shared_between_font_systems() {
        let (mut a, mut b) = (FontSystem::new(), FontSystem::new());
        let data = |f: &mut FontSystem| {
            let id = f.font_cx.collection.family_id(BUNDLED_FAMILY)?;
            let family = f.font_cx.collection.family(id)?;
            let font = family.default_font()?;
            let blob = font.load(Some(&mut f.font_cx.source_cache))?;
            Some(f.font_data(&parley::FontData::new(blob, font.index())))
        };
        let (x, y) = (data(&mut a), data(&mut b));
        assert!(Arc::ptr_eq(&x.unwrap(), &y.unwrap()));
    }
}

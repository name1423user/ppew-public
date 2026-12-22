//! フォントの用意と代わりのフォントの決定（AC-019）。

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use parley::fontique::{Blob, Collection, CollectionOptions, SourceCache};
use parley::{FontContext, LayoutContext};

use super::Ink;

/// 同梱の最後の砦（D-006）。どの端末でも同じ結果になるよう実行ファイルに埋め込む。
static BUNDLED_FONT: &[u8] = include_bytes!("../../../../assets/fonts/NotoSansJP-wght.ttf");

/// 同梱フォントのファミリー名。
pub const BUNDLED_FAMILY: &str = "Noto Sans JP";

/// 游明朝などの明朝が端末に無いときの行き先（AC-032）。
static BUNDLED_SERIF: &[u8] = include_bytes!("../../../../assets/fonts/NotoSerifJP-wght.ttf");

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
    /// parley のフォント（Blob の番号とコレクション内の番号）→ DisplayList に渡すデータ。
    data: HashMap<(u64, u32), Arc<[u8]>>,
    /// 元の名前 → 実際に使う名前（同じ名前は2回調べない）。
    resolved: HashMap<String, String>,
    substitutions: BTreeMap<String, String>,
}

impl FontSystem {
    /// 端末のフォントと同梱フォントを使う（アプリ用）。
    pub fn new() -> Self {
        Self::with_collection(Collection::new(CollectionOptions::default()))
    }

    /// 同梱フォントだけを使う（テスト用。端末のフォントに左右されない）。
    pub fn bundled_only() -> Self {
        Self::with_collection(Collection::new(CollectionOptions {
            shared: false,
            system_fonts: false,
        }))
    }

    fn with_collection(mut collection: Collection) -> Self {
        collection.register_fonts(Blob::new(Arc::new(BUNDLED_FONT)), None);
        collection.register_fonts(Blob::new(Arc::new(BUNDLED_SERIF)), None);
        Self {
            font_cx: FontContext {
                collection,
                source_cache: SourceCache::default(),
            },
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
            .entry((font.data.id(), font.index))
            .or_insert_with(|| Arc::from(font.data.data()))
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
}

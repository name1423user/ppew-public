//! 埋め込みの無い日本語フォント（Adobe-Japan1）の代わりに、同梱の Noto Sans JP を hayro に渡す。
//!
//! hayro の既定は Helvetica を返すので、日本語の字形が無く何も出ない（hayro-interpret 0.10 `InterpreterSettings`）。
//! 同梱フォントは可変で既定が Thin（wght 100）、hayro は可変を解かないので、Regular を一度だけ作る。
//! shortcut: 明朝・太字もゴシックの Regular で出る。中国語・韓国語は対象外。要るときフォントを足す。

use std::sync::{Arc, LazyLock};

use hayro_interpret::font::{FontData, FontQuery};
use hayro_interpret::hayro_cmap::CidFamily;
use hayro_interpret::{InterpreterSettings, RenderContent};
use subsetter::{GlyphRemapper, Tag, subset_with_variations};

use crate::text_layer::FONT;

/// ページの解釈に使う設定。描画と文字の取り出しで同じものを使う。
pub(crate) fn interpreter_settings() -> InterpreterSettings {
    let base = InterpreterSettings::default();
    let standard = base.font_resolver.clone();
    InterpreterSettings {
        font_resolver: Arc::new(move |query| {
            let japanese = matches!(query, FontQuery::Fallback(f) if f
                .character_collection
                .as_ref()
                .is_some_and(|c| c.family == CidFamily::AdobeJapan1));
            match japanese {
                true => REGULAR.clone().map(|data| (data, 0)),
                false => standard(query),
            }
        }),
        ..base
    }
}

/// [`interpreter_settings`] の、注釈を読まない版（ページの内容だけ）。
pub(crate) fn page_only_settings() -> InterpreterSettings {
    InterpreterSettings {
        render_content: RenderContent::PAGE,
        ..interpreter_settings()
    }
}

static REGULAR: LazyLock<Option<FontData>> =
    LazyLock::new(|| instance(FONT, 400.0).map(|v| Arc::new(v) as FontData));

/// 全グリフを同じ番号のまま `wght` で固定し、subsetter が落とす cmap を元のフォントから戻す。
fn instance(font: &[u8], wght: f32) -> Option<Vec<u8>> {
    let tables = tables(font)?;
    let maxp = tables.iter().find(|(tag, _)| tag == b"maxp")?.1;
    let glyphs = u16::from_be_bytes(maxp.get(4..6)?.try_into().ok()?);
    let mut all = GlyphRemapper::new();
    for gid in 0..glyphs {
        all.remap(gid);
    }
    let fixed = subset_with_variations(font, 0, &[(Tag::new(b"wght"), wght)], &all).ok()?;
    let mut out = self::tables(&fixed)?;
    out.retain(|(tag, _)| tag != b"cmap");
    out.push(*tables.iter().find(|(tag, _)| tag == b"cmap")?);
    out.sort_by_key(|(tag, _)| *tag);
    sfnt(&out)
}

type Table<'a> = ([u8; 4], &'a [u8]);

fn tables(font: &[u8]) -> Option<Vec<Table<'_>>> {
    let count = u16::from_be_bytes(font.get(4..6)?.try_into().ok()?);
    (0..usize::from(count))
        .map(|i| {
            let r = font.get(12 + 16 * i..28 + 16 * i)?;
            let start = u32::from_be_bytes(r[8..12].try_into().ok()?) as usize;
            let len = u32::from_be_bytes(r[12..16].try_into().ok()?) as usize;
            let data = font.get(start..start.checked_add(len)?)?;
            Some((r[..4].try_into().ok()?, data))
        })
        .collect()
}

/// TrueType の入れ物に組み直す（チェックサムと検索用の欄は読む側が使わないので 0）。
fn sfnt(tables: &[Table<'_>]) -> Option<Vec<u8>> {
    let mut out = vec![0, 1, 0, 0];
    out.extend(u16::try_from(tables.len()).ok()?.to_be_bytes());
    out.extend([0; 6]);
    let mut offset = 12 + 16 * tables.len();
    for (tag, data) in tables {
        out.extend(tag);
        out.extend([0; 4]);
        out.extend(u32::try_from(offset).ok()?.to_be_bytes());
        out.extend(u32::try_from(data.len()).ok()?.to_be_bytes());
        offset += data.len().next_multiple_of(4);
    }
    for (_, data) in tables {
        out.extend(*data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    Some(out)
}

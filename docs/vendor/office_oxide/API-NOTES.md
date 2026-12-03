# office_oxide API メモ（0.1.17）— .ppt の読み込み（M2-T05）

```rust
use office_oxide::ppt::{PptDocument, PptError};
let doc = PptDocument::from_reader(std::io::Cursor::new(bytes))?; // Read + Seek
doc.warnings();      // 読めなかった所
doc.has_macros();    // マクロの有無（実行はしない）
doc.images();        // &[PptImage]
doc.plain_text();
```
- 公開されている型: `SlideText`・`TextRun`・`TextType`・`CharFormat`/`ParaFormat`（とそれぞれの Span）・`TableBlock`・`PptImage`・`LinkRange`・`OleObjectInfo`。
- **図形の位置・大きさ・形・スライドの大きさは公開 API で取れない**（2026-11-21 io-engineer が 0.1.17 のソースで確認）。`OfficeArtClientAnchor` 等を読む `records`・`text` モジュールは非公開で、表の `TableCellData` の座標も非公開。`DocumentIR`（`convert_ppt`）にも位置は入らない。公開されているのは文字・書式・表の中身・画像のバイト列・リンク・マクロの有無・`office_oxide::cfb::CfbReader`（生のストリーム読み出し）。
- 上限: `office_oxide::limits` に展開量・部品数・展開率の上限（既定: 合計 2GiB、1部品 512MiB、展開率 1000 倍）があり、`set_max_*` で変えられる。**プロセス全体の設定**なので、ppew の上限（展開率100倍）に合わせて起動時に1回だけ設定する。

## M2-T05 で使った形（2026-11-21 io-engineer）
- `PptDocument.slides[i].text_runs` の `TextRun.text` は図形の文字そのまま（段落区切り `\r`、行区切り `\u{0B}`）。`char_formats`/`para_formats` の範囲は `chars()` の番号。図形との対応は公開されていないので、ppew は図形の文字と同じ文字のランを探して書式を借りる（`crates/ppew-ooxml/src/ppt/`）。
- `CharFormat.font_size` はポイント、`color` は sRGB を直接指定したときだけ。箇条書きの記号は公開されていない。
- `PptImage.index` は OfficeArtFOPT の `pib`（1始まり）から1を引いた値。
- 表（`TableBlock`）は文字だけで座標が無い。.ppt の表は図形のグループなので、ppew はグループとして描く。

# pulldown-cmark API メモ（WR-M0-4a、2026-12-08 調べ）

- 最新安定版 **0.13.6**（2026-10-30 公開）、**MIT**、rust-version 1.71.1。出典: https://crates.io/api/v1/crates/pulldown-cmark
- 既定 feature は `getopts`・`html`。`simd` は任意。Writer は HTML 出力を使わないので `default-features = false` が候補（この指定でのビルドは未確認）。
- 依存の確認は SPEC 8章（docs/writer/SPEC.md:191）と G-13 で済み扱い。読み込み専用で、書き出しは自作。

## 入口
出典: https://docs.rs/pulldown-cmark/0.13.6/pulldown_cmark/struct.Parser.html
- `Parser::new(text: &str)`（拡張なし）、`Parser::new_ext(text, options: Options)`
- `Parser::new_with_broken_link_callback(text, options, Option<F>)`（`F: BrokenLinkCallback`）
- `Parser` は `Iterator<Item = Event>`。`into_offset_iter()` で `(Event, Range)`（元の文字列上の位置）
- `reference_definitions()`
- 入力は `&str`。Shift_JIS などの変換は呼ぶ側。
- 入れ子の深さ・入力サイズの上限、計算量の保証: **不明**（読んだ範囲に記載なし）。上限は呼ぶ側で掛ける。

## Event
出典: https://docs.rs/pulldown-cmark/0.13.6/pulldown_cmark/enum.Event.html
`Start(Tag)` `End(TagEnd)` `Text` `Code` `InlineMath` `DisplayMath` `Html` `InlineHtml` `FootnoteReference`（以上の文字列は `CowStr`）`SoftBreak` `HardBreak` `Rule` `TaskListMarker(bool)`

`TextMergeStream` で連続する `Text` をまとめられる（https://docs.rs/pulldown-cmark/latest/pulldown_cmark/）。

## Tag / TagEnd
出典: https://docs.rs/pulldown-cmark/0.13.6/pulldown_cmark/enum.Tag.html 、 .../enum.TagEnd.html

| Tag | 中身 |
|---|---|
| `Paragraph` | |
| `Heading` | `{ level: HeadingLevel, id, classes, attrs }` |
| `BlockQuote` | `Option<BlockQuoteKind>` |
| `CodeBlock` | `CodeBlockKind` |
| `List` | `Option<u64>`（番号付きなら開始番号） |
| `Item` | |
| `Table` | `Vec<Alignment>` |
| `TableHead` `TableRow` `TableCell` | |
| `Emphasis` `Strong` `Strikethrough` `Superscript` `Subscript` | |
| `Link` / `Image` | `{ link_type, dest_url, title, id }` |
| `FootnoteDefinition` | `CowStr` |
| `DefinitionList` `DefinitionListTitle` `DefinitionListDefinition` | |
| `HtmlBlock`、`MetadataBlock(MetadataBlockKind)` | |

`TagEnd` は対応する終了側。中身があるのは `Heading(HeadingLevel)`・`BlockQuote(Option<BlockQuoteKind>)`・`List(bool)`（true は番号付き）・`MetadataBlock(..)`。`From<Tag>` あり。リンク先などは Start 側で覚えておく。

## Options
出典: https://docs.rs/pulldown-cmark/0.13.6/pulldown_cmark/struct.Options.html （`Options::empty()` に `insert`）

| 定数（`ENABLE_` を省略） | 内容 | AC-018（SPEC:126）との関係 |
|---|---|---|
| `TABLES` | 表 | 必要 |
| `STRIKETHROUGH` | 取り消し線 | 列挙外。残すなら要る |
| `TASKLISTS` | チェックリスト | 列挙外 |
| `FOOTNOTES` | `[^x]` の脚注 | 列挙外。Writer の脚注に対応させるなら要る |
| `OLD_FOOTNOTES` | 旧来の脚注記法 | 不要の見込み |
| `SMART_PUNCTUATION` | 記号を組版用に置換 | 往復で内容が変わるので切る（AC-019） |
| `HEADING_ATTRIBUTES` | 見出しの `{#id .class}` | |
| `YAML_STYLE_METADATA_BLOCKS` / `PLUSES_DELIMITED_METADATA_BLOCKS` | 先頭の `---` / `+++` | 切ると本文扱い。往復の方針を決めて選ぶ |
| `MATH` `GFM` `DEFINITION_LIST` `SUPERSCRIPT` `SUBSCRIPT` `WIKILINKS` | 数式・`[!NOTE]`・定義リスト・上付き・下付き・wiki リンク | 列挙外 |

AC-018 の見出し・箇条書き・番号・コード・リンク・画像・太字・斜体は拡張なしで出る（CommonMark の基本）。
AC-028: `Image`・`Link` の `dest_url` は文字列が来るだけ。外部の画像を取りに行かないのは呼ぶ側の責任。

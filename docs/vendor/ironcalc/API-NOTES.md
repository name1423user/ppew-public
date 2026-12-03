# IronCalc 0.9.1 API ノート（PPEW Sheets 用）

出典はすべて実ソース。`IC` = `~/.cargo/registry/src/*/ironcalc-0.9.1/`、`IB` = 同 `ironcalc_base-0.9.1/`、`CSV` = `csv-1.4.0/`、`ENC` = `encoding_rs-0.8.44/`。2026-11-23 時点。
**読んだだけで実行して確かめていない項目は「未確認」と書いた**。実行して確認したのは `/tmp/ic` の `cargo tree` だけ。

## 1. どの crate を使うか

- `ironcalc`（IC）= xlsx / .ic の入出力層。`pub use ironcalc_base as base`（IC/src/lib.rs 末尾）でエンジンを再公開する。**`ironcalc` だけ入れれば `ironcalc::base::*` でエンジンも使える。両方を書く必要はない。**
- `ironcalc_base`（IB）= エンジン（Model・UserModel・関数・数式パーサ・書式化）。
- 依存（`cargo tree`）:
  - ironcalc → bitcode 0.6.9, chrono, ironcalc_base, itertools 0.15, quick-xml 0.42, serde, serde_json, thiserror 2, zip（IC/Cargo.toml: `9.0.5`、`default-features=false`、`features=["deflate"]`）。
  - ironcalc_base → bitcode, chrono, chrono-tz 0.10, csv 1.3（実際は 1.4.0 に統合）, rand 0.10, regex, ryu, serde, statrs 0.19（IB/Cargo.toml）。
- **zip は二重ビルドにならない**: IC の要求は `^9.0.5`、PPEW は `^9.2.2`（Cargo.toml:15、Cargo.lock は 9.8.1）。両方を満たす 9.x が 1 つに統合される（試験 crate は 9.8.2）。ただし機能は和集合になる（IC は `deflate`、PPEW は `deflate-flate2-zlib-rs`）。flate2 のバックエンドが衝突しないかは**未確認**（組み込み後に `cargo tree -d` で確認）。
- quick-xml は IC が 0.42。PPEW の D-004 の版と違えば二重ビルド（害はサイズだけ）。
- ライセンス: ironcalc・ironcalc_base は `MIT OR Apache-2.0`（各 Cargo.toml の `license`）。csv は `Unlicense/MIT`（CSV/Cargo.toml:44）。encoding_rs は `(Apache-2.0 OR MIT) AND BSD-3-Clause`（ENC/Cargo.toml:49。BSD-3 は符号化データ部分）。**compliance.json の許可リストに BSD-3-Clause が要るかは確認が必要。**
- ネットワーク系の依存: `cargo tree` に reqwest・hyper・tokio・ureq・http・curl・TLS 系は**無い**（grep で 0 件）。getrandom・libc は乱数・OS 呼び出しのみ。

## 2. xlsx の読み込み・書き出し（最重要）

| 関数 | 署名 | 場所 |
|---|---|---|
| バイト列から読む | `ironcalc::import::load_from_xlsx_bytes(bytes: &[u8], name: &str, locale: &str, tz: &str) -> Result<Workbook, XlsxError>` | IC/src/import/mod.rs:171 |
| パスから読む | `load_from_xlsx(file_name: &str, locale: &str, tz: &str, language: &str) -> Result<Model, XlsxError>` | mod.rs:183 |
| Workbook→Model | `Model::from_workbook(workbook: Workbook, language_id: &str) -> Result<Model<'_>, String>` | IB/src/model.rs:1811 |
| Writer へ書く | `ironcalc::export::save_xlsx_to_writer<W: Write + Seek>(model: &Model, writer: W) -> Result<W, XlsxError>` | IC/src/export/mod.rs:76 |
| パスへ書く | `save_to_xlsx(model: &Model, file_name: &str) -> Result<(), XlsxError>` | export/mod.rs:64 |

**結論: 読み込みはバイト列で受ける。書き出しは `Write + Seek`（`Cursor<Vec<u8>>` でよい）に出せる。パス版は使わなくてよい。**

- `load_from_xlsx_bytes` は `Cursor`＋`BufReader` で `load_xlsx_from_reader` を呼ぶ（mod.rs:92-:180）。中身は `zip::ZipArchive::new(reader)`（mod.rs:97）。**IronCalc が自前で zip を展開する**。展開サイズ・エントリ数・圧縮率の上限は IC に**無い**（読んだ範囲に記述なし）。
- **パス版 `save_to_xlsx` は使わない**: `fs::File::create(file_path).unwrap()`（export/mod.rs:68）があり panic しうる。既存ファイルがあると必ずエラー（:65-:67）で、PPEW の「一時ファイルに書いて差し替え」とも合わない。`save_xlsx_to_writer` に `Cursor<Vec<u8>>` を渡し、一時ファイルへの書き込みと差し替えは PPEW 側で行う。
- **守り方の案（推奨 A）**: ① バイト列を `ppew_core::package::open_package_bytes(bytes: Vec<u8>, &Limits)`（crates/ppew-core/src/package/mod.rs:105）に通して、エントリ数・展開サイズ・圧縮率・パス名を検証する（検証だけ。得た Package は捨てる）。② 通ったら同じバイト列を `load_from_xlsx_bytes` に渡す。欠点: 二重に解析するので遅い。2 つの zip 解析器が別々に中央ディレクトリを読むため、解釈の差を突く細工は理論上ありうる。案 B: Package が許した部品だけを組み直した新しい zip を IC に渡す（最も安全だが重い）。MVP は A でよいと思う（仮決め候補）。
- IC は `by_name` で必要な部品だけ読む（mod.rs:41 の `archive.by_name(...)`）ので、不要な巨大部品は展開されない。ただし読む部品（sheetN.xml・sharedStrings.xml・styles.xml）自体のサイズ・XML の深さの上限は**未確認**（IC/src/import/xml.rs を要確認）。
- IC/IB には `unwrap()` が残る（export/mod.rs の `number_to_column(...).unwrap()` ほか）。**不正入力で panic しうる**ので、PPEW では `std::panic::catch_unwind` で包んで `Err` に変える案（未決）。
- `locale`・`tz`・`language` は文字列（例 `"en"`・`"UTC"`・`"en"`）。`Model<'a>` の `'a` は language_id の借用（IB/src/model.rs:194）。日本語の locale/language が使えるかは `language.bin`・`locale` の中身次第で**未確認**（実行時に `ironcalc_base::get_supported_locales`（IB/src/lib.rs:74）、`language::get_language`（IB/src/language/mod.rs:551）で調べる）。

## 3. モデルの型と主な関数

- `Model<'a>`（IB/src/model.rs:194）: `pub workbook: Workbook`、`pub parsed_formulas`。他は `pub(crate)`。
- `Workbook`（IB/src/types.rs:113）: `shared_strings, defined_names, worksheets, styles, name, settings{tz,locale}, metadata, tables, theme`（pub）。
- `Worksheet`（types.rs:221）: `dimension, cols, rows, name, sheet_data, shared_formulas, sheet_id, state, color, merged_cells, comments, frozen_rows, frozen_columns, show_grid_lines, conditional_formatting, links`。
- `Cell`（types.rs:346）: `EmptyCell / BooleanCell / NumberCell / ErrorCell / SharedString / CellFormula / ArrayFormula / SpillCell`（各 `s` = スタイル番号）。
- `CellValue`（IB/src/cell.rs:8）: `None / String / Number(f64) / Boolean`。
- `Style`（types.rs:518）: `alignment, num_fmt: String, fill, font, border, quote_prefix`。`MergedCell{row,column,width,height}`（types.rs:179）。
- **行・列は 1 始まりの `i32`、シートは 0 始まりの `u32`。**

| 操作 | 署名 | 場所 |
|---|---|---|
| 新規 | `Model::new_empty(name, locale_id, timezone, language_id) -> Result<Model, String>` | IB/src/new_empty.rs:593 |
| 入力（`=` 始まりは数式） | `set_user_input(&mut self, sheet: u32, row: i32, column: i32, value: String) -> Result<(), String>` | model.rs:2511 |
| 型指定で設定 | `update_cell_with_text / _bool / _number / _formula` | model.rs:2239 / 2287 / 2329 / 2374 |
| 値 | `get_cell_value_by_index(&self, sheet, row, column) -> Result<CellValue, String>` | model.rs:2997 |
| 表示文字列（数値形式を適用） | `get_formatted_cell_value(&self, sheet, row, column) -> Result<String, String>` | model.rs:3033 |
| 数式 | `get_cell_formula(&self, sheet, row, column) -> Result<Option<String>, String>` | model.rs:2146 |
| 型 | `get_cell_type(&self, sheet, row, column) -> Result<CellType, String>` | model.rs:3053 |
| スタイル | `get_style_for_cell(&self, sheet, row, column) -> Result<Style, String>` | model.rs:3396 |
| **再計算** | `evaluate(&mut self)`（戻り値なし） | IB/src/evaluation.rs:506 |
| 列幅・行高 | `get/set_column_width`、`get/set_row_height`（`f64`） | model.rs:3522 / 3528 / 3569 / 3575 |
| 固定 | `get/set_frozen_rows / _columns` | model.rs:3469-:3505 |
| 行列の挿入削除 | `insert_rows / delete_rows / insert_columns / delete_columns` | IB/src/actions.rs:1005 / 1108 / 612 / 730 |
| 結合 | `get_merged_cells(&self, sheet) -> Result<&[MergedCell], String>` | IB/src/merged_cells.rs:383 |
| 内部形式 | `to_bytes() -> Vec<u8>`、`Model::from_bytes` | model.rs:3422 / 1787 |

- `UserModel`（IB/src/user_model/common.rs:214）は Model を包み、**undo / redo（:334 / :349）・範囲スタイル更新（`update_range_style` :1658）・オートフィル（autofill.rs:354, :533）・クリップボード（`paste_from_clipboard` clipboard.rs:188、`paste_csv_string` :688）・`evaluate`（:393）・`get_cell_content`（:540）** を持つ。中身は `get_model(&self) -> &Model`（:308）で読む。
- PPEW は ppew-core::edit の「操作」と逆操作で元に戻す方針（CLAUDE.md 3章）。IronCalc の履歴と二重になる。**決定（D-043）: UserModel の履歴は使わず、Model を直接使い ppew-sml の `Edit`（edit.rs）で包む**（履歴が pub(crate) で上限なし、set_user_input が行の高さを変えて保存が追えない、PPEW の frozen・dirty を載せられない）。

- 数値の表示（SH-M3-4a2 で確認）: `formatter::format::format_number` と `formatter::parser::Parser` は公開。format_number は小数桁で**偶数へ丸める**（1234.5 を `#,##0` で 1,234。Excel は 1,235）→ ppew-sml の round.rs で先に丸めて渡す。表示が1単位ちょうどの負の数で符号を落とす（-1 を `0` で 1）。分数の書式は未対応（`/` を文字として扱う）。`ROUND(2.5,0)`=3・`ROUND(-2.5,0)`=-3 は Excel と同じ。`TEXT(1234.5,"#,##0")`="1,234" は偶数丸めで Excel と違う（計算の結果なので外から直せない。D-044）。

- 構造の操作（SH-M3-5b で確認）: `Styles::get_style` は pub(crate)。`Style::default()` は Inter 12pt（ブックの既定と違う）。`set_column_width`・`set_row_height` は IronCalc 独自の px（係数 9 と 1.5625）。`delete_sheet` は数式にシート名を残す（同名のシートを足すと参照が生き返る）→ PPEW 側で先に #REF! にする。シートの操作はどれも中で `evaluate()` を呼ぶので計算が落ちうる。テーブルの構造化参照（`T1[Val]`）は評価できず #ERROR!、`workbook.tables` の sheet_name は名前変更・削除で変わらない。

## 4. 保持しない xlsx の部品

読み込みで拾う要素（IC/src/import/worksheets.rs）: `dimension`(:199)・`cols`(:224)・`sheetFormatPr`(:262)・`mergeCells`(:284)・`sheetPr/tabColor`(:324)・`commentList`(:348。作者名は未読、:359 の TODO)・`hyperlinks`(:753)・`sheetViews/pane`（:853-:876。固定のみ）・`sheetData`・条件付き書式（import/conditional_formatting.rs。x14 の extLst も）・テーブル（import/tables.rs）。そのほか sharedStrings・styles・theme・workbook の `sheet` / `definedName`（import/workbook.rs）・docProps（metadata）。

読まない（import 配下に該当タグの処理が無いことを grep で確認。`autoFilter` は tables.rs:104 のテーブル内だけ）:
- グラフ・図形・画像（drawing）、ピボットテーブル（styles.rs:353 に「TODO: Pivot Tables」）、**入力規則（dataValidations）**、シート自体の `autoFilter`、印刷設定（pageSetup・余白・ヘッダーフッター・改ページ）、VBA（vbaProject.bin）、外部リンク・スライサー・カスタム XML・シート／ブックの保護、`calcPr`。
- `date1904`: `1904` の処理がソースに無い。**1904 日付系のブックは日付がずれる**。
- データテーブル数式は `XlsxError::NotImplemented`（import/sheet_data.rs:535）。**そのブックは開けない。**

書き出しは IronCalc が**ゼロから組み直す**（export/mod.rs:76-:160 は固定の部品の一覧を新規に書く）。元の zip の未知の部品は引き継がない。書く要素: sheetViews・cols・sheetData・mergeCells・hyperlinks・条件付き書式（export/worksheets.rs）。コメントを書くコードは export 配下に見当たらない（**未確認**）。

**帰結: 「触っていない部品は読み込み時のまま書き戻す」（CLAUDE.md 0章）を IronCalc の保存関数だけでは満たせない。** 案: PPEW は元の zip を保持し、IronCalc が理解する部品（sheetN.xml の sheetData・sharedStrings・styles）だけを差し替え、理解しない部品（drawing・chart・pivot・dataValidations・vbaProject 等）はそのまま残す「部分書き換え」を ppew-sml が行う。IronCalc の書き出しは差し替える XML を作るためにだけ使う。判断は SH-M1 の前に（自走の既定の答えで仮決めし DECISIONS に残す）。

## 5. 対応関数の一覧と足し方

- 一覧: `mod functions;` は非公開（IB/src/lib.rs）。`Function` 列挙（IB/src/functions/mod.rs:29）・`Function::into_iter() -> IntoIter<Function, 497>`（:1620）・`to_localized_name(&self, &Language)`（:1117）は外から呼べない（SH-M3-3b で確認）。現在 497 関数。
- 取り方の案: `Language`（IB/src/language/mod.rs:529）の `functions: Functions`（:28）のフィールドが各関数の言語別名。`ironcalc::base::language::get_language("en")?.functions` が公開なので、**確認済み（SH-M3-3b）: `get_language("en").functions` のフィールドを省略記号 `..` なしで取り出す（ppew-sml/tests/function_list.rs）。IronCalc が関数を増減するとコンパイルが落ちる。** 引数の数の決まりは外から読めないので、実際に評価して「Wrong number of arguments」を見る。XNPV を引数2個で評価すると IronCalc が panic する。
- 足し方（crates.io 版は直せない。ソースのコピーが要る）: 新関数 1 つにつき ① `Function` 列挙（functions/mod.rs:29）、② `to_localized_name` の match（:1117）、③ `into_iter` の配列と件数 497（:1620）、④ 評価の分岐（:2368 付近 `Function::Sum => self.fn_sum(args, cell)`）、⑤ 静的解析 static_analysis.rs の引数形（:1080）と結果型（:1739）、⑥ `language/mod.rs` の `Functions`（:28）と `language/language.bin`（言語ごとの名前。バイナリ）。**⑥ がバイナリなので、関数を足すには IronCalc をリポジトリにコピーして path 依存にする必要がある**（依存の変更なので ROADMAP の既定の答えで判断。今は足さない）。

## 6. 上限・結合・書式・日付

- 行・列の上限: 列 16,384（IB/src/constants.rs:22）、行 1,048,576（:25）。Excel と同じ。範囲外が各 API で `Err` になるかは**未確認**。
- 結合セル: `Worksheet.merged_cells`（types.rs:179。アンカーだけが中身を持つ）。読み（import/worksheets.rs:284）・書き（export の `mergeCells`）対応。`get_merge_structure`（merged_cells.rs:389）が「結合なし／アンカー／覆われ」を返す。
- 書式: `Style`（types.rs:518）にフォント・塗り・罫線・配置・`num_fmt`（文字列の書式コード）。表示化は `formatter` モジュール（`pub mod formatter`、lib.rs）。
- 日付の基準: 1900 年基準のみ。`EXCEL_DATE_BASE = 693_594`（constants.rs:33。Excel の 1900 年うるう年バグの 2 日ずれを含む）、1899-12-31 より前は非対応（:35）、上限 9999-12-31 = 2,958,465（:39）。1904 基準は非対応（4 章）。
- 数値は有効 15 桁（constants.rs:28 `EXCEL_PRECISION`）。

## 7. csv と encoding_rs

- **encoding_rs は変換だけで検出はしない。** `Encoding::for_label`（ENC/src/lib.rs:2774）は名前から符号化を引くだけ。`decode`（:3039）は先頭の BOM があれば UTF-8 / UTF-16 を BOM で決め、無ければ指定した符号化で変換する。Shift_JIS か UTF-8 かの自動判定は無い → PPEW 側で「UTF-8 として正しければそれ、だめなら Shift_JIS」などの判定を書く（案）。不正バイトは U+FFFD に置換され、戻り値の bool で分かる。UTF-16 の書き出しは非対応（lib.rs:200-:204）。
- csv 1.4.0: 既定の区切りは `,`。`ReaderBuilder::delimiter(u8)`（CSV/src/reader.rs:172）で変える。**区切りの自動判定は無い。** `has_headers` の既定は true（:227）→ Sheets では false にする。**`flexible` の既定は false で、行ごとに列数が違うと `ErrorKind::UnequalLengths`（CSV/src/error.rs:73）** → `flexible(true)`（reader.rs:309）にする。`records()`（:1148）は UTF-8 でない行で `Err`、`byte_records()`（:1225）は通るので、符号化は先に encoding_rs で UTF-8 にしてから渡す。UTF-8 の BOM は csv-core が先頭で除く（csv-core-0.1.13/src/reader.rs:540, :610。入力が分割されて BOM が途中で切れると除けない旨の注釈あり）。引用符は `quote(u8)`（:427）、前後の空白は `trim`（:360）。
- IronCalc 自身も CSV を取り込める: `UserModel::paste_csv_string(&mut self, area: &Area, csv: &str)`（clipboard.rs:688）。PPEW は符号化・区切りを制御するため、自前の csv で読み `set_user_input` で入れる案。

## 8. PPEW への取り込み案（ppew-sml の最初の公開関数）

```rust
// crates/ppew-sml/src/lib.rs（ppew-core に依存。GPUI に依存しない）
pub fn open_xlsx(bytes: Vec<u8>, limits: &Limits) -> Result<Workbook, OpenError>;
// 1) ppew_core::package::open_package_bytes(bytes.clone(), limits) で検証して捨てる
// 2) catch_unwind で ironcalc::import::load_from_xlsx_bytes → Model::from_workbook
// 3) 元の bytes を保持（理解しない部品を保存でそのまま残すため）
pub fn save_xlsx(wb: &Workbook) -> Result<Vec<u8>, SaveError>; // 一時ファイル→差し替えは呼び出し側
pub fn set_cell(wb: &mut Workbook, sheet: u32, row: i32, col: i32, input: &str) -> Result<(), EditError>;
pub fn recalc(wb: &mut Workbook); // Model::evaluate
```
`save_xlsx` は MVP では「IronCalc の `save_xlsx_to_writer`＋非対応部品の警告表示」か「部分書き換え」かを仮決めして DECISIONS に残す（4 章の帰結）。

## 未確認の一覧

1. zip の機能の併用（flate2 バックエンドの衝突）。2. quick-xml の深さ・サイズ上限。3. 日本語の locale / language の可否。4. `Function::into_iter` が外から呼べるか、`Functions` が `Serialize` か。5. エクスポートがコメントを書くか。6. 各 API の行列範囲検査。7. IC/IB の panic しうる箇所の網羅。8. 実ビルド・実行（今回は読むだけ。サンプルの実行はしていない）。9. compliance.json に BSD-3-Clause が要るか。

## 追記（2026-11-29、SH-M3-9a で確認）
- 枠の固定の読み込み: IronCalc が `<pane state="frozen">` を読むのは `sheetViews`・`sheetView`・`pane` がそれぞれ1つのときだけ。`frozenSplit` や複数の sheetView は固定なしになる。
- `set_frozen_rows`・`set_frozen_columns` は負の数と `>= LAST_ROW`・`>= LAST_COLUMN` を英語のエラーで断る（ironcalc_base 0.9.1 model.rs:3468-3510）。
- 条件付き書式の優先順位: IronCalc の中の番号は大きいほど勝つ。読み込みで Excel の priority を `max+1-p` に裏返す（import/conditional_formatting.rs:727）。`evaluate_conditional_formatting` の説明コメントは向きが逆。add・update は毎回新しい dxf を作り古いものを消さない。`Dxf::apply_to` は文字の色が #000000 だと重ねない。
- 入力規則: IronCalc は `<dataValidations>` を読まない。公開 API にセルの位置で数式を評価する入口が無い。

## ピボット（SH-M4-3 で確認）
- 0.9.1 はピボットの部品も workbook.xml の `<pivotCaches>` も読まない（触れているのは `src/import/styles.rs:353-354` のコメントアウトされた pivotButton の TODO だけ）。表の出力セルは普通の値として sheetData から入る。
- xf の `pivotButton` は落ちる（styles.xml は書式を変えたときしか書き換えないので害なし）。GETPIVOTDATA は無い（未対応の関数として保存値のまま）。
- IronCalc の書き出しはピボットの部品を落とす（D-038 で保存を IronCalc に任せない理由の一つ）。

## 既知の不具合（2026-11-30、SH-M5-1d で判明）
- `set_column_style`: B:C のように複数列をまとめた `<col>` の中の1列に書式を付けると、分けた後に元の書式で上書きして書式が消える（ironcalc_base-0.9.1 worksheet.rs:531）。ppew-sml の edit.rs で2回呼んで避けている。
- フォントの大きさ `sz="10.5"` は整数として読めず 11 になる（Font.sz が i32）。保存では元の XML の値を写して残す。

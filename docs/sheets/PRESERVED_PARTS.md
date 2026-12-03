# IronCalc が保持しない xlsx の部品・要素（SH-M1-3）

根拠は ironcalc 0.9.1 のソース（`~/.cargo/registry/src/*/ironcalc-0.9.1/src/`、以下 `IC/`）。読み込みは `by_name` で決まった部品だけを開き（`import/workbook.rs:16`、`import/mod.rs:43`、`import/worksheets.rs:343`）、書き出しは固定の部品一覧を新規に書く（`export/mod.rs:90-142`）。
「読む」= Model に取り込む。「保存」= IronCalc の書き出しで残るか。**PPEW は IronCalc の書き出しを使わず、元の zip を保持して変えたシートの `<c>` だけ書き換える（D-038）ので、下表の「読まない」は全て元のまま残す対象。**

| 部品・要素 | IronCalc の読み込み | IronCalc の書き出し | PPEW の扱い | 根拠（IC/） |
|---|---|---|---|---|
| グラフ（chartN.xml・drawingN.xml） | 読まない | 書かない | 元のまま | `import/worksheets.rs`、`export/mod.rs:90-142` に drawing 処理なし |
| 画像・図形（media/・drawing） | 読まない | 書かない | 元のまま | 同上 |
| ピボットテーブル（pivotTables・pivotCache） | 読まない | 書かない | 元のまま | `import/styles.rs:353`（TODO: Pivot Tables） |
| 入力規則 dataValidations | 読まない | 書かない | 元のまま（シート XML 内の要素） | `import/worksheets.rs` に該当タグなし。`export/worksheets.rs` にも無し |
| シートの autoFilter | 読まない（テーブル内のみ） | 書かない | 元のまま | `import/tables.rs:104` |
| 条件付き書式 | IronCalc が読み・評価する（cfRule・x14 拡張の dataBar/iconSet） | 書く（読めた分だけ） | **元のまま**（IronCalc の再書き出しは情報が落ちる） | `import/conditional_formatting.rs:71,200,419` |
| 定義名 definedName | 読む | 書く | workbook.xml は元のまま | `import/workbook.rs:52-65` |
| VBA（vbaProject.bin・vbaProjectSignature） | 読まない | 書かない | 元のまま・実行しない | 該当処理なし（export の部品一覧に無い） |
| コメント（commentsN.xml） | テキストと位置のみ（作者は読まない） | 書かない | 元のまま | `import/worksheets.rs:338-370`（:359 TODO） |
| VML（legacyDrawing・コメントの図形） | 読まない | 書かない | 元のまま | 該当処理なし |
| 印刷設定（pageSetup・pageMargins・headerFooter・rowBreaks・printOptions・definedName の Print_Area は名前として読む） | 読まない | 書かない | 元のまま | `import/worksheets.rs` に該当タグなし |
| ウィンドウ枠（pane） | 読む（固定行・列のみ） | 書く | 元のまま | `import/worksheets.rs:853-876` |
| 選択セル・ズーム・複数 sheetView | 読まない（sheetView は1つだけ） | 書き直す | 元のまま | `import/worksheets.rs:853-870` |
| テーマ theme1.xml | 読む（色のみ） | 固定の theme1.xml に置換 | 元のまま | `import/theme.rs:54`、`export/mod.rs:117` |
| スタイル styles.xml | 読む（fonts・fills・borders・cellXfs・numFmts・dxfs 等） | 組み直す（未対応の要素は落ちる） | 元のまま（必要なら最小の追加） | `import/styles.rs:106-437` |
| sharedStrings | 読む（書式付き文字列の装飾は落ちる） | 組み直す | 元のまま（文字列は inlineStr で追記） | `import/shared_strings.rs`、`export/mod.rs:106` |
| 結合セル・列幅・行高・タブ色・ハイパーリンク | 読む | 書く | 元のまま | `import/worksheets.rs:224,284,324,753` |
| テーブル（tableN.xml） | 読む（一部） | 書く（一部） | 元のまま | `import/tables.rs` |
| 外部リンク（externalLinks） | 読まない | 書かない | 元のまま | 該当処理なし |
| スライサー・タイムライン・カスタム XML・sheet/book の保護・calcPr・customProperties | 読まない | 書かない | 元のまま | 該当処理なし |
| sheetN.xml の extLst（x14 の条件付き書式以外） | 読まない | 書かない | 元のまま | `import/conditional_formatting.rs:71,200` だけが extLst を見る |
| date1904 | 読まない（日付がずれる） | 書かない | 元のまま（**計算は不正確**。別件） | `1904` の処理なし |
| データテーブル数式 | 開けない（`NotImplemented`） | - | 開けない | `import/sheet_data.rs:535` |
| docProps（core/app） | 読む（metadata のみ） | 書き直す | 元のまま | `export/mod.rs:94-96` |

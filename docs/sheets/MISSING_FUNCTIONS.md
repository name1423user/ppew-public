# IronCalc 0.9.1 に無い関数（SH-M2-7a）

調べ方: 主要7分類の候補（SPEC に関数名の一覧が無いため、Excel の主要な関数を記憶で並べた。**候補の網羅は要確認**）を、`Workbook` で `=NAME()` と評価し、`#NAME?` になるものを「無い」とした。`#N/IMPL!`（名前だけある）は 0 件。テストは `crates/ppew-sml/tests/functions.rs`（一覧が変わると落ちる）。

| 分類 | 調べた数 | 無い数 | 無い関数 |
|---|---|---|---|
| 数学 | 71 | 1 | AGGREGATE |
| 統計 | 88 | 0 | |
| 論理 | 19 | 0 | |
| 文字列 | 44 | 3 | JIS, PHONETIC, BAHTTEXT |
| 日付と時刻 | 25 | 0 | |
| 検索と行列 | 32 | 2 | GETPIVOTDATA, RTD |
| 配列 | 9 | 0 | |

- 無いのは計 6 個。FILTER / SORT / UNIQUE / SEQUENCE / LET / LAMBDA / XLOOKUP / TEXTJOIN / DATEDIF などはある（評価が `#NAME?` にならない。値の一致は POC-001 の実物の見本待ち）。
- 空ではないが、AGGREGATE 以外は日本語環境の文字変換・ピボット参照・RTD（外部通信）で優先度が低い。D-039 に従い、fork は AGGREGATE を足すかどうか（と実物の見本の不一致）を見て決める。RTD は外部通信になるので作らない案もある。

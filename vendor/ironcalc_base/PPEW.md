# PPEW での手直し（docs/DECISIONS.md D-172）

crates.io の `ironcalc_base` 0.9.1（MIT OR Apache-2.0、LICENSE-*）の写し。直したのは11:

- `src/expressions/utils/mod.rs` の `is_valid_a1_identifier`: 名前の1文字目を `is_ascii_alphabetic` から `is_alphabetic` にした（日本語で始まる定義された名前を計算できる）。
- `Model::pinned`（`src/model.rs`・`src/evaluation.rs` の `run_top`・`src/new_empty.rs`。`PPEW:` の印）: 指定したセルは計算せず、渡した値にする（外部参照・Web 関数・未対応の関数の保存値を、それを参照する式にも使わせる）。
- `Model::evaluate_changed`（`src/incremental.rs`。AC-009）: 変えたセルに依存する式だけを計算する。参照先が式の形から分からないもの（INDIRECT・OFFSET・乱数・日時など）は毎回計算し、複数のセルに広がる式があるブックは全部計算する。
- `Model::affected_by`（`src/incremental.rs`。D-217）: 変えたセルで値が変わりうる式を、計算せずに「必ず」と「式の形からは分からない」に分けて返す（保存で、関係のないセルの保存値を残すため）。常に #NAME? になる式（VBA の関数・式の名前の定義）は、引数だけに依存すると数える。
- `src/formatter/lexer.rs`: 表示形式の非 ASCII の文字（¥・円・年など）と `&` は、引用符が無くてもそのまま出す（前は書式の誤りになり「#VALUE!」と表示した。`PPEW:` の印）。
- `src/number_format.rs`: ロケールで意味が変わる組み込みの表示形式の番号（14・22・27〜36・50〜58）は、日本の Excel の形にする（`PPEW:` の印）。
- `src/formatter/format.rs`: 時刻は秒に丸めてから時・分・秒と日付に分ける（「11:59:60」になっていた。`PPEW:` の印）。
- `src/formatter/`: 日本語の曜日（aaa・aaaa）と和暦（g・gg・ggg・e・ee）、地域だけの指定 `[$-411]` を読む（`PPEW:` の印）。
- `OFFSET` の空欄の高さ・幅（`OFFSET(a,0,0,1,)`）は、省略と同じく参照の大きさにする（前は #REF!。`PPEW:` の印）。
- 検索の関数（VLOOKUP・HLOOKUP・LOOKUP・MATCH・XLOOKUP・XMATCH）は、列全体・行全体の参照を使っている範囲まで読む（前は 1,048,576 行を毎回読み、開くのが終わらなかった。`PPEW:` の印）。
- `src/expressions/parser/static_analysis.rs`: SUMPRODUCT・LOOKUP の引数と INDEX の配列の中（IF を除く）には `@` を足さない（`SUMPRODUCT((MONTH(A2:A13)=1)*C2:C13)` を開くと答えが変わった）。1セルを指す名前は1つの値と数える（`ROUND(名前,0)` が `=@ROUND(…)` になった）。`PPEW:` の印。
- `YEAR`・`MONTH`・`DAY` の数 0（空のセル）は、Excel と同じく 1900・1・0（前は #NUM!。`PPEW:` の印）。

ほかに除いたもの: テスト・例・作者欄（公開リポジトリの個人情報の検査に当たる例のメールアドレスを含むため）。版を上げるときは写し直して同じ直しを当てる。上流が直したらこのフォルダと `[patch.crates-io]` を消す。

- 1904年起点の日付（D-214）: `formatter::dates` の `date_scope` / `date_offset`、`WorkbookSettings::date1904`、入口の `let _date = self.date_scope();`。`EXCEL_DATE_BASE` を直接使わず `date_base()` を使う。

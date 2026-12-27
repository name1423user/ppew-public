# PPEW での手直し（docs/DECISIONS.md D-212）

crates.io の `ironcalc` 0.9.1（MIT OR Apache-2.0、LICENSE-*）の写し。直したのは1つ:

- `src/import/worksheets.rs` の `parse_reference`: シート名とセルを最後の `!` で分ける（`!` を含むシートに式があると、保存したブックが開けなかった。`PPEW:` の印）。

ほかに除いたもの: テスト・例・bin・build.rs（テストの生成だけ）・作者欄と連絡先のメールアドレス。版を上げるときは写し直して同じ直しを当てる。上流が直したらこのフォルダと `[patch.crates-io]` を消す。

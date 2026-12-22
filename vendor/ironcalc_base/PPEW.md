# PPEW での手直し（docs/DECISIONS.md D-169）

crates.io の `ironcalc_base` 0.9.1（MIT OR Apache-2.0、LICENSE-*）の写し。直したのは2つ:

- `src/expressions/utils/mod.rs` の `is_valid_a1_identifier`: 名前の1文字目を `is_ascii_alphabetic` から `is_alphabetic` にした（日本語で始まる定義された名前を計算できる）。
- `Model::pinned`（`src/model.rs`・`src/evaluation.rs` の `run_top`・`src/new_empty.rs`。`PPEW:` の印）: 指定したセルは計算せず、渡した値にする（外部参照・Web 関数・未対応の関数の保存値を、それを参照する式にも使わせる）。

ほかに除いたもの: テスト・例・作者欄（公開リポジトリの個人情報の検査に当たる例のメールアドレスを含むため）。版を上げるときは写し直して同じ直しを当てる。上流が直したらこのフォルダと `[patch.crates-io]` を消す。

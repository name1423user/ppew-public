# RTF を読む crate の候補（WR-M0-4e、2026-12-08 調べ。決定は WR-M2-4a）

条件は G-13 (2)（docs/ROADMAP.md:785）: MIT/Apache-2.0/BSD・1年以内に更新・crates.io のダウンロード最多・ネットワーク不使用。
(1) の「SPEC に書いた候補」は無し（SPEC:190 は「要確認か自作」）。(3) は自作（TBD-001、SPEC:265）。
数値の出典は `https://crates.io/api/v1/crates/<名前>`（一覧は `?q=rtf`・`?q=rtf+parser`・`?keyword=rtf` の上位。全357件は見ていない）。

## G-13 (2) の列

| crate（版） | ライセンス | 更新 | DL 累計 / 直近 | 依存（通常） | ネットワーク |
|---|---|---|---|---|---|
| anydoc 0.2.5 | MIT | 2026-11-18 | 1,675,996 / 1,380,613 | cfb csv encoding_rs flate2 log pdf-inspector quick-xml zip（rust 1.88） | **不明**（pdf-inspector の中は未確認） |
| rtf-parser 0.5.0 | MIT | 2026-11-09 | 400,865 / 230,157 | serde（既定 feature で wasm-bindgen・tsify） | 依存の一覧に通信系なし |
| rclip-rtf 0.1.0 | MIT OR Apache-2.0 | 2026-08-24 | 26,592 / 22,857 | rclip-core（任意 rclip-codepage） | 同上（rclip-core の中は未確認） |
| rtf-grimoire 0.2.1 | MIT | **2023-04（1年超）** | 23,488 / 2,174 | 未確認 | 不明 |
| rtf-parser-tt 0.7.0 | MIT | 2026-11-25 | 10,703 / 7,817 | serde、encoding_rs（既定） | 依存の一覧に通信系なし |

そのほか（DL が少ない・用途が違う）: rtf-to-html 0.1.1（1,305。HTML 変換）、scrivener-rtf 0.1.0（612）、quarb-text-rtf、yolowdoc、ebook-rs、kannadi-flow、ravenrs-word（ライセンス等は未確認）。compressed-rtf は Outlook の圧縮 RTF の展開で対象外。

## 参考の列（G-13 の条件ではない。AC-005 の日本語・AC-026 の壊れたファイル）

| crate | 形 | cp932 | 壊れた入力・上限 |
|---|---|---|---|
| anydoc | 多形式 → Markdown の変換器。RTF の書式の模型は得られない見込み | 不明 | 不明 |
| rtf-parser | 字句解析＋段落/書式のブロック | `\ansicpg` を読む行はあるが復号できるかは**不明** | README: `\bin` で落ちうる。unwrap/expect あり。深さ上限は見当たらず。表の対応は記載なし |
| rclip-rtf | クリップボード向けの部分実装 | 任意 feature `codepage`（932 の可否は不明） | `forbid(unsafe_code)`。fuzz は今後の予定。rust 1.85 |
| rtf-grimoire | 字句解析だけ | 不明 | 不明 |
| rtf-parser-tt | rtf-parser の fork。段落と表のセルを分ける | encoding_rs で 932 を復号（src/encoding.rs:22・56） | README: 壊れた入力はエラー。expect が1か所。深さ・サイズの上限の記載なし。fuzz の記載なし。`\bin` のトークンあり（挙動は未確認） |

## 根拠
- rtf-parser（commit 53bb7a88d81dce535f9129a241494b5202b883a8、https://github.com/d0rianb/rtf-parser）
  - `src/parser.rs:247` unwrap、`src/parser.rs:401` AnsiCpg、`src/document.rs:16` unwrap、`src/tokens.rs:73` expect。README の `\bin` の注意
  - 依存: https://crates.io/api/v1/crates/rtf-parser/0.5.0/dependencies
- rtf-parser-tt（commit 488655aef2993a25b7be82e13f67c81b8054da2c、https://github.com/TwelveTake-Studios/rtf-parser-tt）
  - `src/encoding.rs:22,56,89`、`src/tokens.rs:75` expect、`src/tokens.rs:223` `\bin`。README
- rclip-rtf: https://github.com/fschutt/rich-clipboard の README
- anydoc: https://crates.io/api/v1/crates/anydoc/0.2.5/dependencies 、 https://github.com/firecrawl/anydoc（README は未読）
- 行の確認は文字列検索だけ。どの crate もビルド・実行・全文の読解はしていない。

## 決めるときの論点
- 条件の「DL 最多」を字面で読むと anydoc、「RTF の解析 crate」に絞ると rtf-parser。どちらの読みかを決める必要がある。
- rtf-parser を使うなら `default-features = false` と、落ちうる箇所（AC-026）への対処、日本語の確認が要る。
- 日本語の復号は rtf-parser-tt に根拠があるが DL は少ない。
- 自作なら上限と cp932（encoding_rs は SPEC 確認済みの依存）を自分で持てる。

# PPEW Writer 実装計画

参照: SPEC.md（最終更新 2026-11-20）

- 順序: 準備 → PoC（ページ割り・往復保存・速さ）→ 表示 → 編集 → やり取り（変更履歴・コメント・目次・脚注）→ 保存と仕上げ。
- 大きいタスク（M1-T02 ページ割りなど）は着手時に分割してよい。分割したら対応表も更新する。
- 版: M0 0.1.0 → M1 0.2.0 → M2 0.3.0 → M3 0.4.0 → M4 0.5.0 → M5（MVP）1.0.0。`VERSION` と台帳を一緒に更新する。

---

## M0: 準備
終わったときの状態: 空の GPUI ウィンドウが Mac と Windows で開き、`bash scripts/check.sh` が通る。

### M0-T01: リポジトリと台帳
- 目的（技術的な目的）: 土台を作り、版番号を台帳と一致させる
- 対応: 基盤タスク / 依存: なし
- やること: agentsTemplate から `ppew-writer` を作り `/adapt`（CLAUDE.md は下書きを優先）。version-registry で台帳に 0.1.0 を登録。SPEC・PLAN を `docs/` へ。
- 完了の判定: 台帳と `VERSION` が 0.1.0 で一致、CLAUDE.md に `{{` が残っていない
- 検証コマンド: `grep -c '{{' CLAUDE.md`（0件）

### M0-T02: 公式資料の取り込みと workspace
- 目的: 古い API の使用を防ぎ、骨組みを作る
- 対応: 基盤タスク / 依存: M0-T01
- やること: fresh-docs で GPUI（固定コミット）・pulldown-cmark・ppew-core / ppew-ooxml の資料と、Word のページ割りに関する公式資料（ECMA-376 の該当部分、互換性オプション）を `docs/vendor/` へ。`ppew-wml` と `ppew-writer` crate、ダークの空ウィンドウ。
- 完了の判定: Mac と Windows で空ウィンドウが開き、`check.sh` が合格
- 検証コマンド: `bash scripts/check.sh`

## M1: PoC
終わったときの状態: POC-001〜003 の合否が `docs/PROGRESS.md` に記録されている。

### M1-T01: .docx から文書モデルへ
- 対応: POC-001 / AC-026 / 依存: M0-T02
- 関係するファイル: `crates/ppew-wml/src/model/`、`crates/ppew-wml/src/docx/`
- やること: ppew-core の上限つき読み込みを通し、段落・ラン・スタイル・番号・表・画像・セクション・ヘッダーフッター・脚注を文書モデルにする。元の XML への対応づけを保持。
- 検証コマンド: `PPEW_FIXTURES=~/ppew-fixtures/writer cargo test -p ppew-wml load_fixtures`

### M1-T02: ページ割り
- 対応: POC-001 / AC-003 / 依存: M1-T01
- 関係するファイル: `crates/ppew-wml/src/pagination/`、`tests/pagination/`
- やること: parley で段落を行に分け、禁則処理・行送り・段落前後の間隔・ウィドウとオーファン・改ページ・表の分割・脚注の配置・段組みを Word の規則で計算。見本10個の Word の改ページ位置を JSON に記録し比較テストを作る。
- 検証コマンド: `PPEW_FIXTURES=~/ppew-fixtures/writer cargo test -p ppew-wml pagination_match`

### M1-T03: 往復保存
- 対応: POC-002 / AC-020(a) / 依存: M1-T01
- 関係するファイル: `crates/ppew-wml/src/save/`、`tests/roundtrip.rs`
- 検証コマンド: `PPEW_FIXTURES=~/ppew-fixtures/writer cargo test --test roundtrip`

### M1-T04: 表示と速さ
- 対応: POC-003 / AC-001 / 依存: M1-T02
- 関係するファイル: `crates/ppew-writer/src/page_view/`、`src/bin/bench-open.rs`
- やること: 1ページ目を最優先でページ割りして描き、残りは後から計算。開く時間の計測ツール。
- 検証コマンド: `cargo run --release --bin bench-open -- ~/ppew-fixtures/writer/30pages.docx`

### M1-T05: PoC の判定
- 対応: POC-001〜003 / 依存: M1-T02〜T04
- やること: 結果を記録。不合格があれば、ずれの原因の分類と代わりの案をまとめて、るりあに判断を仰ぐ。合格なら 0.2.0。
- 検証コマンド: なし（記録の確認）

## M2: 表示
終わったときの状態: すべての形式を開いて正しく表示し、PDF に書き出せる。

### M2-T01: 各形式の読み込み
- 対応: AC-004 / AC-005 / AC-018 / AC-026 / AC-027 / 依存: M1-T05
- やること: .doc（office_oxide）、.docm（マクロ保持）、.rtf（TBD-001 を決めて実装）、.txt（文字コード判定）、.md（pulldown-cmark）、縦書きの表示。
- 検証コマンド: `cargo test -p ppew-wml formats security`

### M2-T02: 編集画面の骨組み
- 対応: AC-031 / AC-024（表示と移動）/ 依存: M1-T04
- やること: 道具バー・見出し一覧・ページ・吹き出しの余白・右パネル・下の情報欄、ダーク、幅1280未満で左右を畳む、起動画面。
- 検証コマンド: `cargo test -p ppew-writer ui_layout`

### M2-T03: 表示の再現度
- 対応: AC-003 / AC-011（表示）/ AC-025（フォント）/ AC-028 / 依存: M2-T01
- やること: ヘッダーフッター・段組み・画像の折り返し・フィールドの計算（ページ番号・総ページ数・日付）・無いフォントの通知・外部参照を確認してからだけにする・ずれる可能性の通知。
- 検証コマンド: `cargo test -p ppew-wml pagination_match fields external_refs`

### M2-T04: PDF 書き出し
- 対応: AC-022 / 依存: M2-T03
- 検証コマンド: `cargo test -p ppew-writer pdf_export`

### M2-T05: Windows 対応と速さ
- 対応: AC-002 / 依存: M2-T02
- 検証コマンド: Windows で `bench-open`

## M3: 編集
終わったときの状態: 書く・直す・書式・スタイル・表・画像・ページ設定・検索置換ができ、元に戻せる。

### M3-T01: 編集操作と元に戻す
- 対応: AC-025（元に戻す）/ 依存: M2-T02
- やること: すべての編集を操作として適用し逆操作で戻す（200回）。編集した段落から後ろだけページ割りを計算し直す。
- 検証コマンド: `cargo test -p ppew-wml edit_undo incremental_pagination`

### M3-T02: 文字の入力と書式
- 対応: AC-006 / AC-007 / AC-029 / AC-032 / 依存: M3-T01
- 検証コマンド: `cargo test -p ppew-writer text_input` ＋ 手動で IME

### M3-T03: スタイルと箇条書き・番号
- 対応: AC-008 / 依存: M3-T02
- 検証コマンド: `cargo test -p ppew-wml styles numbering`

### M3-T04: 表と画像
- 対応: AC-009 / AC-010 / 依存: M3-T02
- 検証コマンド: `cargo test -p ppew-wml table_edit image_wrap`

### M3-T05: ページ設定・ヘッダーフッター・段組み・セクション
- 対応: AC-011 / 依存: M3-T02
- 検証コマンド: `cargo test -p ppew-wml sections`

### M3-T06: 検索と置換
- 対応: AC-012 / 依存: M3-T01
- 検証コマンド: `cargo test -p ppew-wml find_replace`

### M3-T07: 右パネル・コマンド検索・見出しのドラッグ
- 対応: AC-023 / AC-024 / 依存: M3-T03
- 検証コマンド: `cargo test -p ppew-writer inspector command_palette outline_drag`

### M3-T08: 閲覧モード（Reader）
- 対応: AC-033 / 依存: M3-T07
- やること: 編集モードと閲覧モードの切り替え（⌘⇧R / Ctrl+Shift+R、道具バーのボタン、コマンド検索にも登録）。閲覧モードでは道具バーと右パネルを隠し、入力を編集に渡さず、自動保存を止める。見出し一覧（目次）とページだけを表示。連続スクロール／見開きの切り替え、ズーム、全文検索。吹き出しは表示だけ。
- 検証コマンド: `cargo test -p ppew-writer reader_mode`

## M4: やり取り
終わったときの状態: 変更履歴・コメント・目次・脚注・Markdown 書き出しが使える。

### M4-T01: 変更履歴
- 対応: AC-013 / AC-014 / 依存: M3-T06
- 検証コマンド: `cargo test -p ppew-wml revisions`

### M4-T02: コメント
- 対応: AC-015 / 依存: M3-T01
- 検証コマンド: `cargo test -p ppew-wml comments`

### M4-T03: 目次とフィールドの更新
- 対応: AC-016 / 依存: M3-T03
- 検証コマンド: `cargo test -p ppew-wml toc fields`

### M4-T04: 脚注と文末脚注
- 対応: AC-017 / 依存: M3-T02
- 検証コマンド: `cargo test -p ppew-wml footnotes`

### M4-T05: Markdown の書き出し
- 対応: AC-019 / 依存: M2-T01
- 検証コマンド: `cargo test -p ppew-wml markdown_roundtrip`

## M5: 保存と仕上げ（MVP 完成）

### M5-T01: 編集した内容の保存
- 対応: AC-020 / 依存: M4-T01〜T05
- 検証コマンド: `cargo test --test roundtrip`

### M5-T02: 自動保存・控え・外での変更・既定アプリ
- 対応: AC-021 / AC-025 / 依存: M5-T01
- やること: Slides と同じ方式（ppew-core に共通化）。既定アプリ登録の手順を README に（実行は人間）。
- 検証コマンド: `cargo test -p ppew-writer autosave_atomic external_change`

### M5-T03: 速さとメモリの仕上げ
- 対応: AC-001 / AC-002 / AC-029 / AC-030 / 依存: M5-T02
- 検証コマンド: `bench-open` / 入力の計測 / OS の計測ツール

### M5-T04: MVP の判定と 1.0.0
- 対応: 全 AC / 依存: M5-T01〜T03
- やること: AC-001〜033 を確認し `docs/CHECKS.md` を更新。`/preflight`。`docs/WORD_PARITY.md` を作る。1.0.0 にして台帳を更新。
- 検証コマンド: `bash scripts/check.sh` ＋ end-to-end 手順

---

## MVP のあと（Word と同等までの続き）

この計画は MVP までの順番。MVP の完成後も、SPEC.md 3章の段階表（第2〜第5段階）の順に Word の編集機能をすべて追加していく。「後回し」は「やらない」ではない。

- 各段階の始めに、その段階の SPEC（受け入れ条件）と PLAN（マイルストーンとタスク）を、この形式で追記してから実装する。
- 進み具合は `docs/WORD_PARITY.md`（M5-T04 で作る）で管理し、段階を終えるたびに更新する。
- 版: MVP が 1.0.0。各段階の完了で 2.0.0、3.0.0 … と上げる（途中の節目は小さい番号を上げる）。

| 段階 | 中身 | 版の目安 |
|---|---|---|
| 第2段階 | SPEC 3章の第2段階 | 2.0.0 |
| 第3段階 | SPEC 3章の第3段階 | 3.0.0 |
| 第4段階 | SPEC 3章の第4段階 | 4.0.0 |
| 第5段階 | SPEC 3章の第5段階（Word と同等の達成） | 5.0.0 |
| 画面を先に（D-156） | 共通の部品 UI-1、このアプリの画面 UI-2、14案の画面 UI-6。ROADMAP 1章「★ 画面を先に作る」（MVP の残りより先） | 節目ごとに小さい番号 |
| 使い勝手（D-155） | `docs/UX-IDEAS.md` の UX-01〜04（共通）と UX-10、UX-11、UX-12。順番は ROADMAP 1章「使い勝手の追加」。AC とタスクは着手時に足す | 節目ごとに小さい番号 |

### UI-2x: 書き出しの形式（AC-034）
- 検証コマンド: `cargo test -p ppew-wml export` / `cargo test -p ppew-writer export_`
- 見開きの余白（AC-035）: `cargo test -p ppew-wml --test mirror_margins`

### UX-02: 出す前の点検の中身（AC-036、画面なし）
- `ppew_wml::check::check(doc, package, installed_fonts)`。本文（表の中を含む）が対象。
- 検証コマンド: `cargo test -p ppew-wml --test check` / `cargo test -p ppew-wml --lib check::`

### UX-04: なんでも打てる検索
- 対応: AC-037。`crates/ppew-ui/src/quick.rs`（打った文字の解析）と `command_palette.rs` の `update_quick`、`crates/ppew-writer` の候補・試し・実行。
- 検証コマンド: `cargo test -p ppew-ui quick`、`cargo test -p ppew-writer quick`
- 手動確認: 日本語入力で「文字 48」「朱」を打つ操作（Mac）。

## 対応表

| AC / POC | タスク |
|---|---|
| POC-001 | M1-T01, M1-T02, M1-T05 |
| POC-002 | M1-T03, M1-T05 |
| POC-003 | M1-T04, M1-T05 |
| AC-001 | M1-T04, M5-T03 |
| AC-002 | M2-T05, M5-T03 |
| AC-003 | M1-T02, M2-T03 |
| AC-004 | M2-T01 |
| AC-005 | M2-T01 |
| AC-006 | M3-T02 |
| AC-007 | M3-T02 |
| AC-008 | M3-T03 |
| AC-009 | M3-T04 |
| AC-010 | M3-T04 |
| AC-011 | M2-T03, M3-T05 |
| AC-012 | M3-T06 |
| AC-013 | M4-T01 |
| AC-014 | M4-T01 |
| AC-015 | M4-T02 |
| AC-016 | M4-T03 |
| AC-017 | M4-T04 |
| AC-018 | M2-T01 |
| AC-019 | M4-T05 |
| AC-020 | M1-T03, M5-T01 |
| AC-021 | M5-T02 |
| AC-022 | M2-T04 |
| AC-023 | M3-T07 |
| AC-024 | M2-T02, M3-T07 |
| AC-025 | M2-T03, M3-T01, M5-T02 |
| AC-026 | M1-T01, M2-T01 |
| AC-027 | M2-T01 |
| AC-028 | M2-T03 |
| AC-029 | M3-T02, M5-T03 |
| AC-030 | M5-T03 |
| AC-031 | M2-T02 |
| AC-032 | M3-T02 |
| AC-033 | M3-T08 |
| AC-034 | UI-2x |
| AC-035 | UI-2x |
| AC-036 | UX-02 |
| AC-037 | UX-04 |
| 基盤 | M0-T01, M0-T02 |

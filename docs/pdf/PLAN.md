# PPEW PDF 実装計画

参照: SPEC.md（最終更新 2026-11-20）

- 順序: 準備 → PoC（表示・追記保存と署名・文字の編集・OCR）→ 読む → 書き込む → 署名・ページ・文字・OCR → 保存と仕上げ。
- 大きいタスク（M4-T03 文字の編集など）は着手時に分割してよい。分割したら対応表も更新する。
- 版: M0 0.1.0 → M1 0.2.0 → M2 0.3.0 → M3 0.4.0 → M4 0.5.0 → M5（MVP）1.0.0。`VERSION` と台帳を一緒に更新する。

---

## M0: 準備
終わったときの状態: 空の GPUI ウィンドウが Mac と Windows で開き、`bash scripts/check.sh` が通る。

### M0-T01: リポジトリと台帳
- 目的（技術的な目的）: 土台を作り、版番号を台帳と一致させる
- 対応: 基盤タスク / 依存: なし
- やること: agentsTemplate から `ppew-pdf` を作り `/adapt`（CLAUDE.md は下書きを優先）。version-registry で台帳に 0.1.0 を登録。SPEC・PLAN を `docs/` へ。
- 完了の判定: 台帳と `VERSION` が 0.1.0 で一致、CLAUDE.md に `{{` が残っていない
- 検証コマンド: `grep -c '{{' CLAUDE.md`（0件）

### M0-T02: 公式資料の取り込みと workspace
- 目的: 古い API の使用を防ぎ、骨組みを作る
- 対応: 基盤タスク / 依存: M0-T01
- やること: fresh-docs で GPUI（固定コミット）・hayro・lopdf・電子署名の候補クレート・Vision と Windows.Media.Ocr の資料、PDF の仕様（ISO 32000 の注釈・フォーム・署名・追記保存の章）を `docs/vendor/` へ。3つの crate とダークの空ウィンドウ。
- 完了の判定: Mac と Windows で空ウィンドウが開き、`check.sh` が合格
- 検証コマンド: `bash scripts/check.sh`

## M1: PoC
終わったときの状態: POC-001〜004 の合否が `docs/PROGRESS.md` に記録されている。

### M1-T01: 上限つきの読み込みと表示
- 対応: POC-001 / AC-001 / AC-025 / 依存: M0-T02
- 関係するファイル: `crates/ppew-pdfcore/src/load/`、`crates/ppew-pdf/src/page_view/`、`src/bin/bench-open.rs`
- やること: hayro で解釈し、描画を ppew-core の描画命令の一覧に流して GPUI に表示。解析の上限、1ページ目を最優先、開く時間の計測。
- 検証コマンド: `cargo run --release --bin bench-open -- ~/ppew-fixtures/pdf/100pages.pdf` / `cargo test -p ppew-pdfcore load_security`

### M1-T02: 追記保存
- 対応: POC-002 / AC-019 / 依存: M1-T01
- 関係するファイル: `crates/ppew-pdfcore/src/save/`
- やること: lopdf で注釈を1つ足して追記保存。先頭のバイト列が変わらないことのテスト。
- 検証コマンド: `PPEW_FIXTURES=~/ppew-fixtures/pdf cargo test -p ppew-pdfcore incremental_save`

### M1-T03: 電子署名の作成と検証
- 対応: POC-002 / AC-010 / AC-011 / 依存: M1-T02
- 関係するファイル: `crates/ppew-pdfcore/src/signature/`
- やること: TBD-001 を決め、自作の証明書で署名欄を作って署名、既存の署名の検証。
- 検証コマンド: `cargo test -p ppew-pdfcore signature` ＋ Acrobat で手動確認

### M1-T04: 段落内の文字の編集
- 対応: POC-003 / AC-016 / AC-017 / 依存: M1-T01
- 関係するファイル: `crates/ppew-pdfcore/src/text_edit/`
- やること: 文字の並びから段落を推定し、段落内で文字を足して流し込み直す。部分化フォントに無い文字は代わりのフォントを埋め込む。
- 検証コマンド: `PPEW_FIXTURES=~/ppew-fixtures/pdf cargo test -p ppew-pdfcore text_edit_poc`

### M1-T05: OCR
- 対応: POC-004 / AC-018 / 依存: M1-T01
- 関係するファイル: `crates/ppew-ocr/`
- やること: Mac は Vision、Windows は Windows.Media.Ocr で認識し、見えない文字の層をページに足す。
- 検証コマンド: Mac と Windows で `cargo test -p ppew-ocr ocr_japanese`

### M1-T06: PoC の判定
- 対応: POC-001〜004 / 依存: M1-T01〜T05
- やること: 結果を記録。不合格があれば原因と代わりの案をまとめて、るりあに判断を仰ぐ。合格なら 0.2.0。
- 検証コマンド: なし（記録の確認）

## M2: 読む
終わったときの状態: どの PDF も正しく速く読め、検索・しおり・閲覧モードが使える。

### M2-T01: 編集画面の骨組み
- 対応: AC-029 / 依存: M1-T06
- やること: 道具バー・ページ一覧としおり・中央・右パネル、ダーク、幅1280未満で左右を畳む、起動画面。
- 検証コマンド: `cargo test -p ppew-pdf ui_layout`

### M2-T02: 表示の再現度と速さ
- 対応: AC-003 / AC-028 / 依存: M2-T01
- やること: 低解像度で先に出してから描き直す、ページのキャッシュ、単ページ・連続・見開き、ズーム。
- 検証コマンド: `cargo test -p ppew-pdf render_cache` ＋ 手動比較

### M2-T03: 検索・しおり・移動
- 対応: AC-004 / AC-005 / 依存: M2-T01
- 検証コマンド: `cargo test -p ppew-pdfcore search outline`

### M2-T04: パスワード付き PDF と権限
- 対応: AC-006 / 依存: M1-T01
- 検証コマンド: `cargo test -p ppew-pdfcore encrypted`

### M2-T05: 閲覧モード（Reader）
- 対応: AC-024 / 依存: M2-T03
- やること: 編集モードと閲覧モードの切り替え（⌘⇧R / Ctrl+Shift+R、道具バー、コマンド検索）。閲覧モードでは道具バーと右パネルを隠し、変更と自動保存を止める。
- 検証コマンド: `cargo test -p ppew-pdf reader_mode`

### M2-T06: リンク・アクション・添付ファイル
- 対応: AC-026 / AC-027 / 依存: M2-T01
- 検証コマンド: `cargo test -p ppew-pdfcore actions attachments`

### M2-T07: Windows 対応と速さ
- 対応: AC-002 / 依存: M2-T02
- 検証コマンド: Windows で `bench-open`

## M3: 書き込む
終わったときの状態: 注釈とフォーム記入ができ、元に戻せる。

### M3-T01: 編集操作と元に戻す
- 対応: AC-023（元に戻す）/ 依存: M2-T01
- 検証コマンド: `cargo test -p ppew-pdfcore edit_undo`

### M3-T02: 注釈
- 対応: AC-007 / AC-030 / 依存: M3-T01
- 検証コマンド: `cargo test -p ppew-pdfcore annotations` ＋ Acrobat とブラウザで確認

### M3-T03: フォームの記入
- 対応: AC-008 / AC-009 / 依存: M3-T01
- 検証コマンド: `cargo test -p ppew-pdfcore acroform no_javascript`

### M3-T04: 右パネルとコマンド検索
- 対応: AC-022 / 依存: M3-T02
- 検証コマンド: `cargo test -p ppew-pdf inspector command_palette`

## M4: 署名・ページ・文字・OCR
終わったときの状態: 電子署名・手書き署名・ページ操作・文字の編集・OCR が画面から使える。

### M4-T01: 署名の画面
- 対応: AC-010 / AC-011 / AC-012 / AC-013 / 依存: M1-T03, M3-T04
- やること: 証明書の選択とパスワード入力（キーチェーンへの保存は選択式）、署名の見た目、手書き・画像の署名の登録と配置、検証結果の表示。
- 検証コマンド: `cargo test -p ppew-pdf signature_ui` ＋ Acrobat で確認

### M4-T02: ページ操作・結合・分割
- 対応: AC-014 / AC-015 / AC-020 / 依存: M3-T01
- 検証コマンド: `cargo test -p ppew-pdfcore page_ops merge_split`

### M4-T03: 文字の編集の画面
- 対応: AC-016 / AC-017 / AC-030 / 依存: M1-T04, M3-T04
- 検証コマンド: `cargo test -p ppew-pdfcore text_edit` ＋ Acrobat で確認

### M4-T04: OCR の画面
- 対応: AC-018 / 依存: M1-T05, M3-T04
- 検証コマンド: `cargo test -p ppew-ocr` ＋ 手動

## M5: 保存と仕上げ（MVP 完成）

### M5-T01: 保存方式の切り替え
- 対応: AC-019 / AC-020 / 依存: M4-T01〜T04
- やること: 注釈・フォーム・署名は追記保存、作りが変わる操作は書き直し保存と署名の警告。
- 検証コマンド: `cargo test -p ppew-pdfcore save_modes`

### M5-T02: 自動保存・控え・外での変更・既定アプリ
- 対応: AC-021 / AC-023 / 依存: M5-T01
- やること: 他の PPEW アプリと同じ方式（ppew-core に共通化）。既定アプリ登録の手順を README に（実行は人間）。
- 検証コマンド: `cargo test -p ppew-pdf autosave_atomic external_change`

### M5-T03: 速さとメモリの仕上げ
- 対応: AC-001 / AC-002 / AC-003 / AC-004 / AC-028 / AC-030 / 依存: M5-T02
- 検証コマンド: `bench-open` / 各種計測 / OS の計測ツール

### M5-T04: MVP の判定と 1.0.0
- 対応: 全 AC / 依存: M5-T01〜T03
- やること: AC-001・AC-002・AC-003・AC-004・AC-005・AC-006・AC-007・AC-008・AC-009・AC-010・AC-011・AC-012・AC-013・AC-014・AC-015・AC-016・AC-017・AC-018・AC-019・AC-020・AC-021・AC-022・AC-023・AC-024・AC-025・AC-026・AC-027・AC-028・AC-029・AC-030 を確認し `docs/CHECKS.md` を更新。`/preflight`。`docs/ACROBAT_PARITY.md` を作る。1.0.0 にして台帳を更新。
- 検証コマンド: `bash scripts/check.sh` ＋ end-to-end 手順

---

### UX-01: 前の版をのぞく
- 対応: AC-031・AC-032・AC-033・AC-034。`crates/ppew-pdf/src/versions_ui.rs`（違いと画面）。目盛りと「この時／いま」は `ppew_ui::versions`。
- 検証コマンド: `cargo test -p ppew-pdf versions`
- 手動確認: 確認の問い・署名の知らせ・「写しとして開く」の保存先の選択画面（Mac）、大きい PDF で比べる待ち時間（500ページより後ろは比べない）。

### UX-04: なんでも打てる検索
- 対応: AC-035。`crates/ppew-ui/src/quick.rs`（打った文字の解析）と `command_palette.rs` の `update_quick`、`crates/ppew-pdf` の候補・試し・実行。
- 検証コマンド: `cargo test -p ppew-ui quick`、`cargo test -p ppew-pdf palette`
- 手動確認: 日本語入力で「文字 48」「朱」を打つ操作（Mac）。

## MVP のあと（Acrobat と同等までの続き）

この計画は MVP までの順番。MVP の完成後も、SPEC.md 3章の段階表（第2〜第5段階）の順に Acrobat の編集機能をすべて追加していく。「後回し」は「やらない」ではない。

- 各段階の始めに、その段階の SPEC（受け入れ条件）と PLAN（マイルストーンとタスク）を、この形式で追記してから実装する。
- 進み具合は `docs/ACROBAT_PARITY.md`（M5-T04 で作る）で管理し、段階を終えるたびに更新する。
- 版: MVP が 1.0.0。各段階の完了で 2.0.0、3.0.0 … と上げる。

| 段階 | 中身 | 版の目安 |
|---|---|---|
| 第2段階 | SPEC 3章の第2段階 | 2.0.0 |
| 第3段階 | SPEC 3章の第3段階 | 3.0.0 |
| 第4段階 | SPEC 3章の第4段階 | 4.0.0 |
| 第5段階 | SPEC 3章の第5段階（Acrobat と同等の達成） | 5.0.0 |
| 画面を先に（D-156） | 共通の部品 UI-1、このアプリの画面 UI-5、14案の画面 UI-6。ROADMAP 1章「★ 画面を先に作る」（MVP の残りより先） | 節目ごとに小さい番号 |
| 使い勝手（D-155） | `docs/UX-IDEAS.md` の UX-01〜04（共通）と UX-13、UX-14（UX-10 も PDF のフォームで使う）。順番は ROADMAP 1章「使い勝手の追加」。AC とタスクは着手時に足す | 節目ごとに小さい番号 |

## 対応表

| AC / POC | タスク |
|---|---|
| POC-001 | M1-T01, M1-T06 |
| POC-002 | M1-T02, M1-T03, M1-T06 |
| POC-003 | M1-T04, M1-T06 |
| POC-004 | M1-T05, M1-T06 |
| AC-001 | M1-T01, M5-T03 |
| AC-002 | M2-T07, M5-T03 |
| AC-003 | M2-T02, M5-T03 |
| AC-004 | M2-T03, M5-T03 |
| AC-005 | M2-T03 |
| AC-006 | M2-T04 |
| AC-007 | M3-T02 |
| AC-008 | M3-T03 |
| AC-009 | M3-T03 |
| AC-010 | M1-T03, M4-T01 |
| AC-011 | M1-T03, M4-T01 |
| AC-012 | M4-T01 |
| AC-013 | M4-T01 |
| AC-014 | M4-T02 |
| AC-015 | M4-T02 |
| AC-016 | M1-T04, M4-T03 |
| AC-017 | M1-T04, M4-T03 |
| AC-018 | M1-T05, M4-T04 |
| AC-019 | M1-T02, M5-T01 |
| AC-020 | M4-T02, M5-T01 |
| AC-021 | M5-T02 |
| AC-022 | M3-T04 |
| AC-023 | M3-T01, M5-T02 |
| AC-024 | M2-T05 |
| AC-025 | M1-T01 |
| AC-026 | M2-T06 |
| AC-027 | M2-T06 |
| AC-028 | M2-T02, M5-T03 |
| AC-029 | M2-T01 |
| AC-030 | M3-T02, M4-T03, M5-T03 |
| AC-031・AC-032・AC-033・AC-034 | UX-01 |
| AC-035 | UX-04 |
| 基盤 | M0-T01, M0-T02 |

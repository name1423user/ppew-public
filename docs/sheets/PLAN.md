# PPEW Sheets 実装計画

参照: SPEC.md（最終更新 2026-11-20）

- 順序: 準備 → PoC（計算の一致・往復保存・速さ）→ 表示と計算 → 編集 → 分析（グラフ・ピボット）→ 保存と仕上げ。
- 大きいタスクは着手時に分割してよい。分割したら対応表も更新する。
- 版: M0 0.1.0 → M1 0.2.0 → M2 0.3.0 → M3 0.4.0 → M4 0.5.0 → M5（MVP）1.0.0。`VERSION` と台帳を一緒に更新する。

---

## M0: 準備
終わったときの状態: 空の GPUI ウィンドウが Mac と Windows で開き、`bash scripts/check.sh` が通る。

### M0-T01: リポジトリと台帳
- 目的（技術的な目的）: 土台を作り、版番号を台帳と一致させる
- 対応: 基盤タスク / 依存: なし
- やること: agentsTemplate から `ppew-sheets` を作り `/adapt`（CLAUDE.md は下書きを優先）。version-registry で台帳に 0.1.0 を登録。SPEC・PLAN を `docs/` へ。
- 完了の判定: 台帳と `VERSION` が 0.1.0 で一致、CLAUDE.md に `{{` が残っていない
- 検証コマンド: `grep -c '{{' CLAUDE.md`（0件）

### M0-T02: 公式資料の取り込みと workspace
- 目的: 古い API の使用を防ぎ、骨組みを作る
- 対応: 基盤タスク / 依存: M0-T01
- やること: fresh-docs で IronCalc・GPUI（固定コミット）・ppew-core の資料を `docs/vendor/` へ。`ppew-sml` と `ppew-sheets` crate を作り、ppew-core を git 依存で追加（TBD-001）。ダークの空ウィンドウ。
- 完了の判定: Mac と Windows で空ウィンドウが開き、`check.sh` が合格
- 検証コマンド: `bash scripts/check.sh`

## M1: PoC
終わったときの状態: POC-001〜003 の合否が `docs/PROGRESS.md` に記録されている。

### M1-T01: IronCalc の計算一致
- 対応: POC-001 / AC-008 / 依存: M0-T02
- 関係するファイル: `crates/ppew-sml/src/engine/`、`tests/calc_match.rs`
- やること: 見本10個を IronCalc で読み再計算し、Excel の保存値と全数式セルを比べるテスト。不一致を関数ごとに集計して記録。
- 検証コマンド: `PPEW_FIXTURES=~/ppew-fixtures/sheets cargo test --test calc_match`

### M1-T02: 往復保存
- 対応: POC-002 / AC-024(a) / 依存: M0-T02
- 関係するファイル: `crates/ppew-sml/src/save/`、`tests/roundtrip.rs`
- やること: IronCalc が保持しない部品（グラフ・ピボット・入力規則・条件付き書式・名前など）を ppew-ooxml で読み込み時のまま書き戻す。部品と XML 要素の比較テスト。
- 検証コマンド: `PPEW_FIXTURES=~/ppew-fixtures/sheets cargo test --test roundtrip`

### M1-T03: 表の描画と速さ
- 対応: POC-003 / AC-001 / AC-003 / 依存: M0-T02
- 関係するファイル: `crates/ppew-sheets/src/grid/`、`src/bin/bench-open.rs`
- やること: 見えている範囲だけを描く表（行番号・列記号・値・基本の書式）。開く時間とスクロールの計測ツール。
- 検証コマンド: `cargo run --release --bin bench-open -- ~/ppew-fixtures/sheets/5000rows.xlsx`

### M1-T04: PoC の判定
- 対応: POC-001〜003 / 依存: M1-T01〜T03
- やること: 結果を記録。不合格があれば原因と代わりの案（TBD-002）をまとめて、るりあに判断を仰ぐ。合格なら 0.2.0。
- 検証コマンド: なし（記録の確認）

## M2: 表示と計算
終わったときの状態: すべての形式を開いて正しく表示・計算でき、PDF に書き出せる。

### M2-T01: 安全な読み込みと各形式
- 対応: AC-004 / AC-005 / AC-029 / AC-030 / 依存: M1-T04
- やること: ppew-core の上限つき読み込みを通す。.xls（office_oxide）、.xlsm（マクロ保持）、CSV / TSV（文字コード判定、数式として評価しない）、CSV 保存の警告。
- 検証コマンド: `cargo test -p ppew-sml formats security`

### M2-T02: 編集画面の骨組み
- 対応: AC-034 / 依存: M1-T03
- やること: 道具バー・数式バー・表・シートタブ・合計表示・右パネルの枠、ダーク、幅1280未満で右パネルを畳む、起動画面。
- 検証コマンド: `cargo test -p ppew-sheets ui_layout` ＋ 手動

### M2-T03: 書式の表示と条件付き書式の表示
- 対応: AC-011（表示）/ AC-017（表示）/ AC-028（フォント）/ 依存: M2-T02
- やること: 数値の形式・フォント・色・罫線・結合・配置・折り返し・条件付き書式の描画。無いフォントの代わりと通知。
- 検証コマンド: `cargo test -p ppew-sheets render_format`

### M2-T04: 主要7分類の関数
- 対応: AC-008 / AC-009 / AC-010 / AC-031 / 依存: M1-T04
- やること: IronCalc に無い主要7分類の関数を足す（fork か上流へ提案。方法は `docs/DECISIONS.md` に記録）。依存セルだけの再計算、循環参照の警告、外部参照と Web 関数は確認してからだけ。未対応の関数は保存値を表示して印。
- 検証コマンド: `cargo test --test calc_match` / `cargo test -p ppew-sml functions`

### M2-T05: PDF 書き出し
- 対応: AC-026 / 依存: M2-T03
- やること: 印刷設定（用紙・向き・印刷範囲・拡大縮小）に従うページ分割と、ppew-core での PDF 出力。
- 検証コマンド: `cargo test -p ppew-sheets pdf_export`

### M2-T06: Windows 対応と速さ
- 対応: AC-002 / 依存: M2-T02
- 検証コマンド: Windows で `bench-open`

## M3: 編集
終わったときの状態: Excel と同じ操作で入力・書式・行列とシートの操作・コピー貼り付け・並べ替え・フィルターができ、元に戻せる。

### M3-T01: 編集操作と元に戻す
- 対応: AC-028（元に戻す）/ 依存: M2-T02
- やること: すべての編集を操作として適用し逆操作で戻す（200回）。変更箇所を保存に伝える。
- 検証コマンド: `cargo test -p ppew-sml edit_undo`

### M3-T02: セルの入力と数式の入力
- 対応: AC-006 / AC-007 / AC-032 / 依存: M3-T01
- やること: Excel と同じキー操作、IME、数式入力中の参照選択、F4、関数の候補と引数の説明。
- 検証コマンド: `cargo test -p ppew-sheets cell_input formula_input` ＋ 手動で IME

### M3-T03: 書式の編集と右パネル
- 対応: AC-011 / AC-027（右パネル）/ 依存: M3-T01
- 検証コマンド: `cargo test -p ppew-sheets format_edit inspector`

### M3-T04: 行・列・シートの操作
- 対応: AC-012 / 依存: M3-T01
- 検証コマンド: `cargo test -p ppew-sml structure_edit`

### M3-T05: コピー貼り付けとオートフィル
- 対応: AC-013 / AC-014 / 依存: M3-T02
- 検証コマンド: `cargo test -p ppew-sml clipboard autofill`

### M3-T06: 並べ替え・フィルター・検索と置換・枠の固定
- 対応: AC-015 / AC-016 / AC-018 / 依存: M3-T01
- 検証コマンド: `cargo test -p ppew-sml sort_filter find_replace freeze`

### M3-T07: 条件付き書式と入力規則の編集
- 対応: AC-017 / AC-019 / 依存: M3-T03
- 検証コマンド: `cargo test -p ppew-sml conditional_format validation`

### M3-T08: コマンド検索
- 対応: AC-027 / 依存: M3-T03
- 検証コマンド: `cargo test -p ppew-sheets command_palette`

### M3-T09: 閲覧モード（Reader）
- 対応: AC-035 / 依存: M3-T08
- やること: 編集モードと閲覧モードの切り替え（⌘⇧R / Ctrl+Shift+R、道具バーのボタン、コマンド検索にも登録）。閲覧モードでは道具バーと右パネルを隠し、入力を編集に渡さず、自動保存を止める。表を画面いっぱいに表示（数式バーは残す）。シートの切り替え、ズーム、全文検索、ウィンドウ枠の固定はそのまま。
- 検証コマンド: `cargo test -p ppew-sheets reader_mode`

## M4: 分析
終わったときの状態: グラフとピボットテーブルを作って編集・更新できる。

### M4-T01: グラフの表示
- 対応: AC-020（表示）/ AC-021 / 依存: M2-T03
- やること: 棒・折れ線・円・散布図・面の描画（ppew-core の chart を共用）、値の変更への追従、未対応の種類は枠。
- 検証コマンド: `cargo test -p ppew-sml chart_render`

### M4-T02: グラフの作成と編集
- 対応: AC-020 / 依存: M4-T01, M3-T03
- 検証コマンド: `cargo test -p ppew-sml chart_edit_roundtrip`

### M4-T03: ピボットテーブルの集計エンジン
- 対応: AC-022 / AC-023 / 依存: M3-T01
- 関係するファイル: `crates/ppew-sml/src/pivot/`
- やること: ピボットのキャッシュと定義の読み書き、行・列・値・フィルターでの集計、「更新」。
- 検証コマンド: `cargo test -p ppew-sml pivot`

### M4-T04: ピボットの画面
- 対応: AC-022 / 依存: M4-T03
- やること: 右パネルにフィールド一覧、ドラッグで行・列・値・フィルターへ。
- 検証コマンド: `cargo test -p ppew-sheets pivot_ui` ＋ Excel で確認

## M5: 保存と仕上げ（MVP 完成）

### M5-T01: 編集した内容の保存
- 対応: AC-024 / 依存: M4-T04
- 検証コマンド: `cargo test --test roundtrip`

### M5-T02: 自動保存・控え・外での変更・既定アプリ
- 対応: AC-025 / AC-028 / 依存: M5-T01
- やること: Slides と同じ方式（ppew-core に共通化できるものは共通化）。既定アプリ登録の手順を README に書く（実行は人間）。
- 検証コマンド: `cargo test -p ppew-sheets -- autosave_atomic external_change`

### M5-T03: 速さとメモリの仕上げ
- 対応: AC-001 / AC-002 / AC-003 / AC-009 / AC-032 / AC-033 / 依存: M5-T02
- 検証コマンド: `bench-open` / スクロールと再計算の計測 / OS の計測ツール

### M5-T04: MVP の判定と 1.0.0
- 対応: 全 AC / 依存: M5-T01〜T03
- やること: AC-001・AC-002・AC-003・AC-004・AC-005・AC-006・AC-007・AC-008・AC-009・AC-010・AC-011・AC-012・AC-013・AC-014・AC-015・AC-016・AC-017・AC-018・AC-019・AC-020・AC-021・AC-022・AC-023・AC-024・AC-025・AC-026・AC-027・AC-028・AC-029・AC-030・AC-031・AC-032・AC-033・AC-034・AC-035 を確認し `docs/CHECKS.md` を更新。`/preflight`。`docs/EXCEL_PARITY.md` を作る。1.0.0 にして台帳を更新。
- 検証コマンド: `bash scripts/check.sh` ＋ end-to-end 手順

---

### UX-04: なんでも打てる検索
- 対応: AC-051。`crates/ppew-ui/src/quick.rs`（打った文字の解析）と `command_palette.rs` の `update_quick`、`crates/ppew-sheets` の候補・試し・実行。
- 検証コマンド: `cargo test -p ppew-ui quick`、`cargo test -p ppew-sheets palette`
- 手動確認: 日本語入力で「文字 48」「朱」を打つ操作（Mac）。

## MVP のあと（Excel と同等までの続き）

この計画は MVP までの順番。MVP の完成後も、SPEC.md 3章の段階表（第2〜第5段階）の順に Excel の編集機能をすべて追加していく。「後回し」は「やらない」ではない。

- 各段階の始めに、その段階の SPEC（受け入れ条件）と PLAN（マイルストーンとタスク）を、この形式で追記してから実装する。
- 進み具合は `docs/EXCEL_PARITY.md`（M5-T04 で作る）で管理し、段階を終えるたびに更新する。
- 版: MVP が 1.0.0。各段階の完了で 2.0.0、3.0.0 … と上げる（途中の節目は小さい番号を上げる）。

| 段階 | 中身 | 版の目安 |
|---|---|---|
| 第2段階 | SPEC 3章の第2段階 | 2.0.0 |
| 第3段階 | SPEC 3章の第3段階 | 3.0.0 |
| 第4段階 | SPEC 3章の第4段階 | 4.0.0 |
| 第5段階 | SPEC 3章の第5段階（Excel と同等の達成） | 5.0.0 |
| 画面を先に（D-156） | 共通の部品 UI-1、このアプリの画面 UI-4、14案の画面 UI-6。ROADMAP 1章「★ 画面を先に作る」（MVP の残りより先） | 節目ごとに小さい番号 |
| 使い勝手（D-155） | `docs/UX-IDEAS.md` の UX-01〜04（共通）と UX-07、UX-08、UX-09。順番は ROADMAP 1章「使い勝手の追加」。AC とタスクは着手時に足す | 節目ごとに小さい番号 |

### UX-08-T01: データの掃除の中身（画面なし）
- 対応: AC-036 / 依存: M3-T01
- やること: `ppew-sml` の `clean.rs`（`Workbook::clean_scan`・`apply_clean`）。画面は別の手順。
- 検証コマンド: `cargo test -p ppew-sml clean`

### UX-07a: この数字はどこから（中身）
- 対応: AC-037・AC-038・AC-039・AC-040。`crates/ppew-sml/src/explain.rs` の `Workbook::explain`。
- 検証コマンド: `cargo test -p ppew-sml explain`
- 残り: 画面（UX-07b。明るく残す表示・もとの数へ進む・使っている所の一覧）。

### UX-09: 試し書き
- 対応: AC-041・AC-042・AC-043・AC-044・AC-045。`crates/ppew-sml/src/whatif.rs`（本の写しで計算）と `crates/ppew-sheets/src/whatif_ui.rs`（右の欄）。
- 検証コマンド: `cargo test -p ppew-sml whatif`、`cargo test -p ppew-sheets whatif`
- 手動確認: つまみを引いた時の追従（大きい表）、欄の見た目、表の色の枠。

### UX-01: 前の版をのぞく
- 対応: AC-046・AC-047・AC-048・AC-049・AC-050。`crates/ppew-sml/src/diff.rs`（違い）、`crates/ppew-ui/src/versions.rs`（目盛りと「この時／いま」。Slides・PDF・Writer でも使う）、`crates/ppew-sheets/src/versions_ui.rs`（画面）。
- 検証コマンド: `cargo test -p ppew-sml version`、`cargo test -p ppew-sheets versions`
- 手動確認: 「写しとして開く」の保存先の選択画面（Mac）、大きい本での版の読み込みと「全部戻す」の待ち時間。

---

## 対応表

| AC / POC | タスク |
|---|---|
| POC-001 | M1-T01, M1-T04 |
| POC-002 | M1-T02, M1-T04 |
| POC-003 | M1-T03, M1-T04 |
| AC-001 | M1-T03, M5-T03 |
| AC-002 | M2-T06, M5-T03 |
| AC-003 | M1-T03, M5-T03 |
| AC-004 | M2-T01 |
| AC-005 | M2-T01 |
| AC-006 | M3-T02 |
| AC-007 | M3-T02 |
| AC-008 | M1-T01, M2-T04 |
| AC-009 | M2-T04, M5-T03 |
| AC-010 | M2-T04 |
| AC-011 | M2-T03, M3-T03 |
| AC-012 | M3-T04 |
| AC-013 | M3-T05 |
| AC-014 | M3-T05 |
| AC-015 | M3-T06 |
| AC-016 | M3-T06 |
| AC-017 | M2-T03, M3-T07 |
| AC-018 | M3-T06 |
| AC-019 | M3-T07 |
| AC-020 | M4-T01, M4-T02 |
| AC-021 | M4-T01 |
| AC-022 | M4-T03, M4-T04 |
| AC-023 | M4-T03 |
| AC-024 | M1-T02, M5-T01 |
| AC-025 | M5-T02 |
| AC-026 | M2-T05 |
| AC-027 | M3-T03, M3-T08 |
| AC-028 | M2-T03, M3-T01, M5-T02 |
| AC-029 | M2-T01 |
| AC-030 | M2-T01 |
| AC-031 | M2-T04 |
| AC-032 | M3-T02, M5-T03 |
| AC-033 | M5-T03 |
| AC-034 | M2-T02 |
| AC-035 | M3-T09 |
| AC-036 | UX-08-T01 |
| AC-041・AC-042・AC-043・AC-044・AC-045 | UX-09 |
| AC-046・AC-047・AC-048・AC-049・AC-050 | UX-01 |
| AC-051 | UX-04 |
| 基盤 | M0-T01, M0-T02 |

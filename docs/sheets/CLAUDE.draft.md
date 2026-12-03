# CLAUDE.md — PPEW Sheets

目的: Excel の代わりに使える、自分専用の表計算アプリを Rust＋GPUI で作る（MVP の後、Excel と同等まで段階的に足す）
成功の判定: SPEC.md 4章「MVPの完成条件」（AC-001〜035 合格、`bash scripts/check.sh` 合格）
締切: なし

仕様は `docs/SPEC.md`、順序は `docs/PLAN.md`。MVP と段階は作る順番であり、Excel と同等の機能は最終的にすべて実装する（SPEC 3章）。**SPEC.md・PLAN.md・このファイルが食い違ったら、作業を止めてるりあに確認する。**

## ディレクトリ配置

```
ppew-sheets/
  crates/ppew-sml/      IronCalc との橋渡し・往復保存の補強・ピボット・グラフのモデル
  crates/ppew-sheets/   GPUI アプリ本体（表・数式バー・シートタブ・右パネル）
  （ppew-core と ppew-ooxml は ppew-slides リポジトリから git 依存）
  tests/fixtures/        自作の見本だけ
  docs/                  SPEC・PLAN・CHECKS・PROGRESS・DECISIONS・vendor（公式資料）
~/ppew-fixtures/sheets/ 人からもらった見本（リポジトリ外。環境変数 PPEW_FIXTURES）
```

---

## 0. 絶対ルール

### どのプロジェクトでも守ること
- 秘密情報（APIキー、トークン、鍵ファイル、.env）を絶対にコミットしない。`scripts/compliance.py` が検査する。
- 推測で仕様を作らない。仕様・テスト・要件の原文を読み、根拠（ファイル名:行）を残す。
- 強制 push（`--force` 系）をしない。
- 版番号ファイルと台帳（ruria-versions-registry）の片方だけを更新して終わらない。

### このプロジェクト固有のルール
- 言語は Rust、画面は GPUI（`docs/DECISIONS.md` の固定コミット）。GPUI の API は記憶で書かず、`docs/vendor/` の資料で確かめる。
- マクロ（VBA）を実行する仕組みを作らない。中身はそのまま保存する。
- ネットワーク通信を足さない（外部画像の自動取得、使用状況の送信を含む）。
- 触っていない部品と XML 要素は、読み込み時のまま書き戻す。アプリが理解しない要素も消さない。
- ユーザーの元ファイルを控えなしで上書きしない。保存は一時ファイルに書いて差し替える。
- ライブラリのコードで `unwrap()` / `expect()` / `panic!` を使わない（テストを除く）。読み込みはすべて `Result`。
- 文字の配置は ppew-core（parley）で行う。OS の文字配置に頼らない。
- 計算は IronCalc（SPEC 8章）。IronCalc に手を入れる方法（fork・上流への提案）は `docs/DECISIONS.md` に記録する。
- CSV を開くとき、値を数式として評価しない。
- 人からもらった資料をリポジトリに入れない。
- 依存の追加、GPUI の固定コミットの変更、ppew-core の公開 API の変更は、先にるりあに確認する。

## 1. 作業の進め方（この順番を守る）

1. **仕様・テスト・要件を全部読む。コードを書く前に。** → `spec-analyst` に任せる（`/kickoff`）
2. `docs/CHECKS.md`（満たすべき項目の一覧＝SPEC の AC と POC）を作る。
3. 共有の土台（ppew-sml のモデルと編集操作）をリードが作る。
4. 実装担当を**並列で**動かす（`/parallel`）。PLAN のタスク ID 単位で渡す。
5. 機能を足すたびに `/check`。落ちた項目は `grader` が担当者に振り分ける。
6. 全項目が合格してから、速度や見た目を詰める（`perf-engineer`）。
7. MVP 判定（M5-T04）の前に `/preflight`。
8. マイルストーンの区切りで `/retro`。

## 2. チーム構成と持ち場

| 担当 | 持ち場（書いてよい場所） | 役割 |
|---|---|---|
| **リード（メインセッション）** | `Cargo.toml`、`crates/ppew-sml/src/{model,edit}/`、`docs/DECISIONS.md` | 土台・共有の型・統合・判断 |
| `spec-analyst` | `docs/CHECKS.md` ほか仕様のまとめ | 仕様の読解（コードは書かない） |
| `calc-engineer` | `crates/ppew-sml/src/{engine,functions}/`、`tests/calc_match.rs` | IronCalc との橋渡し・関数の追加・再計算 |
| `io-engineer` | `crates/ppew-sml/src/{save,formats}/`、`tests/roundtrip.rs` | 各形式の読み込み・往復保存 |
| `analysis-engineer` | `crates/ppew-sml/src/{pivot,chart,sort_filter}/` | ピボット・グラフ・並べ替えとフィルター |
| `ui-engineer` | `crates/ppew-sheets/` | GPUI の表・数式バー・シートタブ・右パネル・コマンド検索 |
| `grader` | `docs/CHECKS.md` の状態欄、`docs/PROGRESS.md` | 検証の実行・失敗の切り分け・振り分け |
| `release-auditor` | なし（読むだけ） | MVP 判定前の最終確認 |
| `security-auditor` | なし（読むだけ） | 危ないファイル対策（AC-029〜031）の確認 |
| `perf-engineer` | 指示された範囲 | 開く速さ・入力反映・メモリ（AC-001, 002, 003, 009, 032, 033） |

- **他人の持ち場は編集しない。** 共有の型（資料モデル・描画命令・編集操作）に変更が必要なら、作業を止めて「必要な変更」をリードへの報告に書く。
- 各担当は共有の層の公開関数だけを呼ぶ。同じ操作を別々に実装しない。
- 担当は作業の最後に、`docs/CHECKS.md` のどの項目を通したか・残りは何かを報告する。

## 3. アーキテクチャ

流れ: ファイル →（ppew-core::package で上限つきで展開）→ IronCalc のモデル＋ ppew-sml の補強（グラフ・ピボット・保持部品）→ 見えている範囲のセルの配置（ppew-core）→ 描画命令の一覧 →「GPUI」と「PDF」。

- 編集はすべて ppew-sml::edit の「操作」として適用し、逆操作で元に戻す（200回）。変更箇所を保存に伝え、そこだけ書き換える。
- 画面（GPUI）は描画命令の一覧を描くだけ。計算や集計を UI 層に書かない。

## 4. 検証

- 検証コマンド: `bash scripts/check.sh`（中身は `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --workspace && python3 scripts/compliance.py`）
- 見本を使うテスト: `PPEW_FIXTURES=~/ppew-fixtures/sheets cargo test --test roundtrip calc_match`
- 開く速さ: `cargo run --release --bin bench-open -- <file>`
- タスクを終えたら、PLAN のそのタスクの「検証コマンド」を実行して結果を報告する。

## 5. バージョン管理

- 版番号ファイルは `VERSION`。0.1.0 から始める。Git タグは打たない。
- **最初の編集の前に version-registry スキルで台帳 `ruria-versions-registry` と照合する。** 未登録なら新規登録する。
- 節目で版を上げる: M0 完了 0.1.0 / M1 完了 0.2.0 / M2 完了 0.3.0 / M3 完了 0.4.0 / M4 完了 0.5.0 / M5（MVP）完了 1.0.0
- 上げたら、版番号ファイルと台帳をスキルの手順でまとめて更新する。
- Git: main に直接コミットしない。1タスク1ブランチ（例 `m1-t01-safe-package`）。

## 6. リリース・提出

- 配布しない（自分専用）。
- 人間が行うこと（Claude は実行しない）: macOS のアドホック署名と /Applications への配置、Windows の既定アプリ登録、Excel を使った目視比較。

## 7. やってはいけないこと

- 仕様・テストを読まずに「それっぽく」実装すること
- 検証を回さずに大量のコードを書くこと
- 他の担当者の持ち場を勝手に書き換えること
- PLAN で指示されていないタスクに着手すること
- PoC が不合格のときに、自分の判断で方針を変えること（結果と代わりの案を報告して止まる）

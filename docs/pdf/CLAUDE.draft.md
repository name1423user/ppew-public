# CLAUDE.md — PPEW PDF

目的: Acrobat の代わりに使える、自分専用の PDF アプリを Rust＋GPUI で作る（MVP の後、Acrobat と同等まで段階的に足す）
成功の判定: SPEC.md 4章「MVPの完成条件」（AC-001〜030 合格、`bash scripts/check.sh` 合格）
締切: なし

仕様は `docs/SPEC.md`、順序は `docs/PLAN.md`。MVP と段階は作る順番であり、Acrobat と同等の機能は最終的にすべて実装する（SPEC 3章）。**SPEC.md・PLAN.md・このファイルが食い違ったら、作業を止めてるりあに確認する。**

## ディレクトリ配置

```
ppew-pdf/
  crates/ppew-pdfcore/  文書モデル・注釈・フォーム・署名・ページ操作・文字の編集・保存
  crates/ppew-ocr/      OS ごとの OCR（macOS Vision / Windows.Media.Ocr）
  crates/ppew-pdf/      GPUI アプリ本体
  （ppew-core は ppew-slides リポジトリから git 依存）
  tests/fixtures/        自作の見本だけ
  docs/                  SPEC・PLAN・CHECKS・PROGRESS・DECISIONS・vendor（公式資料）
~/ppew-fixtures/pdf/    人からもらった見本（リポジトリ外。環境変数 PPEW_FIXTURES）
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
- PDF 内の JavaScript を実行する仕組みを作らない。リンク・アクション・添付ファイルは確認してからだけ。
- ネットワーク通信を足さない（外部画像の自動取得、使用状況の送信を含む）。
- 注釈・フォーム・署名の保存は追記保存（元のバイト列を変えない）。作りが変わる操作は書き直し保存で、署名があれば先に警告する。
- ユーザーの元ファイルを控えなしで上書きしない。保存は一時ファイルに書いて差し替える。
- ライブラリのコードで `unwrap()` / `expect()` / `panic!` を使わない（テストを除く）。読み込みはすべて `Result`。
- 文字の配置は ppew-core（parley）で行う。OS の文字配置に頼らない。
- 証明書・証明書のパスワード・PDF のパスワードをコミットもログ出力もしない。パスワードは保存しない（キーチェーンを選んだときだけ OS に保存）。
- テスト用の証明書は自作し、本物の証明書をリポジトリに入れない。
- 人からもらった資料をリポジトリに入れない。
- 依存の追加、GPUI の固定コミットの変更、ppew-core の公開 API の変更は、先にるりあに確認する。

## 1. 作業の進め方（この順番を守る）

1. **仕様・テスト・要件を全部読む。コードを書く前に。** → `spec-analyst` に任せる（`/kickoff`）
2. `docs/CHECKS.md`（満たすべき項目の一覧＝SPEC の AC と POC）を作る。
3. 共有の土台（ppew-pdfcore の文書モデルと編集操作）をリードが作る。
4. 実装担当を**並列で**動かす（`/parallel`）。PLAN のタスク ID 単位で渡す。
5. 機能を足すたびに `/check`。落ちた項目は `grader` が担当者に振り分ける。
6. 全項目が合格してから、速度や見た目を詰める（`perf-engineer`）。
7. MVP 判定（M5-T04）の前に `/preflight`。
8. マイルストーンの区切りで `/retro`。

## 2. チーム構成と持ち場

| 担当 | 持ち場（書いてよい場所） | 役割 |
|---|---|---|
| **リード（メインセッション）** | `Cargo.toml`、`crates/ppew-pdfcore/src/{model,edit}/`、`docs/DECISIONS.md` | 土台・共有の型・統合・判断 |
| `spec-analyst` | `docs/CHECKS.md` ほか仕様のまとめ | 仕様の読解（コードは書かない） |
| `render-engineer` | `crates/ppew-pdfcore/src/{load,render}/` | hayro での解釈と表示・検索 |
| `io-engineer` | `crates/ppew-pdfcore/src/{save,page_ops,signature}/` | 追記保存・書き直し保存・ページ操作・電子署名 |
| `edit-engineer` | `crates/ppew-pdfcore/src/{annotations,acroform,text_edit}/`、`crates/ppew-ocr/` | 注釈・フォーム・文字の編集・OCR |
| `ui-engineer` | `crates/ppew-pdf/` | GPUI の画面・ページ一覧・右パネル・コマンド検索・閲覧モード |
| `grader` | `docs/CHECKS.md` の状態欄、`docs/PROGRESS.md` | 検証の実行・失敗の切り分け・振り分け |
| `release-auditor` | なし（読むだけ） | MVP 判定前の最終確認 |
| `security-auditor` | なし（読むだけ） | 危ないファイル対策（AC-025〜027）の確認 |
| `perf-engineer` | 指示された範囲 | 開く速さ・入力反映・メモリ（AC-001〜004, 028, 030） |

- **他人の持ち場は編集しない。** 共有の型（資料モデル・描画命令・編集操作）に変更が必要なら、作業を止めて「必要な変更」をリードへの報告に書く。
- 各担当は共有の層の公開関数だけを呼ぶ。同じ操作を別々に実装しない。
- 担当は作業の最後に、`docs/CHECKS.md` のどの項目を通したか・残りは何かを報告する。

## 3. アーキテクチャ

流れ: ファイル →（ppew-core::package で上限つきで展開）→ hayro で解釈 → ppew-pdfcore の文書モデル（注釈・フォーム・署名）→ 描画命令の一覧 →「GPUI」と「PDF」。

- 編集はすべて ppew-pdfcore::edit の「操作」として適用し、逆操作で元に戻す（200回）。変更箇所を保存に伝え、そこだけ書き換える。
- 画面（GPUI）は描画命令の一覧を描くだけ。PDF の解釈や保存を UI 層に書かない。

## 4. 検証

- 検証コマンド: `bash scripts/check.sh`（中身は `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --workspace && python3 scripts/compliance.py`）
- 見本を使うテスト: `PPEW_FIXTURES=~/ppew-fixtures/sheets cargo test -p ppew-pdfcore incremental_save text_edit_poc`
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
- 人間が行うこと（Claude は実行しない）: macOS のアドホック署名と /Applications への配置、Windows の既定アプリ登録、Acrobat を使った目視比較・署名の確認。

## 7. やってはいけないこと

- 仕様・テストを読まずに「それっぽく」実装すること
- 検証を回さずに大量のコードを書くこと
- 他の担当者の持ち場を勝手に書き換えること
- PLAN で指示されていないタスクに着手すること
- PoC が不合格のときに、自分の判断で方針を変えること（結果と代わりの案を報告して止まる）

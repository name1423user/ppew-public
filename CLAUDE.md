# CLAUDE.md — PPEW

目的: Microsoft Office の代わりに使える、軽い自分専用のオフィスアプリ群（PPEW Slides / Sheets / Writer / PDF）を Rust＋GPUI で作る。**PPEW Slides は M8（コメントの保存）まで済み（残りは判定の ⏸ SL-M8-14）、PPEW Sheets は 1.6.2 で締め（残りは ⏸ SH-M5-7）。いまは PPEW PDF（D-110）を作っている。Writer は PDF の後。** MVP の後、PowerPoint と同等まで段階的に足す。Sheets・Writer・PDF は Slides の MVP の後に同じリポジトリで作る。
成功の判定（Slides）: `docs/slides/SPEC.md` 4章「MVPの完成条件」（AC-001〜032 合格、`bash scripts/check.sh` 合格、見本10個中8個以上で崩れなし）
締切: なし

**作業するリポジトリは公開の `name1423user/ppew-public`（2026-12-03 るりあ、D-101）。非公開の `name1423user/ppew` は古い履歴の保管庫で、触らない（clone・push・`git remote add` をしない）。公開なので 0章「公開リポジトリの縛り」と「push 前の確認」を必ず守る。**

仕様と順序はアプリごとに `docs/<app>/SPEC.md`・`docs/<app>/PLAN.md`（`<app>` は slides / sheets / writer / pdf）。MVP と段階は作る順番であり、Office と同等の機能は最終的にすべて実装する（各 SPEC 3章）。**SPEC.md・PLAN.md・このファイルが食い違ったら、作業を止めてるりあに確認する。**

> **自走モード（D-026、2026-11-23 るりあ）がこのファイルの「止まって聞く」「先に確認する」より優先する。** 食い違い・方針の分かれ目・依存の追加・公開 API の変更・PoC の不合格・次のアプリへの着手は、`docs/ROADMAP.md` 2章の「既定の答え」で仮決めして進み、`docs/DECISIONS.md` に「仮決め（自走）」として残す。止まるのは ROADMAP 0章「本当に止まる条件」だけ。0章「どのプロジェクトでも守ること」と「このプロジェクト固有のルール」のうち秘密情報・強制 push・マクロ・ネットワーク・元ファイルの保護・unwrap 禁止は、自走でも絶対に守る。

- 構成の決定（2026-11-20、るりあ）: 4アプリは別リポジトリではなく、この `ppew` リポジトリの1つの Cargo workspace に同居させる。各 SPEC・PLAN に「ppew-xxx リポジトリ」「ppew-core は git 依存」とある箇所は、「このリポジトリの `crates/ppew-xxx`」「ppew-core は path 依存」と読み替える（各 SPEC の「ppew-core を別リポジトリにするか」の未決事項はこれで解消。`docs/DECISIONS.md` D-001）。
- `docs/<app>/CLAUDE.draft.md` は要件定義のときの下書き。正はこのファイル。
- **セッションを始めたら最初に `docs/HANDOFF.md`、次に `docs/ROADMAP.md` を読む。** HANDOFF（30行以内）にいまの位置、`docs/HANDOFF-LISTS.md` に仮決め・待っていること・未決の一覧（古い記録は `docs/archive/`）、ROADMAP にこれからの細かい手順（全アプリ）と止まって聞く関門を書いてある。区切りごとに更新し、細かくコミット・push する（トークンがいつ切れても続きから再開できるように。2026-11-21 るりあの指示）。
- 品質の目標は「製品レベル」。動けばよいではなく、壊れたファイル・失敗時の挙動・テスト・文言まで仕上げる。

## ディレクトリ配置

```
ppew-public/            作業するリポジトリ（公開）。非公開の ppew は保管庫で触らない
  Cargo.toml             workspace（全アプリ共通）
  VERSION                版番号（リポジトリで1つ）
  crates/
    ppew-core/          パッケージ読み込み・資料モデル・文字配置・描画命令・PDF（全アプリで共用）
    ppew-ooxml/         OOXML の往復保存・.ppt の読み込み（全アプリで共用）
    ppew-ui/            GPUI の共通の画面部品（ボタン・配色・コマンド検索・入力・パネル・通知。D-041）
    ppew-slides/        PPEW Slides の GPUI アプリ本体（画面・編集操作・発表）
    ppew-sml/           Sheets の計算（IronCalc）との橋渡し・往復保存の補強（Sheets）
    ppew-sheets/        PPEW Sheets の GPUI アプリ本体
    （後で）ppew-wml・ppew-writer / ppew-pdfcore・ppew-ocr・ppew-pdf
  tests/fixtures/        自作の見本だけ
  docs/
    slides/ sheets/ writer/ pdf/   各アプリの SPEC・PLAN・下書き
    CHECKS.md PROGRESS.md DECISIONS.md
    vendor/              fresh-docs で取り込んだ GPUI などの公式資料
~/forma-fixtures/       人からもらった見本・Office で保存した見本（リポジトリ外。環境変数 PPEW_FIXTURES。作者欄に本名が入るので絶対にリポジトリに入れない）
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
- 文字の配置は parley で自前で行う。OS の文字配置に頼らない。
- 人からもらった資料をリポジトリに入れない。ログに資料の文字列を書かない。
- 依存の追加、GPUI の固定コミットの変更、ppew-core / ppew-ooxml の公開 API の変更は、先にるりあに確認する。**確認済みとみなすもの: PLAN のタスクと SPEC 8章の技術スタックに明記された依存、DECISIONS の D-xxx で決め済みの依存（担当が Cargo.toml に足してよい。例: D-117 の hayro）。** それ以外は担当が足さず、報告に「必要な変更」を書く。
- Sheets 固有: CSV を開くとき値を数式として評価しない。計算は IronCalc で、手を入れる方法（fork など）は `docs/DECISIONS.md` に記録する。見本は `~/forma-fixtures/sheets/`（環境変数 PPEW_FIXTURES）。
- 共用 crate（ppew-core / ppew-ooxml）は、どのアプリの都合で変えるときも他のアプリの SPEC と矛盾しないようにする。

### 公開リポジトリの縛り（2026-12-03 るりあ、D-101。自走モードでも絶対に守る）
- 見本ファイル（`~/forma-fixtures/`・`~/ppew-fixtures/` の中身）を、写し・一部・改名したものも含めてリポジトリに入れない。中身の文字列をログ・docs・コミットメッセージに書かない。
- 非公開の ppew の履歴を持ち込まない（ppew のコミットを push しない、`git remote add` で ppew を足さない）。
- `--no-verify`・`-n`・`core.hooksPath` の書き換えで検査を飛ばさない。強制 push しない。検査が落ちたら直すまで push しない。何に当たったか分からないときは止まってるりあに聞く。
- 検査は `scripts/privacy_check.py`（許可リストは `privacy.json`）。規則: 置いてはいけないファイル（.DS_Store・._*・.env*・鍵・target/ など）／1 MiB 超（許可したフォント以外）／Office・PDF・CSV は tests/fixtures/ の下だけ／Office の作者欄が許可リスト外／JPEG・HEIC・TIFF／ホームのパス（`/Users/<名前>` など。`~/` で書く）／許可外のメールアドレス（example.com・.test・noreply だけ）／禁止語（denylist）／見本と同じ中身・名前（ローカルだけ）／コミットの作者が noreply でない。
- 禁止語の一覧はローカルが `~/.config/ppew/privacy-denylist.txt`、CI が secret `PPEW_PRIVACY_DENYLIST`。**Claude は中身を読まない・聞かない**（検査スクリプトだけが読む）。当たったときの報告は「ファイル:行・規則名（denylist の何行目か）」だけで、当たった文字列を画面・ログ・ファイルに出さない。
- フックは `.githooks/`（pre-commit で `--tree`、pre-push で `--push` と `--tree`）。clone したら一度だけ `git config core.hooksPath .githooks`（るりあが行うか、許可を求めてから）。clone の作者は `git config user.name name1423user`・`git config user.email 145320271+name1423user@users.noreply.github.com`（その clone だけ）。

### push 前の確認（毎回この順で）
1. `python3 scripts/privacy_check.py --tree` が合格。
2. `git diff --stat origin/main...HEAD` を見て、意図しないファイル（Office・PDF・画像・大きなファイル）が無い。
3. docs に書いた文に、ホームのパス・本名・メールアドレスが無い。
4. `git log --format='%ae %ce' origin/main..HEAD` の作者・コミッターがすべて noreply。
5. pre-push フックが通る（落ちたら直す。飛ばさない）。

## PPEW PDF の決まり（2026-12-08 から。いま作っているアプリは PDF、D-110）
- 持ち場は `crates/ppew-pdfcore`（pdf-engine）・`crates/ppew-ocr`（pdf-ocr）・`crates/ppew-pdf`（pdf-ui）。見本は `$PPEW_FIXTURES/pdf`（`~/forma-fixtures/pdf/`）。
- PDF 内の JavaScript を実行しない。リンク・アクション・添付は確認してからだけ。
- 注釈・フォーム・署名の保存は追記保存（元のバイト列を変えない）。作りが変わる操作は書き直し保存で、署名があれば先に警告する。
- 証明書・証明書と PDF のパスワードをコミットもログ出力もしない。パスワードは保存しない（キーチェーンを選んだときだけ OS に）。テストの証明書は自作する。

## 1. 作業の進め方（この順番を守る）

1. **仕様・テスト・要件を全部読む。コードを書く前に。** → `spec-analyst` に任せる（`/kickoff`）
2. `docs/CHECKS.md`（満たすべき項目の一覧＝いま作っているアプリの SPEC の AC と POC）を作る。
3. 共有の土台（ppew-core の型、資料モデル、描画命令の一覧、編集操作）をリードが作る。
4. 実装担当を**並列で**動かす（`/parallel`）。PLAN のタスク ID 単位で渡す。
5. 機能を足すたびに `/check`。落ちた項目は `grader` が担当者に振り分ける。
6. 全項目が合格してから、速度や見た目を詰める（`perf-engineer`）。
7. MVP 判定（Slides は M4-T06）の前に `/preflight`。
8. マイルストーンの区切りで `/retro`。

## 2. チーム構成と持ち場（並列で衝突させないための決まり）

| 担当 | 持ち場（書いてよい場所） | 役割 |
|---|---|---|
| **リード（メインセッション）** | `Cargo.toml`、`crates/*/Cargo.toml`、`crates/ppew-core/src/{lib.rs,model,display_list,edit}/`、`docs/DECISIONS.md`、`docs/<app>/`、`scripts/`、`CLAUDE.md` | 土台・共有の型・統合・判断 |
| `spec-analyst` | `docs/CHECKS.md` ほか仕様のまとめ | 仕様の読解（コードは書かない） |
| `io-engineer` | `crates/ppew-ooxml/`、`crates/ppew-core/src/package/`、`crates/ppew-core/fuzz/` | 安全な読み込み・往復保存・.ppt・グラフの XML と中の Excel |
| `render-engineer` | `crates/ppew-core/src/{layout,chart,pdf}/`、`crates/ppew-core/tests/` | 文字配置・図形・グラフの描画命令・PDF |
| `ui-engineer` | `crates/ppew-slides/`、`crates/ppew-ui/`（D-041） | GPUI の画面・編集操作の UI・コマンド検索・右パネル・発表・閲覧モード |
| `grader` | `docs/CHECKS.md` の状態欄、`docs/PROGRESS.md` | 検証の実行・失敗の切り分け・振り分け |
| `release-auditor` | なし（読むだけ） | MVP 判定前の最終確認 |
| `security-auditor` | なし（読むだけ） | 危ないファイル対策（Slides AC-023〜028）の確認 |
| `sheets-engine` | `crates/ppew-sml/`、`tests/fixtures/`（Sheets 分） | Sheets の計算・読み書き・往復保存 |
| `sheets-ui` | `crates/ppew-sheets/` | Sheets の GPUI の画面 |
| `pdf-engine` | `crates/ppew-pdfcore/`、`tests/fixtures/`（PDF 分） | PDF の読み書き・描画・署名 |
| `pdf-ocr` | `crates/ppew-ocr/` | PDF の文字認識 |
| `pdf-ui` | `crates/ppew-pdf/` | PDF の GPUI の画面 |
| `perf-engineer` | 指示された範囲 | 開く速さ・入力反映・メモリ（Slides AC-001, 002, 029, 030） |
| `ui-reviewer` | なし（読むだけ） | 画面の配置・ダークテーマ・状態の抜け（Slides 9章、AC-031） |

- **他人の持ち場は編集しない。** 共有の型（資料モデル・描画命令・編集操作）に変更が必要なら、作業を止めて「必要な変更」をリードへの報告に書く。リードが直してから再開する。
- 各担当は共有の層の公開関数だけを呼ぶ。同じ操作を別々に実装しない。
- 担当は作業の最後に、`docs/CHECKS.md` のどの項目を通したか・残りは何かを報告する。
- 使うモデル（2026-11-21 るりあの指示）: 実装担当（io / render / ui / perf）はセッションと同じモデル（inherit）、`grader` と監査役（release / security / ui-reviewer / determinism）は Sonnet、資料や文章の探索（`spec-analyst`、Explore で調べ物をさせるとき）は Haiku。
- Sheets・Writer・PDF に着手するときに、そのアプリの実装担当を足す（`.claude/templates/implementer.md` を元に作り、この表に行を足す）。

## 3. アーキテクチャ

流れ: ファイル →（ppew-core::package で上限つきで展開）→（ppew-ooxml で解釈）→ 資料モデル → 配置の計算（parley）→ 描画命令の一覧（`DisplayList`）→「GPUI のキャンバス」と「PDF（krilla）」。

- 編集はすべて ppew-core::edit の「操作」として資料モデルに適用し、逆操作で元に戻す（200回）。変更箇所を ppew-ooxml の保存に伝え、そこだけ書き換える。
- 画面（GPUI）は描画命令の一覧を描くだけ。描画の中身を UI 層に書かない。
- ppew-core と ppew-ooxml は GPUI に依存しない（PDF 出力と将来の他アプリで使うため）。

## 4. 検証

- **Mac と CI の分担（D-122・D-123、2026-12-12 るりあ。D-109 の「Mac で回してよい」は取り消し、D-102 に戻した）。** **Mac でやるのは数秒〜1分で終わる軽いものだけ:** `cargo fmt`、変更したクレートだけの `cargo check -p <crate>`、プライバシーチェック（`python3 scripts/privacy_check.py` ほか Python の軽い検査）、いま直している1本のテストだけ（`cargo test -p <crate> <テスト名> -j 2`）。**CI でやるのは重いもの:** clippy 全体・全テスト（`bash scripts/check.sh`）・macOS の必須チェック・mutants（GitHub の `mutants.yml`）。**Mac で全テスト・clippy 全体・check.sh は回さない。** 落ちたら `gh run view <id> --log-failed` で直す。見本を使うテスト（roundtrip・calc_match・ppt_open。CI には見本が無い）だけは、保存・読み込みを変えた PR と版上げの前にリードが Mac で3つに絞って `-j 2` で回す。
- 検証コマンド: `bash scripts/check.sh`（中身は `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`、加えて規約チェック）
- 規約チェック: `python3 scripts/compliance.py`（設定は `compliance.json`）
- 見本を使うテスト: `PPEW_FIXTURES=~/forma-fixtures cargo test -p ppew-ooxml --test roundtrip`
- 開く速さ: `cargo run --release --bin bench-open -- <file>`
- タスクを終えたら、PLAN のそのタスクの「検証コマンド」を実行して結果を報告する。
- **ミュータント検査は GitHub で回す（D-104）。2時間に1回の定期実行（直近3時間に変えた crate のファイルだけ、D-129）で、PR では回さない・必須チェックに入れない。** 保存・読み込みを変えたときは定期実行を待たず手動でも回してよい: `gh workflow run mutants.yml -f package=<ppew-sml|ppew-ooxml|ppew-core> -f files="<対象のファイル>" -f shards=8`。ubuntu で分けて並べ、missed の一覧は実行の Summary（`gh run view <id>`）に出る。公開リポジトリなので時間の上限は気にしない。
- `cargo mutants`（ミュータント検査）は**保存・読み込み（ファイルを書き換える・解釈する所: ppew-ooxml の save 系、ppew-sml の save.rs・guard.rs・読み込み、ppew-core::package など）を変えたときだけ**、そのファイルに絞って grader に回させ、missed を担当に振り分ける。マイルストーンごとの全体の検査はしない。版上げは `bash scripts/check.sh` の合格で行う（2026-11-29 るりあ、D-052。前は区切りごと）。
- **CI（`.github/workflows/ci.yml`、D-101）**: PR（main 向け）・main への push・手動で回る。`privacy`（privacy_check の自己テスト・ツリー・コミット）と `docs`（compliance・project_check）は毎回、`macos`（macos-15）の `bash scripts/check.sh` は docs 以外を変えたときだけ。**必須チェックは privacy・docs・macos の3つ**（D-122）。`windows` は止めてあり手動実行（workflow_dispatch）だけ（Windows 対応に入るときに戻す）。Linux 向けのビルドはしない（対応 OS は Mac と Windows）。**CI で回らないもの**: 見本を使うテスト（roundtrip・calc_match・ppt_open は見本が無いので飛ぶ。CI の緑はこれらの合格を意味しない）、見本との照合、GPUI の画面の目視、実機での計測。これらはローカル（Mac）で回す。CI のログは `gh run view --log-failed` で読める。
- クラウドの Linux コンテナでは画面を目で確かめられない。GPUI のウィンドウ確認・PowerPoint との目視比較・Mac / Windows での計測は「手動確認待ち」として `docs/PROGRESS.md` に残す。

## 依存ライブラリの参照
- gpui / gpui_platform（Zed v1.29.2、rev 2de9e435）: `docs/vendor/gpui/API-NOTES.md` を必ず読んでから書く
- parley 0.13.0: `docs/vendor/parley/API-NOTES.md`
- krilla 0.8.2: `docs/vendor/krilla/API-NOTES.md`
- ooxmlsdk 0.15.0: `docs/vendor/ooxmlsdk/API-NOTES.md`
- office_oxide 0.1.17: `docs/vendor/office_oxide/API-NOTES.md`
- OOXML コメント（PowerPoint の新旧の形式。M8）: `docs/vendor/ooxml-comments/API-NOTES.md`
- これらの API は記憶ではなく docs/vendor と手元のソースを正とする。推測でコンパイルエラーを直すのは2回まで。3回目からはソースか examples を読む。判明したずれは API-NOTES の対照表に足す。

## 5. バージョン管理

- 版番号ファイルは `VERSION`（リポジトリで1つ。台帳の名前は `ppew`）。0.1.0 から始める。Git タグは打たない。
- **最初の編集の前に version-registry スキルで台帳 `ruria-versions-registry` と照合する。** 未登録なら新規登録する。
- 節目で版を上げる（いまは Slides の計画に従う）: M0 完了 0.1.0 / M1 完了 0.2.0 / M2 完了 0.3.0 / M3 完了 0.4.0 / M4（Slides MVP）完了 1.0.0。Sheets 以降の版の付け方は着手時に決めて `docs/DECISIONS.md` に書く。
- 上げたら、版番号ファイルと台帳をスキルの手順でまとめて更新する。
- Git: main で直接作業しない。1機能1ブランチ `claude/<機能名>` を push → `gh pr create` → `gh pr merge --auto --merge`（必須チェック privacy・docs・macos が通れば自動でマージ。8章、D-101・D-122）。強制 push しない。

## 6. リリース・提出

- 配布しない（自分専用）。
- 人間が行うこと（Claude は実行しない）: macOS のアドホック署名と /Applications への配置、Windows の既定アプリ登録、PowerPoint を使った目視比較。

## 7. やってはいけないこと

- 仕様・テストを読まずに「それっぽく」実装すること
- 検証を回さずに大量のコードを書くこと
- 他の担当者の持ち場を勝手に書き換えること
- PLAN で指示されていないタスクに着手すること
- PoC が不合格のときに、自分の判断で方針を変えること（結果と代わりの案を報告して止まる）
- いま作っているアプリ以外（Sheets・Writer・PDF）の実装を先回りして始めること

## 8. 進め方の決まり事と知見（2026-11-21 までの開発で得たもの）

### るりあとの決まり事
- **リードは司令塔に徹する。基本的な作業（実装・テスト・調べ物・検証・画面撮影）はすべて `.claude/agents/` のサブエージェントに回し、リードは指示・並列の段取り・合わせ込み・判断・HANDOFF/台帳の更新とマージだけを行う**（2026-11-21 るりあの指示）。
- **実装は担当エージェントに任せる。** リード（メインセッション）が自分でコードを書くとトークン消費が激しい。リードは指示・合わせ込み・判断・HANDOFF/台帳の更新だけを行い、コード・テスト・画面撮影は担当（io / render / ui / perf / grader）に渡す。2行程度の合わせ込みの修正だけはリードがしてよい。
- **手動確認（PowerPoint との目視比較・Mac / Windows 実機・クリック操作の確認）は「また今度」。** 作業を止めず、`docs/PROGRESS.md` の「手動確認待ち」に溜めて先へ進む。マイルストーンの版上げも「自動で確かめられる部分が合格」で行い、手動分は待ちとして記録する。
- 方針の分かれ目（PoC 不合格・ライブラリで足りない等）は、代わりの案を A/B/C と推奨つきで並べて止まり、るりあの返事を待つ。返事は `docs/DECISIONS.md` に D-xxx で残す。
- 応答は短く。担当の報告をそのまま貼らず、要点だけ伝える。
- **るりあへの報告は1手順ごとに1〜2行**（何が済んだか・次に何をしているか）。仮決め・止まる理由など判断が要ることだけ詳しく書く（2026-11-29 るりあ。トークンの節約）。
- **ブランチは短命に。1機能につき1ブランチ（`claude/<機能名>`）を main から切り、実装・検証できたら「push 前の確認」（0章）をして push → `gh pr create` → `gh pr merge --auto --merge`。必須チェックが通れば自動でマージされる。CI の結果を待って見張らない（トークンの無駄）。次のセッションの最初に `gh pr list` と main の最新の CI の結果（`gh run list --branch main -L 3`）を見て、赤なら先に直す。** 長く生きる作業ブランチは作らない（2026-11-21 るりあ、PR と自動マージは 2026-12-03 るりあ D-101。前は PR なしで main にマージ）。
- **タスクはできるだけ細かく砕いて渡す（1担当1回の依頼は数十分で終わる大きさ。PLAN のタスクも必要なら a/b/c に分けて `docs/ROADMAP.md` のチェックリストに書く）。担当の作業ブランチ（worktree）は1依頼ごとに切り、報告を受けたらすぐ PR を作って自動マージに回し、消す**（2026-11-22 るりあの指示。トークンが途中で切れても続きから再開できるように）。
- **担当の報告を受けるたびに `docs/HANDOFF.md` の表と `docs/ROADMAP.md` のチェックリスト（細かい手順）を更新して push する**（トークンがいつ尽きても続きから再開できるように。2026-11-21 るりあの指示）。
- **プランの使用量（5時間の枠）が 95% に達したら、新しい担当への依頼・テスト・mutants をすべて止めて締め作業をする**: 動いている担当があれば報告を待たずに止め、途中のブランチはコミットして push する。`docs/ROADMAP.md` の `[ ]`/`[x]` と、`docs/HANDOFF.md` の「いまの位置」（途中のブランチ名・次にやること）を更新して push してから、るりあに短く報告する。使用量は手順の区切りごとに `get_usage` で確かめる（2026-11-27 るりあの指示）。

### 開発の進め方（2026-12-12 るりあ、D-125。自走モードの具体化。この節が 8章の古い書き方より優先）
1. **マージ待ち・CI 待ちでターンを終えない（2026-12-14 るりあ、D-126）。** 待つなら `gh pr checks <番号> --watch` で待って結果を見て続ける。PR を出したらマージを待たず、その PR と関係ない次の作業を**main から切った別ブランチ**で進める。ブランチは重ねない（前のブランチの上に積まない）。前の PR に依存する作業だけは待つ。
2. **完全自立。** ROADMAP の手順を、確認を取らずに自分で判断して続けて進める。るりあは眺めるだけ。**止まって聞くのは、るりあにしかできないこと（見本ファイルの用意、アカウントや設定の操作、仕様そのものの変更）だけ。** それ以外の選択（crate の選択・既定の答えのある分かれ目・設計の細部）は自分で決め、決めた理由を DECISIONS に D-xxx で残す。
3. **モデルの使い分け。** リード（Opus）は振り分けと判断だけにし、自分で grep・ファイル読み・調べものをしない。普段の実装・テスト・調べて直す作業は **Sonnet** のサブエージェント、本当の雑務（ファイル探し・grep・決まった形の書き換え）は **Haiku** のサブエージェント（Agent の `model` で指定）。サブエージェントに渡す読む資料は必要な所だけに絞る（CHECKS は自分の AC の節だけ、など）。
4. **PR のテスト:** PR ごとに CI で全体テストを回す（必須は privacy・docs・macos）。Mac と CI の分担は D-123 のまま。
5. **advisor を必ず呼ぶのは、設計の判断と依存を足すときだけ。** それ以外（版上げ・equivalent の印・PoC の判定など）は、迷うときだけ呼ぶ。
6. **docs だけの修正は、コードの PR に含めるか、まとめて1本にする。**
7. **会話が重くなったら `/compact` を使う。** 決まったセッションの区切りは設けない。HANDOFF（30行以内）には常に次の手順を書いておく。

### 担当を並列で動かすときの決まり（毎回指示に書く）
- **Mac で重いビルドをさせない**（4章の決まり、D-102・D-122）。担当への依頼には毎回「Mac でやるのは cargo fmt・変更したクレートだけの cargo check -p・プライバシーチェック・いま直している1本のテストだけ（`-j 2`）。全テスト・clippy 全体・check.sh は回さず、push して PR の CI（macos）で確かめる」と書く。
- 全員が同じブランチ・同じ作業ツリーで動く。コミットは `git add <自分の変えたパス>` だけ。**他人の未コミットの変更を `git stash` しない**（M2 で一度起きた）。push 前の `pull --rebase` が他人の変更で失敗したら、そのまま push を試し、拒否されたら待って再試行。
- 持ち場の外を一時的に触らせるときは、指示に「今回に限り〇〇を許可」と明記する。同時に動く担当の持ち場は名指しで「触らない」と書く。
- 共有の型（model）に欄を足すと、別の担当が書いている構造体の初期化が壊れる（M2 の `hyperlink`）。足すときは同時に動く担当に知らせるか、リードが合わせ込む。
- 担当の作業中に Stop フックが「未コミットの変更がある」と言っても、リードはまとめてコミットしない（途中の状態が push されるため）。担当が全員終わってから確かめる。

### 検証の知見
- ミュータント検査（cargo mutants）は保存・読み込みを変えたときだけ回す（D-052）。結果が変わらない変異には `// mutants: equivalent — 理由`、今は試せないものには `// mutants: untested — 理由` の印を付け、一覧を `docs/MUTANTS.md` に置く。次の検査では印のある行を報告から外す。
- 座標や寸法の計算は、件数を数えるテストでは変異を捕まえられない。描画命令のスナップショット（`crates/ppew-core/tests/snapshots/`）で数値を固定する。上限の判定は「ちょうど」と「1つ超え」の両方をテストする。
- 外部ツールでも確かめる: 保存した .pptx は python-pptx・openpyxl で、PDF は pdfinfo・pdftotext・pdffonts で読めるかを見る。.ppt の見本は soffice で自作の .pptx から変換して作る。

### CI のランナー（GitHub Actions、公開リポジトリは無料）
- Windows（windows-latest）: 4コア・16GB・SSD 14GB。macOS（macos-15）: M1 3コア・7GB・14GB。Linux 向けのビルドはしない（privacy・docs の Python の検査だけ ubuntu-latest）。
- ディスクとメモリが少ないので `CARGO_PROFILE_DEV_DEBUG=0`・`CARGO_INCREMENTAL=0`。キャッシュは Swatinem/rust-cache で main のときだけ保存。action はコミットの SHA で固定し、上げるときは公式リポジトリのリリースから SHA を調べる（記憶で書かない）。

### 環境の知見（クラウドのコンテナ）
- ディスクが少ない（250GB 中、残り10GB 前後）。`target/` が30GB を超えやすい。`CARGO_PROFILE_DEV_DEBUG=0` を使い、足りなければ `target/debug/incremental` と `target/release` を消す（作り直せる）。担当に自分用の target を作らせない。cargo mutants は `--jobs 1`・範囲を絞る・残り2GB で止める。
- 画面の確認は Xvfb（`Xvfb :99 -screen 0 1600x1000x24 &`、`DISPLAY=:99`）と `import -window root` で撮る。クリックを送る道具（xdotool）は無いので、クリック後の状態は撮れない → 状態の決まりをウィンドウなしでテストできる形に分けて書く。
- 要る系パッケージ: `libxkbcommon-dev libxkbcommon-x11-dev mesa-vulkan-drivers xvfb`、Windows 向けの確かめに `binutils-mingw-w64-x86-64 gcc-mingw-w64-x86-64-posix`（`x86_64-pc-windows-gnu` で cargo check / build が通る）。
- fuzz は stable に入らないので、回すときはこのコンテナに `rustup toolchain install nightly --profile minimal` と `cargo install cargo-fuzz` を入れて `cargo +nightly fuzz run <入口>`（入口: open_package・load_pptx・open_ppt。open_ppt は ASan なし・`-fork=3` で。詳しくは `crates/ppew-core/fuzz/Cargo.toml` の先頭）。2026-11-21 に3つとも問題なし。

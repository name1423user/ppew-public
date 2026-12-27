# CLAUDE.md — PPEW

目的: Microsoft Office の代わりに使える、軽い自分専用のオフィスアプリ群（PPEW Slides / Sheets / Writer / PDF）を Rust＋GPUI で作る。いまの位置は `docs/HANDOFF.md`。 MVP の後、PowerPoint と同等まで段階的に足す。Sheets・Writer・PDF は Slides の MVP の後に同じリポジトリで作る。
成功の判定（Slides）: `docs/slides/SPEC.md` 4章「MVPの完成条件」（AC-001〜032 合格、`bash scripts/check.sh` 合格、見本10個中8個以上で崩れなし）
締切: なし

**作業するリポジトリは公開の `name1423user/ppew-public`（2026-12-03 るりあ、D-101）。非公開の `name1423user/ppew` は古い履歴の保管庫で、触らない（clone・push・`git remote add` をしない）。公開なので 0章「公開リポジトリの縛り」と「push 前の確認」を必ず守る。**

仕様と順序はアプリごとに `docs/<app>/SPEC.md`・`docs/<app>/PLAN.md`（`<app>` は slides / sheets / writer / pdf）。MVP と段階は作る順番であり、Office と同等の機能は最終的にすべて実装する（各 SPEC 3章）。**SPEC.md・PLAN.md・このファイルが食い違ったら、作業を止めてるりあに確認する。**

> **自走モード（D-026、2026-11-23 るりあ）がこのファイルの「止まって聞く」「先に確認する」より優先する。** 食い違い・方針の分かれ目・依存の追加・公開 API の変更・PoC の不合格・次のアプリへの着手は、`docs/ROADMAP.md` 2章の「既定の答え」で仮決めして進み、`docs/DECISIONS.md` に「仮決め（自走）」として残す。止まるのは ROADMAP 0章「本当に止まる条件」だけ。0章「どのプロジェクトでも守ること」と「このプロジェクト固有のルール」のうち秘密情報・強制 push・マクロ・ネットワーク・元ファイルの保護・unwrap 禁止は、自走でも絶対に守る。

- 構成の決定（2026-11-20、るりあ）: 4アプリは別リポジトリではなく、この `ppew` リポジトリの1つの Cargo workspace に同居させる。各 SPEC・PLAN に「ppew-xxx リポジトリ」「ppew-core は git 依存」とある箇所は、「このリポジトリの `crates/ppew-xxx`」「ppew-core は path 依存」と読み替える（各 SPEC の「ppew-core を別リポジトリにするか」の未決事項はこれで解消。`docs/DECISIONS.md` D-001）。
- `docs/<app>/CLAUDE.draft.md` は要件定義のときの下書き。正はこのファイル。
- **セッションを始めたら最初に `docs/HANDOFF.md`、次に `docs/ROADMAP.md` を読む。** HANDOFF（30行以内）にいまの位置、`docs/HANDOFF-LISTS.md` に仮決め・待っていること・未決の一覧（古い記録は `docs/archive/`）、ROADMAP にこれからの細かい手順（全アプリ）と止まって聞く関門を書いてある。区切りごとに更新し、細かくコミット・push する（トークンがいつ切れても続きから再開できるように。2026-11-21 るりあの指示）。
- 品質の目標は「製品レベル」。動けばよいではなく、壊れたファイル・失敗時の挙動・テスト・文言まで仕上げる。
- `~/forma-fixtures/`: 人からもらった見本・Office で保存した見本（リポジトリ外。環境変数 PPEW_FIXTURES。作者欄に本名が入るので絶対にリポジトリに入れない）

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

## PPEW PDF の決まり（2026-12-08 から、D-110）
- 持ち場は `crates/ppew-pdfcore`（pdf-engine）・`crates/ppew-ocr`（pdf-ocr）・`crates/ppew-pdf`（pdf-ui）。見本は `$PPEW_FIXTURES/pdf`（`~/forma-fixtures/pdf/`）。
- PDF 内の JavaScript を実行しない。リンク・アクション・添付は確認してからだけ。
- 注釈・フォーム・署名の保存は追記保存（元のバイト列を変えない）。作りが変わる操作は書き直し保存で、署名があれば先に警告する。
- 証明書・証明書と PDF のパスワードをコミットもログ出力もしない。パスワードは保存しない（キーチェーンを選んだときだけ OS に）。テストの証明書は自作する。

## 1. アプリに着手するとき

毎日の進め方は 8章。ここはアプリの最初と最後だけ。

1. **仕様・テスト・要件を読んでから書く。** `spec-analyst` が読み、`docs/CHECKS.md`（SPEC の AC と POC の一覧）を作る。
2. 共有の土台（型・資料モデル・描画命令・編集操作）をリードの手順として先に main に入れる。
3. 8章の流れで ROADMAP の手順を進める。速度や見た目を詰める（`perf-engineer`）のは、全項目が合格してから。
4. MVP 判定の前に `/preflight`、マイルストーンの区切りで `/retro`。

## 2. チーム構成と持ち場（並列で衝突させないための決まり）

| 担当 | 持ち場（書いてよい場所） | 役割 |
|---|---|---|
| **リード（メインセッション）** | `Cargo.toml`、`crates/*/Cargo.toml`、`crates/ppew-core/src/{lib.rs,model,display_list,edit}/`、`docs/DECISIONS.md`、`docs/<app>/`、`scripts/`、`CLAUDE.md` | 土台・共有の型・統合・判断 |
| `spec-analyst` | `docs/CHECKS.md` ほか仕様のまとめ | 仕様の読解（コードは書かない） |
| `io-engineer` | `crates/ppew-ooxml/`、`crates/ppew-core/src/package/`、`crates/ppew-core/fuzz/` | 安全な読み込み・往復保存・.ppt・グラフの XML と中の Excel |
| `render-engineer` | `crates/ppew-core/src/{layout,chart,pdf}/`、`crates/ppew-core/tests/`、`crates/ppew-wml/src/pagination/`、`crates/ppew-wml/tests/pagination/` | 文字配置・図形・グラフの描画命令・PDF |
| `ui-engineer` | `crates/ppew-slides/`、`crates/ppew-ui/`（D-041） | GPUI の画面・編集操作の UI・コマンド検索・右パネル・発表・閲覧モード |
| `grader` | `docs/CHECKS.md` の状態欄、`docs/PROGRESS.md` | 検証の実行・失敗の切り分け・振り分け |
| `release-auditor` | なし（読むだけ） | MVP 判定前の最終確認 |
| `security-auditor` | なし（読むだけ） | 危ないファイル対策（Slides AC-023〜028）の確認 |
| `sheets-engine` | `crates/ppew-sml/`、`tests/fixtures/`（Sheets 分） | Sheets の計算・読み書き・往復保存 |
| `sheets-ui` | `crates/ppew-sheets/` | Sheets の GPUI の画面 |
| `pdf-engine` | `crates/ppew-pdfcore/`、`tests/fixtures/`（PDF 分） | PDF の読み書き・描画・署名 |
| `pdf-ocr` | `crates/ppew-ocr/` | PDF の文字認識 |
| `pdf-ui` | `crates/ppew-pdf/` | PDF の GPUI の画面 |
| `writer-engine` | `crates/ppew-wml/`（`src/pagination/`・`tests/pagination/` を除く）、`tests/fixtures/`（Writer 分） | Writer の読み書き・編集操作・各形式 |
| `writer-ui` | `crates/ppew-writer/` | Writer の GPUI の画面 |
| `perf-engineer` | 指示された範囲 | 開く速さ・入力反映・メモリ（Slides AC-001, 002, 029, 030） |
| `ui-reviewer` | なし（読むだけ） | 画面の配置・ダークテーマ・状態の抜け（Slides 9章、AC-031） |

- **他人の持ち場は編集しない。** 共有の型（資料モデル・描画命令・編集操作）に変更が必要なら、作業を止めて「必要な変更」をリードへの報告に書く。リードが直してから再開する。
- 各担当は共有の層の公開関数だけを呼ぶ。同じ操作を別々に実装しない。
- 担当は作業の最後に、`docs/CHECKS.md` のどの項目を通したか・残りは何かを報告する。
- 使うモデル: 8章「振り分け」。各担当の `.claude/agents/*.md` の `model` に書いてある。
- Sheets・Writer・PDF に着手するときに、そのアプリの実装担当を足す（`.claude/templates/implementer.md` を元に作り、この表に行を足す）。

## 3. アーキテクチャ

流れ: ファイル →（ppew-core::package で上限つきで展開）→（ppew-ooxml で解釈）→ 資料モデル → 配置の計算（parley）→ 描画命令の一覧（`DisplayList`）→「GPUI のキャンバス」と「PDF（krilla）」。

- 編集はすべて ppew-core::edit の「操作」として資料モデルに適用し、逆操作で元に戻す（200回）。変更箇所を ppew-ooxml の保存に伝え、そこだけ書き換える。
- 画面（GPUI）は描画命令の一覧を描くだけ。描画の中身を UI 層に書かない。
- ppew-core と ppew-ooxml は GPUI に依存しない（PDF 出力と将来の他アプリで使うため）。

## 4. 検証

- **Mac と CI の分担（D-123・D-150）。** **Mac でやるのは、変更したクレートだけの軽い確認:** `cargo fmt`、`cargo clippy -p <crate> --all-targets -j 2 -- -D warnings`、いま直している1本のテスト（`cargo test -p <crate> <テスト名> -j 2`）、Python の検査（privacy_check など）。**CI でやるのは重いもの:** 全クレートの clippy・全テスト（`bash scripts/check.sh`）・mutants。**Mac で `--workspace`・全テスト・check.sh は回さない**（Mac が熱くなる、D-102）。gpui のクレートが Mac で組めないときは CI で確かめる。見本を使うテスト（roundtrip・calc_match・ppt_open。CI には見本が無い）だけは、保存・読み込みを変えた PR と版上げの前にリードが Mac で3つに絞って `-j 2` で回す。
- 検証コマンド: `bash scripts/check.sh`
- 規約チェック: `python3 scripts/compliance.py`（設定は `compliance.json`）
- 見本を使うテスト: `PPEW_FIXTURES=~/forma-fixtures cargo test -p ppew-ooxml --test roundtrip`
- 開く速さ: `cargo run --release --bin bench-open -- <file>`
- タスクを終えたら、PLAN のそのタスクの「検証コマンド」の結果を報告する（Mac の範囲を超えるものは PR の CI の結果で）。
- **ミュータント検査は GitHub で回す（D-104）。1日1回の定期実行（前回成功した定期実行の後に変えた crate のファイルだけ、件数に合わせて分ける。D-151・D-209）で、PR では回さない・必須チェックに入れない。** 保存・読み込みを変えたときは定期実行を待たず手動でも回してよい: `gh workflow run mutants.yml -f package=<ppew-sml|ppew-ooxml|ppew-core|ppew-pdfcore|ppew-wml> -f files="<対象のファイル>" -f shards=8`。ubuntu で分けて並べ、missed の一覧は実行の Summary（`gh run view <id>`）に出る。公開リポジトリなので時間の上限は気にしない。
- `cargo mutants`（ミュータント検査）は**保存・読み込み（ファイルを書き換える・解釈する所: ppew-ooxml の save 系、ppew-sml の save.rs・guard.rs・読み込み、ppew-core::package など）を変えたときだけ**、そのファイルに絞って grader に回させ、missed を担当に振り分ける。マイルストーンごとの全体の検査はしない。版上げは `bash scripts/check.sh` の合格で行う（2026-11-29 るりあ、D-052。前は区切りごと）。
- **CI（`.github/workflows/ci.yml`、D-101）**: **必須チェックは privacy・docs・macos の3つ**（D-122）。`windows` は必須にせず PR でも回さない。main に入った後と手動実行（workflow_dispatch）で回し、手動実行では入れる道具と起動も確かめる（D-181）。Linux 向けのビルドはしない（対応 OS は Mac と Windows）。**CI で回らないもの**: 見本を使うテスト（roundtrip・calc_match・ppt_open は見本が無いので飛ぶ。CI の緑はこれらの合格を意味しない）、見本との照合、GPUI の画面の目視、実機での計測。これらはローカル（Mac）で回す。CI のログは `gh run view --log-failed` で読める。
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
- 上げたら、版番号ファイルと台帳をスキルの手順でまとめて更新する。
- Git: main で直接作業しない。ブランチと PR は 8章、push の前は 0章「push 前の確認」。強制 push しない。

## 6. リリース・提出

- 配布しない（自分専用）。
- 人間が行うこと（Claude は実行しない）: macOS のアドホック署名と /Applications への配置、Windows の既定アプリ登録、PowerPoint を使った目視比較。

## 7. やってはいけないこと

- 仕様・テストを読まずに「それっぽく」実装すること
- 検証を回さずに大量のコードを書くこと
- 他の担当者の持ち場を勝手に書き換えること
- PLAN で指示されていないタスクに着手すること
- PoC が不合格のときに、結果・選んだ案・捨てた案を `docs/DECISIONS.md` に残さずに方針を変えること
- いま作っているアプリ以外の実装を先回りして始めること

## 8. 開発の進め方（2026-12-22、D-150）

**進め方の正はこの章。** ほかの文書と食い違ったらこの章に従い、その文書を直す。止まる条件・依頼文のひな形は `docs/ROADMAP.md` 0章。セッションは `/go` で始める。

### 1手順の流れ
1. **始める。** HANDOFF と ROADMAP を読み、台帳と照合し、`gh pr list` と `gh run list --branch main -L 3` を見る。main が赤い・PR が落ちているときは、新しい手順より先に直す。
2. **選ぶ。** ROADMAP の最初の `[ ]` を取る（⏸ は飛ばす）。1手順＝1担当＝1ブランチ＝1PR、数十分で終わる大きさ。大きければ a/b/c に分けて ROADMAP に書いてから始める。
3. **切る。** `claude/<手順ID>` を最新の `origin/main` から切る。ブランチの上にブランチを積まない。前の PR が要る手順は、それが main に入ってから始める。
4. **作る。** 担当が実装とテストを書く。ROADMAP の `[x]`、CHECKS・PROGRESS の更新も同じ PR に入れる。
5. **手元の関門。** push の前に、変更したクレートごとに次を通す。1つでも落ちたら push しない。
   - `cargo fmt --all --check`
   - `cargo clippy -p <crate> --all-targets -j 2 -- -D warnings`
   - この手順で足した・直したテスト（`cargo test -p <crate> <テスト名> -j 2`）
   - 0章「push 前の確認」
6. **出す。** push → `gh pr create` → `gh pr merge --auto --merge`。`gh pr view` で自動マージが付いたことを確かめる。
7. **止まらず次へ。** CI の間は、出した PR に依存しない手順を進める。無ければ `gh pr checks <番号> --watch` を裏で走らせて待つ（終われば自動で再開される）。裏で何も動いていないのにターンを終えない。
8. **見届ける。** 次の手順に移る前と報告の前に、出した PR の状態を見る。落ちていたら `gh run view <id> --log-failed` を読み、**同じ担当に同じブランチで**直させる。同じ PR が3回落ちたら新しい手順を止め、原因をリードが切り分ける。それでも通らなければ自動マージを外して ⏸ にし、原因と試したことを HANDOFF に書く。

### 並列の決まり
- **通常は3人、最低でも2人を同時に動かす**（2026-12-22 るりあ）。1人が終わったら、ほかの担当を待たずに次の手順を振って人数を戻す。
- 空いた枠は、(1) 依存しない実装の手順 (2) PR の直し (3) テスト・fuzz・計測 (4) 監査、の順で埋める。どれも無く2人を切るときは、仕事を作らず、理由を報告に1行書く。
- **同じクレートを2人で書いてよい。ただし、触るファイルが重ならないときだけ。** 振る前に、手順ごとに触るファイルを依頼文に書き出して比べる。
- **混むファイルを触る手順は、同時に1人だけ。** Writer では `ppew-wml` の `lib.rs`・`model/mod.rs`・`docx/document.rs`・`edit.rs`・`save/body.rs`、`ppew-writer` の `main.rs`、各 `Cargo.toml`。`lib.rs`・`main.rs`・`Cargo.toml` に数行足すだけなら重なってよく、後からマージする側が取り込んで直す。
- **共有の型・公開 API は先に小さな1本の PR で main に入れ、** それから使う側を振る。その間も、関係ない手順で2人以上を保つ。
- 並列で書く担当には `isolation: "worktree"` を付ける。読むだけの担当には付けない。
- **まとめ直し用のブランチ（integrate）を作らない。** 競合したら、後の PR の担当が `origin/main` を取り込んで直す。
- 他人の変更を `git stash` しない。コミットは `git add <自分の変えたパス>` だけ。担当が動いている間、リードは未コミットの変更をまとめてコミットしない。
- 持ち場の外を触らせるときは、依頼文に「今回に限り〇〇を許可」と書く。

### 振り分け
- **リードは選ぶ・振る・決める・見届けるだけ。** 自分で実装・grep・調べものをしない。2行程度の合わせ込みだけはしてよい。

| 仕事 | モデル |
|---|---|
| 実装・テスト・CI の直し・監査 | Sonnet |
| ファイル探し・grep・決まった形の書き換え・仕様の抜き出し | Haiku |
| 設計が難しい手順、Sonnet が2回直せなかったもの | Opus（Agent の `model: "opus"`。リードが Sonnet でも） |

- 依頼文には必要な所だけを渡す（CHECKS は自分の AC の節だけ）。
- `advisor` を必ず呼ぶのは、設計の判断と依存を足すとき。ほかは迷うときだけ。

### 決める・止まる・報告する
- **自分で決めて進む。** crate の選択や設計の細部は決めて、理由と捨てた案を `docs/DECISIONS.md` に D-xxx で残す。止まるのは ROADMAP 0章「本当に止まる条件」だけ。
- **るりあに聞くのは、るりあにしかできないこと**（見本の用意・アカウントや設定の操作・仕様そのものの変更）だけ。それも、依存しない手順を進めながら HANDOFF に書いておく。
- 手動確認（Office との見比べ・実機・クリック操作）は待たない。`docs/PROGRESS.md` の「手動確認待ち」に足す。版上げは、自動で確かめられる部分の合格で行う。
- るりあへの報告は1手順1〜2行。判断が要ることだけ詳しく。「マージ済み」は、`gh` で確かめてから書く。

### 記録と区切り
- 進みの正は ROADMAP の `[x]` と PR。どこで切れても、この2つと HANDOFF（30行以内）から再開できるようにする。途中のブランチは、離れる前にコミットして push し、名前を HANDOFF に書く。
- docs だけの直しはコードの PR に含める。HANDOFF の整理などは1日1本にまとめる。
- 使用量は手順の区切りごとに `get_usage` で見る。5時間の枠が 85% 以上なら2人に減らす。**95% で締める:** 担当・テストを止め、途中のブランチを push し、ROADMAP と HANDOFF を更新して push し、短く報告する。
- 会話が重くなったら `/compact`。

### 検証の知見
- ミュータント検査で結果が変わらない変異には `// mutants: equivalent — 理由`、今は試せないものには `// mutants: untested — 理由` の印を付け、一覧を `docs/MUTANTS.md` に置く。次の検査では印のある行を報告から外す。
- 座標や寸法の計算は、件数を数えるテストでは変異を捕まえられない。描画命令のスナップショット（`crates/ppew-core/tests/snapshots/`）で数値を固定する。上限の判定は「ちょうど」と「1つ超え」の両方をテストする。
- 外部ツールでも確かめる: 保存した .pptx は python-pptx・openpyxl で、PDF は pdfinfo・pdftotext・pdffonts で読めるかを見る。.ppt の見本は soffice で自作の .pptx から変換して作る。

### CI のランナー（GitHub Actions、公開リポジトリは無料）
- ディスクとメモリが少ないので `CARGO_PROFILE_DEV_DEBUG=0`・`CARGO_INCREMENTAL=0`。キャッシュは Swatinem/rust-cache で main のときだけ保存。action はコミットの SHA で固定し、上げるときは公式リポジトリのリリースから SHA を調べる（記憶で書かない）。

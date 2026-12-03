# PPEW PDF の細かい手順（案）

- 作成: 2026-12-01（spec-analyst）。**案。** リードが確かめて `docs/ROADMAP.md` 1章の PDF 節（いまの 486〜549 行）と差し替える。
- 書式は ROADMAP 1章の Sheets 節と同じ。`[ ]` の行＝1担当・1ブランチ（`claude/<ID>`）・数十分。🛑＝2章の既定の答えで仮決め、⏸＝るりあの物が要る（飛ばして先へ）、⇉＝同時に振れる組（6コアの決まり＝ビルドする担当は同時に2人まで・mutants の間は1人。ROADMAP:96-97 が優先）。
- 根拠は括弧に「SPEC:行」「PLAN:行」「下書き:行」（＝`docs/pdf/CLAUDE.draft.md`）「RM:行」（＝`docs/ROADMAP.md`）で書く。
- テストの名前（検証コマンドの絞り込み）は、PLAN にあるものはそのまま、PLAN に無い細分のものは**案**（担当が作るときにこの名前にする）。2つ並ぶときは `cargo test -p X -- a b` の形（D-005、RM:63）。
- 着手の条件: Writer の最後の手順（⏸ を除く）が終わってから（G-10、RM:566）。

---

## A. いまの PDF 節との対応表（旧 ID → 新 ID）

| 旧 ID（RM 行） | 新 ID |
|---|---|
| PD-M0-1（488） | PD-M0-1 |
| PD-M0-2（489） | PD-M0-2、PD-M0-2b（CHECKS） |
| PD-M0-3（490） | PD-M0-3 |
| PD-M0-4（491） | PD-M0-4a〜4e |
| PD-M0-5（492） | PD-M0-5a〜5c |
| PD-M0-6（493） | PD-M0-6 |
| PD-M1-1（498） | PD-M1-1a〜1h |
| PD-M1-2（499） | PD-M1-2a〜2e |
| PD-M1-3（500） | PD-M1-3a〜3c |
| PD-M1-4（501） | PD-M1-4、PD-M1-4b |
| PD-M1-5（502） | PD-M1-5a〜5d |
| PD-M1-6（503） | PD-M1-6 |
| PD-M1-7（504） | PD-M1-7a〜7c |
| PD-M1-8（505） | PD-M1-8a〜8c |
| PD-M1-9（506） | PD-M1-9 |
| PD-M1-10（507） | PD-M1-10a〜10c |
| PD-M2-1（512） | PD-M2-0、PD-M2-1 |
| PD-M2-2（513） | PD-M2-2 |
| PD-M2-3（514） | PD-M2-3 |
| PD-M2-4（515） | PD-M2-4a〜4c |
| PD-M2-5（516） | PD-M2-5a〜5d |
| PD-M2-6（517） | PD-M2-6 |
| PD-M2-7（518） | PD-M2-7a〜7d |
| PD-M2-8（519） | PD-M2-8 |
| PD-M2-9（520） | PD-M2-9a〜9e |
| PD-M3-1（525） | PD-M3-1a、PD-M3-1b |
| PD-M3-2（526） | PD-M3-2a〜2h |
| PD-M3-3（527） | PD-M3-3a〜3e |
| PD-M3-4（528） | PD-M3-4a、PD-M3-4b |
| PD-M3-5（529） | PD-M3-5a〜5c |
| PD-M4-1（534） | PD-M4-1a〜1c |
| PD-M4-2（535） | PD-M4-2a〜2c |
| PD-M4-3（536） | PD-M4-3a〜3e |
| PD-M4-4（537） | PD-M4-4a〜4c |
| PD-M4-5（538） | PD-M4-5a、PD-M4-5b |
| PD-M4-6（539） | PD-M4-6a〜6d |
| PD-M5-1（544） | PD-M5-1a〜1d |
| PD-M5-2（545） | PD-M5-2a〜2d |
| PD-M5-3（546） | PD-M5-3a〜3d |
| PD-M5-4（547） | PD-M5-4a〜4e |
| PD-M5-5（548） | PD-M5-5a〜5d |

## B. リードに決めてほしいこと（短く）

1. **描画の流し方（PD-M1-2a 🛑）**: SPEC:190 は「hayro の描画を ppew-core の描画命令の一覧に流す」。いまの `DisplayItem` は PushTransform・PushClip・Pop・Fill・Stroke・Image・Glyphs・Highlight だけ（crates/ppew-core/src/display_list/mod.rs:85-120）。PDF の描画に要るもの（ソフトマスク・シェーディング・合成モードなど）が足りなければ、共用 crate の公開 API を足すか、hayro の画像化（ラスタ）をページのキャッシュにするかの分かれ目。棚卸しの結果で決める。
2. **上限の置き場所と数字（PD-M1-1a 🛑）**: PDF は zip でないので ppew-core::package（zip 専用。crates/ppew-core/src/package/mod.rs:1）は使えない（CHECKS.md:123 も指摘）。SPEC に数字があるのはメモリ 500MB だけ（SPEC:137, 170）。展開量・入れ子の深さ・オブジェクト数の数字は D-007 の前例で仮決め。
3. **持ち場の分け方**: 下書き:58-69 は render・io・edit・ui の4人、RM:490 は pdf-engine・pdf-ocr・pdf-ui の3人。文書モデルと編集操作（`ppew-pdfcore/src/{model,edit}/`）は下書き:60 ではリード、RM:525 では pdf-engine。既定の案は RM（Sheets の前例 D-037）で、model・edit も pdf-engine。
4. **依存の仮決め（PD-M0-4e 🛑）**: SPEC 8章で「要確認」の署名の crate（SPEC:193）と OCR のバインディング（SPEC:194）に加え、SPEC 8章の表に無いもの（キーチェーン AC-012、PNG/JPEG の読み込みと透明化 AC-013）。PDFium（AS-003、SPEC:30）は C++ の大きな依存で G-13 の (2) の基準では決めきれないので、hayro か lopdf が PoC で不合格のときだけ再び上げる。
5. **テスト用の証明書（PD-M1-4b 🛑）**: SPEC:247 は「自作のテスト用証明書を tests/fixtures に」。CLAUDE.md 0章は鍵ファイルのコミットを禁じ、scripts/compliance.py:34 は `-----BEGIN ... PRIVATE KEY-----` を秘密鍵として止める。既定の案はテストの中で毎回作る（コミットしない）。

---

## C. SPEC・PLAN・CLAUDE.md（下書きを含む）の食い違いと既定の答えの案

| # | 食い違い | 根拠 | 既定の答えの案 |
|---|---|---|---|
| 1 | 別リポジトリ・agentsTemplate・`/adapt`・ppew-core を git 依存 | PLAN:17, SPEC:196, SPEC:242-249, SPEC:274, 下書き:12-16 | G-12・D-001: このリポジトリの `crates/` に足し path 依存。`/adapt` はしない（RM:571-577） |
| 2 | 版が 0.1.0〜1.0.0（独立した版） | PLAN:7, 下書き:91-93, SPEC:252 | G-11=A: `VERSION` は1つのまま。節目ごとに小さい番号、MVP で真ん中（RM:567-570）。番号はその時の版から |
| 3 | 計測の bin 名 `bench-open` | PLAN:33, 35, 下書き:86, SPEC:232 | G-12: `pdf-bench-open`（ppew-slides が `bench-open` を使う。RM:577） |
| 4 | 担当の分け方（4人 vs 3人）と model・edit の持ち主 | 下書き:58-69, RM:490, RM:525 | RM の3人。model・edit も pdf-engine（B-3） |
| 5 | 上限つき読み込みを「ppew-core::package で展開」 | 下書き:77 | PDF は zip でない。ppew-pdfcore に PDF 用の上限を持つ（ppew-core の公開 API を変えない）（B-2） |
| 6 | 見本を使うテストの環境変数が `~/ppew-fixtures/sheets` | 下書き:85 | 誤記。`PPEW_FIXTURES=~/ppew-fixtures/pdf`（RM:500, 504） |
| 7 | PoC 不合格でるりあに相談・依存は先に確認・PDFium は相談 | PLAN:63, SPEC:30, SPEC:273, 下書き:43, 下書き:107 | D-026: PoC の不合格の既定の答え（RM:582-583）と G-13・G-30。PDFium だけは B-4 |
| 8 | アクションの「送信」を確認の後に実行する（AC-026）が、外部送信は作らない | SPEC:138 vs SPEC:51・CLAUDE.md 0章（ネットワーク） | 送信（フォームの送信など）は確認があっても実行しない。URL は Slides と同じく確認の後に OS の既定のブラウザへ渡すだけ（crates/ppew-slides/src/link.rs:1-30。http・https・mailto だけ）。アプリ自身は通信しない |
| 9 | 自動保存を「ppew-core に共通化」 | PLAN:148 | D-067・D-059: `crates/ppew-ui/src/files.rs` に共通化済み。それを使う |
| 10 | Windows で計測・OCR の精度 | PLAN:59, PLAN:98 | この Mac では cross の `cargo check` まで。計測と精度は手動確認待ち（G-30、RM:588。RM:519） |
| 11 | 画面の手順の検証が画面でない crate | PLAN:133（文字の編集の画面を ppew-pdfcore で）、PLAN:137（OCR の画面を ppew-ocr で） | engine の部分は PLAN のコマンドのまま、画面の部分に ppew-pdf のテスト（案）を足す（PD-M4-4・4-5） |
| 12 | OCR のバインディングが「apple-vision など」 | SPEC:194 vs G-13（RM:578「objc2 系の Vision」） | G-13 (1) の objc2 系。ppew-slides が固定している objc2 0.6・objc2-* =0.3.2（crates/ppew-slides/Cargo.toml:19-24）に揃え、版を2つ入れない |
| 13 | テスト用の証明書を tests/fixtures に置く | SPEC:247, SPEC:233 vs CLAUDE.md 0章・compliance.py:34 | テストの中で作る（B-5） |
| 14 | ブランチ名 `m1-t01-safe-package` | 下書き:95 | RM の `claude/<手順ID>`（RM:87-91） |
| 15 | AC-001 は「起動していない状態からダブルクリック」、PLAN の計測は開く時間 | SPEC:113 vs PLAN:34 | `pdf-bench-open` は開く〜1ページ目まで。起動を含む計測は手動確認待ち |
| 16 | 「パスワードは保存しない」と「キーチェーンを選んだときだけ OS に保存」 | SPEC:118（PDF のパスワード）, SPEC:124（証明書のパスワード） | 食い違いではない: キーチェーンは証明書のパスワードだけ。PDF を開くパスワードは保存しない |

---

## 1. チェックリスト（案）

### PDF（pdf/PLAN.md）

#### M0 準備
⇉ 並列: PD-M0-4a〜4d（lead＋Explore、ビルドなし）と PD-M0-2b（spec-analyst、ビルドなし）は同時に。PD-M0-5a〜5c は 4e の後。

- [ ] 🛑 **PD-M0-1** G-10・G-11・G-12 を既定の答えで仮決めし、DECISIONS に D-xxx で残す。見本（10個＝文字・スキャン・フォーム付き・署名付きを含む、100pages.pdf、スキャン PDF 3個（日本語）、POC-003 の見本5個。`~/ppew-fixtures/pdf/`）を HANDOFF「待っていること」に書く（G-14。待たない）（SPEC:33, 71-74、RM:566-579）｜担当 lead｜検証 `grep -n "ppew-fixtures/pdf" docs/HANDOFF.md`
- [ ] **PD-M0-2** CLAUDE.md の冒頭（いま作っているアプリ）・ディレクトリ配置・2章の表を PDF 用に直し、下書きから PDF に固有の決まりだけを足す: JavaScript を実行しない・リンク等は確認してから、注釈・フォーム・署名は追記保存・書き直しは署名の警告、証明書・パスワードをコミットもログ出力もしない（キーチェーンは選んだときだけ）、テスト用の証明書は自作（下書き:34-42、G-12。食い違い C-1〜14 の読み替えを書く）｜担当 lead｜検証 `grep -c "ppew-pdfcore" CLAUDE.md`（1以上）、`bash scripts/check.sh`
- [ ] **PD-M0-2b** `docs/CHECKS.md` に PDF の表（AC-001〜030・POC-001〜004。列は ID・区分・要求・期待・重み・状態・担当・根拠、状態は TODO）を足す（CLAUDE.md 1章の2、PLAN:177-215）｜担当 spec-analyst｜検証 `grep -c "^| AC-0" docs/CHECKS.md`（PDF 分が 30 増える）、`python3 scripts/project_check.py`
- [ ] **PD-M0-3** 担当 `pdf-engine`（`crates/ppew-pdfcore/`、`tests/fixtures/` の PDF 分）、`pdf-ocr`（`crates/ppew-ocr/`）、`pdf-ui`（`crates/ppew-pdf/`）を `.claude/templates/implementer.md` から作り、CLAUDE.md 2章の表に行を足す（RM:490、CLAUDE.md 2章の最後の箇条）｜担当 lead｜検証 `ls .claude/agents/pdf-*.md`、`grep -c "{{" .claude/agents/pdf-*.md`（0）
- [ ] **PD-M0-4a** hayro（hayro-interpret・hayro-syntax）・lopdf の最新版・ライセンス・ネットワーク系の依存の有無・unsafe の有無を調べて報告（SPEC:190-191, 203、G-13）｜担当 lead（調べ物は Explore）｜検証 報告を DECISIONS に D-xxx
- [ ] **PD-M0-4b** fresh-docs で hayro・lopdf を `docs/vendor/hayro/API-NOTES.md`・`docs/vendor/lopdf/API-NOTES.md` へ。hayro の描画先（独自の描画先を作る口）と未対応の機能、lopdf の追記保存（IncrementalDocument）・暗号化・読み込みの上限の有無を必ず書く（PLAN:24、SPEC:190-191, 200, 203）｜担当 lead（調べ物は Explore）｜検証 `ls docs/vendor/hayro docs/vendor/lopdf`
- [ ] **PD-M0-4c** fresh-docs で ISO 32000 の注釈・フォーム・署名・追記保存・暗号化（権限）・アクションと添付の章を `docs/vendor/pdf-spec/API-NOTES.md` へ（PLAN:24。暗号化・アクションは AC-006・026 のため）｜担当 lead（調べ物は Explore）｜検証 `ls docs/vendor/pdf-spec`
- [ ] **PD-M0-4d** fresh-docs で Vision（文字認識）と Windows.Media.Ocr（言語パックの条件を含む）を `docs/vendor/ocr/API-NOTES.md` へ（PLAN:24、SPEC:194, 203）｜担当 lead（調べ物は Explore）｜検証 `ls docs/vendor/ocr`
- [ ] 🛑 **PD-M0-4e** 「要確認」と SPEC の表に無い依存を G-13 の順で仮決めし D-xxx に: (1) 署名（RustCrypto の cms・x509-cert と p12 の読み込みの crate の実名、鍵の演算 rsa・p256 系・sha2）（SPEC:193, 272、G-30）(2) OCR の objc2 系の Vision（ppew-slides の固定に揃える。C-12）と `windows` クレート（SPEC:194）(3) キーチェーン（Mac・Windows。AC-012、SPEC:124）(4) PNG・JPEG の読み込み（AC-013、SPEC:125）。ネットワークを使わないことを確かめる（CLAUDE.md 0章）｜担当 lead（調べ物は Explore）｜検証 DECISIONS に D-xxx
- [ ] **PD-M0-5a** `crates/ppew-pdfcore`・`crates/ppew-ocr` を workspace の `members` に足す（中身は空。ppew-core は `workspace = true`。gpui に依存しない＝compliance.json の検査に ppew-pdfcore・ppew-ocr も足すかはリードが決める）（G-12、PLAN:24、下書き:13-14）｜担当 pdf-engine（ppew-ocr の Cargo.toml は pdf-ocr）｜検証 `bash scripts/check.sh`
- [ ] **PD-M0-5b** `crates/ppew-pdf` を足し、ダークの空ウィンドウ（ppew-sheets の起動部分と ppew-ui の配色を手本に）（PLAN:12, 25、D-041）｜担当 pdf-ui｜検証 `bash scripts/check.sh`、`cargo run -p ppew-pdf`（この Mac で目視）
- [ ] **PD-M0-5c** Windows 向けの確かめの道具を入れる（`rustup target add x86_64-pc-windows-gnu`、`brew install mingw-w64`）と、3つの crate の cross の check（PLAN:12「Mac と Windows で」、RM:660）｜担当 pdf-ui｜検証 `cargo check --target x86_64-pc-windows-gnu -p ppew-pdf -p ppew-pdfcore -p ppew-ocr`
- [ ] **PD-M0-6** M0 の版（G-11=A）｜担当 lead｜検証 `bash scripts/check.sh`（project_check が VERSION と Cargo.toml の一致を見る）

#### M1 PoC
⇉ 並列: pdf-engine の列（1a🛑→1b→1c→1d→1e→2a🛑→2b→3a→4🛑→5a→5b→6→7a→7b→7c）と pdf-ocr の列（8a→9）を最初から同時に。pdf-ui（2c→2d）は 2b の後に pdf-ocr と入れ替えで（ビルドする担当は2人まで）。grader の mutants（1h・3c・5d）の間はほかにビルドしない。

外部入力の読み込み（パーサ）は hayro（表示）と lopdf（書き込み・追記保存）の**2つ**が同じバイト列を解釈する（SPEC:190-191）。両方に上限・`Result`・panic の受け止め・fuzz の入口を付ける（SPEC:137, 170、CLAUDE.md 0章）。

- [ ] 🛑 **PD-M1-1a** T01-0 上限の置き場所（ppew-pdfcore の `load/limits`。C-5）と数字（入力ファイルの大きさ・ストリーム1つと合計の展開後の大きさ・展開率・入れ子の深さ・オブジェクト数・ページ数・画像1枚の画素数）を D-007 の前例で仮決め。メモリ 500MB（SPEC:137, 170）を超えない数字にする｜担当 lead（調べ物は Explore）｜検証 DECISIONS に D-xxx
- [ ] **PD-M1-1b** T01-a hayro で上限つきに解釈する入口（すべて `Result`、hayro の中の panic を受け止めて「このファイルは開けません」に）。上限は 1a の型1つにまとめ、hayro と lopdf の両方の経路で同じ値を使う（SPEC:137, 170、PLAN:31-35）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore load_security`
- [ ] **PD-M1-1c** T01-b 壊れた PDF の種類の表を作る（SPEC:137 に挙がる「壊れた PDF・不正な相互参照表・巨大な画像や圧縮爆弾・深い入れ子」を含めて20種。残りの種類は担当が一覧にし、1g で security-auditor が確かめる）。見本はテストの中で作るか `tests/fixtures/` に自作（RM:595-596）。上限ごとに「ちょうど」と「1つ超え」の両方（RM:597）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore load_security`
- [ ] **PD-M1-1d** T01-c lopdf の読み込みも同じ上限で包む（lopdf が上限を持たないなら、読む前に入力の大きさで断る・読み込みを panic から受け止める・展開の量を数えるなど、4b の資料で確かめた方法で）。1c の20種を lopdf の経路でも回す（SPEC:191, 170）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore load_security`
- [ ] 🛑 **PD-M1-1e** fuzz の入口の置き場所を仮決め（案 A: `crates/ppew-core/fuzz/` に入口を足す＝io の持ち場。SH-M5-5s2f の前例（RM:382）。案 B: `crates/ppew-pdfcore/fuzz/` を作る＝pdf-engine の持ち場）し、入口 `open_pdf_hayro`・`open_pdf_lopdf`（名前は案）を作る。種は 1c の再現ファイル（AC-025「fuzz テストを含む」SPEC:137）｜担当 lead → io（A）か pdf-engine（B）｜検証 `cargo +nightly fuzz build`（nightly が無ければ入れる。CLAUDE.md 8章「環境の知見」の fuzz の行）
- [ ] **PD-M1-1f** fuzz を回して PROGRESS に記録（`cargo +nightly fuzz run <入口> -- -max_total_time=600 -jobs=1 -rss_limit_mb=500`。SH-M5-5s9 の前例 RM:402）。落ちたら再現ファイルを残し pdf-engine へ｜担当 grader｜検証 PROGRESS に回数・時間・落ちた数
- [ ] **PD-M1-1g** security-auditor: 1b〜1d の読み込みの監査（上限の抜け・panic の経路・`unwrap`・ログに資料の文字列を出していないか）。指摘は pdf-engine へ（AC-025、SPEC:170）｜担当 security → pdf-engine｜検証 指摘の一覧（高・中は手順を足す）
- [ ] **PD-M1-1h**（D-052）1b〜1d の読み込みの mutants（`-f crates/ppew-pdfcore/src/load/...` に絞る）→ missed を pdf-engine へ｜担当 grader｜検証 印の無い missed 0件
- [ ] 🛑 **PD-M1-2a** T01-d 描画の流し方の棚卸し: hayro-interpret の描画先の呼び出し（4b の資料）と ppew-core の `DisplayItem`（display_list/mod.rs:85-120）を対照表にし、足りない物（ソフトマスク・シェーディング・合成モードなど）を数える。結論の案は A: DisplayItem に足す（共用 crate の公開 API の追加。RM:580 の「足すだけ」で、Slides・Sheets・Writer の SPEC と食い違わないことを確かめる）、B: hayro の画像化をページの画像としてキャッシュし、注釈など PPEW が描く物だけ描画命令にする。AC-003（低解像度で先に出す、SPEC:115）と合わせて決める（SPEC:190、PLAN:34）（B-1）｜担当 lead（調べ物は Explore）｜検証 DECISIONS に D-xxx
- [ ] **PD-M1-2b** T01-e 2a の形で1ページを描く関数（ページ番号を指定して描ける＝1ページ目を最優先にできる形）（PLAN:34, AC-001）｜担当 pdf-engine（DisplayItem を足すなら先に lead／render）｜検証 `cargo test -p ppew-pdfcore render_page`（案）
- [ ] **PD-M1-2c** T01-f ppew-pdf でファイルを開いて1ページ目を表示（`crates/ppew-pdf/src/page_view/`。PLAN:33）。開けないファイルは「このファイルは開けません」（SPEC:137）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf page_view`（案）、`cargo run -p ppew-pdf`（目視）
- [ ] **PD-M1-2d** T01-g 開く時間の計測 bin `pdf-bench-open`（開く〜1ページ目まで、5回の中央値。C-3・C-15、SPEC:113）｜担当 pdf-ui｜検証 `cargo run -p ppew-pdf --release --bin pdf-bench-open -- ~/ppew-fixtures/pdf/100pages.pdf`（見本が無ければ 2e の自作で）
- [ ] **PD-M1-2e** 自作の見本（G-14。100ページの PDF・文字の PDF・日本語・英語・部分化フォント・注釈・フォーム・署名付き）を作る手段を用意する（ppew-core の PDF 書き出し `render_pdf`（crates/ppew-core/src/pdf/mod.rs:103）・reportlab・soffice での変換など。Slides の `scripts/make_fixtures.py` と同じやり方）。人の資料は入れない｜担当 pdf-engine（scripts/ に置くなら lead）｜検証 `cargo test -p ppew-pdfcore fixtures`（案）
- [ ] **PD-M1-3a** T02-a lopdf で注釈を1つ足して追記保存。先頭のバイト列が元と同じテスト（AC-019(b)、PLAN:37-41）。保存はバイト列を返すだけ（ファイルに書くのは pdf-ui が ppew-ui::files で。D-059）｜担当 pdf-engine｜検証 `PPEW_FIXTURES=~/ppew-fixtures/pdf cargo test -p ppew-pdfcore incremental_save`（見本が無くても自作の見本で回る形に。RM:594-596）
- [ ] **PD-M1-3b** T02-b 外部ツールで確かめる: 追記保存した PDF を `pdfinfo`・`pdftoppm`・`pdftotext` が読めるか。`qpdf --check` はこの Mac に無い（2026-12-01 確認）ので、入れるかは lead が決める（CLAUDE.md 8章「外部ツールでも確かめる」）｜担当 grader｜検証 PROGRESS に結果
- [ ] **PD-M1-3c**（D-052）3a の保存の mutants｜担当 grader → pdf-engine｜検証 印の無い missed 0件
- [ ] 🛑 **PD-M1-4** T03-0 電子署名の crate（TBD-001）を G-30 の既定の答え（G-13 の (1)）で確定（0-4e の仮決めを PoC で使って確かめる）（SPEC:272、RM:588）｜担当 lead｜検証 DECISIONS に D-xxx
- [ ] 🛑 **PD-M1-4b** テスト用の証明書の作り方を仮決め（既定の案: テストの中で毎回作り、コミットしない。B-5、C-13）｜担当 lead｜検証 DECISIONS に D-xxx、`python3 scripts/compliance.py`
- [ ] **PD-M1-5a** T03-a 自作の証明書（.p12 を読む形）で署名欄を作って署名（追記保存で。証明書のパスワードは使い終わったら消す SPEC:173）（AC-010、PLAN:43-47）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore signature`
- [ ] **PD-M1-5b** T03-b 既存の署名の検証: 署名ごとに「有効 / 署名後に変更あり / 確認できない」と署名者・日時を返す。署名の中身（CMS・証明書）も外部入力として上限つきで読む（AC-011、SPEC:123, 170）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore signature`
- [ ] **PD-M1-5c** T03-c 外部ツールで確かめる: 5a で署名した PDF と、5a の後に 3a で注釈を足した PDF を `pdfsig`（この Mac にある）で検証し、署名が有効のままか（POC-002 の自動で確かめられる部分。Acrobat での確認は手動確認待ち、SPEC:72）｜担当 grader｜検証 PROGRESS に結果
- [ ] **PD-M1-5d**（D-052）5a・5b の mutants（署名の作成と検証）｜担当 grader → pdf-engine｜検証 印の無い missed 0件
- [ ] **PD-M1-6** T04-a 文字の並びから段落を推定する。判定できない所は1行単位にする印（SPEC:149）（POC-003、PLAN:49-53）｜担当 pdf-engine｜検証 `PPEW_FIXTURES=~/ppew-fixtures/pdf cargo test -p ppew-pdfcore text_edit_poc`
- [ ] **PD-M1-7a** T04-b 既存の PDF に部分化したフォントを書き込む土台（1つだけ作る。文字の編集 AC-017・OCR の文字の層 AC-018・フォームの見た目 AC-008 で共用。CLAUDE.md 2章「同じ操作を別々に実装しない」）。krilla は新しい文書を作る道具（docs/vendor/krilla/API-NOTES.md:3）なので、部分化（SPEC:192「krilla の部分化（subsetter）」）を使って lopdf で書き込む方法を 4b と krilla の資料で確かめる。共用 crate の公開 API を足す必要があれば止めて報告｜担当 pdf-engine（parley・krilla は render と相談）｜検証 `cargo test -p ppew-pdfcore font_embed`（案）
- [ ] **PD-M1-7b** T04-c 段落内で文字を足して流し込み直す（文字の配置は ppew-core の parley。下書き:39）（POC-003、AC-016）｜担当 pdf-engine｜検証 `PPEW_FIXTURES=~/ppew-fixtures/pdf cargo test -p ppew-pdfcore text_edit_poc`
- [ ] **PD-M1-7c** T04-d 部分化フォントに無い文字は同じ系統のフォント、無ければ同梱の Noto Sans JP（D-006）で 7a を使って入れ、そのことを返す（AC-017、SPEC:129）｜担当 pdf-engine｜検証 同上
- [ ] **PD-M1-8a** T05-a Mac の Vision で認識し、文字と枠（ページ上の位置）を返す（ppew-ocr は認識だけ。言語は日本語・英語）（AC-018、PLAN:55-59、SPEC:130）｜担当 pdf-ocr｜検証 `cargo test -p ppew-ocr ocr_japanese`
- [ ] **PD-M1-8b** T05-b 8a の結果を見えない文字の層としてページに足す（7a の土台を使う。見た目は変わらない）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore text_layer`（案）
- [ ] **PD-M1-8c** T05-c 文字の層を足した PDF で目的の語が見つかる（`pdftotext` と、M2 の検索ができたら ppew-pdfcore の検索でも）。1ページの時間を測る（POC-004、SPEC:74）｜担当 grader｜検証 PROGRESS に結果
- [ ] **PD-M1-9** T05-d Windows.Media.Ocr（`windows` クレート）。この Mac では cross の `cargo check` まで、精度は手動確認待ち（G-30、RM:588）｜担当 pdf-ocr｜検証 `cargo check --target x86_64-pc-windows-gnu -p ppew-ocr`
- [ ] **PD-M1-10a** T06-a POC-001〜004 の結果を PROGRESS に（自作の見本なら「仮」、見本待ちは「手動確認待ち」）（PLAN:61-64）｜担当 grader｜検証 PROGRESS に4行
- [ ] **PD-M1-10b** T06-b security-auditor: 署名の検証（5b）と OCR の層（8b）の読み込みの監査（1g の続き）｜担当 security → 担当｜検証 指摘の一覧
- [ ] 🛑 **PD-M1-10c** T06-c PoC の判定（仮の判定でもよい）。不合格なら PoC の不合格の既定の答え（RM:582-583）と G-30 で進む（PDFium は B-4）。M1 の版（G-11=A）｜担当 lead（アドバイザーに確認、RM:35）｜検証 `bash scripts/check.sh`

#### M2 読む
⇉ 並列: pdf-ui の列（0→1→2→3→4c→6→7c→8）と pdf-engine の列（4a→4b→5a→5b→7a）を同時に。PD-M2-0 は ui-engineer（ppew-ui）なので pdf-ui の 1 の前に1人で。5d・7d（mutants）の間はほかにビルドしない。

- [ ] **PD-M2-0**（D-041）PDF で要る共通の画面部品を ppew-ui に寄せる: リンクを開く前の確認（crates/ppew-slides/src/link.rs の `confirm_open`・`openable`）を ppew-ui に移し Slides はそれを使う（振る舞いは変えない）。ほかに要る物（ページ一覧・サムネイルなど）は2つ目のアプリが要るときに（D-041）｜担当 ui｜検証 `bash scripts/check.sh`
- [ ] **PD-M2-1** T01 編集画面の骨組み（道具バー＝注釈・フォーム・署名・ページ・文字・OCR・閲覧と「⌘K 機能を検索」、ページ一覧としおりの切り替え、中央、右パネル、幅1280未満で左右を畳む、起動画面＝最近のファイル・「開く」「結合」、ダーク、ページは PDF の色のまま）（AC-029、SPEC:98-107, 141, 209-219、PLAN:69-72）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf ui_layout`
- [ ] **PD-M2-2** T02-a 低解像度で先に出して描き直す、ページのキャッシュ（メモリ 500MB を超えない量で。AC-028）（AC-003、SPEC:115、PLAN:74-77）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf render_cache`
- [ ] **PD-M2-3** T02-b 単ページ・連続・見開き、ズーム 10〜800%（AC-003、SPEC:104, 115）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf render_cache`
- [ ] **PD-M2-4a** T03-a ページの文字を取り出して全文検索（日本語・英語・大文字小文字の区別を選べる、当たりの位置を返す）（AC-004、SPEC:116）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore search`
- [ ] **PD-M2-4b** T03-b しおり（目次）を読む（上限つき。外部入力）とページ番号への移動先（AC-005、SPEC:117）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore outline`
- [ ] **PD-M2-4c** T03-c 検索の画面（一覧・順に移動・強調）、しおりとページ一覧のクリック・ページ番号の入力での移動（AC-004・005）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf -- search_ui navigation`（案）
- [ ] **PD-M2-5a** T04-a 開くパスワード付き PDF を開く（hayro・lopdf の暗号化の対応は 4b の資料で確かめる。足りなければ止めて報告）。間違いは区別できる `Err` で返す。パスワードは保存しない・使い終わったら消す（AC-006、SPEC:118, 173、PLAN:83-85）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore encrypted`
- [ ] **PD-M2-5b** T04-b 権限（編集の制限）を読み、編集の前に権限パスワードを求める状態を返す（SPEC:148）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore encrypted`
- [ ] **PD-M2-5c** T04-c パスワード入力のダイアログ（「パスワードが違います」、SPEC:118）と権限の通知（「この PDF は編集が制限されています。権限のパスワードを入力してください」、SPEC:148）。パスワードをログに出さない（SPEC:161）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf password_dialog`（案）
- [ ] **PD-M2-5d**（D-052）5a・5b の暗号化の読み込みの mutants｜担当 grader → pdf-engine｜検証 印の無い missed 0件
- [ ] **PD-M2-6** T05 閲覧モード（⌘⇧R / Ctrl+Shift+R・道具バー・コマンド検索、100ms 以内、道具バーと右パネルを隠す、変更と自動保存を止める、同じ操作で戻る。開いた直後は編集モード）（AC-024、SPEC:136, 221、PLAN:87-90）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf reader_mode`
- [ ] **PD-M2-7a** T06-a リンク・アクション（URL を開く・他のファイルを開く・送信）・添付ファイルの一覧を読む（上限つき。JavaScript は読んでも実行の仕組みを持たない。通信しない）（AC-026・027、SPEC:138-139, 171-172、PLAN:92-94）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore -- actions attachments`
- [ ] **PD-M2-7b** T06-b 添付ファイルの中身を取り出してバイト列で返す（保存は画面側。直接は開かない）（AC-027）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore attachments`
- [ ] **PD-M2-7c** T06-c 画面: リンク・アクションは確認ダイアログの後だけ（PD-M2-0 の部品。送信は実行しない＝C-8）、添付ファイルの一覧と保存（開くボタンは作らない）（AC-026・027）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf -- link_confirm attachments_ui`（案）
- [ ] **PD-M2-7d**（D-052）7a・7b の読み込みの mutants｜担当 grader → pdf-engine｜検証 印の無い missed 0件
- [ ] **PD-M2-8** T07 Windows 対応（cross の `cargo check` まで。Windows での計測 AC-002 は手動確認待ち）（PLAN:96-98、C-10）｜担当 pdf-ui｜検証 `cargo check --target x86_64-pc-windows-gnu -p ppew-pdf`
- [ ] **PD-M2-9a** M2 の検証: check.sh、CHECKS の PDF 表の状態、外部ツール（`pdftotext` で検索の当たりの数を比べる）｜担当 grader｜検証 `bash scripts/check.sh`
- [ ] **PD-M2-9b** ui-reviewer: 編集画面・閲覧モード・ダイアログの配置・ダーク・状態の抜け（SPEC:207-223）｜担当 ui-review → pdf-ui｜検証 指摘の一覧
- [ ] **PD-M2-9c** security-auditor: 暗号化（パスワードの扱い・ログ）・リンク・アクション・添付（確認なしの通信 0件 AC-026）｜担当 security → 担当｜検証 指摘の一覧
- [ ] **PD-M2-9d** fuzz に M2 で足した読み込み（しおり・アクション・添付・暗号化）が入口から届くか確かめ、届かなければ入口を足して回す（1e・1f と同じ）｜担当 grader（入口を足すのは 1e の持ち主）｜検証 PROGRESS に回数・落ちた数
- [ ] **PD-M2-9e** M2 の版（G-11=A）｜担当 lead｜検証 `bash scripts/check.sh`

#### M3 書き込む
⇉ 並列: PD-M3-1b の後、pdf-engine の列（2a→2b→2c→2d→3a→3b→3c）と pdf-ui の列（2e→2f→3d→4a→4b）を同時に（ui は engine の対応する手順の後）。mutants（2g・3e）の間はほかにビルドしない。

- [ ] **PD-M3-1a** T01-a 文書モデルの型（注釈・フォームの欄・署名・ページ。追記保存のためにオブジェクト番号への対応を持つ）（SPEC:281-291 の用語、下書き:60, 79）。持ち主は B-3 の決めに従う｜担当 pdf-engine（B-3 でリードなら lead）｜検証 `cargo test -p ppew-pdfcore model`（案）
- [ ] **PD-M3-1b** T01-b 編集の操作と逆操作、元に戻す200回、変更箇所を保存に伝える（AC-023、SPEC:135、PLAN:103-105、下書き:79）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore edit_undo`
- [ ] **PD-M3-2a** T02-a 注釈: マーカー・下線・取り消し線を PDF 標準の注釈として追記保存（Acrobat とブラウザで見えるのに要る物は 4c の資料で確かめる）（AC-007、SPEC:119、PLAN:107-109）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore annotations`
- [ ] **PD-M3-2b** T02-b 注釈: 手書き・付箋メモ・文字（文字は 7a のフォントの土台を使う）｜担当 pdf-engine｜検証 同上
- [ ] **PD-M3-2c** T02-c 注釈: 図形（四角・丸・線・矢印）・スタンプ｜担当 pdf-engine｜検証 同上
- [ ] **PD-M3-2d** T02-d 色・太さ・透明度の変更、移動・削除を編集の操作に（元に戻せる）（AC-007、AC-023）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore -- annotations edit_undo`
- [ ] **PD-M3-2e** T02-e 画面: 注釈の道具と作成中の描画（入力から反映まで 16ms の形で。AC-030）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf annotate_ui`（案）
- [ ] **PD-M3-2f** T02-f 画面: 注釈の選択・移動・削除と右パネル（色・太さ・透明度）（AC-007、SPEC:105）｜担当 pdf-ui｜検証 同上
- [ ] **PD-M3-2g**（D-052）2a〜2d の保存の mutants｜担当 grader → pdf-engine｜検証 印の無い missed 0件
- [ ] **PD-M3-2h** 外部ツールで確かめる: 注釈を付けて保存した PDF を `pdftoppm` で画像にして注釈が見えるか（自動で見られる範囲。Acrobat とブラウザは手動確認待ち、PLAN:109）｜担当 grader｜検証 PROGRESS に結果
- [ ] **PD-M3-3a** T03-a AcroForm を読む（文字・チェック・ラジオ・リスト・プルダウン、計算・検証つきの欄の印、XFA の判定）。上限つき（AC-008・009、SPEC:120-121、PLAN:111-113）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore acroform`
- [ ] **PD-M3-3b** T03-b 記入と追記保存（欄の見た目の作り直しは 7a のフォントの土台を使う）（AC-008）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore acroform`
- [ ] **PD-M3-3c** T03-c JavaScript を一度も実行しないことのテスト（計算・検証・開いたときの動作つきの見本で、値が保存済みのまま）（AC-009）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore no_javascript`
- [ ] **PD-M3-3d** T03-d 画面: 欄への記入、Tab で次の欄、計算つきの欄に「この PDF の計算や検証は動きません」、XFA に「この形式のフォームにはまだ記入できません」（AC-008・009、SPEC:121, 151）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf form_ui`（案）
- [ ] **PD-M3-3e**（D-052）3a・3b の読み込み・保存の mutants｜担当 grader → pdf-engine｜検証 印の無い missed 0件
- [ ] **PD-M3-4a** T04-a 右パネルは選んだ物の設定だけ（注釈の色と太さ・フォーム・署名の情報・文字の書式）（AC-022、SPEC:105, 134）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf inspector`
- [ ] **PD-M3-4b** T04-b コマンド検索（ppew-ui の command_palette を使う。道具バーと右パネルの全機能、上位3件以内、Enter で実行）（AC-022、PLAN:115-117）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf command_palette`
- [ ] **PD-M3-5a** M3 の検証: check.sh・CHECKS｜担当 grader｜検証 `bash scripts/check.sh`
- [ ] **PD-M3-5b** ui-reviewer: 注釈・フォーム・右パネル・コマンド検索・キーボードだけでの操作（SPEC:177）｜担当 ui-review → pdf-ui｜検証 指摘の一覧
- [ ] **PD-M3-5c** M3 の版（G-11=A）｜担当 lead｜検証 `bash scripts/check.sh`

#### M4 署名・ページ・文字・OCR
⇉ 並列: pdf-ui の列（1a→1b→2b→2c→3c→3d→4b→5a）と pdf-engine の列（2a→3a→3b→4a）を同時に。pdf-ocr（5b）は engine が空いた時に。mutants（3e）の間はほかにビルドしない。

- [ ] **PD-M4-1a** T01-a 証明書（.p12 / .pfx）の選択とパスワード入力。パスワードは保存しない、「OS のキーチェーンに保存する」を選んだときだけ保存（0-4e の crate）。証明書はファイルの場所だけ設定に残す（AC-012、SPEC:124, 159、PLAN:122-125）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf signature_ui`
- [ ] **PD-M4-1b** T01-b 署名の見た目（名前・日付・画像）と、署名欄か任意の場所への署名（M1-5a の関数を使う）（AC-010、SPEC:122）｜担当 pdf-ui｜検証 同上
- [ ] **PD-M4-1c** 外部ツールで確かめる: 画面の流れで署名した PDF を `pdfsig` で（Acrobat は手動確認待ち）｜担当 grader｜検証 PROGRESS に結果
- [ ] **PD-M4-2a** T01-c 画像の署名（PNG・JPEG、背景の透明化）と手書きの線をページに置く関数（画像も外部入力なので上限つき）（AC-013、SPEC:125）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore stamp_signature`（案）
- [ ] **PD-M4-2b** T01-d 手書き（マウス・トラックパッド・ペン）・画像の署名の登録（設定の場所 SPEC:158）と配置｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf signature_ui`
- [ ] **PD-M4-2c** T01-e 署名の検証結果の表示（署名ごとに「有効 / 署名後に変更あり / 確認できない」と署名者・日時、署名欄の状態）（AC-011、SPEC:123, 222）｜担当 pdf-ui｜検証 同上
- [ ] **PD-M4-3a** T02-a ページの並べ替え・回転・削除・空白ページと他 PDF のページの挿入・抽出（新しい PDF に）。しおりとリンクは残ったページについて保つ（AC-014、SPEC:126、PLAN:127-129）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore page_ops`
- [ ] **PD-M4-3b** T02-b 結合、範囲・ページ数・しおりごとの分割（AC-015、SPEC:127）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore merge_split`
- [ ] **PD-M4-3c** T02-c 画面: ページ一覧のドラッグで並べ替え、右クリックで回転・削除・挿入・抽出（SPEC:103）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf page_list`（案）
- [ ] **PD-M4-3d** T02-d 画面: 結合・分割の設定のダイアログ、起動画面の「結合」（SPEC:100, 107）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf merge_dialog`（案）
- [ ] **PD-M4-3e**（D-052）3a・3b の mutants（書き直し保存を作る所）｜担当 grader → pdf-engine｜検証 印の無い missed 0件
- [ ] **PD-M4-4a** T03-a 文字の編集の残り: 消す・置き換える、フォント・大きさ・色の変更、段落からあふれる判定（ページをまたいで送らない）（AC-016、SPEC:128、PLAN:131-133）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore text_edit`
- [ ] **PD-M4-4b** T03-b 文字の編集の画面（「段落からあふれます」「この部分は1行ずつの編集になります」、代わりのフォントで入れた通知。入力から反映まで 16ms の形で）（AC-016・017・030、SPEC:128-129, 149）（C-11）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf text_edit_ui`（案）
- [ ] **PD-M4-4c** 外部ツールで確かめる: 文字を足した PDF を `pdftotext`・`pdffonts` で（足した文字が取り出せる・代わりのフォントが埋め込まれている）。Acrobat は手動確認待ち｜担当 grader｜検証 PROGRESS に結果
- [ ] **PD-M4-5a** T04-a OCR の画面（言語 日本語・英語の選択、進み具合、OCR 中の状態）（AC-018、SPEC:130, 222、PLAN:135-137）（C-11）｜担当 pdf-ui｜検証 `cargo test -p ppew-ocr`、`cargo test -p ppew-pdf ocr_ui`（案）
- [ ] **PD-M4-5b** T04-b Windows で日本語の OCR が使えないことを返す API と、画面の案内「日本語の文字認識には Windows の日本語言語パックが必要です」（SPEC:130, 152）｜担当 pdf-ocr → pdf-ui｜検証 `cargo check --target x86_64-pc-windows-gnu -p ppew-ocr -p ppew-pdf`
- [ ] **PD-M4-6a** M4 の検証: check.sh・CHECKS｜担当 grader｜検証 `bash scripts/check.sh`
- [ ] **PD-M4-6b** ui-reviewer: 署名・ページ一覧・文字の編集・OCR の画面｜担当 ui-review → pdf-ui｜検証 指摘の一覧
- [ ] **PD-M4-6c** security-auditor: 証明書とパスワード（保存しない・ログに出さない・使い終わったら消す・キーチェーンは選んだときだけ）、画像の署名の読み込み、書き直し保存（AC-012、SPEC:173, 161）｜担当 security → 担当｜検証 指摘の一覧
- [ ] **PD-M4-6d** M4 の版（G-11=A）｜担当 lead｜検証 `bash scripts/check.sh`

#### M5 保存と仕上げ（MVP）
⇉ 並列: pdf-engine（1a→1c）と pdf-ui（1b→2a→2b→2c）。perf（3a〜3d）は 2 の後に1人で。監査（4a〜4c）は読むだけなので並べてよい。

- [ ] **PD-M5-1a** T01-a 保存方式の切り替え: 注釈・フォーム・署名だけなら追記保存、作りが変わる操作（ページ操作・結合・文字の編集など）は書き直し保存。署名があるかどうかを返す（AC-019・020、SPEC:131-132、PLAN:141-144）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore save_modes`
- [ ] **PD-M5-1b** T01-b 画面: 書き直しの前に「この操作をすると、付いている署名が無効になります」と警告し、続けたときだけ書き直す（AC-020、SPEC:150）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf signature_warning`（案）
- [ ] **PD-M5-1c** T01-c AC-019(a) 何も変えずに保存したファイルが開ける・(b) 先頭のバイト列が残る、を自作の見本で（実物の見本10個は `PPEW_FIXTURES`）｜担当 pdf-engine｜検証 `PPEW_FIXTURES=~/ppew-fixtures/pdf cargo test -p ppew-pdfcore save_modes`
- [ ] **PD-M5-1d**（D-052）1a・1c の保存の mutants｜担当 grader → pdf-engine｜検証 印の無い missed 0件
- [ ] **PD-M5-2a** T02-a 自動保存（2秒）・控え（最新10個、30日で削除、`PPEWPDF/backups/`）・一時ファイルに書いて差し替え。`ppew_ui::files` を使う（C-9、D-059・D-067）（AC-021、SPEC:133, 158）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf autosave_atomic`
- [ ] **PD-M5-2b** T02-b 外での変更（3秒以内に通知、選ぶまで自動保存を止める。選択肢は Sheets と揃える D-075）、閉じるときの保存（SH-M5-5u8 の前例）（AC-023、SPEC:135）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf external_change`
- [ ] **PD-M5-2c** T02-c .pdf の既定アプリ登録の手順を README に（実行は人間）（AC-023、PLAN:148）｜担当 pdf-ui｜検証 `grep -n "既定" crates/ppew-pdf/README.md`
- [ ] **PD-M5-2d**（D-052）2a・2b の自動保存の mutants｜担当 grader → pdf-ui｜検証 印の無い missed 0件
- [ ] **PD-M5-3a** T03-a 開く速さ（AC-001。Windows の AC-002 は手動確認待ち）｜担当 perf｜検証 `cargo run -p ppew-pdf --release --bin pdf-bench-open -- <100ページの見本>`
- [ ] **PD-M5-3b** T03-b メモリ: 100ページを全部1回ずつ表示して 500MB 以下（AC-028）、壊れた PDF の20種で 500MB を超えない（AC-025）。測り方（OS の計測ツールか rss の上限）を決めて PROGRESS に（PLAN:153）｜担当 perf｜検証 PROGRESS に数字
- [ ] **PD-M5-3c** T03-c ズーム・スクロールの更新 16ms（AC-003）、注釈・フォーム・文字の編集の入力から反映 16ms の 95 パーセンタイル（AC-030）、閲覧モードの切り替え 100ms（AC-024）｜担当 perf｜検証 PROGRESS に数字
- [ ] **PD-M5-3d** T03-d 検索 100ページで1秒（AC-004）、OCR 1ページ3秒（AC-018、M1 の Mac）｜担当 perf｜検証 PROGRESS に数字
- [ ] **PD-M5-4a** T04-a security-auditor の全体監査（AC-025〜027、SPEC:166-175。JavaScript を実行する仕組みが無いこと、確認なしの通信 0件、添付を直接開かないこと）｜担当 security → 担当｜検証 指摘の一覧
- [ ] **PD-M5-4b** T04-b ui-reviewer の全体監査（SPEC:9章、AC-029）｜担当 ui-review → pdf-ui｜検証 指摘の一覧
- [ ] **PD-M5-4c** T04-c release-auditor（`/preflight` の前の確認）｜担当 release → 担当｜検証 指摘の一覧
- [ ] **PD-M5-4d** T04-d fuzz を全部の入口で回し直す（1f と同じ、nightly）｜担当 grader｜検証 PROGRESS に回数・落ちた数
- [ ] **PD-M5-4e** T04-e 指摘の修正（指摘ごとに a/b/c をここに書き足す。Sheets の SH-M5-5u・5s の形）｜担当 指摘の場所の担当｜検証 各指摘の検証と `bash scripts/check.sh`
- [ ] **PD-M5-5a** T04-f AC-001〜030 の判定（grader が check.sh を回して PROGRESS と CHECKS に記録。手動分は手動確認待ち）（SPEC:66、PLAN:155-158）｜担当 grader｜検証 `bash scripts/check.sh`
- [ ] **PD-M5-5b** T04-g `docs/ACROBAT_PARITY.md`（Acrobat の機能一覧を「対応 / 一部 / 未対応 / 作らない」で）（SPEC:50、PLAN:157, 167）｜担当 lead（調べ物は Explore）｜検証 `ls docs/ACROBAT_PARITY.md`
- [ ] **PD-M5-5c** T04-h `/preflight`｜担当 release｜検証 指摘 0件
- [ ] **PD-M5-5d** T04-i 版（G-11=A なら真ん中を上げる。AC が未達なら D-035 の前例で小さい番号。アドバイザーに確認）｜担当 lead｜検証 `bash scripts/check.sh`

---

## D. 対応の確かめ（AC・POC → 新 ID）

| AC / POC | 手順 |
|---|---|
| POC-001 | 1b, 2a〜2e, 10a, 10c |
| POC-002 | 3a〜3c, 4, 5a〜5d, 10a |
| POC-003 | 6, 7a〜7c, 10a |
| POC-004 | 8a〜8c, 9, 10a |
| AC-001 | M1-2d, M5-3a |
| AC-002 | M2-8, M5-3a（手動確認待ち） |
| AC-003 | M1-2a, M2-2, M2-3, M5-3c |
| AC-004 | M2-4a, M2-4c, M5-3d |
| AC-005 | M2-4b, M2-4c |
| AC-006 | M2-5a〜5d |
| AC-007 | M3-2a〜2h |
| AC-008 | M1-7a, M3-3a, 3b, 3d |
| AC-009 | M3-3a, 3c, 3d |
| AC-010 | M1-5a, 5c, M4-1b, 1c |
| AC-011 | M1-5b, M4-2c |
| AC-012 | M0-4e, M4-1a, M4-6c |
| AC-013 | M0-4e, M4-2a, 2b |
| AC-014 | M4-3a, 3c |
| AC-015 | M4-3b, 3d |
| AC-016 | M1-6, 7b, M4-4a, 4b |
| AC-017 | M1-7a, 7c, M4-4b |
| AC-018 | M1-8a〜8c, 9, M4-5a, 5b, M5-3d |
| AC-019 | M1-3a, M5-1a, 1c |
| AC-020 | M5-1a, 1b |
| AC-021 | M5-2a |
| AC-022 | M3-4a, 4b |
| AC-023 | M3-1b, M5-2b, 2c |
| AC-024 | M2-6, M5-3c |
| AC-025 | M1-1a〜1h, M2-9d, M5-3b, 4d |
| AC-026 | M2-0, 7a, 7c, 9c |
| AC-027 | M2-7a〜7c |
| AC-028 | M2-2, M5-3b |
| AC-029 | M2-1 |
| AC-030 | M3-2e, M4-4b, M5-3c |

## E. 不明のまま残したもの（推測で埋めていない）
- 上限の数字（入れ子の深さ・オブジェクト数・展開量）: SPEC に無い（SPEC:170）。PD-M1-1a で決める。
- AC-025 の「20種」の中身: SPEC:137 は4種だけを挙げる。残りは PD-M1-1c で担当が一覧にし、1g で監査する。
- hayro・lopdf の暗号化・描画先・上限の対応: 未確認（SPEC:203「要確認」）。PD-M0-4b で調べる。
- 既存の PDF に部分化フォントを書き込む方法（krilla の部分化を lopdf と組み合わせられるか）: 未確認。PD-M1-7a で確かめる。
- p12 の読み込みとキーチェーンの crate の実名: 未確認。PD-M0-4e。
- `qpdf` を入れるか: この Mac に無い。PD-M1-3b で lead が決める。

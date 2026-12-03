# PPEW Writer の細かい手順（案）

作成: 2026-12-01（spec-analyst。コードは書いていない・cargo は回していない）。
**位置づけ: 案。** リードが確かめて `docs/ROADMAP.md` 1章の Writer 節（いまの 415〜485 行）と置き換える。書式は ROADMAP 1章の Sheets 節と同じ（`- [ ] **ID** 中身｜担当｜検証`）。
根拠の略記: SPEC = `docs/writer/SPEC.md:行`、PLAN = `docs/writer/PLAN.md:行`、RM = `docs/ROADMAP.md:行`、PREP = `docs/writer/PREP.md` の節・WD-xx、D-xxx = `docs/DECISIONS.md`。

記号: 🛑 方針の分かれ目（RM 2章の既定の答えで仮決めして進む。直前に advisor）／⏸ るりあの物待ち（飛ばして先へ）／⇉ 並列にできる組／**m** の付いた手順 = mutants（D-052。保存・読み込みを変えた手順の後だけ、`-f` でそのファイルに絞る）。

---

## A. リードに決めてほしいこと（STEPS を ROADMAP に入れる前に）

1. **ページ割りの担当（WD-04）。** G-20 の既定（RM:587）でページ割りを `crates/ppew-wml/src/pagination/` に置くと、いまの担当 render（CLAUDE.md 2章の持ち場は ppew-core の layout/chart/pdf だけ）では書けない。この案は **WR-M0-3 で render の持ち場に `crates/ppew-wml/src/pagination/` と `crates/ppew-wml/tests/pagination/` を足す**前提（engine と render を2列で同時に動かすため）。捨てた案: 全部 writer-engine（M1 で列が1本になる）、draft の layout-engineer を新設（担当が増える。CLAUDE.draft.md:57）。
2. **.docx の読み書きの場所（WD-05）。** Sheets の前例（ppew-sml は quick-xml で自分で読み、ppew-ooxml からは保存の入口 `PartChanges`・`save_with_parts_to_vec` だけを使う。`crates/ppew-sml/Cargo.toml`、D-038・D-058）に倣い、**ppew-wml（writer-engine）が読み、保存は ppew-ooxml の既存の入口を使う。ppew-ooxml の公開 API は変えない**前提。いまの WR-M1-2 の「ppew-ooxml の WordprocessingML（io）」はこれで書き換えた。ppew-ooxml の XML の木（`mod raw`、非公開。`crates/ppew-ooxml/src/lib.rs:9`）と D-094 の木の上限は使えないので、ppew-wml に自前の上限が要る（WR-M1-2a・WR-M2-1a）。
3. **版（WD-01）。** PLAN:7 と SPEC:246 の 0.1.0〜1.0.0 は使わず G-11=A（RM:567）。Sheets の MVP（SH-M5-6）が済んでいないので、Writer の M0 の番号はここでは書かない（各「版」の手順は「G-11=A で次の小さい番号、MVP で真ん中の番号」）。
4. **自作の見本の作り方。** RM:579（G-14）は python-docx・soffice を挙げるが、この Mac には python-docx・openpyxl・soffice が無い（2026-12-01 に `python3 -c "import docx"` と `which soffice` で確認）。この案は **Python の zipfile で WordprocessingML を直接書く**（SL-M8-1 と同じやり方）前提。python-docx を入れるなら G-13 扱いで D-xxx。
5. **PLAN に無い手順を a/b/c で足した。** どれも PLAN の対応表（PLAN:182-222）のタスクの一部として書いた（CLAUDE.md 7章）: しおり（AC-022→M2-T04）、.doc/.rtf/.txt の別名保存（AC-005→M2-T01、仕組みは M5-T01 で D-061 に倣う）、新しい文書の既定と Noto Serif JP の同梱（AC-032→M3-T02、D-006 に倣う。フォントの追加はリードが確かめる）、.docx の fuzz の入口（AC-026→M2-T01、SH-M5-5s2f の前例）、.doc の office_oxide の資料（vendor は .ppt だけ。PREP 2-4）。
6. **複数行の文字入力・IME の核（ppew-ui）。** ppew-ui にあるのは 1 行の `line_input.rs` だけ。Slides の複数行の編集は `crates/ppew-slides/src/text_editing.rs`。D-041「2つ目のアプリが要るときに移す」に従い WR-M3-0 を置いたが、要るかどうかは WR-M3-0 の調べで決める（骨組みは変わらない）。

---

## B. いまの Writer 節との対応表（旧 ID → 新 ID）

| 旧 ID（RM 行） | 新 ID | 変えたこと |
|---|---|---|
| WR-M0-1（418） | WR-M0-1a・1b・1c・1d | 🛑 を版・ページ割り・読み書きの場所・見本の依頼に分けた |
| WR-M0-2（419） | WR-M0-2 | 読み替え（WD-03・06・12〜15）を足した |
| WR-M0-3（420） | WR-M0-3 | render の持ち場の追加（A-1）を足した |
| WR-M0-4（421） | WR-M0-4a〜4e | pulldown-cmark・ECMA-376・.doc・しおり・RTF の調べに分けた |
| WR-M0-5・6（422・423） | 同じ | — |
| — | WR-M1-0a・0b・0c（新） | 自作の見本（G-14）を3回に分けた |
| WR-M1-1（428） | WR-M1-1a・1b | 型を2回に分けた |
| WR-M1-2（429） | WR-M1-2a〜2d・2m | 担当を io→writer-engine（A-2）、部品ごとに分けた |
| WR-M1-3（430） | WR-M1-3（⏸）・3b | 自作見本の仮の期待値を 3b に分けた |
| WR-M1-4（431） | WR-M1-4a・4b | 行分けと禁則に分けた |
| WR-M1-5（432） | WR-M1-5a・5b | 改ページ系と表の分割に分けた |
| WR-M1-6（433） | WR-M1-6a・6b・6c | 脚注・段組み・比較テストに分けた |
| WR-M1-7（434） | WR-M1-7a・7m | mutants を足した |
| WR-M1-8（435） | WR-M1-8a・8b・8c | 描画命令（render）・画面（ui）・計測（perf）に分けた |
| WR-M1-9（436） | WR-M1-9 | — |
| WR-M2-1（441） | WR-M2-1a・1b・1c・1m | fuzz の入口と実行を足した |
| WR-M2-2（442） | WR-M2-2a〜2d・2m | .docm・.doc・.txt・保存の可否に分けた |
| WR-M2-3（443） | WR-M2-3・3m | — |
| WR-M2-4（444） | WR-M2-4a（🛑）・4b・4m | 決めると作るを分けた |
| WR-M2-5（445） | WR-M2-5 | 検証を `vertical` に（ページ割りの持ち場のテスト） |
| WR-M2-6（446） | WR-M2-6a・6b・6c | 骨組み・起動画面・見出しで移動に分けた |
| WR-M2-7（447） | WR-M2-7a・7b | ヘッダーフッターと画像の折り返し（段組みは WR-M1-6b） |
| WR-M2-8（448） | WR-M2-8a〜8d・8m | フィールド・フォント・外部参照・通知の画面に分けた |
| WR-M2-9（449） | WR-M2-9a・9b（🛑） | しおりを足した |
| WR-M2-10（450） | WR-M2-10 | — |
| WR-M2-11（451） | WR-M2-11a〜11d | security 監査と修正を足した |
| — | WR-M3-0（新） | ppew-ui の文字入力の核（A-6） |
| WR-M3-1（456） | WR-M3-1a・1b | 操作と「保存へ伝える」に分けた |
| WR-M3-2（457） | WR-M3-2 | — |
| WR-M3-3（458） | WR-M3-3a〜3d・3e1・3e2・3f1・3f2 | 入力・書式・貼り付け・新しい文書（AC-032）に分けた |
| WR-M3-4（459） | WR-M3-4a・4b（engine）・4c（ui） | スタイルと番号を分け、画面を足した |
| WR-M3-5〜8（460〜463） | 各 a（engine）・b（ui） | 画面の手順を足した |
| WR-M3-9（464） | WR-M3-9a・9b・9c・9d | 右パネル・コマンド検索・見出しの移動に分けた |
| WR-M3-10（465） | WR-M3-10 | — |
| WR-M3-11（466） | WR-M3-11a〜11c | ui-review 監査と修正を足した |
| WR-M4-1〜5（471〜475） | 各 a（engine）・b（ui） | — |
| WR-M4-6（476） | WR-M4-6a・6b・6m | mutants を足した |
| WR-M4-7（477） | WR-M4-7a・7b | 検証と版に分けた |
| WR-M5-1（480） | WR-M5-1a〜1g・1m・1x | 部品ごと・別名保存・外部ツールに分けた |
| WR-M5-2（481） | WR-M5-2a〜2d・2m | bundle-macos.sh（2d）を足した |
| WR-M5-3（482） | WR-M5-3a・3b | 計測と修正に分けた |
| WR-M5-4（483） | WR-M5-4a〜4d | 監査役ごとに分けた |
| WR-M5-5（484） | WR-M5-5 | — |

数: M0 13・M1 25・M2 32・M3 31・M4 15・M5 21（計 137）。

---

## C. 手順（ROADMAP 1章の Writer 節に入れる形）

### Writer（writer/PLAN.md）

#### M0 準備
⇉ 並列: WR-M0-3 の後、WR-M0-4a〜4e（Explore。読むだけ・ビルドなし）と WR-M0-5（writer-ui）を同時に。

- [ ] 🛑 **WR-M0-1a** G-10（Sheets の最後の手順 SH-M5-6 が ⏸ を除いて済んだか）と G-11=A（WD-01: PLAN の 0.1.0〜1.0.0 は使わない）を仮決めして D-xxx に（RM:566-570、SPEC:246、PLAN:7）｜担当 lead
- [ ] 🛑 **WR-M0-1b** G-20=A（ページ割りは `crates/ppew-wml/src/pagination/`、parley を直接使う、ppew-core は変えない。PREP 2-2）と WD-03（draft の「文字の配置は ppew-core」の1行の読み替え）・WD-04（render の持ち場に ppew-wml の pagination を足す。A-1）を仮決め（RM:587、SPEC:30・188、PLAN:39、CLAUDE.draft.md:38）｜担当 lead
- [ ] 🛑 **WR-M0-1c** WD-05: .docx の読みは ppew-wml（quick-xml と `ppew_core::package`）、保存は ppew-ooxml の `save_unchanged_to_vec`・`save_with_changes_to_vec`・`save_with_parts_to_vec` を使う。ppew-ooxml の公開 API は変えない（A-2。SPEC:187、PLAN:33・45、D-008・D-038・D-058）｜担当 lead
- [ ] **WR-M0-1d** HANDOFF「待っていること」に見本の依頼を書く（G-14。待たない）: .docx 10個（POC-002 のため変更履歴・コメント・目次・フィールド・脚注を含むもの）・30pages.docx・各見本の Word の改ページ位置（ページ数と各ページ先頭の段落番号と行）・.doc 3・.docm 2・.rtf 2・.txt（UTF-8 と Shift_JIS）・.md 3・縦書きの .docx（`~/ppew-fixtures/writer/`。SPEC:66-67・113・109、PREP 1 の表）｜担当 lead
- [ ] **WR-M0-2** WR-M0-1a〜1c を DECISIONS に。CLAUDE.md の冒頭・ディレクトリ配置・「依存ライブラリの参照」を Writer 用に直し、`docs/writer/CLAUDE.draft.md` から Writer に固有の決まりだけを足す（ページ割りの規則の根拠を DECISIONS に残す・外部テンプレートとフィールドの外部参照を確認なしに読まない。CLAUDE.draft.md:39-40）。読み替え: ppew-core は path 依存（WD-06）、bin は `writer-bench-open`（WD-12）、ブランチは `claude/<手順ID>`（WD-13）、draft の `docs/SPEC.md` と見本の `sheets`（WD-14）、外での変更は3つ（WD-15、D-075）、ルートの `tests/roundtrip.rs`・`tests/pagination/` は `crates/ppew-wml/tests/` へ（D-005・G-12）（RM:571-577、PLAN:17）｜担当 lead｜検証 `python3 scripts/project_check.py`
- [ ] **WR-M0-3** 担当 `writer-engine`（`crates/ppew-wml/` のうち pagination 以外、`tests/fixtures/` の Writer 分）と `writer-ui`（`crates/ppew-writer/`）を `.claude/templates/implementer.md` から作り、CLAUDE.md 2章の表に行を足す。render の行に `crates/ppew-wml/src/pagination/`・`crates/ppew-wml/tests/pagination/` を足す（A-1。CLAUDE.md 2章の最後の行、D-037）｜担当 lead
- [ ] **WR-M0-4a** pulldown-cmark の最新版・ライセンスを調べて報告し（G-13 で確認済みの依存。SPEC:191）、fresh-docs で `docs/vendor/pulldown-cmark/API-NOTES.md` を作る（PLAN:24）｜担当 lead（調べ物は Explore）
- [ ] **WR-M0-4b** fresh-docs で ECMA-376 の WordprocessingML（段落・ラン・改ページ・keepNext/keepLines/widowControl・表・tblHeader・脚注・セクション・段組み・ヘッダーフッター・フィールド・変更履歴・コメントの部品）と互換性オプション（compat）の該当箇所を `docs/vendor/wordprocessingml/API-NOTES.md` へ。取れない部分は「不明」と書く（PLAN:24、SPEC:197、PREP 3「足りないもの」）｜担当 lead（調べ物は Explore）
- [ ] **WR-M0-4c** office_oxide 0.1.17 の .doc の読み方（API と上限の決め方）を `docs/vendor/office_oxide/API-NOTES.md` に足す（いまは .ppt だけ。PREP 2-4。上限は ppew-core の Limits との違いも書く）｜担当 lead（調べ物は Explore）
- [ ] **WR-M0-4d** krilla 0.8.2 で PDF のしおり（outline）が作れるかを調べて `docs/vendor/krilla/API-NOTES.md` に足す（WD-08。いまの API-NOTES に outline の記述なし）｜担当 lead（調べ物は Explore）
- [ ] **WR-M0-4e** RTF の解析 crate の候補を G-13 の (2) の条件で調べて報告だけする（決めるのは WR-M2-4a。SPEC:190・265 TBD-001）｜担当 lead（調べ物は Explore）
- [ ] **WR-M0-5** `crates/ppew-wml`・`crates/ppew-writer` を workspace の `members` に足し（ppew-core・ppew-ooxml・ppew-ui は workspace 依存）、ダークの空ウィンドウ（ppew-sheets の起動部分を手本に）（PLAN:24-26、RM:571-577）｜担当 writer-ui｜検証 `bash scripts/check.sh`、`cargo run -p ppew-writer`（この Mac で目視）
- [ ] **WR-M0-6** M0 の版（G-11=A。`VERSION`・`Cargo.toml`・台帳・HANDOFF を1コミットで）（RM:567-570、RM 0章「版を上げる手順」）｜担当 lead｜検証 `python3 scripts/project_check.py`

#### M1 PoC
⇉ 並列（ビルドするのは2人まで）: WR-M1-1a・1b の後、writer-engine の列（0a→0b→0c→2a→2b→2c→2d→7a）と render の列（4a→4b→5a→5b→6a→6b→6c→8a）を同時に。render の列は 2a が main に入ってから始める。WR-M1-3b（lead、ビルドなし）はいつでも。WR-M1-8b・8c は 8a の後（render と入れ替わりで）。**2m・7m（grader の mutants）は列に入れず、ほかにビルドする担当がいない時だけ回す（RM:210）。**

- [ ] **WR-M1-0a**（G-14） 自作の見本その1を `scripts/make_fixtures.py` に足す（Python の zipfile で XML を直接書く。A-4）: 段落とラン・見出しスタイル・入れ子の番号・ページをまたぐ表（見出し行の繰り返し）（PLAN:34・40）。**今回に限り `scripts/make_fixtures.py` と `tests/fixtures/` の Writer 分を許可**｜担当 writer-engine｜検証 `python3 scripts/make_fixtures.py` のあと `unzip -t tests/fixtures/<作った .docx>`
- [ ] **WR-M1-0b**（G-14） 自作の見本その2: セクション区切りと2段組み・先頭ページ別と奇数偶数別のヘッダーフッター・脚注と文末脚注・行内と四角の画像（PLAN:34・40、SPEC:117-119・125）｜担当 writer-engine｜検証 同上
- [ ] **WR-M1-0c**（G-14） 自作の見本その3: POC-002 の部品（変更履歴・コメント・目次・フィールド・脚注）がそろった .docx と、自作の 30pages.docx（SPEC:67-68）｜担当 writer-engine｜検証 同上
- [ ] **WR-M1-1a** T01-a 文書モデルの型（その1）: 文書・段落・ラン・スタイル・番号・セクション（`crates/ppew-wml/src/model/`。SPEC 13章の名前 `Document`・`Paragraph`・`Run`・`Style`・`Section`）（PLAN:31-34、SPEC:273-280）｜担当 lead（共有の型）｜検証 `bash scripts/check.sh`
- [ ] **WR-M1-1b** T01-a 文書モデルの型（その2）: 表・画像・ヘッダーフッター・脚注、元の XML への対応づけ（部品名と要素の位置。保存で変えた所だけ書き直すため。D-064・D-068 と同じ考え）（PLAN:34）｜担当 lead（共有の型）｜検証 `bash scripts/check.sh`
- [ ] **WR-M1-2a** T01-b `ppew_core::package` で上限つきに開き、`document.xml` の段落とランを読む。XML の木（または要素の数）に ppew-wml 自前の上限（D-094 は ppew-ooxml の非公開の木なので使えない。A-2）。`PPEW_FIXTURES` が無ければ実物の見本のテストは飛ばし、自作の見本で必ず回す（RM 3章:593-）（PLAN:31-35、AC-026）｜担当 writer-engine｜検証 `cargo test -p ppew-wml load_fixtures`、`PPEW_FIXTURES=~/ppew-fixtures/writer cargo test -p ppew-wml load_fixtures`
- [ ] **WR-M1-2b** T01-b `styles.xml`（スタイルの継承と既定）と `numbering.xml` を読む（PLAN:34）｜担当 writer-engine｜検証 `cargo test -p ppew-wml load_fixtures`
- [ ] **WR-M1-2c** T01-b 表・画像（行内と浮動の位置・折り返しの種類）・`sectPr`（用紙・余白・向き・段組み・区切りの種類）を読む（PLAN:34）｜担当 writer-engine｜検証 同上
- [ ] **WR-M1-2d** T01-b ヘッダー・フッター・脚注・文末脚注の部品を rels からたどって読む（外部の Target は読まない。`resolve_target`、PREP 3）（PLAN:34）｜担当 writer-engine｜検証 同上
- [ ] **WR-M1-2m**（D-052）読み込みの mutants: `crates/ppew-wml/src/docx/` → missed を writer-engine へ（RM 5章）｜担当 grader｜検証 `cargo mutants --jobs 1 -p ppew-wml -f 'crates/ppew-wml/src/docx/*.rs'`
- [ ] ⏸ **WR-M1-3** T02-a Word の改ページ位置を見本10個ぶん JSON に記録する（るりあに Word で確かめてもらう。リポジトリには数字だけ。置き場所は `crates/ppew-wml/tests/pagination/`＝SPEC:224 の `tests/pagination/` の読み替え、D-005）（PLAN:40、SPEC:224）｜担当 lead
- [ ] **WR-M1-3b**（G-14） JSON の形（ページ数、各ページ先頭の段落番号と行）を決め、自作の見本の期待値を手で決めて置く。**「仮」と明記し AC-003・POC-001 の合否には数えない**（SPEC:224、RM:579）｜担当 lead｜検証 `python3 -m json.tool crates/ppew-wml/tests/pagination/<名前>.json`
- [ ] **WR-M1-4a** T02-b 段落を parley で行に分ける（`break_all_lines`・`lines()`。`docs/vendor/parley/API-NOTES.md:17-18`）、行送り（行間の指定）・段落の前後の間隔・インデント（PLAN:40、PREP 2-2）｜担当 render｜検証 `cargo test -p ppew-wml pagination`
- [ ] **WR-M1-4b** T02-b 日本語の禁則処理。parley の行分けで足りるかを確かめ、足りなければ自前で足す。規則の根拠を報告（DECISIONS はリード）（PLAN:40、SPEC:111、PREP 3「行の情報」＝不明）｜担当 render｜検証 同上
- [ ] **WR-M1-5a** T02-c 改ページ（段落前の改ページ・改ページの文字・次の段落と同じページ・段落を分割しない）とウィドウとオーファン（PLAN:40、SPEC:111）｜担当 render｜検証 同上
- [ ] **WR-M1-5b** T02-c ページをまたぐ表の分割と見出し行の繰り返し（PLAN:40、SPEC:117）｜担当 render｜検証 同上
- [ ] **WR-M1-6a** T02-d 脚注をそのページの下に置く（本文の行を押し出す）（PLAN:40、SPEC:125）｜担当 render｜検証 同上
- [ ] **WR-M1-6b** T02-d 段組み（2段・3段）とセクションごとのページ設定（PLAN:40、SPEC:119）｜担当 render｜検証 同上
- [ ] **WR-M1-6c** T02-d JSON との比較テスト `pagination_match`（見本が無ければ WR-M1-3b の仮の期待値で回す）（PLAN:40-41）｜担当 render｜検証 `cargo test -p ppew-wml pagination_match`、`PPEW_FIXTURES=~/ppew-fixtures/writer cargo test -p ppew-wml pagination_match`
- [ ] **WR-M1-7a** T03 何も変えない保存: 全部品がバイト単位で同じ、変更履歴・コメント・目次・フィールド・脚注の部品と XML 要素が残る（`save_unchanged_to_vec`）（PLAN:43-46、SPEC:67、AC-020(a)）｜担当 writer-engine｜検証 `cargo test -p ppew-wml --test roundtrip`、`PPEW_FIXTURES=~/ppew-fixtures/writer cargo test -p ppew-wml --test roundtrip`
- [ ] **WR-M1-7m**（D-052）保存の mutants: `crates/ppew-wml/src/save/` → missed を writer-engine へ｜担当 grader｜検証 `cargo mutants --jobs 1 -p ppew-wml -f 'crates/ppew-wml/src/save/*.rs'`
- [ ] **WR-M1-8a** T04 ページ割りの結果から ppew-core の描画命令の一覧（`DisplayList`）を作る。1ページ目を先に返し、残りは後から（描画の中身を UI に書かない。CLAUDE.md 3章）（PLAN:48-51）｜担当 render｜検証 `cargo test -p ppew-wml page_display`
- [ ] **WR-M1-8b** T04 ページを描く画面（ppew-ui の canvas、D-053）。1ページ目を最優先で出し、後ろのページは入力を止めずに後から（PLAN:48-51、SPEC:68）｜担当 writer-ui｜検証 `cargo test -p ppew-writer page_view`
- [ ] **WR-M1-8c** T04 開く時間の計測 `writer-bench-open`（WD-12、G-12）。5回の中央値を出す（SPEC:109）（PLAN:52）｜担当 perf｜検証 `cargo run -p ppew-writer --release --bin writer-bench-open -- tests/fixtures/30pages.docx`
- [ ] 🛑 **WR-M1-9** T05 PoC の判定（実物の見本が無ければ仮の判定。D-039 の形で POC-001〜003 を個別に記録）。不合格なら原因を分類して「PoC の不合格」の既定の答え（RM:582-583）で進む。M1 の版（G-11=A）（PLAN:54-57）｜担当 lead（判定の前に advisor）｜検証 `python3 scripts/project_check.py`

#### M2 表示
⇉ 並列（2列まで）: writer-engine の列（1a→2a→2b→2c→2d→3→4b→8a→8b→8c。2b は WR-M0-4c、4b は WR-M2-4a の後）と writer-ui の列（6a→6b→6c→9a→10）を同時に。render の列（5→7a→7b→9b）は writer-ui の列が終わってから writer-engine と組む。1b（io）は 1a の後、engine と組まない時に。**mutants（*m）と fuzz の実行（1c）は CPU を使い切るので、ほかにビルドする担当がいない時だけ（RM:210）。**

- [ ] **WR-M2-1a** T01-a 上限つき読み込みと壊れたファイル: zip 爆弾・XML 爆弾・パス操作・壊れた .docx を自作で作り「このファイルは開けません」の Err。上限は「ちょうど」と「1つ超え」の両方（PLAN:62-65、SPEC:134、CLAUDE.md 8章）｜担当 writer-engine｜検証 `cargo test -p ppew-wml security`
- [ ] **WR-M2-1b**（AC-026 の fuzz） `crates/ppew-core/fuzz` に入口 `open_docx_bytes` を足し、`tests/security.rs` の再現ファイルを種に（前例 SH-M5-5s2f）（SPEC:134）｜担当 io｜検証 `cargo +nightly fuzz build open_docx_bytes`
- [ ] **WR-M2-1c** fuzz を nightly で回して PROGRESS に記録（前例 SH-M5-5s9: `-max_total_time=600 -jobs=1`）（SPEC:134）｜担当 grader｜検証 `cargo +nightly fuzz run open_docx_bytes -- -max_total_time=600 -jobs=1`
- [ ] **WR-M2-1m**（D-052）読み込みの上限の mutants（1a で変えたファイル）｜担当 grader｜検証 `cargo mutants --jobs 1 -p ppew-wml -f <1a で変えたファイル>`
- [ ] **WR-M2-2a** T01-b .docm: マクロを実行せず、保存後も vbaProject 部品が残る（PLAN:64、SPEC:135）｜担当 writer-engine｜検証 `cargo test -p ppew-wml formats`
- [ ] **WR-M2-2b** T01-b .doc を office_oxide で読む（WR-M0-4c の資料に従う。上限つき。先頭バイトで形式を判定＝D-063）（PLAN:64、SPEC:113・134）｜担当 writer-engine｜検証 同上
- [ ] **WR-M2-2c** T01-b .txt（UTF-8・Shift_JIS を encoding_rs で判定。置き換えて読んだファイルの上書きは断る＝D-065）（PLAN:64、SPEC:113）｜担当 writer-engine｜検証 同上
- [ ] **WR-M2-2d** T01 形式ごとの保存の可否を返す（.doc・.rtf・.txt は「.docx で別名保存を求める」、.txt と .md は「そのまま保存も選べる」。書く仕組みは WR-M5-1f・1g）（SPEC:113、WD-09、A-5）｜担当 writer-engine｜検証 同上
- [ ] **WR-M2-2m**（D-052）2a〜2c の読み込みの mutants｜担当 grader｜検証 `cargo mutants --jobs 1 -p ppew-wml -f <2a〜2c で変えたファイル>`
- [ ] **WR-M2-3** T01-c .md を pulldown-cmark で読む（見出し・箇条書き・番号・表・コード・リンク・画像・太字・斜体を対応するスタイルに。リンク先の画像は読まない＝AC-028）（PLAN:64、SPEC:126）｜担当 writer-engine｜検証 `cargo test -p ppew-wml formats`
- [ ] **WR-M2-3m**（D-052）.md の読み込みの mutants｜担当 grader｜検証 `cargo mutants --jobs 1 -p ppew-wml -f <3 で変えたファイル>`
- [ ] 🛑 **WR-M2-4a** T01-d RTF の読み方（TBD-001）を WR-M0-4e の候補から G-13 の順（無ければ自作）で仮決めして D-xxx に（RM:578、SPEC:190・265）｜担当 lead
- [ ] **WR-M2-4b** T01-d 4a の方法で .rtf を上限つきで読む（壊れた .rtf のテストを含む）（PLAN:64、SPEC:113・134）｜担当 writer-engine｜検証 `cargo test -p ppew-wml formats`
- [ ] **WR-M2-4m**（D-052）RTF の読み込みの mutants｜担当 grader｜検証 `cargo mutants --jobs 1 -p ppew-wml -f <4b で変えたファイル>`
- [ ] **WR-M2-5** T01-e 縦書きの文書を縦書きで描く（編集はできない旨は WR-M3-3a）（PLAN:64、SPEC:112）｜担当 render｜検証 `cargo test -p ppew-wml vertical`
- [ ] **WR-M2-6a** T02 編集画面の骨組み（道具バー・見出し一覧・ページ・吹き出しの余白・右パネル・下の情報欄、ダーク、幅1280未満で左右を畳む。ppew-ui の部品を使う＝D-041）（PLAN:67-70、SPEC:96-102・139）｜担当 writer-ui｜検証 `cargo test -p ppew-writer ui_layout`
- [ ] **WR-M2-6b** T02 起動画面（最近のファイル・「新しい文書」・「開く」。新しい文書の中身は WR-M3-3f1・3f2）（PLAN:69、SPEC:96）｜担当 writer-ui｜検証 `cargo test -p ppew-writer ui_layout`
- [ ] **WR-M2-6c** T02 見出し一覧（見出しスタイルの段落）をクリックしてその見出しへ移動（AC-024 の表示と移動。ドラッグは WR-M3-9c）（PLAN:68、SPEC:132）｜担当 writer-ui｜検証 `cargo test -p ppew-writer outline`
- [ ] **WR-M2-7a** T03-a ヘッダーフッター（先頭ページだけ別・奇数偶数で別）をページに描く（PLAN:74、SPEC:119）｜担当 render｜検証 `cargo test -p ppew-wml pagination_match`
- [ ] **WR-M2-7b** T03-a 画像の文字列の折り返し（行内・四角・前面・背面）をページ割りに反映（PLAN:74、SPEC:118）｜担当 render｜検証 同上
- [ ] **WR-M2-8a** T03-b フィールドの計算（ページ番号・総ページ数・日付）、それ以外は保存済みの値（PLAN:74、SPEC:124）｜担当 writer-engine｜検証 `cargo test -p ppew-wml fields`
- [ ] **WR-M2-8b** T03-b 無いフォントの一覧（ppew-core `layout::fonts` の `substitutions`）と「ページ割りがずれる可能性のある機能」の一覧を返す（PLAN:74、SPEC:133・147）｜担当 writer-engine｜検証 `cargo test -p ppew-wml formats`
- [ ] **WR-M2-8c** T03-b 外部の画像・リンクされたファイル・テンプレートの参照・フィールドの外部参照（INCLUDETEXT など）を読まず、確認したときだけ読む口を用意する。確認なしの読み取りが0件のテスト（PLAN:74、SPEC:136・171）｜担当 writer-engine｜検証 `cargo test -p ppew-wml external_refs`
- [ ] **WR-M2-8d** T03-b 通知バー（無いフォント・ずれる可能性・外部参照の確認）の画面（SPEC:147・217。文言は SPEC 5章の推奨）｜担当 writer-ui｜検証 `cargo test -p ppew-writer notices`
- [ ] **WR-M2-8m**（D-052）8c の外部参照の判定の mutants｜担当 grader｜検証 `cargo mutants --jobs 1 -p ppew-wml -f <8c で変えたファイル>`
- [ ] **WR-M2-9a** T04 PDF 書き出し（ppew-core の `export_pdf`。画面と同じページ割り・文字が検索とコピーできる。pdftotext・pdfinfo で確かめる）（PLAN:77-79、SPEC:130）｜担当 writer-ui｜検証 `cargo test -p ppew-writer pdf_export`
- [ ] 🛑 **WR-M2-9b** T04 目次と見出しを PDF のしおりに（WD-08）。ppew-core の pdf に足す公開 API は「足すだけ」の形で仮決めし（RM:580）、Slides・Sheets の PDF が変わらないことを確かめる。krilla で作れなければ（WR-M0-4d）「PoC の不合格」の既定の答えで範囲を狭めて D-xxx（SPEC:130、A-5）｜担当 render（API の判断は lead）｜検証 `cargo test -p ppew-core pdf`、`cargo test -p ppew-writer pdf_export`
- [ ] **WR-M2-10** T05 Windows 対応（この Mac では `cargo check --target x86_64-pc-windows-gnu` まで。Windows の bench-open は手動確認待ち）（PLAN:81-83、SPEC:110、RM 6章）｜担当 writer-ui
- [ ] **WR-M2-11a** 危ないファイルの監査（AC-026〜028。全形式の読み込みが揃ったので）｜担当 security（読むだけ）
- [ ] **WR-M2-11b** 11a の指摘を持ち場の担当へ振って直す（大きければ a/b/c に分けてここに書き足す）｜担当 指摘の場所の持ち場
- [ ] **WR-M2-11c** M2 の検証（check.sh・`docs/CHECKS.md` の Writer の行・pdfinfo と pdftotext での確認）｜担当 grader｜検証 `bash scripts/check.sh`
- [ ] **WR-M2-11d** M2 の版（G-11=A）｜担当 lead｜検証 `python3 scripts/project_check.py`

#### M3 編集
⇉ 並列（2列まで）: WR-M3-0 と WR-M3-1a の後、writer-engine の列（1b→3c→3f1→4a→4b→5a→6a→7a→8a→9c）と writer-ui の列（3a→3b→3d→3f2→4c→5b→6b→7b→8b→9a→9b→9d→10）を同時に。WR-M3-2・3e2（render）は 1a の後、writer-ui と入れ替わりで。3e1（lead）はいつでも。各 ui の手順は同じ番号の engine の手順が main に入ってから。

- [ ] **WR-M3-0**（D-041）Slides の複数行の文字の編集（`crates/ppew-slides/src/text_editing.rs`、IME を含む）のうち Writer で使う部分を ppew-ui に移すかを調べ、要るなら移す（Slides の振る舞いは変えない）。要らなければ理由を報告して済みに（A-6、PLAN:93-95 の IME、SPEC:114）｜担当 ui｜検証 `bash scripts/check.sh`
- [ ] **WR-M3-1a** T01-a 編集の操作と元に戻す（200回。自前の `Edit` と履歴＝D-043 の形）: 文字の挿入・削除、ランの書式、段落の書式（PLAN:88-91、SPEC:133）｜担当 writer-engine｜検証 `cargo test -p ppew-wml edit_undo`
- [ ] **WR-M3-1b** T01-a 変更箇所（段落・部品）を保存へ伝える。保存がまだ書けない編集は黙って落とさず `SaveError::Unsupported` を返す（SL-M8-5b・SH-M3-4a の形。M5-T01 で外す）（PLAN:90、CLAUDE.md 3章）｜担当 writer-engine｜検証 `cargo test -p ppew-wml edit_undo`
- [ ] **WR-M3-2** T01-b 編集した段落から後ろだけページ割りをやり直す（入力を止めない）（PLAN:90、SPEC:137）｜担当 render｜検証 `cargo test -p ppew-wml incremental_pagination`
- [ ] **WR-M3-3a** T02 キャレット・選択・入力・削除の決まりを GPUI なしのモジュールに書いてテストし、main.rs は配線だけ（SH-M3-2 の形）。縦書きの文書では編集させず「縦書きの編集にはまだ対応していません」（PLAN:93-95、SPEC:114・149）｜担当 writer-ui｜検証 `cargo test -p ppew-writer text_input`
- [ ] **WR-M3-3b** T02 書式（フォント・大きさ・色・太字・斜体・下線・取り消し線・上付き/下付き・揃え・行間・段落前後の間隔・インデント・改ページ）を道具バーと右パネルから（SPEC:115）｜担当 writer-ui｜検証 `cargo test -p ppew-writer text_input`
- [ ] **WR-M3-3c** T02 コピー・切り取り・貼り付けの操作（書式つき・文字だけ。他のアプリから貼る文字の扱いは D-046 を前例に D-xxx）（SPEC:114）｜担当 writer-engine｜検証 `cargo test -p ppew-wml clipboard`
- [ ] **WR-M3-3d** T02 ⌘C・⌘X・⌘V と文字だけの貼り付けを OS のクリップボードとつなぐ（SPEC:114）｜担当 writer-ui｜検証 `cargo test -p ppew-writer clipboard`
- [ ] 🛑 **WR-M3-3e1**（AC-032）Noto Serif JP（SIL OFL 1.1）を `assets/fonts/` に同梱しライセンス表記を足す（D-006 の形。同梱フォントの追加なので D-xxx に仮決めとして残す）（SPEC:140・176、PREP 2-5）｜担当 lead
- [ ] **WR-M3-3e2**（AC-032）ppew-core の代わりの表で游明朝の行き先を 3e1 のフォントにする。共用 crate の変更なので Slides・Sheets の SPEC と食い違わないかを確かめ、Slides の snapshot の変化は意図したものだけにする（RM:580、CLAUDE.md 0章）（`crates/ppew-core/src/layout/fonts.rs:36-60`）｜担当 render｜検証 `cargo test -p ppew-core fonts`、`bash scripts/check.sh`
- [ ] **WR-M3-3f1**（AC-032）新しい文書（A4 縦・Word の既定に近い余白とスタイル、本文は游明朝相当・無ければ Noto Serif JP）を作る入口。既定の値は根拠（WR-M0-4b の資料）を付けて報告（DECISIONS はリード）（SPEC:140、WD-07）｜担当 writer-engine｜検証 `cargo test -p ppew-wml new_document`
- [ ] **WR-M3-3f2**（AC-032）⌘N・起動画面の「新しい文書」を 3f1 につなぐ。保存先の無い文書の自動保存の止め方と閉じ方は D-080 の形（SPEC:96・140）｜担当 writer-ui｜検証 `cargo test -p ppew-writer new_document`
- [ ] **WR-M3-4a** T03 スタイルを当てる・スタイルの定義を変えるとその段落がすべて変わる（PLAN:97-99、SPEC:116）｜担当 writer-engine｜検証 `cargo test -p ppew-wml styles`
- [ ] **WR-M3-4b** T03 箇条書きと番号（入れ子・番号の振り直し）が Word と同じ番号になる（PLAN:97-99、SPEC:116）｜担当 writer-engine｜検証 `cargo test -p ppew-wml numbering`
- [ ] **WR-M3-4c** T03 スタイルの選択（道具バー）・箇条書き・番号の画面（SPEC:98・116）｜担当 writer-ui｜検証 `cargo test -p ppew-writer styles_ui`
- [ ] **WR-M3-5a** T04-a 表の作成と編集（セルの文字・行と列の追加削除・結合・幅・罫線・塗り）を `Edit` に（PLAN:101-103、SPEC:117）｜担当 writer-engine｜検証 `cargo test -p ppew-wml table_edit`
- [ ] **WR-M3-5b** T04-a 表の画面（道具バー・右パネルの表の欄）（SPEC:101・117）｜担当 writer-ui｜検証 `cargo test -p ppew-writer table_ui`
- [ ] **WR-M3-6a** T04-b 画像の挿入・サイズ変更・折り返し（行内・四角・前面・背面）を `Edit` に（PLAN:101-103、SPEC:118）｜担当 writer-engine｜検証 `cargo test -p ppew-wml image_wrap`
- [ ] **WR-M3-6b** T04-b 画像の画面（挿入・つまみでサイズ・右パネルの折り返し）（SPEC:118）｜担当 writer-ui｜検証 `cargo test -p ppew-writer image_ui`
- [ ] **WR-M3-7a** T05 ページ設定（用紙・余白・向き）・ヘッダーフッター（先頭だけ別・奇偶別）・ページ番号・段組み・セクション区切りを `Edit` に（PLAN:105-107、SPEC:119）｜担当 writer-engine｜検証 `cargo test -p ppew-wml sections`
- [ ] **WR-M3-7b** T05 右パネルのページ設定・セクションの欄、ヘッダーフッターの編集の入口（SPEC:101・119）｜担当 writer-ui｜検証 `cargo test -p ppew-writer sections_ui`
- [ ] **WR-M3-8a** T06 検索と置換（大文字小文字・単語単位・書式つき、該当を順に返す、置換は1歩で元に戻せる。変更履歴の記録中の置換は WR-M4-2a で）（PLAN:109-111、SPEC:120）｜担当 writer-engine｜検証 `cargo test -p ppew-wml find_replace`
- [ ] **WR-M3-8b** T06 ⌘F・⌘H（Windows は Ctrl）の欄（SPEC:103・120）｜担当 writer-ui｜検証 `cargo test -p ppew-writer find_replace`
- [ ] **WR-M3-9a** T07 右パネルは選んだ物（文字・段落・スタイル・表・画像・ページ設定・セクション）の設定だけを出す（PLAN:113-115、SPEC:101・131）｜担当 writer-ui｜検証 `cargo test -p ppew-writer inspector`
- [ ] **WR-M3-9b** T07 ⌘K / Ctrl+K で道具バーと右パネルの全機能を検索（ppew-ui の command_palette）、該当が上位3件以内、Enter で実行（SPEC:131）｜担当 writer-ui｜検証 `cargo test -p ppew-writer command_palette`
- [ ] **WR-M3-9c** T07 見出しを節ごと（次の同じレベルの見出しまで）動かす操作を `Edit` に（1歩で元に戻す）（SPEC:132）｜担当 writer-engine｜検証 `cargo test -p ppew-wml outline_move`
- [ ] **WR-M3-9d** T07 見出し一覧のドラッグを 9c の操作につなぐ（決まりは GPUI なしのモジュールでテスト）（SPEC:132）｜担当 writer-ui｜検証 `cargo test -p ppew-writer outline_drag`
- [ ] **WR-M3-10** T08 閲覧モード（⌘⇧R / Ctrl+Shift+R・道具バー・コマンド検索。見出し一覧とページだけ、連続／見開き、ズーム、全文検索、吹き出しは表示だけ、打っても内容が変わらず自動保存もしない、100ms 以内）（PLAN:117-120、SPEC:141・218）｜担当 writer-ui｜検証 `cargo test -p ppew-writer reader_mode`
- [ ] **WR-M3-11a** 画面の監査（配置・ダークテーマ・状態の抜け。SPEC 9章:199-219、AC-031）｜担当 ui-review（読むだけ）
- [ ] **WR-M3-11b** 11a の指摘を担当へ振って直す（大きければ a/b/c に分けて書き足す）｜担当 writer-ui（共通部品なら ui）
- [ ] **WR-M3-11c** M3 の検証（check.sh・CHECKS）と版（G-11=A）。IME は手動確認待ち（PLAN:95）｜担当 grader → lead｜検証 `bash scripts/check.sh`

#### M4 やり取り
⇉ 並列（2列まで）: writer-engine の列（1a→2a→3a→4a→5a→6a）と writer-ui の列（1b→2b→3b→4b→5b→6b）。ui の各手順は同じ番号の engine が main に入ってから。

- [ ] **WR-M4-1a** T01-a 変更履歴を読み、すべて表示／変更後のみの切り替えの元を返す（PLAN:125-127、SPEC:121）｜担当 writer-engine｜検証 `cargo test -p ppew-wml revisions`
- [ ] **WR-M4-1b** T01-a 右の余白の吹き出し（挿入・削除・書式変更）と表示の切り替え（SPEC:100・121・217）｜担当 writer-ui｜検証 `cargo test -p ppew-writer revisions_ui`
- [ ] **WR-M4-2a** T01-b 記録オンで文字の追加・削除・書式の変更を作成者名（設定、初期値「るりあ」）と日時つきで記録、1件ずつ・まとめて承諾／却下、記録中の置換も記録（PLAN:125-127、SPEC:121-122・120）｜担当 writer-engine｜検証 `cargo test -p ppew-wml revisions`
- [ ] **WR-M4-2b** T01-b 記録のオンオフ（下の情報欄の表示）・承諾／却下の画面・作成者名の設定（SPEC:102・122・157）｜担当 writer-ui｜検証 `cargo test -p ppew-writer revisions_ui`
- [ ] **WR-M4-3a** T02 コメントの表示・追加・返信・解決・削除を `Edit` に（部品の形は WR-M0-4b の資料で決め、資料に無い所は「不明」として D-xxx）（PLAN:129-131、SPEC:123）｜担当 writer-engine｜検証 `cargo test -p ppew-wml comments`
- [ ] **WR-M4-3b** T02 コメントの吹き出しと一覧の画面（閲覧モードでは表示だけ）（SPEC:100・123・141）｜担当 writer-ui｜検証 `cargo test -p ppew-writer comments_ui`
- [ ] **WR-M4-4a** T03 目次の作成と「更新」（見出しとページ番号）・フィールドの更新（PLAN:133-135、SPEC:124）｜担当 writer-engine｜検証 `cargo test -p ppew-wml toc`、`cargo test -p ppew-wml fields`
- [ ] **WR-M4-4b** T03 目次の挿入と更新の入口（道具バー・コマンド検索）（SPEC:124）｜担当 writer-ui｜検証 `cargo test -p ppew-writer toc_ui`
- [ ] **WR-M4-5a** T04 脚注と文末脚注の追加・入れ替えで番号の振り直し（ページの下への配置は WR-M1-6a）（PLAN:137-139、SPEC:125）｜担当 writer-engine｜検証 `cargo test -p ppew-wml footnotes`
- [ ] **WR-M4-5b** T04 脚注の挿入と編集の画面（SPEC:125）｜担当 writer-ui｜検証 `cargo test -p ppew-writer footnotes_ui`
- [ ] **WR-M4-6a** T05 Markdown の書き出し（AC-018 の要素を Markdown に、書けない書式の一覧を返す、.md → 保存 → 開き直しで内容が同じ）（PLAN:141-143、SPEC:127）｜担当 writer-engine｜検証 `cargo test -p ppew-wml markdown_roundtrip`
- [ ] **WR-M4-6b** T05 .md で保存する前の「Markdown にできない書式は消えます（〇〇）」の確認（SPEC:127・150）｜担当 writer-ui｜検証 `cargo test -p ppew-writer markdown_save`
- [ ] **WR-M4-6m**（D-052）Markdown の書き出しの mutants（ファイルを書く所）｜担当 grader｜検証 `cargo mutants --jobs 1 -p ppew-wml -f <6a で変えたファイル>`
- [ ] **WR-M4-7a** M4 の検証（check.sh・CHECKS）。Word での見え方は手動確認待ち｜担当 grader｜検証 `bash scripts/check.sh`
- [ ] **WR-M4-7b** M4 の版（G-11=A）｜担当 lead｜検証 `python3 scripts/project_check.py`

#### M5 保存と仕上げ（MVP）
⇉ 並列（2列まで）: writer-engine の列（1a→1b→1c→1d→1e→1f→1g）と writer-ui の列（2a→2b→2c）。1m・2m（grader の mutants）は他にビルドする担当がいない時だけ（RM:210）。

- [ ] **WR-M5-1a** T01 文字と書式を変えた段落だけ `document.xml` で書き直す（他の要素は元の XML のまま。WR-M3-1b の Unsupported を外す）（PLAN:147-149、SPEC:128、AC-020(b)）｜担当 writer-engine｜検証 `cargo test -p ppew-wml --test roundtrip`
- [ ] **WR-M5-1b** T01 スタイル・番号の定義の変更の保存（`styles.xml`・`numbering.xml`）（SPEC:116）｜担当 writer-engine｜検証 同上
- [ ] **WR-M5-1c** T01 表と画像の保存（新しい画像の部品・rels・Content_Types は `save_with_parts_to_vec`＝D-058）（SPEC:117-118）｜担当 writer-engine｜検証 同上
- [ ] **WR-M5-1d** T01 セクション・ページ設定・ヘッダーフッターの保存（新しいヘッダーフッターの部品を含む）（SPEC:119）｜担当 writer-engine｜検証 同上
- [ ] **WR-M5-1e** T01 変更履歴・コメント・脚注・目次の保存（コメントと脚注の部品が無かった文書への追加を含む）（SPEC:121-125）｜担当 writer-engine｜検証 同上
- [ ] **WR-M5-1f**（AC-005）元の zip が無い文書（.doc・.rtf・.txt・.md・新しい文書）から新しい .docx を書く（D-061 の形）（SPEC:113・156、WD-09）｜担当 writer-engine｜検証 `cargo test -p ppew-wml save_new`
- [ ] **WR-M5-1g**（AC-005・019）.txt と .md のそのままの保存（.txt は元の文字コードのまま、置き換えて読んだものは断る＝D-065）（SPEC:113・156）｜担当 writer-engine｜検証 `cargo test -p ppew-wml save_text`
- [ ] **WR-M5-1m**（D-052）保存の mutants: 1a〜1g で変えたファイル → missed を writer-engine へ（印の無い missed 0 で済み）｜担当 grader｜検証 `cargo mutants --jobs 1 -p ppew-wml -f <1a〜1g で変えたファイル>`
- [ ] **WR-M5-1x** 外部ツールでの確認: 書いた .docx を unzip と XML の整形式の検査で読み返す（python-docx を入れるかは A-4）。Word で修復ダイアログが出ないかは手動確認待ち（SPEC:128、CLAUDE.md 8章「外部ツールでも確かめる」）｜担当 grader
- [ ] **WR-M5-2a** T02 自動保存（2秒）・控え（最新10個・30日）・一時ファイルに書いて差し替え（ppew-ui の `files`＝D-059・D-067。.doc・.rtf は上書きせず自動保存を止める）（PLAN:151-154、SPEC:129・157）｜担当 writer-ui｜検証 `cargo test -p ppew-writer autosave_atomic`
- [ ] **WR-M5-2b** T02 外での変更を3秒以内に知らせ、選ぶまで自動保存を止める（読み直す／このまま上書き／別名で保存＝D-075、WD-15）。開く・読み直す・閉じる前の確認（D-071・D-073）。.doc・.rtf・.txt の「.docx で別名保存」の問い（WR-M2-2d）（SPEC:133・113）｜担当 writer-ui｜検証 `cargo test -p ppew-writer external_change`
- [ ] **WR-M5-2c** T02 既定アプリ（.docx・.docm・.doc・.rtf・.md）で開く受け口と、登録の手順を `crates/ppew-writer/README.md` に（実行は人間）（PLAN:153、SPEC:133、WD-10）｜担当 writer-ui｜検証 `cargo test -p ppew-writer open_files`
- [ ] **WR-M5-2d** `scripts/bundle-macos.sh` を Writer にも対応（ダブルクリックで開くための .app。前例 SH-M5-3d）（PLAN:151-153、SPEC:133）｜担当 lead
- [ ] **WR-M5-2m**（D-052）保存の mutants: `crates/ppew-writer/src/autosave.rs`（ppew-ui の files を変えたらそれも、`--test-package ppew-ui,ppew-slides,ppew-sheets,ppew-writer`）｜担当 grader｜検証 `cargo mutants --jobs 1 -f crates/ppew-writer/src/autosave.rs`
- [ ] **WR-M5-3a** T03 計測: 30pages.docx の開く時間（5回の中央値）・入力から画面反映（95パーセンタイル）・全ページ表示のメモリ（WD-11: POC-003 も AC-029 の 95 パーセンタイルに寄せる）（PLAN:156-158、SPEC:109・137-138）｜担当 perf｜検証 `cargo run -p ppew-writer --release --bin writer-bench-open -- tests/fixtures/30pages.docx`
- [ ] **WR-M5-3b** T03 3a で基準を超えた所を直す（大きければ a/b/c に分けて書き足す）｜担当 perf（持ち場は依頼で指定）
- [ ] **WR-M5-4a** T04-a 危ないファイルの監査（AC-026〜028、保存の壊れ方）｜担当 security（読むだけ）
- [ ] **WR-M5-4b** T04-a 画面の監査（AC-031・033・SPEC 9章）｜担当 ui-review（読むだけ）
- [ ] **WR-M5-4c** T04-a `/preflight` 前の最終確認｜担当 release（読むだけ）
- [ ] **WR-M5-4d** T04-a 4a〜4c の指摘を持ち場の担当へ振って直す（指摘ごとに a/b/c で書き足す。保存・読み込みを直したら mutants）｜担当 指摘の場所の持ち場
- [ ] **WR-M5-5** T04-b AC-001〜033 の判定（grader が check.sh を回して PROGRESS・CHECKS に記録）、`docs/WORD_PARITY.md`（SPEC:48）、`/preflight`、MVP の版（G-11=A で真ん中の番号。判定の前に advisor）（PLAN:160-163、SPEC:61）｜担当 grader → lead｜検証 `bash scripts/check.sh`

---

## D. PREP.md の食い違い（WD-01〜16）をどこで何に決めるか

| WD | 決める手順 | 既定（根拠） |
|---|---|---|
| WD-01 版 | WR-M0-1a | G-11=A（RM:567-570）。PLAN:7 の番号は使わない |
| WD-02 ページ割りの場所 | WR-M0-1b | G-20=A: ppew-wml（RM:587） |
| WD-03 文字の配置の場所 | WR-M0-1b・WR-M0-2 | ppew-wml で parley を直接使う。CLAUDE.md に足す文を直す（PREP 2-2 の A） |
| WD-04 担当と持ち場 | WR-M0-1b・WR-M0-3 | writer-engine・writer-ui を作り、render に ppew-wml の pagination を足す（A-1） |
| WD-05 .docx の読み書きの場所 | WR-M0-1c | ppew-wml が読み、保存は ppew-ooxml の既存の入口（A-2、D-038・D-058） |
| WD-06 git 依存 | WR-M0-2 | path 依存（D-001、G-12） |
| WD-07 AC-032 の検証 | WR-M3-3e1・3e2・3f1・3f2 | `new_document` のテスト、Noto Serif JP の同梱（D-006 の形） |
| WD-08 しおり | WR-M0-4d・WR-M2-9b | krilla で作れれば ppew-core に「足すだけ」の公開 API（RM:580）。作れなければ範囲を狭めて D-xxx |
| WD-09 別名保存 | WR-M2-2d・WR-M5-1f・WR-M5-2b | D-061 の形 |
| WD-10 ダブルクリック | WR-M5-2c | Sheets と同じ受け口（`ppew_ui::files::path_from_url`、PREP 3）。登録は人間 |
| WD-11 性能の条件 | WR-M1-8c・WR-M5-3a | 開く時間は5回の中央値、入力は 95 パーセンタイル（SPEC:109・137） |
| WD-12 bin 名 | WR-M0-2・WR-M1-8c | `writer-bench-open`（G-12） |
| WD-13 ブランチ名 | WR-M0-2 | `claude/<手順ID>`（RM 0章） |
| WD-14 draft の書き間違い | WR-M0-2 | `docs/writer/`・`~/ppew-fixtures/writer` に直す |
| WD-15 外での変更の選択肢 | WR-M5-2b | 3つ（D-075） |
| WD-16 PLAN と AC の対応のずれ | 新しい CHECKS を作るとき（spec-analyst） | 手順は増やさない |

## E. 不明のまま残したこと（どの手順で分かるか）
- 禁則処理を parley の行分けで満たせるか（WR-M1-4b。PREP 3「行の情報」）。
- ECMA-376 と互換性オプションの資料が fresh-docs で取れるか（WR-M0-4b）。コメントの部品の形（返信・解決の持ち方）もここに依る（WR-M4-3a）。
- krilla のしおり（WR-M0-4d）、office_oxide の .doc の API（WR-M0-4c）、RTF の crate（WR-M0-4e）。
- AC-028 の「通信0件」の測り方（PREP 1 の AC-028 行）。WR-M2-8c は「読む口を通らないこと」をテストで確かめる形にした。
- AC-021 の「書き込み中の強制終了」の試験の作り方（PREP 1 の AC-021 行）。WR-M5-2a で Sheets の `autosave_atomic` と同じ形にするかを決める。
- AC-030 のメモリの測り方（PREP 1 の AC-030 行）。Sheets は perf.rs の RSS（SH-M5-4a）。

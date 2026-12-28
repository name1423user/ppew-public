# ロードマップ（これからの手順の一覧と、自走の決まり）

**これから行う作業の細かい手順は、すべてこのファイルのチェックリストに書く。** 終わったら `[x]` にして push する。
- **2026-12-12 から、HANDOFF の「仮決めしたこと」「待っていること」「るりあに確認すること」「既知の問題」は `docs/HANDOFF-LISTS.md` に足す。`docs/HANDOFF.md` は30行以内の「いまの位置」だけ。**
- `docs/HANDOFF.md` には、いまの位置・待っていること・終わったことの記録だけを書く（チェックリストを2か所に持つとずれる）。
- 仕様は `docs/<app>/SPEC.md`、タスクの中身は `docs/<app>/PLAN.md`、決まりは `CLAUDE.md`。このファイルは PLAN のタスクを担当1回分（数十分）に砕いた順番表。**何を作るかは SPEC、どこに・どの順では PLAN が正。** 食い違いは 2章の既定の答えで仮決めして進む（自走モード D-026）。
- 作成: 2026-11-23（Sonnet に司令塔を渡すときに作った）。

## 0. 毎回のセッションの回し方

**進め方（1手順の流れ・並列・振り分け・報告・記録）の正は CLAUDE.md 8章（D-150）。** ここには、自走で決める・止まるときの細部と、依頼文のひな形だけを書く。

### 自走の決まり（D-026、2026-11-23 るりあ。CLAUDE.md の「止まって聞く」より優先）

プロンプトを1回もらったら、このチェックリストの最後まで自分で進める。確認作業（検証・監査・外部ツールでの確認・mutants）はしてよい。判断のたびに止まらない。

- **🛑（判断の分かれ目）:** 2章のその関門の「既定の答え」で仮決めする。`docs/DECISIONS.md` に D-xxx「仮決め（自走）」として理由と捨てた案を書き、HANDOFF「仮決めしたこと」に1行足して、そのまま次へ進む。既定の答えが無い分かれ目では、(1) SPEC の「仮定」(2) 変える範囲が一番小さく後で戻しやすい案 (3) PLAN に近い案、の順で選ぶ。
- **⏸（るりあの物が要る）:** 見本・Word や PowerPoint での確認・実機の操作など。その手順を `- [ ] ⏸` にし、HANDOFF「待っていること」に何が要るかを書いて、**依存していない次の手順へ進む。** 代わりの手段（自作の見本で仮の判定など）が 2章に書いてあれば、それで進めて「仮」と記録する。
- **手動確認:** 待たない。`docs/PROGRESS.md` の「手動確認待ち」に足す。
- **検証が通らない:** CLAUDE.md 8章「1手順の流れ」の8。
- **版:** 終わった順に次の番号を取る（M8 が見本待ちで後になれば、先に終わった M9 が 1.4.0 になる）。番号が PLAN とずれたら HANDOFF に書く。
- **ターンを終えない:** 1つの手順が終わるたびに報告して止まらない。コンテキストが長くなっても自動で要約されるので、そのまま続ける。セッションが切れたら、次のセッションは HANDOFF とこのファイルから続きを取る（同じプロンプトでよい）。

#### アドバイザーに相談するとき
- 必ず呼ぶのは設計の判断と依存を足すときだけ。ほか（PoC の判定・版上げ・mutants の `equivalent` の印など）は迷うときだけ。引数は無いので、何を決めたいかを直前に一言書いてから呼ぶ。
- 自分の考えと分かれたら、両方の案を D-xxx に書いてアドバイザーの案で進む。手元の証拠（ファイル・テストの結果）と食い違うときは、証拠を書いてもう一度だけ相談する。使えないときは既定の答えで進む。

#### 本当に止まる条件（これだけ）
1. 残りの手順がすべて ⏸ か、⏸ の手順に依存している（進められる手順が1つも無い）。止まる前に、HANDOFF に「るりあにしてほしいこと」の一覧を書いて push する。
2. main の check.sh が赤く、原因が自分たちの変更ではなく、直す手段が見つからない。
3. やり直せない操作か外に出る操作が要る: 強制 push、他の人も使うものの削除、公開・送信、秘密情報の取り扱い、お金、ライセンスの変更、ユーザーのファイルの削除。CLAUDE.md 0章の絶対ルールに触れる操作。
4. 1章の最後の手順まで終わった。
5. プランの使用量（5時間の枠）が 95% に達した（CLAUDE.md 8章。テスト・依頼を止め、ROADMAP・HANDOFF を更新して push してから止まる）。

止まるときは、何が済んで・何が ⏸ で・るりあに何をしてほしいかを短くまとめる。

### 迷ったときの決め方
- このファイルにも PLAN にも無い作業はしない（CLAUDE.md 7章）。次のアプリは、このファイルの順番どおりに前のアプリの最後の手順が終わってから始める（⏸ だけが残っている場合も、次へ進んでよい）。
- 手順が1回の依頼で終わらなそうなら、その場で a/b/c に分けて、このファイルに書き足してから依頼する。
- 手動確認（PowerPoint などとの見比べ、実機での操作）は待たない。`docs/PROGRESS.md` の「手動確認待ち」に足して先へ進む。
- 推測で直したコンパイルエラーが2回続けて直らなければ、3回目は `docs/vendor/` かライブラリのソースを読む（CLAUDE.md「依存ライブラリの参照」）。
- 担当が持ち場の外（共有の型など）を変えたいと言ってきたら、リードが直してから再開させる（CLAUDE.md 2章）。公開 API が変わるなら、他のアプリの SPEC と食い違わないかを確かめて仮決め（D-xxx）。
- テストの名前は PLAN の検証コマンドに合わせる（`cargo test -p X 名前` で選べるように）。
- 検証コマンドにテスト名が2つ以上並ぶときは1つずつ回す（`cargo test -p X a b` は通らない。cargo は絞り込みを1つしか受け付けない）。
- 版を上げる手順では、`VERSION`・`Cargo.toml` の `[workspace.package] version`・台帳・HANDOFF を1つのコミットで上げる（`scripts/project_check.py` が前の2つの一致を見張る）。

### サブエージェントへの振り分け（どこで・どう振るか）

1章の各手順の「担当」を、下の `subagent_type` に振る。モデルは CLAUDE.md 8章「振り分け」と各担当の定義、持ち場は CLAUDE.md 2章の表が正。

| 手順の「担当」 | subagent_type | 振る手順 |
|---|---|---|
| io・render・ui・perf | `<名前>-engineer` | 読み込みと保存・描画・Slides の画面・計測 |
| `<app>-engine`・`<app>-ui`・`pdf-ocr` | そのままの名前 | そのアプリの実装 |
| grader | `grader` | CI の結果の読み取り・切り分け・CHECKS の更新・mutants |
| security・release・ui-review | `security-auditor`・`release-auditor`・`ui-reviewer` | 監査（読むだけ） |
| 調べ物 | `Explore` | 資料・見本・ソースを調べる（読むだけ） |

- **`lead` の手順は振らない。** 共有の型（ppew-core の `model`・`display_list`・`edit`）・`Cargo.toml`・`docs/DECISIONS.md`・版上げ・🛑 の質問はリードがする。調べ物だけ `Explore` に振ってよい。
- **担当が2つ並ぶ手順**（例「sheets-engine・sheets-ui」）は、先に書いた担当（土台）を振り、終わってから後の担当（画面）を振る。
- 監査役（security・release・ui-review）の指摘は、指摘の場所の持ち場の担当に振り直す。

#### 依頼の文のひな形（毎回これを埋めて渡す）
```text
手順 <ID>（docs/ROADMAP.md）／PLAN <app> <タスク ID> を担当してください。
やること: <ROADMAP の中身をそのまま>
最初に読む: CLAUDE.md の 0章・2章・8章、docs/<app>/SPEC.md の <AC の行>、docs/<app>/PLAN.md の <タスク>、<関係する API-NOTES>。docs/CHECKS.md は約5万字あるので、自分の AC の節だけを grep で引く。
持ち場: <CLAUDE.md 2章の持ち場>。それ以外は編集しない。共有の型や公開 API の変更が要るなら、自分で直さず止めて「必要な変更」を報告する。
触るファイル: <この手順で変える予定のファイル。増えそうなら書く前に報告する>
同時に動いている担当: <名前と触るファイル。触らない>（いなければ「なし」）
ブランチ: claude/<手順ID>（最新の origin/main から）
手元の関門（全部通るまで push しない）: cargo fmt --all --check ／ cargo clippy -p <crate> --all-targets -j 2 -- -D warnings ／ cargo test -p <crate> <足した・直したテスト> -j 2 ／ CLAUDE.md 0章「push 前の確認」。--workspace・全テスト・check.sh は Mac で回さない（CI がやる）。
検証: <ROADMAP の検証コマンド>（Mac の範囲を超えるものは PR の CI で）
出す: push → gh pr create → gh pr merge --auto --merge。gh pr view で自動マージが付いたか確かめる。CI が落ちたら同じブランチで直す。
完了の判定: <ROADMAP の完了。無ければ「検証が通る」>
コミット: git add <自分の変えたパス> だけ。他人の変更を git stash しない。強制 push しない。手順の [x]・docs/PROGRESS.md・CHECKS の状態欄は実装の PR に含める（docs だけの PR を別に作らない）。D-xxx で決め済みの依存は Cargo.toml に足してよい。
報告: PR の番号と状態・通した AC・残り・必要な共有層の変更・手動確認待ちに足すもの（短く）。
```

---

## 1. チェックリスト

## ★ データが変わる不具合を根本から減らす（2026-12-28 るりあの依頼。上から順に。段ごとに main へ）

今までの「データが変わる」直しを原因で分けた結果:

| 原因 | 例 | いまの守り |
|---|---|---|
| ① 保存で、直していない所まで書き直す（いちばん多い） | Sheets の保存値・式のかっこ・二重の `<v>`、Slides の開き直しで大きさや位置が変わる、Writer のタブ位置、PDF の2回目の保存で記入が消える | Sheets の値だけ D-217 と `tests/unchanged.rs`。Writer・Slides は「何も変えない保存」の試験まで |
| ② 見えていない選択に書き込む | グラフ選択中に A1 へ入力・貼り付け、画像の Delete で段落がつながる | 入口ごとの if（漏れる） |
| ③ 読めない物を分かったふりで処理する | IronCalc のエラーで値を上書き、ピボットで CSV を上書き、PDF の文字直しで画像が消える | 個別の断り |
| ④ ファイルの書き方と終了の順 | 上書き・閉じる・自動保存の競合で消える | 済み（`fsio` D-206 と「データが消えないか」の試験） |

- [x] **DC-1 Sheets: グラフ・写真を選んでいる間は、どの入口からもマスに書けない**（②）。書く操作の手前の1か所で断る。終わりの条件: 書くコマンドを全部回して、選択中は1マスも変わらない試験が通る。
- [x] **DC-2 Writer・Slides・PDF:「1か所だけ直して保存すると、ほかは何も変わらない」試験**（①）。手本の全ファイルと公開の実物で回し、出た不具合を直す。PDF は全体を作り直す操作（文字の編集・ページの入れ替えと削除）で、触っていないページの中身が変わらないことを見る。終わりの条件: 手本の全部で通り、直せない物は PROGRESS に記録。 → 公開の実物（Word 131・PowerPoint 96・PDF 177、POI と PDFBox の試験用）で回し、データが変わる不具合は無し。違いは先頭の BOM と XML の書き方、消したページを指すリンクだけ。Sheets は `ppew-sml/tests/unchanged.rs`。
- [x] **DC-3 Sheets: 行・列を消した後の保存で、本全体を計算し直さない**（①、D-217 の残り）。消したマスを読む式だけを新しい値にする。終わりの条件: VBA 関数など計算できない式の保存値が、行を消しても残る試験が通る。
- [x] **DC-4 Haiku の画面操作の検査**（前と違う触り方: 選んだ物がある状態で全部の操作、直して保存を繰り返す）。終わりの条件: 再現した「データが変わる」不具合を直すか記録。 → 2026-12-28 に Sheets で実施（グラフ選択中の全部の操作、行と列の挿入・削除と保存）。勝手に中身が変わる不具合は無し。残り: Linux の試作で Ctrl+B が太字にならないと報告があった（中身は変わらない。Mac の ⌘B は未確認）。

### ★ 画面を先に作る（docs/UI-DESIGN.md、D-156）— ここを最初に取る
**画面を先に作り、中身は後から埋める（2026-12-22 るりあ）。** 画面の手順はこの節の順に進める。空いた枠では、画面のファイルに触らない手順（下の各アプリの engine・テスト・mutants）を並べてよい。

- **動かないボタンを普段の画面に出さない。** 中身がまだの物は、環境変数 `PPEW_UI_PREVIEW=1` の時だけ見せ、「準備中」と分かるようにする。見本のデータもその時だけ使い、ユーザーのファイルには書かない。
- **古い画面は壊してよい。新しく作る（2026-12-22 るりあ）。** 古い画面の見た目や並びに合わせない。置き換えた古い画面のコードは消す。作りかけの間、画面から使えない機能があってもよい。
- **残すのは中身。** 読み込み・保存・編集操作・元に戻す・自動保存の控えは作り直さず、新しい画面から呼ぶ。保存・読み込みに触れたら往復のテストも通す。まだつないでいない機能は、その画面の手順の下に一覧で残し、つないだら消す。
- 画面の手順は、ウィンドウを撮ってモックアップと見比べ、違いを報告に書く（この Mac で組めることを 2026-12-22 に確認）。区切りごとにるりあに画像を見せるが、返事は待たない。

- **るりあに見せるのは「完成」と言えるとき（2026-12-22 るりあ「完成だと胸を張れるところまで任せる」）。** 途中の確認は求めずに進める。「完成」の条件（仮決め）: (1) 4アプリの普段の画面が全部新しい部品になり、古い画面のコードが残っていない。(2) 前からあった機能が全部、新しい画面から使える（つないでいない機能の一覧が空）。(3) 押しても動かないボタンが普段の画面に無い。(4) 本物のファイルを開く→直す→保存→開き直すを、アプリごとにリードが自分で操作して確かめた。(5) 幅1280で切れ・重なりが無く、キーボードだけでも操作できる。(6) check.sh と CI が合格。14案の画面（UI-6）は含めない。

- [x] **UI-0** 試作: Writer の編集画面を GPUI で描けるかを確かめる（`crates/ppew-writer/examples/mock_shell.rs`）｜担当 lead｜検証 `cargo build -p ppew-writer --example mock_shell -j 2`
- [x] **UI-1a** 共通の土台: 配色とアプリの色、アイコン、画面の文字（同梱フォントの太さを確かめる）、差 4.5:1 のテスト｜担当 ui（ppew-ui）
- [x] **UI-1b** 共通の部品: 題名の帯・道具バー・状態の帯・右の欄（まとまり・入力欄・選ぶ欄・切り替え・色見本）｜担当 ui（ppew-ui）
- [x] **UI-1c** 共通の部品: メニュー・ダイアログ・通知の帯・⌘K・ツールチップ・起動画面・`PPEW_UI_PREVIEW` の仕組み｜担当 ui（ppew-ui）
- [ ] **UI-2** （a で題名の帯のドラッグと、macOS 27 での帯のボタンの遅れも確かめる）Writer の画面を新しく作る（旧 WR-M3-14 の4つの指摘を含む: 道具バーのまとまり／幅1280で中央が紙より狭い／右の欄が長いボタンの羅列／警告の帯の文が長い）。a 外枠と道具バー → b 右の欄 → c 吹き出しと見出し一覧 → d 検索・ダイアログ・閲覧・起動 に分ける｜担当 writer-ui
  - UI-2 で使う並べ方は `mock_shell`（D-157）: 文字の大きさの −／＋（1pt ずつ）、「挿入」「書き出し」のメニュー、余白の印、右の欄の「ページ」（紙の大きさ・縦横・1ページ／見開き・とじる側の余白・上下左右の余白）
  - UI-2 で気を付けること: 開くボタンは `menu::menu_anchor` で包む（外を押すと閉じる・別のプルダウンへ1回で移る）。窓より背の高いメニュー（書体の一覧）はスクロールできないので、使う前に足す。ダイアログを開いている間の ⌘Z などはアプリ側で捨てる。⌘K の入力は IME を受ける既存の仕組みにつなぐ
  - [x] **UI-2a・b** 外枠・道具バー・右の欄（`crates/ppew-writer/src/screen/`、`toolbar_state.rs`）。撮影だけで確かめ、クリックとキー入力はまだ（UI-2e）
  - [x] **UI-2f** 紙の中の文字が細すぎる・太字が太く見えない: 同梱の Noto は既定が 100 で、`ppew-ui/src/canvas/paint.rs` の `paint_glyph` が可変フォントの軸を渡せない（ファイルの先頭の `shortcut:`）。PDF は正しい。Slides も同じ。→ `canvas/outline.rs` で輪郭から描き、`ppew-wml` もふつうの文字に 400 を渡す（PDF も細かった）。1ページの描画は2回目以降 約0.6ms、最初と倍率を変えた直後は 約62ms（release）。残り: Slides の画面と 60〜120% の各倍率を UI-2e で見る｜担当 ui（Opus）
  - [x] **UI-2g** 表のセルを押したら、そのセルを選んで表の帯を出し、打った文字をそのセルに入れる（前の段落に入れない）。`CaretMap::hit` と `Pos` は変えず、`ppew-wml/src/page_display/` に「点 → 表・行・セル」を足す。変えていないセルは書き直さない（`set_cell_text` は書式と段落を消す）｜担当 writer-ui
  - [x] **UI-2c** コメント・変更履歴・脚注を余白の印と吹き出しに、検索と置換の帯
  - [x] **UI-2d** ⌘K・確認のダイアログ・通知・閲覧・起動・入力の帯の見た目、文書名のメニュー（新規・開く・最近・別名で保存）。残り: 開いた時からある脚注の文字を直す（`set_note_text` を UI-2j で直した後）
  - [x] **UI-2i-1** セルの中の編集の土台（`ppew-wml/src/cell_edit.rs`、D-159）: セルを小さな本文とみなして本文と同じ編集を当てる。貼り付け・元に戻す・保存の往復・読み込んだ縦結合・ページまたぎの枠も
  - [x] **UI-2i-2** 画面からつなぐ: セルの中のキャレット・選択・入力・IME・書式・貼り付け（`CaretMap::for_cell`・`Editor::*_in_cell`）。`table_ui::origin` は `Table::merge_head` に、`table_ui::set_text` は `apply_in_cell` に替える（今は隠れたセルにも書ける）｜担当 writer-ui（2c の後） — 済み。残り（UI-2h へ）: （セルの中の検索は WR-M5-6 で済み）見出しの後の段落を `w:next` に従わせる、改行を元に戻した後のキャレット、下の帯の文字数に表の中を数える、塗りの色を選べるようにする
  - [x] **UI-T1** 本物のクリックとキーを窓に流すテスト（D-160）。土台は `crates/ppew-ui/testkit/window.rs`、Writer は12本。残り（UI-2h へ）: 選んだ文字を打って置き換えると元に戻すのが2回になる・Delete で段落をつないで元に戻した後のキャレット（ppew-wml に編集を1歩にまとめる入口を作る）
  - [x] **UI-2j** 画面にある操作が保存で断られるのを無くす: (1) 新しい文書（.doc・.rtf・.md から開いた物も）に画像・ヘッダー・フッター・脚注・スタイル・番号を入れると保存できない（`save/new.rs`） (2) 表の結合・幅・罫線・塗りが、どの文書でも保存できない（`save/body.rs` の `table_xml`、AC-009） (3) セルの中の画像と箇条書きの記号が描かれない｜担当 writer-engine（Opus）
  - [x] **UI-2k** 画面の操作を1つずつ当てて保存→開き直す総当たりのテスト（新しい文書と読み込んだ文書の両方）。断る操作が残るなら、保存の時ではなく操作の時に知らせる｜担当 writer-engine → writer-ui ／ まず残っている断り: リンク・フィールド・変更履歴のある段落での Enter・段落の結合・全文の削除、承諾や却下と編集をまとめた保存。新しい箇条書きの字下げを .docx に書く。Word が保存した .docx の見本での往復（見本はるりあ待ち） → 済み（D-161）: 改行・結合・削除・承諾や却下と編集・字下げ。残る断り（節の区切りどうしをつなぐ、記号や図形だけのランを失う編集など）は操作の時に取り消して知らせる。Word の見本での往復は見本待ち、本物の窓は UI-2e
  - [ ] **UI-2h** 残り: 行間・間隔・余白・紙の大きさの数値の入力、1行目の字下げ、メニューの ↑↓ が隠れた行を追う、⌘K から書体・色・スタイル・見開き、「スタイル：指定なし」「書体：既定」を実際の名前にする
  - [ ] **UI-2e** リードが本物の窓を操作して確かめる: 帯のドラッグと2回押し、メニュー、IME、見開きでのクリック、保存して開き直す。release で 16ms を測る（`PageView::new` は debug で約500ms。全ページの組み直し）
- [ ] **UI-2x** 書き出しの形式を増やす（中身）。Writer は .docx・.md・.txt・PDF の処理がもうある。足す物: .rtf・.html・.png（ページごと）、とじる側の余白（`mirrorMargins` の読み書き）。ほかのアプリは UI-3〜5 で「書き出し」に入れる形式を決める。着手時に SPEC の AC と PLAN に足してから分ける｜担当 writer-engine → 各 engine
- [ ] **UI-3** Slides の画面｜担当 ui
  - [x] **UI-3a** 外枠・道具バー・スライド一覧・右の欄・状態の帯
  - [x] **UI-3b** 窓を閉じるときに保存を流し切る（直前の編集が消えるおそれ）、一覧は始めから開く・ノートは始め閉じる、操作の自動テスト、通知・⌘K・検索と置換・ダイアログ・閲覧・発表者ツール・起動の見た目 — 済み。残り（UI-7 へ）: 知らせの帯が紙の上端に少し重なる（紙を動かさないための重ね方なので据え置き）、Dock の終了は聞けずに書くだけ（GPUI の制限）。⌘Q・⌘W は追加した
  - [x] **UI-3c** スライドの大きさの変更（ppew-core::edit に操作、ppew-ooxml に保存、画面） — 済み（D-164。右の欄「大きさ」と ⌘K。16:9・4:3・16:10・A4）。残り: 縦向き・数値の入力・「最大化」、PowerPoint での目視
- [x] **UI-4** Sheets の画面｜担当 sheets-ui
  - [x] **UI-4a** 外枠（題名の帯・道具バー・数式バー・シートタブ・右の欄の開閉・下の帯）、合計・小数の桁・文字の大きさ±1pt、窓のテスト。打ちかけのセルを閉じる前に確定する
  - [x] **UI-4b** セルの地を白くする（塗りの無いセル・既定の文字色・枠線。AC-034）。PDF でも文字色を指定どおりに出す
  - [x] **UI-4c** 通知・⌘K・検索と置換・各ダイアログ・CSV の読み込み・閲覧・起動の見た目（検索と置換は右の欄のまま）。Return は 4d で直した
  - [x] **UI-4d** 拡大率 50〜200%（倍率は画面との出入りでだけ掛ける。ファイルには書かない）、閉じる前の問いの Return。残り（UI-7 へ）: ピンチ（3アプリとも無い）
- [x] **UI-5** PDF の画面（外枠・注釈・フォーム・署名・ページ・OCR・閲覧・起動）。分けずに1本で作り替えた｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf window_`
  - モックアップにあって機能が無い物は足していない。一覧は `docs/UI-MISSING.md`（UI-7）
- [ ] **UI-6** 14案の画面（見本のデータで動く所まで。`PPEW_UI_PREVIEW=1` の時だけ）。UX-03・10・12 は、先にリードがデータの置き場所と守り方を決めてから｜担当 各 ui。PDF の UX-13・14 は未着手: 中身が Writer の MVP の後で、使えない画面は置かない（2026-12-23）
- [ ] **UI-7** 画面の見直し: 状態の抜け・キーボード・幅1280・文字の差。`docs/UI-MISSING.md`（まだ使えないボタンの一覧。PDF の未実装を含む）の残りを手順に分け、モックアップの他の画面も突き合わせて足す｜担当 ui-review → 各 ui（PDF は pdf-ui）。PDF 分は済み（全選択・⌘Q で全部の窓・編集できない時の道具・窓の最小の大きさ）

UI-3・4・5 は別の crate なので、UI-1 の後は並べてよい。

### Slides M7 の仕上げ → 1.3.0（slides/PLAN.md M7）
（済み 5 手順は `docs/archive/ROADMAP-done-2026-12-12.md` へ移した。）

⇉ 並列: SL-M7-1 の後、SL-M7-2（io）と SL-M7-3（ui）を同時に。


### Slides M8 コメント → 1.4.0（slides/PLAN.md M8、D-023〜025）
（済み 17 手順は `docs/archive/ROADMAP-done-2026-12-12.md` へ移した。）

済み: T00a 出典、T00b 調査、T01 土台、T02a 新しい形式（p188）を読む、T03a+b 一覧の表示と作者名。

⇉ 並列: io の列（SL-M8-1→2→3）と ui の列（SL-M8-4→5→6→7）を同時に。SL-M8-9→10（io）は SL-M8-8 の後。


### Slides M9 アニメーション → 1.5.0（slides/PLAN.md M9）
（済み 19 手順は `docs/archive/ROADMAP-done-2026-12-12.md` へ移した。）

⇉ 並列: SL-M9-3 の後、render の列（4→5→6）・io の列（7→8→9→10）・ui の列（12→13）を同時に。SL-M9-11（ui）は render と io の列が終わってから。


### Slides M10 動画・音声と第2段階の判定 → 2.0.0（slides/PLAN.md M10）
（済み 15 手順は `docs/archive/ROADMAP-done-2026-12-12.md` へ移した。）

⇉ 並列: SL-M10-2 の後、io の列（3→4）と render（5）を同時に。SL-M10-8（security）・9（perf）・10（grader）も同時に。

- [ ] ⏸ **SL-M8-14** M8 の保存（SL-M8-8〜13）が終わったら第2段階の判定（AC-041・043）をやり直して 2.0.0 に上げる｜担当 grader → lead｜見本待ち

### Sheets（sheets/PLAN.md）

#### M0 準備
（済み 26 手順は `docs/archive/ROADMAP-done-2026-12-12.md` へ移した。）

#### M1 PoC
（済み 6 手順は `docs/archive/ROADMAP-done-2026-12-12.md` へ移した。）
⇉ 並列: sheets-engine の列（SH-M1-1→3→4）と sheets-ui（SH-M1-5）を同時に。SH-M1-2（grader）は 1 の後、SH-M1-6（perf）は 5 の後。

- [ ] ⏸ **SH-M1-2**（実物の見本待ち。自作見本 calc_basic では不一致 0。実物が来たら回す）T01-b 実物の見本10個で回し、不一致を関数ごとに集計して `docs/PROGRESS.md` に書く｜担当 grader｜検証 `PPEW_FIXTURES=~/ppew-fixtures/sheets cargo test -p ppew-sml --test calc_match`

#### M2 表示と計算
（済み 19 手順は `docs/archive/ROADMAP-done-2026-12-12.md` へ移した。）
⇉ 並列: sheets-engine の列（SH-M2-1→2→3→7🛑→8→9）と sheets-ui の列（SH-M2-4→5→6→10→11）を同時に。


#### M3 編集
（済み 16 手順は `docs/archive/ROADMAP-done-2026-12-12.md` へ移した。）
⇉ 並列: SH-M3-1 の後、sheets-engine の列（5→6→7→8→9→10）と sheets-ui の列（2→3→4→11→12）を同時に。SH-M3-5 の画面は engine の後。



#### M4 分析
（済み 10 手順は `docs/archive/ROADMAP-done-2026-12-12.md` へ移した。）
⇉ 並列: sheets-engine の列（SH-M4-1→2 の土台→3→4）。sheets-ui は SH-M4-2 の画面と SH-M4-5 を engine の後に。


#### M5 保存と仕上げ（MVP）
（済み 15 手順は `docs/archive/ROADMAP-done-2026-12-12.md` へ移した。）

- [ ] ⏸ **SH-M5-7** Sheets の MVP 判定 → 1.7.0（D-106）。AC-008・010・POC-001 は D-169 で直した（実物の見本の確認は Mac）。るりあの返事が要る: AC-009（全体を再計算する。100 ms 以内）を既知の差と認めるか、Google の書き出し .xlsx の見本、手動確認。AC-029 の fuzz の回し直しも｜担当 lead

> **順番の入れ替え（2026-12-08 るりあ、D-110）: Writer より下の「PDF」を先に進める。** PDF の MVP の最後の手順（⏸ を除く）まで終わってから Writer に戻る。Writer は下調べ（WR-M0-1b・1c・4a〜4e）まで済み。

### Writer（writer/PLAN.md）

**通常3人・最低2人（CLAUDE.md 8章「並列の決まり」）。** 列の分け方:

| 列 | 担当 | 書く場所 |
|---|---|---|
| 1 読み書き・編集 | `writer-engine` | `crates/ppew-wml/`（`pagination/` を除く） |
| 2 画面 | `writer-ui` | `crates/ppew-writer/` |
| 3 そのほか | 手順の担当（`render-engineer`・`io-engineer`・`perf-engineer`・`grader`・監査役） | ページ割り・fuzz・計測・mutants の読み取り・監査 |

列3に手順が無いときは、触るファイルが重ならない2本目の `writer-engine` か `writer-ui` を入れる（読み込みと保存、別々の画面など）。

#### M0 準備
（済み 26 手順は `docs/archive/ROADMAP-done-2026-12-12.md` へ移した。）
⇉ 並列: WR-M0-3 の後、WR-M0-4a〜4e（Explore。読むだけ・ビルドなし）と WR-M0-5（writer-ui）を同時に。

- [x] 🛑 **WR-M0-1a** G-10（Sheets の最後の手順 SH-M5-6 が ⏸ を除いて済んだか）と G-11=A（WD-01: PLAN の 0.1.0〜1.0.0 は使わない）を仮決めして D-xxx に（RM:566-570、SPEC:246、PLAN:7）｜担当 lead
- [x] **WR-M0-1d** HANDOFF「待っていること」に見本の依頼を書く（G-14。待たない）: .docx 10個（POC-002 のため変更履歴・コメント・目次・フィールド・脚注を含むもの）・30pages.docx・各見本の Word の改ページ位置（ページ数と各ページ先頭の段落番号と行）・.doc 3・.docm 2・.rtf 2・.txt（UTF-8 と Shift_JIS）・.md 3・縦書きの .docx（`~/ppew-fixtures/writer/`。SPEC:66-67・113・109、PREP 1 の表）｜担当 lead
- [x] **WR-M0-2** WR-M0-1a〜1c を DECISIONS に。CLAUDE.md の冒頭・ディレクトリ配置・「依存ライブラリの参照」を Writer 用に直し、`docs/writer/CLAUDE.draft.md` から Writer に固有の決まりだけを足す（ページ割りの規則の根拠を DECISIONS に残す・外部テンプレートとフィールドの外部参照を確認なしに読まない。CLAUDE.draft.md:39-40）。読み替え: ppew-core は path 依存（WD-06）、bin は `writer-bench-open`（WD-12）、ブランチは `claude/<手順ID>`（WD-13）、draft の `docs/SPEC.md` と見本の `sheets`（WD-14）、外での変更は3つ（WD-15、D-075）、ルートの `tests/roundtrip.rs`・`tests/pagination/` は `crates/ppew-wml/tests/` へ（D-005・G-12）（RM:571-577、PLAN:17）｜担当 lead｜検証 `python3 scripts/project_check.py`
- [x] **WR-M0-3** 担当 `writer-engine`（`crates/ppew-wml/` のうち pagination 以外、`tests/fixtures/` の Writer 分）と `writer-ui`（`crates/ppew-writer/`）を `.claude/templates/implementer.md` から作り、CLAUDE.md 2章の表に行を足す。render の行に `crates/ppew-wml/src/pagination/`・`crates/ppew-wml/tests/pagination/` を足す（A-1。CLAUDE.md 2章の最後の行、D-037）｜担当 lead
- [x] **WR-M0-5** `crates/ppew-wml`・`crates/ppew-writer` を workspace の `members` に足し（ppew-core・ppew-ooxml・ppew-ui は workspace 依存）、ダークの空ウィンドウ（ppew-sheets の起動部分を手本に）（PLAN:24-26、RM:571-577）｜担当 writer-ui｜検証 `bash scripts/check.sh`、`cargo run -p ppew-writer`（この Mac で目視）
- [ ] **WR-M0-6** M0 の版（G-11=A。`VERSION`・`Cargo.toml`・台帳・HANDOFF を1コミットで）（RM:567-570、RM 0章「版を上げる手順」）｜担当 lead｜検証 `python3 scripts/project_check.py`

#### M1 PoC
（済み 6 手順は `docs/archive/ROADMAP-done-2026-12-12.md` へ移した。）
⇉ 並列: WR-M1-1a・1b の後、writer-engine の列（0a→0b→0c→2a→2b→2c→2d→7a）と render の列（4a→4b→5a→5b→6a→6b→6c→8a）を同時に。render の列は 2a が main に入ってから始める。WR-M1-3b（lead、ビルドなし）はいつでも。WR-M1-8b・8c は 8a の後（render と入れ替わりで）。**2m・7m（grader の mutants）は列に入れず、ほかにビルドする担当がいない時だけ回す（RM:210）。**

- [x] **WR-M1-0a**（G-14） 自作の見本その1を `scripts/make_fixtures.py` に足す（Python の zipfile で XML を直接書く。A-4）: 段落とラン・見出しスタイル・入れ子の番号・ページをまたぐ表（見出し行の繰り返し）（PLAN:34・40）。**今回に限り `scripts/make_fixtures.py` と `tests/fixtures/` の Writer 分を許可**｜担当 writer-engine｜検証 `python3 scripts/make_fixtures.py` のあと `unzip -t tests/fixtures/<作った .docx>`
- [x] **WR-M1-0b**（G-14） 自作の見本その2: セクション区切りと2段組み・先頭ページ別と奇数偶数別のヘッダーフッター・脚注と文末脚注・行内と四角の画像（PLAN:34・40、SPEC:117-119・125）｜担当 writer-engine｜検証 同上
- [x] **WR-M1-0c**（G-14） 自作の見本その3: POC-002 の部品（変更履歴・コメント・目次・フィールド・脚注）がそろった .docx と、自作の 30pages.docx（SPEC:67-68）｜担当 writer-engine｜検証 同上
- [x] **WR-M1-1a** T01-a 文書モデルの型（その1）: 文書・段落・ラン・スタイル・番号・セクション（`crates/ppew-wml/src/model/`。SPEC 13章の名前 `Document`・`Paragraph`・`Run`・`Style`・`Section`）（PLAN:31-34、SPEC:273-280）｜担当 lead（共有の型）｜検証 `bash scripts/check.sh`
- [x] **WR-M1-1b** T01-a 文書モデルの型（その2）: 表・画像・ヘッダーフッター・脚注、元の XML への対応づけ（部品名と要素の位置。保存で変えた所だけ書き直すため。D-064・D-068 と同じ考え）（PLAN:34）｜担当 lead（共有の型）｜検証 `bash scripts/check.sh`
- [x] **WR-M1-2a** T01-b `ppew_core::package` で上限つきに開き、`document.xml` の段落とランを読む。XML の木（または要素の数）に ppew-wml 自前の上限（D-094 は ppew-ooxml の非公開の木なので使えない。A-2）。`PPEW_FIXTURES` が無ければ実物の見本のテストは飛ばし、自作の見本で必ず回す（RM 3章:593-）（PLAN:31-35、AC-026）｜担当 writer-engine｜検証 `cargo test -p ppew-wml load_fixtures`、`PPEW_FIXTURES=~/ppew-fixtures/writer cargo test -p ppew-wml load_fixtures`
- [x] **WR-M1-2b** T01-b `styles.xml`（スタイルの継承と既定）と `numbering.xml` を読む（PLAN:34）｜担当 writer-engine｜検証 `cargo test -p ppew-wml load_fixtures`
- [x] **WR-M1-2c** T01-b 表・画像（行内と浮動の位置・折り返しの種類）・`sectPr`（用紙・余白・向き・段組み・区切りの種類）を読む（PLAN:34）｜担当 writer-engine｜検証 同上
- [x] **WR-M1-2d** T01-b ヘッダー・フッター・脚注・文末脚注の部品を rels からたどって読む（外部の Target は読まない。`resolve_target`、PREP 3）（PLAN:34）｜担当 writer-engine｜検証 同上
- [x] **WR-M1-2m**（D-052）読み込みの mutants: `crates/ppew-wml/src/docx/` → missed を writer-engine へ（RM 5章）｜担当 grader｜検証 `cargo mutants --jobs 1 -p ppew-wml -f 'crates/ppew-wml/src/docx/*.rs'` — 済み（run 51018182624 の見逃し122件。`tests/save_parts.rs`、印は `docs/MUTANTS.md`）
- [ ] ⏸ **WR-M1-3** T02-a Word の改ページ位置を見本10個ぶん JSON に記録する（るりあに Word で確かめてもらう。リポジトリには数字だけ。置き場所は `crates/ppew-wml/tests/pagination/`＝SPEC:224 の `tests/pagination/` の読み替え、D-005）（PLAN:40、SPEC:224）｜担当 lead
- [ ] **WR-M1-3b**（G-14） JSON の形（ページ数、各ページ先頭の段落番号と行）を決め、自作の見本の期待値を手で決めて置く。**「仮」と明記し AC-003・POC-001 の合否には数えない**（SPEC:224、RM:579）｜担当 lead｜検証 `python3 -m json.tool crates/ppew-wml/tests/pagination/<名前>.json`
- [x] **WR-M1-4a** T02-b 段落を parley で行に分ける（`break_all_lines`・`lines()`。`docs/vendor/parley/API-NOTES.md:17-18`）、行送り（行間の指定）・段落の前後の間隔・インデント（PLAN:40、PREP 2-2）｜担当 render｜検証 `cargo test -p ppew-wml pagination`
- [x] **WR-M1-4b** T02-b 日本語の禁則処理。parley の行分けで足りるかを確かめ、足りなければ自前で足す。規則の根拠を報告（DECISIONS はリード）（PLAN:40、SPEC:111、PREP 3「行の情報」＝不明）｜担当 render｜検証 同上
- [x] **WR-M1-5a** T02-c 改ページ（段落前の改ページ・改ページの文字・次の段落と同じページ・段落を分割しない）とウィドウとオーファン（PLAN:40、SPEC:111）｜担当 render｜検証 同上
- [x] **WR-M1-5b** T02-c ページをまたぐ表の分割と見出し行の繰り返し（PLAN:40、SPEC:117）｜担当 render｜検証 同上
- [x] **WR-M1-6a** T02-d 脚注をそのページの下に置く（本文の行を押し出す）（PLAN:40、SPEC:125）｜担当 render｜検証 同上
- [x] **WR-M1-6b** T02-d 段組み（2段・3段）とセクションごとのページ設定（PLAN:40、SPEC:119）｜担当 render｜検証 同上
- [x] **WR-M1-6c** T02-d JSON との比較テスト `pagination_match`（見本が無ければ WR-M1-3b の仮の期待値で回す）（PLAN:40-41）｜担当 render｜検証 `cargo test -p ppew-wml pagination_match`、`PPEW_FIXTURES=~/ppew-fixtures/writer cargo test -p ppew-wml pagination_match`
- [x] **WR-M1-7a** T03 何も変えない保存: 全部品がバイト単位で同じ、変更履歴・コメント・目次・フィールド・脚注の部品と XML 要素が残る（`save_unchanged_to_vec`）（PLAN:43-46、SPEC:67、AC-020(a)）｜担当 writer-engine｜検証 `cargo test -p ppew-wml --test roundtrip`、`PPEW_FIXTURES=~/ppew-fixtures/writer cargo test -p ppew-wml --test roundtrip`
- [x] **WR-M1-7m**（D-052）保存の mutants: `crates/ppew-wml/src/save/` → missed を writer-engine へ｜担当 grader｜検証 `cargo mutants --jobs 1 -p ppew-wml -f 'crates/ppew-wml/src/save/*.rs'` — 済み（run 51018182624 の見逃し122件。`tests/save_parts.rs`、印は `docs/MUTANTS.md`）
- [x] **WR-M1-8a** T04 ページ割りの結果から ppew-core の描画命令の一覧（`DisplayList`）を作る。1ページ目を先に返し、残りは後から（描画の中身を UI に書かない。CLAUDE.md 3章）（PLAN:48-51）｜担当 render｜検証 `cargo test -p ppew-wml page_display`
- [x] **WR-M1-8b** T04 ページを描く画面（ppew-ui の canvas、D-053）。1ページ目を最優先で出し、後ろのページは入力を止めずに後から（PLAN:48-51、SPEC:68）｜担当 writer-ui｜検証 `cargo test -p ppew-writer page_view`
- [x] **WR-M1-8c**（2026-12-21、bin 済み。実測は WR-M5-3a の手動確認待ち） T04 開く時間の計測 `writer-bench-open`（WD-12、G-12）。5回の中央値を出す（SPEC:109）（PLAN:52）｜担当 perf｜検証 `cargo run -p ppew-writer --release --bin writer-bench-open -- tests/fixtures/30pages.docx`
- [ ] 🛑 **WR-M1-9** T05 PoC の判定（実物の見本が無ければ仮の判定。D-039 の形で POC-001〜003 を個別に記録）。不合格なら原因を分類して「PoC の不合格」の既定の答え（RM:582-583）で進む。M1 の版（G-11=A）（PLAN:54-57）｜担当 lead（判定の前に advisor）｜検証 `python3 scripts/project_check.py`

#### M2 表示
⇉ 並列: writer-engine の列（1a→2a→2b→2c→2d→3→4b→8a→8b→8c。2b は WR-M0-4c、4b は WR-M2-4a の後）と writer-ui の列（6a→6b→6c→9a→10）を同時に。render の列（5→7a→7b→9b）は writer-ui の列が終わってから writer-engine と組む。1b（io）は 1a の後、engine と組まない時に。**mutants（*m）と fuzz の実行（1c）は CPU を使い切るので、ほかにビルドする担当がいない時だけ（RM:210）。**

- [x] **WR-M2-1a** T01-a 上限つき読み込みと壊れたファイル: zip 爆弾・XML 爆弾・パス操作・壊れた .docx を自作で作り「このファイルは開けません」の Err。上限は「ちょうど」と「1つ超え」の両方（PLAN:62-65、SPEC:134、CLAUDE.md 8章）｜担当 writer-engine｜検証 `cargo test -p ppew-wml security`
- [x] **WR-M2-1b**（AC-026 の fuzz） `crates/ppew-core/fuzz` に入口 `open_docx_bytes` を足し、`tests/security.rs` の再現ファイルを種に（前例 SH-M5-5s2f）（SPEC:134）｜担当 io｜検証 `cargo +nightly fuzz build open_docx_bytes`
- [x] **WR-M2-1d**（AC-026 の fuzz） fuzz の入口 `open_rtf_bytes`・`open_doc_bytes`・`open_text_bytes`（.txt と .md）と自作の種 `fuzz/make_writer_text_corpus.py`（SPEC:134）｜担当 io｜検証 `cargo +nightly fuzz build open_rtf_bytes`
- [x] **WR-M2-1c** fuzz を nightly で回して PROGRESS に記録（前例 SH-M5-5s9: `-max_total_time=600 -jobs=1`）（SPEC:134）｜担当 grader｜検証 `cargo +nightly fuzz run open_docx_bytes -- -max_total_time=600 -jobs=1` — 短い実行まで（4入口×120秒、落ちた数0）。600秒は手動確認待ち（PROGRESS）
- [ ] **WR-M2-1m**（D-052）読み込みの上限の mutants（1a で変えたファイル）｜担当 grader｜検証 `cargo mutants --jobs 1 -p ppew-wml -f <1a で変えたファイル>`
- [x] **WR-M2-2a** T01-b .docm: マクロを実行せず、保存後も vbaProject 部品が残る（PLAN:64、SPEC:135）｜担当 writer-engine｜検証 `cargo test -p ppew-wml formats`
- [x] **WR-M2-2b** T01-b .doc を office_oxide で読む（WR-M0-4c の資料に従う。上限つき。先頭バイトで形式を判定＝D-063）（PLAN:64、SPEC:113・134）｜担当 writer-engine｜検証 同上
- [x] **WR-M2-2c** T01-b .txt（UTF-8・Shift_JIS を encoding_rs で判定。置き換えて読んだファイルの上書きは断る＝D-065）（PLAN:64、SPEC:113）｜担当 writer-engine｜検証 同上
- [x] **WR-M2-2d** T01 形式ごとの保存の可否を返す（.doc・.rtf・.txt は「.docx で別名保存を求める」、.txt と .md は「そのまま保存も選べる」。書く仕組みは WR-M5-1f・1g）（SPEC:113、WD-09、A-5）｜担当 writer-engine｜検証 同上
- [ ] **WR-M2-2m**（D-052）2a〜2c の読み込みの mutants｜担当 grader｜検証 `cargo mutants --jobs 1 -p ppew-wml -f <2a〜2c で変えたファイル>`
- [x] **WR-M2-3** T01-c .md を pulldown-cmark で読む（見出し・箇条書き・番号・表・コード・リンク・画像・太字・斜体を対応するスタイルに。リンク先の画像は読まない＝AC-028）（PLAN:64、SPEC:126）｜担当 writer-engine｜検証 `cargo test -p ppew-wml formats`
- [ ] **WR-M2-3m**（D-052）.md の読み込みの mutants｜担当 grader｜検証 `cargo mutants --jobs 1 -p ppew-wml -f <3 で変えたファイル>`
- [ ] 🛑 **WR-M2-4a** T01-d RTF の読み方（TBD-001）を WR-M0-4e の候補から G-13 の順（無ければ自作）で仮決めして D-xxx に（RM:578、SPEC:190・265）｜担当 lead
- [x] **WR-M2-4b** T01-d 4a の方法で .rtf を上限つきで読む（壊れた .rtf のテストを含む）（PLAN:64、SPEC:113・134）｜担当 writer-engine｜検証 `cargo test -p ppew-wml formats`
- [ ] **WR-M2-4m**（D-052）RTF の読み込みの mutants｜担当 grader｜検証 `cargo mutants --jobs 1 -p ppew-wml -f <4b で変えたファイル>`
- [x] **WR-M2-5** T01-e 縦書きの文書を縦書きで描く（編集はできない旨は WR-M3-3a）（PLAN:64、SPEC:112）｜担当 render｜検証 `cargo test -p ppew-wml vertical`　※WR-render2: 縦書き字形（`vert`・ASCII 英数字を 90 度回す）を追加。描画は `layout_body_with(doc, true)`。モデルに縦書きの欄（`w:textDirection`）が無く、呼び分けの配線は writer-engine 待ち
- [x] **WR-M2-6a** T02 編集画面の骨組み（道具バー・見出し一覧・ページ・吹き出しの余白・右パネル・下の情報欄、ダーク、幅1280未満で左右を畳む。ppew-ui の部品を使う＝D-041）（PLAN:67-70、SPEC:96-102・139）｜担当 writer-ui｜検証 `cargo test -p ppew-writer ui_layout`
- [x] **WR-M2-6b** T02 起動画面（最近のファイル・「新しい文書」・「開く」。新しい文書の中身は WR-M3-3f1・3f2）（PLAN:69、SPEC:96）｜担当 writer-ui｜検証 `cargo test -p ppew-writer ui_layout`
- [x] **WR-M2-6c** T02 見出し一覧（見出しスタイルの段落）をクリックしてその見出しへ移動（AC-024 の表示と移動。ドラッグは WR-M3-9c）（PLAN:68、SPEC:132）｜担当 writer-ui｜検証 `cargo test -p ppew-writer outline`
- [x] **WR-M2-7a** T03-a ヘッダーフッター（先頭ページだけ別・奇数偶数で別）をページに描く（PLAN:74、SPEC:119）｜担当 render｜検証 `cargo test -p ppew-wml pagination_match`
- [x] **WR-M2-7b** T03-a 画像の文字列の折り返し（行内・四角・前面・背面）をページ割りに反映（PLAN:74、SPEC:118）｜担当 render｜検証 同上　※`figure_block` まで。画像と段落の対応がモデルに無く layout_body への配線は writer-engine 待ち。四角・外周の回り込みは未対応
- [x] **WR-M2-8a** T03-b フィールドの計算（ページ番号・総ページ数・日付）、それ以外は保存済みの値（PLAN:74、SPEC:124）｜担当 writer-engine｜検証 `cargo test -p ppew-wml fields`
- [x] **WR-M2-8b** T03-b 無いフォントの一覧（ppew-core `layout::fonts` の `substitutions`）と「ページ割りがずれる可能性のある機能」の一覧を返す（PLAN:74、SPEC:133・147）｜担当 writer-engine｜検証 `cargo test -p ppew-wml formats`
- [x] **WR-M2-8c** T03-b 外部の画像・リンクされたファイル・テンプレートの参照・フィールドの外部参照（INCLUDETEXT など）を読まず、確認したときだけ読む口を用意する。確認なしの読み取りが0件のテスト（PLAN:74、SPEC:136・171）｜担当 writer-engine｜検証 `cargo test -p ppew-wml external_refs`
- [x] **WR-M2-8d** T03-b 通知バー（無いフォント・ずれる可能性・外部参照の確認）の画面（SPEC:147・217。文言は SPEC 5章の推奨）｜担当 writer-ui｜検証 `cargo test -p ppew-writer notices`
- [ ] **WR-M2-8m**（D-052）8c の外部参照の判定の mutants｜担当 grader｜検証 `cargo mutants --jobs 1 -p ppew-wml -f <8c で変えたファイル>`
- [x] **WR-M2-9a** T04 PDF 書き出し（ppew-core の `export_pdf`。画面と同じページ割り・文字が検索とコピーできる。pdftotext・pdfinfo で確かめる）（PLAN:77-79、SPEC:130）｜担当 writer-ui｜検証 `cargo test -p ppew-writer pdf_export`
- [x] **WR-M2-9b**（見出しスタイルの段落をしおりに。ppew-core::pdf に OutlineEntry・export_pdf_with_outline・render_pdf_with_outline を足しただけ。行き先はページ上端） T04 目次と見出しを PDF のしおりに（WD-08）。ppew-core の pdf に足す公開 API は「足すだけ」の形で仮決めし（RM:580）、Slides・Sheets の PDF が変わらないことを確かめる。krilla で作れなければ（WR-M0-4d）「PoC の不合格」の既定の答えで範囲を狭めて D-xxx（SPEC:130、A-5）｜担当 render（API の判断は lead）｜検証 `cargo test -p ppew-core pdf`、`cargo test -p ppew-writer pdf_export`
- [x] **WR-M2-color** 大きさ・太さが同じで色（やフォント名）だけ違う隣り合うランが先頭の書式で描かれるのを直す。蛍光ペンはモデルに無いので対象外｜担当 render｜検証 `cargo test -p ppew-wml --test pagination glyph_runs`
- [ ] **WR-M2-10** T05 Windows 対応（この Mac では `cargo check --target x86_64-pc-windows-gnu` まで。Windows の bench-open は手動確認待ち）（PLAN:81-83、SPEC:110、RM 6章）｜担当 writer-ui
- [ ] **WR-M2-11a** 危ないファイルの監査（AC-026〜028。全形式の読み込みが揃ったので）｜担当 security（読むだけ）
- [ ] **WR-M2-11b** 11a の指摘を持ち場の担当へ振って直す（大きければ a/b/c に分けてここに書き足す）｜担当 指摘の場所の持ち場
- [x] **WR-M2-11c** M2 の検証（check.sh・`docs/CHECKS.md` の Writer の行・pdfinfo と pdftotext での確認）｜担当 grader｜検証 `bash scripts/check.sh` — 照合済み（2026-12-22、CHECKS の Writer 節。AC の合格は意味しない。一部合格が残る）
- [ ] **WR-M2-11d** M2 の版（G-11=A）｜担当 lead｜検証 `python3 scripts/project_check.py`
- [x] **WR-M2-12a**（AC-008・018）本文の箇条書き・番号の記号を画面と PDF に描く（`numbering::labels`。字下げの指定が無ければ段ごとに 36pt・ぶら下げ 18pt。番号の定義の字下げはモデルに無い）｜担当 render｜検証 `cargo test -p ppew-wml --test page_display`
- [x] **WR-M2-12b**（AC-009）表の罫線と文字を描き、行の高さを中身から決める（読み込んだ表の列幅・結合はモデルに無いので行ごとに等分。表の中のキャレットは対象外）｜担当 render｜検証 `cargo test -p ppew-wml --test page_display`
- [x] **WR-M2-12c**（AC-010・018）画像を画面と PDF に描く（`Document::media` に中身を持つ。行内・上下は流れの中、ほかは段落基準の位置に重ねる。表の中・ヘッダーフッター・縦書きは対象外）｜担当 render｜検証 `cargo test -p ppew-wml --test page_display`
- [x] **WR-M2-12d**（AC-017）脚注を配置に渡し、本文の番号を描く（脚注はページの下、文末脚注は本文の後ろ。表の中の参照は対象外）｜担当 render｜検証 `cargo test -p ppew-wml --test page_display`
- [x] **WR-M2-13**（AC-011）ページ番号・総ページ数（`PAGE`・`NUMPAGES`）を本文とヘッダー・フッターに挿入する操作（`Editor::insert_field`・`insert_header_footer_field`。元に戻せて `w:fldSimple` で保存）。画面の配線と、ページごとの番号を描くのは別の手順｜担当 writer-engine｜検証 `cargo test -p ppew-wml --test page_fields`

##### 再採点（2026-12-22）で足した穴埋め
⇉ 並列の注意: 14b・15・16b・18・19・20 はどれも `crates/ppew-wml/src/page_display/mod.rs` を触るので同時に1人だけ。14a・17 は `docx/document.rs`（混むファイル）を触るので順に。並行できるのは engine の 14a→17 と render の 15。#303・#306 のマージ後に始める。
- [x] **WR-M2-15**（AC-011・016）ヘッダー・フッターと本文の `PAGE`・`NUMPAGES`・日付を `fields::eval` でページごとに計算して描く（いまは保存値。挿入直後は常に 1）。触る: `crates/ppew-wml/src/page_display/mod.rs`（`header_footer_items`・`layout_body_view`）、`src/fields.rs`、`tests/page_display.rs`｜担当 render-engineer｜検証 `cargo test -p ppew-wml --test page_display`
- [x] **WR-M2-14a**（AC-003・011）段落がどのセクションかを資料モデルに持つ（共有の型なので先に小さな PR）。触る: `crates/ppew-wml/src/model/mod.rs`、`src/docx/document.rs`（`sectPr`）、`src/docx/mod.rs`、節を足す操作の `src/sections_edit.rs`｜担当 writer-engine｜検証 `cargo test -p ppew-wml --test sections`
- [x] **WR-M2-14b**（AC-003・011）セクションごとの用紙・余白・向き・段組み・ヘッダーフッターで配置して描く（`paginate_body` はいま1区画）。触る: `page_display/mod.rs`、`pagination/sections.rs`・`caret.rs`、ページの大きさが混ざる分の `crates/ppew-writer/src/page_view.rs`（今回に限り許可）｜担当 render-engineer｜検証 `cargo test -p ppew-wml --test page_display`・`--test pagination`
- [x] **WR-M2-16a**（AC-007・025・032）フォント名を字形に反映する方針を決めて D-xxx に（端末のフォントを parley/fontique で引く・無ければ明朝/ゴシック/等幅の代わり・CI の snapshot を決定的に保つ方法）｜担当 lead（判定の前に advisor）
- [x] **WR-M2-16b**（AC-007・018・025）16a の方針で実装（`Code` は等幅）。触る: `pagination/lines.rs`、`page_display/mod.rs`（`fonts`・`FontId`）、`crates/ppew-core/src/layout/fonts.rs`、`tests/pagination/`｜担当 render-engineer｜検証 `cargo test -p ppew-wml --test pagination`、`cargo test -p ppew-core fonts`
- [x] **WR-M2-17**（AC-009）読み込んだ表の列幅（`gridCol`）・結合（`gridSpan`・`vMerge`）・塗り・罫線を `TableLayout` に入れる（描画は対応済み。触っていない表は元の XML のまま保存）。触る: `src/docx/document.rs`、`src/table_edit.rs`、`src/save/body.rs`（書き直しが二重にならないか）、`tests/table_edit.rs`｜担当 writer-engine｜検証 `cargo test -p ppew-wml --test table_edit`・`--test roundtrip`
- [x] **WR-M2-18**（AC-008・010）表の中・ヘッダーフッターの番号の記号と画像を描く（ヘッダーの画像は 18b）。触る: `page_display/mod.rs`、`tests/page_display.rs`｜担当 render-engineer｜検証 `cargo test -p ppew-wml --test page_display`
- [x] **WR-M2-18b**（AC-010）ヘッダー・フッターの読み込んだ画像を描く。今は読み込みがヘッダー部品の画像と rels を捨て、`Paragraph::images` の番号も本文の一覧を指さない。`src/docx/mod.rs` で部品ごとの画像を `Document::images`・`media` に入れてから `page_display` で描く｜担当 writer-engine → render-engineer｜検証 `cargo test -p ppew-wml --test page_display`
- [x] **WR-M2-19**（AC-003・010）四角・外周の回り込み（行幅を狭める）。触る: `pagination/pages.rs`・`lines.rs`、`page_display/mod.rs`｜担当 render-engineer（大きければ分ける）｜検証 `cargo test -p ppew-wml --test pagination`
- [x] **WR-M2-20**（AC-018）Markdown のリンクの見た目（下線・色）と、画像の場所に枠と代わりの文字を出す（画像ファイルは確認なしに読まない＝AC-028）。触る: `page_display/mod.rs`、`tests/page_display.rs`｜担当 render-engineer｜検証 同上

#### M3 編集
（済み 16 手順は `docs/archive/ROADMAP-done-2026-12-12.md` へ移した。）
⇉ 並列: WR-M3-0 と WR-M3-1a の後、writer-engine の列（1b→3c→3f1→4a→4b→5a→6a→7a→8a→9c）と writer-ui の列（3a→3b→3d→3f2→4c→5b→6b→7b→8b→9a→9b→9d→10）を同時に。WR-M3-2・3e2（render）は 1a の後、writer-ui と入れ替わりで。3e1（lead）はいつでも。各 ui の手順は同じ番号の engine の手順が main に入ってから。

- [ ] **WR-M3-0**（D-041）Slides の複数行の文字の編集（`crates/ppew-slides/src/text_editing.rs`、IME を含む）のうち Writer で使う部分を ppew-ui に移すかを調べ、要るなら移す（Slides の振る舞いは変えない）。要らなければ理由を報告して済みに（A-6、PLAN:93-95 の IME、SPEC:114）｜担当 ui｜検証 `bash scripts/check.sh`
- [x] **WR-M3-1a** T01-a 編集の操作と元に戻す（200回。自前の `Edit` と履歴＝D-043 の形）: 文字の挿入・削除、ランの書式、段落の書式（PLAN:88-91、SPEC:133）｜担当 writer-engine｜検証 `cargo test -p ppew-wml edit_undo`
- [x] **WR-M3-1b** T01-a 変更箇所（段落・部品）を保存へ伝える。保存がまだ書けない編集は黙って落とさず `SaveError::Unsupported` を返す（SL-M8-5b・SH-M3-4a の形。M5-T01 で外す）（PLAN:90、CLAUDE.md 3章）｜担当 writer-engine｜検証 `cargo test -p ppew-wml edit_undo`
- [x] **WR-M3-2** T01-b 編集した段落から後ろだけページ割りをやり直す（入力を止めない）（PLAN:90、SPEC:137）｜担当 render｜検証 `cargo test -p ppew-wml incremental_pagination`
- [x] **WR-M3-3a** T02 キャレット・選択・入力・削除の決まりを GPUI なしのモジュールに書いてテストし、main.rs は配線だけ（SH-M3-2 の形）。縦書きの文書では編集させず「縦書きの編集にはまだ対応していません」（PLAN:93-95、SPEC:114・149）｜担当 writer-ui｜検証 `cargo test -p ppew-writer text_input`
- [x] **WR-M3-3b** T02 書式（フォント・大きさ・色・太字・斜体・下線・取り消し線・上付き/下付き・揃え・行間・段落前後の間隔・インデント・改ページ）を道具バーと右パネルから（SPEC:115）｜担当 writer-ui｜検証 `cargo test -p ppew-writer text_input`　※engine 側: `Edit::SetRunStyle`（フォント名・大きさ・色、WR-engine4）。道具バーの配線は writer-ui 待ち
- [x] **WR-M3-3c** T02 コピー・切り取り・貼り付けの操作（書式つき・文字だけ。他のアプリから貼る文字の扱いは D-046 を前例に D-xxx）（SPEC:114）｜担当 writer-engine｜検証 `cargo test -p ppew-wml clipboard`
- [x] **WR-M3-3d** T02 ⌘C・⌘X・⌘V と文字だけの貼り付けを OS のクリップボードとつなぐ（SPEC:114）｜担当 writer-ui｜検証 `cargo test -p ppew-writer clipboard`
- [x] **WR-M3-3e1**（AC-032）Noto Serif JP（SIL OFL 1.1）を `assets/fonts/` に同梱しライセンス表記を足す（D-006 の形。同梱フォントの追加なので D-xxx に仮決めとして残す）（SPEC:140・176、PREP 2-5）｜担当 lead
- [x] **WR-M3-3e2**（AC-032）ppew-core の代わりの表で游明朝の行き先を 3e1 のフォントにする。共用 crate の変更なので Slides・Sheets の SPEC と食い違わないかを確かめ、Slides の snapshot の変化は意図したものだけにする（RM:580、CLAUDE.md 0章）（`crates/ppew-core/src/layout/fonts.rs:36-60`）｜担当 render｜検証 `cargo test -p ppew-core fonts`、`bash scripts/check.sh`
- [x] **WR-M3-3f1**（AC-032）新しい文書（A4 縦・Word の既定に近い余白とスタイル、本文は游明朝相当・無ければ Noto Serif JP）を作る入口。既定の値は根拠（WR-M0-4b の資料）を付けて報告（DECISIONS はリード）（SPEC:140、WD-07）｜担当 writer-engine｜検証 `cargo test -p ppew-wml new_document`
- [x] **WR-M3-3f2**（AC-032）⌘N・起動画面の「新しい文書」を 3f1 につなぐ。保存先の無い文書の自動保存の止め方と閉じ方は D-080 の形（SPEC:96・140）｜担当 writer-ui｜検証 `cargo test -p ppew-writer new_document`
- [x] **WR-M3-4a** T03 スタイルを当てる・スタイルの定義を変えるとその段落がすべて変わる（PLAN:97-99、SPEC:116）｜担当 writer-engine｜検証 `cargo test -p ppew-wml styles`
- [x] **WR-M3-4b** T03 箇条書きと番号（入れ子・番号の振り直し）が Word と同じ番号になる（PLAN:97-99、SPEC:116）｜担当 writer-engine｜検証 `cargo test -p ppew-wml numbering`
- [x] **WR-M3-4c** T03 スタイルの選択（道具バー）・箇条書き・番号の画面（SPEC:98・116）｜担当 writer-ui｜検証 `cargo test -p ppew-writer styles_ui`
- [x] **WR-M3-5a** T04-a 表の作成と編集（セルの文字・行と列の追加削除・結合・幅・罫線・塗り）を `Edit` に（PLAN:101-103、SPEC:117）｜担当 writer-engine｜検証 `cargo test -p ppew-wml table_edit`
- [x] **WR-M3-5b** T04-a 表の画面（道具バー・右パネルの表の欄）（SPEC:101・117）｜担当 writer-ui｜検証 `cargo test -p ppew-writer table_ui`
- [x] **WR-M3-6a** T04-b 画像の挿入・サイズ変更・折り返し（行内・四角・前面・背面）を `Edit` に（PLAN:101-103、SPEC:118）｜担当 writer-engine｜検証 `cargo test -p ppew-wml image_wrap`
- [x] **WR-M3-6b** T04-b 画像の画面（挿入・つまみでサイズ・右パネルの折り返し）（SPEC:118）｜担当 writer-ui｜検証 `cargo test -p ppew-writer image_ui`
- [x] **WR-M3-7a** T05 ページ設定（用紙・余白・向き）・ヘッダーフッター（先頭だけ別・奇偶別）・ページ番号・段組み・セクション区切りを `Edit` に（PLAN:105-107、SPEC:119）｜担当 writer-engine｜検証 `cargo test -p ppew-wml sections`
- [x] **WR-M3-7b** T05 右パネルのページ設定・セクションの欄、ヘッダーフッターの編集の入口（SPEC:101・119）｜担当 writer-ui｜検証 `cargo test -p ppew-writer sections_ui`
- [x] **WR-M3-8a** T06 検索と置換（大文字小文字・単語単位・書式つき、該当を順に返す、置換は1歩で元に戻せる。変更履歴の記録中の置換は WR-M4-2a で）（PLAN:109-111、SPEC:120）｜担当 writer-engine｜検証 `cargo test -p ppew-wml find_replace`
- [x] **WR-M3-8b** T06 ⌘F・⌘H（Windows は Ctrl）の欄（SPEC:103・120）｜担当 writer-ui｜検証 `cargo test -p ppew-writer find_replace`
- [x] **WR-M3-9a** T07 右パネルは選んだ物（文字・段落・スタイル・表・画像・ページ設定・セクション）の設定だけを出す（PLAN:113-115、SPEC:101・131）｜担当 writer-ui｜検証 `cargo test -p ppew-writer inspector`
- [x] **WR-M3-9b** T07 ⌘K / Ctrl+K で道具バーと右パネルの全機能を検索（ppew-ui の command_palette）、該当が上位3件以内、Enter で実行（SPEC:131）｜担当 writer-ui｜検証 `cargo test -p ppew-writer command_palette`
- [x] **WR-M3-9c** T07 見出しを節ごと（次の同じレベルの見出しまで）動かす操作を `Edit` に（1歩で元に戻す）（SPEC:132）｜担当 writer-engine｜検証 `cargo test -p ppew-wml outline_move`
- [x] **WR-M3-9d** T07 見出し一覧のドラッグを 9c の操作につなぐ（決まりは GPUI なしのモジュールでテスト）（SPEC:132）｜担当 writer-ui｜検証 `cargo test -p ppew-writer outline_drag`
- [x] **WR-M3-10** T08 閲覧モード（⌘⇧R / Ctrl+Shift+R・道具バー・コマンド検索。見出し一覧とページだけ、連続／見開き、ズーム、全文検索、吹き出しは表示だけ、打っても内容が変わらず自動保存もしない、100ms 以内）（PLAN:117-120、SPEC:141・218）｜担当 writer-ui｜検証 `cargo test -p ppew-writer reader_mode`
- [ ] **WR-M3-11a** 画面の監査（配置・ダークテーマ・状態の抜け。SPEC 9章:199-219、AC-031）｜担当 ui-review（読むだけ）
- [ ] **WR-M3-11b** 11a の指摘を担当へ振って直す（大きければ a/b/c に分けて書き足す）｜担当 writer-ui（共通部品なら ui）
- [x] **WR-M3-11b-1** 監査の指摘の1本目: 閉じる前の確認、閲覧モードの右パネルと欄、縦書き、⌘O・起動画面のキー、ドラッグで開く、右パネルと見出し一覧のスクロール、コメントの作成者名｜担当 writer-ui｜検証 `cargo test -p ppew-writer close_never`
- [x] **WR-M3-11b-2a** 本文のキャレット・クリック位置・選択範囲の公開関数（`ppew_wml::pagination::CaretMap`。表の中・脚注・ヘッダーフッター・縦書きは対象外）｜担当 render｜検証 `cargo test -p ppew-wml --test pagination caret`
- [x] **WR-M3-11b-2b** 画面の配線: `CaretMap` で本文のキャレット・選択の表示とクリックでの位置決め｜担当 writer-ui｜検証 `cargo test -p ppew-writer`（足したテスト）
- [x] **WR-M3-11b-3** 幅1280で A4 のページが切れる・Tab でのフォーカス移動・TEXT_MUTED のコントラスト（色が ppew-ui なら担当 ui）｜担当 writer-ui｜検証 `cargo test -p ppew-writer`（足したテスト） — 済み（ページは横スクロール。本文の Tab は文字のタブ、F6／Shift+F6 でボタンへ移り、ボタンの上は Tab／Shift+Tab）
- [x] **WR-M3-11b-6** IME の候補窓の位置: `CaretMap::caret` を `bounds_for_range` に配線｜担当 writer-ui｜検証 `cargo test -p ppew-writer`（足したテスト）
- [x] **WR-M3-11b-4a** 下線・取り消し線・上付き/下付き・段落の揃えの資料モデル・操作（`Edit::SetRunEffects`・`SetAlign`、`Editor::run_effects`・`align`）・docx の往復、下線と取り消し線の描画（AC-007）｜担当 writer-engine｜検証 `cargo test -p ppew-wml run_effects`
- [x] **WR-M3-11b-4b** 4a の操作の画面の配線（道具バー・コマンド検索）と置換の ⌘H（macOS の「隠す」との兼ね合いを確かめる）｜担当 writer-ui｜検証 `cargo test -p ppew-writer`（足したテスト）
- [x] **WR-M3-11b-4c** 揃え（中央・右・両端・均等）と上付き/下付きの行の配置への反映（`ParaFormat` に揃えを足し、`pagination/lines.rs` で配置。キャレット位置も合わせる）｜担当 render-engineer（`model::Paragraph::para_format` の1行は許可が要る）｜検証 `cargo test -p ppew-wml --test pagination`
- [x] **WR-M3-11b-5** 見出し一覧の現在位置・「確認して読み込む」が空振り（読み込むか、ボタンを出さない）・最近のファイルの保存｜担当 writer-ui｜検証 `cargo test -p ppew-writer`（足したテスト） — 済み（現在位置は ACCENT の背景。読み込みは未実装なのでボタンを外した。`PPEWWriter/recent.txt`）
- [x] **WR-M3-12** engine にあって画面に無かった操作の配線: ページ番号・総ページ数の挿入（AC-011）、太字・斜体の書式つき検索（AC-012）、脚注の移動（AC-017。同じ段落の中だけ）、スタイル定義の変更（AC-008）、キャレットへの自動スクロール、README｜担当 writer-ui｜検証 `cargo test -p ppew-writer`（足したテスト） — 残り: 段落をまたぐ脚注の移動（engine）、先頭別・奇偶別のヘッダーへの番号の挿入
- [x] **WR-M3-13**（AC-011・017）#303 の残り: 段落をまたぐ脚注の移動（`crates/ppew-wml/src/notes.rs`）、先頭ページ別・奇偶別のヘッダーフッターへの番号の挿入（`src/fields.rs`・`crates/ppew-writer/src/sections_ui.rs`、今回に限り writer-engine に許可）。#303 のマージ後｜担当 writer-engine｜検証 `cargo test -p ppew-wml footnotes`・`--test page_fields`
- 移動: **WR-M3-14** 画面の見た目の作り直し → 1章の最初の UI-2（D-156）
- [ ] **WR-M3-11c** M3 の検証（check.sh・CHECKS）と版（G-11=A）。IME は手動確認待ち（PLAN:95）｜担当 grader → lead｜検証 `bash scripts/check.sh`

#### M4 やり取り
⇉ 並列: writer-engine の列（1a→2a→3a→4a→5a→6a）と writer-ui の列（1b→2b→3b→4b→5b→6b）。ui の各手順は同じ番号の engine が main に入ってから。

- [x] **WR-M4-1a** T01-a 変更履歴を読み、すべて表示／変更後のみの切り替えの元を返す（PLAN:125-127、SPEC:121）｜担当 writer-engine｜検証 `cargo test -p ppew-wml revisions` — 済み（`revisions.rs`。挿入・削除・書式を読み、すべて表示／変更後／変更前。記録・承諾は 2a）
- [x] **WR-M4-1b** T01-a 右の余白の吹き出し（挿入・削除・書式変更）と表示の切り替え（SPEC:100・121・217）｜担当 writer-ui｜検証 `cargo test -p ppew-writer revisions_ui` — 済み（`revisions_ui.rs`・`margin_ui.rs`。右の吹き出し欄と3種の表示の切り替え。ページ本文への取り消し線・下線は配置が表示の種類を受けるのを待つ）
- [x] **WR-M4-2a** T01-b 記録オンで文字の追加・削除・書式の変更を作成者名（設定、初期値「るりあ」）と日時つきで記録、1件ずつ・まとめて承諾／却下、記録中の置換も記録（PLAN:125-127、SPEC:121-122・120）｜担当 writer-engine｜検証 `cargo test -p ppew-wml revisions` — 済み（`revisions.rs`・`save/body.rs`。記録は1段落内の挿入・削除・太字斜体、承諾・却下は1件／全部、記録中の置換も記録。読み込んだ印の承諾・却下は画面だけで保存は Unsupported。段落をまたぐ削除は記録中は断る）
- [x] **WR-M4-2b** T01-b 記録のオンオフ（下の情報欄の表示）・承諾／却下の画面・作成者名の設定（SPEC:102・122・157）｜担当 writer-ui｜検証 `cargo test -p ppew-writer revisions_ui` — 済み（記録のオンオフ・作成者名・承諾／却下・下の情報欄。編集のたびに set_tracking を現在時刻で呼び直す。表示の切替は本文にも効く）
- [x] **WR-M4-3a** T02 コメントの表示・追加・返信・解決・削除を `Edit` に（部品の形は WR-M0-4b の資料で決め、資料に無い所は「不明」として D-xxx）（PLAN:129-131、SPEC:123）｜担当 writer-engine｜検証 `cargo test -p ppew-wml comments` — 済み（`comments.rs`。表示・追加・返信・解決・削除と範囲・本文。保存も済み: `save/comments.rs`。元からあるコメントの本文の変更だけ Unsupported）
- [x] **WR-M4-3b** T02 コメントの吹き出しと一覧の画面（閲覧モードでは表示だけ）（SPEC:100・123・141）｜担当 writer-ui｜検証 `cargo test -p ppew-writer comments_ui` — 済み（`comments_ui.rs`。追加・返信・解決・削除・一覧、閲覧モードは表示だけ）
- [x] **WR-M4-4a** T03 目次の作成と「更新」（見出しとページ番号）・フィールドの更新（PLAN:133-135、SPEC:124）｜担当 writer-engine｜検証 `cargo test -p ppew-wml toc`、`cargo test -p ppew-wml fields` — 済み（`toc.rs`。目次の挿入・更新はスタイル TOCn の通常段落、フィールド更新。フィールド更新の保存は Unsupported）
- [x] **WR-M4-4b** T03 目次の挿入と更新の入口（道具バー・コマンド検索）（SPEC:124）｜担当 writer-ui｜検証 `cargo test -p ppew-writer toc_ui` — 済み（`toc_ui.rs`。コマンド検索から挿入・更新）
- [x] **WR-M4-5a** T04 脚注と文末脚注の追加・入れ替えで番号の振り直し（ページの下への配置は WR-M1-6a）（PLAN:137-139、SPEC:125）｜担当 writer-engine｜検証 `cargo test -p ppew-wml footnotes` — 済み（`notes.rs`。追加・削除・移動、番号は参照順。保存は既存の脚注の追加に footnoteRef と上付きを足した）
- [x] **WR-M4-5b** T04 脚注の挿入と編集の画面（SPEC:125）｜担当 writer-ui｜検証 `cargo test -p ppew-writer footnotes_ui` — 済み（`footnotes_ui.rs`。脚注・文末脚注の挿入と削除。本文の書き換えは ppew-wml に操作が無い）
- [x] **WR-M4-6a** T05 Markdown の書き出し（AC-018 の要素を Markdown に、書けない書式の一覧を返す、.md → 保存 → 開き直しで内容が同じ）（PLAN:141-143、SPEC:127）｜担当 writer-engine｜検証 `cargo test -p ppew-wml markdown_roundtrip` — 済み（`save_text.rs` の `markdown_losses` と記号の逃がし）。**残り: リンク・画像は読み込みで URL を持たない（WR-M2-3 の読み込み側）ので .md の上書きで消える。モデルにリンクを足す手順が要る**
- [x] **WR-M4-6b** T05 .md で保存する前の「Markdown にできない書式は消えます（〇〇）」の確認（SPEC:127・150）｜担当 writer-ui｜検証 `cargo test -p ppew-writer markdown_save` — 済み（`markdown_save.rs`。保存・別名保存で確認、自動保存は未了承の間止める）
- [ ] **WR-M4-6m**（D-052）Markdown の書き出しの mutants（ファイルを書く所）｜担当 grader｜検証 `cargo mutants --jobs 1 -p ppew-wml -f <6a で変えたファイル>`
- [x] **WR-M4-7a** M4 の検証（check.sh・CHECKS）。Word での見え方は手動確認待ち｜担当 grader｜検証 `bash scripts/check.sh` — 照合済み（2026-12-22、CHECKS の Writer 節。AC の合格は意味しない。一部合格が残る）
- [x] **WR-M4-8** 読み込んだ変更履歴の承諾・却下の保存（AC-013）と、記録する書式変更の残り（下線・取り消し線・上付き/下付き・フォント・大きさ・色を rPrChange に、揃えを pPrChange に。AC-014）｜担当 writer-engine｜検証 `cargo test -p ppew-wml revisions` — 済み。残り: 変更履歴のある段落の編集や新しい書式の記録を混ぜた保存は断る。読み込んだ pPrChange で揃え以外も変わったものは却下できない。Word は手動確認待ち
- [ ] **WR-M4-7b** M4 の版（G-11=A）｜担当 lead｜検証 `python3 scripts/project_check.py`

#### M5 保存と仕上げ（MVP）
（済み 15 手順は `docs/archive/ROADMAP-done-2026-12-12.md` へ移した。）
⇉ 並列: writer-engine の列（1a→1b→1c→1d→1e→1f→1g）と writer-ui の列（2a→2b→2c）。1m・2m（grader の mutants）は他にビルドする担当がいない時だけ（RM:210）。

- [x] **WR-M5-1a** T01 文字と書式を変えた段落だけ `document.xml` で書き直す（他の要素は元の XML のまま。WR-M3-1b の Unsupported を外す）（PLAN:147-149、SPEC:128、AC-020(b)）｜担当 writer-engine｜検証 `cargo test -p ppew-wml --test roundtrip`
- [x] **WR-M5-1b** T01 スタイル・番号の定義の変更の保存（`styles.xml`・`numbering.xml`）（SPEC:116）｜担当 writer-engine｜検証 同上
- [x] **WR-M5-1c** T01 表と画像の保存（新しい画像の部品・rels・Content_Types は `save_with_parts_to_vec`＝D-058）（SPEC:117-118）｜担当 writer-engine｜検証 同上
- [x] **WR-M5-1d** T01 セクション・ページ設定・ヘッダーフッターの保存（新しいヘッダーフッターの部品を含む）（SPEC:119）｜担当 writer-engine｜検証 同上
- [x] **WR-M5-1e** T01 変更履歴・コメント・脚注・目次の保存（脚注は部品の追加まで。変更履歴・コメント・目次は元のXMLを保つ・消すなら断る。モデルを作る編集は WR-M4-2a・3a・4a の時に保存も足す）（SPEC:121-125）｜担当 writer-engine｜検証 同上
- [x] **WR-M5-1f**（AC-005）元の zip が無い文書（.doc・.rtf・.txt・.md・新しい文書）から新しい .docx を書く（D-061 の形）（SPEC:113・156、WD-09）｜担当 writer-engine｜検証 `cargo test -p ppew-wml save_new`
- [x] **WR-M5-1g**（AC-005・019）.txt と .md のそのままの保存（.txt は元の文字コードのまま、置き換えて読んだものは断る＝D-065）（SPEC:113・156）｜担当 writer-engine｜検証 `cargo test -p ppew-wml save_text`
- [ ] **WR-M5-1m**（D-052）保存の mutants: 1a〜1g で変えたファイル → missed を writer-engine へ（印の無い missed 0 で済み）｜担当 grader｜検証 `cargo mutants --jobs 1 -p ppew-wml -f <1a〜1g で変えたファイル>`／進み: run 50958887989 の ppew-wml 分は page_display・pagination を除きテストと印を追加。残り: その2つと、マージ後の mutants 実行で確認
- [x] **WR-M5-1n** 変更履歴の見せ方つきの配置 `page_display::layout_body_view(doc, vertical, RevisionView)`（挿入の下線・削除の取り消し線。縦書き・脚注は線なし）。writer-ui は `PageView::new` から呼ぶ（`layout_body` は「変更後」のまま）｜担当 writer-engine
- [x] **WR-M5-1o** `Editor::set_note_text`（脚注本文の書き換え・1歩で戻る・既存脚注も保存）／.md のリンク・画像の行き先を `Run::md_link` に持ち書き戻す（画像は読まない）／変更履歴の記録: 段落をまたぐ削除（段落ごとの取り消し線）・貼り付け（貼った文字を挿入の印）。Enter・段落の結合は印のモデルが無く記録しない｜担当 writer-engine
- [x] **WR-M5-1x** 外部ツールでの確認: 書いた .docx を unzip と XML の整形式の検査で読み返す（python-docx を入れるかは A-4）。Word で修復ダイアログが出ないかは手動確認待ち（SPEC:128、CLAUDE.md 8章「外部ツールでも確かめる」）｜担当 grader
- [x] **WR-M5-2a** T02 自動保存（2秒）・控え（最新10個・30日）・一時ファイルに書いて差し替え（ppew-ui の `files`＝D-059・D-067。.doc・.rtf は上書きせず自動保存を止める）（PLAN:151-154、SPEC:129・157）｜担当 writer-ui｜検証 `cargo test -p ppew-writer autosave_atomic`
- [x] **WR-M5-2b** T02 外での変更を3秒以内に知らせ、選ぶまで自動保存を止める（読み直す／このまま上書き／別名で保存＝D-075、WD-15）。開く・読み直す・閉じる前の確認（D-071・D-073）。.doc・.rtf・.txt の「.docx で別名保存」の問い（WR-M2-2d）（SPEC:133・113）｜担当 writer-ui｜検証 `cargo test -p ppew-writer external_change`
- [x] **WR-M5-2c** T02 既定アプリ（.docx・.docm・.doc・.rtf・.md）で開く受け口と、登録の手順を `crates/ppew-writer/README.md` に（実行は人間）（PLAN:153、SPEC:133、WD-10）｜担当 writer-ui｜検証 `cargo test -p ppew-writer open_files`
- [x] **WR-M5-2d** `scripts/bundle-macos.sh` を Writer にも対応（ダブルクリックで開くための .app。前例 SH-M5-3d）（PLAN:151-153、SPEC:133）｜担当 lead — 済み（`bundle-macos.sh writer`・`crates/ppew-writer/bundle/macos/Info.plist`）
- [ ] **WR-M5-2m**（D-052）保存の mutants: `crates/ppew-writer/src/autosave.rs`（ppew-ui の files を変えたらそれも、`--test-package ppew-ui,ppew-slides,ppew-sheets,ppew-writer`）｜担当 grader｜検証 `cargo mutants --jobs 1 -f crates/ppew-writer/src/autosave.rs`
- [ ] **WR-M5-3a** T03 計測: 30pages.docx の開く時間（5回の中央値）・入力から画面反映（95パーセンタイル）・全ページ表示のメモリ（WD-11: POC-003 も AC-029 の 95 パーセンタイルに寄せる）（PLAN:156-158、SPEC:109・137-138）｜担当 perf｜検証 `cargo run -p ppew-writer --release --bin writer-bench-open -- tests/fixtures/30pages.docx`　※engine 側の土台は済み: `ppew_wml::bench::{open_to_first_page, median_open}`（開く〜1ページ目の描画命令）。bin `writer-bench-open` は済み（WR-ui5）。計測手順は PROGRESS の WR-ui5 の行
- [ ] **WR-M5-3b** T03 3a で基準を超えた所を直す（大きければ a/b/c に分けて書き足す）｜担当 perf（持ち場は依頼で指定）
- [ ] **WR-M5-4a** T04-a 危ないファイルの監査（AC-026〜028、保存の壊れ方）。2026-12-22 の追加分: 画像の描画（#302）の復号に画素数の上限があるかも見る｜担当 security（読むだけ）
- [ ] **WR-M5-4b** T04-a 画面の監査（AC-031・033・SPEC 9章）｜担当 ui-review（読むだけ）
- [ ] **WR-M5-4c** T04-a `/preflight` 前の最終確認｜担当 release（読むだけ）
- [ ] **WR-M5-4d** T04-a 4a〜4c の指摘を持ち場の担当へ振って直す（指摘ごとに a/b/c で書き足す。保存・読み込みを直したら mutants）｜担当 指摘の場所の持ち場
  - [x] **WR-M5-4d-1** 内容が黙って消える・開けないファイルになる3件: 書き戻せない要素のある .md は上書きしない／書けない子のあるランの書き直しは断る（段落のブックマークは写す）／XML に書けない制御文字を除く｜担当 writer-engine
  - [x] **WR-M5-4d-2** 別名保存が .doc・.rtf の元や、置換・読み捨てのある .txt・.md を上書きする（`ppew-writer/src/autosave.rs`。控えの失敗を無視・置換ありは控えなし）｜担当 writer-ui
  - [x] **WR-M5-4d-3** .rtf・.doc のブロック数の上限を読みながら数える（`rtf.rs`・`legacy.rs`。.doc の office_oxide が開く時点の確保は入力の大きさでしか抑えられない）｜担当 writer-engine
  - [x] **WR-M5-4d-4** 二乗の処理（`docx/document.rs`・`docx/mod.rs`・`docx/comments.rs`）｜担当 writer-engine
  - [x] **WR-M5-4d-5** 要素数の上限が部品ごと（`docx/document.rs` の `XmlLimits`）。文書全体で要素＋属性 400万に｜担当 writer-engine
  - [x] **WR-M5-4d-6** 読み込みが画面スレッドで、panic を捕まえるのは .doc だけ（`ppew-writer/src/main.rs`）｜担当 writer-ui
  - [x] **WR-M5-4d-7a** `numbering.rs` の start の桁あふれと、英字・ローマ数字の巨大な文字列（32767 まで）｜担当 writer-engine
  - [x] **WR-M5-4d-7b** `.markdown` の保存の確認漏れ（`ppew-writer/src/markdown_save.rs` の `is_md`。`Format::from_extension` を使う）｜担当 writer-ui
  - [x] **WR-M5-4d-7c** `docx` の hanging の桁あふれ、vbaProject の判定が名前だけ（`docx/mod.rs`）｜担当 writer-engine
  - [x] **WR-M5-4d-8** 段落をつなぐと2つ目の記号・図・ブックマークが黙って消える／書式を1つ目のランから取り違える: 移したランは元の段落を引き、なくなる段落に書けない中身があれば保存を断る（`edit.rs`・`save/body.rs`）｜担当 writer-engine
  - [x] **WR-M5-4d-9** 4d-8 の残り: つなぐと2つ目の段落の節の区切り（sectPr）と画面の画像が消える／複数段落の貼り付けで後ろへ回った文字が元の書式を引かない／空段落をつないで打った文字が保存されない（`edit.rs`・`clipboard.rs`・`revisions.rs`・`save/body.rs`）｜担当 writer-engine
  - [x] **WR-M5-4d-10** 段落の末尾の挿入画像が分割・削除・貼り付けで消える／分けた・貼った段落の節の区切りが前半に残る／画像が両方の段落に複製される（`edit.rs`・`clipboard.rs`・`revisions.rs`・`image_edit.rs`）｜担当 writer-engine
  - [x] **WR-M5-4d-11** 4d-10 の残り: 挿入画像の直後の1文字の削除で画像も消える（置換・切り取りも同じ原因）／先頭の画像・脚注参照のランに文字が入り分けると複製される／`w:lvlText` が無制限（`edit.rs`・`revisions.rs`・`clipboard.rs`・`find_replace.rs`・`numbering.rs`）｜担当 writer-engine
  - [x] **WR-M5-4d-12** ins・del・fldSimple の深い入れ子で中の文字を段ごとに写す（8段を超えたら断る。`docx/xml.rs`）、保存の `save/raw.rs` の属性の重複検査（二乗）を外す｜担当 writer-engine
- [ ] **WR-M5-5** T04-b AC-001〜033 の判定（grader が check.sh を回して PROGRESS・CHECKS に記録）、`docs/WORD_PARITY.md`（SPEC:48）、`/preflight`、MVP の版（G-11=A で真ん中の番号。判定の前に advisor）（PLAN:160-163、SPEC:61）｜担当 grader → lead｜検証 `bash scripts/check.sh`
- [x] **WR-M5-6** 表のセルの中の検索と置換（画面の移動と強調まで）｜担当 writer-engine・writer-ui｜検証 `cargo test -p ppew-wml find_and_replace_reach_cells`
- [x] **WR-M5-7** PNG の書き出し（ページごと、D-166）｜担当 writer-ui｜検証 `cargo test -p ppew-writer png_export`

（細かくした元: docs/writer/STEPS.md。旧 ID との対応・WD-01〜16 の決め所もそこ。D-096）

### PDF（pdf/PLAN.md）

#### M0 準備
（済み 26 手順は `docs/archive/ROADMAP-done-2026-12-12.md` へ移した。）
⇉ 並列: PD-M0-4a〜4d（lead＋Explore、ビルドなし）と PD-M0-2b（spec-analyst、ビルドなし）は同時に。PD-M0-5a〜5c は 4e の後。


#### M1 PoC
（済み 6 手順は `docs/archive/ROADMAP-done-2026-12-12.md` へ移した。）
⇉ 並列: pdf-engine の列（1a🛑→1b→1c→1d→1e→2a🛑→2b→3a→4🛑→5a→5b→6→7a→7b→7c）と pdf-ocr の列（8a→9）を最初から同時に。pdf-ui（2c→2d）は 2b の後に pdf-ocr と入れ替えで（ビルドする担当は2人まで）。grader の mutants（1h・3c・5d）の間はほかにビルドしない。

外部入力の読み込み（パーサ）は hayro（表示）と lopdf（書き込み・追記保存）の**2つ**が同じバイト列を解釈する（SPEC:190-191）。両方に上限・`Result`・panic の受け止め・fuzz の入口を付ける（SPEC:137, 170、CLAUDE.md 0章）。

- [x] 🛑 **PD-M1-1a**（D-114） T01-0 上限の置き場所（ppew-pdfcore の `load/limits`。C-5）と数字（入力ファイルの大きさ・ストリーム1つと合計の展開後の大きさ・展開率・入れ子の深さ・オブジェクト数・ページ数・画像1枚の画素数）を D-007 の前例で仮決め。メモリ 500MB（SPEC:137, 170）を超えない数字にする｜担当 lead（調べ物は Explore）｜検証 DECISIONS に D-xxx
- [x] **PD-M1-1b** T01-a hayro で上限つきに解釈する入口（すべて `Result`、hayro の中の panic を受け止めて「このファイルは開けません」に）。上限は 1a の型1つにまとめ、hayro と lopdf の両方の経路で同じ値を使う（SPEC:137, 170、PLAN:31-35）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore load_security`
- [x] **PD-M1-1c** T01-b 壊れた PDF の種類の表を作る（SPEC:137 に挙がる「壊れた PDF・不正な相互参照表・巨大な画像や圧縮爆弾・深い入れ子」を含めて20種。残りの種類は担当が一覧にし、1g で security-auditor が確かめる）。見本はテストの中で作るか `tests/fixtures/` に自作（RM:595-596）。上限ごとに「ちょうど」と「1つ超え」の両方（RM:597）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore load_security`
- [x] **PD-M1-1d** T01-c lopdf の読み込みも同じ上限で包む（lopdf が上限を持たないなら、読む前に入力の大きさで断る・読み込みを panic から受け止める・展開の量を数えるなど、4b の資料で確かめた方法で）。1c の20種を lopdf の経路でも回す（SPEC:191, 170）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore load_security`
- [x] 🛑 **PD-M1-1e**（D-116: 案 A） fuzz の入口の置き場所を仮決め（案 A: `crates/ppew-core/fuzz/` に入口を足す＝io の持ち場。SH-M5-5s2f の前例（RM:382）。案 B: `crates/ppew-pdfcore/fuzz/` を作る＝pdf-engine の持ち場）し、入口 `open_pdf_hayro`・`open_pdf_lopdf`（名前は案）を作る。種は 1c の再現ファイル（AC-025「fuzz テストを含む」SPEC:137）｜担当 lead → io（A）か pdf-engine（B）｜検証 `cargo +nightly fuzz build`（nightly が無ければ入れる。CLAUDE.md 8章「環境の知見」の fuzz の行）
- [x] **PD-M1-1f** fuzz を回して PROGRESS に記録（`cargo +nightly fuzz run <入口> -- -max_total_time=600 -jobs=1 -rss_limit_mb=500`。SH-M5-5s9 の前例 RM:402）。落ちたら再現ファイルを残し pdf-engine へ｜担当 grader｜検証 PROGRESS に回数・時間・落ちた数
- [x] **PD-M1-1g** security-auditor: 1b〜1d の読み込みの監査（上限の抜け・panic の経路・`unwrap`・ログに資料の文字列を出していないか）。指摘は pdf-engine へ（AC-025、SPEC:170）｜担当 security → pdf-engine｜検証 指摘の一覧（高・中は手順を足す）（高6・中3・低2。D-119）
- [x] **PD-M1-1i**（監査 H1〜H4）hayro と同じ読み方に直す: 画像の `/W` `/H` を優先（両方あれば大きい方）、`/F` `/DP` は型が合うときだけ（CCITT の Columns は hayro 側でも数える）、ASCII85・Hex の失敗は上界で数えるか断る、ページの内容の合計は hayro の `pdf.pages()` の読み方でも測る｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore load_security`
- [x] **PD-M1-1j**（監査 H5・M1）オブジェクトストリームの展開の累計 48 MiB と全ページの内容の合計 192 MiB の上限（ちょうど／1つ超え）。非圧縮の巨大な配列（入力の上限いっぱい）で `open_lopdf` の RSS を測る `#[ignore]` のテスト（500MB 超なら報告）｜担当 pdf-engine｜検証 同上
- [x] **PD-M1-1k**（監査 M2・M3・L1）従来の xref 表の行を数える、隠れたストリームの LZW の EarlyChange（`/DP`・配列）と途中の Predictor を見逃さない、同じ葉・巨大な共有 `/Contents` の繰り返しを有界にする｜担当 pdf-engine｜検証 同上
- [x] **PD-M1-1l**（監査 H6 の下見分）JPX の見出し（SIZ・ihdr）の画素数を下見で上限に当てる。インライン画像は 2b の描画前の検査で｜担当 pdf-engine｜検証 同上
- [x] **PD-M1-1n**（上限だけでは足りないと分かり D-120 へ。下書き #78）（D-119 追記）lopdf・hayro に渡す前に値の数を多めに数えて断る下見（ストリームの本体は最初の `endstream` と直接の `/Length` の短い方だけ飛ばす。展開したオブジェクトストリームは解析の前に数える）。テスト `value_count_bounds_lopdf`（数えた数 ≥ lopdf の値の数）。形ごと（整数の配列・名前のキー・空の辞書・参照・巨大な文字列）の RSS を測って上限を決める。生成した大きめの普通の文書の値の数と余裕を確かめる。開く途中と表示中に同時に残る物の合計を書く｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore load_security`
- [x] **PD-M1-1o**（D-120）開く・表示する経路から lopdf の全部読みを外す（下見は hayro と生のバイトで）。`open_lopdf` は保存用に残し値の数の上限で断る（#78 の直しを使う）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore load_security`
- [x] **PD-M1-1m**（2026-12-12 完了: hayro 555,165 回・最大 rss 69MB、lopdf 971,750 回・最大 rss 57MB、各 601 秒で落ち 0。D-119 の別プロセスの条件に当たらない。lim は約 100KB 止まり＝PROGRESS 参照）1o の後に open_pdf_hayro・open_pdf_lopdf を本番の上限のまま `-max_len=1048576` で各600秒もう一度回し（open_pdf_lopdf は保存時の読み込みの試験）、D-119 の別プロセスの条件を判定する｜担当 grader → lead｜検証 PROGRESS に結果
- [x] **PD-M1-1h**（D-052）1b〜1d の読み込みの mutants（`-f crates/ppew-pdfcore/src/load/...` に絞る）→ missed を pdf-engine へ｜担当 grader｜検証 印の無い missed 0件
- [x] 🛑 **PD-M1-2a**（D-117: 案 B） T01-d 描画の流し方の棚卸し: hayro-interpret の描画先の呼び出し（4b の資料）と ppew-core の `DisplayItem`（display_list/mod.rs:85-120）を対照表にし、足りない物（ソフトマスク・シェーディング・合成モードなど）を数える。結論の案は A: DisplayItem に足す（共用 crate の公開 API の追加。RM:580 の「足すだけ」で、Slides・Sheets・Writer の SPEC と食い違わないことを確かめる）、B: hayro の画像化をページの画像としてキャッシュし、注釈など PPEW が描く物だけ描画命令にする。AC-003（低解像度で先に出す、SPEC:115）と合わせて決める（SPEC:190、PLAN:34）（B-1）｜担当 lead（調べ物は Explore）｜検証 DECISIONS に D-xxx
- [x] **PD-M1-2b** T01-e 2a の形で1ページを描く関数（ページ番号を指定して描ける＝1ページ目を最優先にできる形。描画の前に検査だけの Device で画像の実寸を上限に当てる＝D-119。`guard` で包む）（PLAN:34, AC-001）｜担当 pdf-engine（DisplayItem を足すなら先に lead／render）｜検証 `cargo test -p ppew-pdfcore render_page`（案）
- [x] **PD-M1-2c** T01-f ppew-pdf でファイルを開いて1ページ目を表示（`crates/ppew-pdf/src/page_view/`。PLAN:33）。開けないファイルは「このファイルは開けません」（SPEC:137）。panic のフックは場所だけを出す（監査 L2）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf page_view`（案）、`cargo run -p ppew-pdf`（目視）（2026-12-20 コードで確認: `page_view/mod.rs:24,57-64`、panic のフックは `main.rs` の main → `ppew-ui/src/crash.rs:15`。目視は手動確認待ち）
- [x] **PD-M1-2d** T01-g 開く時間の計測 bin `pdf-bench-open`（開く〜1ページ目まで、5回の中央値。C-3・C-15、SPEC:113）｜担当 pdf-ui｜検証 `cargo run -p ppew-pdf --release --bin pdf-bench-open -- ~/ppew-fixtures/pdf/100pages.pdf`（見本が無ければ 2e の自作で）
- [x] **PD-M1-2e** 自作の見本（G-14。100ページの PDF・文字の PDF・日本語・英語・部分化フォント・注釈・フォーム・署名付き）を作る手段を用意する（ppew-core の PDF 書き出し `render_pdf`（crates/ppew-core/src/pdf/mod.rs:103）・reportlab・soffice での変換など。Slides の `scripts/make_fixtures.py` と同じやり方）。人の資料は入れない｜担当 pdf-engine（scripts/ に置くなら lead）｜検証 `cargo test -p ppew-pdfcore fixtures`（案）
- [x] **PD-M1-3a** T02-a（`save::append_annotation`、編集用の読み込み `load::open_for_edit`。6000ページ・40MB・値360万で RSS 153MB・release 1.1秒） 注釈を1つ足して追記保存（D-120: 文書全体を lopdf に読まずに足せるかを先に使う。大きな文書で注釈を付けて保存するまでの RSS が 500MB 以下かのテストを入れる）。先頭のバイト列が元と同じテスト（AC-019(b)、PLAN:37-41）。保存はバイト列を返すだけ（ファイルに書くのは pdf-ui が ppew-ui::files で。D-059）｜担当 pdf-engine｜検証 `PPEW_FIXTURES=~/ppew-fixtures/pdf cargo test -p ppew-pdfcore incremental_save`（見本が無くても自作の見本で回る形に。RM:594-596）
- [x] **PD-M1-3b** T02-b 外部ツールで確かめる: 追記保存した PDF を `pdfinfo`・`pdftoppm`・`pdftotext` が読めるか。`qpdf --check` はこの Mac に無い（2026-12-01 確認）ので、入れるかは lead が決める（CLAUDE.md 8章「外部ツールでも確かめる」）｜担当 grader｜検証 PROGRESS に結果
- [x] **PD-M1-3c**（D-052）3a の保存の mutants｜担当 grader → pdf-engine｜検証 印の無い missed 0件
- [x] 🛑 **PD-M1-4**（D-124: るりあが新世代の RC 固定を選択） T03-0 電子署名の crate（TBD-001）を G-30 の既定の答え（G-13 の (1)）で確定（0-4e の仮決めを PoC で使って確かめる）（SPEC:272、RM:588）｜担当 lead｜検証 DECISIONS に D-xxx
- [x] 🛑 **PD-M1-4b** テスト用の証明書の作り方を仮決め（既定の案: テストの中で毎回作り、コミットしない。B-5、C-13）｜担当 lead｜検証 DECISIONS に D-xxx、`python3 scripts/compliance.py`
- [x] **PD-M1-5a** T03-a 自作の証明書（.p12 を読む形）で署名欄を作って署名（追記保存で。証明書のパスワードは使い終わったら消す SPEC:173）（AC-010、PLAN:43-47）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore signature`
- [x] **PD-M1-5b** T03-b 既存の署名の検証: 署名ごとに「有効 / 署名後に変更あり / 確認できない」と署名者・日時を返す。署名の中身（CMS・証明書）も外部入力として上限つきで読む（AC-011、SPEC:123, 170）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore signature`
- [x] **PD-M1-5c** T03-c 外部ツールで確かめる: 5a で署名した PDF と、5a の後に 3a で注釈を足した PDF を `pdfsig`（この Mac にある）で検証し、署名が有効のままか（POC-002 の自動で確かめられる部分。Acrobat での確認は手動確認待ち、SPEC:72）｜担当 grader｜検証 PROGRESS に結果
- [x] **PD-M1-5d**（印なし 0、印11。2026-12-13）（D-052）5a・5b の mutants（署名の作成と検証）｜担当 grader → pdf-engine｜検証 印の無い missed 0件
- [x] **PD-M1-6** T04-a 文字の並びから段落を推定する。判定できない所は1行単位にする印（SPEC:149）（POC-003、PLAN:49-53）｜担当 pdf-engine｜検証 `PPEW_FIXTURES=~/ppew-fixtures/pdf cargo test -p ppew-pdfcore text_edit_poc`
- [x] **PD-M1-7a** T04-b 既存の PDF に部分化したフォントを書き込む土台（1つだけ作る。文字の編集 AC-017・OCR の文字の層 AC-018・フォームの見た目 AC-008 で共用。CLAUDE.md 2章「同じ操作を別々に実装しない」）。krilla は新しい文書を作る道具（docs/vendor/krilla/API-NOTES.md:3）なので、部分化（SPEC:192「krilla の部分化（subsetter）」）を使って lopdf で書き込む方法を 4b と krilla の資料で確かめる。共用 crate の公開 API を足す必要があれば止めて報告｜担当 pdf-engine（parley・krilla は render と相談）｜検証 `cargo test -p ppew-pdfcore font_embed`（案）
- [x] **PD-M1-7b** T04-c 段落内で文字を足して流し込み直す（文字の配置は ppew-core の parley。下書き:39）（POC-003、AC-016）｜担当 pdf-engine｜検証 `PPEW_FIXTURES=~/ppew-fixtures/pdf cargo test -p ppew-pdfcore text_edit_poc`
- [x] **PD-M1-7c** T04-d 部分化フォントに無い文字は同じ系統のフォント、無ければ同梱の Noto Sans JP（D-006）で 7a を使って入れ、そのことを返す（AC-017、SPEC:129）｜担当 pdf-engine｜検証 同上
- [x] **PD-M1-8a**（PR #59） T05-a Mac の Vision で認識し、文字と枠（ページ上の位置）を返す（ppew-ocr は認識だけ。言語は日本語・英語）（AC-018、PLAN:55-59、SPEC:130）｜担当 pdf-ocr｜検証 `cargo test -p ppew-ocr ocr_japanese`
- [x] **PD-M1-8b** T05-b 8a の結果を見えない文字の層としてページに足す（7a の土台を使う。見た目は変わらない）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore text_layer`（案）
- [x] **PD-M1-8c** T05-c 文字の層を足した PDF で目的の語が見つかる（`pdftotext` と、M2 の検索ができたら ppew-pdfcore の検索でも）。1ページの時間を測る（POC-004、SPEC:74）｜担当 grader｜検証 PROGRESS に結果
- [x] **PD-M1-9**（PR #61。日本語の精度は手動確認待ち） T05-d Windows.Media.Ocr（`windows` クレート）。この Mac では cross の `cargo check` まで、精度は手動確認待ち（G-30、RM:588）｜担当 pdf-ocr｜検証 `cargo check --target x86_64-pc-windows-gnu -p ppew-ocr`
- [x] **PD-M1-10a** T06-a POC-001〜004 の結果を PROGRESS に（自作の見本なら「仮」、見本待ちは「手動確認待ち」）（PLAN:61-64）｜担当 grader｜検証 PROGRESS に4行
- [x] **PD-M1-10b**（PR #119・#121・#122。署名と font_embed の mutants 印なし 0） T06-b security-auditor: 署名の検証（5b）と OCR の層（8b）の読み込みの監査（1g の続き）｜担当 security → 担当｜検証 指摘の一覧
- [x] 🛑 **PD-M1-10c**（D-127、1.6.5） T06-c PoC の判定（仮の判定でもよい）。不合格なら PoC の不合格の既定の答え（RM:582-583）と G-30 で進む（PDFium は B-4）。M1 の版（G-11=A）｜担当 lead（アドバイザーに確認、RM:35）｜検証 `bash scripts/check.sh`

#### M2 読む
⇉ 並列: pdf-ui の列（0→1→2→3→4c→6→7c→8）と pdf-engine の列（4a→4b→5a→5b→7a）を同時に。PD-M2-0 は ui-engineer（ppew-ui）なので pdf-ui の 1 の前に1人で。5d・7d（mutants）の間はほかにビルドしない。

- [x] **PD-M2-0**（D-041）PDF で要る共通の画面部品を ppew-ui に寄せる: リンクを開く前の確認（crates/ppew-slides/src/link.rs の `confirm_open`・`openable`）を ppew-ui に移し Slides はそれを使う（振る舞いは変えない）。ほかに要る物（ページ一覧・サムネイルなど）は2つ目のアプリが要るときに（D-041）｜担当 ui｜検証 `bash scripts/check.sh`
- [x] **PD-M2-1** T01 編集画面の骨組み（道具バー＝注釈・フォーム・署名・ページ・文字・OCR・閲覧と「⌘K 機能を検索」、ページ一覧としおりの切り替え、中央、右パネル、幅1280未満で左右を畳む、起動画面＝最近のファイル・「開く」「結合」、ダーク、ページは PDF の色のまま）（AC-029、SPEC:98-107, 141, 209-219、PLAN:69-72）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf ui_layout`
- [x] **PD-M2-2** T02-a 低解像度で先に出して描き直す、ページのキャッシュ（メモリ 500MB を超えない量で。AC-028）（AC-003、SPEC:115、PLAN:74-77）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf render_cache`
- [x] **PD-M2-3** T02-b 単ページ・連続・見開き、ズーム 10〜800%（AC-003、SPEC:104, 115）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf view_mode`（と render_cache・viewer）
- [x] **PD-M2-4a** T03-a ページの文字を取り出して全文検索（日本語・英語・大文字小文字の区別を選べる、当たりの位置を返す）（AC-004、SPEC:116）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore search` mutants 済み（PD-M2-4d）。
- [x] **PD-M2-4b** T03-b しおり（目次）を読む（上限つき。外部入力）とページ番号への移動先（AC-005、SPEC:117）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore outline` mutants 済み（PD-M2-4d）。
- [x] **PD-M2-4c** T03-c 検索の画面（一覧・順に移動・強調）、しおりとページ一覧のクリック・ページ番号の入力での移動（AC-004・005）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf -- search_ui navigation`（案）
- [x] **PD-M2-5a** T04-a 開くパスワード付き PDF を開く（hayro・lopdf の暗号化の対応は 4b の資料で確かめる。足りなければ止めて報告）。間違いは区別できる `Err` で返す。パスワードは保存しない・使い終わったら消す（AC-006、SPEC:118, 173、PLAN:83-85）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore encrypted`
- [x] **PD-M2-5b** T04-b 権限（編集の制限）を読み（D-120: lopdf の全部読みに頼らず /Encrypt の辞書を読む）、編集の前に権限パスワードを求める状態を返す（SPEC:148）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore encrypted`
- [x] **PD-M2-5c** T04-c パスワード入力のダイアログ（「パスワードが違います」、SPEC:118）と権限の通知（「この PDF は編集が制限されています。権限のパスワードを入力してください」、SPEC:148）。パスワードをログに出さない（SPEC:161）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf password_dialog`（案）
- [x] **PD-M2-5d**（2026-12-14 テスト追加）（D-052）5a・5b の暗号化の読み込みの mutants｜担当 grader → pdf-engine｜検証 印の無い missed 0件
- [x] **PD-M2-6**（2026-12-14） T05 閲覧モード（⌘⇧R / Ctrl+Shift+R・道具バー・コマンド検索、100ms 以内、道具バーと右パネルを隠す、変更と自動保存を止める、同じ操作で戻る。開いた直後は編集モード）（AC-024、SPEC:136, 221、PLAN:87-90）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf reader_mode`
- [x] **PD-M2-7a** T06-a リンク・アクション（URL を開く・他のファイルを開く・送信）・添付ファイルの一覧を読む（上限つき。JavaScript は読んでも実行の仕組みを持たない。通信しない）（AC-026・027、SPEC:138-139, 171-172、PLAN:92-94）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore -- actions attachments`
- [x] **PD-M2-7b** T06-b 添付ファイルの中身を取り出してバイト列で返す（保存は画面側。直接は開かない）（AC-027）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore attachments`
- [x] **PD-M2-7c** T06-c 画面: リンク・アクションは確認ダイアログの後だけ（PD-M2-0 の部品。送信は実行しない＝C-8）、添付ファイルの一覧と保存（開くボタンは作らない）（AC-026・027）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf -- link_confirm attachments_ui`（案）
- [x] **PD-M2-7d**（2026-12-14 印なし 0）（D-052）7a・7b の読み込みの mutants｜担当 grader → pdf-engine｜検証 印の無い missed 0件
- [x] **PD-M2-8** T07 Windows 対応（cross の `cargo check` まで。Windows での計測 AC-002 は手動確認待ち）（PLAN:96-98、C-10）｜担当 pdf-ui｜検証 `cargo check --target x86_64-pc-windows-gnu -p ppew-pdf`
- [x] **PD-M2-9a** M2 の検証: check.sh、CHECKS の PDF 表の状態、外部ツール（`pdftotext` で検索の当たりの数を比べる）｜担当 grader｜検証 `bash scripts/check.sh`
- [x] **PD-M2-9b** ui-reviewer: 編集画面・閲覧モード・ダイアログの配置・ダーク・状態の抜け（SPEC:207-223）｜担当 ui-review → pdf-ui｜検証 指摘の一覧
- [x] **PD-M2-9c** security-auditor: 暗号化（パスワードの扱い・ログ）・リンク・アクション・添付（確認なしの通信 0件 AC-026）｜担当 security → 担当｜検証 指摘の一覧
- [x] **PD-M2-9d**（短い実行まで。入口 pdf_m2_read・pdf_m2_search を足して60秒ずつ、落ちた数0。長い実行は CI で） fuzz に M2 で足した読み込み（しおり・アクション・添付・暗号化）が入口から届くか確かめ、届かなければ入口を足して回す（1e・1f と同じ）｜担当 grader（入口を足すのは 1e の持ち主）｜検証 PROGRESS に回数・落ちた数
- [x] **PD-M2-9e**（1.6.6） M2 の版（G-11=A）｜担当 lead｜検証 `bash scripts/check.sh`

#### M3 書き込む
⇉ 並列: PD-M3-1b の後、pdf-engine の列（2a→2b→2c→2d→3a→3b→3c）と pdf-ui の列（2e→2f→3d→4a→4b）を同時に（ui は engine の対応する手順の後）。mutants（2g・3e）の間はほかにビルドしない。

- [x] **PD-M3-1a** T01-a 文書モデルの型（注釈・フォームの欄・署名・ページ。追記保存のためにオブジェクト番号への対応を持つ）（SPEC:281-291 の用語、下書き:60, 79）。持ち主は B-3 の決めに従う｜担当 pdf-engine（B-3 でリードなら lead）｜検証 `cargo test -p ppew-pdfcore model`（案）
- [x] **PD-M3-1b** T01-b 編集の操作と逆操作、元に戻す200回、変更箇所を保存に伝える（AC-023、SPEC:135、PLAN:103-105、下書き:79）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore edit_undo`
- [x] **PD-M3-2a** T02-a 注釈: マーカー・下線・取り消し線を PDF 標準の注釈として追記保存（Acrobat とブラウザで見えるのに要る物は 4c の資料で確かめる）（AC-007、SPEC:119、PLAN:107-109）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore annotations`
- [x] **PD-M3-2b** T02-b 注釈: 手書き・付箋メモ・文字（文字は 7a のフォントの土台を使う）｜担当 pdf-engine｜検証 同上
- [x] **PD-M3-2c** T02-c 注釈: 図形（四角・丸・線・矢印）・スタンプ｜担当 pdf-engine｜検証 同上
- [x] **PD-M3-2d** T02-d 色・太さ・透明度の変更、移動・削除を編集の操作に（元に戻せる）（AC-007、AC-023）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore -- annotations edit_undo`
- [x] **PD-M3-2e** T02-e 画面: 注釈の道具と作成中の描画（入力から反映まで 16ms の形で。AC-030）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf annotate_ui`（案）
- [x] **PD-M3-2f** T02-f 画面: 注釈の選択・移動・削除と右パネル（色・太さ・透明度）（AC-007、SPEC:105）｜担当 pdf-ui｜検証 同上
- [x] **PD-M3-2g**（D-052）2a〜2d の保存の mutants｜担当 grader → pdf-engine｜検証 印の無い missed 0件｜根拠: mutants run 49263249492（save/mod.rs・edit.rs・model.rs）で印なし missed 2件まで減り、PR #161 で直した（475:27 はテストで固定、601:52 は equivalent＝docs/MUTANTS.md）。再実行はまだ（「ほぼ0」、再確認は次の定期実行）
- [x] **PD-M3-2h** 外部ツールで確かめる: 注釈を付けて保存した PDF を `pdftoppm` で画像にして注釈が見えるか（自動で見られる範囲。Acrobat とブラウザは手動確認待ち、PLAN:109）｜担当 grader｜検証 PROGRESS に結果｜根拠: main の macos（ci.yml:105 で poppler を入れる）で annotations.rs の *_appears_in_pdftoppm_image 系が合格（run 49263230169 ほか success）。
- [x] **PD-M3-3a** T03-a AcroForm を読む（文字・チェック・ラジオ・リスト・プルダウン、計算・検証つきの欄の印、XFA の判定）。上限つき（AC-008・009、SPEC:120-121、PLAN:111-113）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore acroform`
- [x] **PD-M3-3b** T03-b 記入と追記保存（欄の見た目の作り直しは 7a のフォントの土台を使う）（AC-008）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore acroform`
- [x] **PD-M3-3c** T03-c JavaScript を一度も実行しないことのテスト（計算・検証・開いたときの動作つきの見本で、値が保存済みのまま）（AC-009）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore no_javascript`
- [x] **PD-M3-3d** T03-d 画面: 欄への記入、Tab で次の欄、計算つきの欄に「この PDF の計算や検証は動きません」、XFA に「この形式のフォームにはまだ記入できません」（AC-008・009、SPEC:121, 151）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf form_ui`（案）
- [x] **PD-M3-3e**（D-052）3a・3b の読み込み・保存の mutants｜担当 grader → pdf-engine｜検証 印の無い missed 0件（mutants run 49269461542 で missed 146 → 49276930738 で 3 → PR #169 で固定。equivalent の印は 0 件。再確認は次の定期実行）
- [x] **PD-M3-4a** T04-a 右パネルは選んだ物の設定だけ（注釈の色と太さ・フォーム・署名の情報・文字の書式）（AC-022、SPEC:105, 134）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf inspector`
- [x] **PD-M3-4b** T04-b コマンド検索（ppew-ui の command_palette を使う。道具バーと右パネルの全機能、上位3件以内、Enter で実行）（AC-022、PLAN:115-117）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf command_palette`
- [x] **PD-M3-5a** M3 の検証: check.sh・CHECKS｜担当 grader｜検証 `bash scripts/check.sh`
- [x] **PD-M3-5b** ui-reviewer: 注釈・フォーム・右パネル・コマンド検索・キーボードだけでの操作（SPEC:177）｜担当 ui-review → pdf-ui｜検証 指摘の一覧（指摘の高・中を修正、低は HANDOFF-LISTS）
- [x] **PD-M3-5c**（1.6.7） M3 の版（G-11=A）｜担当 lead｜検証 `bash scripts/check.sh`

#### M4 署名・ページ・文字・OCR
⇉ 並列: pdf-ui の列（1a→1b→2b→2c→3c→3d→4b→5a）と pdf-engine の列（2a→3a→3b→4a）を同時に。pdf-ocr（5b）は engine が空いた時に。mutants（3e）の間はほかにビルドしない。

- [x] **PD-M4-1a** T01-a 証明書（.p12 / .pfx）の選択とパスワード入力。パスワードは保存しない、「OS のキーチェーンに保存する」を選んだときだけ保存（0-4e の crate）。証明書はファイルの場所だけ設定に残す（AC-012、SPEC:124, 159、PLAN:122-125）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf signature_ui`（決まりだけ。画面は 1b で作った）
- [x] **PD-M4-1b** T01-b 署名の見た目（名前・日付・画像）と、署名欄か任意の場所への署名（M1-5a の関数を使う）（AC-010、SPEC:122）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf sign_ui`（2026-12-14 済み: 画面＝コマンド検索の「署名する」→証明書・パスワード・名前・画像・キーチェーン→署名の場所（ドラッグ、署名欄のクリックの当たり判定は実装済み）→追記保存＋控え。**できなかった部分**: 既存の署名欄の列挙（pdfcore に API が無く、署名欄のクリックは未接続）、理由・場所（SignRequest に欄が無い）、ドラッグ中の枠の表示、最近の証明書の設定ファイルへの保存（メモリのみ）、署名の画像は左40%に重ねる簡易版、日本語の名前は Helvetica で `?`。目視は PROGRESS の手動確認待ち）
- [x] **PD-M4-1c** 外部ツールで確かめる: 画面の流れで署名した PDF を `pdfsig` で（Acrobat は手動確認待ち）｜担当 grader｜検証 PROGRESS に結果（2026-12-19 済み: pdfsig で合格。署名欄への署名は画面から選べず未確認）
- [x] **PD-M4-2a** T01-c 画像の署名（PNG・JPEG、背景の透明化）と手書きの線をページに置く関数（画像も外部入力なので上限つき）（AC-013、SPEC:125）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore sign_image`（済。PNG は 8 ビット・非インターレースのみ、JPEG は透明化不可＝デコーダ依存が要る。手書きは append_ink）
- [x] **PD-M4-2b** T01-d 手書き（マウス・トラックパッド・ペン）・画像の署名の登録（設定の場所 SPEC:158）と配置｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf signature_ui`
- [x] **PD-M4-2c** T01-e 署名の検証結果の表示（署名ごとに「有効 / 署名後に変更あり / 確認できない」と署名者・日時、署名欄の状態）（AC-011、SPEC:123, 222）｜担当 pdf-ui｜検証 同上（2026-12-19 済み: 右パネル「署名」。検証は `signature_ui`。信頼する根が無いので正しい署名も「確認できない」（注記つき）。パスワード付き PDF は検証できない。閲覧モード・幅1280未満で右パネルを閉じているときは見えない。目視は手動確認待ち）
- [x] **PD-M4-3a** T02-a ページの並べ替え・回転・削除・空白ページと他 PDF のページの挿入・抽出（新しい PDF に）。しおりとリンクは残ったページについて保つ（AC-014、SPEC:126、PLAN:127-129）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore page_ops`
- [x] **PD-M4-3b** T02-b 結合、範囲・ページ数・しおりごとの分割（AC-015、SPEC:127）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore merge_split`
- [x] **PD-M4-3c** T02-c 画面: ページ一覧のドラッグで並べ替え、右クリックで回転・削除・挿入・抽出（SPEC:103）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf page_list`（2026-12-19 済み: ドラッグで並べ替え、右クリックで回転・削除・後ろに空白ページ/PDF を挿入・抽出、Shift+クリックで範囲。操作はすぐファイルに反映（控えは窓ごとに1回、元に戻すは無し）。署名の警告はこのページ操作の経路にだけ入れた（PD-M5-1b は結合・文字の編集が残り）。サムネイルは未対応。目視は手動確認待ち）
- [x] **PD-M4-3d** T02-d 画面: 結合・分割の設定のダイアログ、起動画面の「結合」（SPEC:100, 107）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf merge_dialog`（2026-12-19 済み: コマンド検索の「PDF を結合」「PDF を分割」と起動画面の「結合」。結合は追加・並べ替え・外す・しおりと欄の引き継ぎ、分割は範囲・ページ数・しおり。元のファイルは変えず、既にあるファイルは分割で上書きしない。目視は手動確認待ち）
- [x] **PD-M4-3e**（D-052）3a・3b の mutants｜担当 pdf-engine｜印の無い missed をテストで塞いだ（run 50494243627・50502937952・50502691598・50520876651 分）
- [x] **PD-M4-4a** T03-a 文字の編集の残り: 消す・置き換える、フォント・大きさ・色の変更、段落からあふれる判定（ページをまたいで送らない）（AC-016、SPEC:128、PLAN:131-133）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore text_edit`
- [x] **PD-M4-4b** T03-b 文字の編集の画面（「段落からあふれます」「この部分は1行ずつの編集になります」、代わりのフォントで入れた通知。入力から反映まで 16ms の形で）（AC-016・017・030、SPEC:128-129, 149）（C-11）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf text_edit_ui`（2026-12-19 済み: 道具バー「文字」で段落を押すと下に入力欄。大きさ・色を変えて Enter で適用、書き直し保存。フォントは同梱の Noto Sans JP だけで色の指定が無ければ黒（pdfcore の制限）。元に戻す・貼り付け・クリックでのカーソル移動は無し。目視は手動確認待ち）
- [x] **PD-M4-4c** 外部ツールで確かめる: 文字を足した PDF を `pdftotext`・`pdffonts` で（足した文字が取り出せる・代わりのフォントが埋め込まれている）。Acrobat は手動確認待ち｜担当 grader｜検証 PROGRESS に結果（2026-12-20 済み。Acrobat は手動確認待ち）
- [x] **PD-M4-4d** 消した文字を内容ストリームに残さない: 後ろに続く文字があるときは消した送り幅ぶんの `[n] TJ` を入れる（送り幅は hayro で測る）。周りの `ActualText` も消す。測れないとき（読めないフォント）だけ不可視で残し `RESIDUE_NOTICE`（画面はまだ出していない）。前の版は追記保存の先頭に残る｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore text_edit`
- [x] **PD-M4-5a** T04-a OCR の画面（言語 日本語・英語の選択、進み具合、OCR 中の状態）（AC-018、SPEC:130, 222、PLAN:135-137）（C-11）｜担当 pdf-ui｜検証 `cargo test -p ppew-ocr`、`cargo test -p ppew-pdf ocr_ui`（案）（2026-12-20 済み: 道具バー「OCR」とコマンド検索。言語は日本語・英語の固定表示（`recognize` に言語の引数が無い）、ページごとの進み具合、やめる、初回は「準備中」（起動時に裏でウォームアップ）。文字・見えない文字があるページは飛ばす。追記保存＋控え、署名があれば先に確認。**残り: このアプリの検索は見えない文字に当たらない（PD-M4-5c）**。目視は手動確認待ち）
- [x] **PD-M4-5b** T04-b Windows で日本語の OCR が使えないことを返す API と、画面の案内「日本語の文字認識には Windows の日本語言語パックが必要です」（SPEC:130, 152）｜担当 pdf-ocr → pdf-ui｜検証 `cargo check --target x86_64-pc-windows-gnu -p ppew-ocr -p ppew-pdf`。API 済み（`recognize` が `Error::NoJapanese` を返す）。画面済み（2026-12-20: `NoJapanese` の文言をそのまま出す。Windows 向けの cargo check は未実行）
- [x] **PD-M4-5c** OCR で足した見えない文字が、アプリの検索に当たらない（AC-018。`text_edit/mod.rs` が `DrawMode::Invisible` を捨て、`search` はその結果を使う）。検索は見えない文字も返し、文字の編集は今のまま除く。直したら ocr_ui の完了の文言の「このアプリの検索にはまだ当たりません」と `layered_pages` を見直す（engine 分は済み: `search` は見えない文字も返し、文字の行は `page_text_blocks_with_invisible` で取れる。画面の残り: `page_view` の `text_lines` をこの関数に替え、ocr_ui の完了の文言を直す）｜担当 pdf-engine → pdf-ui｜検証 `cargo test -p ppew-pdfcore search`
- [x] **PD-M4-6a** M4 の検証: check.sh・CHECKS｜担当 grader｜検証 `bash scripts/check.sh`（2026-12-20 済み: check.sh は CI の macos。CHECKS は AC-007・011・016・017 が一部、010・012〜015・018・020 が自動合格。結果は PROGRESS）
- [x] **PD-M4-6c** security-auditor: 証明書とパスワード（保存しない・ログに出さない・使い終わったら消す・キーチェーンは選んだときだけ）、画像の署名の読み込み、書き直し保存（AC-012、SPEC:173, 161）｜担当 security → 担当｜検証 指摘の一覧（監査済み）
- [x] **PD-M4-6e** 監査の指摘（pdfcore 分）
- [x] **PD-M4-6f** 監査の指摘（画面分）: sign_ui/signature_ui の画像読み込みは File::take(max+1) で（sign_ui/mod.rs:401,455・signature_ui の read_image）、パスワード欄の text_for_range は伏せ字（main.rs:1971 と password_dialog）、キーチェーンの登録を消す手段（delete_credentials）、署名の状態の横に `appended_after_signatures` の結果（この署名の後に追記がある）を出す、暗号化した PDF の署名・保存で返る `Open(Password)` は「暗号化した PDF は署名・編集できません」と出す｜担当 pdf-ui
- [x] **PD-M4-6g** 空の利用者パスワードで権限を制限した PDF: engine は `permissions()`・`access()` が /P のとおりに返す。画面は暗号化した PDF に「（この PDF は編集が制限されています。）暗号化した PDF は署名・編集できません」の帯を出して編集を受け付けず、所有者パスワードは聞かない（SPEC:148 の「権限のパスワードを入力してください」とは食い違う。要確認）｜担当 pdf-engine → pdf-ui
- [x] **PD-M4-6b** の指摘（2026-12-20 レビュー済み。直すのは下の 6h・6i。行番号は f81eeec 基準）
- [x] **PD-M4-6h** 画面の指摘（先に）: Tab/Shift+Tab（ダイアログ内は中だけを回る）、道具バーの「フォーム」「署名」「ページ」、右パネルが無い幅の状態の帯、ダイアログ中の ⌘ 系、起動画面の「開く」、`outcome.notice`、`text_lines` に見えない文字。署名の見た目の日本語の名前は同梱の Noto Sans JP で描く（画面の目視・キー操作は手動確認待ち）｜担当 pdf-ui
- [x] **PD-AC023-form-undo** フォームの記入を History の操作と逆操作に（SetFieldValue、200回の上限、保存済みの値との往復、`Model::field_values_to_save`）（AC-023）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore -- edit_undo form_undo`
- [x] **PD-AC023-form-ui** フォームの記入を注釈と同じ History・⌘Z/⌘⇧Z につなぐ（`FormState::queued`/`sync_from`/`rebase_saved`、`PdfApp::form_flush`、保存は `values` の追記保存のまま。欄は注釈の保存に渡さない）（AC-023）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf form_ui_undo`
- [x] **PD-AC023-rest** ページ操作・文字の編集・OCR・署名を元に戻せるようにする（`snapshot::FileHistory`、200回・256MB 上限、署名があれば警告、D-139）（AC-023）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore --test file_undo`・`--lib snapshot`（画面の結線 `file_undo` は CI。実機の操作は手動確認待ち）
- [x] **PD-M4-6i** 画面の指摘（後）: ⌘K のページ操作（AC-022）、ページ削除の前の確認、入力欄のラベルとカーソル位置、署名の場所のドラッグの枠、場所決めの帯の `.occlude()`、未適用の文字編集を捨てない、登録署名の削除の確認、選択を下線でも示す（`sign_fields` は PD-M5-4e4 で済み）。残り: 並べ替え・文字の編集・OCR の前の確認（署名付きのときだけ今も聞く）と ⌘Z（AC-023、PD-M5-2）、画面の目視・キー操作は手動確認待ち｜担当 pdf-ui
- [x] **PD-M4-6d** M4 の版（G-11=A）｜担当 lead｜検証 `bash scripts/check.sh`

#### M5 保存と仕上げ（MVP）
（済み 15 手順は `docs/archive/ROADMAP-done-2026-12-12.md` へ移した。）
⇉ 並列: pdf-engine（1a→1c）と pdf-ui（1b→2a→2b→2c）。perf（3a〜3d）は 2 の後に1人で。監査（4a〜4c）は読むだけなので並べてよい。

- [x] **PD-M5-1a** T01-a 保存方式の切り替え: 注釈・フォーム・署名だけなら追記保存、作りが変わる操作（ページ操作・結合・文字の編集など）は書き直し保存。署名があるかどうかを返す（AC-019・020、SPEC:131-132、PLAN:141-144）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore save_modes`
- [x] **PD-M5-1b** T01-b 画面: 書き直しの前に「この操作をすると、付いている署名が無効になります」と警告し、続けたときだけ書き直す（AC-020、SPEC:150）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf signature_warning`（案）（済んだ経路: ページ操作（PD-M4-3c）・結合・分割（PD-M4-3d）。文字の編集（PD-M4-4b）。全経路が済み）
- [x] **PD-M5-1c** T01-c AC-019(a) 何も変えずに保存したファイルが開ける・(b) 先頭のバイト列が残る、を自作の見本で（実物の見本10個は `PPEW_FIXTURES`）｜担当 pdf-engine｜検証 `PPEW_FIXTURES=~/ppew-fixtures/pdf cargo test -p ppew-pdfcore save_modes`
- [x] **PD-M5-1d**（D-052）1a・1c の保存の mutants｜担当 grader → pdf-engine｜検証 印の無い missed 0件
- [x] **PD-M5-2a** T02-a 自動保存（2秒）・控え（最新10個、30日で削除、`PPEWPDF/backups/`）・一時ファイルに書いて差し替え。`ppew_ui::files` を使う（C-9、D-059・D-067）（AC-021、SPEC:133, 158）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf autosave_atomic`（2026-12-20 済み: `autosave`。元ファイルを書く経路はすべて控え→一時ファイル→差し替え。注釈・記入は最初に書く前の内容に全部の変更を足して書くので、保存しても ⌘Z が残る。画面の目視は手動確認待ち）
- [x] **PD-M5-2b** T02-b 外での変更（3秒以内に通知、選ぶまで自動保存を止める。選択肢は Sheets と揃える D-075）、閉じるときの保存（SH-M5-5u8 の前例）（AC-023、SPEC:135）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf external_change`（2026-12-20 済み: 1秒ごとの見張りと通知の帯（読み直す／このまま上書き／別名で保存）、選ぶまで自動保存・ページ操作・署名などを止める。閉じるときは書いてから閉じ、書けないときだけ聞く。Dock の終了でも書く。画面の目視は手動確認待ち）
- [x] **PD-M5-2c** T02-c .pdf の既定アプリ登録の手順を README に（実行は人間）（AC-023、PLAN:148）｜担当 pdf-ui｜検証 `grep -n "既定" crates/ppew-pdf/README.md`（README・Info.plist・register.reg・bundle-macos.sh は済み。残り: main.rs で Finder から開く受け取り `on_open_urls`（ppew-sheets の main.rs が手本））（2026-12-20: `on_open_urls` も済み。実機での確認は手動確認待ち）
- [x] **PD-M5-2d**（D-052）2a・2b の自動保存の mutants｜担当 grader → pdf-ui｜検証 印の無い missed 0件
- [ ] ⏸ **PD-M5-3a** T03-a 開く速さ（AC-001。Windows の AC-002 は手動確認待ち）｜担当 perf｜検証 `cargo run -p ppew-pdf --release --bin pdf-bench-open -- <100ページの見本>`（⏸ Mac に Metal Toolchain が無く画面の release ビルドができない）
- [ ] ⏸ **PD-M5-3b** T03-b メモリ: 100ページを全部1回ずつ表示して 500MB 以下（AC-028）、壊れた PDF の20種で 500MB を超えない（AC-025）。測り方（OS の計測ツールか rss の上限）を決めて PROGRESS に。監査の指摘の描画キャッシュと lopdf 文書の重複もここで実測（PD-M5-4e2 から）（PLAN:153）｜担当 perf｜検証 PROGRESS に数字（⏸ Mac に Metal Toolchain が無く画面の release ビルドができない）
- [ ] ⏸ **PD-M5-3c** T03-c ズーム・スクロールの更新 16ms（AC-003）、注釈・フォーム・文字の編集の入力から反映 16ms の 95 パーセンタイル（AC-030）、閲覧モードの切り替え 100ms（AC-024）｜担当 perf｜検証 PROGRESS に数字（⏸ Mac に Metal Toolchain が無く画面の release ビルドができない）
- [ ] ⏸ **PD-M5-3d** T03-d 検索 100ページで1秒（AC-004）、OCR 1ページ3秒（AC-018、M1 の Mac）｜担当 perf｜検証 PROGRESS に数字（⏸ Mac に Metal Toolchain が無く画面の release ビルドができない）
- [x] **PD-M5-4a** T04-a security-auditor の全体監査（AC-025〜027、SPEC:166-175。JavaScript を実行する仕組みが無いこと、確認なしの通信 0件、添付を直接開かないこと）｜担当 security → 担当｜検証 指摘の一覧
- [x] **PD-M5-4b** T04-b ui-reviewer の全体監査（SPEC:9章、AC-029）｜担当 ui-review → pdf-ui｜検証 指摘の一覧
- [x] **PD-M5-4c** T04-c release-auditor（`/preflight` の前の確認）｜担当 release → 担当｜検証 指摘の一覧
- [x] **PD-M5-4d** T04-d fuzz を全部の入口で回し直す（1f と同じ、nightly）｜担当 grader｜検証 PROGRESS に回数・落ちた数
- [x] **PD-M5-4e** T04-e 指摘の修正（指摘ごとに a/b/c をここに書き足す。Sheets の SH-M5-5u・5s の形）｜担当 指摘の場所の担当｜検証 各指摘の検証と `bash scripts/check.sh`
- [x] **PD-M5-4e1** 監査の指摘（pdfcore: JBIG2・フォーム・長い文字列・アクション・描画の量）
  - [ ] 直していないもの: ページ内容・注釈・パターン・Type3 からフォームを呼ぶ回数は掛けていない（数えるのはフォームの中の呼び出しだけ。ページの内容の `Do` と受け継ぐ /Resources を数える処理が無い）／内容に直接書いた画像の JBIG2・JPX は測らない（内容の構文解析が要る）／JBIG2 の辞書セグメントは hayro の上限（1 GiB）まで／しおりの名前つき移動先の木の引き直し・添付の名前の木の共有した /Names は時間だけかかる。引き換え: /Resources の無いフォームが `Do` を使う文書は開けない
- [x] **PD-M5-4e2** 監査の指摘（画面）: link_confirm の GoToR は実体が通常ファイルで拡張子 .pdf かを確かめる（link_confirm/mod.rs:89-91・main.rs:513）、ppew-ui/src/link.rs:48 の URL と添付一覧の row_label で双方向制御文字を弾く（attachments.rs の is_format_char）、描画キャッシュと lopdf 文書の重複は PD-M5-3b の実測に回した（ここでは未対応）｜担当 pdf-ui
- [x] **PD-M5-4e3** 監査の指摘（pdfcore: 「文字」「スタンプ」を足すと保存全体が失敗する、回転ページで文字が横向き）と、画面用の `render::page_geometry`。残り（画面側）: `page_geom` が原点 (0,0)・回転 0 固定、文字の入力欄とスタンプの種類の選択が無い｜担当 pdf-engine
- [x] **PD-M5-4e4** 4e3 の残り（画面）: `page_geom` を `render::page_geometry` から（リンクの枠も同じ幾何）、付箋・文字の本文の入力欄（1行）、スタンプの種類の選択、未署名の署名欄を一覧に入れて配置中は枠で示す（AC-010）｜担当 pdf-ui｜検証 CI の macos（画面の目視は手動確認待ち）
- [x] **PD-M5-4e5** pdfcore: ファイルにある注釈の読み込みと移動・削除・色などの追記保存（AC-007）、文字の編集の太字・斜体の引き継ぎとフォントの選択の API（AC-016・017）、同梱フォントが極細（Thin）で埋め込まれていたのを 400 に。残り: 画面の配線（`load_annotations`・`edit_block_with_font`、pdf-ui）、明朝は同梱が無く選べない｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore`
- [x] **PD-M5-4e6** 自分の証明書の正しい署名を「有効（証明書は信頼されていません）」と出す（AC-011、D-135）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore --test signature`
- [x] **PD-M5-4e7** 画面の配線（AC-007・016・017）: ファイルにある注釈を開くときに読み込んで移動・削除・変更（自動保存の「開いた時点＋全部の変更」のまま）、文字の編集のフォントの選択（`edit_block_with_font`）と通知の文言｜担当 pdf-ui｜検証 CI の macos（画面の目視は手動確認待ち）
- [x] **PD-M5-4e-ui** ui 監査の指摘: 起動画面の「最近のファイル」を外す、`page_area` の NoFile 分岐を削除、失敗画面に「別のファイルを開く」・読み込み中に「閉じる」、⌘K に「一覧を開閉」「設定を開閉」と道具バーの「⌘K 機能を検索」をボタンに、読み込み中の語を統一しページ画像前に「…」｜担当 pdf-ui｜検証 CI の macos（目視は手動確認待ち）
- [x] **PD-M5-4e8** 画面の全体監査の指摘: 打ちかけのフォームの値の確定（欄を移る全経路・⌘S）、状態行と「未保存」を常に表示、左の一覧のスクロール、起動・読み込み中・失敗の画面の ⌘Q・⌘W・⌘O、入力欄の ⌘V、ラジオ・選択欄の矢印キー、Esc で道具と選択の解除、段落の入力中も ⌘ 系を止める。残り: 最近のファイル（指摘10）はやらない、画面の目視・キー操作は手動確認待ち｜担当 pdf-ui｜検証 CI の macos
- [x] **PD-M5-4e9** 暗号化した PDF: 権限パスワードを入れたら署名・注釈・フォーム・ページ操作を通し、暗号を保ったまま保存する（D-136 の 1、SPEC:148）。開く→編集→保存→開き直して中身が残り暗号もかかったままの往復テストを必ず入れる。対応していない暗号方式は今どおり断る｜担当 pdf-engine → pdf-ui｜検証 往復テストと CI の macos
  - [x] **PD-M5-4e9a** pdfcore: `_with_password` の保存の口と往復テスト（D-137）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore --test encrypted_save`
  - [x] **PD-M5-4e9b** 画面: 権限パスワードの入力と、暗号化した PDF の保存・署名・ページ操作を `_with_password` につなぐ（パスワードはウィンドウを開いている間だけメモリ）｜担当 pdf-ui｜検証 CI の macos
- [x] **PD-M5-5a** T04-f AC-001〜030 の判定（grader が check.sh を回して PROGRESS と CHECKS に記録。手動分は手動確認待ち）（SPEC:66、PLAN:155-158）｜担当 grader｜検証 `bash scripts/check.sh`
- [x] **PD-M5-5b** T04-g `docs/ACROBAT_PARITY.md`（Acrobat の機能一覧を「対応 / 一部 / 未対応 / 作らない」で）（SPEC:50、PLAN:157, 167）｜担当 lead（調べ物は Explore）｜検証 `ls docs/ACROBAT_PARITY.md`（2026-12-20 済み）
- [x] **PD-M5-5c** T04-h `/preflight`（2026-12-21: release-auditor の確認で失敗 0、main の CI 緑を根拠に済み。一部合格3件は D-138）｜担当 release｜検証 指摘 0件
- [x] **PD-M5-5d** T04-i 版（2026-12-21 1.6.8、D-138。G-11=A なら真ん中を上げる。AC が未達なら D-035 の前例で小さい番号。アドバイザーに確認）｜担当 lead｜検証 `bash scripts/check.sh`

（細かくした元: docs/pdf/STEPS.md。旧 ID との対応・食い違い 16 件の既定もそこ。D-096）

### 使い勝手の追加（docs/UX-IDEAS.md、D-155）
**画面は上の UI-6 で先に作る。ここは中身。着手の条件: UI-6 と Writer の MVP の後（WR-M5 の判定まで。⏸ は除く）。** 1案ずつ、着手時に a/b/c に分け、そのアプリの SPEC に AC を、PLAN にタスクを足してから作る。中身ができた案から普段の画面に出す。順番は仮決め: おすすめ3つ → 小 → 中 → 大。

- [x] **UX-07** この数字はどこから（Sheets）｜担当 sheets-engine → sheets-ui
- [x] **UX-02** 出す前の点検（4アプリ。Writer から）｜担当 各 engine → 各 ui（済み: PDF D-190、Slides・Sheets D-191、Writer）
- [ ] **UX-01** 前の版をのぞく（4アプリ）｜担当 ui（ppew-ui の共通部品）→ 各 ui（Writer 済み）
- [x] **UX-06** 練習の記録（Slides）｜担当 ui
- [x] **UX-11** 見出しを整える（Writer）｜担当 writer-engine → writer-ui
- [x] **UX-14** 注釈のまとめ（PDF）｜担当 pdf-engine → pdf-ui（.docx は ppew-wml、D-185）
- [x] **UX-04** なんでも打てる検索（4アプリ）｜担当 ui（ppew-ui）→ 各 ui
- [x] **UX-05** ばらつきをそろえる（Slides）｜担当 render → ui
- [x] **UX-08** データの掃除（Sheets）｜担当 sheets-engine → sheets-ui
- [x] **UX-09** 試し書き（Sheets）｜担当 sheets-engine → sheets-ui
- [ ] **UX-10** 空欄を順に埋める（Writer・PDF）｜担当 writer-engine・pdf-engine → 各 ui（覚える内容の守り方を security に確認）
- [x] **UX-13a** その場でのぞく（PDF、リンクのある参照）｜担当 pdf-engine → pdf-ui
- [x] **UX-13b** その場でのぞく（PDF、リンクの無い「図1」などを文字から探す）｜担当 pdf-engine → pdf-ui
- [x] **UX-12a** 資料を横に置いて書く（Writer、.xlsx。D-189）｜担当 writer-ui
- [ ] **UX-12b** 横に .pptx・.pdf も置く（スライドは図として入れる）｜担当 writer-ui
- [ ] **UX-03** つながった数字（Slides・Writer・Sheets）｜担当 リード（保存先を決める）→ 各 engine → 各 ui。保存先と記録の読み書き・比べる所まで（D-167、ppew-core::links）。Sheets・Slides・Writer の画面まで（仮の決定、D-169）。残りはグラフの数字

## 2. 関門と既定の答え（🛑 は仮決めして進む・⏸ は飛ばして先へ）

各関門の **→ 既定の答え** で仮決めし、D-xxx「仮決め（自走）」と HANDOFF「仮決めしたこと」に残して進む（0章「自走の決まり」）。るりあが後で覆したら、その D-xxx に書いた「直す場所」を直す。

### Slides
- **G-01**（SL-M8-8）M8 の「書く」（T02c）は、るりあの見本が届くまで着手しない（D-025）。SL-M8-7 まで終わっても届いていなければ、案は A: M9 に進み、届いたら M8 に戻る。B: 見本を待つ。T02c 無しで M8 の判定（T04）をしない。
  **→ 既定の答え:** A。SL-M8-8〜13 を ⏸ にして M9 へ進む。見本が届いたら（HANDOFF で分かったら）M8 に戻る。
- **G-02**（SL-M9-1）M9 はアニメーションの公式資料を取り込んでから（D-020 TBD-005=A）。**→ 既定の答え:** ooxmlsdk 0.15.0 の生成スキーマを出典にし、そこにある種類を全部（PLAN の「全種類」）範囲にする。
- **G-03**（SL-M10-1）動画・音声の依存 crate の名前の確認（D-020 TBD-004）。**→ 既定の答え:** macOS は objc2 系（`objc2-av-foundation`）、Windows は `windows` クレート（Media Foundation）。版はその時の最新を crates.io で確かめる。選び方は G-13 と同じ。
- **G-04**（SL-M10-14）2.0.0 の後の順番（第3段階か Sheets か）。**→ 既定の答え:** このファイルの順番どおり Sheets → Writer → PDF の MVP を先にする。Slides の第3段階は全アプリの MVP の後。
- 公開 API の変更（SL-M9-2・SL-M10-2 ほか）。**→ 既定の答え:** PLAN に書いてある形で足す（既存の形は変えず、足すだけにする）。他のアプリの SPEC と食い違わないことを確かめて D-xxx に残す。
- HANDOFF「るりあに確認すること」の各項目と、画像の切り抜きの段階の食い違い（slides/PLAN.md:124 は M2、slides/SPEC.md:53 は第4段階）は、そこに触れる手順で仮決めする。**→ 既定の答え:** 変える範囲が一番小さい案（公開 API を変えない案）。画像の切り抜きは D-136 の 7 で決定（表示は M2、切り抜く操作は第4段階）。

### Sheets・Writer・PDF の共通
- **G-10** 着手してよいか。**→ 既定の答え:** 前のアプリの最後の手順（⏸ を除く）が終わったら着手する。
- **G-11** 版の付け方。`VERSION` はリポジトリに1つで、いまは Slides の版（D-002、CLAUDE.md 5章「Sheets 以降は着手時に決める」）。最初のコミットの前に決める。案:
  - A: `VERSION` は1つのまま。アプリの節目でも上げる（台帳は `ppew` の1行のまま）
  - B: アプリごとに版番号ファイルを分け、台帳にも行を足す（D-002 で捨てた案。`scripts/project_check.py` も直す）
  - **→ 既定の答え:** A。各アプリの節目（PLAN の M0〜M5）ごとに、リポジトリの版の小さい番号を1つ上げる。アプリの MVP 完成で真ん中の番号を上げる。
- **G-12** PLAN の M0-T01・M0-T02 は「別リポジトリ」前提で書かれている。次のとおり読み替える（D-001 で決まっていること）:
  - 「agentsTemplate から作り `/adapt`」→ しない（`/adapt` は CLAUDE.md・担当・台帳を書き換えてしまう）。このリポジトリの `Cargo.toml` の `members` に crate を足す
  - 「台帳に 0.1.0 を登録」→ G-11 の返事に従う（A なら行を足さない、B なら行を足す）
  - 「ppew-core を git 依存」→ `ppew-core.workspace = true`（path 依存）
  - ルートの `tests/xxx.rs` → その crate の `tests/xxx.rs`（ルートはビルドされない。D-005）。`cargo test --test xxx` は `cargo test -p <crate> --test xxx`
  - 「CLAUDE.md の下書きを優先」→ `docs/<app>/CLAUDE.draft.md` から、そのアプリに固有の決まりだけを `CLAUDE.md` に足す
  - 計測の bin 名は workspace で重ならないように `<app>-bench-open` にする（`bench-open` は ppew-slides が使っている）。リードが決めて D-xxx に残してよい
- **G-13** 依存。SPEC 8章の表に名前があるもの（IronCalc・csv・encoding_rs・pulldown-cmark・hayro・lopdf）は確認済みとみなす（CLAUDE.md 0章）。版は着手時の最新を調べて報告する。「要確認」のもの（Writer の RTF、PDF の電子署名と OCR のバインディング）は次の順で選ぶ。**→ 既定の答え:** (1) SPEC に書いた候補（電子署名は RustCrypto の cms・x509-cert・p12、OCR は macOS が objc2 系の Vision、Windows が `windows` クレートの Windows.Media.Ocr）(2) 無ければ、ライセンスが MIT / Apache-2.0 / BSD・1年以内に更新・crates.io のダウンロードが一番多い・ネットワークを使わない、を満たすもの (3) どれも無ければ自作（RTF は SPEC TBD-001 の仮定どおり自作）。選んだ理由を D-xxx に残す。
- **G-14** 見本。PoC（M1）の判定には、るりあが Excel・Word などで作った実物の見本が要る（`~/ppew-fixtures/<app>/`。リポジトリには入れない）。M0 で頼む。**→ 既定の答え（⏸ の代わりの手段）:** 届くまでは、自作の見本（openpyxl・python-docx・reportlab・soffice での変換など。Slides の `scripts/make_fixtures.py` と同じやり方）で PoC を回し、「仮の判定」として記録して先へ進む。実物の見本での判定は HANDOFF「待っていること」と PROGRESS の「手動確認待ち」に残す。
- ppew-core・ppew-ooxml の公開 API を変えるときは、他のアプリの SPEC と食い違わないかを確かめて、足すだけの形で仮決めする（CLAUDE.md 0章を D-026 で読み替え）。ppew-core の資料モデル（`model::Presentation`）は Slides 用で、Sheets・Writer は自分の crate にモデルを持つ（各 SPEC 8章）。

### PoC の不合格（どのアプリでも）
**→ 既定の答え:** SPEC の未決事項にある「仮定」の案で進む。無ければ、変える範囲が一番小さい案。結果と選んだ案を PROGRESS と D-xxx に残す。

### アプリごと
- **G-15**（SH-M1-7）Sheets の PoC で IronCalc が不合格のとき。**→ 既定の答え:** SPEC TBD-002 の仮定どおり fork して直す（fork 先は `crates/` の外に置かず、git 依存にする方法を DECISIONS に書く）。
- **G-20**（WR-M0-1）Writer のページ割りの置き場所が食い違っている: writer/SPEC.md 8章は「ppew-core に自作」、writer/PLAN.md M1-T02 は `crates/ppew-wml/src/pagination/`。**→ 既定の答え:** PLAN どおり ppew-wml に置く（ppew-core の資料モデルは Slides 用なので）。共用にしたくなったら後で ppew-core に移す。
- **G-30**（PD-M1-4・PD-M1-10）PDF の電子署名の crate（pdf/SPEC TBD-001）と Windows の OCR の精度（TBD-002）。**→ 既定の答え:** 署名は G-13 の (1)。Windows の OCR の精度はこの Mac で測れないので「手動確認待ち」にして先へ進む。
- PDF の読み込みは hayro で、ppew-core の `pdf`（krilla による書き出し）とは別物。

---

## 3. テストの決まり（Sheets・Writer・PDF）

- crate とテストは、そのアプリの M0 まで作らない（CLAUDE.md 7章）。
- 実物の見本（`PPEW_FIXTURES`）を使うテストは、環境変数が無ければ飛ばす（D-005）。この Mac には見本が無いので、飛ばさないと M1 に入った途端に check.sh が赤くなる。
- 見本が無くても回る部分（壊れたファイル・上限・小さな自作の見本）は、テストの中で作るか `tests/fixtures/` に自作して、必ず check.sh で回す。
- 上限の判定は「ちょうど」と「1つ超え」の両方を、座標や寸法は描画命令のスナップショットで確かめる（CLAUDE.md 8章「検証の知見」）。

## 4. 自動で見張っていること（`bash scripts/check.sh`）

- `scripts/privacy_check.py --tree`（check.sh の最初、pre-commit・pre-push のフック）: 個人情報・見本・置いてはいけないファイル（CLAUDE.md 0章「公開リポジトリの縛り」）。落ちたら check.sh は先に進まない。
- CI（`.github/workflows/ci.yml`）: PR と main への push で privacy・docs を毎回、macos・windows の check.sh を docs 以外の変更のときに回す。見本を使うテストは CI では飛ぶ（CLAUDE.md 4章）。次のセッションの最初に `gh pr list` と `gh run list --branch main -L 3` を見る。

- `scripts/project_check.py`: `VERSION` と `Cargo.toml` の `[workspace.package] version` が同じこと。各アプリの SPEC にある AC-xxx が、すべて同じアプリの PLAN に出てくること。
- `compliance.json`: ppew-core と ppew-ooxml の `Cargo.toml` に gpui が入っていないこと（CLAUDE.md 3章）。
- `crates/ppew-core/tests/shared_contract.rs`: Sheets・Writer が使う共用の部品が、Slides 以外の形でも動くこと（.xlsx・.docx の形の zip を上限つきで開ける、DTD 付きの XML を断る、A4 の縦横が混ざった PDF を作れる）。**ここが落ちたら、Slides の作業で共用部品を Slides 専用にしてしまった印。**

## 5. ミュータント検査（cargo mutants）

コードをわざと1か所ずつ壊してテストを回し、**壊したのにテストが通った所（missed）＝テストが見ていない所**を見つける。いつ回すか（保存・読み込みを変えたときだけ、そのファイルに絞る）は CLAUDE.md 4章（D-052・D-104）。

- **2時間に1回の定期実行（D-129・D-151）**: 前回の定期実行の後に変えた crate のファイルだけを自動で回す（PR では回さず、必須チェックでもない）。
- **回す場所は GitHub だけ**（Mac では回さない）。手動なら: `gh workflow run mutants.yml -f package=<ppew-sml|ppew-ooxml|ppew-core|ppew-pdfcore|ppew-wml> -f files="<対象のファイル（空白区切り）>" -f shards=8`。終わったら `python3 scripts/mutants_missed.py <run-id>` で印なしの missed だけを全件出す（注釈は1ジョブ10件で切れるのでログから集める）。
- missed の処理・印（`// mutants: equivalent|untested`）・担当への振り分けは **docs/MUTANTS.md** が正。持ち場: `crates/ppew-ooxml/`→io、`crates/ppew-core/src/{layout,chart,pdf}/`→render、`crates/ppew-slides/`→ui、`crates/ppew-sml/`→sheets-engine、`crates/ppew-pdfcore/`→pdf-engine、共有の型→lead。
- 担当は**その変異で落ちるテスト**を足す（座標・寸法は描画命令のスナップショット、上限は「ちょうど」と「1つ超え」）。足したら同じファイルで GitHub の mutants を回し直し、印なしが0件になるまで続ける。
- 自走の中でも、印は missed を消す近道ではない。リードは担当が付けた equivalent の理由を読み、納得できなければテストを足させる。

## 6. この Mac の環境

重い cargo は Mac で回さない（CLAUDE.md 4章、D-122）。見本・禁止語・フック・clone の作者は CLAUDE.md 0章。
- Rust は `rust-toolchain.toml` の版が rustup で自動で選ばれる。GPUI のビルドには Xcode の Metal Toolchain が要る（CI は `xcodebuild -downloadComponent MetalToolchain`）。
- PDF の外部確認は `pdfinfo`・`pdftotext`・`pdftoppm`（`brew install poppler`）。無くても通る。
- 画面はこの Mac で直接開ける（`cargo run -p ppew-slides` など）。手動確認待ちのうち Mac の画面で済むものは、るりあと一緒にここで確かめられる。
- [x] **PD-AC016-cff** CFF（OpenType）・.ttc を CIDFontType0・FontFile3 で部分化して埋め込み、Mac のヒラギノ明朝を候補に（AC-016・017、D-141）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore text_edit_embeds_cff`
- [x] **PD-AC016-fonts** 文字の編集の書体: OS の TrueType から元の系統に近い物を選ぶ・書体の選択肢・「元のフォントではなく〇〇」（AC-016・017、D-140）。残り: 目視・Acrobat は手動確認待ち｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore text_edit_picks system_fonts`

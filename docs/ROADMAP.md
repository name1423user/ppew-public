# ロードマップ（これからの手順の一覧と、自走の決まり）

**これから行う作業の細かい手順は、すべてこのファイルのチェックリストに書く。** 終わったら `[x]` にして push する。
- **2026-12-12 から、HANDOFF の「仮決めしたこと」「待っていること」「るりあに確認すること」「既知の問題」は `docs/HANDOFF-LISTS.md` に足す。`docs/HANDOFF.md` は30行以内の「いまの位置」だけ。**
- `docs/HANDOFF.md` には、いまの位置・待っていること・終わったことの記録だけを書く（チェックリストを2か所に持つとずれる）。
- 仕様は `docs/<app>/SPEC.md`、タスクの中身は `docs/<app>/PLAN.md`、決まりは `CLAUDE.md`。このファイルは PLAN のタスクを担当1回分（数十分）に砕いた順番表。**何を作るかは SPEC、どこに・どの順では PLAN が正。** 食い違いは 2章の既定の答えで仮決めして進む（自走モード D-026）。
- 作成: 2026-11-23（Sonnet に司令塔を渡すときに作った）。

## 0. 毎回のセッションの回し方

1. `docs/HANDOFF.md` → このファイル → `CLAUDE.md` の順に読む。
2. version-registry スキルで台帳と `VERSION` を照らし合わせる（CLAUDE.md 5章）。
3. 下のチェックリストから、まだ `[ ]` の最初の手順を取る（⏸ の手順は飛ばす）。🛑 の手順は 2章の既定の答えで仮決めして進む（下の「自走の決まり」）。
4. 手順の「担当」を、下の「サブエージェントへの振り分け」の表の `subagent_type` に振る。依頼の文はひな形を埋める。節の頭に「⇉ 並列」の行があれば、そこに書いた組を同時に振る。
5. 担当の報告を受けたら、手順の「検証」を回し、続けて `bash scripts/check.sh` を回す。**緑になるまで PR を作らない。**
6. CLAUDE.md 0章「push 前の確認」をしてから `claude/<手順ID>` を push し、`gh pr create` → `gh pr merge --auto --merge`（必須チェックは privacy・docs の2つ。2026-12-12 るりあの指示で macos・windows は必須から外した。PR の前に Mac で `bash scripts/check.sh` を回して緑にしてから push する。macos・windows の CI は PR で走り続けるので、赤なら次のセッションの最初に直す。CI を待って見張らない。D-101）。このファイルの `[ ]` を `[x]` にし、HANDOFF の「いまの位置」を直して push する。
7. **3 に戻る。** 「本当に止まる条件」に当たるまで、ターンを終えずに次の手順へ進む。

### 自走の決まり（D-026、2026-11-23 るりあ。CLAUDE.md の「止まって聞く」より優先）

プロンプトを1回もらったら、このチェックリストの最後まで自分で進める。確認作業（検証・監査・外部ツールでの確認・mutants）はしてよい。判断のたびに止まらない。

- **🛑（判断の分かれ目）:** 2章のその関門の「既定の答え」で仮決めする。`docs/DECISIONS.md` に D-xxx「仮決め（自走）」として理由と捨てた案を書き、HANDOFF「仮決めしたこと」に1行足して、そのまま次へ進む。既定の答えが無い分かれ目では、(1) SPEC の「仮定」(2) 変える範囲が一番小さく後で戻しやすい案 (3) PLAN に近い案、の順で選ぶ。
- **⏸（るりあの物が要る）:** 見本・Word や PowerPoint での確認・実機の操作など。その手順を `- [ ] ⏸` にし、HANDOFF「待っていること」に何が要るかを書いて、**依存していない次の手順へ進む。** 代わりの手段（自作の見本で仮の判定など）が 2章に書いてあれば、それで進めて「仮」と記録する。
- **手動確認:** 待たない。`docs/PROGRESS.md` の「手動確認待ち」に足す。
- **検証が通らない:** 担当に直させる → だめならリードが原因を切り分けて担当に指示し直す → それでも3周で緑にならなければ、そのブランチは main にマージしない（push だけして残す）。手順を ⏸ にし、HANDOFF に原因と試したことを書いて、依存していない次の手順へ進む。
- **版:** 終わった順に次の番号を取る（M8 が見本待ちで後になれば、先に終わった M9 が 1.4.0 になる）。番号が PLAN とずれたら HANDOFF に書く。
- **ターンを終えない:** 1つの手順が終わるたびに報告して止まらない。コンテキストが長くなっても自動で要約されるので、そのまま続ける。セッションが切れたら、次のセッションは HANDOFF とこのファイルから続きを取る（同じプロンプトでよい）。

#### アドバイザー（Opus）に相談する場面
自走では、るりあに聞く代わりに `advisor` ツール（Opus）に相談する。引数は無く、これまでの会話がそのまま渡るので、何を決めたいかを直前に一言書いてから呼ぶ。**次の場面では必ず呼ぶ。** それ以外の細かい手順のたびには呼ばない。

| 場面 | 確かめること |
|---|---|
| 🛑 で仮決めする直前 | 既定の答えのままでよいか、もっと良い案はないか |
| PoC の判定（SH-M1-7・WR-M1-9・PD-M1-10） | 合格・不合格の見立て、不合格なら進む案 |
| 公開 API の変更・新しい依存を選ぶ前 | 他のアプリの SPEC と食い違わないか、選んだ crate で足りるか |
| 検証が2周続けて通らないとき（3周目の前） | 原因の見立てと直し方 |
| mutants の頻度（2026-11-29 るりあ、D-052） | 保存・読み込みを変えたときだけ、そのファイルに絞る。マイルストーンごとの全体の検査はしない。版上げは check.sh の合格で |
| mutants の `equivalent` の印を認める前 | 理由が本当に成り立つか（テストを足すべきではないか） |
| 版を上げる前（「〜の検証と版」の手順） | そのマイルストーンが本当に終わっているか、取りこぼしは無いか |
| 「本当に止まる条件」で止まる前 | 本当に進める手順が無いか |

- **アドバイザーの答えは重く扱う。** 自分の考えと分かれたら、両方の案を D-xxx に書き、アドバイザーの案で進む。ただし、ファイルやテストの結果など手元の証拠がアドバイザーの言うことと食い違うときは、その証拠を書いてもう一度だけ相談し、その答えで進む。
- アドバイザーの答えで進めたことも「仮決め（自走）」として HANDOFF に残す。相談したことは、D-xxx の理由に「アドバイザーに確認」と書く。
- アドバイザーが使えないとき（ツールが無い・失敗した）は、止まらずに既定の答えで進み、HANDOFF にそう書く。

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

**振る場所: 1章の各手順の「担当」。** `lead` 以外の担当の手順は、リードが Agent ツールで下の `subagent_type` に振る。リードは自分でコードもテストも書かない（CLAUDE.md 8章）。

| 担当 | subagent_type | モデル | 持ち場（書いてよい場所） | 振る手順 |
|---|---|---|---|---|
| io | `io-engineer` | 同じ | `crates/ppew-ooxml/`、`crates/ppew-core/src/package/`、`crates/ppew-core/fuzz/` | 読み込み・保存・見本づくり |
| render | `render-engineer` | 同じ | `crates/ppew-core/src/{layout,chart,pdf}/`、`crates/ppew-core/tests/` | 配置・描画命令・PDF・ページ割り |
| ui | `ui-engineer` | 同じ | `crates/ppew-slides/` | 画面・操作・発表 |
| perf | `perf-engineer` | 同じ | 依頼の文で指定した範囲 | 計測と速さ・メモリ |
| grader | `grader` | Sonnet | `docs/CHECKS.md` の状態欄、`docs/PROGRESS.md` | 検証・mutants・外部ツールでの確認 |
| security | `security-auditor` | Sonnet | なし（読むだけ） | 監査 |
| release | `release-auditor` | Sonnet | なし（読むだけ） | `/preflight` |
| ui-review | `ui-reviewer` | Sonnet | なし（読むだけ） | 画面の監査 |
| 調べ物 | `Explore` | Haiku | なし（読むだけ） | 資料・見本・ソースを調べる（lead の手順の中で） |
| `<app>-engine`・`<app>-ui` | 各アプリの M0 で作る | 同じ | M0 で決めて CLAUDE.md 2章の表に書く | そのアプリの実装 |

- **`lead` の手順は振らない。** 共有の型（ppew-core の `model`・`display_list`・`edit`）・`Cargo.toml`・`docs/DECISIONS.md`・版上げ・🛑 の質問はリードがする。調べ物だけ `Explore` に振ってよい。
- **担当が2つ並ぶ手順**（例「sheets-engine・sheets-ui」）は、先に書いた担当（土台）を振り、終わってから後の担当（画面）を振る。
- 監査役（security・release・ui-review）の指摘は、指摘の場所の持ち場の担当に振り直す。

#### ブランチは短命にする（CLAUDE.md 8章、2026-11-21 るりあの指示）
- **1手順＝1ブランチ。** `claude/<手順ID>`（例 `claude/SL-M8-5`）を、その手順を始める直前に main の最新から切る。
- 手順の検証と check.sh が通ったら、**その日のうちに** PR を作って自動マージに回し、マージされたらブランチは手元もリモートも消す（D-101。前は PR なしで main にマージ）。
- 長く生きる作業ブランチ（マイルストーンごと・アプリごとのブランチなど）は作らない。次の手順は、マージ後の main から新しく切る。
- 手順が終わらずにセッションを閉じるときは、途中まででもコミットして push し、HANDOFF の「いまの位置」にブランチ名を書く。次のセッションはそれをマージしてから進める。

#### 1人だけ振るとき
`claude/<手順ID>` を main から切り、`isolation` なしで振る。報告を受けたら検証して main にマージする。

#### 並列に振るとき（1章の「⇉ 並列」の行）
- **6コアの決まりが ⇉ 並列より優先（2026-11-29 るりあ。前は 4 コア）。cargo 1本は 3 並列（`.cargo/config.toml` の build.jobs=3）で、ビルド・テスト・mutants を走らせる担当は同時に 2 人まで（3×2=6、残り 2 コアは空けておく）。** mutants を回している間は、ほかにビルドする担当を動かさない。2人同時に振るときは持ち場が重ならない組（例: 次の手順の engine と今の手順の ui）だけ。同じ作業ツリーで2人がビルドすると target を取り合うので、2人目は `isolation: "worktree"` で振り、worktree の target は `CARGO_TARGET_DIR` を共有しない（ディスクに注意）。
- 1つのメッセージで複数の Agent 呼び出しを出す。**持ち場が重ならない担当だけ**を同時に動かす（同じ担当を2つ同時に動かさない）。
- 書く担当には `isolation: "worktree"` を付ける（別ブランチになる）。読むだけの担当（grader の確認・監査役・Explore）は付けない。
- 全員が戻ったら、1人ずつ check.sh を見てから main にマージする。マージの後に `touch crates/*/src/lib.rs crates/*/tests/*.rs` をしてから全体の check.sh（古いテストのバイナリ対策。HANDOFF「既知の問題」）。
- 終わった worktree とブランチは消す。

#### 依頼の文のひな形（毎回これを埋めて渡す）
```text
手順 <ID>（docs/ROADMAP.md）／PLAN <app> <タスク ID> を担当してください。
やること: <ROADMAP の中身をそのまま>
最初に読む: CLAUDE.md、docs/<app>/SPEC.md の <AC の行>、docs/<app>/PLAN.md の <タスク>、<関係する API-NOTES>
持ち場: <上の表の持ち場>。それ以外は編集しない。共有の型や公開 API の変更が要るなら、自分で直さず止めて「必要な変更」を報告する。
同時に動いている担当: <名前と持ち場。触らない>（いなければ「なし」）
検証: <ROADMAP の検証コマンド> と bash scripts/check.sh
完了の判定: <ROADMAP の完了。無ければ「検証が通る」>
コミット: git add <自分の変えたパス> だけ。他人の変更を git stash しない。強制 push しない。
報告: 通した AC・残り・必要な共有層の変更・手動確認待ちに足すもの（短く）。
```

---

## 1. チェックリスト

### Slides M7 の仕上げ → 1.3.0（slides/PLAN.md M7）

⇉ 並列: SL-M7-1 の後、SL-M7-2（io）と SL-M7-3（ui）を同時に。

- [x] **SL-M7-1** M7 の範囲の mutants の続き（299件中 約210件で中断。未検査は `slideshow/presenter.rs`・`clock.rs` の後半）｜担当 grader｜検証 `cargo mutants --jobs 1 -f crates/ppew-slides/src/slideshow/presenter.rs -f crates/ppew-slides/src/slideshow/clock.rs`｜完了: missed の一覧（印のあるものを除いた分）が報告にある
- [x] **SL-M7-2** io の missed（`save_pml/notes.rs:52` のガード→false）を殺すテスト｜担当 io｜検証 `cargo mutants --jobs 1 -f crates/ppew-ooxml/src/save_pml/notes.rs`｜完了: caught になる、または `// mutants: equivalent — 理由`
- [x] **SL-M7-3** ui の missed（`notes_pane.rs` :20 `/`→`%`・`*`、:50 show→()、:57 insets 削除、:58 wrap 削除、:112 `+`→`-`）と SL-M7-1 で出た分を殺すテスト｜担当 ui｜検証 `cargo mutants --jobs 1 -f crates/ppew-slides/src/notes_pane.rs`（＋SL-M7-1 のファイル）｜完了: 同上
- [x] **SL-M7-4** M7 の検証のやり直し（check.sh・mutants の再確認・`docs/CHECKS.md` の AC-039・040）｜担当 grader｜検証 `bash scripts/check.sh`
- [x] **SL-M7-5** 1.3.0 に上げる｜担当 lead｜検証 `python3 scripts/project_check.py`

### Slides M8 コメント → 1.4.0（slides/PLAN.md M8、D-023〜025）

済み: T00a 出典、T00b 調査、T01 土台、T02a 新しい形式（p188）を読む、T03a+b 一覧の表示と作者名。

⇉ 並列: io の列（SL-M8-1→2→3）と ui の列（SL-M8-4→5→6→7）を同時に。SL-M8-9→10（io）は SL-M8-8 の後。

- [x] **SL-M8-1** 自作の見本に「従来の形式だけのコメント」のスライドを足す（`scripts/make_fixtures.py`。python-pptx はコメントを作れないので XML を直接足す）｜担当 io｜検証 `python3 scripts/make_fixtures.py` のあと `cargo test -p ppew-ooxml load_fixtures`
- [x] **SL-M8-2** T02b 従来の形式（`commentAuthors.xml`・スライドごとのコメント部品）を読む。表示だけ・編集不可の印を付ける（D-024・025）｜担当 io｜検証 `cargo test -p ppew-ooxml comments`｜完了: 新旧が並ぶスライドで両方が読める
- [x] **SL-M8-3** 従来の形式の部品が、触らなければバイト単位でそのまま残る｜担当 io｜検証 `cargo test -p ppew-ooxml roundtrip`
- [x] **SL-M8-4** 読み込みの警告 `BrokenComments` の文言を出す（T02a の残り。`open::warnings_message`）｜担当 ui｜検証 `cargo test -p ppew-slides open`
- [x] **SL-M8-5** T03c-a コメントの追加と削除（`Op::InsertComment`・`Op::DeleteComment` を通す。閲覧モードでは出さない。AC-042）｜担当 ui｜検証 `cargo test -p ppew-slides comments_panel`
- [x] **SL-M8-6** T03c-b 返信と解決（`Op::SetCommentResolved` ほか）。従来の形式のコメントは `EditError::CommentLocked` の文言を出す｜担当 ui｜検証 同上
- [x] **SL-M8-7** T03d スライド上の印（クリックで一覧の該当へ）と ⌘K への登録（AC-044）｜担当 ui｜検証 `cargo test -p ppew-slides comments_panel command_palette`
- [x] **SL-M8-8** るりあの見本（PowerPoint でコメント・返信・解決済み・位置指定を付けた .pptx）を待つ（G-01）。届いたらリポジトリの外で展開し、p:ext の uri・pos の単位・作者の userId/providerId・部品名・新旧の併記を `docs/vendor/ooxml-comments/API-NOTES.md` の6章に書く（資料の文字列は書かない）｜担当 lead（調べ物は Explore）
- [x] **SL-M8-8b**（D-118）自作の見本 `scripts/make_fixtures.py` のコメントを実物の形に直し（API-NOTES 7章。pos のある変種は1つ残す）、コメントのモデルに付け先の図形の番号を足して読む｜担当 io（今回に限り ppew-core の model の欄の追加を許可）｜検証 `cargo test -p ppew-ooxml comments`
- [x] **SL-M8-7b**（D-118、AC-044）pos の無いコメントにも印を出す（図形の右上／スライドの右上）｜担当 ui（8b の後）｜検証 `cargo test -p ppew-slides comments_panel`
- [x] **SL-M8-5b** 保存でコメントの編集（Change::Comments）を黙って落とさない: 書く実装（SL-M8-9・10）まで、save_pml は `SaveError::Unsupported`（コメントを保存できない旨）を返す。comments.pptx で InsertComment・DeleteComment・InsertCommentReply・SetCommentResolved を各々適用して保存し、Unsupported か完全な読み戻しのどちらかになるテスト、コメント以外の編集は保存できるテスト。画面の保存失敗の文言がコメントのせいと分かること（ui が要るなら別手順）｜担当 io｜検証 `cargo test -p ppew-ooxml comments_unsupported`
- [x] **SL-M8-5c** 保存できないコメント編集の扱い（ui）: 自動保存・⌘S が `SaveError::Unsupported`（コメント）で失敗したとき、2秒ごとに失敗を繰り返さず（同じ編集の状態で再試行しない）、利用者に「コメントの追加・変更・削除はまだ保存できません。コメントを使わない編集は保存されます」と分かる通知を出す。コメント付きスライドの複製（new_slide の経路）でコメントが黙って落ちる件は、複製時にコメントを複製先へ持ち越さない旨をテストで固定する（io の保存は触らない）｜担当 ui｜検証 `cargo test -p ppew-slides autosave comments_panel`
- [x] **SL-M8-9** T02c-a 変えたコメントの部品だけを書き直す（D-015 の base 比較に乗せる）｜担当 io｜検証 `cargo test -p ppew-ooxml comments_roundtrip`
- [x] **SL-M8-10** T02c-b コメントが無かったスライドに、新しいコメントの部品・作者の部品・関係・`[Content_Types].xml` を作る｜担当 io｜検証 同上
- [x] **SL-M8-11** 書いた .pptx を python-pptx と unzip で読み返す（外部ツールの確認。CLAUDE.md 8章）。PowerPoint での表示は手動確認待ちへ｜担当 grader
- [x] **SL-M8-12** T04 M8 の検証（check.sh・AC-041〜044・mutants の範囲は M8 で変えたファイル）→ missed を担当へ振り分けて殺すまで｜担当 grader（missed は io / ui）｜検証 `bash scripts/check.sh`
- [x] **SL-M8-13** 版を上げる（0章「終わった順に次の番号」。1.4.0 は古い）｜担当 lead

### Slides M9 アニメーション → 1.5.0（slides/PLAN.md M9）

⇉ 並列: SL-M9-3 の後、render の列（4→5→6）・io の列（7→8→9→10）・ui の列（12→13）を同時に。SL-M9-11（ui）は render と io の列が終わってから。

- [x] 🛑 **SL-M9-1** T00 アニメーションの公式資料を取り込む（fresh-docs。learn.microsoft.com が読めなければ ooxmlsdk 0.15.0 の生成スキーマ）→ `docs/vendor/ooxml-animation/API-NOTES.md`。種類の一覧と範囲を G-02 の既定の答えで決める｜担当 lead（調べ物は Explore）
- [x] **SL-M9-1b** 照合できなかった部分（filter の値・各動作要素の属性・列挙型の値・prstTrans の一覧）を Learn のクラス／プロパティのページと [MS-OI29500]・[MS-PPTX] で埋める。ooxmlsdk の crate は取得しない。SL-M9-4 と SL-M9-8 の前に済ませる｜担当 lead（調べ物）｜完了: API-NOTES の「不明」が減り、残りは生のまま保持と書いてある
- [x] 🛑 **SL-M9-2** T01 土台: `EffectKind`・`TransitionKind` を一覧どおりに増やす（`Other` は残す）、`AnimationStep.trigger_shape`、`Op::SetAnimation`。公開 API の変更（足すだけ。2章の既定の答え）｜担当 lead｜検証 `cargo test -p ppew-core edit_undo`
- [x] **SL-M9-3** T02 の置き場所 = `crates/ppew-core/src/layout/animation.rs`（D-029）｜担当 lead
- [x] **SL-M9-4** T02-a 入場・退場の見た目の計算（時刻を渡すと位置・大きさ・透明度を返す純粋な関数）｜担当 render｜検証 `cargo test -p ppew-core animation`
- [x] **SL-M9-5** T02-b 強調の見た目の計算｜担当 render｜検証 同上
- [x] **SL-M9-6** T02-c 軌跡の見た目の計算と、描画命令のスナップショット｜担当 render｜検証 `cargo test -p ppew-core animation snapshot`
- [x] **SL-M9-7a** 保存でアニメーションの編集を黙って落とさない: `slide.animation != base.animation` のとき（SL-M9-9 が書くまで）`SaveError::Unsupported`（アニメーション）を返す。Op::SetAnimation で変えて保存するテスト、ほかの編集は保存できるテスト（SL-M8-5b と同じ形）｜担当 io｜検証 `cargo test -p ppew-ooxml animation_unsupported`｜SL-M9-9 で外す
- [x] **SL-M9-7** 自作の見本を種類ごとに増やす（`scripts/make_fixtures.py` の `animation()` を拡張）｜担当 io
- [x] **SL-M9-8** T03-a 全種類とトリガーを読む（**動作の要素 → 種類**で読む。presetID → 種類にしない（D-029・D-030）。`Effect.start`（nodeType）・`preset`・`motion_path`・`AnimationStep.trigger_shape` も入れる）（`pml/timing/mod.rs:5` の「読まない」部分）｜担当 io｜検証 `cargo test -p ppew-ooxml timing_kinds`
- [x] **SL-M9-9** T03-b `Op::SetAnimation` の結果を `p:timing` に書く（`fix_timing` の決まりに従う）｜担当 io｜検証 `cargo test -p ppew-ooxml animation_edit_roundtrip`
- [x] **SL-M9-10a** 切り替えの各要素の専用の属性と方向の型（cut・dissolve・pull・split・blinds・checker・circle・comb・diamond・newsflash・plus・random・randomBar・strips・wedge・wheel・zoom と p14 の主なもの）を Learn の公開ページで確かめ、API-NOTES 3.4 を埋める（ダウンロードしない）｜担当 lead（調べ物）
- [x] **SL-M9-10b** 10a の結果で `TransitionKind` に variant を足す（出典どおりの値の形。確認できない種類は `Other` のまま）｜担当 lead｜検証 `cargo test -p ppew-core edit_undo`
- [x] **SL-M9-10** T04 画面切り替えの残りの種類を読み書きする（SL-M9-10b で足した p: の種類。p14・p15 は `Other` で元の XML を保つ（D-031））（属性を出典で確かめてから、種類と持つ値の形を決めてリードに知らせる。リードが `TransitionKind` に足す。書くとき、`Other` だけが「元の子を残す」で、利用者が選んだ種類を書けないなら `Unsupported` を返す。`save_pml/transition.rs` の shortcut 印を外す）（SL-M9-9 の後。同じファイルを触る）｜担当 io｜検証 `cargo test -p ppew-ooxml timing_kinds transition_edit_roundtrip`
- [x] **SL-M9-11** T05 スライドショーで全種類を再生する。一覧に無い種類は表示だけ、退場は終わったら消す｜担当 ui｜検証 `cargo test -p ppew-slides slideshow`
- [x] **SL-M9-12** T06-a 右パネル: 一覧・追加・削除・順番｜担当 ui｜検証 `cargo test -p ppew-slides animation_panel`
- [x] **SL-M9-13** T06-b 右パネル: 開始（クリック・直前・同時）・遅れ・長さ・種類、⌘K への登録｜担当 ui｜検証 `cargo test -p ppew-slides animation_panel command_palette`
- [x] **SL-M9-14** T07 M9 の検証（AC-035〜037・043・044。mutants は ppew-core の animation と ppew-ooxml の pml/timing）→ missed を殺すまで｜担当 grader
- [x] **SL-M9-15** 1.4.0 に上げる（D-028: PLAN の 1.5.0 は 1.4.0）｜担当 lead

### Slides M10 動画・音声と第2段階の判定 → 2.0.0（slides/PLAN.md M10）

⇉ 並列: SL-M10-2 の後、io の列（3→4）と render（5）を同時に。SL-M10-8（security）・9（perf）・10（grader）も同時に。

- [x] 🛑 **SL-M10-1** T00 （D-033） 再生に使う依存 crate を G-03 の既定の答えで仮決め｜担当 lead
- [x] **SL-M10-1b** 動画・音声の XML の出典調査（`docs/vendor/ooxml-media/API-NOTES.md`。未確認の点あり→D-034）｜担当 general
- [x] 🛑 **SL-M10-2** （D-034） T01 土台: 図形に `media: Option<Media>`（種類・部品名・外部かどうか）。公開 API の変更（足すだけ）｜担当 lead｜検証 `cargo test --workspace`
- [x] **SL-M10-3** T02-a `a:videoFile`・`a:audioFile` と関係を読み、保存で部品をそのまま残す｜担当 io｜検証 `cargo test -p ppew-ooxml media_roundtrip`
- [x] **SL-M10-4** T02-b 外部を指す関係（`TargetMode="External"`）は再生しない印にする（AC-045）｜担当 io｜検証 `cargo test -p ppew-ooxml external_media`
- [x] **SL-M10-5** T03 ポスターの枠と「この動画は再生できません」「外部の動画は再生しません」の枠の描画命令｜担当 render｜検証 `cargo test -p ppew-core snapshot media`
- [x] **SL-M10-6** T04-a Mac での再生（停止・一時停止・先頭に戻す、次のスライドで止める）｜担当 ui｜検証 `cargo test -p ppew-slides media_playback`
- [x] **SL-M10-7** T04-b Windows は再生せずポスター＋「再生できません」の枠（D-033 (4)。Media Foundation は後で。手動確認待ちと既知の差に記録）｜担当 ui
- [x] **SL-M10-8** T05-a 新しく読む部品（ノート・コメント・動画・アニメーション）の上限と外部参照の監査（AC-045）→ 指摘を io / ui へ｜担当 security
- [x] **SL-M10-9** T05-b AC-046 の計測（`cargo run -p ppew-slides --release --bin bench-open -- <50枚の見本>`）｜担当 perf
- [x] **SL-M10-10** T05-c fuzz（nightly を一時的に入れて `cargo +nightly fuzz run load_pptx -- -max_total_time=300`）｜担当 grader
- [x] **SL-M10-11** T05-d AC-033〜046 の判定、`docs/CHECKS.md`・`docs/POWERPOINT_PARITY.md`（2〜12節・14.1）・`docs/PROGRESS.md` の更新｜担当 grader
- [x] **SL-M10-12** T05-e `/preflight`（release-auditor・ui-review の最終確認）｜担当 release・ui-review
- [x] **SL-M10-13** 1.5.0 に上げる（D-035: 2.0.0 は M8 の保存の後）｜担当 lead
- [ ] ⏸ **SL-M8-14** M8 の保存（SL-M8-8〜13）が終わったら第2段階の判定（AC-041・043）をやり直して 2.0.0 に上げる｜担当 grader → lead｜見本待ち
- [x] 🛑 **SL-M10-14** （D-036） 次に何をするかを G-04 の既定の答えで仮決め（Sheets へ）｜担当 lead

### Sheets（sheets/PLAN.md）

#### M0 準備
- [x] 🛑 **SH-M0-1** G-10・G-11 を既定の答えで仮決めし、実物の見本10個と 5000rows.xlsx（`~/ppew-fixtures/sheets/`）を HANDOFF「待っていること」に書く（G-14。待たない）｜担当 lead
- [x] **SH-M0-2** 返事を DECISIONS に D-xxx で残す。CLAUDE.md の冒頭（いま作っているアプリ）・ディレクトリ配置・2章の表を Sheets 用に直し、`docs/sheets/CLAUDE.draft.md` から Sheets に固有の決まりだけを足す（G-12）｜担当 lead
- [x] **SH-M0-3** 実装担当 `sheets-engine`（`crates/ppew-sml/`）と `sheets-ui`（`crates/ppew-sheets/`）を `.claude/templates/implementer.md` から作る｜担当 lead
- [x] **SH-M0-4**（D-038） IronCalc・csv・encoding_rs の最新版を調べて報告し（G-13）、fresh-docs で `docs/vendor/ironcalc/API-NOTES.md` を作る｜担当 lead（調べ物は Explore）
- [x] **SH-M0-5** `crates/ppew-sml`・`crates/ppew-sheets` を workspace の `members` に足し、ppew-core を path 依存にする。ダークの空ウィンドウ（ppew-slides の起動部分を手本に）｜担当 sheets-ui｜検証 `bash scripts/check.sh`、`cargo run -p ppew-sheets`（この Mac で目視）
- [x] **SH-M0-6** 1.5.1（G-11=A: Sheets の節目は小さい番号） M0 の版（G-11 の返事に従う）｜担当 lead

#### M1 PoC
⇉ 並列: sheets-engine の列（SH-M1-1→3→4）と sheets-ui（SH-M1-5）を同時に。SH-M1-2（grader）は 1 の後、SH-M1-6（perf）は 5 の後。

- [x] **SH-M1-1** T01-a `crates/ppew-sml/tests/calc_match.rs` の枠: 見本を IronCalc で読んで再計算し、Excel の保存値と全数式セルを比べる。`PPEW_FIXTURES` が無ければ飛ばす。自作の小さな見本で動くことも確かめる｜担当 sheets-engine｜検証 `cargo test -p ppew-sml --test calc_match`
- [ ] ⏸ **SH-M1-2**（実物の見本待ち。自作見本 calc_basic では不一致 0。実物が来たら回す）T01-b 実物の見本10個で回し、不一致を関数ごとに集計して `docs/PROGRESS.md` に書く｜担当 grader｜検証 `PPEW_FIXTURES=~/ppew-fixtures/sheets cargo test -p ppew-sml --test calc_match`
- [x] **SH-M1-3** T02-a IronCalc が保持しない部品（グラフ・ピボット・入力規則・条件付き書式・名前など）の一覧を見本から作る｜担当 sheets-engine
- [x] **SH-M1-4** T02-b それらを ppew-ooxml で読み込み時のまま書き戻し、部品と XML 要素を比べるテスト｜担当 sheets-engine（ppew-ooxml を変えるなら io）｜検証 `PPEW_FIXTURES=~/ppew-fixtures/sheets cargo test -p ppew-sml --test roundtrip`
- [x] **SH-M1-5** T03-a 見えている範囲だけを描く表（行番号・列記号・値・基本の書式）｜担当 sheets-ui
- [x] **SH-M1-6** T03-b 開く時間とスクロールの計測ツール（bin の名前は `sheets-bench-open`。G-12）｜担当 perf｜検証 `cargo run -p ppew-sheets --release --bin sheets-bench-open -- ~/ppew-fixtures/sheets/5000rows.xlsx`
- [x] 🛑 **SH-M1-7** （D-039。仮の合格 1.5.2） T04 PoC の判定（実物の見本が無ければ仮の判定）。不合格なら G-15 の既定の答えで進む。M1 の版｜担当 lead

#### M2 表示と計算
⇉ 並列: sheets-engine の列（SH-M2-1→2→3→7🛑→8→9）と sheets-ui の列（SH-M2-4→5→6→10→11）を同時に。

- [x] **SH-M2-1** T01-a ppew-core の上限つき読み込みを通す・壊れたファイルのテスト｜担当 sheets-engine｜検証 `cargo test -p ppew-sml security`
- [x] **SH-M2-2** T01-b .xls（office_oxide）と .xlsm（マクロを実行せず保持）｜担当 sheets-engine｜検証 `cargo test -p ppew-sml formats`
- [x] **SH-M2-3** T01-c CSV / TSV（文字コード判定、数式として評価しない）と CSV 保存の警告｜担当 sheets-engine｜検証 同上
- [x] **SH-M2-4** T02 編集画面の骨組み（道具バー・数式バー・表・シートタブ・合計表示・右パネルの枠、幅1280未満で右パネルを畳む、起動画面）｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets ui_layout`
- [x] **SH-M2-4b** ppew-sml に `sheet_dims`・`cell_text`・`cell_input` を足す｜担当 sheets-engine
- [x] **SH-M2-4c** ppew-sheets の `SheetGrid::from_workbook` を差し替え、定数セルも表示する｜担当 sheets-ui
- [x] **SH-M2-5a**（e26a95a 済み。Excel 準拠の換算への修正は SH-M2-5a2） ppew-sml に書式の取得関数（`cell_style`・`merges`・`col_widths`・`row_heights`・非空セルの列挙）｜担当 sheets-engine
- [x] **SH-M2-5**（5b で配線・可変幅まで） T03-a 数値の形式・フォント・色・罫線・結合・配置・折り返しの描画｜担当 sheets-ui（共用の描画を変えるなら render）｜検証 `cargo test -p ppew-sheets render_format`
- [x] **SH-M2-6a** ppew-sml に条件付き書式の取得（`conditional_format(sheet,row,col)`）と書式だけのセルの列挙（`styled_cells(sheet)`）を足す｜担当 sheets-engine
- [x] **SH-M2-6**（条件付き書式・書式セル・engine の font_name は済み。残りは UI のフォントの代わりの通知＝SH-M2-6c。フォントの代わりは ppew-core `layout::FontSystem` と Slides の `MissingFonts`（ppew-slides/src/ui）を手本に） T03-b 条件付き書式の描画、無いフォントの代わりと通知｜担当 同上｜検証 同上
- [x] 🛑 **SH-M2-7** （D-040: fork しない） T04-0 IronCalc に無い関数の足し方を仮決め（**既定: fork して足す。ただし D-039: 先に足りない関数を一覧にし、空なら取り込まない**。上流への提案は後で）し、DECISIONS に書く｜担当 lead
- [x] **SH-M2-8**（D-040: IronCalc に既にある。足りない6個は実物の見本待ち） T04-a〜g 主要7分類（数学・統計・論理・文字列・日付と時刻・検索と行列・配列）を1分類ずつ足す（1分類＝1手順。着手時にここへ7行に分けて書く）｜担当 sheets-engine｜検証 `cargo test -p ppew-sml functions`、`cargo test -p ppew-sml --test calc_match`
- [x] **SH-M2-5a2** style.rs の換算を Excel 準拠に（列 round(w*7+5)・既定 64px、行 pt*96/72・既定 20px）｜担当 sheets-engine
- [x] **SH-M2-9a** 編集後の数式セルの保存値（`<v>`）を IronCalc の再計算結果で書く（D-039。画面の保存の配線より前）｜担当 sheets-engine
- [x] **SH-M2-9** T04-h 依存セルだけの再計算、循環参照の警告、外部参照と Web 関数は確認してからだけ、未対応の関数は保存値を表示して印｜担当 sheets-engine｜検証 `cargo test -p ppew-sml functions`
- [x] **SH-M2-10**（既定の印刷設定。取得は SH-M2-10b） T05 印刷設定（用紙・向き・印刷範囲・拡大縮小）に従うページ分割と PDF 出力（ppew-core の `render_pdf`。A4 の縦横は `shared_contract.rs` で確認済み）｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets pdf_export`
- [x] **SH-M2-10b**（engine は済み。UI の配線は SH-M2-6c に統合）ppew-sml に印刷設定の取得（`print_setup`）、ppew-sheets の PrintSetup へ配線｜担当 sheets-engine → sheets-ui
- [x] **SH-M2-11**（Windows の cargo check は mingw が無く未実行＝手動確認待ち。PDF 保存先の USERPROFILE 対応は済み） T06 Windows 対応（この Mac では cross の cargo check まで。計測は手動確認待ち）｜担当 sheets-ui
- [x] **SH-M2-12**（2026-11-26 済み。印なし missed 0、1.5.3。D-042）M2 の検証と版（check.sh・CHECKS・mutants は M2 で変えたファイル）｜担当 grader → lead

#### M3 編集
⇉ 並列: SH-M3-1 の後、sheets-engine の列（5→6→7→8→9→10）と sheets-ui の列（2→3→4→11→12）を同時に。SH-M3-5 の画面は engine の後。

- [x] **SH-M3-0a**（D-041）共通の画面部品の crate `crates/ppew-ui` を workspace に足す（gpui を path ではなく workspace 依存で。ppew-core・ppew-ooxml には入れない）。CLAUDE.md の配置・2章の表に持ち場（ui-engineer）を足す｜担当 lead｜検証 `bash scripts/check.sh`
- [x] **SH-M3-0b**（D-041）Slides の部品のうち Sheets M3 で使うもの（ボタン `viewer/button.rs`・配色 `theme.rs`・コマンド検索・文字の入力の核（IME を含む）・パネル・通知）を ppew-ui に移し、ppew-slides はそれを使う。振る舞いは変えない。大きければ a/b に分ける｜担当 ui｜検証 `bash scripts/check.sh`（Slides のテストが全部通る）
  - [x] **SH-M3-0b-a** 配色 `theme.rs`・ボタン `viewer/button.rs`・1行の文字入力の核 `ui/line_input.rs`・右パネルの小部品（`viewer/panel.rs` の heading・hint・row・button）を ppew-ui に移す｜担当 ui｜検証 `bash scripts/check.sh`
  - [x] **SH-M3-0b-b** コマンド検索のアプリに依らない部分（あいまい検索・候補の並べ方・一覧の描画。Slides 固有のコマンドの列挙は ppew-slides に残す）と通知バーを ppew-ui に移す｜担当 ui｜検証 `bash scripts/check.sh`
- [x] **SH-M3-0c**（D-041）ppew-sheets の自前のボタン・配色などを ppew-ui に置き換える｜担当 sheets-ui｜検証 `bash scripts/check.sh`

- [x] **SH-M3-1** T01 編集の操作と元に戻す（200回）、変更箇所を保存へ伝える｜担当 sheets-engine｜検証 `cargo test -p ppew-sml edit_undo`
- [x] **SH-M3-2** T02-a セルの入力（Excel と同じキー操作）。キーとマウスの決まりは `sheet_view.rs`（GPUI なし）に書いてテストし、main.rs の `key_down`・`mouse_*`（関数全体に untested の印）は配線だけに保つ（印の下に計算を足すと mutants から黙って外れる）｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets cell_input`
  - [x] **SH-M3-2b** ppew-ui の `LineInput` にカーソル位置（左右・Home・End での移動、カーソル位置への挿入と Backspace/Delete、`character_index_for_point`・`selected_text_range` がカーソル位置を返す）を足す。Slides の使い方（コマンド検索・右パネルの欄）の振る舞いは変えない｜担当 ui｜検証 `cargo test -p ppew-ui line_input` と `bash scripts/check.sh`
  - [x] **SH-M3-2c** Sheets: F2・ダブルクリック・数式バーの編集中の矢印でカーソル移動（2b を使い `cell_key` の Ignore の shortcut を外す）、編集していないときの Delete でセルを空にする、元に戻したとき変わったセルへ選択を動かす、F6 で表・数式バー・道具バー・シートタブの間を焦点移動（Tab が表の中の移動になったため。Excel の F6 に倣う）｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets cell_input`
  - [x] **SH-M3-2d** ppew-sml: 複数のセルの入力を1歩の元に戻すにまとめる操作（`Edit` の variant。再計算は最後に1回）と、`undo`・`redo`・`apply` が変わったセルの位置を返す（D-043 の履歴に乗せる）｜担当 sheets-engine｜検証 `cargo test -p ppew-sml edit_undo`
  - [x] **SH-M3-2e** ppew-sheets: 範囲の Delete を 2d のまとめる操作に、`Book` の `undo_at`・`redo_at` を 2d の戻り値に置き換えて消す｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets cell_input`
- [x] **SH-M3-3** T02-b 数式の入力（参照の選択・F4・関数の候補と引数の説明）。IME は手動確認待ち。キーとマウスの決まりは `sheet_view.rs`（GPUI なし）に書いてテストし、main.rs の `key_down`・`mouse_*`（関数全体に untested の印）は配線だけに保つ（印の下に計算を足すと mutants から黙って外れる）｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets formula_input`
  - [x] **SH-M3-3b** ppew-sml: IronCalc が対応する関数の一覧と、各関数の引数の形（名前・省略できるか・くり返せるか。日本語の引数名）を返す API｜担当 sheets-engine｜検証 `cargo test -p ppew-sml functions`
  - [x] **SH-M3-3d** ppew-sml: セルの入力（`apply`・`undo`・`redo`・`set_input`）の再計算で IronCalc が panic しても受け止めて `Err` にし、Workbook を壊さないことを確かめる（例 `=XNPV(1,2)`。`recalculate` は catch_unwind 済み）。受け止めていない経路があれば直す｜担当 sheets-engine｜検証 `cargo test -p ppew-sml edit_undo`
  - [x] **SH-M3-3c** ppew-sheets: `formula_input.rs` の仮の表 `FUNCS`（33個、shortcut 印）を 3b の API に置き換える｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets formula_input`
- [x] **SH-M3-4** T03 書式の編集と右パネル｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets format_edit inspector`
  - [x] **SH-M3-4a** ppew-sml: 書式の操作（範囲に数値の形式・フォント・太字斜体下線・文字色・塗り・罫線・配置・折り返し・結合と解除）を `Edit` に足し、1歩の元に戻すで戻す（D-043）。保存がまだ書式の変更を書けないなら、黙って落とさず `SaveError::Unsupported`（書式）を返す（Slides の SL-M8-5b と同じ形。書くのは SH-M5-1）｜担当 sheets-engine｜検証 `cargo test -p ppew-sml format_edit edit_undo`
  - [x] **SH-M3-4a2** 円の丸め（IronCalc 0.9.1 は 1234.5 を `"¥"#,##0` で ¥1,234 と偶数へ丸める。Excel は ¥1,235）: (1) ppew-sml の表示（`cell_text`）から IronCalc の数値の書式化を呼べるか確かめ、呼べるなら固定小数の書式だけ値を先に丸める（15桁に丸めてから書式の小数桁で 0 から遠い方へ。% は100倍してから。指数・分数は今のまま）。テスト: 1234.5/`¥#,##0`→¥1,235、-1234.5→-¥1,235、2.675/`0.00`→2.68、0.5/`0`→1、0.125/`0.0%`→12.5%。(2) `ROUND(2.5,0)`・`ROUND(-2.5,0)`・`TEXT(1234.5,"#,##0")` を評価し、計算も偶数丸めなら既知の差として報告（直さない。fork の判断は実物の見本の後）｜担当 sheets-engine｜検証 `cargo test -p ppew-sml number_format`
  - [x] **SH-M3-4a3** 負の符号落ち: IronCalc 0.9.1 の format_number は表示が1単位ちょうどの負の数で符号を落とす（-1 を `0` で「1」、-0.005 を `0.00` で「0.01」）。ppew-sml の表示の経路（round.rs の number_text）で直す（fork しない）。負のセクションが別にある書式（`0;(0)` など）は今どおり。Excel の表示: -1/`0`→-1、-0.005/`0.00`→-0.01、-0.004/`0.00`→-0.00（Excel は -0.00 と出す。要確認なら今の IronCalc の値をテストで固定し報告）｜担当 sheets-engine｜検証 `cargo test -p ppew-sml number_format`
  - [x] **SH-M3-4b** ppew-sheets: 道具バーと右パネル（選んだセルの書式だけ）から 4a の操作を使う。保存できない旨の通知｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets format_edit inspector`（`Applied.cells` は中身のあるセルだけ。書式の操作とその元に戻す・やり直すの後は表示範囲を全部描き直す。保存できない文言は ppew-sml の Unsupported の文をそのまま出す）
  - [x] **SH-M3-4c** ppew-sheets: 縦の配置を表に描く（`CellStyle`・`plan_grid`）、文字を大きくしたら行の高さを広げる（Excel の自動の高さ。高さを手で決めた行は除く）、右パネルを F6 で回る順に入れる｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets render_format`
  - [x] **SH-M3-4d** ppew-sml に行ごとの「高さを手で決めたか」（IronCalc の `Row.custom_height`）を返す API を足し、ppew-sheets の `grow_rows` の仮の判定（ht を持つ行をすべて手で決めた扱い、shortcut 印）を置き換える｜担当 sheets-engine → sheets-ui｜検証 `cargo test -p ppew-sml style` と `cargo test -p ppew-sheets render_format`
- [x] **SH-M3-5** T04 行・列・シートの操作（列・行の見出しを押して列全体・行全体を選べるようにする。ppew-sml に列・行の書式を返す API を足し、画面で列全体・行全体の書式を描く（SH-M3-4b の残り）。行・列の挿入削除では履歴・dirty・patch_cell の位置を付け直す。D-043）｜担当 sheets-engine（画面は sheets-ui）｜検証 `cargo test -p ppew-sml structure_edit`
  - [x] **SH-M3-5a** ppew-sml: 行・列の挿入と削除を `Edit` に（数式の参照が Excel と同じく追従、1歩の元に戻す。履歴・dirty・patch_cell・書式の控えの位置を付け直す。保存で書けない間は Unsupported）｜担当 sheets-engine｜検証 `cargo test -p ppew-sml structure_edit`
  - [x] **SH-M3-5b** ppew-sml: 列の幅・行の高さの変更、行・列の非表示と再表示、シートの追加・削除・名前変更・並べ替え（名前変更で他シートの数式の参照が追従）を `Edit` に。列・行の書式を返す API｜担当 sheets-engine｜検証 `cargo test -p ppew-sml structure_edit`
  - [x] **SH-M3-5c** ppew-sheets: 列・行の見出しを押して列全体・行全体を選ぶ、見出しの右クリックか道具バー・右パネルから挿入・削除・幅・高さ・非表示、見出しの境目のドラッグで幅・高さ、シートタブの追加・削除・名前変更（ダブルクリック）・並べ替え（ドラッグ）、列全体・行全体の書式を描く（`Applied.sheets` が true ならシートタブとシートごとの控えを作り直す。今の `undo_redo` は cells が空だとすぐ戻るので、表示中の番号がシート数を超えうる。幅・高さ・非表示は structure: None・cells 空で返る。`col_formats` は1列ずつ。保存できない文言は ppew-sml の Unsupported の文をそのまま）｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets structure_edit`
    - [x] **SH-M3-5c-1** 列・行の見出しを押して列全体・行全体を選ぶ（Shift で広げる）、`col_formats`・`row_formats` で列全体・行全体の書式を描く｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets structure_edit`
    - [x] **SH-M3-5c-2** 見出しから挿入・削除・幅・高さ・非表示（右クリックか道具バー・右パネル）、見出しの境目のドラッグで幅・高さ｜担当 sheets-ui｜検証 同上
    - [x] **SH-M3-5c-3** シートタブの追加・削除・名前変更（ダブルクリック）・並べ替え（ドラッグ）。`Applied.sheets` でシートタブと控えを作り直し、`undo_redo` が cells 空ですぐ戻る件を直す｜担当 sheets-ui｜検証 同上
- [x] **SH-M3-6** T05-a コピー貼り付け｜担当 sheets-engine｜検証 `cargo test -p ppew-sml clipboard`
  - [x] **SH-M3-6a**（D-046） ppew-sml: 範囲のコピー・切り取り・貼り付け（すべて・値だけ・書式だけ）を `Edit` に（貼り付けで相対参照がずれる、切り取りの貼り付けは参照を移す、1歩の元に戻す）。タブ区切りの文字への書き出しと、タブ区切りの文字の貼り付け（数式として評価しない値はそのまま入力と同じ扱い）。保存で書けない分は Unsupported｜担当 sheets-engine｜検証 `cargo test -p ppew-sml clipboard`
  - [x] **SH-M3-6b** ppew-sheets: ⌘C・⌘X・⌘V と値だけ・書式だけの貼り付け（右クリックか ⌘K の前は道具バー・右パネル）、OS のクリップボード（GPUI）とタブ区切りの文字でやり取り、コピー範囲の点線、Esc で解除。決まりは GPUI なしのモジュールでテスト｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets clipboard`
- [x] **SH-M3-7** T05-b オートフィル｜担当 sheets-engine｜検証 `cargo test -p ppew-sml autofill`
  - [x] **SH-M3-7a**（D-047） ppew-sml: オートフィル（選んだ範囲から上下左右へ埋める。数値・日付の等差、曜日・月の名前の連続、文字の末尾の数字の連番、1セルの数値はコピー、数式は相対参照がずれる、書式も写す）を `Edit` に（1歩の元に戻す）。⌘D・⌘R（下・右へコピー）も｜担当 sheets-engine｜検証 `cargo test -p ppew-sml autofill`
  - [x] **SH-M3-7b** ppew-sheets: 選択範囲の右下のつまみのドラッグでオートフィル、⌘D・⌘R。決まりは GPUI なしのモジュールでテスト｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets autofill`
  - [x] **SH-M3-7c** ppew-sml: 1セルを上・左へ広げると連続が逆向きにならず先へ進む（`autofill.rs` の `series_value` の `alone` の step が向きに関係なく +1。行5の「月」を行3〜5へ→水,火,月。Excel は 土,日,月。日付・「Item 1」も同じ）を直し、AC-014 の4例を1セルで上・左へ伸ばすテストを足す｜担当 sheets-engine｜検証 `cargo test -p ppew-sml autofill`
- [x] **SH-M3-8** T06-a 並べ替えとフィルター｜担当 sheets-engine｜検証 `cargo test -p ppew-sml sort_filter`
  - [x] **SH-M3-8a**（D-048） ppew-sml: 範囲の並べ替え（複数の列・昇順降順・見出し行の有無。Excel と同じ順: 数値 < 文字 < 真偽値 < エラー < 空、文字は大文字小文字を区別しない。数式の相対参照は行とともに動く）を `Edit` に（1歩の元に戻す）。オートフィルター（範囲・列ごとの条件: 値の選択・数値と文字の条件）の設定と解除、条件で行を隠す（フィルターの非表示は手で隠した行と分けて持つ）。保存（`<autoFilter>`・隠した行）は書けない間は Unsupported（SH-M5-1 で書く）｜担当 sheets-engine｜検証 `cargo test -p ppew-sml sort_filter`
  - [x] **SH-M3-8b** ppew-sheets: 道具バー・右パネルから並べ替え（複数の列の指定）、見出しのフィルターのボタンと値の選択・条件の入力（右パネル）。決まりは GPUI なしのモジュールでテスト｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets sort_filter`
- [x] **SH-M3-9** T06-b 検索と置換、枠の固定｜担当 sheets-engine｜検証 `cargo test -p ppew-sml find_replace freeze`
  - [x] **SH-M3-9a**（D-049） ppew-sml: 検索（大文字小文字の区別・セル全体の一致・値か数式の中か・シートかブック全体・行順か列順、`*`・`?`・`~` のワイルドカード＝Excel と同じ）で当たったセルを順に返す、置換（1件・すべて。すべては1歩の元に戻す）を `Edit` に。枠の固定（行・列。IronCalc の frozen_rows/columns を使えるなら）を `Edit` に、もらったファイルの固定を読む。保存で書けない間は Unsupported｜担当 sheets-engine｜検証 `cargo test -p ppew-sml find_replace` と `cargo test -p ppew-sml freeze`
  - [x] **SH-M3-9b** ppew-sheets: ⌘F・⌘H（Windows は Ctrl+F・Ctrl+H）の検索と置換の欄（次へ・前へで該当セルを選ぶ、置換・すべて置換、条件の切り替え）、枠の固定（道具バーか右パネル。選択セルの上と左を固定・解除）と、固定した行・列をスクロールしても残す描画。決まりは GPUI なしのモジュールでテスト｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets find_replace` と `cargo test -p ppew-sheets freeze`
- [x] **SH-M3-10** T07 条件付き書式と入力規則の編集｜担当 sheets-engine｜検証 `cargo test -p ppew-sml conditional_format validation`
  - [x] **SH-M3-10a**（D-050） ppew-sml: 条件付き書式（セルの値・上位下位・データバー・カラースケール・数式）の追加・変更・削除を `Edit` に（1歩の元に戻す、表示の `conditional_format` に反映）。入力規則（リスト・整数・小数・日付・文字の長さ・ユーザー設定の数式）の読み込みと追加・変更・削除、入力の判定（リスト外は警告の文言、停止・注意・情報の種類）、リストの候補を返す API。もらったファイルの全種類の入力規則は保持。保存で書けない間は Unsupported｜担当 sheets-engine｜検証 `cargo test -p ppew-sml conditional_format` と `cargo test -p ppew-sml validation`
  - [x] **SH-M3-10b** ppew-sheets: 右パネルから条件付き書式の追加・変更・削除、入力規則の作成、リストのセルにプルダウン（▼で候補の一覧、選ぶと入力）、リスト外の入力の警告（停止なら確定させない）。決まりは GPUI なしのモジュールでテスト｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets conditional_format` と `cargo test -p ppew-sheets validation`
- [x] **SH-M3-11** T08 コマンド検索｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets command_palette`
- [x] **SH-M3-12** T09 閲覧モード（⌘⇧R）｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets reader_mode`
- [x] **SH-M3-13** M3 の検証と版（check.sh 合格・CHECKS 更新。mutants は D-052 でやめた。1.5.4）｜担当 grader → lead

#### M4 分析
⇉ 並列: sheets-engine の列（SH-M4-1→2 の土台→3→4）。sheets-ui は SH-M4-2 の画面と SH-M4-5 を engine の後に。

- [x] **SH-M4-1** T01 グラフの表示（棒・折れ線・円・散布図・面。ppew-core の chart を共用。未対応の種類は枠）｜担当 sheets-engine（chart を変えるなら render）｜検証 `cargo test -p ppew-sml chart_render`
  - [x] **SH-M4-1a** ppew-sml: シートのグラフの一覧とアンカー（`Workbook::charts`・`SheetChart`・`ChartAnchor`）、未対応・壊れたグラフの枠、c:f を今のセルの値で読む `range_numbers`・`range_texts`、往復で元のまま。いまは5種類も `Unsupported(種類名)` で返す（D-051）｜担当 sheets-engine
  - [x] **SH-M4-1c**（D-051）io: ppew-ooxml に `read_chart_part`・`SeriesRefs`・グラフの要素名の一覧を公開、`kind()` で areaChart→Area。**今回に限り ppew-core model の `ChartKind::Area` を足すことを許可**（網羅的な match の new_chart.rs も直す。新しい面グラフの保存は Unsupported 扱いでよい）。series と refs の数が常に同じことをテストで固定。Slides のグラフのテストも回す｜担当 io｜検証 `cargo test -p ppew-ooxml chart` と `cargo test -p ppew-slides chart`
  - [x] **SH-M4-1d**（D-051）render: ppew-core chart に `&Chart`＋`Size` から描画命令を返す公開の入口、折れ線・円・散布図・面の描画（スナップショットで数値を固定。Slides の見た目が変わる分は snapshot を意図して更新し、PowerPoint との見比べを手動確認待ちへ）｜担当 render｜検証 `cargo test -p ppew-core chart` と `cargo test -p ppew-core snapshot`
  - [x] **SH-M4-1e** ppew-sml: 1c の `read_chart_part` に置き換えて仮の種類の判定を消し、5種類を `ChartContent::Chart` で返す（系列の値は c:f から今のセルで、読めなければ保存値）。3D・組み合わせは未対応の枠。`charts(sheet)` を開いた時のシートの同一性（名前か id）で引き、シートの追加・削除・並べ替えの後も正しいシートに出す。行・列の挿入削除でアンカーが動かない件は SH-M5-1 か既知の差に｜担当 sheets-engine｜検証 `cargo test -p ppew-sml chart_render`
  - [x] **SH-M4-1f** ppew-sheets: アンカーの位置にグラフを描く（1d の描画命令）、未対応・壊れたグラフの枠と種類名、値の変更で描き直す｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets chart_render`
  - [x] **SH-M4-1g** ppew-ui に Slides の canvas（walk・paint・face・FontRegistry）を移し、Slides と Sheets が共用する（いまは Sheets の chart_paint.rs が写し、face.rs は `#[path]` で Slides から読み込み）。**今回に限り ppew-ui の Cargo.toml に ppew-core の path 依存を足すことを許可**。Slides の見た目と既存テストを変えない｜担当 ui-engineer（ppew-slides・ppew-ui、今回に限り crates/ppew-sheets の chart_paint.rs・lib/main の参照の付け替えを許可）｜検証 `cargo test -p ppew-ui canvas` と `cargo test -p ppew-sheets chart_render`
  - [x] **SH-M4-1h** 表の大きさの外にあるグラフに届くように、表の行・列の数をグラフのアンカーまで延ばす（ppew-sml にアンカーだけを返す API を足し、範囲を読まずに済ませる）｜担当 sheets-engine → sheets-ui｜検証 `cargo test -p ppew-sml chart_render` と `cargo test -p ppew-sheets chart_render`（ppew-sml の `Workbook::chart_anchors(sheet)` は 2026-11-29 済み。残りは sheets-ui の `SheetGrid::from_sheet` で行・列の数をアンカーまで延ばす分）
- [x] **SH-M4-2** T02 グラフの作成と編集・往復保存｜担当 sheets-engine・sheets-ui｜検証 `cargo test -p ppew-sml chart_edit_roundtrip`
  - [x] **SH-M4-2a** ppew-sml: グラフの作成・変更・削除の Edit と保存｜担当 sheets-engine｜検証 `cargo test -p ppew-sml chart_edit_roundtrip`（作成・削除の保存は 2c・2d まで Unsupported）
  - [x] **SH-M4-2b** ppew-sheets: 範囲を選んでグラフを作る・右パネルで種類・タイトル・凡例・軸・色・データ範囲を変える・選ぶ・動かす・大きさ・消す｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets chart_edit`
  - [x] **SH-M4-2c**（D-058）io: ppew-ooxml に `pub fn save_with_parts_to_vec(pkg: &Package, changes: &PartChanges, removed: &[String]) -> Result<Vec<u8>, SaveError>`（`write_zip(.., allow_new=true, ..)` を包むだけ、部品の追加と削除・Content_Types の Override）｜担当 io｜検証 `cargo test -p ppew-ooxml`
  - [x] **SH-M4-2d** ppew-sml: chart_save.rs の作成・削除の Unsupported を 2c の入口での部品の追加・削除に置き換え、作って保存して開き直す往復と openpyxl｜担当 sheets-engine｜検証 `cargo test -p ppew-sml chart_edit_roundtrip`
  - [x] **SH-M4-2m**（D-052）保存の mutants: crates/ppew-sml/src/chart_save.rs・2d の変更・ppew-ooxml の save_with_parts_to_vec → missed を担当へ｜担当 grader（208件: caught 179・missed 19・timeout 3・unviable 7。missed は全部 ppew-sml/src/chart_save.rs → 2n）
  - [x] **SH-M4-2n** SH-M4-2m の missed 19件（chart_save.rs の axis_titles・splice・insert_end・patch_chart の凡例と種類/データ・sp_pr の Line/Scatter・num_cache・str_cache・ser_xml・axes_xml の BarHorizontal。一覧は target/mut/m4-2/mutants.out/missed.txt）をテストで殺すか、確かめて等価の印｜担当 sheets-engine｜検証 関数に絞った mutants で missed 0
- [x] **SH-M4-3** T03-a ピボットのキャッシュと定義の読み書き｜担当 sheets-engine｜検証 `cargo test -p ppew-sml pivot`
- [x] **SH-M4-3m**（D-052）保存・読み込みの mutants（D-052 の前に入った分を含む）: `-f` で crates/ppew-ooxml/src/chart.rs・crates/ppew-sml/src/{chart.rs,save.rs,edit/validation.rs}（読み込みの部分）・crates/ppew-sml/src/pivot/、`--in-diff` は 96eaf10..HEAD。ほかにビルドする担当がいない時に1回 → missed を担当へ｜担当 grader（461件: caught 381・missed 49・timeout 3・unviable 28。missed は全部 ppew-sml → SH-M4-3n）
- [x] **SH-M4-3n** SH-M4-3m の missed 49件（ppew-sml の chart.rs 14・pivot/mod.rs 17・edit/validation.rs 18）をテストで殺すか、確かめて等価の印。行番号は 3d11646 時点なので関数と変異の中身で探し、今の main で `-F` で missed のままか確かめてから。あわせて format_edit の時間の上限つきテスト2件を mutants と並べても落ちないようにする｜担当 sheets-engine｜検証 `cargo mutants -f <ファイル> -F <関数> --in-diff` で missed 0
- [x] **SH-M4-4** T03-b 行・列・値・フィルターでの集計と「更新」｜担当 sheets-engine｜検証 同上
- [x] **SH-M4-5** T04 ピボットの画面（右パネルのフィールド一覧、ドラッグ）。Excel での確認は手動確認待ち｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets pivot_ui`
- [x] **SH-M4-7a** ppew-sml: 表の範囲からピボットを新しく作る Edit（キャッシュの定義・レコード・pivotTable の定義を作る、build_cache を使う、置き場所は新しいシートか指定のセル、1歩の元に戻す）。あわせて scripts/make_fixtures.py の frame() で drawing の `<c:chart>` に xmlns:c を宣言し sheet_charts.xlsx を作り直す（openpyxl で開けるように。SH-M4-6 で発覚）｜担当 sheets-engine｜検証 `cargo test -p ppew-sml pivot`
- [x] **SH-M4-7b** ppew-sheets: ピボットを作る入口（道具バー・コマンド検索・選んだ範囲から）→ 7a の Edit、作った後に右パネルのピボットの欄を開く｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets pivot_ui`
- [x] **SH-M4-6** M4 の検証と版（check.sh 1355 件合格・CHECKS 更新・7a・7b の後に 1.5.5）｜担当 grader → lead

#### M5 保存と仕上げ（MVP）
- [x] **SH-M5-1** T01 編集した内容の保存（新しいピボットの部品の番号はパッケージの部品一覧から取る（壊れて読めないピボットと重ならないように、SH-M4-7a）。ピボットの保存: 作った・定義を変えた・更新したピボットの pivotCacheDefinition・pivotCacheRecords・pivotTable と rels・Content_Types・workbook.xml の pivotCaches（SH-M4-6 で発覚、D-060）。幅・高さ・非表示: `<cols>` の width・customWidth・hidden と `<row ht customHeight hidden>`。シートの操作: workbook.xml の並び・名前、新しいシートの部品・rels・Content_Types、削除したシートの部品と関係、名前変更・削除で変わった他シートの数式、definedName の localSheetId の付け直し（印刷範囲）。行・列の挿入削除（D-045）: dirty・history.base・fmt_cells の位置を付け直し、sheetData の行列番号・全数式・mergeCells・cols/row の書式と高さ・条件付き書式の sqref・definedName・ハイパーリンク・コメント・印刷範囲を書き換える。自動で広げた行の高さ（SH-M3-4c は表示だけ）と、書式の変更（styles.xml の追加・セルの s・`<col style>`・`<row s customFormat>`・mergeCells・列行の書式で当てたとき固定した空のセル）を書く。入力で IronCalc が自動で変えた書式（`10%`・日付）が今は黙って落ちる（Excel で 0.1 と出る）→ 書くか、書けないうちは Unsupported の対象に入れる。10.5pt などの文字の大きさが開いた時点で整数に切られる（IronCalc の Font.sz が i32）。計算の panic で編集を断る印 `History.broken` が付いた Workbook は保存も断る。SH-M3-3d）｜担当 sheets-engine｜検証 `cargo test -p ppew-sml --test roundtrip`
  - [x] **SH-M5-1a** 幅・高さ・非表示（`<cols>`・`<row ht customHeight hidden>`、自動で広げた行の高さ）の保存｜担当 sheets-engine｜検証 `cargo test -p ppew-sml --test roundtrip`
  - [x] **SH-M5-1a2** ppew-sheets: 保存の呼び出しを `save_xlsx_preserving_with_heights` に替え、grow_rows で広げた高さ（シート, 行0始まり, px）を渡す｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets autosave`
  - [x] **SH-M5-1a3**列の幅の単位: Excel は余白込みの値で保存する（画面の 8.43 を 9.140625 で保存）のに、モデルはファイルの width をそのまま持つのでずれる。読み込みと保存で換算を揃える｜担当 sheets-engine｜検証 `cargo test -p ppew-sml --test roundtrip`
  - [x] **SH-M5-1b** シートの追加・削除・名前変更・並べ替えの保存（workbook.xml・部品・rels・Content_Types・他シートの数式・definedName の localSheetId）｜担当 sheets-engine
  - [x] **SH-M5-1c** 行・列の挿入削除の保存（D-045: 行列番号・数式・mergeCells・cols/row・条件付き書式の sqref・definedName・ハイパーリンク・コメント・印刷範囲）｜担当 sheets-engine
  - [x] **SH-M5-1d**（D-068） 書式の保存（styles.xml の追加・セルの s・`<col style>`・`<row s customFormat>`・mergeCells・IronCalc が自動で変えた書式・10.5pt の文字の大きさ）、History.broken の本は保存を断る｜担当 sheets-engine
  - [x] **SH-M5-1e** 条件付き書式・入力規則・オートフィルター・並べ替え・枠の固定の保存｜担当 sheets-engine
    - [x] **SH-M5-1e1**（D-069）枠の固定・オートフィルター・並べ替えの保存（view_save.rs）
    - [x] **SH-M5-1e2**（D-072） 入力規則の保存: 変えていない規則は元の XML ごと（imeMode など）、読めなかった `<dataValidation>` は元の文字のまま、x14（extLst）から読んだ規則は extLst にそのまま残し、それを変えた・消したときは Unsupported｜担当 sheets-engine｜検証 `cargo test -p ppew-sml --test roundtrip`
    - [x] **SH-M5-1e3**（D-074） 条件付き書式の保存: 新しい dxf は style_save のやり方で dxfs に足す、IronCalc の優先順位は Excel と逆（D-050）、x14 の条件付き書式の重複に注意（IronCalc は x14 も同じ一覧に読む）｜担当 sheets-engine｜検証 同上
  - [x] **SH-M5-1f** ピボットの保存（作った・定義を変えた・更新した。部品の番号はパッケージの部品一覧から）｜担当 sheets-engine
    - [x] **SH-M5-1f1**（D-076）定義を変えた・更新した既存のピボットの書き直し（pivot/write.rs）
    - [x] **SH-M5-1f2**（D-077） 新しく作ったピボットの部品の追加と workbook.xml の `<pivotCaches>`（new_pivot の部品の番号を `chart_save::free_name` でパッケージの部品一覧から取る）。あわせて既知の差: 元データのシート名を変えてもキャッシュの worksheetSource の sheet が古いまま、変えていないピボットのあるブックで行・列を挿入削除すると location がずれない（直すか Unsupported）｜担当 sheets-engine｜検証 `cargo test -p ppew-sml --test pivot`
  - [x] **SH-M5-1m**（2026-12-08 完了: 印の無い missed 0。run 47513396042（print・round・save）、47952709939（clipboard・cond）、#45 の後の手元の --re、#48 の後の save.rs 16/16 完走 47973698529。GPUI の crate の保存系は未検査＝D-106）（D-052）1a〜1f と 5s1〜5s4 の保存・読み込みの mutants（5s1 分: save.rs の find_markup・patch_cell・patch_in_row・refresh_formula_values・save_xlsx_preserving_with_heights、layout_save.rs の patch_rows、sheet_paths・book_sheet_paths、print.rs の read_print_setups。5s2 分: guard.rs の check_formula・cell_ref・area・add_cells・walk・Depth::enter/leave・push_text・scan_sheet・scan_sst・scan_plain・scan_book・scan_rels・book_rels・ic_part・ic_target・ic_sheet_target・read・check_package、struct_save.rs の patch_names。1d 分: style_save.rs の key・StyleMap::out・plan・Builder::{xf,num_fmt,font,border,write}・font_xml・border_xml・alignment_xml・fill_xml・close、save.rs の patch_cells・patch_in_row・render_cell・refuse_broken、layout_save.rs の patch_cols・patch_rows・col_attrs_state・row_attrs_state、struct_save.rs の fix_merges、edit.rs の format_changed_sheets・open_cell_style・open_col_styles・open_line_style。1e1 分: view_save.rs の fix_freeze・pane_xml・fix_filter・filter_xml・cond_xml・top、layout_save.rs の patch_layout の隠した行、save.rs の save_preserving のシートを飛ばす判定、edit.rs の freeze_changed_sheets、sort_filter.rs の filter_changed_sheets。1e2 分: view_save.rs の fix_validations・rule_xml・q、edit/validation.rs の validation_changed_sheets、save.rs の save_preserving の has_dv の判定と touched。1e3 分: cond_save.rs の matching・dxf_id・refuse_structure・plan_dxfs・dxf_xml・ic_reads・fits・fix_cond・op_name・cfvo_xml・rule_xml、edit/cond.rs の cond_changed_sheets・cond_open、save.rs の cf_sheets・has_cf の判定と touched。5s5 分: ppew-ui files.rs の backup_name・backup_in・prune_expired・writable、crash.rs の panic_text（`--test-package ppew-ui,ppew-slides,ppew-sheets`）。2b 分: ppew-slides external.rs の can_overwrite・backup_for_overwrite・overwrite・reload_choice、command_palette.rs の available。1f1 分: pivot/write.rs の pivot_changes・shared_items・q・num・value_xml・shared_xml・drop_attr・rebuild・by_name・write_cache・write_table・subtotal_name、edit/pivot.rs の pivots_open・pivot_changed、save.rs の pivot_changes の呼び出し。4d・4f 分: save.rs の refuse_broken、edit.rs の whole_snap・restore_structure・undo_structure・run_structure。5s4b 分: ppew-sheets csv_open.rs の save_bytes・save_as_bytes・on_calc_stack、autosave.rs の classify・Autosave::finished、sheet_view.rs の load_with・load_bytes・Doc::drop。5s4 分: guard.rs の check_formula・push_text・scan_sheet・SmlLimits::default、lib.rs の on_calc_stack、save.rs の col_index、csv.rs の csv_text・save_csv_checked・save_csv、edit/find.rs の scan。5s3 分: pivot/mod.rs の read_records・parse_table・read_table・location_fits、print.rs の parse_cell。5u3c 分: lib.rs の formula_text・cell_node、save.rs の render_cell・fix_new_formulas、fn_case.rs の fix・has_legacy_prefixed。5u2b 分: ppew-sheets csv_open.rs の open・open_error_text、sheet_view.rs の new_book・Book::unsaved_new、autosave.rs の without_file・OpenFile::saved_new、save_view.rs の close_action・open_after_leave・save_as・save_as_command。5u 分: lib.rs の classify・cell_input・formula_cells・formula_text・saved・is_frozen・mark_typed・value・cell_text・unsupported_function_cells、fn_case.rs の restore・fix・fn_names、save.rs の render_cell・save_xlsx_new・fix_new_formulas、struct_save.rs の rewrite_formulas、sheet_save.rs の rename_formulas、xls.rs の import、edit.rs の SetInput の mark_typed、edit/clipboard.rs の put・typed_value、OLE2 の Encrypted の判定。1f2 分: pivot/write.rs の pivot_changes・same_cache・same_table・rename_source・add_pivots・add_cache・add_book_cache・table_skeleton・write_cache、edit/pivot.rs の rename_pivot_sources、edit.rs の run_sheet の名前変更の呼び出し。4c2 分: edit/wide.rs の meet・minus・spans・split・edges_of・wide_plan・wide_fits・wide_format・made_style・pin・materialize・prepare_into・run_wide・shift_wide・renumber_wide・wide_cells_where・wide_rows・wide_uses・wide_origin・wide_extent・style_at_index・model_with_wide_cells、save.rs の render_cell・save_preserving の判定・save_xlsx_new、style_save.rs の plan、layout_save.rs の patch_layout、lib.rs の sheet_dims・edited_rows、style.rs の cell_style・styled_cells・conditional_format・range_formats。5r2b 分: print.rs の read_print_setups と改ページ・fitToPage の読み取り。4c3・5s7 分: ppew-sheets book.rs の wide_need・grown_heights・heights_where・merge_rows・covered。4e3 分: lib.rs の save_copy、edit.rs の History::without_steps、ppew-sheets の裏のスレッドの保存の経路。4c5 分: layout_save.rs の patch_rows（区間の二分探索）、edit/wide.rs の wide_rows、lib.rs の edited_rows、edit/merge.rs、edit.rs の Merges。5s16 分: ppew-ooxml pml の notes_default・notes_inherited・load_presentation の警告を積む所（`--test-package ppew-ooxml,ppew-slides`）。5s11 分: guard.rs の scan_sheet・scan_book・check_package・check_len・too_long・SmlLimits::default。5s8 分: ppew-sheets pdf_export.rs の PdfJob::new・PdfJob::run・Drop for PdfJob・done_text、book.rs の heights_where。5s15 分: ppew-ooxml xml.rs の parse・parse_limited・charge・push_text・start。5s14 分: ppew-ooxml chart.rs の read_chart_part・points・系列の数え（`--test-package ppew-ooxml,ppew-slides,ppew-sml`）。5u9 分: ppew-sheets autosave.rs の quit_rewrite・begin_as、save_view.rs の refuse_save_as・cancel_close、pdf_export.rs の error_text・cell_extent。5s6 分: ppew-sheets pdf_export.rs の plan・page_breaks・page_shapes・cells_by_page・margins_pt・write_atomic、book.rs の marked。2c 分: ppew-ui files.rs の same_file（`--test-package ppew-ui,ppew-slides,ppew-sheets`）、ppew-sheets save_view.rs の overwrite）｜担当 grader 5s12・5s19 分: guard.rs の scan_sheet・scan_book・check_package・SmlLimits::default・over・sq_area、pivot/mod.rs の read_pivots の予算。5s21 分（ppew-ooxml）: xml.rs の Budget::take・Budget::parse・Charge::drop・Tree::keep・Tree::split・parse_limited・validate、raw.rs の Doc::parse_in・Doc::cost、pml/mod.rs の Loader::chart、chart.rs の chart_cost・current、save_pml/mod.rs の Writer::doc_or_none。 5s13 分: edit/validation.rs の resolve_range・list_items・in_list、csv.rs の csv_text・open_csv_inner、chart.rs の parse_ref・read_charts・drawing_charts・PartRead::read・PartRead::weight。 5s18 分（`--test-package ppew-ooxml,ppew-slides`）: pml/mod.rs の Loader::diagram・graphic_frame・warn・slide・load_presentation_in、chart.rs の points・num_data・categories・series、ppew-slides open.rs の warnings_message。 5s27 分（`--test-package ppew-ooxml,ppew-slides`）: pml/mod.rs の Loader::diagram・read_diagram・graphic_frame、xml.rs の Tree::cost、save_pml/notes.rs の write_notes・notes_inherited・too_large・has_body_text。 5s25 分: guard.rs の mask_literals・check_formula・Refs::add・sq_area・scan_sheet（cf_at と refs）・scan_book（255 バイト・max_names・name_cost）・check_package（max_name_work）・SmlLimits::default。範囲が大きいのでファイルの組ごとに分けて回し、回している間はほかにビルドしない（12-13 に券が余っていれば重い作業の候補）。 5s26 分: struct_save.rs の shift_sheet・patch_charts・patch_sheet・patch_parts、edit.rs の Displacer::new・Displacer::displace・displace_with・snap_as・swap_snap・run_format、guard.rs の scan_sheet（formula1・formula2）・scan_chart・check_package（グラフの部品）、save.rs の save_preserving で器を作る所。 5s22 分: chart_save.rs の elements・children・child・El::descendants・up・ancestors・ends_with・path・axis_titles・chart_anchors・chart_rid、struct_save.rs の shift_sheet・rewrite_formulas・fix_merges・shift_drawing、cond_save.rs の fix_cond・in_ext_lst、sheet_save.rs の book_sheets・patch_workbook・patch_app、view_save.rs の top。
    - 途中（2026-12-05）: 確かめの回の印なし missed 8件は #35（1m-l）・#37（1m-m）。残りは shard 6 の回し直し run 47513396042 と、#37 の後の clipboard.rs・cond.rs の回し直し（HANDOFF の 12-05 の行）。
    - 前（2026-12-04）: 前日の run 47115665807（ooxml 全体）・47115660078（sml、6時間で打ち切り）の missed を整理＝印なし913件（ooxml 423・sml 490）。sml の欠けた分を run 47263643359（save・sheet_save・struct_save・edit/clipboard・cond・wide）・47263647430（edit/find・merge・pivot/write）で回し直し中。テストで潰した: #18（style/layout/cond/view_save、済み）・#19（ooxml save_pml/shape.rs）・#20（sml guard.rs・edit.rs）・#21（ooxml pml/color.rs・text.rs。hslClr の色相の割る数の不具合を直した、見本3テスト合格）・#23（sml sort_filter・chart・chart_save・validation・edit/chart。validation.rs の resolve_range が名前のシートを sheet_id と比べていた不具合を直した、見本3テスト合格）。#20・#21・#23 は main に入った。12-04 夕: run 47263643359 の済んだ6 shard の印なし missed 162件を #26（1m-f: struct_save・save・sheet_save、83 殺し・5 equivalent、済み）・#25（1m-g: clipboard・wide・cond、69 殺し・3 equivalent、済み）で潰した。前日の sml の残りの autofill・edit/pivot・round・fn_case・style・print・functions・format・csv の92件は #28（1m-h、78 殺し・14 equivalent、済み）。run 47263647430 の merge.rs・pivot/write・edit/find の180件は #30（1m-i、174 殺し・6 equivalent、済み）。ooxml はるりあの判断 A（12-04）で #17 の後に変わった5ファイル（chart.rs・pml/mod.rs・save.rs・save_pml/mod.rs・save_pml/new.rs）だけを run 47302400125 で回し直し中。その201件は #32（1m-j: pml/mod.rs・chart.rs、117 テスト・1 equivalent・9 は印あり）・#33（1m-k: save_pml/mod.rs・new.rs・save.rs、71 テスト・1 equivalent・2 untested。save.rs の create_temp を create_temp_with に分けた＝振る舞いは同じ、Windows で見本3テスト合格）で済み。run 47263643359 の shard 4 は2回ともランナー停止（clipboard.rs:227 parse_tsv の変異が TIMEOUT の後）、途中までの missed は clipboard.rs の5件だけ。確かめの回: ooxml run 47312287922（このセッションで触った7ファイル、8分割）・sml run 47312293977（触った23ファイル、16分割、run 47263643359 の後に順番待ち）。残り: この2回の missed（印なし）を潰す → 0 なら 1m 済み。shard 0・4 はランナー切れで回し直し中、run 47263647430 も実行中（両方の結果を読んで次の片へ）。残り: ooxml の回し直し（chart.rs・pml/mod.rs・save.rs・save_pml/mod.rs・save_pml/new.rs。権限の確認で止まった＝るりあ判断待ち）、sml の回し直しの結果の missed、edit/autofill・edit/pivot・round・fn_case など。全件の一覧は担当が scratchpad に作った（消えたら Summary から作り直す）。
- [x] 🛑 **SH-M5-2**（D-067: ppew-ui の files で共通化済み） T02-0 自動保存・控え・外での変更を ppew-core に共通化するか仮決め（**既定: 共通化する**。ppew-slides の実装を ppew-core に移し、Slides の振る舞いを変えないことを check.sh で確かめる）｜担当 lead
- [x] **SH-M5-2b**（D-075）（D-067・D-059 (2)）Slides の外での変更の選択肢を Sheets と同じ「読み直す / このまま上書き / 別名で保存」に揃える（上書きの前に外の版を控えに取る。SPEC 5章「Slides と同じ」）｜担当 ui-engineer｜検証 `cargo test -p ppew-slides external_change`
- [x] **SH-M5-2c** Slides・Sheets: 別名で保存の画面で元のファイルと同じ場所を選んだら「このまま上書き」と同じ流れ（外の版を控えに取る）に回す、Slides の帯のボタンを押した後に焦点をキャンバスに戻す（2b の報告）｜担当 ui-engineer（Sheets 側は sheets-ui）｜検証 `cargo test -p ppew-slides external_change`
- [x] **SH-M5-3** T02 自動保存・控え・外での変更、既定アプリ登録の手順を README に（実行は人間）｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets -- autosave_atomic external_change`
- [x] **SH-M5-3m**（D-052）保存の mutants: crates/ppew-ui/src/files.rs（write_unless_changed・控え）と crates/ppew-sheets/src/autosave.rs → missed を担当へ｜担当 grader（167件: caught 127・missed 28（印なし 22）・timeout 2・unviable 10 → 3n）
- [x] **SH-M5-3n** SH-M5-3m の missed 22件（一覧 target/mut/m5-3/mutants.out/missed.txt）: ppew-ui files.rs 19件（MAX_AGE の境目・file_key・parse_name・writable・Status::label・write_unless_changed のシンボリックリンクと NotFound 以外・create_temp の衝突は印の候補）、ppew-sheets autosave.rs 3件（saving・cancelled）をテストで殺すか等価／untested の印｜担当 ui-engineer（今回に限り crates/ppew-sheets/src/autosave.rs も）｜検証 関数に絞った mutants で missed 0
- [x] **SH-M5-3b** ppew-sml: 元の zip なしで Workbook から新しい .xlsx を書く入口（.xls・.csv を .xlsx で別名保存、AC-004・005）。IronCalc の書き出しに任せない理由（D-038）と両立させる｜担当 sheets-engine｜検証 `cargo test -p ppew-sml save_new`
- [x] **SH-M5-3c** ppew-sheets: CSV を画面から開く（値を数式として評価しない）・.csv の上書き保存と既定アプリ登録・.xls/.csv の「.xlsx で別名保存」を 3b の入口で｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets csv_open`
- [x] **SH-M5-3e** 文字コードを選んで CSV を開く（SPEC のダイアログ）: ppew-sml に置き換えありで読む／文字コードを指定して読む入口を足し、ppew-sheets で NeedEncoding のときに選ぶ欄を出す。.tsv の既定アプリ登録も｜担当 sheets-engine → sheets-ui｜検証 `cargo test -p ppew-sml csv` と `cargo test -p ppew-sheets csv_open`
  - [x] **SH-M5-3e1** ppew-sml: `CsvOptions.replace_invalid`・CsvEncoding 8種（ALL・label）・`CsvSaveInfo{replaced,truncated}`・`check_csv_overwrite`・`MSG_CSV_REPLACED`・選んだ文字コードで書く（2026-11-29）
  - [x] **SH-M5-3e2** ppew-sheets: NeedEncoding のときに文字コード（CsvEncoding::ALL・label）と「読めない文字を置き換える」を選ぶ欄を出して開き直す。上書きの前に `check_csv_overwrite(&info)`、切れた判定の shortcut（`!wb.warnings().is_empty()`）を `info.truncated`・`info.replaced` に替える。.tsv の既定アプリ登録｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets csv_open`
- [x] **SH-M5-3d** scripts/bundle-macos.sh を Sheets にも対応（README の手で .app を作る手順を置き換える）｜担当 lead
- [x] **SH-M5-4** T03 速さとメモリの仕上げ（進行中 2026-11-29、ppew-sheets だけ直し ppew-sml は案を報告。行・列の挿入削除の元に戻すは1歩ごとにブック全体を複製する（D-045）。大きな表で200歩のメモリ。最終行・最終列に届かない広い範囲 `A1:Z100000` への書式の速さは未計測。SH-M3-4a）｜担当 perf
  - [x] **SH-M5-4a** 計測（crates/ppew-sheets/src/perf.rs、`cargo test -p ppew-sheets --release perf:: -- --ignored --nocapture --test-threads=1`）と入力の写しを差分で直す（ppew-sheets）。開く 581ms・RSS 202MB は合格、入力→写し p95 67ms（AC-032 の 16ms は不合格）、挿入200歩 +1.5GB、A1:Z100000 の書式は終わらない
  - [x] **SH-M5-4b**（入力の確定 p95 76→30ms、うち再計算 19ms。AC-032 は再計算を除くので約 11ms＝見込み合格、ウィンドウでの計測は手動確認待ち） ppew-sml: apply の最後の `circular_cells()`→`formula_cells()` が全数式を文字列に戻している（apply の約6割）→ 値が #CIRC! かだけを見る（AC-032）｜担当 sheets-engine
  - [x] **SH-M5-4c**（前半: positions を HashSet に、A1:Z10000 の書式 16.5秒→0.16秒、A1:Z100000 は apply 1.7秒・保存 2.5秒・RSS +2.4GB。後半は 4c2 へ） ppew-sml: `positions()` の `Vec::contains` で2乗 → HashSet。広い範囲の書式はセルを作らずに持つ（列全体の書式と同じ形）｜担当 sheets-engine
  - [x] **SH-M5-4c2**（D-088。apply 1.64秒→27ms、RSS +1146MB→+22MB、保存 2.34秒） ppew-sml: 広い範囲（最終行・最終列に届かない `A1:Z100000`）の書式をセルを作らずに持つ（いまは 260 万セルを作り RSS +2.4GB）。SheetSnap・Structure::map・貼り付け・並べ替え・オートフィル・結合・fmt_key・styled_cells・保存・ppew-sheets の auto_heights まで届くので正しさに注意（4c の報告）｜担当 sheets-engine｜検証 `cargo test -p ppew-sml --test wide_format`
  - [x] **SH-M5-4c3**（A1:Z100000 に 20pt で 10万行が 35px、セル 0 個。auto_heights 124ms） ppew-sheets: 4c2 で長方形の所の空のセルが non_empty_cells に入らなくなった → 新しい `range_formats(sheet)` で、広い範囲の文字の大きさ・折り返しによる行の高さ（画面の grow_rows と保存の auto_heights）を前と同じにする（D-088）｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets autosave` と行の高さのテスト
  - [x] **SH-M5-4c4**（効果なしでマージせず。ブランチ 974c1d7 は消した。太字 91→94ms：時間の大半は範囲の中の本物のセルの cell_text・cell_style を測り直す分で、edited_rows を絞っても減らない。案A を 5s7 へ） ppew-sml: edited_rows が広い範囲の長方形の全行（10万行）を返し、styled_cells が長方形の位置を全部並べるので、太字だけの書式でも保存の auto_heights が 91ms かかる（4c3 の報告）→ 行の高さに効かない書式の長方形は edited_rows に全行を入れない形にする（保存の行の書き直しに要る行は落とさない）｜担当 sheets-engine｜検証 `cargo test -p ppew-sml --test wide_format` と perf_format_wide_range
  - [x] **SH-M5-4d**（D-085。+1430MB→+257MB） ppew-sml: 挿入削除の元に戻すの whole_snap を `Model::to_bytes`/`from_bytes` で詰める（D-045、200歩で 500MB 以下）｜担当 sheets-engine
  - [x] **SH-M5-4f**（済み 2026-12-01: スレッド3本の費用 p95 0.144ms。engine 側は済み: CALC_BROKEN_MSG、D-085。残り sheets-ui: sheet_view.rs の MSG_CALC_BROKEN を ppew_sml::CALC_BROKEN_MSG に置き換え、perf.rs でスレッドの費用を測る） ppew-sml の BROKEN か mark_broken を pub にして ppew-sheets の写した文言（MSG_CALC_BROKEN）を消し、保存を断る文言を refuse_broken と揃える（5s4b の報告）。確定1回でスレッドを最大3本作る費用を perf.rs で測る｜担当 sheets-engine → sheets-ui
  - [x] **SH-M5-4e** 保存: 編集した行（dirty）を公開し auto_heights をその行だけに、save_now のバイト列づくりを画面のスレッドから外す（5000×20 で約150ms 止まる）｜担当 sheets-engine → sheets-ui
    - [x] **SH-M5-4e1** ppew-sml: `Workbook::edited_rows()`（シート, 行0始まり。保存の後も残る＝D-043 で保存は毎回開いた時から作るため）。Workbook は Send + Sync（2026-12-01）
    - [x] **SH-M5-4e2**（auto_heights 約 83ms→1ms、保存全体 106ms） ppew-sheets: auto_heights を edited_rows の行（その行の全セル）だけに絞る（約 83ms→ほぼ 0）。列の数 uc の求め方・高さは保存に渡すのと同じ時点の wb で・on_calc_stack の中で（4e1 の報告）｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets autosave` と perf_save
    - [x] **SH-M5-4e3**（D-090。画面のスレッド p95 2.8ms、裏 126ms。save_new・flush_on_quit は同期のまま） 保存の本体（約 121ms）を画面のスレッドから外す: ppew-sml に `Workbook::save_copy()`（モデルの to_bytes＋保存が読む PPEW 側の控え。undo/redo は除く）→ ppew-sheets で裏のスレッドで保存｜担当 sheets-engine → sheets-ui｜検証 `cargo test -p ppew-sml save_copy` と `cargo test -p ppew-sheets autosave`
- [x] **SH-M5-5** T04-a 監査（release・security・ui-review）と指摘の修正（ui-review・security は前倒しで進行中 2026-11-29。release は 1f の後）｜担当 各監査役 → 担当
  - ui-review の指摘（2026-11-29、21件。高1〜5・中6〜13・低14〜21）を次に分けた。perf（SH-M5-4）が ppew-sheets を触り終えてから sheets-ui に回す:
  - [x] **SH-M5-5u1** キーボード: 起動画面・文字コードの欄に焦点と Tab・⌘O・Esc・↑↓・Space・Enter（指摘1）、入力規則の問いに Y/Enter・N・Esc（3）、通知と外での変更の帯を F6 の順に入れ、コマンド検索に「読み直す」「このまま上書き」「通知を閉じる」を足す（8）、入力規則のプルダウンを Alt+↓・↑↓・Enter で操作（10）、使えないボタンを tab_stop(false) にする（18）｜担当 sheets-ui
  - [x] **SH-M5-5u2**（D-080） 起動画面に「新しい表」、⌘N とコマンド検索にも（指摘2、SPEC 5章:101）｜担当 sheets-ui
    - [x] **SH-M5-5u2a** ppew-sml: `pub fn new_workbook() -> Result<Workbook, OpenError>`（シート1つ。`blank()` と同じ組み方で unwrap なし）と、save_xlsx_new で書いて open_bytes で読み直せるテスト｜担当 sheets-engine｜検証 `cargo test -p ppew-sml save_new`
    - [x] **SH-M5-5u2b**（D-080） ppew-sheets: 新しい表（`doc.new_xlsx = true`・題名「無題」・file なしで自動保存と見張りは止まる・⌘S は別名保存へ・保存できたら file_opened）、起動画面のボタン（Tab・↑↓ の巡回に入れる）・⌘N・コマンド検索（閲覧モードでも使える）。編集画面からの新しい表は新しいウィンドウで開く。保存先の無い本で「開く」を選んだら編集を消さずに断って通知｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets`
  - [x] **SH-M5-5u3** 未対応の関数: 読み込み時の通知・セルの角の印・数式バーの文言（指摘4、`unsupported_function_cells()`）｜担当 sheets-ui
    - [x] **SH-M5-5u3b**（D-078） ppew-sml: IronCalc が知らない関数名が小文字で返る（数式バーに `=aggregate(...)`）→ 元の綴りを返す、保存の XML に小文字が書かれないか確かめる、開いた後に未対応の関数を打ち込んだセルも `unsupported_function_cells()` に入れる（5u3 の報告）｜担当 sheets-engine｜検証 `cargo test -p ppew-sml functions`
    - [x] **SH-M5-5u3c**（D-079） ppew-sml: (1) .xlsx に打ち間違いの関数（`=SUMM(A1)`）を入力すると IronCalc が 1x1 の動的配列にし、本全体が「配列数式のセルは書き換えられない」で保存できなくなる（前からある）→ 知らない関数を含む 1x1 の動的配列は普通の `<f>` で書く。(2) IronCalc が知っている新しい関数（CONCAT・XLOOKUP など）を入力して保存すると `_xlfn.` なしで書かれ Excel で #NAME? の恐れ → Excel の `_xlfn.` が要る関数の一覧で付ける（5u3b の報告）｜担当 sheets-engine｜検証 `cargo test -p ppew-sml functions`
  - [x] **SH-M5-5u4** パスワード付きのファイル（engine 側は済み: OpenError::Encrypted・MSG_ENCRYPTED。残りは画面で MSG_ENCRYPTED を出す）: ppew-sml で OLE2 の EncryptionInfo/EncryptedPackage を見て `OpenError::Encrypted` を返す → 画面は SPEC の文言で出す（指摘5）｜担当 sheets-engine → sheets-ui
  - [x] **SH-M5-5u5** 通知: 置き換えた CSV・途中で切れた CSV は開いた時点で上書きを止める状態にし、「保存失敗（再試行は ⌘S）」と出さない（6）、取り込みの通知の前置きを直す（7）、エラーを `notice::text` と ERROR の色で出す（9）、文字コードの欄の文を赤字にしない・置き換え済みなら文言を短くする（17）｜担当 sheets-ui（ppew-ui files.rs の Status を足すなら今回に限り許可）
  - [x] **SH-M5-5u6**（非表示・タブの色は 6a・6b） 右パネルは選んだ物の設定だけにする（11、AC-027）、シートタブで非表示のシートを外す・タブの色・コマンド検索に「シートを左へ移動」「シートを右へ移動」（12）｜担当 sheets-ui
    - [x] **SH-M5-5u6a** ppew-sml: シートの表示の状態（visible/hidden/veryHidden、IronCalc import/workbook.rs:36）とタブの色（RGB、theme・tint を解く、import/worksheets.rs:317）を返す API｜担当 sheets-engine｜検証 `cargo test -p ppew-sml structure_edit`
    - [x] **SH-M5-5u6b**（D-082） ppew-sheets: 非表示のシートをタブから外す（b.sheets は消さず、見えるタブ番号→実際の番号の写し。ドラッグ・左右の移動は非表示を飛ばす。開いたとき表示中が非表示なら最初の見えるシート）、タブの色を描く｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets structure_edit`
  - [x] **SH-M5-5u7**（D-070） 低い指摘: 道具バーが幅 1280 で切れる → 表示形式のボタンを外し並びを SPEC 9章に合わせる（13）、カーソルと未対応のグラフの文字のコントラスト（14・15）、問いの帯と外での変更の帯を縦に積む（16）、循環参照の文言を SPEC に合わせる（19）、⌘Q・⌘W のメニュー（21）、.xls を開くと「別名で保存」の案内が二重（ppew-sml の警告と MSG_XLS。5u5 の報告）｜担当 sheets-ui
  - [x] **SH-M5-5u8**（D-071） 閉じるときの保存: ⌘Q・⌘W・閉じるボタンで、自動保存を待つ2秒の間の編集を書いてから終わる（`cx.on_app_quit` と window の閉じる前。保存できない本（上書きしない本・失敗）は閉じる前に知らせる）。編集が消えないこと（5u7 の報告）｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets autosave`
  - [x] **SH-M5-5u8b**（D-073） ⌘O で別のファイルを開くときと「読み直す」で、書いていない編集を聞かずに捨てない（5u8 の `Autosave::on_close` の決まりを使い、書ける本は書いてから、書けない本は聞く）。保存を待っている間に閉じる操作をしたら「保存中…」を出す（5u8 の報告）｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets autosave`
  - security 監査の指摘（2026-11-29、高5・中5・低5）。M1 は保存中に panic して編集が消えるので最優先。ppew-sml は 1a3・1c が終わってから:
  - [x] **SH-M5-5s1** 保存の panic（M1: save.rs:426 の `</sheetData>` を `sd_tag_end` から探す、コメント内の `<sheetData` で編集が消える件、保存全体を catch_unwind で包む）、グラフシートで番号がずれる（M5: sheet_paths を worksheet の rel に絞る）｜担当 sheets-engine
  - [x] **SH-M5-5s2** guard を「IronCalc が読むものを同じ解決規則で全部見る」形に作り直す: rels からのシート一覧・Target の重複の拒否・シート数の上限（H1・H2）、配列数式の ref の面積（H3）、definedName の数式の検査（H4）、全 XML 部品の DTD・64MB・深さの上限（M2）。struct_save.rs:737 が localSheetId を IronCalc のシート番号として使う（グラフシートがあると行列の挿入削除後の名前の対応がずれる。直すか断る。5s1 の報告）。再現ファイルを壊れた見本と fuzz の種に足す｜担当 sheets-engine
    - [x] **SH-M5-5s2f** fuzz の入口 `open_xlsx_bytes`（ppew-sml を crates/ppew-core/fuzz に足すか ppew-sml に fuzz を作る）と、tests/security.rs の再現ファイル（h1_*〜m2_*）を種に（5s2 の報告。nightly が要るので回すのは grader）。残る穴: 名前の定義の数式の総バイト数 × シート数（いまは件数だけ）｜担当 io-engineer｜検証 `cargo +nightly fuzz build`
  - [x] **SH-M5-5s3**（D-081） ピボット: レコードの文字列の複製（H5: 番号か Arc<str>、または合計バイトの上限）、location の範囲と面積の確認（M4）｜担当 sheets-engine
    - [x] **SH-M5-5u6c**（D-083） ppew-sml: 検索・置換で非表示のシートを飛ばす（Excel と同じ）。tests/fixtures に非表示のシートとタブの色を持つ .xlsx を足す（ppew-sheets の読み込みからの試験用。5u6b の報告）｜担当 sheets-engine｜検証 `cargo test -p ppew-sml find`
  - [x] **SH-M5-5s4**（D-083。画面の差し替えは 5s4b） 数式の構文木の深さ（M3: 連続する演算子・字句の数の上限、読み込みと再計算を大きな stack のスレッドで）、L1（列番号の桁あふれ。print.rs の parse_cell は 5s3 で済み）、L3（save_csv の失敗を黙って通さない・元の文字コードに無い文字で上書きを断る）｜担当 sheets-engine（スレッドは sheets-ui）
    - [x] **SH-M5-5s4b**（D-084） ppew-sheets: (1) 開く・apply・set_input・元に戻す・やり直し・recalculate・save_xlsx_*・Workbook を捨てる所と、数式の木をたどる読み取り（cell_input・LookIn::Formulas の検索）を `ppew_sml::on_calc_stack` の大きなスタックで走らせる（描くたびにスレッドを作らない形。64MB のスレッドを1本立てて Workbook を持たせるなど、形は任せる）。(2) csv_open.rs の save_bytes を `ppew_sml::save_csv_checked(&doc.wb, &c.info)` に替え、MSG_CSV_UNMAPPABLE は自動保存を止めて1回だけ知らせる｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets`
  - [x] **SH-M5-5s5** ppew-ui files.rs: backup_name の既定値が slides/pptx（L4）、prune_expired が1つ消せないと止まる、writable の試しファイル。L2 の panic hook（stderr に資料の文字を出さない）｜担当 ui-engineer
  - release 監査の指摘（2026-12-01、高2・中4・低5）:
  - [x] **SH-M5-5r1** lead: .gitignore に .DS_Store とルートの資料（*.pptx など）、compliance の unwrap 検査を ppew-sml・ppew-sheets・ppew-ui に広げる（WARN 0）、ルートの README に Sheets の案内（指摘4・6・8・10）
  - [x] **SH-M5-5r2** AC-026: PDF に手動の改ページ（rowBreaks・colBreaks）と「横 N ページ×縦 M ページに合わせる」（fitToWidth・fitToHeight）を反映（pdf_export.rs:107 の shortcut を外す）。改ページを返す API が ppew-sml に無ければ先に足す｜担当 sheets-engine → sheets-ui｜検証 `cargo test -p ppew-sheets pdf`
    - [x] **SH-M5-5r2a** ppew-sheets: 既存の PrintSetupInfo の fit_to_width・fit_to_height で「横 1 ページ×縦 N ページに合わせる」を PDF のページ割りに反映（あわせて 5r4 の README）｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets pdf`
    - [x] **SH-M5-5r2b**（D-089） ppew-sml: PrintSetupInfo に手動の改ページ（rowBreaks・colBreaks の位置）と fitToWidth の数、fitToPage が立っているか（幅・高さとも 0 の自動のときも fitToPage を優先するため。5r2a の報告）を足して返す｜担当 sheets-engine｜検証 `cargo test -p ppew-sml print`
    - [x] **SH-M5-5r2c** ppew-sheets: 5r2b の改ページを PDF のページ割りに反映し、pdf_export.rs の shortcut を外す｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets pdf`
  - security 監査の指摘（2026-12-01、高1・中2・低2。M-2 は 4e3 の ui 側に含めた）:
  - [x] **SH-M5-5s6**（D-091。PDF の書き出しを裏のスレッドへ移すのは残り） H-1・L-1: PDF のページ数と走査するセルの数に上限（plan で col_pages×row_pages を checked_mul して上限（例 1万ページ）を超えたら PdfError で断る、page_shapes は空でないセルと書式のあるセルだけを回す、余白が巨大なときの内容の幅の下限）、一時ファイルの名前に通し番号と rename 前の sync_all。書き出しを裏のスレッドに移すかは任せる｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets pdf`
  - [x] **SH-M5-5s7**（太字 90→32ms、20pt 117→47ms、結合10万個・104万行で 282ms。heights_where の keep は Option<&[(シート,行)]>） M-1: wide_need が長方形の全行をなめる → keep の行（edited_rows）と長方形の重なりだけを回し、結合は行ごとの索引を前もって作る（列全体の文字を大きくし結合 10 万個の本で固まらない）。あわせて 4c4 の案A: 書式だけ変わったセル（文字の大きさ・折り返し・フォントが変わっていないもの）を auto_heights の測る対象から外す（太字だけの A1:Z100000 で 91ms→ほぼ 0 が目標）｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets` の行の高さの試験と perf_format_wide_range
  - [x] **SH-M5-4c5**（D-093） ppew-sml（5s7 の報告）: (1) 文字の大きさと折り返しだけを安く返す取り出し口か、呼び手が覚えておけるセルの書式の番号（auto_heights の残り約 20ms）(2) edited_rows（wide_rows）が長方形の全行をなめる約 10ms (3) `Edit::Merge` を1つずつ当てると件数の2乗（1万個 112ms、10万個 10秒）｜担当 sheets-engine｜検証 `cargo test -p ppew-sml --test wide_format` と `cargo test -p ppew-sml edit_undo`
  - [x] **SH-M5-5s10**（D-095） ppew-sheets（5s7 の報告）: 描画（sheet_view.rs・pdf_export.rs・render_format.rs）が見えているセルごとに merge_at で全部の結合をなめる → 行ごとの索引（book.rs の merge_rows と同じ形）で引く。結合10万個の本でスクロールが重くならないことを perf で｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets render_format`
  - [x] **SH-M5-5s17** ppew-sheets（5s10 の報告）: 幅 0 の列のまとまりを visible_cols で飛ばす（16,384 列で 24.5ms→列の数に比例しない）、確定ごとの見直し（book.rs:445 付近）で編集したセルごとに結合を全部なめるのを索引に｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets render_format` と `cargo test -p ppew-sheets --release perf -- --ignored perf_scroll`
  - [x] **SH-M5-5s8** PDF の書き出しを画面のスレッドから外す（main.rs 340 行付近。4e3 の SaveJob と同じく写し＋on_calc_stack の裏のスレッド、書き出し中の二重押しを断る）。ui-review（2026-12-01）の6: 「PDF に書き出し中…」の表示、二重押しの文言、書き出し中は PDF ボタンを使えなく（tab_stop(false)）、成功の通知に保存先のファイル名。4c5 の配線: book.rs heights_where の `wb.cell_style` を `wb.cell_height_style`（size, wrap）に。（merge_at・overflow_cols の測りは 5s10・D-095 で済み）｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets pdf`
  - ui-review の指摘（2026-12-01、高1・中5・低4。6 は 5s8、10 は 5s7 の計測に含めた）:
  - [x] **SH-M5-5u9** (1) PdfError を Sheets 用の文言に置き換える（main.rs:343。「スライドがありません」→「書き出す中身がありません」、印刷範囲がシートの外、BadFont は「〇ページ目」。ppew-core は変えない）(2) 上限で断る文言をかっこの外に出し、Excel で印刷範囲か拡大縮小を直す案内に（pdf_export.rs:267・315・512）(3) 保存中の「別名で保存」は保存先の画面を出す前に断る（save_view.rs:555-567）(5) 写しを作れない・スレッドを作れないときは CALC_BROKEN_MSG でなく MSG_FAILED（csv_open.rs の job・SaveJob::run）(7) 待つ文言を「保存中…」にそろえ定数に (8) 新しい表の初めての保存も save_as_job で裏に・保存中の表示・二重押しを断る (9) 閉じるのを待つ間に Esc でやめられる (10) release 監査（2026-12-01）中2: PDF で高さ 0 の行・幅 0 の列のセルの中身も描いている（pdf_export.rs:421-446、Excel は印刷しない）→ page_shapes で飛ばし pdftotext で確かめる試験、D-091 の「中身は今までどおり描く」を直す (11) 同低6: crates/ppew-sheets/README.md に PDF の改ページ・N ページに合わせる・上限（D-089・D-091）、裏の保存と「保存中…」（D-090）、広い範囲の書式（D-088）、「まだ保存できない変更」に印刷設定のある本は新しい .xlsx に保存できない（D-089）を足す (4) ⌘Q を通らない終了で裏の保存中なら、その後の編集を今のスレッドでもう一度書く（収まらなければ shortcut 印と手動確認へ）｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets autosave pdf`（1つずつ）
  - [x] **SH-M5-5s9**（289,183 回・600 秒・落ちなし、AC-029 合格） AC-029: fuzz の入口 open_xlsx_bytes を nightly で回して PROGRESS に記録（`cargo +nightly fuzz run open_xlsx_bytes -- -max_total_time=600 -jobs=1`、種は tests/security.rs の再現ファイル）。落ちたら再現ファイルを残し sheets-engine へ｜担当 grader
  - security の全体監査（2026-12-01 夜、高6・中4・低4。どれも小さなファイルで OOM・固まり。catch_unwind では拾えない）:
  - [x] **SH-M5-5s11**（D-097） ppew-sml guard・保存: H-1 ハイパーリンクの ref の面積を cells に足す・tooltip・location・シートの rels の Target の長さの上限（2,083 字）、H-4 シート名 31 字・名前 255 字を超えたら断る・（シート名のバイト＋名前と数式のバイト）×ワークシート数の上限（256MB）、M-1 シートごとの結合の数の上限（10万。IronCalc の読み込みが2乗）、M-3 book_sheet_paths も名前空間で r:id を引く（または id を局所名に持つ属性が2つ以上の sheet を断る）。それぞれ再現ファイルを tests/security.rs と fuzz の種に｜担当 sheets-engine｜検証 `cargo test -p ppew-sml security`
  - [x] **SH-M5-5s12** ppew-sml: H-3 ピボットの予算を read_pivots 全体で1つに（値の数・写した文字のバイト・表の数×フィールドの数）、H-6 freeze_unevaluable の classify を parsed_formulas の番号ごとに1回にして文字にするのは当たったセルだけ、H-5 条件付き書式の範囲の面積の合計に上限（列全体を数本許す 1億程度）を guard で（案A。IronCalc を直して使っている範囲に切り詰める案B は後で、D-040）｜担当 sheets-engine｜検証 `cargo test -p ppew-sml security` と `--test pivot`
  - [x] **SH-M5-5s13** ppew-sml: M-2 入力規則のリストの名前をたどる深さ 16・たどった名前を控える・範囲は値のあるセルだけを回す（list_items・in_list・resolve_range）、M-4 CSV の上書きは行ごとに値のある最後の列まで、L-1 chart.rs の `r1 as i32 + 1` を checked に、H-2 の ppew-sml 側（chart.rs の読み込みを部品名ごとに控える・本1冊のグラフの数の上限）、L-2 セルの文字の長さの上限（32,767）を確かめる｜担当 sheets-engine｜検証 `cargo test -p ppew-sml security` と `cargo test -p ppew-sml csv`
  - [x] **SH-M5-5s14**（D-092） ppew-ooxml chart.rs: H-2 ptCount で確保せず実際にある idx の最大までだけ、グラフ1つの点の合計と系列の数に上限（Slides も同じコード）。L-3 の Element の木のメモリは測って報告だけ｜担当 io-engineer｜検証 `cargo test -p ppew-ooxml chart` と Slides の `cargo test -p ppew-slides`
  - [x] **SH-M5-5s15**（D-094） L-3: ppew-ooxml xml.rs の read_part が 64MB の部品を Element の木にすると最大 1.4〜1.8GB（部品の 20〜26 倍、5s14 の計測）→ 要素の総数（または木のバイト数）に上限を設ける、Element を小さくする等で、64MB の部品でも 500MB 以下に（Slides・Sheets 共通。普通の資料の読み込み結果は変えない）｜担当 io-engineer｜検証 `cargo test -p ppew-ooxml` と `cargo test -p ppew-slides`
  - [x] **SH-M5-5s16** ppew-ooxml pml/mod.rs 145・1068・1071・1263 行付近で読み込みのエラーを黙って捨てている所（5s15 の報告）: 上限超え（PartTooLarge）のノートのマスター・drawing・テーマを知らせずに「無い」扱いにしない（読み込みの警告に出す。普通の資料の結果は変えない）。あわせて 5s11 の fuzz の種を crates/ppew-core/fuzz/make_xlsx_corpus.py に（1万個の hyperlink ref="A{i}:B5000"・2,084 字の tooltip/location/Target・32 字のシート名・256 字の definedName・mergeCell 100,001 個・z:id と r:id の2つある sheet）｜担当 io-engineer｜検証 `cargo test -p ppew-ooxml` と `cargo test -p ppew-slides`
  - [x] **SH-M5-5s18** SmartArt の drawing（pml/mod.rs 1068・1071 の diagram）が read_part / Rels::read で Err のとき警告に（5s16 の報告）: 今回に限り io-engineer が ppew-core model の LoadWarningKind に BrokenDiagram を足して配線（drawing を持たない普通の SmartArt は黙ったまま）。今回に限り ppew-slides の warnings_message の文言を io-engineer に許可｜担当 io-engineer｜検証 `cargo test -p ppew-ooxml` と `cargo test -p ppew-slides` あわせて L-3（5s11 後の監査）: ppew-ooxml chart.rs の points() で c:v の文字を Vec<Option<String>> に写さず &str から直接 parse
  - [x] **SH-M5-5s19** ppew-sml guard（5s11 後の監査、2026-12-01。5s12 の後）: H-1 scan_sheet の f・formula、scan_book の definedName が入れ子になると数式の検査が外れる → f_at/n_at が Some のうちに同じ要素がまた始まったら broken で断る（各1件の試験）、M-1 結合の上限の後も IronCalc の load_merge_cells が件数の2乗 → 本全体で各シートの件数の2乗の合計に上限（例 2×10^9）か1シートの上限を下げる、M-2 シートの rels の Target の 2,083 字で本ごと断るのをやめ写す量の予算だけに（または 64K まで緩める）、L-1 シート名 31 字・名前 255 字の断りを緩める（量は name_bytes×シート数で抑え済み）、L-2 ハイパーリンクで広げるセルに別の上限（例 100万。IronCalc は1セル1項目）。D-097 を直す｜担当 sheets-engine｜検証 `cargo test -p ppew-sml security`
  - [x] **SH-M5-5s20** security-auditor（読むだけ）: xml.rs と guard の walk 以外の XML の読み手（ppew-sml の chart.rs・save.rs・print.rs・pivot、ppew-ooxml の raw.rs・chart.rs:455,682 など）に上限がかかっているか、部品ごとの 256MB の木が同時に複数立つ所があるか（D-094 の 500MB の根拠）｜担当 security-auditor｜検証 報告
  - [x] **SH-M5-5s21** ppew-ooxml（5s20 の H-1・H-2・H-5・M-1）: Slides の読み込みで pres・マスター・レイアウト・テーマの木が同時に何本も残る（pml/mod.rs:60,73-111,329-345。diagram():1068、chart.rs:658 set_workbook_cell も）→ Loader 全体で parse_limited の予算を1つ共有（または木をモデルに変えて捨てる）。graphic_frame（:1094）がグラフを枠ごとに読み直す → 部品名で Rc<Chart> を共有・点の予算をパッケージで1つ。raw.rs:45 Doc::parse に予算（コメント・PI の Raw を数える・連続 Raw をまとめる・writer 全体で共有、save.rs:119 も）。chart.rs:418 current() を read_xml_part に・xml_guard は流し読みで深さだけ。D-094 の「1本で 450MB」の根拠を直す｜担当 io-engineer｜検証 `cargo test -p ppew-ooxml` と `cargo test -p ppew-slides`
  - [x] **SH-M5-5s22** ppew-sml（5s20 の H-2・H-3）: （sheet_charts の部品名での共有は 5s13 で済み）chart_save.rs:59 elements() に上限が無く path.clone で要素数×深さ・text()/child() が全要素走査で2乗（開くだけで axis_titles から通る）→ path を親の添字に・子の範囲を添字で・axis_titles は流し読み。struct_save.rs:384 parent_of・:517 付近の全走査も｜担当 sheets-engine｜検証 `cargo test -p ppew-sml security` と `cargo test -p ppew-sml chart`
  - [x] **SH-M5-5s23**（済み 2026-12-03 PR #3、D-103） ppew-sml（5s20 の H-4・M-2〜M-4）: IronCalc の XmlNode::parse が予算なしで木を作る（styles・sharedStrings・theme ほか）→ guard の walk に要素・属性の見積もり（xml.rs の ELEMENT_COST と同じ考え）を部品ごとに。ピボットの予算をブック全体で1つ（pivot/mod.rs:369）、dataValidation の数に上限（edit/validation.rs:613）、lib.rs:289 の bytes.to_vec() の写しをやめる｜担当 sheets-engine｜検証 `cargo test -p ppew-sml security` と `--test pivot` あわせて再監査 M-1: read_pivots が同じ pivotTable 部品を関係ごとに読み直す → 部品名の HashSet で2回目は飛ばす、表の中の item・field・dataField・pageField も1件ずつ予算から引く、pivot_changed の比べ方に Arc::ptr_eq の近道
  - [x] **SH-M5-5s24** ppew-sheets（5s19・5s25 の報告）: ファイルから来るシート名は 255 バイト（漢字 85 字）まで開ける（名前の変更は 31 字まで）。長い名前がタブ・コマンド検索・PDF の見出し・確認の文言に届くので、タブは幅で切って「…」、名前の欄（変更）は全文を出せること、描画が遅くならないこと（255 バイトの名前の試験）｜担当 sheets-ui｜検証 `cargo test -p ppew-sheets sheet_tabs`
  - [x] **SH-M5-5s25** ppew-sml guard（5s19 後の security 再監査、2026-12-02）: H-1 シート名の長さの断りをやめたため IronCalc の読み込み（sheet_data.rs:476 の `format!("{}!{}")`・reparse_formula_hack の worksheets.to_owned()）と ppew-sml の formula_text・chart.rs:194 で「数式セル数×シート名の長さ」の写し → シート名を 255 バイトまでに戻す（31 字超えは通したまま。案A、D-097 を直す）。H-2 conditionalFormatting（x14 も）の入れ子で max_cf_cells の数えが外れる → 段を持ち、開いている間にまた始まったら broken。H-3 sqref の Unicode の大文字化（`ﬄ`→FFL など。IronCalc は to_uppercase してから読む）で面積を数え漏れる → sq_area でも to_uppercase してから読む（または ASCII 以外を含む部分を最大の面積で）。H-4 名前の定義の数×数式の識別子の数が2乗（get_defined_name）→ `<f>` の数（か演算子の数の合計）×名前の定義の数に予算（2×10^9）と名前の定義の総数に上限。上限ごとに「ちょうど」と「1つ超え」の試験｜担当 sheets-engine｜検証 `cargo test -p ppew-sml --test security`
  - [x] **SH-M5-5s26** ppew-sml 保存の経路（同じ再監査）: H-5 struct_save.rs の dataValidation の formula1・formula2 とグラフの `<c:f>` を displace_formula に渡す前に check_formula を通す（通らなければ保存を Err。深い括弧でスタックあふれ）、guard でも formula1・formula2・グラフの部品の f の深さと演算子の数を見る。M-3 displace_formula が呼ぶたびに構文解析の器（全シート名・名前・tables）を作り直す → 保存1回で1つを使い回す。M-2 書式の元に戻す控え（snap_as）が ws.links・cf・dv をまるごと写す → Arc で包むか、触る操作のときだけ控える｜担当 sheets-engine｜検証 `cargo test -p ppew-sml --test security` と `cargo test -p ppew-sml struct`
  - [x] **SH-M5-5s27** ppew-ooxml（5s21 後の security 再監査、2026-12-02。5s18 の後）: H-1 SmartArt の drawing が自分自身（rels 経由で data→drawing）を指すと diagram→children→graphic_frame→diagram の再帰が止まらずスタックあふれ → PartCtx に「SmartArt の中」の印を持ち、その中では diagram() を辿らない。H-2 SmartArt を枠ごとに読み直し結果も予算の外 → 部品名でキャッシュし写しの見積もりを予算から引く（Loader::chart と同じ形）。M-1 読み込みの予算切れでノートが BrokenNotes（notes=None）になり、ノートを編集して保存すると元の a:p を全部置き換える（AC-011）→ base.notes が None で部品が読めるときは保存を断る（Unsupported）か、予算切れのノートを編集不可として区別。L-2 save_pml/notes.rs の予算切れを Ok(None) にしている所を Err に｜担当 io-engineer｜検証 `cargo test -p ppew-ooxml` と `cargo test -p ppew-slides`
  - [x] **SH-M5-5s28**（済み 2026-12-03 PR #2、D-103） ppew-ooxml（同じ再監査）: H-3 マスター・レイアウトの飾りをスライドごとに作り直す（スライド数×飾りの数の Shape が予算の外）→ 資料モデルの図形の総数にパッケージ全体の上限（.ppt の MAX_SHAPES=200,000 と同じ考え）、超えたら警告して打ち切る。sldIdLst の同じ部品の重複は2回目以降を飛ばして警告（仮決め、保存で元の sldIdLst は触らない）。M-2 Master・Layout・pres の Rels の表の見積もりを budget から引いて戻さない。M-4 保存側の予算: reachable() が全 .rels を保存の終わりまで持つ・docs のキャッシュが書いたスライドの木を全部持つ・current_doc の写しを戻さない・`.root.clone()` を数えていない（write_slide_list・write_slide_from・notes.rs・diagram_data）→ raw の Doc も Charge で包む、reachable は target だけ流し読み、書き終えたスライドは docs から外す。M-5 RelsDoc::get が線形で write_slide_list が R² → Id→添字の HashMap。L-1 save.rs:119 の Doc::parse も共有の予算に（5s21 の残り） あわせて 5s18 の報告: 描画の関係（SmartArt の drawing の rels）が壊れた資料は reachable() が全部の関係を読むので触らなくても保存できない（SaveError::Broken）→ reachable を流し読みにするとき、読めない関係の部品は辿らずそのまま残す、レイアウト・マスターの壊れた SmartArt の警告の重なりをまとめる（D-098） あわせて 5s27 の残り: SmartArt の写しの見積もりを描画の木で代用している（shortcut 印）→ 図形の総数の上限を入れるとき図形モデルの見積もりに、キャッシュから読み直したスライドで描画の中の警告が積まれない件｜担当 io-engineer｜検証 `cargo test -p ppew-ooxml` と `cargo test -p ppew-slides`
  - [x] **SH-M5-5s29**（一部: M-3・L-5・(c) 済み。L-3・L-4・(a)(b)(d) は残し） ppew-ooxml（同じ再監査の残り）: M-3 見積もりの係数が 1.5 倍を超える形（xml.rs の短い属性 `b="1"` の名前と値の小さな確保、raw.rs の attrs・kids に shrink_to_fit が無い）→ raw.rs の End で shrink_to_fit、中身のある String ごとに 16〜32B を足して数える、`b="1"` の big_* 試験。L-3 画像の Vec→Arc<[u8]> の写し（pml/mod.rs・ppt/mod.rs）→ Arc に直接読み込む。L-4 chart.rs current() が中の Excel を set_value のたびに clone。L-5 xml.rs validate が属性（未定義の実体・重複・壊れた属性）を見ていない → Start・Empty で attributes() を検査｜担当 io-engineer｜検証 `cargo test -p ppew-ooxml`
  - [x] **SH-M5-5s31** 5s23・5s28・5s29 の残り: ppew-sml の重複 pivotTable 関係と Arc::ptr_eq の近道の専用テスト／ppew-sheets から open_xlsx_vec_with に Vec をそのまま渡して bytes.to_vec() の写しを消す／ppew-ooxml の L-3（画像の Arc 化）・L-4（chart.rs current() の clone、失敗時に編集済みの中身を失わない形で）・(a) SmartArt の見積もりを図形モデルに・(b) キャッシュから読み直したスライドで描画の中の警告・(d) BrokenDiagram の警告の重なり（D-098）・Rels の表の額を固定するテストを強く｜担当 sheets-engine・io-engineer（ui は sheets-ui）｜検証 CI（D-102）と見本の3テスト
    - 済み（2026-12-04）: PR #13（ppew-sheets の写しを1回に。ppew-sml の専用テストは PR #8 で済み）・#14（(b) キャッシュの写しに警告を積み直す。(a)(d) は 8f8c4eb で済み）・#15（L-3 保存の画像を Arc のまま書く・read_part の先確保、L-4 chart_diff をグラフ1つで1回に・失敗時に編集を保つ、Rels の額を固定）。
  - [x] **SH-M5-5s32**（PR #17、D-105。見本3テスト合格） 5s31 の残り（ppew-core の公開 API の追加が要る＝るりあに確認）: `Package::read_part_shared`（読み込みの画像の Arc 化）、`open_package_shared(Arc<Vec<u8>>)`（set_chart_value を重ねて呼ぶときの写し）｜担当 io-engineer
  - [x] **SH-M5-5s30** ppew-slides（5s27 の報告）: BrokenNotes の警告があるスライドではノートの欄を読み取り専用にする（いまは打てて、保存の時に初めて「ノートを変えて保存できません」で自動保存が止まる）。open.rs の文言「壊れているため読めませんでした」が読み込みの予算切れに合わないので「読めませんでした（壊れているか大きすぎます）」の調子に直す。autosave.rs の classify でこの Unsupported の文言が自動保存の停止として正しく出るか確かめる｜担当 ui-engineer｜検証 `cargo test -p ppew-slides notes_pane` と `cargo test -p ppew-slides open`
  - [x] 🛑 **SH-M5-5r3**（D-086: (a) は合格、(b)「更新」は MVP の後へ。IronCalc が外部リンクを読まないため） AC-010 の「更新」（確認したときだけ外部ブックを読む）を作るか範囲を狭めるか（指摘3）｜担当 lead
  - [x] **SH-M5-5r4** crates/ppew-sheets/README.md の「まだ保存できない変更」を今の事実に直す（指摘5）｜担当 sheets-ui
  - [x] **SH-M5-5r5**（D-087） lead: AC-005 の警告は開いたときに1回（自動保存があるため）を DECISIONS に（指摘11）
- [x] **SH-M5-6b** AC-004・023・024・030 を閉じる見本テストを ppew-sml の roundtrip・calc_match に足し、リードが Mac で回す｜担当 sheets-engine → lead
- [x] **SH-M5-6**（1.6.2、D-106） T04-b AC-001〜035 の判定（grader が check.sh を回して PROGRESS に記録・PROGRESS の並びを直す・CHECKS の Sheets 表を今に合わせる）、`docs/EXCEL_PARITY.md`、`/preflight`、版は判定時にアドバイザーに確認（D-037 なら真ん中を上げて 1.7.0、AC が未達なら D-035 の前例で小さい番号）｜担当 grader → lead

- [ ] ⏸ **SH-M5-7** Sheets の MVP 判定 → 1.7.0（D-106）。るりあの返事が要る: AC-008（D-100）・009・010（D-086）と POC-001 を既知の差と認めるか、Google の書き出し .xlsx の見本、手動確認。AC-029 の fuzz の回し直しも｜担当 lead

> **順番の入れ替え（2026-12-08 るりあ、D-110）: Writer より下の「PDF」を先に進める。** PDF の MVP の最後の手順（⏸ を除く）まで終わってから Writer に戻る。Writer は下調べ（WR-M0-1b・1c・4a〜4e）まで済み。

### Writer（writer/PLAN.md）

#### M0 準備
⇉ 並列: WR-M0-3 の後、WR-M0-4a〜4e（Explore。読むだけ・ビルドなし）と WR-M0-5（writer-ui）を同時に。

- [ ] 🛑 **WR-M0-1a** G-10（Sheets の最後の手順 SH-M5-6 が ⏸ を除いて済んだか）と G-11=A（WD-01: PLAN の 0.1.0〜1.0.0 は使わない）を仮決めして D-xxx に（RM:566-570、SPEC:246、PLAN:7）｜担当 lead
- [x] 🛑 **WR-M0-1b**（D-107） G-20=A（ページ割りは `crates/ppew-wml/src/pagination/`、parley を直接使う、ppew-core は変えない。PREP 2-2）と WD-03（draft の「文字の配置は ppew-core」の1行の読み替え）・WD-04（render の持ち場に ppew-wml の pagination を足す。A-1）を仮決め（RM:587、SPEC:30・188、PLAN:39、CLAUDE.draft.md:38）｜担当 lead
- [x] 🛑 **WR-M0-1c**（D-108） WD-05: .docx の読みは ppew-wml（quick-xml と `ppew_core::package`）、保存は ppew-ooxml の `save_unchanged_to_vec`・`save_with_changes_to_vec`・`save_with_parts_to_vec` を使う。ppew-ooxml の公開 API は変えない（A-2。SPEC:187、PLAN:33・45、D-008・D-038・D-058）｜担当 lead
- [ ] **WR-M0-1d** HANDOFF「待っていること」に見本の依頼を書く（G-14。待たない）: .docx 10個（POC-002 のため変更履歴・コメント・目次・フィールド・脚注を含むもの）・30pages.docx・各見本の Word の改ページ位置（ページ数と各ページ先頭の段落番号と行）・.doc 3・.docm 2・.rtf 2・.txt（UTF-8 と Shift_JIS）・.md 3・縦書きの .docx（`~/ppew-fixtures/writer/`。SPEC:66-67・113・109、PREP 1 の表）｜担当 lead
- [ ] **WR-M0-2** WR-M0-1a〜1c を DECISIONS に。CLAUDE.md の冒頭・ディレクトリ配置・「依存ライブラリの参照」を Writer 用に直し、`docs/writer/CLAUDE.draft.md` から Writer に固有の決まりだけを足す（ページ割りの規則の根拠を DECISIONS に残す・外部テンプレートとフィールドの外部参照を確認なしに読まない。CLAUDE.draft.md:39-40）。読み替え: ppew-core は path 依存（WD-06）、bin は `writer-bench-open`（WD-12）、ブランチは `claude/<手順ID>`（WD-13）、draft の `docs/SPEC.md` と見本の `sheets`（WD-14）、外での変更は3つ（WD-15、D-075）、ルートの `tests/roundtrip.rs`・`tests/pagination/` は `crates/ppew-wml/tests/` へ（D-005・G-12）（RM:571-577、PLAN:17）｜担当 lead｜検証 `python3 scripts/project_check.py`
- [ ] **WR-M0-3** 担当 `writer-engine`（`crates/ppew-wml/` のうち pagination 以外、`tests/fixtures/` の Writer 分）と `writer-ui`（`crates/ppew-writer/`）を `.claude/templates/implementer.md` から作り、CLAUDE.md 2章の表に行を足す。render の行に `crates/ppew-wml/src/pagination/`・`crates/ppew-wml/tests/pagination/` を足す（A-1。CLAUDE.md 2章の最後の行、D-037）｜担当 lead
- [x] **WR-M0-4a** pulldown-cmark の最新版・ライセンスを調べて報告し（G-13 で確認済みの依存。SPEC:191）、fresh-docs で `docs/vendor/pulldown-cmark/API-NOTES.md` を作る（PLAN:24）｜担当 lead（調べ物は Explore）
- [x] **WR-M0-4b** fresh-docs で ECMA-376 の WordprocessingML（段落・ラン・改ページ・keepNext/keepLines/widowControl・表・tblHeader・脚注・セクション・段組み・ヘッダーフッター・フィールド・変更履歴・コメントの部品）と互換性オプション（compat）の該当箇所を `docs/vendor/wordprocessingml/API-NOTES.md` へ。取れない部分は「不明」と書く（PLAN:24、SPEC:197、PREP 3「足りないもの」）｜担当 lead（調べ物は Explore）
- [x] **WR-M0-4c** office_oxide 0.1.17 の .doc の読み方（API と上限の決め方）を `docs/vendor/office_oxide/API-NOTES.md` に足す（いまは .ppt だけ。PREP 2-4。上限は ppew-core の Limits との違いも書く）｜担当 lead（調べ物は Explore）
- [x] **WR-M0-4d** krilla 0.8.2 で PDF のしおり（outline）が作れるかを調べて `docs/vendor/krilla/API-NOTES.md` に足す（WD-08。いまの API-NOTES に outline の記述なし）｜担当 lead（調べ物は Explore）
- [x] **WR-M0-4e** RTF の解析 crate の候補を G-13 の (2) の条件で調べて報告だけする（決めるのは WR-M2-4a。SPEC:190・265 TBD-001）｜担当 lead（調べ物は Explore）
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

（細かくした元: docs/writer/STEPS.md。旧 ID との対応・WD-01〜16 の決め所もそこ。D-096）

### PDF（pdf/PLAN.md）

#### M0 準備
⇉ 並列: PD-M0-4a〜4d（lead＋Explore、ビルドなし）と PD-M0-2b（spec-analyst、ビルドなし）は同時に。PD-M0-5a〜5c は 4e の後。

- [x] 🛑 **PD-M0-1**（D-111） G-10・G-11・G-12 を既定の答えで仮決めし、DECISIONS に D-xxx で残す。見本（10個＝文字・スキャン・フォーム付き・署名付きを含む、100pages.pdf、スキャン PDF 3個（日本語）、POC-003 の見本5個。`~/forma-fixtures/pdf/`）を HANDOFF「待っていること」に書く（G-14。待たない）（SPEC:33, 71-74、RM:566-579）｜担当 lead｜検証 `grep -n "forma-fixtures/pdf" docs/HANDOFF.md`
- [x] **PD-M0-2** CLAUDE.md の冒頭（いま作っているアプリ）・ディレクトリ配置・2章の表を PDF 用に直し、下書きから PDF に固有の決まりだけを足す: JavaScript を実行しない・リンク等は確認してから、注釈・フォーム・署名は追記保存・書き直しは署名の警告、証明書・パスワードをコミットもログ出力もしない（キーチェーンは選んだときだけ）、テスト用の証明書は自作（下書き:34-42、G-12。食い違い C-1〜14 の読み替えを書く）｜担当 lead｜検証 `grep -c "ppew-pdfcore" CLAUDE.md`（1以上）、`bash scripts/check.sh`
- [x] **PD-M0-2b** `docs/CHECKS.md` に PDF の表（AC-001〜030・POC-001〜004。列は ID・区分・要求・期待・重み・状態・担当・根拠、状態は TODO）を足す（CLAUDE.md 1章の2、PLAN:177-215）｜担当 spec-analyst｜検証 `grep -c "^| AC-0" docs/CHECKS.md`（PDF 分が 30 増える）、`python3 scripts/project_check.py`
- [x] **PD-M0-3** 担当 `pdf-engine`（`crates/ppew-pdfcore/`、`tests/fixtures/` の PDF 分）、`pdf-ocr`（`crates/ppew-ocr/`）、`pdf-ui`（`crates/ppew-pdf/`）を `.claude/templates/implementer.md` から作り、CLAUDE.md 2章の表に行を足す（RM:490、CLAUDE.md 2章の最後の箇条）｜担当 lead｜検証 `ls .claude/agents/pdf-*.md`、`grep -c "{{" .claude/agents/pdf-*.md`（0）
- [x] **PD-M0-4a**（D-112） hayro（hayro-interpret・hayro-syntax）・lopdf の最新版・ライセンス・ネットワーク系の依存の有無・unsafe の有無を調べて報告（SPEC:190-191, 203、G-13）｜担当 lead（調べ物は Explore）｜検証 報告を DECISIONS に D-xxx
- [x] **PD-M0-4b** fresh-docs で hayro・lopdf を `docs/vendor/hayro/API-NOTES.md`・`docs/vendor/lopdf/API-NOTES.md` へ。hayro の描画先（独自の描画先を作る口）と未対応の機能、lopdf の追記保存（IncrementalDocument）・暗号化・読み込みの上限の有無を必ず書く（PLAN:24、SPEC:190-191, 200, 203）｜担当 lead（調べ物は Explore）｜検証 `ls docs/vendor/hayro docs/vendor/lopdf`
- [x] **PD-M0-4c** fresh-docs で ISO 32000 の注釈・フォーム・署名・追記保存・暗号化（権限）・アクションと添付の章を `docs/vendor/pdf-spec/API-NOTES.md` へ（PLAN:24。暗号化・アクションは AC-006・026 のため）｜担当 lead（調べ物は Explore）｜検証 `ls docs/vendor/pdf-spec`
- [x] **PD-M0-4d** fresh-docs で Vision（文字認識）と Windows.Media.Ocr（言語パックの条件を含む）を `docs/vendor/ocr/API-NOTES.md` へ（PLAN:24、SPEC:194, 203）｜担当 lead（調べ物は Explore）｜検証 `ls docs/vendor/ocr`
- [x] 🛑 **PD-M0-4e**（D-113） 「要確認」と SPEC の表に無い依存を G-13 の順で仮決めし D-xxx に: (1) 署名（RustCrypto の cms・x509-cert と p12 の読み込みの crate の実名、鍵の演算 rsa・p256 系・sha2）（SPEC:193, 272、G-30）(2) OCR の objc2 系の Vision（ppew-slides の固定に揃える。C-12）と `windows` クレート（SPEC:194）(3) キーチェーン（Mac・Windows。AC-012、SPEC:124）(4) PNG・JPEG の読み込み（AC-013、SPEC:125）。ネットワークを使わないことを確かめる（CLAUDE.md 0章）｜担当 lead（調べ物は Explore）｜検証 DECISIONS に D-xxx
- [x] **PD-M0-5a** `crates/ppew-pdfcore`・`crates/ppew-ocr` を workspace の `members` に足す（中身は空。ppew-core は `workspace = true`。gpui に依存しない＝compliance.json の検査に ppew-pdfcore・ppew-ocr も足すかはリードが決める）（G-12、PLAN:24、下書き:13-14）｜担当 pdf-engine（ppew-ocr の Cargo.toml は pdf-ocr）｜検証 `bash scripts/check.sh`
- [x] **PD-M0-5b** `crates/ppew-pdf` を足し、ダークの空ウィンドウ（ppew-sheets の起動部分と ppew-ui の配色を手本に）（PLAN:12, 25、D-041）｜担当 pdf-ui｜検証 `bash scripts/check.sh`、`cargo run -p ppew-pdf`（この Mac で目視）
- [x] **PD-M0-5c**（代わりに CI の windows run 47985651765 で3 crate のビルドとテストを確認。道具は入れない） Windows 向けの確かめの道具を入れる（`rustup target add x86_64-pc-windows-gnu`、`brew install mingw-w64`）と、3つの crate の cross の check（PLAN:12「Mac と Windows で」、RM:660）｜担当 pdf-ui｜検証 `cargo check --target x86_64-pc-windows-gnu -p ppew-pdf -p ppew-pdfcore -p ppew-ocr`
- [x] **PD-M0-6**（1.6.3） M0 の版（G-11=A）｜担当 lead｜検証 `bash scripts/check.sh`（project_check が VERSION と Cargo.toml の一致を見る）

#### M1 PoC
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
- [ ] **PD-M1-1h**（D-052）1b〜1d の読み込みの mutants（`-f crates/ppew-pdfcore/src/load/...` に絞る）→ missed を pdf-engine へ｜担当 grader｜検証 印の無い missed 0件
- [x] 🛑 **PD-M1-2a**（D-117: 案 B） T01-d 描画の流し方の棚卸し: hayro-interpret の描画先の呼び出し（4b の資料）と ppew-core の `DisplayItem`（display_list/mod.rs:85-120）を対照表にし、足りない物（ソフトマスク・シェーディング・合成モードなど）を数える。結論の案は A: DisplayItem に足す（共用 crate の公開 API の追加。RM:580 の「足すだけ」で、Slides・Sheets・Writer の SPEC と食い違わないことを確かめる）、B: hayro の画像化をページの画像としてキャッシュし、注釈など PPEW が描く物だけ描画命令にする。AC-003（低解像度で先に出す、SPEC:115）と合わせて決める（SPEC:190、PLAN:34）（B-1）｜担当 lead（調べ物は Explore）｜検証 DECISIONS に D-xxx
- [x] **PD-M1-2b** T01-e 2a の形で1ページを描く関数（ページ番号を指定して描ける＝1ページ目を最優先にできる形。描画の前に検査だけの Device で画像の実寸を上限に当てる＝D-119。`guard` で包む）（PLAN:34, AC-001）｜担当 pdf-engine（DisplayItem を足すなら先に lead／render）｜検証 `cargo test -p ppew-pdfcore render_page`（案）
- [ ] **PD-M1-2c** T01-f ppew-pdf でファイルを開いて1ページ目を表示（`crates/ppew-pdf/src/page_view/`。PLAN:33）。開けないファイルは「このファイルは開けません」（SPEC:137）。panic のフックは場所だけを出す（監査 L2）｜担当 pdf-ui｜検証 `cargo test -p ppew-pdf page_view`（案）、`cargo run -p ppew-pdf`（目視）
- [x] **PD-M1-2d** T01-g 開く時間の計測 bin `pdf-bench-open`（開く〜1ページ目まで、5回の中央値。C-3・C-15、SPEC:113）｜担当 pdf-ui｜検証 `cargo run -p ppew-pdf --release --bin pdf-bench-open -- ~/ppew-fixtures/pdf/100pages.pdf`（見本が無ければ 2e の自作で）
- [x] **PD-M1-2e** 自作の見本（G-14。100ページの PDF・文字の PDF・日本語・英語・部分化フォント・注釈・フォーム・署名付き）を作る手段を用意する（ppew-core の PDF 書き出し `render_pdf`（crates/ppew-core/src/pdf/mod.rs:103）・reportlab・soffice での変換など。Slides の `scripts/make_fixtures.py` と同じやり方）。人の資料は入れない｜担当 pdf-engine（scripts/ に置くなら lead）｜検証 `cargo test -p ppew-pdfcore fixtures`（案）
- [x] **PD-M1-3a** T02-a（`save::append_annotation`、編集用の読み込み `load::open_for_edit`。6000ページ・40MB・値360万で RSS 153MB・release 1.1秒） 注釈を1つ足して追記保存（D-120: 文書全体を lopdf に読まずに足せるかを先に使う。大きな文書で注釈を付けて保存するまでの RSS が 500MB 以下かのテストを入れる）。先頭のバイト列が元と同じテスト（AC-019(b)、PLAN:37-41）。保存はバイト列を返すだけ（ファイルに書くのは pdf-ui が ppew-ui::files で。D-059）｜担当 pdf-engine｜検証 `PPEW_FIXTURES=~/ppew-fixtures/pdf cargo test -p ppew-pdfcore incremental_save`（見本が無くても自作の見本で回る形に。RM:594-596）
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
- [x] **PD-M1-8a**（PR #59） T05-a Mac の Vision で認識し、文字と枠（ページ上の位置）を返す（ppew-ocr は認識だけ。言語は日本語・英語）（AC-018、PLAN:55-59、SPEC:130）｜担当 pdf-ocr｜検証 `cargo test -p ppew-ocr ocr_japanese`
- [ ] **PD-M1-8b** T05-b 8a の結果を見えない文字の層としてページに足す（7a の土台を使う。見た目は変わらない）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore text_layer`（案）
- [ ] **PD-M1-8c** T05-c 文字の層を足した PDF で目的の語が見つかる（`pdftotext` と、M2 の検索ができたら ppew-pdfcore の検索でも）。1ページの時間を測る（POC-004、SPEC:74）｜担当 grader｜検証 PROGRESS に結果
- [x] **PD-M1-9**（PR #61。日本語の精度は手動確認待ち） T05-d Windows.Media.Ocr（`windows` クレート）。この Mac では cross の `cargo check` まで、精度は手動確認待ち（G-30、RM:588）｜担当 pdf-ocr｜検証 `cargo check --target x86_64-pc-windows-gnu -p ppew-ocr`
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
- [ ] **PD-M2-5b** T04-b 権限（編集の制限）を読み（D-120: lopdf の全部読みに頼らず /Encrypt の辞書を読む）、編集の前に権限パスワードを求める状態を返す（SPEC:148）｜担当 pdf-engine｜検証 `cargo test -p ppew-pdfcore encrypted`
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

（細かくした元: docs/pdf/STEPS.md。旧 ID との対応・食い違い 16 件の既定もそこ。D-096）

## 2. 関門と既定の答え（🛑 は仮決めして進む・⏸ は飛ばして先へ）

各関門の **→ 既定の答え** で仮決めし、D-xxx「仮決め（自走）」と HANDOFF「仮決めしたこと」に残して進む（0章「自走の決まり」）。るりあが後で覆したら、その D-xxx に書いた「直す場所」を直す。

### Slides
- **G-01**（SL-M8-8）M8 の「書く」（T02c）は、るりあの見本が届くまで着手しない（D-025）。SL-M8-7 まで終わっても届いていなければ、案は A: M9 に進み、届いたら M8 に戻る。B: 見本を待つ。T02c 無しで M8 の判定（T04）をしない。
  **→ 既定の答え:** A。SL-M8-8〜13 を ⏸ にして M9 へ進む。見本が届いたら（HANDOFF で分かったら）M8 に戻る。
- **G-02**（SL-M9-1）M9 はアニメーションの公式資料を取り込んでから（D-020 TBD-005=A）。**→ 既定の答え:** ooxmlsdk 0.15.0 の生成スキーマを出典にし、そこにある種類を全部（PLAN の「全種類」）範囲にする。
- **G-03**（SL-M10-1）動画・音声の依存 crate の名前の確認（D-020 TBD-004）。**→ 既定の答え:** macOS は objc2 系（`objc2-av-foundation`）、Windows は `windows` クレート（Media Foundation）。版はその時の最新を crates.io で確かめる。選び方は G-13 と同じ。
- **G-04**（SL-M10-14）2.0.0 の後の順番（第3段階か Sheets か）。**→ 既定の答え:** このファイルの順番どおり Sheets → Writer → PDF の MVP を先にする。Slides の第3段階は全アプリの MVP の後。
- 公開 API の変更（SL-M9-2・SL-M10-2 ほか）。**→ 既定の答え:** PLAN に書いてある形で足す（既存の形は変えず、足すだけにする）。他のアプリの SPEC と食い違わないことを確かめて D-xxx に残す。
- HANDOFF「るりあに確認すること」の各項目と、画像の切り抜きの段階の食い違い（slides/PLAN.md:124 は M2、slides/SPEC.md:53 は第4段階）は、そこに触れる手順で仮決めする。**→ 既定の答え:** 変える範囲が一番小さい案（公開 API を変えない案）。画像の切り抜きは SPEC どおり第4段階（いまは何もしない）。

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

コードをわざと1か所ずつ壊して（`<` を `<=` に、`+` を `-` に、関数の中身を既定値に、など）テストを回し、**壊したのにテストが通ってしまった所（missed）＝テストが見ていない所**を見つける道具。CLAUDE.md 4章・8章「検証の知見」と `docs/MUTANTS.md` が元の決まり。ここでは回し方をまとめる。

### いつ・だれが
- **保存・読み込み（ファイルを書き換える・解釈する所: ppew-ooxml の save 系、ppew-sml の save.rs・guard.rs・読み込み、ppew-core::package など）を変えた手順の後だけ**、**grader** がそのファイルに絞って回す（2026-11-29 るりあ、D-052。マイルストーンごとの全体の検査はやめた。M3 は 4,755 件で半日〜1日かかるため）。マイルストーンの「〜の検証」は check.sh・CHECKS・外部ツールでの確認で、版上げは check.sh の合格で行う。
- missed は持ち場の担当に振り分けて、テストを足させる。保存・読み込みの範囲で**印の無い missed が0件**になったら、その手順を済みにする。
- この Mac には `cargo-mutants` 27.1.0 が入っている（無ければ `cargo install --locked cargo-mutants`）。

### 回し方（長いので grader は裏で回す）
```bash
# 1. 範囲を決める: マイルストーンを始めた時の main のコミットから今までの差分
git diff <始めた時のコミット>..HEAD -- crates > /tmp/mutants.diff
# 2. 件数を先に見る（数百件を超えたらファイルで絞る）
cargo mutants --list --in-diff /tmp/mutants.diff | wc -l
# 3. 回す（6 コアまで: -j 2 と、ビルド・テストを各 3 並列に絞る。-j を上げるとコピーごとに全コアでビルドして Mac が止まる）
CARGO_BUILD_JOBS=3 RUST_TEST_THREADS=3 NEXTEST_TEST_THREADS=3 cargo mutants --in-diff /tmp/mutants.diff -j 2 --output target/mut/<名前>
```
- 共通の設定は `.cargo/mutants.toml`（mutants 用の profile・cap_lints・timeout 3倍・`crates/*/src/bin/**` を除外）。出力は scratchpad でなく `target/mut/` に置く（セッションが切れても残る）。
- **この Mac で使ってよいのは 6 コアまで**（2026-11-29 るりあ。前は 4）。`.cargo/config.toml`（build.jobs=3・RUST_TEST_THREADS=3）と `.config/nextest.toml`（3）で固定してある。ビルドする担当は同時に 2 人まで、mutants の間はほかにビルドしない。
- 共有の crate（ppew-ui など）を変異させるときは `--test-package ppew-ui,ppew-slides,ppew-sheets` で使う側のテストも回す（既定では変異させた crate のテストしか回らない）。ほかの担当が worktree でビルドしている間は `--gitignore true`（`.claude/worktrees/*/target` をコピーしようとして落ちる）。
- ファイルで絞る: `cargo mutants -p ppew-ooxml -f crates/ppew-ooxml/src/save_pml/notes.rs`（`-f` は何度でも並べられる）
- 特定の変異だけ: `cargo mutants -f <ファイル> -F '<--list に出る名前の一部（正規表現）>'`
- テストを足した後に、前回 caught だったものを飛ばして回し直す: 同じ引数に `--iterate` を足す
- 遅いテストで timeout が出るとき: `--timeout-multiplier 3`
- ppew-slides は GPUI のビルドが重い。ppew-slides のファイルが差分に無ければ、自然に範囲から外れる。差分にあるときは `-f` で変えたファイルだけにする。

### 結果の読み方（`mutants.out/`。git には入れない）
| ファイル | 意味 | すること |
|---|---|---|
| `caught.txt` | 壊したらテストが落ちた | 何もしない（良い） |
| `missed.txt` | 壊してもテストが通った | 下の手順で処理する |
| `timeout.txt` | 壊したら終わらなくなった | たいてい無限ループで捕まえた扱い。気になるなら `--timeout-multiplier` を上げて回し直す |
| `unviable.txt` | 壊したらビルドできなかった | 何もしない |

### missed の処理（docs/MUTANTS.md の grader の手順と同じ）
1. `grep -rn "mutants: " crates` で印の一覧を出し、印の**次の行**に当たる missed を外す。
2. 残りを、ファイルの場所で持ち場の担当に振り分ける（`crates/ppew-ooxml/`→io、`crates/ppew-core/src/{layout,chart,pdf}/`→render、`crates/ppew-slides/`→ui、共有の型→lead）。依頼の文に `missed.txt` の行（`ファイル:行:列: 変異の説明`）をそのまま書く。
3. 担当は、**その変異で落ちるテスト**を足す。足したら `-f <ファイル> --iterate` で caught になったことを確かめる。座標や寸法は描画命令のスナップショットで、上限は「ちょうど」と「1つ超え」の両方で捕まえる（CLAUDE.md 8章）。
4. テストで捕まえられないものだけ、行の直前に印を付けて `docs/MUTANTS.md` の表に1行足す（担当がする）:
   - `// mutants: equivalent — <理由>` … 壊しても結果が同じ（等価）。**理由を書けないものに付けない。**
   - `// mutants: untested — <理由>` … 今は試せない（見本が無いなど）。試せるようになったらテストを足して印を消す。
5. grader がもう一度 `--iterate` で回し、印の無い missed が0件になったことを報告する。

自走の中でも、印は「missed を消す近道」ではない。リードは担当が付けた equivalent の理由を読み、納得できなければテストを足させる。

## 6. この Mac の環境（2026-11-23 に用意）

CLAUDE.md 8章の「環境の知見」はクラウドの Linux コンテナの話。この Mac では次のとおり。
- Rust は `rust-toolchain.toml` の 1.98.1 が自動で選ばれる（rustup）。
- GPUI のビルドに Xcode の Metal Toolchain が要る（`xcodebuild -downloadComponent MetalToolchain`、入れ済み）。
- PDF のテストは `pdfinfo`・`pdftotext` があれば使う（`brew install poppler`、入れ済み。無くても通る）。
- 見本は `~/forma-fixtures`（2026-12-03 にそろった）。見本を使うテストは `PPEW_FIXTURES=~/forma-fixtures` を付けて回す。リポジトリには絶対に入れない。
- 禁止語の一覧 `~/.config/ppew/privacy-denylist.txt`（るりあが作る。Claude は読まない）。無いと privacy_check と check.sh が落ちる。
- clone したら一度だけ `git config core.hooksPath .githooks` でフックを有効にする（るりあが行うか、許可を求めてから）。
- 画面はこの Mac で直接開ける（`cargo run -p ppew-slides`）。「手動確認待ち」のうち Mac の画面で済むものは、るりあと一緒にここで確かめられる。
- Windows 向けの確認は、この Mac では `rustup target add x86_64-pc-windows-gnu` と `brew install mingw-w64` を入れれば `cargo check --target x86_64-pc-windows-gnu` まで（未導入。入れるときは依頼の中で）。

- 後に回したもの（MVP の後）: AC-010(b) 外部ブックの「更新」（D-086）。

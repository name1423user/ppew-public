# 引き継ぎメモ（HANDOFF）

> **作業の場所が公開の `name1423user/ppew-public` に移った（2026-12-03、D-101）。非公開の ppew は保管庫で触らない。最初に `gh pr list` と main の CI の結果（`gh run list --branch main -L 3`）を見て、赤なら先に直す。push の前は CLAUDE.md 0章「push 前の確認」。**

> **次の順（2026-12-12、版 1.6.4）:** PDF の 1o（#82）・SL-M8-11（#83）・SL-M8-12（#84、comments.rs の mutants は印なし 0、pml/mod.rs の読み込み側も印なし 0）は main。SL-M8-13 で版を 1.6.4 に（台帳も）。PD-M1-1m（fuzz、grader）が実行中。次: M10 の SL-M8-14（⏸ 見本待ち）を飛ばし、PDF の 2b → 2c〜2e → 3a。**CI の必須チェックは privacy・docs の2つだけになった（るりあが ruleset から macos・windows を外した）。PR の前に Mac で check.sh を緑にする。** CHECKS.md の AC-041・043 の古い記述は SL-M8-14 で整理する。
> **仮決め:** 2026-12-12 CI の必須を privacy・docs に絞る（るりあの指示）。覆すとき: GitHub の ruleset「main」。

> **次の順（2026-12-09 昼、るりあの指示で締め。版 1.6.3 のまま）:** 動いている担当はない。最初に `gh pr list`・`gh run list --branch main -L 3`（#79 の main の CI は締めた時点で実行中）。
> 1. **SL-M8-11・12（grader）**: #79（コメントの保存）は main。mutants は GitHub の run 48203878449（ooxml、save_pml/comments.rs・mod.rs）を締めた時点で実行中 → MISSED 行を読み、印の無い missed を io へ。11（python-pptx での読み返し。io は自作見本4つで開けることまで確認）と CHECKS の AC-041〜044・PROGRESS の手動確認待ちは未記録。終わったら SL-M8-13（版。1.6.4 の見込み、上げる前に advisor）と M10 の SL-M8-14。ROADMAP の SL-M8-5b の検証 `comments_unsupported` は 0 件になった。ppew-slides/src/autosave.rs の `OOXML_COMMENTS`・`MSG_COMMENTS` はもう通らない（消すなら別手順）。
> 2. **PD-M1-1o（pdf-engine、D-120）**: ブランチ `claude/PD-M1-1o`（e8d0326、**途中・未検証**。origin/main より少し古い）を続きから。下書き PR #78（`claude/PD-M1-1n`）は lopdf の穴2つと値の数の下見を持つので、1o に取り込むか 3a で使ってから閉じる（そのままマージしない: 仮の上限が普通の大きな PDF を断る）。
> 3. その後 1m（fuzz。macOS で `-s none` は office_oxide のリンクで落ちるので `RUSTFLAGS="-Clink-arg=-Wl,-undefined,dynamic_lookup"` を足す。本番の上限のまま `-max_len=1048576`）→ 1h（mutants、GitHub）→ 2b（D-117・D-119: タイル描画、描画前に検査の Device、guard）→ 2c〜2e → 3a。
> - **3a の調査は済み**: 追記保存は全体を持たずに書ける。`Document::load_mem_with_options(bytes, LoadOptions::with_filter(f))` で要る物だけ残す → `IncrementalDocument::create_from(bytes, doc)` → 新しい番号は `add_object`/`new_object_id`（`set_object` は max_id を上げない）。filter は fn ポインタ（番号は static で渡す）、ObjStm の入れ物を捨てると中身も消える、`%PDF-` の前にゴミがあるファイルは断る、/Annots が間接参照なら残す。
> - コマンドの注意: `~/.config/ppew/**` を守る拒否の決まりがあり、`cd` した後の再帰 grep や `git config` を混ぜた複合コマンドは拒否される。絶対パスで1つずつ。

> **次の順（2026-12-09）:** PDF M1 は監査の直し 1i〜1l まで main（#73）。pdf-engine が 1n（値の数の下見、D-119 追記）、grader が 1f（直す前のコードの fuzz）。次は SL-M8-7b（ui、`Comment::anchor_shape`）→ SL-M8-9・10（io）、PDF は 1m → 1h → 2b。

> **次の順（2026-12-08 夕、セッション終了。版 1.6.3）:** 動いている担当はない。PDF M1 は 1a〜1e・8a・9 まで main（#67 xref の下見、#68 fuzz の入口。どちらも緑）。次は **1f**（`crates/ppew-core/fuzz/` の open_pdf_hayro・open_pdf_lopdf を Mac で `nice`・`-jobs=1`・各600秒。種は `fuzz/make_pdf_corpus.py`。20秒で rss が約 470MB だったので 500MB の上限に当たるなら `-s none` か `-fork`。ついでに Sheets の open_xlsx_bytes も600秒で回せば AC-029 が戻る）、1g（security-auditor。未テストの爆弾: LZW・ASCII85 の z・インライン画像・JPX/JBIG2 の実寸・hayro の走査だけに見える物・途中の Predictor。xref の下見の残り: 古い形式の xref 表の行は数えていない）、1h（mutants は GitHub、ppew-pdfcore）。2a（描画の対照表、ビルドなし）は並べてよく、A/B を選ぶ前に advisor。2b は描画を guard で包む、2c は max_input_bytes を超えて読まない、2d は開くとき全ストリームを3回前後展開するので1秒を測る、3a は lopdf の追記保存の記述をソースで照合。

> **次の順（2026-12-08 午後その3）:** #65（1b の続き）が緑で OPEN なら手でマージして 1b を [x]。動かすもの: io-engineer が 1e（fuzz の入口、D-116）、pdf-engine が xref の項目数の下見（max_objects、ちょうど／1つ超え）。次は 1f（fuzz を Mac で回す。ついでに Sheets の open_xlsx_bytes も600秒で回し直せば AC-029 が戻る）、1g・1h。2a（描画の対照表、ビルドなし）は並べてよく、A/B を選ぶ前に advisor。2d の注意: 開くとき全ストリームを3回前後展開する。

> **次の順（2026-12-08 午後その2）:** PR: #62（PD-M1-1b〜1d）・#61（PD-M1-9）は自動マージ待ち（緑で OPEN のままなら手でマージ。マージ後に 1b〜1d・9 を [x]）。pdf-engine が 1b の穴2つを修正中（D-115）。次は 1e（fuzz）。ROADMAP への持ち越し: 1g は未テストの爆弾（LZW・ASCII85 の z・インライン画像・JPX/JBIG2 の実寸・hayro の走査だけに見える物・途中の Predictor）、2b は描画を guard で包む、2c は max_input_bytes を超えて読まない、2d は開くと全ストリームを2回展開するので1秒を測る、3a は lopdf の追記保存の記述をソースで照合、1h の前に mutants.yml の選択肢に ppew-pdfcore を足す。担当への依頼には「scratchpad のファイル名は手順 ID を付けて固有にする」。

> **次の順（2026-12-08 午後、PDF M1 の途中）:** 動いている担当: pdf-engine が PD-M1-1b〜1d（claude/PD-M1-1b）、pdf-ocr が PD-M1-9（claude/PD-M1-9）。PD-M1-8a は PR #59。次は 1e 以降（pdf-engine の列）、pdf-ui の 2c→2d は 2b の後。8b は 7a の後。起動直後の Vision の初回は約28秒かかった（AC-018 は初回と2回目を分けて測る）。

> **次の順（2026-12-08 昼、PDF M0 完了 1.6.3）:** 次は PDF の M1（PD-M1-1a は 🛑＝advisor の後に仮決め）。pdf-engine の列（1a→…）と pdf-ocr の列（8a→9）を並べる。見本は自作で仮の判定（G-14）。担当の種類 pdf-engine・pdf-ocr・pdf-ui は 2026-12-08 に定義したので、読み込まれていないセッションでは general-purpose に `.claude/agents/pdf-*.md` を読ませて振る。D-112・113 の照合は依存を最初に足す手順で。

> **次の順（2026-12-08 昼、Mac）:** Sheets は 1.6.2 で締めた（残りは ⏸ SH-M5-7）。るりあの指示で Writer より PDF が先（D-110）。PD-M0-4b〜4d の下調べは済み。次は PD-M0-1（advisor の後に仮決め）→ 4a の D-xxx → 4e → 2・2b・3 → 5a〜5c → 6。Windows.Media.Ocr は MSIX のアプリ向けと文書にあるので POC-004 の最初に確かめる。テストは Mac で回してよい（D-109）、mutants は GitHub。

> **次の順（2026-12-08 朝、Mac）:** 1m-n（PR #39、run 47513396042 の印なし missed 4件）はマージ済み。残りの確認は mutants run 47952709939（clipboard・cond）と 47953669127（save.rs の確認）で印なし missed 0 なら 1m を [x]（shard 6 の途中終了分は save.rs の回し直しで見る）。見本テスト3本は 64ce148 以降の main で合格（roundtrip 54・ppt_open 4・calc_match 3）。SH-M5-6b（AC-004・023・024・030 の見本テスト、claude/SH-M5-6b）を実行中。版は release 監査の意見どおり AC が残るなら 1.6.2（D-035 の前例）、決める前に advisor。その後 Writer。

> **次の順（2026-12-05 夕、Mac。るりあの指示で再起動のため締め）:** 1m の確かめ run 47312287922（ooxml）・47312293977（sml）の印なし missed 8件は PR #35（1m-l、ooxml 3件）・#37（1m-m、sml 5件＋parse_tsv が変異で止まらない作りを直した）で片付けた（自動マージ待ち。次のセッションは最初に gh pr list で残っていないか見る）。run 47312293977 の shard 6（print.rs・round.rs・save.rs）はログが無く、run 47513396042（8分割）で回し直し中＝結果の MISSED を読む。shard 11（clipboard.rs・cond.rs）はランナーが落ちて途中まで＝#37 が入った後に `gh workflow run mutants.yml -f package=ppew-sml -f files="crates/ppew-sml/src/edit/clipboard.rs crates/ppew-sml/src/edit/cond.rs" -f shards=4` で回し直す。この2つで印なし 0 なら 1m を [x]。SH-M5-6 の前半（grader の AC 判定: 合格23・一部7・手動待ち5・未達0、EXCEL_PARITY.md）は PR #36。後半（版）はアドバイザーに確認してから: VERSION は既に 1.6.1（HANDOFF の 1.6.0 は古い）。一部合格の AC-004・023・024・030 は PPEW_FIXTURES で動く開く・往復・更新のテストを sheets-engine が足せば「見本で合格」にできる。fuzz（AC-029）は 5s12〜5s32 の後に回し直していない。POC-001 は不一致の原因が関数でなく日本語の名前（D-100）。sml の印が「次の行」に当たらない形（複数行のコメント・if の頭）が他にもありうる。動いている担当はなし。

> **次の順（2026-12-04 夜、Windows 機）:** 1m-f〜k は全部 main に入った（#25・#26・#28・#30・#32・#33）。いまは確かめの mutants 待ち: ooxml run 47312287922・sml run 47312293977（ROADMAP の 1m の行）。結果は各ジョブのログの MISSED 行から集める（注釈は1ジョブ10件で切れる）。印なしの missed が残れば Sonnet の担当に振る、0 なら 1m を [x] にして SH-M5-6 → Writer。動いている担当はなし。

> **次の順（2026-12-04 夕、Windows 機）:** #23・#25・#26・#28・#30 は main に入った（1m-f・g・h・i）。ooxml の mutants はるりあの判断 A で5ファイルだけ run 47302400125。sml の mutants 回し直し run 47263643359 の shard 0・4（ランナー切れ）を再実行中、run 47263647430 も実行中。結果の missed はログの MISSED 行から集める（注釈は1ジョブ10件で切れる）。次: 1m の残り → SH-M5-6 → Writer。

> **次の順（2026-12-04 午後、5時間枠 85% で締め）:** 5s31・5s32 は main に入った（見本3テスト合格）。いまは SH-M5-1m の途中（ROADMAP の 1m の行の「途中」）。#18・#19 は main に入った。#20・#21・#23 は CI 待ち（自動マージ設定済み。次のセッションは最初に gh pr list で残っていないか見て、赤なら gh run view --log-failed で直す）。sml の mutants 回し直し run 47263643359・47263647430 の結果も次のセッションで読む。いま動いている担当はなし。Windows 機で見本3テストを回すときは CARGO_TARGET_DIR=~/ppew-target が必須（OneDrive の削除禁止 ACL）。次: 1m の残り → SH-M5-6 → Writer。

> **前の次の順（2026-12-04 昼、Windows 機）:** 5s31 は PR #13・#14・#15（自動マージ待ち）。見本は Windows 機の `~/forma-fixtures` にも取り込んだ（PPEW_FIXTURES は未設定、見本の .ppt は無し）。#13・#15 は開く・保存を変えたので見本の3テストが要る（どこで回すかるりあ待ち）。次: 5s32（公開 API の追加の確認）→ 1m → SH-M5-6 → Writer。

> **前の次の順（2026-12-03 夜）:** 5s23・5s28・5s29（一部）は main に入った（PR #2・#3・#5、CI 緑・見本の3テスト合格）。残り: 5s31（残りの寄せ集め）→ 1m（mutants。D-102 で Mac では重いものを回さないので、回す場所をるりあに確かめる）→ SH-M5-6（MVP 判定）→ Writer。重いビルドとテストは Mac で回さず CI（D-102）、PR は CI 緑なら自動マージ。

新しいセッションは、まずこのファイルを読んでから `docs/ROADMAP.md`（全アプリの順番と、止まって聞く関門）→ `CLAUDE.md` → `docs/CHECKS.md` → `docs/DECISIONS.md` の順に読む。
**作業のたびに更新し、細かくコミット・push する**（るりあの指示 2026-11-21: トークンがいつ切れても続きから再開できるように）。

最終更新: 2026-12-03（Mac の Excel・PowerPoint で見本がそろった。roundtrip 54 合格・calc_match 不一致 42/25,305＝D-100）／2026-12-02 昼（5時間の枠 89% で締め）／2026-12-01 夕（週の枠 96% で締めた。SH-M5-4f・4e1・4e2・4c2・5r1〜5r5（5r2 は a だけ）と release 監査を済ませた）／前々回 2026-11-30 夜（るりあの指示で締めた。今日の午後に SH-M5-1f2・2c・5s2f・5u2a〜5u6c・5s3・5s4・5s4b・4b・4c 前半・4d を済ませた）／前回 2026-11-24（SH-M2-11 済み）
ブランチ: main（1機能1ブランチ `claude/<機能名>` を切り、終わったら PR と自動マージ（D-101）。upbeat-johnson までの履歴は main に入った）
版: `VERSION` 1.6.4（Slides M8 の保存。1.6.3 = PDF M0。1.6.2 は2026-12-08、Sheets M5・MVP 判定は保留＝D-106。1.5.1 = Sheets M0 … 1.5.5 = Sheets M4、1.6.0 = 名前を PPEW に（D-099））。PPEW Slides は 1.5.0（M10 まで。M8 の保存は 2026-12-09 に main。検証と版が残り）。

## いまの位置

> **リセット券（2026-12-01 るりあ）:** 2026-12-16 まで使えるフルリセット券が3枚ある（週の枠も戻る。5時間の枠の制限はそのまま）。使い切りたいので、自走は節約せず5時間の枠いっぱいまで動く（95%で締める決まりは同じ）。週の上限に当たったら、るりあが券を使って再開する。週の枠が自然に戻るまで1日を切っていたら、券を使わずに待つ。12-13 の時点で余っていたら、重い作業（監査役の全体レビュー・mutants・長い fuzz）で使い切る。

> **報告は1手順ごとに1〜2行（2026-11-29 るりあ、CLAUDE.md 8章）。**

> **使用量の運用（2026-11-29 るりあ）: 片が戻るたびに get_usage を見る。5時間の枠が 85% 未満ならビルドする担当を2人まで並べてよい。85% 以上は1人ずつにし、新しい依頼は 90% 未満のときだけ出す（1手順で約5%増えるので、終わりが 95% に収まる）。95% に達したら締める（CLAUDE.md 8章）。タイマーでの監視はしない（起きるたびに会話全体を読み込んで使用量が増えるため）。**

> **担当の体制（2026-11-29 るりあ）: ふだんは担当2人まで（読むだけの担当も数に入れる。ビルドする担当は2人まで、それぞれ自分の worktree で jobs=3）。枠のリセットまでに使用量が余りそうなときだけ4人まで（ビルドは2人のまま、残りは ui-reviewer・security-auditor・release-auditor・spec-analyst のように読むだけの担当）。1人戻ったらすぐマージし、空いた枠に次の手順を入れる。止まった担当は再開できないので、残った worktree（`.claude/worktrees/agent-*`）で新しい担当に続きをさせる。**

> **次の順（2026-12-02 昼、使用量の枠で締め）:** 今日 main に入れた: 5s12・5s17・5s19・5s21・5s13・5s18・5s27・5s25・5s30・5s26（合わせた main の check.sh 1710 緑、その後も各ブランチで緑）。5s24・5s22 も済み（check.sh 1725 緑）。いま動いている担当・途中のブランチはなし。残りの順: engine は 5s23（ピボットの M-1 も）、io は 5s28 → 5s29、その後 1m（mutants。対象の関数は ROADMAP の 1m の行に足してある。ファイルの組ごとに分け、回している間はほかにビルドしない）→ SH-M5-6（MVP 判定・版はアドバイザーと）→ Writer。security の再監査は今日2回した（指摘は 5s25〜5s29 に入れた）。これ以上の監査は 1m の後まで出さない（手順が片付けるより早く増えるため。アドバイザーの助言）。
> **前の次の順（2026-12-01 夜、締め・使用量93%で止めた）:** 途中のブランチ2つ（push 済み・未検証）: sheets-engine の `claude/SH-M5-5s12`（3ab8d77 が本体＝ピボットの予算をブック全体で1つ・freeze の分類を番号ごと1回・条件付き書式の面積の合計 max_cf_cells 1億。4472bef は guard の単体試験を書いている途中で止めたもの。ce30816 から）、sheets-ui の `claude/SH-M5-5s17`（ae56a3d、8e931d6 から。**計測で前の線形のやり方に戻して基準 142.5ms を測った直後に止めたので、索引の版に戻っていない可能性が高い。diff を見て索引の版に戻してから続ける**）。どちらも担当に「続きと検証」で振り直す。5s16 まで main に入り push 済み。その後 5s19（H-1 数式の入れ子で検査が外れる＝最優先）→ 5s21〜5s23（5s20 の監査の直し）→ 5s18 → SH-M5-1m（mutants）→ SH-M5-6（MVP 判定・版をアドバイザーと）→ Writer（ROADMAP と docs/writer/STEPS.md、D-096）。注意: `git pull --rebase` が fork-point でマージのコミットを並べ直して衝突し、push が通っていなかったことがあった（2026-12-01 夜）。origin が先に進んでいないなら pull せずに push、進んでいれば `git pull --no-rebase --ff-only` か merge で。
> **次の順（2026-12-01 夕）:** sheets-ui で 4c3（range_formats で行の高さを前と同じに。いま main は広い範囲の文字の大きさだけ変えた空のセルで行が広がらない）と sheets-engine で 5r2b（改ページ・fitToWidth の数・fitToPage を返す）を並べる → 5r2c（ui）→ 4e3（engine→ui、save_copy）→ 1m（mutants、4e3・5r2b/c が入ってから1回。範囲は ROADMAP の 1m の行）→ SH-M5-6（grader が check.sh を回して PROGRESS・CHECKS を直す、版はアドバイザーに確認）。.claude/worktrees/agent-a75bd9001f6b15a87 は git に登録の無い古いフォルダ（消していない）
> **前の次の順（参考）:** 1f2（新しいピボットの保存）→ sheets-engine で 5u2a・5u3b・5u6a・5u4 の engine 側（小さい API。1回の依頼にまとめてよい）→ 5s3 → 5s4 → 4b〜4e、並行して sheets-ui で 5u2b → 5u6b → 5u4 の画面側、ui-engineer で 2c、io-engineer で 5s2f（fuzz）→ grader で 1m（mutants、範囲は ROADMAP の 1m の行。ほかのビルドと並べず単独で。今日 [x] にした保存・読み込みの手順 5s1・5s2・5s5・1d・1e1〜3・1f1・2b は mutants 未実施）→ release 監査 → SH-M5-6。週の枠が 76%（2026-12-01 19:00 JST にリセット）なので、5時間の枠より先に尽きるおそれがある。D-068〜D-076 と ppew-ui の形の変更（backup_name の引数・Status::NoOverwrite・panic hook）はアドバイザーに確認していない。リポジトリ直下の未追跡の pptx はコメントの部品が無く、SL-M8-8 の見本ではない（コミットしない）。

> **いま動いている担当（2026-12-01 夕、締め）:** なし。途中のブランチもなし（全部 main に入った）。週の枠は 2026-12-01 19:00 JST に戻る。締める前のアドバイザーへの相談は、週の枠が残り少ないので省いた。
> **前の締め（2026-11-30 夜）:** なし。途中で止めたもの: SH-M5-4f の sheets-ui 側はブランチ `claude/SH-M5-4f`（worktree `.claude/worktrees/agent-a625cad0b348a7281`、push 済み・未検証。sheet_view.rs の MSG_CALC_BROKEN→ppew_sml::CALC_BROKEN_MSG の置き換えと perf.rs の計測の途中）→ 次のセッションはこのブランチを main から見て、続きを sheets-ui に頼んで check.sh が緑ならマージ。SH-M5-4e の engine 側は手を付ける前に止めた（変更なし、最初から依頼し直す）。

> **この Mac で使ってよいのは 6 コアまで（2026-11-29 るりあ。前は 4）。cargo 1本は 3 並列、ビルドする担当は同時に 2 人まで、mutants の間はほかにビルドしない**（ROADMAP 0章「並列に振るとき」・5章。mutants は `-j 2` と `CARGO_BUILD_JOBS=3 RUST_TEST_THREADS=3 NEXTEST_TEST_THREADS=3`）。

**PPEW Sheets の M4 まで済み（1.5.5。2026-11-29 SH-M4-6・7b）。M3 は 1.5.4（2026-11-29 SH-M3-13、mutants は D-052 でやめ保存・読み込みを変えたときだけに）。SH-M3-0a（`crates/ppew-ui`）・0b（Slides の部品を移した）・0c（Sheets を ppew-ui に置き換え）済み。SH-M3-1（元に戻す 200回、D-043）・SH-M3-2（セルの入力）済み。SH-M3-2b（LineInput にカーソル）・2c（編集中のカーソル・Delete・F6）済み。SH-M3-2d・2e（範囲の Delete が1歩の元に戻す）済み。SH-M3-3（数式の入力: 参照の選択・F4・候補と引数の説明・色分け）済み。SH-M3-3b（関数の一覧 497・日本語の引数名 93）済み。SH-M3-3d（入力時の panic を受け止めて前に戻す）済み。SH-M3-3c（関数の候補を ppew-sml の一覧に）済み。SH-M3-4a（書式の操作・保存は Unsupported）済み。SH-M3-4a2（表示の丸めを Excel と同じに、D-044）済み。SH-M3-4a3（負の符号落ちを直した）済み。SH-M3-4b（書式の道具バーと右パネル）済み。SH-M3-4c（縦の配置・行の自動の高さ・F6 で右パネル）済み。SH-M3-4d（fixed_rows）済み＝SH-M3-4 済み。SH-M3-5a（行・列の挿入削除、D-045）済み。SH-M3-5b（幅・高さ・非表示・シートの追加削除名前変更並べ替え・列行の書式の API）済み。SH-M3-5c-1・5c-2（見出しで列・行全体を選ぶ、右パネルの「行と列」で挿入・削除・非表示・幅・高さ、境目のドラッグ）済み。SH-M3-5c-3（シートタブの追加・削除・名前変更・並べ替え）済み＝SH-M3-5 済み。SH-M3-6a（コピー貼り付けの土台、D-046）済み。SH-M3-6b（⌘C・⌘X・⌘V・値だけ・書式だけ・点線）済み。SH-M3-7a（オートフィルの土台、D-047）済み。SH-M3-7b（つまみのドラッグ・⌘D・⌘R）済み。SH-M3-7c（1セルを上・左へ広げると逆向き）済み＝SH-M3-7 済み。SH-M3-8a（並べ替え・オートフィルターの土台、D-048）済み。SH-M3-8b（並べ替え・フィルターの画面）済み＝SH-M3-8 済み。SH-M3-9a（検索・置換・枠の固定の土台、D-049）済み。SH-M3-9b（⌘F・⌘H の欄、枠の固定の描画と当たり判定）済み＝SH-M3-9 済み。SH-M3-10a（条件付き書式・入力規則の土台、D-050）済み。SH-M3-10b・SH-M3-11（コマンド検索）・SH-M3-12（閲覧モード ⇧⌘R）済み。SH-M4-1d・1e・1f 済み。SH-M4-1（1a〜1h）・3・4 済み。SH-M4-5 済み。SH-M4-3m 済み（missed 49 → 3n）。**SH-M4-2a〜2d 済み。SH-M4-3n 済み（48件をテストで殺し、1件は等価）。SH-M4-2m・2n 済み＝SH-M4-2 済み。SH-M5-3（自動保存）済み。SH-M4-6 の検証でピボットを作る操作が無いと分かり SH-M4-7a・7b を足した（D-060）。7a・7b 済み＝M4 済み（1.5.5）。SH-M5-3n 済み。SH-M5-1a・3e1・1a2・3e2・3d・1b・1a3・1c・4a 済み（4a: 計測と入力の写しの差分、残りは 4b〜4e。1a3・1c: D-066。1b: シートの追加・削除・名前変更・並べ替えの保存。書き直せない式があれば保存を断る）（3d: `bash scripts/bundle-macos.sh sheets` で .app）（3e2: 文字コードの選択欄・置き換えた CSV の上書きを断る・.tsv 登録。1a2: 全シートの広げた行の高さを保存に渡す。保存のたびに書式を読み直すので大きな本の速さは SH-M5-4 で計る）。次は 1a3・1c〜1f・1m、4〜6（5 の ui・security 監査は前倒しで進行中）、SH-M5-3b 済み、3m 進行中、残り 3c・3d。**

2026-11-26 にしたこと（SH-M2-12）:
- mutants を3つに分けて回し直し（ppew-sml 632件・ppew-sheets 662件・main.rs 145件）、印の無い missed を0件にした（テスト約60個）。main.rs の計算は GPUI なしの `crates/ppew-sheets/src/sheet_view.rs` に切り出してテスト、main.rs は配線だけに untested の印（印は関数全体に掛かる。D-042）。
- 見つけた不具合を直した: `ppew-sml/src/guard.rs` が共有数式の空の `<f t="shared" .../>` で数式の中だと思い続け、行の多い普通の .xlsx を FormulaTooComplex で断っていた。
- 最後の確認で、保存（`ppew-sml/src/save.rs` refresh_formula_values）の不具合を2つ直した: (1) `t=""` などの t 属性を外すとタグを壊していた（`<c r="A1"1">`）、値の中の `>` で panic しうる作り。(2) セルの中の XML コメント・CDATA の `</v>` で誤って書き換えていた。コメント・CDATA を含むセルは書き換えずに飛ばす（そのセルの計算結果は古いまま保存される＝既知の制限）。
- mutants を速くした: `.cargo/mutants.toml`（mutants 用 profile・nextest・cap_lints・`crates/*/src/bin/**` 除外）、`[profile.mutants]`（Cargo.toml）。cargo-nextest は Homebrew で入れた（0.9.152）。出力は `target/mut/`（scratchpad は消えるので使わない）。
- CHECKS.md に Sheets の AC-001〜035 を足した（合格（自動）1・一部合格 2・見本待ち 7・手動確認待ち 1・未着手 24）。

### 2026-11-22 のセッション締めの時点で動いていた担当（報告を受けずに終わった）
次のセッションは、まず下のブランチが push 済みかを `git fetch origin && git branch -r | grep worktree-agent` で見る。push 済みで main に入っていなければ中身を確かめてマージする。無ければ同じ依頼を出し直す。
- （全員着地済み）grader の M7-T05 は main 3d1acd7（check.sh 458/458、Windows の cargo check 合格、mutants は途中で止めた → 次のセッションで M7 の範囲の mutants を回し直し、missed を担当へ → 1.3.0）。M8-T02a・T03a/b もマージ済み。
- マージ済みの `origin/worktree-agent-*` はプロキシの都合で消せない（GitHub の画面で消してもらう）。

### 待っていること
- **コメントの位置（2026-12-09）:** PowerPoint の実物は `p188:pos` を持たず、単位は不明のまま。書いた .pptx を PowerPoint で開いて修復の案内が出ないか（空の cmLst を残す場合も）は手動確認待ち。
- **PDF の見本（2026-12-08、待たずに自作の見本で仮の判定）:** `~/forma-fixtures/pdf/` に、PDF 10個（文字・スキャン・フォーム付き・署名付きを含む）、100pages.pdf、日本語のスキャン PDF 3個、POC-003 の見本5個。Windows の文字認識は CI で動作を確認済み。日本語の精度は言語パックのある実機で要確認。
- **見本はそろった（2026-12-03、Mac の Excel・PowerPoint で保存、中身は架空）。置き場所は `~/forma-fixtures/`（`PPEW_FIXTURES=~/forma-fixtures`。作者欄に本名が入るのでリポジトリに入れない）。**
  - Slides（直下）: .pptx 10個（01_basic〜10_mixed）、50枚・約40MB の 50slides_large.pptx、コメント入りの comments_powerpoint.pptx（新しい形式・返信・解決済み・図形に付けたもの。作者は1人）。roundtrip は見本ありで 54 件すべて合格。
  - Sheets（`sheets/`）: Excel で保存した .xlsx 10個（01_sales〜10_inventory）・ピボット入り 11_pivot.xlsx・5000rows.xlsx、.xlsm 2個、.xls 3個、CSV 2個（UTF-8 BOM と Shift_JIS、=+-@ で始まる値入り）、TSV 1個（Shift_JIS）。calc_match は数式 25,305 のうち不一致 42（すべて 02_budget の日本語の名前、D-100）。
- 見本を使ってまだしていないこと（作業として残る）: コメントの見本を展開して p:ext の uri・pos の単位・作者の userId/providerId・部品名を docs/vendor/ooxml-comments/API-NOTES.md の6章に書く（資料の文字列は書かない）→ M8-T02c（書く、D-025）。名前の探す手間の予算（SmlLimits::max_name_work、D-097）・5000 行の再計算の速さ（AC-009）を実物で測り直す。POC-001・Sheets の見本待ちの AC を実物で判定し直す。
- **るりあの手作業で残るのは2つだけ:** (1) コメントの作者2人（別のアカウント名で PowerPoint を開き、comments_powerpoint.pptx にコメントか返信を1つ足して保存）、(2) Google スプレッドシートの書き出し .xlsx（`~/forma-fixtures/sheets/` に置く）。

| タスク | 状態 | メモ |
|---|---|---|
| M3-T01 編集操作と元に戻す | 完了 | `ppew_core::edit`（History・200回・Change の記録） |
| M3-T02 選択・移動・整列 | 完了（自動部分） | `ppew-slides/src/selection_transform.rs` |
| M3-T03 文字の編集と書式 | 完了（自動部分） | 土台 `layout::layout_text_box`・`edit/text_edit.rs`、画面 `text_editing.rs`・`viewer/text.rs`。IME は手動待ち |
| M3-T04 右パネル | 完了（自動部分） | 表・グラフのデータ表・レイアウトから追加・`Op::SetChartXValue` の追加 |
| M3-T05 コマンド検索 | 完了（自動部分） | |
| M3-T06 表の編集 | 土台完了 | `edit/table_edit.rs`・`layout::table_cell_at`。画面は T04、保存は M4-T01 |
| M3-T07 グラフの編集 | 土台完了 | `ppew_ooxml::chart_part_changes`・`set_chart_x_value`。画面は T04 |
| M3-T08 スライド操作 | 完了（自動部分） | レイアウトから追加は T04 でつなぐ。複製の保存方針 D-013 |
| M3-T09 閲覧モード | 完了（自動部分） | |

資料モデルに足したもの（M3）: `Presentation.layouts`・`Slide.layout`、表の `source`/`column_sources`、セルの余白・罫線、`hyperlink`。

## 前回のセッション（2026-11-21 午後）でやったこと

- 0.3.0 → 0.4.0（M3 のミュータント見逃しの対応）→ M4-T01〜T05 → MVP 前の監査（release / security / ui-reviewer）と指摘の修正 → fuzz → **1.0.0**。各機能を短命ブランチで作り main にマージ。
- 決めたこと: D-014（右クリックメニュー・挿入ボタンは MVP の後）、D-015（保存は base との比較）、D-016（消えた時の文言）、D-017（LICENSE・fuzz・1.0.0 の方針）、D-018（保存の安全性の公開 API）。
- リードは司令塔に徹し、作業は `.claude/agents/` の担当に回す（CLAUDE.md 8章）。並列にするときは `isolation: worktree` で別ブランチにし、終わったら worktree とブランチを消す。`.claude/worktrees/` は `.git/info/exclude` で除外（コンテナごとに入れ直す）。

## 仮決めしたこと（自走。るりあが後でまとめて見る。D-026）

自走中に 🛑 の既定の答えで決めたものを1行ずつ足す: 日付・手順 ID・決めたこと・D 番号・覆すときに直す場所。

- 2026-12-09 SL-M8-9・10: 新しい作者は同名の既存の作者を使い回す／コメントを全部消しても空の cmLst の部品は残す／deMkLst は a16:creationId のある p:sp だけ／読めなかった・形の違うコメント部品を変える保存は断る（D-121）。覆すとき: ppew-ooxml の save_pml/comments.rs。
- 2026-12-09 PD-M1-1n: PDF は hayro だけで開き、lopdf は保存・編集のときだけ（D-120）。覆すとき: ppew-pdfcore の load。
- 2026-12-09 PD-M1-1g: 監査の「高」は下見と描画前の検査で塞ぎ、別プロセスは後で（D-119）。覆すとき: 同上。
- 2026-12-09 PD-M1-2a: PDF は hayro でタイルを画像にして描く（D-117）。覆すとき: ppew-pdfcore の描画と ppew-pdf の page_view。
- 2026-12-09 SL-M8-7b: pos の無いコメントの印は図形かスライドの右上（D-118。SL-M8 はコメントの見本が届いたので G-01 により再開）。覆すとき: ppew-slides の comments_panel。
- 2026-12-08 PD-M1-1e: PDF の fuzz は crates/ppew-core/fuzz（D-116）。覆すとき: crates/ppew-core/fuzz。
- 2026-12-08 PD-M1-1b: hayro の展開の穴は受け入れて下見と guard で守る、別プロセスは条件つきの控え（D-115）。覆すとき: crates/ppew-pdfcore の load。
- 2026-12-08 PD-M1-1a: PDF の読み込みの上限（入力128MiB ほか、D-114）。覆すとき: crates/ppew-pdfcore の load/limits。
- 2026-12-08 PD-M0-1: PDF に着手、版は小さい番号・テストは各 crate（D-111）。覆すとき: DECISIONS D-111。
- 2026-12-08 PD-M0-4a: PDF は hayro（版固定・外側の上限）と lopdf（D-112）。覆すとき: crates/ppew-pdfcore。
- 2026-12-08 PD-M0-4e: PDF の OCR・画像・キーチェーン・署名の依存（D-113）。覆すとき: crates/ppew-ocr・ppew-pdfcore の Cargo.toml。
- 2026-12-08 SH-M5-6: Sheets は 1.6.2、MVP 判定（1.7.0）は ⏸ SH-M5-7（D-106）。覆すとき: ROADMAP SH-M5-7。
- 2026-12-08 WR-M0-1b: Writer のページ割りは ppew-wml（D-107）。覆すとき: crates/ppew-wml。
- 2026-12-08 WR-M0-1c: .docx の読みは ppew-wml、保存は ppew-ooxml の今の公開 API（D-108）。覆すとき: crates/ppew-wml。

- 2026-12-02 SH-M5-5s25: シート名は 255 バイトまでに戻す、名前の探す手間の予算は 20 億（最悪約 38 秒。2 億は普通の本を断るので捨てた。アドバイザーに確認、D-097 の直し）。実物の見本が届いたら測り直す。覆すとき: crates/ppew-sml/src/guard.rs。
- 2026-12-02 SH-M5-5s18: SmartArt の drawing が読めない・予算切れは警告 BrokenDiagram を足して開く（公開 API に足すだけ、D-098）。覆すとき: crates/ppew-ooxml/src/pml/mod.rs。
- 2026-12-02 SH-M5-5s21: Slides の XML の予算を読み込み全体・保存全体で1つ、ChartRef の Arc 化（公開 API）は見送り（D-094 の直し）。覆すとき: crates/ppew-ooxml/src/xml.rs。
- 2026-12-02 SH-M5-5s19: シート名・名前・Target の長さの断りをやめ量の予算に（D-097 の直し。シート名は 5s25 で 255 バイトに戻す予定）。覆すとき: crates/ppew-sml/src/guard.rs。

- 2026-12-01 SH-M5-5s6: PDF は 1万ページ・100万セルで断る、非表示の行列の書式は印刷しない（D-091）。覆すとき: crates/ppew-sheets/src/pdf_export.rs。
- 2026-12-01 SH-M5-4e3: 保存の写し save_copy の費用（最悪 約70ms）を受け入れ、保存は裏のスレッドで（D-090、アドバイザーに確認）。覆すとき: crates/ppew-sml/src/lib.rs。
- 2026-12-01 SH-M5-5r2b: 改ページは手動だけ・上限 1,026、fitToPage を足す（D-089）。覆すとき: crates/ppew-sml/src/print.rs。
- 2026-12-01 SH-M5-4c2: 広い範囲（65,536 セル以上）の書式は長方形で持つ、届かない操作はセルにしてから当てる（D-088）。覆すとき: crates/ppew-sml/src/edit/wide.rs。
- 2026-12-01 SH-M5-5r3: AC-010 の「更新」（外部ブックを読む）は MVP の後へ。保存済みの値・他を読まないは合格（D-086、アドバイザーに確認）。覆すとき: ROADMAP SH-M5-5r3・CHECKS AC-010。
- 2026-12-01 SH-M5-5r5: .xls・.csv の失われる物の警告は開いたときに1回（D-087）。覆すとき: crates/ppew-sheets/src/csv_open.rs。

- 2026-11-30 SH-M5-4d: 挿入削除の元に戻すの控えは to_bytes、落ちた本の文言は CALC_BROKEN_MSG（D-085）。覆すとき: crates/ppew-sml/src/edit.rs。
- 2026-11-30 SH-M5-5s4b: 深い再帰の操作を呼ぶたびに on_calc_stack で包む、落ちたら編集と保存を断る（D-084）。覆すとき: crates/ppew-sheets/src/sheet_view.rs。
- 2026-11-30 SH-M5-5s4: 数式の演算子は 1,024 まで（超えたらファイルごと断る）、64MB のスタックの入口 on_calc_stack、検索は非表示のシートを飛ばす（D-083）。覆すとき: crates/ppew-sml/src/guard.rs。
- 2026-11-30 SH-M5-5s3: ピボットの写した文字は max_cells×16 バイトまで、巨大な location は飛ばす（D-081）。覆すとき: crates/ppew-sml/src/pivot/mod.rs。
- 2026-11-30 SH-M5-5u6b: 全部非表示なら全部見せる、見える1枚は削除を断る（D-082）。覆すとき: crates/ppew-sheets/src/sheet_tabs.rs。
- 2026-11-30 SH-M5-5u2b: 新しい表は file なし「無題」、保存まで自動保存なし、編集ありなら閉じる前に聞く・開くは断る（D-080）。覆すとき: crates/ppew-sheets/src/save_view.rs。
- 2026-11-30 SH-M5-5u3c: 保存の式は IronCalc の to_excel_string（_xlfn.）、CEILING の _xlfn. は外す、知らない関数の 1x1 動的配列は普通の式（D-079）。覆すとき: crates/ppew-sml/src/fn_case.rs。
- 2026-11-30 SH-M5-5u3b: 未対応の関数は大文字に戻し AGGREGATE だけ _xlfn.、入力した未対応の関数は FrozenKind::Typed の印（D-078）。覆すとき: crates/ppew-sml/src/fn_case.rs。
- 2026-11-30 SH-M5-1f2: 新しいピボットは保存で部品を足す、元シート名の変更はキャッシュの sheet を追う、ピボットのある本の行列挿入削除は断るまま（D-077）。覆すとき: crates/ppew-sml/src/pivot/write.rs。
- 2026-11-30 SH-M5-1f1: 変えたピボットは表とキャッシュだけ書き直し、rowItems・colItems を外して refreshOnLoad で Excel に作り直させる（D-076）。覆すとき: crates/ppew-sml/src/pivot/write.rs。
- 2026-11-30 SH-M5-2b: Slides の外での変更の選択肢を Sheets の3つに揃え、slides/SPEC.md の AC-020 の文言を直した（D-075）。覆すとき: crates/ppew-slides/src/external.rs。
- 2026-11-30 SH-M5-1e3: 条件付き書式は変えたシートだけ書き直し、同じ規則は元の XML、x14 を変えたら断る、新しいデータバーは 2007 の形（D-074）。覆すとき: crates/ppew-sml/src/cond_save.rs。
- 2026-11-30 SH-M5-5u8b: ⌘O・読み直す前に書いていない編集を聞く（読み直すは同じ場所へ書かず必ず聞く）、文言は仮（D-073）。覆すとき: crates/ppew-sheets/src/autosave.rs。
- 2026-11-30 SH-M5-1e2: 入力規則は変えたシートだけ書き直し、変えていない・読めない規則は元の XML のまま、x14 の規則を変えたら断る（D-072）。覆すとき: crates/ppew-sml/src/view_save.rs。
- 2026-11-30 SH-M5-5u8: 閉じるときは書いてから閉じる、書けない本は「別名で保存 / 保存せずに閉じる / やめる」を聞く（文言は仮）（D-071）。覆すとき: crates/ppew-sheets/src/autosave.rs。
- 2026-11-30 SH-M5-5u7: 道具バーから表示形式と値・書式の貼り付けのボタンを外した（幅 1280 に収める。コマンド検索からは使える）（D-070）。覆すとき: crates/ppew-sheets/src/ui_layout.rs。
- 2026-11-30 SH-M5-1e1: 枠の固定・フィルター・並べ替えの保存の決め（sortState は残す、_FilterDatabase は触らない、sheetView 2つ以上は断る）（D-069）。覆すとき: crates/ppew-sml/src/view_save.rs。
- 2026-11-30 SH-M5-1d: 書式の保存は元の xf を写して足すだけ、元の番号はそのまま使う（D-068）。覆すとき: crates/ppew-sml/src/style_save.rs。
- 2026-11-30 SH-M5-2: 共通化は ppew-ui の files のまま済み（ppew-core へ移さない）、Slides の外での変更の選択肢を SH-M5-2b で Sheets に揃える（D-067、アドバイザーに確認）。覆すとき: crates/ppew-ui/src/files.rs。

- 2026-11-29 SH-M4-1: グラフの表示のため ppew-ooxml に read_chart_part・SeriesRefs、ppew-core に ChartKind::Area と描画の公開の入口を足す（D-051、アドバイザーに確認）。覆すとき: ppew-ooxml/src/chart.rs・ppew-core/src/chart/。
- 2026-11-29 SH-M4-1g: Slides の canvas を ppew-ui に移して Sheets と共用、ppew-ui が ppew-core に path 依存（D-053、アドバイザーに確認）。覆すとき: crates/ppew-ui/Cargo.toml。
- 2026-11-29 SH-M4-3: 上限超え・壊れたピボットは飛ばして警告、上限は SmlLimits の既存の欄、フィルターの item は並びの位置（D-054）。
- 2026-11-29 SH-M4-4: compact 属性なし＝コンパクト形式、見出しは日本語版 Excel の文言、更新は見出しの名前で対応、行列の挿入削除の後の更新は断る（D-055）。
- 2026-11-29 SH-M4-5: Σ値は動かせない・値の名前は「合計 / 列名」・数値なら合計それ以外は個数・値の箱からは移す・フィルターは1項目か(すべて)（D-056）。
- 2026-11-29 SH-M5-3: 自動保存の共用部品を ppew-ui の files に、外での変更の選択肢は Sheets の3つ（Slides と食い違い、後で揃える）、.xls は上書きしない（D-059）。
- 2026-11-29 SH-M4-6: ピボットの作成を SH-M4-7a・7b として M4 に足し、版上げはその後。ピボットの保存は SH-M5-1 に（D-060）。
- 2026-11-29 SH-M5-3b: 元の zip の無い .xlsx は IronCalc の書き出しで、PPEW だけの中身があれば断る（D-061）。
- 2026-11-29 SH-M4-7a: ピボットの作成の形・名前・置き場所（D-062）。
- 2026-11-29 SH-M5-3c: CSV の開き方・上書き・切れた CSV は上書きを断る（D-063）。
- 2026-11-29 SH-M5-1a: 幅・高さ・非表示の保存の書き方、自動の高さは customHeight なし（D-064）。
- 2026-11-29 SH-M5-3e: 置き換えて読んだ CSV の上書きは断る、UTF-16 は入れない（D-065）。
- 2026-11-29 SH-M5-1b: 古いシート名の式を書き直せない（CDATA・コメント入りなど）ときは保存を断る（黙って残すと #REF!）。
- 2026-11-29 SH-M5-3e2: 文字コードの欄の初期値は EUC-JP（UTF-8・Shift_JIS は判定で既に試した）、区切りの選択とプレビューは入れない（SPEC 5章は文字コードだけ）。
- 2026-11-29 SH-M4-2b: 新しいグラフは範囲の右に1列あけ 8列×15行（TwoCell）、道具バーの「グラフ」は棒、Backspace もグラフを消す、押された状態の種類は押しても当てない（横棒・積み上げの書式を守る）。
- 2026-11-29 SH-M4-2a: グラフの編集のデータ範囲の形・軸のタイトルの決め方ほか（D-057）。SH-M4-2c: ppew-ooxml に部品の追加・削除ができる保存の入口を公開（D-058）。
- 2026-11-29 SH-M3-10a: 条件付き書式は IronCalc の API、入力規則は PPEW が XML から読み写しで判定（D-050）。覆すとき: ppew-sml/src/edit/cond.rs・validation.rs。
- 2026-11-29 SH-M3-9a: ワイルドカードは自前、置換は入力し直しと同じ、SetInputsInBook を足した（D-049）。覆すとき: ppew-sml/src/edit/find.rs。
- 2026-11-29 SH-M3-8a: 並べ替え・フィルターは ppew-sml に自前、フィルターの状態は PPEW 側（D-048）。覆すとき: ppew-sml/src/edit/sort_filter.rs。
- 2026-11-29 SH-M3-7a: オートフィルは IronCalc の auto_fill を使わず自前（D-047）。覆すとき: ppew-sml/src/edit/autofill.rs。
- 2026-11-29 SH-M3-6a: 他のアプリから貼るタブ区切りの文字はセルの入力と同じ（= で数式）。参照のずらしは ppew-sml で数式の木を書き直す（D-046）。覆すとき: ppew-sml/src/edit/clipboard.rs。
- 2026-11-27 SH-M3-5a: 行・列の挿入削除の元に戻すはブック全体の控え、参照の縮め・名前の移動・定数の置き直しは ppew-sml で（D-045）。覆すとき: ppew-sml/src/edit.rs。
- 2026-11-27 SH-M3-4a2: 数値の表示の丸めは ppew-sml で先に丸めて Excel と同じに。TEXT 関数の偶数丸めは既知の差（D-044、アドバイザーに確認）。覆すとき: ppew-sml/src/round.rs。
- 2026-11-27 SH-M3-1: Sheets の元に戻すは IronCalc の UserModel を使わず自前の履歴（D-043）。保存の original は開いた時のバイト列を渡し続けること（画面の配線で）。覆すとき: ppew-sml/src/edit.rs。

- 2026-11-29 SH-M5-1a3・1c: 列の幅の単位・行列の挿入削除の保存（D-066）。覆すとき: crates/ppew-sml/src/layout_save.rs。
- 2026-11-23 SH-M2-7: IronCalc は fork しない、足りない関数は実物の見本待ち（D-040）。覆すとき: DECISIONS D-040。
- 2026-11-23 SH-M1-7: Sheets の PoC は仮の合格（1.5.2）、実物の見本で判定し直す（D-039、アドバイザーに確認）。覆すとき: ROADMAP SH-M1-2。
- 2026-11-23 SH-M0-4: 依存は ironcalc 0.9.1・csv・encoding_rs（D-038）。覆すとき: crates/ppew-sml/Cargo.toml。
- 2026-11-23 SH-M0-1: Sheets に着手、Sheets の節目は小さい番号（1.5.x）、MVP で真ん中を上げる（D-037）。覆すとき: DECISIONS D-037。
- 2026-11-23 SL-M10-14: Slides は 1.5.0 で M10 まで、2.0.0 は M8 の保存の後（D-036）。
- 2026-11-23 SL-M10-2: Picture.media を足す（公開 API、D-034）。
- 2026-11-23 SL-M9-10b: TransitionKind に出典で確かめた種類を足す、p14・p15 は Other（D-031）。
- 2026-11-26 SH-M2-12: mutants の印は関数全体に掛かる（impl 全体には掛けない）。関数全体の untested でも計算は切り出してテスト（D-042、アドバイザーに確認）。覆すとき: docs/MUTANTS.md「grader の手順」2。
- 2026-11-26 SH-M2-12: 1.5.3（Sheets M2）。未完: 手動の改ページと「高さを N ページに」、実物の見本での判定（アドバイザーに確認）。
- 2026-11-23 SL-M10-13: M10 は 2.0.0 でなく 1.5.0（D-035。AC-041・043 のコメント保存が見本待ちで未達）。Windows は動画・音声を再生しない（D-033）。覆すとき: D-035。
- 2026-11-23 SL-M9-15: 1.4.0（D-032）。Spin は未描画・モーションパスの単位は仮定・M8 の保存は見本待ち。覆すとき: D-032。
- 2026-11-23 SL-M7-2・3: mutants の equivalent を2件とも取り下げてテストで殺した（D-027、アドバイザーに確認）。覆すとき: 該当テストと docs/MUTANTS.md。
- 2026-11-23 SL-M9-11: スライドショーで強調の回転（Spin）はまだ描かない（paint_layer が回転できない。値は計算済み・テスト済み。shortcut 印）。切り替えの形状系（Circle・Diamond・Checker など）は近似。PowerPoint との比較は手動確認待ち。
- 2026-11-23 SL-M9-2: 公開 API を足した（D-030）。EffectKind は動作の要素から決める。属性が未確認の切り替えの種類は io が確かめてから足す。
- 2026-11-23 SL-M9-1: G-02 の出典を ooxmlsdk から Microsoft Learn の公開ページに替えた（D-029。ooxmlsdk のソースが Mac に無い）。verb・cmd は実行しない。
- 2026-11-23 SL-M8-8: G-01=A（D-028）。M8 の書く部分（SL-M8-9〜13）は見本待ちで ⏸、M9 へ。M9 が 1.4.0 になる（PLAN は 1.5.0）。`p:pos` の単位が分かったら直すのは ppew-ooxml の読み込みだけ（ui の marker_emu は触らない）。

## るりあに確認すること（未決）
- 書記素の境目は ppew-ui/line_input.rs で近似（結合文字・濁点・肌の色・ZWJ・国旗）。本格的にするなら unicode-segmentation（Cargo.lock に既にある 1.13.3）を ppew-ui の依存に足す（依存の追加なので未実施。shortcut 印あり）。
- `target/` が大きい（2026-11-26 に 32GB → 21GB に掃除）。`Cargo.toml` の `[profile.dev] debug = "line-tables-only"` でさらに減らすか（未回答。入れるとデバッガで変数が見えにくくなる）。
- mutants を夜だけ全コアで回すか（2026-11-29: 常に 6 コアまでと決まった）。
- AC-009 の再計算の速さ: テスト recalc_cost_is_small は 200ms・10列の見本で、SPEC の「5,000行で100ms」はまだ測っていない（実物の見本で SH-M5-4 で測る）。

- 台帳がまだ旧形式（README の表だけで `projects/ppew/project.toml` が無い）。version-registry スキルの手順では勝手に変換しない。移行するか。
- 使い終わったリモートブランチを消せない（エージェントのプロキシが削除を 403 で断る）。`claude/upbeat-johnson-30v54k`・`claude/sharp-thompson-p6di3a`・`claude/mutants-missed`・`claude/m4-*`・`claude/mvp-*`・`claude/v1.0.0` などは GitHub の画面から消してもらう。
- 画像の切り抜きの段階の食い違い（PLAN:124 は M2、SPEC:53 は第4段階）。
- 新しく足した文字のフォント: いまは実際の名前（例 ＭＳ Ｐゴシック）で保存し、テーマを替えても追従しない。テーマ参照（+mn-lt）のまま持つには ppew-core / ppew-ooxml の公開 API の変更が要る。

## 次にやること

**`docs/ROADMAP.md` の 1章のチェックリストで、まだ `[ ]` の最初の手順。**（いまは SH-M5-1f2・2c。次は engine のまとめ 5u2a・5u3b・5u6a・5u4）
これからの手順は ROADMAP にだけ書く。下の「終わったことの記録」には足さない。

## 終わったことの記録（これからの手順は docs/ROADMAP.md）

### M3（編集）→ 0.4.0
- [x] T01 編集操作と元に戻す（edit::History）
- [x] T02 選択・移動・サイズ変更・整列（画面）
- [x] T03 文字の編集と書式（土台 → 画面・IME）
- [x] T06 表の編集の土台（edit/table_edit.rs・table_cell_at）
- [x] T07 グラフの編集の土台（chart_part_changes・set_chart_x_value）
- [x] T08 スライド操作（追加・複製・削除・並べ替え）
- [x] 資料モデル: layouts / Slide.layout / 表の source / セルの余白・罫線（D-013 採用）
- [x] T04 右パネル
  - [x] 図形・文字・スライドの中身
  - [x] 表の編集をつなぐ（行列・結合・幅・高さ・塗り）
  - [x] グラフのデータ表（値の変更・Op::SetChartXValue を追加・断るときの文言）
  - [x] レイアウトを選んで追加（new_slide_from_layout_op）に T08 の「追加」を置き換え
- [x] T05 コマンド検索（⌘K）
- [x] T09 閲覧モード（入力を止める、AC-032）
- [x] 追加の操作: `Op::SetSlideBackground`・`Op::SetSlideLayout`（＋ `Op::ReplaceSlide`・`Change::Slide` をリードが事後承認）
- [x] `Shape.placeholder`（種類と idx）を足し、レイアウト変更で読み込んだスライドの中身も移す（保存は M4-T01 の ShapeList 対応待ち）
- [x] cargo mutants（M3、938件: caught 767 / missed 113 / unviable 54 / timeout 4。ppew-slides は除外）
- [x] missed 113 を潰す（印の無い missed 0。render caught 259/missed 5 印付き、io caught 596/missed 12 印付き。check.sh 318/318）
- [x] 残り（PLAN に無い／SPEC 5章）の右クリックメニュー・挿入ボタンは M4 の後に回す（D-014）
- [x] grader: M3 の検証（299/299 合格。AC-008・010 は M4-T01 待ち、AC-029 は M4-T05 待ち）
- [x] 規約チェックをテストのコードから外す（WARN 49 → 0）
- [x] cargo mutants（M3 で変えた edit/・layout・chart。ppew-slides は除外のまま）→ missed を担当へ
- [x] 0.4.0（VERSION・Cargo.toml・台帳・HANDOFF）

### M4（保存と仕上げ）→ 1.0.0（Slides MVP）
- [x] T01 編集した内容の保存（D-015: base との比較で保存。未対応は SaveError::Unsupported: 新しいグラフ・写し元の無い SmartArt・ハイパーリンク変更・custGeom 変更・Strict 形式・.ppt からの .pptx 書き出し）（Change → 変えた部品だけ書き換え。文字・書式・図形・表・グラフ・新しいスライドと複製（D-013）。slide_ops_roundtrip / table_edit_roundtrip）
- [x] T02 自動保存と控え（autosave.rs・viewer/save.rs。.ppt は save_presentation_new で .pptx 書き出し→開き直し。残り: 閉じるときの保存なし、強制終了時の一時ファイル掃除なし、base の写しの重さは T05 で計測）
- [x] T03 外での変更の検知（external.rs。std で1秒ごとに時刻と大きさ。消えた時の文言はるりあ確認待ち: 「このファイルが見つかりません（移動または削除されました）。自分の編集を別名で保存してください」）
- [x] T04 既定アプリ登録とビルド（bundle/macos/Info.plist・scripts/bundle-macos.sh・bundle/windows/register.reg・README。署名・登録・ダブルクリック確認はるりあ。アイコン未作成、macOS ビルド未確認）
- [x] T05 速さとメモリの仕上げ（bench-input・画像の準備の使い回し・scripts/make_big_deck.py。Linux 参考値: 46MB 50枚で開く 92.7ms、入力95% <1ms、常駐 166MB。発表画面は画像の写しがもう1組（M1 で測って判断））
- [x] 保存の安全性の修正（security 監査 中1〜4・低5・低7、D-018）
- [x] MVP 前の UI 修正（無効の挿入ボタン・共通ボタン viewer/button.rs とキー操作・パスワード付きの文言・開けない時に資料を残す・コントラスト・保存失敗の表示・読み取り専用・空の資料・控え 0700。check.sh 378/378）
- [x] ppew-slides の external.rs を save_presentation_with に配線（rename 直前の再確認、check.sh 380/380）
- [x] T06 MVP の判定（release-auditor・security-auditor・ui-reviewer → 指摘を修正、POWERPOINT_PARITY.md、fuzz）→ 1.0.0

### その後
- [x] PLAN に M5（D-014）を足す（完了で 1.1.0）
- [x] M5-T01 右クリックメニュー・M5-T02 挿入の文字・図形・表（ui、main にマージ 80344ff）
- [x] M5-T02 画像（下の「画面: 画像・グラフの挿入を有効化」で済み）
- [x] M5-T03 保存側（新しいグラフ6種・新しい画像の部品・insert_roundtrip・new_chart_roundtrip、main 72e8195。check.sh 383）
- [x] 画面: 画像・グラフの挿入を有効化、見本の値のグラフ（insert.rs の sample_chart、円は系列1つ）、新しい文字にレイアウト本文のフォント名、2度押しで閉じる（main c07a37a、check.sh 391）
- [x] grader: M5 の検証（check.sh 391/391、外部ツール確認あり、a57aa29）
- [x] mutants の missed を潰す（io 30・ui 24、印なし）
- [x] 1.1.0（VERSION・Cargo.toml・台帳・HANDOFF。check.sh 402/402）
- 手動確認をまとめて行うのは、るりあの「また今度」（下の「手動確認待ち」）

### 第2段階 → 2.0.0（D-019: 7項目まとめて）
- [x] SPEC に AC-033〜046、PLAN に M6〜M10（1.2.0〜2.0.0）、TBD-004〜010（main 51edd62）
- [x] るりあ: TBD-004〜010 は全部推奨どおり（D-020。動画は OS の再生部品、発表者ツールは2ウィンドウ）。M6 の公開 API 追加も承認
- [x] M6-T01 土台（main 61fea5e: ppew_core::search の find/replace_op/replace_all_ops・Op::SetTransition・DisplayItem::Highlight。閲覧モードも共通の find）＋ CHECKS.md に AC-033〜046
  - 既知: グラフのラベルは探すが置換しない（editable=false。ラベルを書き換える Op が無い）
- [x] M6-T02 render（layout::highlight_hits、main ce606e7）
- [x] M6-T04・T05 io（置換は既存の save_pml で済み・テスト追加、切り替えは save_pml/transition.rs。実物見本の2件は PPEW_FIXTURES 無しで未実行）
- [x] M6-T06・T03 ui（inspector の切り替え欄、find_replace.rs・viewer/find.rs。main d4d439e）。未計測: 検索欄を開いたままの入力反映（編集ごとに全体を探し直す）
- [x] M6-T07 grader（check.sh 428/428、mutants --in-diff: core 68/4、ooxml 30/7、slides 78/11 caught/missed。a6d6ea8）
- [x] missed 22 を潰した（印1件: search/mod.rs:208 equivalent）
- [x] 1.2.0（VERSION・Cargo.toml・台帳・HANDOFF。check.sh 435/435）
- M7 ノート・発表者ツール → 1.3.0（D-021 で API 承認。残りは ROADMAP の SL-M7-*）
  - [x] T01 土台（main 1272de3: Slide.notes・Op::SetNotes・Change::Notes・TextTarget::notes。search がノートの当たりを返す）
  - [x] T02 io（main 7559224: pml でノートを読む、save_pml/notes.rs、見本 notes.pptx。None は関係ごと外す）
    - 残り: 壊れたノートの知らせが出せない（読み込み時の警告を返す公開 API が要る → るりあに確認）。最小ノートマスターの縮小図が 16:9 固定（4:3 でずれる、shortcut 印）
  - [x] T03・T04 ui（main e5cb3e5: notes_pane.rs・viewer/notes.rs・slideshow/presenter.rs・clock.rs。発表者ツールは A（2ウィンドウ、根拠は docs/vendor/gpui/API-NOTES.md 末尾）、2画面が無ければ B）
    - 残り: ノート欄の高さ固定 120px、clock.rs は unsafe で OS の時刻関数、Windows ビルド未確認
  - [x] io 仕上げ（main 8e1254b: 新しいノートはマスターと同じ値の書式を書かない、最小マスターの縦横比）
    - 残り: ui が 12pt・黒を渡すので本文が 12pt でない資料では継承にならない（RunProps の「指定なし」か継承値を返す公開 API が要る → るりあに確認）
  - [x] T05 grader（main 3d1acd7: check.sh 458/458、Windows の cargo check 合格。mutants は途中まで）
- [x] D-022a io（main c0b2457: Presentation.notes_default: TextBody・warnings: Vec<LoadWarning>（BrokenNotes・ExternalNotes、non_exhaustive）・default_notes_body()）
- [x] D-022b ui（main 1011b9f: notes_pane::new_notes、open::warnings_message）
- M8 コメント → 1.4.0（るりあ「M8 まで進めて」、D-023。残りは ROADMAP の SL-M8-*）
  - [x] T00a 出典: docs/vendor/ooxml-comments/（ooxmlsdk 0.15.0 の生成スキーマ、main 8293ed2）。新旧の扱いは D-024
  - [x] T00b 調査（main 1f76f2d）: POI・LO・python-pptx・pptxgenjs でも p:ext の uri・pos の単位・userId/providerId・新旧の併記は不明
  - [x] T01 土台（main bd5837d: Comment・CommentReply・CommentAuthor、Op 5種、Change::Comments、EditError::CommentLocked。Effect::of はリードが合わせ込み）
  - 新旧の両方を読む（D-025）
  - [x] T02a io（pml で p188 を読む、BrokenComments、見本 comments.pptx）。残り: BrokenComments の文言（ui）、外を指すコメントの警告は出していない
  - [x] T03a+b ui（ui/settings.rs の author_name、comments_panel.rs・viewer/comments.rs。閲覧モードは幅1280以上かつコメントありで右に一覧）

## 手動確認待ち（るりあが後でまとめて行う）

- **Sheets（SH-M*）の手動確認待ちは docs/PROGRESS.md に移した（2026-12-01）。これからは PROGRESS にだけ書く。**
- Mac と Windows で `cargo run -p ppew-slides` の空ウィンドウ（M0）
- POC-001 の PowerPoint との見た目の比較、Mac での開く速さ（M1-T04 以降）
- POC-002 / 003 の PowerPoint で開いての確認（M1-T05・T06 以降）
- M4-T01 の保存結果を PowerPoint で開いて修復ダイアログが出ないか（`PPEW_DUMP_TMP=<フォルダ>` で書き出せる）、`~/ppew-fixtures` の実物10個での往復
- M4-T02: 編集して2秒後の保存と表示、⌘S、控えフォルダの中身、.ppt → .pptx 別名保存と開き直し（AC-004 の画面。文言は D-012）、読み取り専用の場所での文言
- M4-T03: 別アプリで保存した時の通知バー（Mac / Windows で3秒以内）、読み直す・別名保存のボタン、削除・名前変更の表示
- MVP 前の UI 修正: Tab の順番と枠、Enter/Space、ホバーの説明、無効の見た目、Esc で通知が閉じるか、マウスで押しても IME が切れないか、Windows の読み取り専用判定
- M4-T04: Mac で bundle-macos.sh → codesign → /Applications → .pptx/.ppt のダブルクリック、Windows で register.reg → ダブルクリック（README の手順。macOS でビルドが通るかも）
- M4-T05: M1 / Windows で bench-open（5回中央値）・bench-input、Instruments / PresentMon で入力→フレーム 95% 16ms、アクティビティモニタで全50枚表示・発表1周の最大メモリ 500MB 以下（`python3 scripts/make_big_deck.py ~/big50.pptx` と実物の見本で）
- ppew-sml の時間の上限つきテスト（format_edit・special の recalc_cost_is_small）は SH-M4-3n で数と比で確かめる形にした。並行ビルドで落ちないかは次の並列で確かめる。recalc は「入力ごとに全部計算し直す」退行は捕まえられない（全部の計算し直しが 38ms と速いため）。
- 既知: ppew-sml の format_edit の時間の上限つきテスト2件（2秒）は mutants などの負荷があると落ちる（単独では合格）。
- M6〜M10（検索・切り替え・ノート・発表者ツール・コメント画面・アニメーション・動画音声）: 項目は `docs/PROGRESS.md` の各マイルストーンの行の「手動確認待ち」にまとめてある（Windows の cargo check、動画の実機再生、Spin 未描画、PowerPoint との見た目比較など）。

## 既知の問題・メモ

- Sheets の既知の差（2026-12-02、SH-M5-5s13）: IronCalc の `&` の連結は 32,767 字を超えた文字を作る（REPT 2つで 60,000 字）。直すには IronCalc の fork が要る（D-040 で fork しない）。入力規則のリストで名前の中身が `Sheet1!$C$1:$C$1048576` だと候補が出ない（前から。IronCalc が列まるごとに書き換えている可能性、未確認）。

- Sheets の既知の差（2026-11-27、SH-M3-5b）: 幅・高さの 0 は断る（隠すのは非表示の操作）、削除したシートへの参照は `=#REF!`（Excel は `=#REF!A1`）、シート名の全角半角を同じとみなさない、テーブルの構造化参照は IronCalc で評価できず名前変更・削除での追従も未確認。列・行全体の書式はブックの既定の書式を元にするよう直した（前は IronCalc の Inter 12pt）。
- Sheets の既知の差（2026-11-27、SH-M3-5a）: 指していたセルを消した名前の定義は #REF! でなく #NAME?、行列の挿入削除でコメント・XML から読んだ印刷設定が動かない、テーブルは未確認、`A1:INDEX(...)` の範囲は縮めない。書式 `@` のセルに 00123 を入れると数値 123 になる（Excel は文字のまま。前からの不具合）。
- Sheets の既知の制限（2026-11-27）: IronCalc 0.9.1 は XNPV(1,2) などの評価で panic する。入力・元に戻すでは受け止めて前に戻すが、戻した後の計算でも落ちると以後の編集を断る（History.broken）。計算で必ず落ちる数式を含むファイルは、別のセルを先に編集するとそこで編集できなくなる（そのセル自体を先に直せば直る）。印の後の保存はまだ止めていない（SH-M5-1 で断る）。
- Sheets の既知の不具合（2026-11-26、未修正・M3 で）: 幅 0（隠れた）列の空のセルが、右隣が空のとき右へはみ出して空白の四角として描かれることがある（`sheet_view.rs` の plan_grid。移す前からある）。
- 共有の target で worktree を並列にすると、古いテストのバイナリが使われ件数が合わないことがある。検証の前に `touch crates/*/src/lib.rs crates/*/tests/*.rs`。

- ディスクが少ない（約8GB）。`target/` が肥大しやすいので、`CARGO_PROFILE_DEV_DEBUG=0` を使い、足りなければ `target/debug/incremental` を消す。cargo mutants は `--jobs 1` と範囲の絞り込みで。
- レイアウトから追加・変更で日付・フッター・番号のプレースホルダも空の枠で入る（PowerPoint と違う。edit の判断待ち）。
- fuzz は stable に入らないので、回すときはこのコンテナに `rustup toolchain install nightly --profile minimal` と `cargo install cargo-fuzz` を入れて `cargo +nightly fuzz run <入口>`（入口: open_package・load_pptx・open_ppt。open_ppt は ASan なし・`-fork=3` で。詳しくは `crates/ppew-core/fuzz/Cargo.toml` の先頭）。2026-11-21 に3つとも問題なし。

- 行間（100%）を「フォントの高さ × 倍率」で計算しており、PowerPoint より広い可能性（POC-001 で比べる）。
- 未知のプリセット形状は四角形で代用（M2-T01 で見本の崩れが目立つものから足す）。
- office_oxide で .ppt の図形の位置が取れるかは未確認（M2-T05 の最初に確かめる）。
- office_oxide は quick-xml 0.42、ooxmlsdk は 0.41 を使う（導入時に2版並ぶ）。
- クラウドのコンテナで ppew-slides をビルド（check.sh）・画面を出すには `apt-get update` のあと `libxkbcommon-dev libxkbcommon-x11-dev mesa-vulkan-drivers` が要る。Xvfb で `DISPLAY=:99` にしてスクリーンショットで確かめられる。
- 自作の見本は `python3 scripts/make_fixtures.py`（python-pptx）で作り直せる。

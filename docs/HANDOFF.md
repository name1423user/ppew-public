# 引き継ぎメモ（HANDOFF）— いまの位置（30行以内。区切りごとに書き直す）

読む順: このファイル → `docs/ROADMAP.md` → `CLAUDE.md`。増えていく一覧（仮決め・待っていること・未決・既知の問題）は `docs/HANDOFF-LISTS.md`、手動確認待ちは `docs/PROGRESS.md`、古い記録は `docs/archive/`。

最終更新: 2026-12-22 ／ 版 1.6.8（PDF 1.6.8） ／ 必須は privacy・docs・macos（D-122。windows は止めてある）。

## いまの位置
- **PPEW PDF は自動で確かめられる部分が完了（D-138）。** 残りは後の段階（性能、画面の目視、Windows、Acrobat）と一部合格3件（AC-016・017・023）。
- **Writer は M0〜M5 の大部分を実装済み。** 2026-12-22 に #268〜#307 をマージ（画面の配線・描画・往復保存・fuzz・再採点）。
- **いまの仕事: 画面を先に作る（D-156・D-157・D-158）。** 手順は ROADMAP 1章「★ 画面を先に作る」、色・寸法・並べ方は `docs/UI-DESIGN.md`、押して試せる見本は `crates/ppew-writer/examples/mock_shell.rs`。古い画面は壊してよい（読み書き・編集の中身は残す）。
  - 済み: 共通の部品 UI-1a〜1c（`crates/ppew-ui/src/{theme,icon,shell,side,menu,dialog,notice,start}.rs`）、本物の Writer の外枠・道具バー・右の欄 UI-2a・b（`crates/ppew-writer/src/screen/`）、紙の文字の太さ UI-2f（`canvas/outline.rs`）。
  - PR: #311〜#314・#316 はマージ済み。待ち: #315（Writer の fuzz）、#317（UI-2i-1）、#318（UI-2c・2d）、#319（UI-3a、318 の上）、#320（UI-2i-2、317 と 318 の上。入れば 317・318 も入る）。自動マージは付けてある（#315 だけは fuzz の run 51031769345 の合格後に付ける）。
  - **作業中のブランチ（ローカル）:** `claude/UI-2j`（保存で断られる操作を無くす。writer-engine）、`claude/UI-3b`（Slides の残りの画面と、閉じるときの保存。ui-engineer）、`claude/UI-T1b`（窓にクリックを流すテスト、D-160。writer-ui。土台は `claude/UI-T1`）。その次: UI-2k → 2h → 3c → UI-4 → UI-5。
  - **窓の操作（2026-12-22）:** Writer は入力・選択・書式・メニュー・コメント・検索・横向き・表のセル・保存と開き直しを確かめた。Slides は図形の選択と移動・文字の入力・太字・四角形の挿入・自動保存まで。未確認は IME の変換、新しい文書の保存、書き出し、画像、窓のドラッグ、スライドショー。Mac の画面を閉じている間は窓の描き直しが遅れるので、見た目の判定をしない。
  - CI の `macos` が 15分ちょうどで落ちたら、GitHub の Mac の空き待ちの打ち切りのことがある。注記（`gh api repos/<owner>/<repo>/check-runs/<job>/annotations`）が「not acquired by Runner」なら `gh run rerun <run> --failed`。
- Writer の再採点は c75ccc4 時点: 合格15・一部13・見本待ち1・後の段階4。**#303・#306・#307 は数えていない**（AC-008〜011・017・022・026 の行を次の grader で照合）。
- 画面に触らず並べてよい候補（ROADMAP の `[ ]`）: WR-M2-15（番号を各ページで計算）・M2-14a/b（用紙と段組み）・M2-16a/b（フォントの反映）・M3-13（#303 の残り）・M2-17〜20・WR-M3-11c。
- 実機で見たのは開く・入力・下線と揃え・閲覧モード・見出しジャンプだけ。不具合2件は直した（#304・#305）。IME・表と画像の目視・ドラッグ選択は未確認。
- mutants は2時間ごとの定期実行（D-129）。pdfcore の未処理の漏れは run 50549490003。台帳の ppew は旧形式（移行はるりあが後で、D-136）。
- 未確認の懸念: quick-xml の名前空間の接頭辞の解決が二次時間になるかもしれない。
- 使い勝手の14案を全部採ることに決定（D-155、`docs/UX-IDEAS.md`）。画面は UI-6 で先に、中身は Writer の MVP の後。仮決めは `docs/HANDOFF-LISTS.md` と D-142〜D-158。

## 進め方
- **るりあは「完成だと胸を張れるところまで任せる。そのあと見る」（2026-12-22）。** 途中の確認を求めずに進める。「完成」の条件は ROADMAP の UI 節の最初。画面づくりの間だけ、Mac で check.sh や `-j 6` を回してよい（特別な許可）。
- 正は CLAUDE.md 8章（D-150）。依頼文のひな形は `docs/ROADMAP.md` 0章。

## るりあにしてほしいこと
- 急ぎは無い。前に Writer で書き出した PDF は文字が細いので、要る物は書き出し直す。

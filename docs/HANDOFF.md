# 引き継ぎメモ（HANDOFF）— いまの位置（30行以内。区切りごとに書き直す）

読む順: このファイル → `docs/ROADMAP.md` → `CLAUDE.md`。増えていく一覧（仮決め・待っていること・未決・既知の問題）は `docs/HANDOFF-LISTS.md`、手動確認待ちは `docs/PROGRESS.md`、古い記録は `docs/archive/`。

最終更新: 2027-01-03 ／ 版 1.6.17（残り233件を直し中。第1便は Writer と Sheets の24件、第2便は PDF と Slides の42件。詳しくは PROGRESS）。1.6.15（売る前の65件を直した。残りの233件は直さず記録だけ。Mac の画面は未確認）。1.6.13（総点検の23件と、続きの26件・6件の直し。188番の読み上げも入れた。Mac の画面は未確認。1.6.10 は Windows の試作版。1.6.9 は4アプリの操作・検索・電卓・印刷などの追加。Sheets の MVP は未判定） ／ 必須は privacy・docs・macos（D-122。windows は main に入った後と手動で回る、D-181）。Windows の実機は未確認（手順は `docs/WINDOWS.md`）。

## いまの位置
- **PPEW PDF は自動で確かめられる部分が完了（D-138）。** 残りは後の段階（性能、画面の目視、Windows、Acrobat）と一部合格3件（AC-016・017・023）。
- **PDF の画面は UI-5 で作り替えた**（`crates/ppew-pdf/src/screen/`。Linux の画面撮影で確認、Mac の実機は未）。
- **Writer は M0〜M5 の大部分を実装済み。** 2026-12-22 に #268〜#307 をマージ（画面の配線・描画・往復保存・fuzz・再採点）。
- **いまの仕事: 画面を先に作る（D-156・D-157・D-158）。** 手順は ROADMAP 1章「★ 画面を先に作る」、色・寸法・並べ方は `docs/UI-DESIGN.md`、押して試せる見本は `crates/ppew-writer/examples/mock_shell.rs`。古い画面は壊してよい（読み書き・編集の中身は残す）。
  - 済み: 共通の部品 UI-1、Writer の画面 UI-2a〜d・f・g・i、保存の断りを減らす UI-2j、Slides の UI-3a・b、窓のテスト UI-T1（土台は `crates/ppew-ui/testkit/window.rs`）、Sheets の UI-4a〜d（窓での目視はまだ）。
  - **PR:** #311〜#321 はマージ済み。待ちは #322（UI-2j）と、323→324→325→326→328 の順に積んだ UI-3b・4a〜4d、#327（依存の弱点の週1検査）。全部自動マージつき。見張りは `bash scripts/watch_pr.sh <番号>`（Mac の空き待ちの打ち切りだけやり直す）。前の会話の見張りは消えているので、始めに状態を見る。
  - **次（3人で並べる）:** UI-3c（スライドの大きさ。io → ui）。その後 2h → UI-7。PDF の未実装（UI-MISSING の32件）は 2026-12-22 に実装済み。
  - **「完成」までに残る確認:** Sheets は本物の窓で未操作、PDF は Mac で未操作、Slides は新しい版が未操作。Word が保存した .docx での往復は一度も試していない（今までは自作の見本だけ）。
  - 進行中の mutants: run 51043218540（ppew-wml の save/table.rs ほか）。`python3 scripts/mutants_missed.py <run>` で読み、印なしを writer-engine へ。
  - **窓の操作（2026-12-22）:** Writer は入力・選択・書式・メニュー・コメント・検索・横向き・表のセル・保存と開き直しを確かめた。Slides は図形の選択と移動・文字の入力・太字・四角形の挿入・自動保存まで。未確認は IME の変換、新しい文書の保存、書き出し、画像、窓のドラッグ、スライドショー。Mac の画面を閉じている間は窓の描き直しが遅れるので、見た目の判定をしない。
  - CI の `macos` が 15分ちょうどで落ちたら、GitHub の Mac の空き待ちの打ち切りのことがある。注記（`gh api repos/<owner>/<repo>/check-runs/<job>/annotations`）が「not acquired by Runner」なら `gh run rerun <run> --failed`。
- Writer の再採点は c75ccc4 時点: 合格15・一部13・見本待ち1・後の段階4。**#303・#306・#307 は数えていない**（AC-008〜011・017・022・026 の行を次の grader で照合）。
- 画面に触らず並べてよい候補（ROADMAP の `[ ]`）: M3-13（#303 の残り）・M2-17〜20・WR-M3-11c。
- mutants は1日1回の定期実行（D-209）。pdfcore の未処理の漏れは run 50549490003。台帳の ppew は旧形式（移行はるりあが後で、D-136）。
- 未確認の懸念: quick-xml の名前空間の接頭辞の解決が二次時間になるかもしれない。
- 使い勝手の14案を全部採ることに決定（D-155、`docs/UX-IDEAS.md`）。画面は UI-6 で先に、中身は Writer の MVP の後。仮決めは `docs/HANDOFF-LISTS.md` と D-142〜D-158。

## 進め方
- **るりあは「完成だと胸を張れるところまで任せる。そのあと見る」（2026-12-22）。** 途中の確認を求めずに進める。「完成」の条件は ROADMAP の UI 節の最初。画面づくりの間だけ、Mac で check.sh や `-j 6` を回してよい（特別な許可）。
- 正は CLAUDE.md 8章（D-150）。依頼文のひな形は `docs/ROADMAP.md` 0章。
## るりあにしてほしいこと
- Word で保存した .docx を3〜5個、`~/forma-fixtures/writer/` に入れる（表・画像・脚注・コメント・変更履歴の入った物。急ぎではない）。
- 前に Writer で書き出した PDF は文字が細いので、要る物は書き出し直す。

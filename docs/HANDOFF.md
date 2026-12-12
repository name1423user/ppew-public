# 引き継ぎメモ（HANDOFF）— いまの位置（30行以内。区切りごとに書き直す）

読む順: このファイル → `docs/ROADMAP.md` → `CLAUDE.md`。増えていく一覧（仮決め・待っていること・未決・既知の問題）は `docs/HANDOFF-LISTS.md`、手動確認待ちは `docs/PROGRESS.md`、古い記録は `docs/archive/`（2026-12-12 以前の全文は `HANDOFF-2026-12-12.md`）。

最終更新: 2026-12-12 ／ 版 1.6.4（Slides M8 のコメント保存まで。台帳も 1.6.4）／ main の CI の必須は privacy・docs・macos（D-122。windows は止めてある）。重い cargo は Mac で回さず CI に任せる。

## いまの位置
- Slides: M8 の保存は済み（SL-M8-9〜13、mutants 印なし 0）。残りは PowerPoint での目視（PROGRESS の手動確認待ち）と ⏸ SL-M8-14（判定・2.0.0）。
- PDF M1: 1・2・3・4・4b（D-124）・6・7a・7b・8a・8b・9 は main か自動マージ待ち。**自動マージ待ちの PR:** #108（5b 署名の検証）・#109（5c pdfsig で確認）・#110（8b 見えない文字の層）。担当は全員終了、動いているものは無い。落ちていたら `gh pr list` と `gh run view <id> --log-failed` で直す。
- 次（この順）: ① 5d＝署名の mutants（#108 が入ったら `gh workflow run mutants.yml -f package=ppew-pdfcore -f files="crates/ppew-pdfcore/src/sign/mod.rs crates/ppew-pdfcore/src/sign/verify.rs" -f shards=16` → `scripts/mutants_missed.py <run-id>` → 印なしを pdf-engine に殺させる）② 7c（残りがあれば）・10a〜10c（PoC の判定・M1 の版上げ。advisor を先に）。進め方は CLAUDE.md 8章（D-125）。
- 仮の方式（HANDOFF-LISTS に残す）: 7b の折り返しは parley でなくフォントの送り幅（hmtx）。5b の署名検証は信頼する根を渡さないと「有効」が出ない（画面側で OS の信頼の一覧につなぐ手順が要る）。
- Writer（WR-M0〜）は PDF M1 の後（D-110）。Sheets は ⏸ SH-M5-7 だけ。

## 担当への決まり（毎回依頼文に書く）
- **D-xxx（DECISIONS）で決め済みの依存は、担当が Cargo.toml に足してよい**（例: D-117 の `hayro =0.10.0`）。D-xxx に無い依存は足さず、報告に「必要な変更」を書く（リードが D-xxx にしてから入れる）。
- **Mac と CI の分担（D-123）:** Mac は軽いものだけ＝`cargo fmt`・変更したクレートだけの `cargo check -p`・privacy_check・いま直している1本のテスト（`cargo test -p <crate> <名前> -j 2`）。clippy 全体・全テスト（check.sh）・macOS 必須チェック・mutants は CI（GitHub）。Mac で全テスト・clippy 全体・check.sh は回さない。
- 使用量は片が戻るたびに `get_usage`。5時間の枠 85% 未満なら担当を並べる、95% で締める。リセット券（2026-12-16 まで3枚、るりあ）は 12-13 に余っていたら重い作業で使い切る。
- mutants の missed は `python3 scripts/mutants_missed.py <run-id>` で全件集め、印の無いものだけ出す（注釈は10件で切れるのでログから集める。作業ツリーが run と同じ版のときに使う。印なしがあれば終了コード1）。

- **docs だけの PR は1日1回程度にまとめる**（HANDOFF・ROADMAP の更新や整理はリードがまとめて1つの PR に。手順の [x] は担当の実装 PR に含める）。CHECKS.md は約5万字なので全文を読まず、自分の AC の節だけ引く。

## るりあにしてほしいこと
- いまは無し。見本と手動確認の一覧は `docs/HANDOFF-LISTS.md`「待っていること」と `docs/PROGRESS.md`。PDF の画面（`cargo run -p ppew-pdf -- <pdf>`）の目視は PROGRESS の手動確認待ち。

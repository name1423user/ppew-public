# 引き継ぎメモ（HANDOFF）— いまの位置（30行以内。区切りごとに書き直す）

読む順: このファイル → `docs/ROADMAP.md` → `CLAUDE.md`。増えていく一覧（仮決め・待っていること・未決・既知の問題）は `docs/HANDOFF-LISTS.md`、手動確認待ちは `docs/PROGRESS.md`、古い記録は `docs/archive/`（2026-12-12 以前の全文は `HANDOFF-2026-12-12.md`）。

最終更新: 2026-12-13 ／ 版 1.6.7（PDF M3 まで）／ main の CI の必須は privacy・docs・macos（D-122。windows は止めてある）。重い cargo は Mac で回さず CI に任せる。

## いまの位置
- **待ちでターンを終えない（D-126、るりあの指示 2026-12-14）**: CI・マージ・mutants の待ちは `gh pr checks <番号> --watch` / `gh run watch <id>` で待つか、関係ない次の作業を別ブランチで進め、結果が出たら続ける。
- Slides: M8 の保存は済み（SL-M8-9〜13、mutants 印なし 0）。残りは PowerPoint での目視（PROGRESS の手動確認待ち）と ⏸ SL-M8-14（判定・2.0.0）。
- PDF M1〜M3: すべて済み（1.6.7。M3 の mutants は印なし 0〔equivalent は MUTANTS.md〕。目視・実機・Acrobat・IME・16ms は PROGRESS の手動確認待ち）。動いている担当は無い。
- 次: PDF M4（ROADMAP の M4 の見出し。PD-M4-1a から）。M3 の未了は HANDOFF-LISTS の 2026-12-14 の行（既存注釈の読み込み・署名欄の入口など）。mutants は2時間おきの定期実行（D-129）、保存・読み込みを変えたら手動でも回す。
- 仮の方式（HANDOFF-LISTS に残す）: 7b の折り返しは parley でなくフォントの送り幅（hmtx）。7c は「同じ系統のフォント」を作らず、新しい文字はすべて同梱の Noto Sans JP（`edit_block_reporting` が代わりの文字を返す）。5b の署名検証は信頼する根を渡さないと「有効」が出ない。
- Writer（WR-M0〜）は PDF M1 の後（D-110）。Sheets は ⏸ SH-M5-7 だけ。

## 担当への決まり（毎回依頼文に書く）
- **D-xxx（DECISIONS）で決め済みの依存は、担当が Cargo.toml に足してよい**（例: D-117 の `hayro =0.10.0`）。D-xxx に無い依存は足さず、報告に「必要な変更」を書く（リードが D-xxx にしてから入れる）。
- **Mac と CI の分担（D-123）:** Mac は軽いものだけ＝`cargo fmt`・変更したクレートだけの `cargo check -p`・privacy_check・いま直している1本のテスト（`cargo test -p <crate> <名前> -j 2`）。clippy 全体・全テスト（check.sh）・macOS 必須チェック・mutants は CI（GitHub）。Mac で全テスト・clippy 全体・check.sh は回さない。
- 使用量は片が戻るたびに `get_usage`。5時間の枠 85% 未満なら担当を並べる、95% で締める。リセット券（2026-12-16 まで3枚、るりあ）は 12-13 に余っていたら重い作業で使い切る。
- mutants は2時間ごとの定期実行（D-129）。D-052 の「保存・読み込みを変えたら回す」は定期実行を待たず手動でも回してよい。missed は `python3 scripts/mutants_missed.py <run-id>` で全件集め、印の無いものだけ出す（注釈は10件で切れるのでログから集める。作業ツリーが run と同じ版のときに使う。印なしがあれば終了コード1）。

- **docs だけの PR は1日1回程度にまとめる**（HANDOFF・ROADMAP の更新や整理はリードがまとめて1つの PR に。手順の [x] は担当の実装 PR に含める）。CHECKS.md は約5万字なので全文を読まず、自分の AC の節だけ引く。

## るりあにしてほしいこと
- いまは無し。見本と手動確認の一覧は `docs/HANDOFF-LISTS.md`「待っていること」と `docs/PROGRESS.md`。PDF の画面（`cargo run -p ppew-pdf -- <pdf>`）の目視は PROGRESS の手動確認待ち。

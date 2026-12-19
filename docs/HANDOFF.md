# 引き継ぎメモ（HANDOFF）— いまの位置（30行以内。区切りごとに書き直す）

読む順: このファイル → `docs/ROADMAP.md` → `CLAUDE.md`。増えていく一覧（仮決め・待っていること・未決・既知の問題）は `docs/HANDOFF-LISTS.md`、手動確認待ちは `docs/PROGRESS.md`、古い記録は `docs/archive/`（2026-12-12 以前の全文は `HANDOFF-2026-12-12.md`）。

最終更新: 2026-12-19 ／ 版 1.6.7（PDF M3 まで。M4 は作業中）／ main の CI の必須は privacy・docs・macos（D-122。windows は止めてある）。

## いまの位置
- **2026-12-19 るりあ指示: この日は mutants などの重い処理を後回し、Mac は軽いもの（fmt・check -p・privacy・単体テスト1本）だけ。** 後回し分: PD-M4-3e（run 50494243627 の確認と漏れ塞ぎ）と、以後の mutants 手順（定期実行は GitHub で動くまま）。
- Slides: M8 の保存は済み。残りは PowerPoint での目視と ⏸ SL-M8-14。Sheets は ⏸ SH-M5-7 だけ。
- **PDF M4**: 済み＝1a・1b・1c・2a〜2c・3a・3b・4a、M5 は 1a・1c・1d も済み。作業中＝3c（PR #191、CI 待ち）・6c（署名まわりの監査）。残り: 3d・4b・5a・5b の画面（main.rs が競合するので1つずつ）・4c・6a・6b・6d・3e（後回し）。5b の OCR の API は済み（`Error::NoJapanese`）。
- PD-M5-2c（既定アプリ）は README だけでは足りない: `scripts/bundle-macos.sh` に pdf が無いか、Finder から開く受け取りが `ppew-pdf` の main に無いかを確かめてから作る。
- 仮の方式（HANDOFF-LISTS に残す）: 7b の折り返しはフォントの送り幅、7c は新しい文字を同梱の Noto Sans JP、5b の署名検証は信頼する根を渡さないと「有効」が出ない。
- Writer（WR-M0〜）は PDF の後（CLAUDE.md）。

## 担当への決まり（毎回依頼文に書く）
- **D-xxx（DECISIONS）で決め済みの依存は、担当が Cargo.toml に足してよい**（例: D-117 の `hayro =0.10.0`）。D-xxx に無い依存は足さず、報告に「必要な変更」を書く（リードが D-xxx にしてから入れる）。
- **Mac と CI の分担（D-123）:** Mac は軽いものだけ＝`cargo fmt`・変更したクレートだけの `cargo check -p`・privacy_check・いま直している1本のテスト（`cargo test -p <crate> <名前> -j 2`）。clippy 全体・全テスト（check.sh）・macOS 必須チェック・mutants は CI（GitHub）。Mac で全テスト・clippy 全体・check.sh は回さない。
- 使用量は片が戻るたびに `get_usage`。5時間の枠 85% 未満なら担当を並べる、95% で締める。リセット券（2026-12-16 まで3枚、るりあ）は 12-13 に余っていたら重い作業で使い切る。
- mutants は2時間ごとの定期実行（D-129）。D-052 の「保存・読み込みを変えたら回す」は定期実行を待たず手動でも回してよい。missed は `python3 scripts/mutants_missed.py <run-id>` で全件集め、印の無いものだけ出す（注釈は10件で切れるのでログから集める。作業ツリーが run と同じ版のときに使う。印なしがあれば終了コード1）。

- **docs だけの PR は1日1回程度にまとめる**（HANDOFF・ROADMAP の更新や整理はリードがまとめて1つの PR に。手順の [x] は担当の実装 PR に含める）。CHECKS.md は約5万字なので全文を読まず、自分の AC の節だけ引く。

## るりあにしてほしいこと
- いまは無し。見本と手動確認の一覧は `docs/HANDOFF-LISTS.md`「待っていること」と `docs/PROGRESS.md`。PDF の画面（`cargo run -p ppew-pdf -- <pdf>`）の目視は PROGRESS の手動確認待ち。

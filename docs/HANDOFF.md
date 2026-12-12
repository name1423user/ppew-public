# 引き継ぎメモ（HANDOFF）— いまの位置（30行以内。区切りごとに書き直す）

読む順: このファイル → `docs/ROADMAP.md` → `CLAUDE.md`。増えていく一覧（仮決め・待っていること・未決・既知の問題）は `docs/HANDOFF-LISTS.md`、手動確認待ちは `docs/PROGRESS.md`、古い記録は `docs/archive/`（2026-12-12 以前の全文は `HANDOFF-2026-12-12.md`）。

最終更新: 2026-12-12 ／ 版 1.6.4（Slides M8 のコメント保存まで。台帳も 1.6.4）／ main の CI の必須は privacy・docs・macos（D-122。windows は止めてある）。重い cargo は Mac で回さず CI に任せる。

## いまの位置
- Slides: M8 の保存は済み（SL-M8-9〜13、mutants 印なし 0）。残りは PowerPoint での目視（PROGRESS の手動確認待ち）と ⏸ SL-M8-14（判定・2.0.0）。
- PDF M1: 1a〜1g・1i〜1o・1m（fuzz 落ち 0）・2a〜2c・2e は main。**動いている担当:** 1h（pdf-engine、mutants run 48969654888 の印なし missed を殺す）、3a（pdf-engine、注釈の追記保存）、2d（pdf-ui、`pdf-bench-open`）。
- 次: 1h が入ったら mutants を回し直す（`gh workflow run mutants.yml -f package=ppew-pdfcore -f files="crates/ppew-pdfcore/src/load/ の4ファイル" -f shards=16`）→ 3b・3c（3a の外部確認と mutants）→ 4・4b（🛑 advisor の後に仮決め）→ 5a〜5d（署名）→ 6〜8b → 10a〜10c（PoC の判定・M1 の版）。
- Writer（WR-M0〜）は PDF M1 の後（D-110）。Sheets は ⏸ SH-M5-7 だけ。

## 担当への決まり（毎回依頼文に書く）
- **D-xxx（DECISIONS）で決め済みの依存は、担当が Cargo.toml に足してよい**（例: D-117 の `hayro =0.10.0`）。D-xxx に無い依存は足さず、報告に「必要な変更」を書く（リードが D-xxx にしてから入れる）。
- **Mac では cargo build・test・clippy・check.sh を回さない**（D-122）。push して PR の CI（macos）で確かめる。Mac で回してよいのは fmt と Python の軽い検査だけ。mutants・fuzz は GitHub／担当が指定する範囲だけ。
- 使用量は片が戻るたびに `get_usage`。5時間の枠 85% 未満なら担当を並べる、95% で締める。リセット券（2026-12-16 まで3枚、るりあ）は 12-13 に余っていたら重い作業で使い切る。
- mutants の missed は `python3 scripts/mutants_missed.py <run-id>` で全件集め、印の無いものだけ出す（注釈は10件で切れるのでログから集める。作業ツリーが run と同じ版のときに使う。印なしがあれば終了コード1）。

- **docs だけの PR は1日1回程度にまとめる**（HANDOFF・ROADMAP の更新や整理はリードがまとめて1つの PR に。手順の [x] は担当の実装 PR に含める）。CHECKS.md は約5万字なので全文を読まず、自分の AC の節だけ引く。

## るりあにしてほしいこと
- いまは無し。見本と手動確認の一覧は `docs/HANDOFF-LISTS.md`「待っていること」と `docs/PROGRESS.md`。PDF の画面（`cargo run -p ppew-pdf -- <pdf>`）の目視は PROGRESS の手動確認待ち。

# 引き継ぎメモ（HANDOFF）— いまの位置（30行以内。区切りごとに書き直す）

読む順: このファイル → `docs/ROADMAP.md` → `CLAUDE.md`。増えていく一覧（仮決め・待っていること・未決・既知の問題）は `docs/HANDOFF-LISTS.md`、手動確認待ちは `docs/PROGRESS.md`、古い記録は `docs/archive/`（2026-12-12 以前の全文は `HANDOFF-2026-12-12.md`）。

最終更新: 2026-12-19 ／ 版 1.6.7（PDF M3 まで。M4 は作業中）／ main の CI の必須は privacy・docs・macos（D-122。windows は止めてある）。

## いまの位置
- 版 1.6.7。**2026-12-20 区切り: PD-M4 の実装（1a〜4c・5a〜5c・6c・6e・6f）と監査指摘（M5-4a・4e1・4e2）は済み。** 5時間の枠が 87% だったので担当は出さず区切った。
- 次の順: PD-M4-6h → 6i（pdf-ui。main.rs が競合するので1つずつ）→ 3e の残り → 6g の画面分 → 6a（検証・CHECKS）→ 6d（1.6.8）→ PD-M5（2a・2b・2c の残り `on_open_urls`・3 系・5 系）。Writer は PDF の後。
- **重い作業は並行（るりあ 2026-12-20）:** mutants などは GitHub で回しっぱなしにし、結果を待たずに別ブランチでコーディングを続ける（手を止めない）。Mac は fmt・cargo check・テスト1本程度の軽いものだけ。未確認: PD-M4-3e の残り2件（text_edit/edit.rs:413）と run 50502937952。
- **るりあに確認:** SPEC:148 は「編集の前に権限パスワードを求める」だが、暗号化した PDF は利用者パスワードが空でも署名・注釈・フォーム・ページ操作を断る実装になった（D-132）。推奨: このまま断り、SPEC を直す。

## 担当への決まり（毎回依頼文に書く）
- **D-xxx（DECISIONS）で決め済みの依存は、担当が Cargo.toml に足してよい**（例: D-117 の `hayro =0.10.0`）。D-xxx に無い依存は足さず、報告に「必要な変更」を書く（リードが D-xxx にしてから入れる）。
- **Mac と CI の分担（D-123）:** Mac は軽いものだけ＝`cargo fmt`・変更したクレートだけの `cargo check -p`・privacy_check・いま直している1本のテスト（`cargo test -p <crate> <名前> -j 2`）。clippy 全体・全テスト（check.sh）・macOS 必須チェック・mutants は CI（GitHub）。Mac で全テスト・clippy 全体・check.sh は回さない。
- 使用量は片が戻るたびに `get_usage`。5時間の枠 85% 未満なら担当を並べる、95% で締める。リセット券（2026-12-16 まで3枚、るりあ）は 12-13 に余っていたら重い作業で使い切る。
- mutants は2時間ごとの定期実行（D-129）。D-052 の「保存・読み込みを変えたら回す」は定期実行を待たず手動でも回してよい。missed は `python3 scripts/mutants_missed.py <run-id>` で全件集め、印の無いものだけ出す（注釈は10件で切れるのでログから集める。作業ツリーが run と同じ版のときに使う。印なしがあれば終了コード1）。

- **docs だけの PR は1日1回程度にまとめる**（HANDOFF・ROADMAP の更新や整理はリードがまとめて1つの PR に。手順の [x] は担当の実装 PR に含める）。CHECKS.md は約5万字なので全文を読まず、自分の AC の節だけ引く。

## るりあにしてほしいこと
- Mac の Metal Toolchain が無く gpui を使うクレート（ppew-pdf など）が Mac でビルドできない（CI では可）。`xcodebuild -downloadComponent MetalToolchain` を1回実行してほしい（速さ・メモリの実測 PD-M5-3a〜3d と目視に要る）。見本と手動確認の一覧は `docs/HANDOFF-LISTS.md`「待っていること」と `docs/PROGRESS.md`。

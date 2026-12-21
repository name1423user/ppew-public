# 引き継ぎメモ（HANDOFF）— いまの位置（30行以内。区切りごとに書き直す）

読む順: このファイル → `docs/ROADMAP.md` → `CLAUDE.md`。増えていく一覧（仮決め・待っていること・未決・既知の問題）は `docs/HANDOFF-LISTS.md`、手動確認待ちは `docs/PROGRESS.md`、古い記録は `docs/archive/`（2026-12-12 以前の全文は `HANDOFF-2026-12-12.md`）。

最終更新: 2026-12-21 ／ 版 1.6.8 ／ main の CI は緑（#236 まで確認）／ 必須は privacy・docs・macos（D-122。windows は止めてある）。

## いまの位置
- **PPEW PDF は自動で確かめられる部分が完了（2026-12-21、D-138、版 1.6.8）。** PR #233〜#236（4e9b 暗号化 PDF の画面・4e-ui・AC-023 のフォーム取り消し）まで main に入り、release-auditor は失敗 0。
- **一部合格3件（後の段階で直す）:** AC-016（別の書体を選べない）・AC-017（同じ系統の別フォントを選ばない）・AC-023（ページ操作・文字の編集・OCR・署名は元に戻せない）。
- **手動確認待ち・後の段階:** 性能 AC-001/002/028/030 と PD-M5-3a〜3d（Mac に Metal Toolchain が無い）、画面の目視・Windows・Acrobat。一覧は `docs/PROGRESS.md`・`docs/HANDOFF-LISTS.md`。
- **次は Writer（WR-M0〜、`docs/writer/PLAN.md`）。** 途中のブランチは無し。着手前に Writer の実装担当を `.claude/templates/implementer.md` から作り、CLAUDE.md 2章の表に足す。
- mutants は2時間ごとの定期実行（D-129）。未処理の漏れ: pdfcore 印なし24件（run 50549490003）、4e9a の分（`load`・`pages`・`merge_split`・`save/`・`sign/`）は定期実行の結果を見て印を付ける。
- 台帳 ruria-versions-registry の ppew は旧形式（README の表）。新形式への移行はるりあが後で（D-136）。

## 担当への決まり（毎回依頼文に書く）
- **D-xxx（DECISIONS）で決め済みの依存は、担当が Cargo.toml に足してよい**（例: D-117 の `hayro =0.10.0`）。D-xxx に無い依存は足さず、報告に「必要な変更」を書く（リードが D-xxx にしてから入れる）。
- **Mac と CI の分担（D-123）:** Mac は軽いものだけ＝`cargo fmt`・変更したクレートだけの `cargo check -p`・privacy_check・いま直している1本のテスト（`cargo test -p <crate> <名前> -j 2`）。clippy 全体・全テスト（check.sh）・macOS 必須チェック・mutants は CI（GitHub）。Mac で全テスト・clippy 全体・check.sh は回さない。
- 使用量は片が戻るたびに `get_usage`。5時間の枠 85% 未満なら担当を並べる、95% で締める。リセット券（2026-12-16 まで3枚、るりあ）は 12-13 に余っていたら重い作業で使い切る。
- mutants は2時間ごとの定期実行（D-129）。D-052 の「保存・読み込みを変えたら回す」は定期実行を待たず手動でも回してよい。missed は `python3 scripts/mutants_missed.py <run-id>` で全件集め、印の無いものだけ出す（注釈は10件で切れるのでログから集める。作業ツリーが run と同じ版のときに使う。印なしがあれば終了コード1）。

- **docs だけの PR は1日1回程度にまとめる**（HANDOFF・ROADMAP の更新や整理はリードがまとめて1つの PR に。手順の [x] は担当の実装 PR に含める）。CHECKS.md は約5万字なので全文を読まず、自分の AC の節だけ引く。

## るりあにしてほしいこと
- Mac の Metal Toolchain が無く gpui を使うクレート（ppew-pdf など）が Mac でビルドできない（CI では可）。`xcodebuild -downloadComponent MetalToolchain` を1回実行してほしい（急がない。後の最適化の段階と目視で要る）。見本と手動確認の一覧は `docs/HANDOFF-LISTS.md`「待っていること」と `docs/PROGRESS.md`。

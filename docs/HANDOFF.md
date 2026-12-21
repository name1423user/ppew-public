# 引き継ぎメモ（HANDOFF）— いまの位置（30行以内。区切りごとに書き直す）

読む順: このファイル → `docs/ROADMAP.md` → `CLAUDE.md`。増えていく一覧（仮決め・待っていること・未決・既知の問題）は `docs/HANDOFF-LISTS.md`、手動確認待ちは `docs/PROGRESS.md`、古い記録は `docs/archive/`。

最終更新: 2026-12-21 ／ PDF の版 1.6.8 ／ 必須は privacy・docs・macos（D-122。windows は止めてある）。

## いまの位置
- **PPEW PDF は自動で確かめられる部分が完了（D-138、版 1.6.8）。** 残りは後の段階（性能 AC-001/002/028/030、画面の目視、Windows、Acrobat）。一部合格3件（AC-016・017・023）は後で直す。
- **Writer は M0〜M5 の大部分を実装済み（PR #246〜#259。engine・ui・保存・監査）。** 次は `docs/ROADMAP.md` の Writer 節の `[ ]` を順に進める。
- **残りの Writer の手順:** ⏸ 手動（WR-M1-3 の Word の改ページ記録、WR-M3-3e1 の Noto Serif JP の同梱）、mutants の `*m`、fuzz（WR-M2-1b/1c）、性能（WR-M5-3a/b）、M5-4c・5 の判定、WR-M1-8c（bench）、WR-M2-9b（PDF のしおり）、WR-M3-3e2、道具バーの整理、フォントの色・サイズの画面。
- 仮決めは `docs/HANDOFF-LISTS.md` と DECISIONS の D-142〜D-149（Writer の土台・依存・貼り付けと既定値・.rtf/.doc・.docm・入力上限・commentsExtended・変更履歴）。
- mutants は2時間ごとの定期実行（D-129）。未処理の漏れ: pdfcore 印なし24件（run 50549490003）、4e9a の分は定期実行の結果を見て印を付ける。
- 台帳 ruria-versions-registry の ppew は旧形式（README の表）。新形式への移行はるりあが後で（D-136）。

## 担当への決まり（毎回依頼文に書く）
- **D-xxx（DECISIONS）で決め済みの依存は、担当が Cargo.toml に足してよい**（例: D-117 の `hayro =0.10.0`）。D-xxx に無い依存は足さず、報告に「必要な変更」を書く。
- **Mac と CI の分担（D-123）:** Mac は `cargo fmt`・変更したクレートだけの `cargo check -p`・privacy_check・1本のテスト（`cargo test -p <crate> <名前> -j 2`）まで。clippy 全体・全テスト・mutants は CI。
- 使用量は区切りごとに `get_usage`。5時間の枠 85% 未満なら担当を並べ、95% で締める。
- docs だけの PR は1日1回程度にまとめる。CHECKS.md は全文を読まず、自分の AC の節だけ引く。

## るりあにしてほしいこと
- Mac の Metal Toolchain が無く gpui を使うクレート（ppew-pdf など）が Mac でビルドできない（CI では可）。`xcodebuild -downloadComponent MetalToolchain` を1回実行してほしい（急がない）。

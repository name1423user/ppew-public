# 引き継ぎメモ（HANDOFF）— いまの位置（30行以内。区切りごとに書き直す）

読む順: このファイル → `docs/ROADMAP.md` → `CLAUDE.md`。増えていく一覧（仮決め・待っていること・未決・既知の問題）は `docs/HANDOFF-LISTS.md`、手動確認待ちは `docs/PROGRESS.md`、古い記録は `docs/archive/`（2026-12-12 以前の全文は `HANDOFF-2026-12-12.md`）。

最終更新: 2026-12-20 ／ 版 1.6.7（版上げ前）／ main の CI は緑（#230 まで確認）／ 必須は privacy・docs・macos（D-122。windows は止めてある）。

## いまの位置
- **今日済んだこと（2026-12-20、すべて main にマージ）:** PD-M4 の残り（4e3〜4e8: 画面の指摘・注釈の保存と読み込み・自己署名の表示・自動保存と外部変更 2a/2b）、6a と 5a の判定（自動合格 23・一部 3 = AC-016/017/023・後の段階 4・失敗 0）、fuzz 8入口 600秒で失敗0、ACROBAT_PARITY、るりあの回答8件（D-136）、暗号化 PDF の pdfcore 側（4e9a、D-137、PR #231）。
- **範囲（るりあ 2026-12-20）: 今回は PDF で一旦止める。** PD-M4・M5 が終わったら版を上げてここに書いて区切る。Writer には入らない。画面の目視と Windows の確認は全体の完成時にまとめて、速さの計測・最適化（PD-M5-3a〜3d）は後の最適化の段階。
- **途中のブランチは無し。** 再開の順: (1) PD-M5-4e9b（暗号化 PDF の画面。API は `…_with_password`、まず `load::open_for_save_with_password`、`Required` なら権限パスワードを聞く。パスワードは窓を開いている間だけ `Zeroizing`。#215 で消した入力欄は git から戻す。security-auditor に読ませる。D-137 の「ISO 32000-2 7.6.2」は未確認なので番号を外す） (2) mutants の漏れ: run 50549490003 の pdfcore 印なし24件、run 50554684769 の `autosave/mod.rs:188` 1件（PD-M5-2d）。4e9a の分は未起動（`load`・`pages`・`merge_split`・`save/`・`sign/`） (3) 4c・5c の監査 (4) 版（6d=1.6.8・5d、上げる前にアドバイザーに確認。台帳も）。
- **重い作業は並行（るりあ）:** mutants などは GitHub で回し、結果を待たずに別ブランチで進める。Mac は軽いものだけ。同じ package の待ち run は新しい起動で取り消されるので、まとめて1回起動する。
- **範囲と決定（るりあ 2026-12-20）:** 今回は PDF で区切る（Writer に入らない）。目視と Windows は全体の完成時、速さ（PD-M5-3a〜3d・AC-009）は最適化の段階。暗号化 PDF は D-136 の条件で今回の区切りに含める。台帳の移行はるりあが後で。

## 担当への決まり（毎回依頼文に書く）
- **D-xxx（DECISIONS）で決め済みの依存は、担当が Cargo.toml に足してよい**（例: D-117 の `hayro =0.10.0`）。D-xxx に無い依存は足さず、報告に「必要な変更」を書く（リードが D-xxx にしてから入れる）。
- **Mac と CI の分担（D-123）:** Mac は軽いものだけ＝`cargo fmt`・変更したクレートだけの `cargo check -p`・privacy_check・いま直している1本のテスト（`cargo test -p <crate> <名前> -j 2`）。clippy 全体・全テスト（check.sh）・macOS 必須チェック・mutants は CI（GitHub）。Mac で全テスト・clippy 全体・check.sh は回さない。
- 使用量は片が戻るたびに `get_usage`。5時間の枠 85% 未満なら担当を並べる、95% で締める。リセット券（2026-12-16 まで3枚、るりあ）は 12-13 に余っていたら重い作業で使い切る。
- mutants は2時間ごとの定期実行（D-129）。D-052 の「保存・読み込みを変えたら回す」は定期実行を待たず手動でも回してよい。missed は `python3 scripts/mutants_missed.py <run-id>` で全件集め、印の無いものだけ出す（注釈は10件で切れるのでログから集める。作業ツリーが run と同じ版のときに使う。印なしがあれば終了コード1）。

- **docs だけの PR は1日1回程度にまとめる**（HANDOFF・ROADMAP の更新や整理はリードがまとめて1つの PR に。手順の [x] は担当の実装 PR に含める）。CHECKS.md は約5万字なので全文を読まず、自分の AC の節だけ引く。

## るりあにしてほしいこと
- Mac の Metal Toolchain が無く gpui を使うクレート（ppew-pdf など）が Mac でビルドできない（CI では可）。`xcodebuild -downloadComponent MetalToolchain` を1回実行してほしい（急がない。後の最適化の段階と目視で要る）。見本と手動確認の一覧は `docs/HANDOFF-LISTS.md`「待っていること」と `docs/PROGRESS.md`。

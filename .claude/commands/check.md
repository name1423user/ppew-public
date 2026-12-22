---
description: CI の結果を見て、失敗を担当ごとに振り分ける
---

`grader` サブエージェントに、$ARGUMENTS（PR の番号。無ければ main の最新）の CI の結果を読ませ、`docs/CHECKS.md` と `docs/PROGRESS.md` に反映してください。check.sh は CI が回すので、Mac では回しません（CLAUDE.md 4章）。

報告は次の形で短く:
- 合格数/総数とスコア（前回比）
- 後退した項目（あれば最初に）
- 担当ごとの失敗リスト

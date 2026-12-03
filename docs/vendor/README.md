# 依存ライブラリの資料（fresh-docs）

取得日: 2026-11-20。各ライブラリの `VERSION.md`（版・出典）と `API-NOTES.md`（使う API の要点）を置く。
**API は記憶ではなく、ここと手元のソース（`~/.cargo/registry/src/` / `~/.cargo/git/checkouts/`）を正とする。**
版を上げたら `VERSION.md` を lockfile と比べ、CHANGELOG を読んで `API-NOTES.md` を直す。

| ライブラリ | 版 | 使う場所 |
|---|---|---|
| gpui / gpui_platform | Zed v1.29.2（rev 2de9e435） | ppew-slides |
| parley | 0.13.0 | ppew-core::layout |
| krilla | 0.8.2 | ppew-core::pdf |
| ooxmlsdk | 0.15.0 | ppew-ooxml |
| office_oxide | 0.1.17 | ppew-ooxml::ppt |
| OOXML コメント（新旧の形式） | ooxmlsdk 0.15.0 の生成スキーマ・office_oxide 0.1.17・Apache POI 5.2.5・LibreOffice 24.2.7.2 の結果 | ppew-ooxml（M8-T02）|

# PPEW Writer 着手前の下調べ（WR-M0 に備えた読み取りのみの確認）

作成: 2026-12-01 / 対象: ローカルの `ppew` リポジトリ（リポジトリは変更していない。cargo は未実行）
記号: 「不明」は出典に無いもの。推測は「推定」と書いた。

## 0. 読んだもの
- `docs/writer/SPEC.md`（283行）、`docs/writer/PLAN.md`（222行）、`docs/writer/CLAUDE.draft.md`（107行）、`docs/writer/INTERVIEW_STATE.md`・`FIRST_PROMPT.md`（経緯のみ）
- `docs/ROADMAP.md` の Writer 節（408〜477行）・2章 G-10〜G-20・G-30（544〜583行）・3章テスト（585〜596行）・5章ミュータント（598行〜）
- `docs/DECISIONS.md` D-001・D-008・D-037〜D-091（Sheets 分）・`docs/MUTANTS.md`、リポジトリ `CLAUDE.md`
- 既存コード: `crates/ppew-core/src/{package,layout,pdf,display_list,search}`、`crates/ppew-ooxml/src/{lib.rs,save.rs}`、`crates/ppew-core/tests/shared_contract.rs`、`crates/ppew-ui/src/*`、`docs/vendor/*`

---

## 1. 満たすべき項目（AC 33 件・POC 3 件）

「自動」= `cargo test` や計測で機械的に判定できる。「手動」= るりあの Word・Mac/Windows 実機・目視が要る。両方なら両方。見本は `~/ppew-fixtures/writer/`（この Mac に無い。`~/ppew-fixtures` 自体が存在しない）。

| ID | 要約 | 検証の仕方（PLAN/ROADMAP の検証コマンド） | 必要な見本 | 自動/手動 |
|---|---|---|---|---|
| AC-001 | 30p .docx を開き1ページ目表示 1秒以内（M1 Mac、5回中央値） | `bench-open`（PLAN M1-T04） | 30pages.docx | 自動（計測）＋起動状態の作り方は不明 |
| AC-002 | 同じ条件を Windows 11 で 2秒以内 | Windows で bench-open（PLAN M2-T05） | 30pages.docx | 手動（実機） |
| AC-003 | 見本10個のうち8個でページ数・全改ページが Word と完全一致、残りもずれ1行以内 | `pagination_match`（PLAN M1-T02） | 見本10個＋Word の改ページ位置 JSON | 自動（比較）。JSON 作成は手動（るりあが Word で確認） |
| AC-004 | 縦書きを縦書きで表示、編集は不可と表示 | 描画命令の snapshot（推定）。ROADMAP では WR-M2-5 `formats` | 縦書きの .docx（見本リストに無い） | 両方 |
| AC-005 | .doc3・.docm2・.rtf2・.txt（UTF-8 / Shift_JIS）・.md3 が正しい文字で開く。.doc/.rtf/.txt は保存時に .docx 別名保存を求める | `formats`（WR-M2-2,3,4）。**別名保存を作る手順が PLAN・ROADMAP に無い（WD-09）** | .doc3・.docm2・.rtf2・.txt 2・.md3 | 両方 |
| AC-006 | 入力・削除・選択・IME・コピペ（書式つき/文字のみ）が画面に出て、保存後の Word で同じ | `text_input`（WR-M3-3）。IME は手動（PLAN M3-T02） | 自作で足りる（推定） | 両方（IME・Word は手動） |
| AC-007 | フォント・大きさ・色・太字・斜体・下線・取消線・上付下付・揃え・行間・段落間隔・インデント・改ページが画面・ページ割り・保存後の Word に反映 | 明示の検証コマンドなし（PLAN M3-T02 の `text_input` のみ）。描画 snapshot と Word 比較（推定） | 自作 | 両方 |
| AC-008 | 見出し1〜3・本文のスタイル変更が全段落に効く。箇条書き・番号（入れ子・振り直し）が Word と同じ番号 | `styles numbering`（WR-M3-4） | 番号付きの見本 | 両方 |
| AC-009 | 表の編集（セル・行列・結合・幅・罫線・塗り）、ページまたぎの分割位置、見出し行の繰り返し（Word と同じ） | `table_edit`（WR-M3-5）・`pagination_match` | 表のある見本 | 両方 |
| AC-010 | 画像の挿入・サイズ・折り返し（行内・四角・前面・背面）が Word と同じ位置 | `image_wrap`（WR-M3-6） | 画像入りの見本 | 両方 |
| AC-011 | ヘッダー・フッター（先頭だけ別・奇偶別）、ページ番号、用紙・余白・向き、段組み2・3段、セクション区切りが保存後の Word で同じ | `pagination_match`（表示）・`sections`（WR-M3-7） | 段組み・ヘッダーのある見本 | 両方 |
| AC-012 | 検索・置換（大文字小文字・単語・書式）、該当を順に選ぶ、置換を元に戻せる、変更履歴中は記録 | `find_replace`（WR-M3-8） | 自作 | 自動（変更履歴連携は AC-014 側） |
| AC-013 | 変更履歴の表示切替（すべて／変更後のみ）、1件・まとめて承諾・却下が Word と同じ結果 | `revisions`（WR-M4-1,2） | 変更履歴入りの見本（不明：見本リストに無い） | 両方 |
| AC-014 | 記録オンで作成者（設定、既定「るりあ」）と日時つきで記録、保存後の Word で変更履歴として見える | `revisions`（WR-M4-2）＋ Word | 自作 | 両方 |
| AC-015 | コメントの表示・追加・返信・解決・削除。保存後の Word で同じスレッド | `comments`（WR-M4-3）＋ Word | コメント入りの見本 | 両方（Word 側は手動） |
| AC-016 | 目次の作成・更新で見出しとページ番号が正しい。PAGE・NUMPAGES・日付は計算、それ以外は保存値 | `toc fields`（WR-M4-4）・`fields`（WR-M2-8） | 見出しスタイルのある見本 | 両方 |
| AC-017 | 脚注・文末脚注の追加と入れ替えで番号が振り直され、脚注はそのページの下（Word と同じ） | `footnotes`（WR-M4-5） | 脚注入り見本 | 両方 |
| AC-018 | .md の見出し・箇条書き・番号・表・コード・リンク・画像・太字・斜体が対応するスタイルで表示 | `formats`（WR-M2-3） | 自作 .md | 自動（表示の確かめ方は snapshot 推定） |
| AC-019 | .md 保存で要素が Markdown になり、書けない書式は警告。.md → 保存 → 開き直しで内容が同じ | `markdown_roundtrip`（WR-M4-6） | 自作 | 自動 |
| AC-020 | 見本10個を (a) 無変更保存 (b) 1か所変更保存しても Word が修復なしで開き、変えた所以外の部品・XML 要素が保たれる | `roundtrip`（WR-M1-7・WR-M5-1）。Word の修復有無は手動 | 見本10個 | 両方 |
| AC-021 | 2秒手を止めると本体に自動保存、控えは最新10個、書き込み中の強制終了で本体が壊れない | `autosave_atomic`（WR-M5-2）。強制終了の試験の作り方は不明 | 自作 | 両方（強制終了は手動寄り） |
| AC-022 | 見本10個を PDF に書き出す。画面と同じ割り、検索・コピーできる、目次と見出しが PDF のしおり | `pdf_export`（WR-M2-9）。**しおりの実装は PLAN に無い（WD-08）** | 見本10個 | 両方（pdftotext・pdfinfo で自動、しおりは手動も） |
| AC-023 | ⌘K / Ctrl+K で道具バーと右パネルの全機能を検索、該当が上位3件以内、Enter で実行。右パネルは選んだ物の設定だけ | `inspector command_palette`（WR-M3-9） | 不要 | 自動（見た目は手動） |
| AC-024 | 見出しクリックで移動、ドラッグで節ごと（次の同レベルまで）移動 | `outline_drag`（WR-M3-9）。ドラッグの実機確認は手動（推定） | 見出しのある見本 | 両方 |
| AC-025 | 200回元に戻す、外での変更を3秒で通知し選ぶまで自動保存停止、ダブルクリックで開ける（.docx/.docm/.doc/.rtf/.md）、無いフォントは代わりで表示して知らせる | `edit_undo`（WR-M3-1）・`external_change`（WR-M5-2）・フォント通知（推定 `formats`）。ダブルクリックは手動（Finder） | 無いフォントを指定した自作 | 両方 |
| AC-026 | zip 爆弾・XML 爆弾・パス操作・壊れたファイル20種（.rtf・.doc を含む）で落ちず「このファイルは開けません」。fuzz を含む | `security`（WR-M2-1）。fuzz は nightly（Sheets と同じ手順の前例、SH-M5-5s9） | 壊れたファイルは自作で作る（見本不要） | 自動（fuzz は夜間・手動寄り） |
| AC-027 | .docm のマクロは一度も実行されず、保存後も vbaProject 部品が残る | `formats`（WR-M2-2） | .docm 2個 | 自動 |
| AC-028 | 外部画像・リンク・テンプレ・フィールドの外部参照で、確認なしの通信と他ファイル読み取りが 0 件 | `fields external_refs`（WR-M2-8）。「通信0件」の測り方は不明 | 外部参照入りの自作 | 自動（通信の監視方法は不明） |
| AC-029 | 30p で文字入力から画面反映まで 16ms 以内（95 パーセンタイル）。後ろのページは入力を止めずに後から計算 | 入力の計測（PLAN M5-T03、計測ツールは不明）・`incremental_pagination`（WR-M3-2） | 30pages.docx | 自動（計測）＋手動（実機確認） |
| AC-030 | 30p を開いて全ページ表示時にメモリ 500MB 以下 | OS の計測ツール（PLAN M5-T03。手段は不明） | 30pages.docx | 両方（計測手段は不明） |
| AC-031 | 幅1280以上で3列、未満で左右のパネルを畳む。画面はダーク、ページは白 | `ui_layout`（WR-M2-6） | なし | 両方（配色の目視は手動・ui-reviewer） |
| AC-032 | 新規文書は A4 縦・既定に近い余白・本文 游明朝相当（無ければ Noto Serif JP） | 検証コマンドが無い（PLAN M3-T02 に紐づくが `text_input` のみ。WD-07） | なし（ただし Noto Serif JP は同梱されていない・後述） | 自動（既定値）＋フォント同梱が前提 |
| AC-033 | ⌘⇧R（Windows Ctrl+Shift+R）で 100ms 以内に閲覧モード。見出し一覧とページだけ、連続・見開き・ズーム・全文検索、文字を打っても変わらず自動保存しない、同じ操作で戻る | `reader_mode`（WR-M3-10） | なし | 両方（100ms の計測は自動・体感は手動） |
| POC-001 | 見本10個で8個以上はページ数と全改ページ位置が Word と完全一致、残りはずれ1行以内 | `pagination_match`（M1-T05 で記録） | 見本10個＋Word の改ページ位置 | 両方（Word の数字は手動で取得） |
| POC-002 | 見本10個すべて Word が修復ダイアログなしで開き、変更履歴・コメント・目次・フィールド・脚注の部品と XML 要素が消えていない | `roundtrip`（M1-T03）＋ Word の開き方（手動） | 見本10個（変更履歴・コメント・目次・脚注を含むもの） | 両方 |
| POC-003 | 30p を開いて1ページ目が M1 で1秒以内、入力から画面反映 16ms 以内（後ろのページは後で） | `bench-open` と入力計測（M1-T04） | 30pages.docx | 両方（M1 実機は手動寄り） |

補足:
- POC-003 は「16ms」の文に 95 パーセンタイルの条件が無い。AC-029 は有る（WD-11）。
- AC-001 の「5回中央値」と POC-003 の「1秒」は同じ計測か不明（WD-11）。
- 「Word と同じ」という判定（AC-006〜AC-017、AC-020）を自動で代替する手段（python-docx や LibreOffice での確認など）は**どの資料にも決まっていない（不明）**。Slides・Sheets では python-pptx・openpyxl・pdfinfo を使ったので、同じ考えを足す候補（推定）。

---

## 2. 食い違い・未決事項・G-20・依存

### 2-1. 食い違い（WD = Writer の差分。番号は本メモ内の参照用）

| ID | 食い違い | 根拠 | 影響・提案 |
|---|---|---|---|
| WD-01 | **版番号の付け方**: SPEC §11 と PLAN（冒頭 7行・M0-T01）は「VERSION は 0.1.0 から、M0 0.1.0 → M5 1.0.0」。一方 G-11 は既定の答え A（`VERSION` は1つ・いまは 1.5.5）。 | writer/SPEC.md:246、writer/PLAN.md:7・17、ROADMAP.md:559、`VERSION`＝1.5.5、Cargo.toml の workspace version 1.5.5 | 0.1.0 にすると VERSION が下がる。**最優先で決める**（G-11 を Writer 版の付け方に合わせて書き直すか、Writer 専用の番号を D-xxx で決める）。 |
| WD-02 | **ページ割りの置き場所**: SPEC §8（:188）と AS-003（:30）は「ppew-core に自作」、PLAN M1-T02（:39）は `ppew-wml/src/pagination/`。G-20 は PLAN 採用（既定）。 | writer/SPEC.md:30・188、writer/PLAN.md:39、ROADMAP.md:579 | G-20 の既定で仮決めする（後述 2-2）。 |
| WD-03 | **文字の配置の場所**: draft の CLAUDE は「文字の配置は ppew-core（parley）で行う」（CLAUDE.draft.md:38）。PLAN は ppew-wml で parley を使う（G-20 の既定）。 | CLAUDE.draft.md:38・ROADMAP.md:579 | G-20 を採ると draft の一行が破れる。WR-M0-2 で CLAUDE.md を直すときに一緒に決める。 |
| WD-04 | **担当の名前と持ち場**: ROADMAP WR-M0-3 は `writer-engine`（ppew-wml）と `writer-ui`（ppew-writer）。draft は layout-engineer・io-engineer・review-engineer・ui-engineer の4人（CLAUDE.draft.md:57-64）。ROADMAP WR-M1-4 のページ割りは `render`。リポジトリ CLAUDE.md §2 の render-engineer の持ち場は ppew-core の layout/chart/pdf のみ。 | ROADMAP.md:413・424、CLAUDE.draft.md:57-64、CLAUDE.md（§2 表 57 行目付近） | G-20 で ppew-wml にページ割りを置くなら、render の持ち場に ppew-wml/pagination を足す必要がある。WR-M0-3 の前に決める。 |
| WD-05 | **.docx の読み書きの場所**: SPEC §8（:187）は「ppew-ooxml（ooxmlsdk の WordprocessingML）」。PLAN M1-T01 は `ppew-wml/src/docx/`、M1-T03 は `ppew-wml/src/save/`。ROADMAP WR-M1-2 は ppew-ooxml を io が担当と書く。 | writer/SPEC.md:187、writer/PLAN.md:33・45、ROADMAP.md:422 | ppew-ooxml には WordprocessingML の読み書きが無い（後述 3）。ooxmlsdk は D-008 で保存には使わない方針。どこに置くか、どの担当が書くかを決める。 |
| WD-06 | **ppew-core / ppew-ooxml の依存の書き方**: SPEC §8（:194）は「git 依存」、SPEC §12 TBD-002（:266）は「ppew-slides リポジトリから git 依存」、draft（:15）も同じ。G-12 と D-001 では path 依存（`ppew-core.workspace = true`）。 | writer/SPEC.md:194・266、CLAUDE.draft.md:15、ROADMAP.md:563-569、DECISIONS D-001 | G-12 で読み替える。SPEC の文は改めて書き換えない限り古いまま。 |
| WD-07 | **AC-032 の検証が無い**: PLAN で AC-032 は M3-T02 に紐づくが、その検証コマンドは `text_input` だけ。ROADMAP WR-M3-3 も同じ。 | writer/PLAN.md:94・220、ROADMAP.md:451 | 「新規文書の既定」のテストを WR-M3-3 に足すか、別のタスクを作る。 |
| WD-08 | **AC-022 のしおり**: 検証にも実装にも PLAN・ROADMAP の項目が無い。ppew-core の PDF には outline（しおり）の仕組みが無い（pdf/mod.rs に無し）。krilla の API メモにも outline の記述が無い（docs/vendor/krilla/API-NOTES.md を grep して outline が 0 件）。 | writer/SPEC.md:130、writer/PLAN.md:78-79、ROADMAP.md:442（WR-M2-9）、crates/ppew-core/src/pdf/mod.rs | krilla の outline 対応を調べて、WR-M2-9 に足す（WR-M0-4 の vendor 取り込み時）。 |
| WD-09 | **AC-005 の「保存時に .docx で別名保存」**: どの手順にも無い。M2-T01 は読み込みだけ。 | writer/SPEC.md:113、writer/PLAN.md:63-65、ROADMAP.md:435-437 | 別名保存は保存機能（M5-T01 か WR-M2-2 の後）に足す。決めておく。 |
| WD-10 | **AC-025 のダブルクリックで開く**: 既定アプリの登録は PLAN M5-T02 が README に書くだけ（実行は人間。CLAUDE.draft 6章と同じ）。 | writer/SPEC.md:133、writer/PLAN.md:151-153 | 「開く」の受け口（Apple Events）を Sheets で何と作ったか確かめて、同じ形にする。 |
| WD-11 | **性能の条件の違い**: POC-003「16ms（95 パーセンタイルの指定なし）」と AC-029「16ms（95 パーセンタイル）」。AC-001「5回中央値」と POC-003「1秒」。 | writer/SPEC.md:68・109・137、writer/PLAN.md:68 | AC-029 の条件（95 パーセンタイル）に寄せる。計測ツールの仕様（何を押して何を見るか）は不明。 |
| WD-12 | **ベンチの bin 名**: PLAN M1-T04（:52）・SPEC §10（:226）は `bench-open`。ROADMAP WR-M1-8 は `writer-bench-open`。G-12 は `<app>-bench-open` を既定にする。 | writer/PLAN.md:52、writer/SPEC.md:226、ROADMAP.md:428、ROADMAP.md:563（G-12） | G-12 の既定どおり `writer-bench-open`（ppew-slides の `bench-open` と重ならないように）。PLAN の検証コマンドは直す。 |
| WD-13 | **ブランチ名**: SPEC §11（:245）は「1タスク1ブランチ」。draft（:94）は `m1-t01-safe-package` の例。リポジトリの CLAUDE.md 8章は `claude/<機能名>`、ROADMAP は `claude/<手順ID>`。 | writer/SPEC.md:245、CLAUDE.draft.md:94、CLAUDE.md §8（`claude/<機能名>`）、ROADMAP.md:0 章 | リポジトリの決まりに合わせる（draft の書き換え時に直す）。 |
| WD-14 | **draft の作業手順の書き間違い**: draft §4 の見本コマンドが `PPEW_FIXTURES=~/ppew-fixtures/sheets`（CLAUDE.draft.md:84）。draft の `docs/SPEC.md`・`docs/PLAN.md`（:7）は実際は `docs/writer/`。 | CLAUDE.draft.md:7・84 | WR-M0-2 の CLAUDE.md 作成で直す。 |
| WD-15 | **外での変更の選択肢**: SPEC §5 は「Slides と同じ」（SPEC.md:152）。Slides は D-075 で Sheets と同じ3つ（読み直す／このまま上書き／別名で保存）に揃えた。 | DECISIONS D-059(2)・D-075、writer/SPEC.md:152 | Writer は「3つ」を採る（D-075 の結果）。SPEC の「Slides と同じ」は3つを指すと読む。 |
| WD-16 | **PLAN の所々の検証が SPEC の AC と1対1でない**: AC-011（表示）に紐づく `pagination_match` は M2-T03 と M3-T05 に分かれ、AC-013 の「表示切替」は M4-T01 だけ。（全 AC-001〜033 は PLAN の対応表（PLAN.md:182-222）に載っていることを目で確認した。機械の確認は未実行） | writer/PLAN.md:182-222 | 細かい問題ではない。WR-M0 の段階で CHECKS に一覧化する。 |

### 2-2. G-20（ページ割りの置き場所）の判断材料
- 既定の答え（ROADMAP.md:579）: PLAN どおり `ppew-wml`（ppew-core の資料モデルは Slides 用なので）。
- 根拠（ppew-core 側の現状）:
  - `ppew-core/src/layout/text.rs:14-27` の `Para`・`Placed` は `pub(crate)`。段落の入り口は `TextBody`（Slides の model）で、`paragraph()`（text.rs:190-252）は `Paragraph`（model/mod.rs:661）と `RunProps`（model/mod.rs:686）を前提にしている。Writer の段落モデルを渡すには変換か、公開 API の追加が要る。
  - `layout/caret.rs:25-27` の `TextBoxLayout` は `placed` を隠している。行の情報を外に出す口が無い。
  - `docs/vendor/parley/API-NOTES.md:17-18` に `break_all_lines(Some(w))` と `layout.lines()` の使い方がある。改ページには行の高さが要るので、parley を直接使うのが一番早い。
- 選べる案:
  - A（既定）: `ppew-wml/src/pagination/` で parley を直接使う。ppew-core は変えない。`ppew-wml` に parley の依存を足す（workspace の parley を使う）。WD-03（CLAUDE の一行）と、WD-04（render の持ち場）を直す。
  - B: `ppew-core` に「段落を行に分けて行の高さを返す」公開関数を足す（公開 API の変更。CLAUDE 0 章でるりあ確認。shared_contract に Writer の確認を足す）。Writer と将来の PDF で共用できる。
  - 推奨: A で始め、2つ目のアプリ（PDF か Sheets の文字）が同じ行分けを要るようになったら B に移す（G-20 の「後で移す」と同じ）。

### 2-3. 未決事項（SPEC §12）
| ID | 内容 | 仮の値 | 状態 |
|---|---|---|---|
| TBD-001 | RTF の解析方法（使えるクレートが無ければ自作） | 自作（G-13 の (3)） | 調査は未了。WR-M2-4 の前に crate を検索（クレートの名前は不明） |
| TBD-002 | ppew-core を独立リポジトリにするか | ppew-slides から git 依存 | D-001 で path 依存に読み替え済み（WD-06） |
| TBD-003 | 第2段階以降の順番 | MVP 後 | 影響なし |

### 2-4. ROADMAP の Writer の手順と SPEC・PLAN のずれ
- WR-M0-1（:411）: 見本10個・30pages.docx・Word の改ページ位置を HANDOFF「待っていること」に書く → 見本は `~/ppew-fixtures/writer/` に無い（現時点で `~/ppew-fixtures` ごと無い）。
- WR-M0-4（:414）: pulldown-cmark・ECMA-376 の該当部分・互換性オプションの公式資料を `docs/vendor/` へ。現在の docs/vendor には gpui・ironcalc・krilla・office_oxide・ooxml-animation・ooxml-comments・ooxml-media・ooxmlsdk・parley だけ（pulldown-cmark も Word の資料も無い）。
- WR-M1-3（:423）: Word の改ページ位置。⏸ の手順（るりあの Word が要る）。届くまでは自作見本で仮の判定（G-14）。
- WR-M2-2（:435）: .doc に office_oxide を使う。**docs/vendor/office_oxide/API-NOTES.md は .ppt の内容だけ**（PptDocument。.doc の API は不明）。WR-M0-4 で .doc 用の資料を足す必要がある。
- office_oxide は既に ppew-ooxml（Cargo.toml:14）と ppew-sml（:17）が使う。Writer で使うなら workspace の依存に揃えるかを決める（不明）。
- office_oxide の上限（展開率 1000 倍、`set_max_*`）は ppew-core の Limits（展開率 100 倍、package/mod.rs:26-41）と違う。.doc は office_oxide の上限で読むことになるので、ppew-core の Limits と揃えるか決める（根拠: docs/vendor/office_oxide/API-NOTES.md の「上限」の行）。
- WR-M2-4（:437）: RTF の 🛑。G-13 の選び方で仮決め。
- WR-M5-5（:477）: `docs/WORD_PARITY.md` を作る（SPEC §3 の「同等」の判定。ROADMAP と PLAN の両方に出る）。

### 2-5. 依存（SPEC §8 の技術スタック）
| 依存 | SPEC の位置 | 現状（確認した範囲） | G-13 の扱い |
|---|---|---|---|
| gpui（rev 2de9e435）・gpui_platform | SPEC §8 | workspace の Cargo.toml に固定済み | 変更なし |
| parley 0.13.0 | §8 | workspace にある（complex-scripts 付き） | 使う（G-20 の A なら ppew-wml に依存を足す） |
| krilla 0.8.2 | §8（描画・PDF） | ppew-core が使う | 使う。しおり（outline）は未確認（WD-08） |
| ooxmlsdk 0.15.0 | §8（ooxmlsdk の WordprocessingML） | workspace にある。D-008 で保存には使わない | WD-05。読みに使うかを決める（不明） |
| office_oxide 0.1.17 | §8（.doc） | ppew-ooxml と ppew-sml が使う。.doc の API は vendor に無い | WR-M0-4 で資料を足す |
| pulldown-cmark | §8（Markdown 読み込み） | Cargo に無い。vendor に無い。版は不明 | WR-M0-4 で最新版を調べて報告（G-13） |
| RTF のクレート | §8「要確認」（TBD-001） | 調べていない | G-13 の選び方。見つからなければ自作 |
| encoding_rs 0.8.44 | 不記載（draft の .txt の Shift_JIS は必要） | workspace の依存（Sheets の CSV で使用） | 使う（新規の依存の追加ではない） |
| zip 9.2.2・quick-xml 0.41.0 | 間接 | workspace の依存 | 使う |
| 同梱フォント Noto Serif JP | SPEC §7・AC-032 | `assets/fonts/` は NotoSansJP-wght.ttf と OFL.txt のみ | 足す必要あり（フォントの追加。ライセンス OFL 1.1 は SPEC §7 に書いてある） |
| hayro（PDF 読み込み） | Writer では不要 | — | — |

---

## 3. 既存の部品（Writer で使えるもの・足りないもの）

### 使えるもの
| 部品 | 根拠（ファイル:行） | 使い方・注意 |
|---|---|---|
| 上限つき zip 展開（Limits 既定値・open_package_bytes） | crates/ppew-core/src/package/mod.rs:26-41（Limits）、:96・:105（open_package） | docx の読み込みに使える。既定の展開率は 100 倍。AC-026 の「ちょうど」と「1つ超え」のテストが必要 |
| 部品の読み（read_part / read_xml_part / part_names / resolve_target） | package/mod.rs:186-219、package/path.rs（resolve_target・normalize_part_name の export は package/mod.rs:13-15） | 外部の参照先を読まないことは resolve_target で判定する |
| XML の DTD 検査（check_xml） | crates/ppew-core/src/package/xml.rs:14 | docx の本文の DTD 拒否。shared_contract.rs:100-108 に「.docx の本文の DTD を断る」テストが既にある |
| 共用の契約テスト | crates/ppew-core/tests/shared_contract.rs:60-108（.docx の形の zip と外への target の拒否・DTD の拒否）、:137-140（A4 の縦横の混ざった PDF） | Writer の PLAN（M1-T01・M1-T03 の前）が落ちないように既存。Writer 用に足すものがあれば同じファイルへ |
| ooxml 保存の入口（save_unchanged・save_with_changes・save_with_parts_to_vec） | crates/ppew-ooxml/src/lib.rs:20-23（pub use）、save.rs:28-80 | 変えた部品だけ書き直し、他は raw_copy_file（save.rs 冒頭・D-008）。Package を受けるので Presentation 専用ではない。部品の追加・削除の入口は D-058（save_with_parts_to_vec）。一時ファイルに書いて差し替える（save.rs:24-27 の説明） |
| PDF 書き出し（export_pdf・render_pdf・一時ファイル→差し替え） | crates/ppew-core/src/pdf/mod.rs:87-101、:103 | DisplayList のページ列を受ける。Writer に使える。export_presentation（:72）は Slides 用 |
| PDF の文字（検索・コピー） | pdf/mod.rs:4（ToUnicode と部分埋め込みの説明） | AC-022 の「検索・コピー」の土台 |
| 描画命令（DisplayItem: Fill・Stroke・Image・Glyphs・Clip・Transform・Highlight） | crates/ppew-core/src/display_list/mod.rs:83-130 | 描画の中身は UI に書かない（CLAUDE 3 章）。Highlight は画面だけ（PDF に出ない。検索の当たり表示に使える） |
| フォントの代わり（resolve_family・substitutions） | crates/ppew-core/src/layout/fonts.rs:77-146、:15（BUNDLED_FAMILY = Noto Sans JP）、代替の表（:36-60、例: 游明朝 → Noto Serif CJK JP） | 無いフォントの通知（AC-025）に substitutions() が使える |
| parley の段落配置（考え方） | crates/ppew-core/src/layout/text.rs:190-252（paragraph）、:255（emit） | 改行（break_all_lines(Some(w))）・揃え・インデント・行の高さの使い方の見本。コードは Slides 型に結びついているので、そのまま呼ぶことはできない |
| 画面の部品（ppew-ui） | crates/ppew-ui/src/lib.rs:8-16 | button.rs・panel.rs・notice.rs・line_input.rs・theme.rs・command_palette.rs（search :56、Palette :77、view :122）・canvas（paint.rs・face.rs。D-053 で Slides と共用）・crash.rs（落ちたときの記録） |
| 自動保存・控え・外での変更（ppew-ui::files） | crates/ppew-ui/src/files.rs:19（DELAY 2 秒）、:21（KEEP 10）、:23（MAX_AGE 30 日）、:161（Status）、:189（MSG_CHANGED）、:237（Watcher）、:300（write_unless_changed）、:418（path_from_url） | Writer の AC-021 と AC-025 にほぼそのまま当てはまる。SPEC §6（控え 10 個・30 日）とも一致 |
| 検索の骨組み（ppew-core/search） | crates/ppew-core/src/search/mod.rs:83（find） | Slides 向け（Presentation 引数）。Writer は文書モデル用に書く。用途は確かめていない |

### 足りないもの（Writer が自前か、共用の追加が要るもの）
| 足りないもの | 根拠 | 判断が要る点 |
|---|---|---|
| WordprocessingML の読み（docx → 文書モデル） | ppew-ooxml/src にあるのは chart・pml（プレゼン）・ppt・raw・save・xml（crates/ppew-ooxml/src/lib.rs:5-12）。WordprocessingML は無い（grep で 0 件） | WD-05。raw.rs（XML の木）は `mod raw` で非公開（lib.rs:9）。Writer が使うには公開の追加（CLAUDE 0 章で確認） |
| WordprocessingML の書き（往復保存の書き手） | 同上。保存は generic だが部品の中身を作る人が要る | 変えた段落・表・脚注だけ書き直す作り（D-064・D-068 の Sheets と同じ考え）を Writer でも取る |
| 行の情報（行の高さ・行の範囲・禁則） | parley の lines() は使えるが、ppew-core の API に無い（layout/caret.rs:25-27、text.rs の Para は pub(crate)）。禁則処理（kinsoku）は ppew-core に無い（grep で 0 件） | WD-02・G-20。禁則は parley の行分けの設定で決まるかを確かめる（不明）。確かめるまでは仮の値 |
| 脚注・段組み・ヘッダーフッター・表の分割の規則 | ppew-core に無い（table.rs は Slides の表の当たり判定だけ） | 全部 Writer 側。規則の根拠は DECISIONS に（CLAUDE draft 39 行） |
| しおり（PDF の outline） | pdf/mod.rs に無い | WD-08 |
| Word のページ割りの資料（ECMA-376 の該当部分・互換性オプション） | docs/vendor に無い | WR-M0-4。資料が取れるかは不明 |
| Writer の文書モデル・編集操作（ppew-wml） | ppew-core の model は Presentation（model/mod.rs:632 の TextBody 等）、edit は Slides 用（ppew-core/src/edit/mod.rs・text_edit.rs・table_edit.rs） | Writer は ppew-wml に自分のモデルと編集を持つ（SPEC §8・PLAN）。CLAUDE 3 章の共用の型の変更は不要 |
| 見本（~/ppew-fixtures/writer/） | ディレクトリ自体が無い | WR-M0-1 で頼む（⏸ の手順。G-14 で自作見本で仮の判定） |
| 自作の見本（tests/fixtures/ の docx・doc・rtf・txt・md） | リポジトリ Writer 用には無い（Writer は別リポジトリ想定だったが D-001 で同じ workspace） | 自作で作る（python-docx・soffice などの使用は要決定。Sheets は scripts/make_fixtures.py を使った、Slides と同じやり方） |
| 同梱フォント Noto Serif JP | assets/fonts/ は NotoSansJP-wght.ttf と OFL.txt のみ（fonts.rs:12） | AC-032（本文は游明朝相当、無ければ Noto Serif JP）。足すとライセンス表記が要る |

---

## 4. Sheets の決まりで Writer にも当てはまるもの（DECISIONS D-037〜D-091 から）

| 決まり | 内容（要点） | Writer での当てはまり |
|---|---|---|
| D-037 | 着手（G-10）、G-11=A、担当を `.claude/agents/` に足す、実物の見本が無いときは自作見本で進み後で再判定（G-14） | WR-M0 の手順そのもの。`.claude/agents/` に writer-engine・writer-ui は無い（Sheets の sheets-engine・sheets-ui と同様に作る必要あり） |
| D-039 | PoC の判定は仮の合格（1.5.2）、個別の POC の未判定を残す | WR-M1-9 の「仮の判定でもよい」と同じ。Word の数字が来るまで仮 |
| D-041 | 画面の共通部品は ppew-ui。先回りで一式は作らない。Slides の振る舞いは変えない | Writer は ppew-ui の部品（ボタン・配色・コマンド検索・入力・パネル・通知）を使う |
| D-042 | mutants の印の範囲（関数全体）・座標や寸法の計算は純粋な関数に切り出す | ページ割りの計算（座標）はこの型で書く |
| D-043 | 元に戻すは UI 側の履歴でなく自前の `Edit` と履歴（200 回）で持つ | Writer の AC-025（200 回）に同じ形（ppew-wml::edit） |
| D-052 | mutants は保存・読み込みを変えたときだけそのファイルに絞る | Writer の save・docx 読み込み・formats に絞る |
| D-053 | Slides の canvas を ppew-ui に移して共用 | Writer の描画（DisplayList の描き）に使える |
| D-058 | `save_with_parts_to_vec(pkg, changes, removed)` で部品の追加・削除ができる | コメント・脚注の部品を足すときに使える |
| D-059 | 自動保存・控え・外での変更は ppew-ui::files に共通化。保存のバイト列は主スレッドで作る。.xls（元の zip が無い）は上書きせず自動保存を止める | AC-021・AC-025 に直接当てはまる。.doc・.rtf は同じ扱い（上書きせず別名保存）にする |
| D-061 | 元の zip が無いときは IronCalc の書き出しで新しいファイルを作る | .doc・.rtf・.txt から .docx への別名保存（WD-09）の仕組みの前例 |
| D-063 | 先頭バイトで形式を判定し、拡張子は補助に使う | .doc / .docx、.rtf の判定に同じ考えを使う |
| D-065 | 文字コードの置き換えで読んだファイルの上書きは断る（元の文字が失われるため） | .txt（Shift_JIS）で同じ危険がある。上書きを断る |
| D-067 | 共通化の置き場所は ppew-ui（GPUI に依存しない files.rs。ppew-core に移すのは後） | Writer は ppew_ui::files を使う。ppew-core に移さない |
| D-071 | 閉じるとき、書ける本は書いてから閉じ、書けない本は問いを出す | AC-021・AC-025 の「外での変更」「保存の失敗」の扱い |
| D-073 | 開く・読み直す前に、編集があれば必ず聞く。待つ間は「保存中…」 | Writer の ⌘O・読み直しの扱い |
| D-075 | 外での変更の選択肢を「読み直す / このまま上書き / 別名で保存」に揃える（Slides も直した） | WD-15。Writer は3つ |
| D-064・D-068 | 変えた部品（<cols>・書式など）だけ書き直し、他は元の XML のまま | AC-020（変えた所以外の部品と XML 要素を保つ）と同じ考え方。理解できない要素は Unsupported で保存を断る（D-066 の方針） |
| D-046 | 他のアプリから貼るタブ区切りの文字は利用者の入力と同じに扱う | Writer のペースト（AC-006）で文字だけ貼る場合の決め方の前例（Writer 用に決める） |
| D-080 | 編集のある新しい表は閉じる前に「別名で保存 / 保存せずに閉じる / やめる」を聞く | Writer の「新しい文書」（AC-032）で同じ扱い |
| D-081・D-083・D-091 | 件数・セル・ページの上限（超えたら断る）、計算スタックの上限、PDF の 1 万ページ・100 万セル | Writer の上限（AC-026・ページ割りの計算量・PDF の上限）の決め方の前例 |
| D-085・D-090 | 控えを to_bytes で詰める、保存の写しの費用を受け入れる（fork しない） | 自動保存の費用の判断の前例 |
| D-086・D-087 | AC-010 の「更新」を MVP の後へ回した。警告は開いたときに1回 | Writer で AC の一部を後へ回すときの前例（Writer で同じ決めをするかは未決） |
| D-089 | 印刷設定（改ページ・拡大縮小）は読む範囲を決めて足す | Writer の PDF（AC-022）の用紙・改ページの扱い |
| D-038・D-040 | 依存の版と理由を DECISIONS に残す。fork せず、足りない関数は自前 | pulldown-cmark・RTF のクレート選定（G-13）に同じ手順 |
| D-052 と docs/MUTANTS.md の印 | `// mutants: equivalent / untested — 理由` と一覧 | 同じ書式で使う |

---

## 5. 不明な点（るりあに確認が要るもの、または資料が無いもの）
1. 版の付け方（WD-01）。最優先。
2. ページ割りの場所（G-20 と WD-03・WD-04 の担当の持ち場）。
3. WordprocessingML の読み書きは ppew-ooxml か ppew-wml か（WD-05）。
4. pulldown-cmark の最新版・RTF のクレート（G-13）。WordprocessingML の公式資料（ECMA-376）と Word の互換性オプションの資料が取れるか（WR-M0-4）。
5. .doc（office_oxide）の API（vendor に無い）。
6. しおり（AC-022）・別名保存（AC-005）・AC-032 の検証の置き場所（WD-07〜09）。
7. 見本（~/ppew-fixtures/writer/）の中身とるりあの Word での改ページ位置（WR-M0-1、G-14）。
8. 「Word と同じ」の自動の代替（python-docx や soffice）を使うか。
9. 計測ツール（AC-029・AC-030 の計り方）。

## 6. 最優先で決めること（リードへ）
1. 版（WD-01）: G-11=A の `VERSION`（いま 1.5.5）と PLAN の 0.1.0〜1.0.0 は両立しない。
2. ページ割りの置き場所（G-20）と文字配置の原則（WD-03）・担当の持ち場（WD-04）を一緒に決める。
3. WordprocessingML の読み書きの場所と担当（WD-05）、office_oxide の .doc の資料（WR-M0-4）。
4. WR-M0-1 で頼む見本と Word の改ページ位置（⏸ を依存に置かないため、自作見本で仮の判定を先に）。
5. Noto Serif JP の同梱（AC-032）と、しおり（AC-022）を PLAN に入れるか。

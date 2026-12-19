# HANDOFF の一覧（仮決め・待っていること・未決・既知の問題）

いまの位置と次の順は `docs/HANDOFF.md`（30行以内）。ここは**増えていく一覧**で、足すのはこのファイル（2026-12-12 に HANDOFF.md から分けた）。手動確認待ちは `docs/PROGRESS.md`。古い記録は `docs/archive/`。

## 待っていること
- **コメントの位置（2026-12-09）:** PowerPoint の実物は `p188:pos` を持たず、単位は不明のまま。書いた .pptx を PowerPoint で開いて修復の案内が出ないか（空の cmLst を残す場合も）は手動確認待ち。
- **PDF の見本（2026-12-08、待たずに自作の見本で仮の判定）:** `~/forma-fixtures/pdf/` に、PDF 10個（文字・スキャン・フォーム付き・署名付きを含む）、100pages.pdf、日本語のスキャン PDF 3個、POC-003 の見本5個。Windows の文字認識は CI で動作を確認済み。日本語の精度は言語パックのある実機で要確認。
- **見本はそろった（2026-12-03、Mac の Excel・PowerPoint で保存、中身は架空）。置き場所は `~/forma-fixtures/`（`PPEW_FIXTURES=~/forma-fixtures`。作者欄に本名が入るのでリポジトリに入れない）。**
  - Slides（直下）: .pptx 10個（01_basic〜10_mixed）、50枚・約40MB の 50slides_large.pptx、コメント入りの comments_powerpoint.pptx（新しい形式・返信・解決済み・図形に付けたもの。作者は1人）。roundtrip は見本ありで 54 件すべて合格。
  - Sheets（`sheets/`）: Excel で保存した .xlsx 10個（01_sales〜10_inventory）・ピボット入り 11_pivot.xlsx・5000rows.xlsx、.xlsm 2個、.xls 3個、CSV 2個（UTF-8 BOM と Shift_JIS、=+-@ で始まる値入り）、TSV 1個（Shift_JIS）。calc_match は数式 25,305 のうち不一致 42（すべて 02_budget の日本語の名前、D-100）。
- 見本を使ってまだしていないこと（作業として残る）: コメントの見本を展開して p:ext の uri・pos の単位・作者の userId/providerId・部品名を docs/vendor/ooxml-comments/API-NOTES.md の6章に書く（資料の文字列は書かない）→ M8-T02c（書く、D-025）。名前の探す手間の予算（SmlLimits::max_name_work、D-097）・5000 行の再計算の速さ（AC-009）を実物で測り直す。POC-001・Sheets の見本待ちの AC を実物で判定し直す。
- **るりあの手作業で残るのは2つだけ:** (1) コメントの作者2人（別のアカウント名で PowerPoint を開き、comments_powerpoint.pptx にコメントか返信を1つ足して保存）、(2) Google スプレッドシートの書き出し .xlsx（`~/forma-fixtures/sheets/` に置く）。

| タスク | 状態 | メモ |
|---|---|---|
| M3-T01 編集操作と元に戻す | 完了 | `ppew_core::edit`（History・200回・Change の記録） |
| M3-T02 選択・移動・整列 | 完了（自動部分） | `ppew-slides/src/selection_transform.rs` |
| M3-T03 文字の編集と書式 | 完了（自動部分） | 土台 `layout::layout_text_box`・`edit/text_edit.rs`、画面 `text_editing.rs`・`viewer/text.rs`。IME は手動待ち |
| M3-T04 右パネル | 完了（自動部分） | 表・グラフのデータ表・レイアウトから追加・`Op::SetChartXValue` の追加 |
| M3-T05 コマンド検索 | 完了（自動部分） | |
| M3-T06 表の編集 | 土台完了 | `edit/table_edit.rs`・`layout::table_cell_at`。画面は T04、保存は M4-T01 |
| M3-T07 グラフの編集 | 土台完了 | `ppew_ooxml::chart_part_changes`・`set_chart_x_value`。画面は T04 |
| M3-T08 スライド操作 | 完了（自動部分） | レイアウトから追加は T04 でつなぐ。複製の保存方針 D-013 |
| M3-T09 閲覧モード | 完了（自動部分） | |

資料モデルに足したもの（M3）: `Presentation.layouts`・`Slide.layout`、表の `source`/`column_sources`、セルの余白・罫線、`hyperlink`。

## 仮決めしたこと（自走。るりあが後でまとめて見る。D-026）

自走中に 🛑 の既定の答えで決めたものを1行ずつ足す: 日付・手順 ID・決めたこと・D 番号・覆すときに直す場所。

- 2026-12-09 SL-M8-9・10: 新しい作者は同名の既存の作者を使い回す／コメントを全部消しても空の cmLst の部品は残す／deMkLst は a16:creationId のある p:sp だけ／読めなかった・形の違うコメント部品を変える保存は断る（D-121）。覆すとき: ppew-ooxml の save_pml/comments.rs。
- 2026-12-09 PD-M1-1n: PDF は hayro だけで開き、lopdf は保存・編集のときだけ（D-120）。覆すとき: ppew-pdfcore の load。
- 2026-12-09 PD-M1-1g: 監査の「高」は下見と描画前の検査で塞ぎ、別プロセスは後で（D-119）。覆すとき: 同上。
- 2026-12-09 PD-M1-2a: PDF は hayro でタイルを画像にして描く（D-117）。覆すとき: ppew-pdfcore の描画と ppew-pdf の page_view。
- 2026-12-09 SL-M8-7b: pos の無いコメントの印は図形かスライドの右上（D-118。SL-M8 はコメントの見本が届いたので G-01 により再開）。覆すとき: ppew-slides の comments_panel。
- 2026-12-08 PD-M1-1e: PDF の fuzz は crates/ppew-core/fuzz（D-116）。覆すとき: crates/ppew-core/fuzz。
- 2026-12-08 PD-M1-1b: hayro の展開の穴は受け入れて下見と guard で守る、別プロセスは条件つきの控え（D-115）。覆すとき: crates/ppew-pdfcore の load。
- 2026-12-08 PD-M1-1a: PDF の読み込みの上限（入力128MiB ほか、D-114）。覆すとき: crates/ppew-pdfcore の load/limits。
- 2026-12-08 PD-M0-1: PDF に着手、版は小さい番号・テストは各 crate（D-111）。覆すとき: DECISIONS D-111。
- 2026-12-08 PD-M0-4a: PDF は hayro（版固定・外側の上限）と lopdf（D-112）。覆すとき: crates/ppew-pdfcore。
- 2026-12-08 PD-M0-4e: PDF の OCR・画像・キーチェーン・署名の依存（D-113）。覆すとき: crates/ppew-ocr・ppew-pdfcore の Cargo.toml。
- 2026-12-08 SH-M5-6: Sheets は 1.6.2、MVP 判定（1.7.0）は ⏸ SH-M5-7（D-106）。覆すとき: ROADMAP SH-M5-7。
- 2026-12-08 WR-M0-1b: Writer のページ割りは ppew-wml（D-107）。覆すとき: crates/ppew-wml。
- 2026-12-08 WR-M0-1c: .docx の読みは ppew-wml、保存は ppew-ooxml の今の公開 API（D-108）。覆すとき: crates/ppew-wml。

- 2026-12-02 SH-M5-5s25: シート名は 255 バイトまでに戻す、名前の探す手間の予算は 20 億（最悪約 38 秒。2 億は普通の本を断るので捨てた。アドバイザーに確認、D-097 の直し）。実物の見本が届いたら測り直す。覆すとき: crates/ppew-sml/src/guard.rs。
- 2026-12-02 SH-M5-5s18: SmartArt の drawing が読めない・予算切れは警告 BrokenDiagram を足して開く（公開 API に足すだけ、D-098）。覆すとき: crates/ppew-ooxml/src/pml/mod.rs。
- 2026-12-02 SH-M5-5s21: Slides の XML の予算を読み込み全体・保存全体で1つ、ChartRef の Arc 化（公開 API）は見送り（D-094 の直し）。覆すとき: crates/ppew-ooxml/src/xml.rs。
- 2026-12-02 SH-M5-5s19: シート名・名前・Target の長さの断りをやめ量の予算に（D-097 の直し。シート名は 5s25 で 255 バイトに戻す予定）。覆すとき: crates/ppew-sml/src/guard.rs。

- 2026-12-01 SH-M5-5s6: PDF は 1万ページ・100万セルで断る、非表示の行列の書式は印刷しない（D-091）。覆すとき: crates/ppew-sheets/src/pdf_export.rs。
- 2026-12-01 SH-M5-4e3: 保存の写し save_copy の費用（最悪 約70ms）を受け入れ、保存は裏のスレッドで（D-090、アドバイザーに確認）。覆すとき: crates/ppew-sml/src/lib.rs。
- 2026-12-01 SH-M5-5r2b: 改ページは手動だけ・上限 1,026、fitToPage を足す（D-089）。覆すとき: crates/ppew-sml/src/print.rs。
- 2026-12-01 SH-M5-4c2: 広い範囲（65,536 セル以上）の書式は長方形で持つ、届かない操作はセルにしてから当てる（D-088）。覆すとき: crates/ppew-sml/src/edit/wide.rs。
- 2026-12-01 SH-M5-5r3: AC-010 の「更新」（外部ブックを読む）は MVP の後へ。保存済みの値・他を読まないは合格（D-086、アドバイザーに確認）。覆すとき: ROADMAP SH-M5-5r3・CHECKS AC-010。
- 2026-12-01 SH-M5-5r5: .xls・.csv の失われる物の警告は開いたときに1回（D-087）。覆すとき: crates/ppew-sheets/src/csv_open.rs。

- 2026-11-30 SH-M5-4d: 挿入削除の元に戻すの控えは to_bytes、落ちた本の文言は CALC_BROKEN_MSG（D-085）。覆すとき: crates/ppew-sml/src/edit.rs。
- 2026-11-30 SH-M5-5s4b: 深い再帰の操作を呼ぶたびに on_calc_stack で包む、落ちたら編集と保存を断る（D-084）。覆すとき: crates/ppew-sheets/src/sheet_view.rs。
- 2026-11-30 SH-M5-5s4: 数式の演算子は 1,024 まで（超えたらファイルごと断る）、64MB のスタックの入口 on_calc_stack、検索は非表示のシートを飛ばす（D-083）。覆すとき: crates/ppew-sml/src/guard.rs。
- 2026-11-30 SH-M5-5s3: ピボットの写した文字は max_cells×16 バイトまで、巨大な location は飛ばす（D-081）。覆すとき: crates/ppew-sml/src/pivot/mod.rs。
- 2026-11-30 SH-M5-5u6b: 全部非表示なら全部見せる、見える1枚は削除を断る（D-082）。覆すとき: crates/ppew-sheets/src/sheet_tabs.rs。
- 2026-11-30 SH-M5-5u2b: 新しい表は file なし「無題」、保存まで自動保存なし、編集ありなら閉じる前に聞く・開くは断る（D-080）。覆すとき: crates/ppew-sheets/src/save_view.rs。
- 2026-11-30 SH-M5-5u3c: 保存の式は IronCalc の to_excel_string（_xlfn.）、CEILING の _xlfn. は外す、知らない関数の 1x1 動的配列は普通の式（D-079）。覆すとき: crates/ppew-sml/src/fn_case.rs。
- 2026-11-30 SH-M5-5u3b: 未対応の関数は大文字に戻し AGGREGATE だけ _xlfn.、入力した未対応の関数は FrozenKind::Typed の印（D-078）。覆すとき: crates/ppew-sml/src/fn_case.rs。
- 2026-11-30 SH-M5-1f2: 新しいピボットは保存で部品を足す、元シート名の変更はキャッシュの sheet を追う、ピボットのある本の行列挿入削除は断るまま（D-077）。覆すとき: crates/ppew-sml/src/pivot/write.rs。
- 2026-11-30 SH-M5-1f1: 変えたピボットは表とキャッシュだけ書き直し、rowItems・colItems を外して refreshOnLoad で Excel に作り直させる（D-076）。覆すとき: crates/ppew-sml/src/pivot/write.rs。
- 2026-11-30 SH-M5-2b: Slides の外での変更の選択肢を Sheets の3つに揃え、slides/SPEC.md の AC-020 の文言を直した（D-075）。覆すとき: crates/ppew-slides/src/external.rs。
- 2026-11-30 SH-M5-1e3: 条件付き書式は変えたシートだけ書き直し、同じ規則は元の XML、x14 を変えたら断る、新しいデータバーは 2007 の形（D-074）。覆すとき: crates/ppew-sml/src/cond_save.rs。
- 2026-11-30 SH-M5-5u8b: ⌘O・読み直す前に書いていない編集を聞く（読み直すは同じ場所へ書かず必ず聞く）、文言は仮（D-073）。覆すとき: crates/ppew-sheets/src/autosave.rs。
- 2026-11-30 SH-M5-1e2: 入力規則は変えたシートだけ書き直し、変えていない・読めない規則は元の XML のまま、x14 の規則を変えたら断る（D-072）。覆すとき: crates/ppew-sml/src/view_save.rs。
- 2026-11-30 SH-M5-5u8: 閉じるときは書いてから閉じる、書けない本は「別名で保存 / 保存せずに閉じる / やめる」を聞く（文言は仮）（D-071）。覆すとき: crates/ppew-sheets/src/autosave.rs。
- 2026-11-30 SH-M5-5u7: 道具バーから表示形式と値・書式の貼り付けのボタンを外した（幅 1280 に収める。コマンド検索からは使える）（D-070）。覆すとき: crates/ppew-sheets/src/ui_layout.rs。
- 2026-11-30 SH-M5-1e1: 枠の固定・フィルター・並べ替えの保存の決め（sortState は残す、_FilterDatabase は触らない、sheetView 2つ以上は断る）（D-069）。覆すとき: crates/ppew-sml/src/view_save.rs。
- 2026-11-30 SH-M5-1d: 書式の保存は元の xf を写して足すだけ、元の番号はそのまま使う（D-068）。覆すとき: crates/ppew-sml/src/style_save.rs。
- 2026-11-30 SH-M5-2: 共通化は ppew-ui の files のまま済み（ppew-core へ移さない）、Slides の外での変更の選択肢を SH-M5-2b で Sheets に揃える（D-067、アドバイザーに確認）。覆すとき: crates/ppew-ui/src/files.rs。

- 2026-11-29 SH-M4-1: グラフの表示のため ppew-ooxml に read_chart_part・SeriesRefs、ppew-core に ChartKind::Area と描画の公開の入口を足す（D-051、アドバイザーに確認）。覆すとき: ppew-ooxml/src/chart.rs・ppew-core/src/chart/。
- 2026-11-29 SH-M4-1g: Slides の canvas を ppew-ui に移して Sheets と共用、ppew-ui が ppew-core に path 依存（D-053、アドバイザーに確認）。覆すとき: crates/ppew-ui/Cargo.toml。
- 2026-11-29 SH-M4-3: 上限超え・壊れたピボットは飛ばして警告、上限は SmlLimits の既存の欄、フィルターの item は並びの位置（D-054）。
- 2026-11-29 SH-M4-4: compact 属性なし＝コンパクト形式、見出しは日本語版 Excel の文言、更新は見出しの名前で対応、行列の挿入削除の後の更新は断る（D-055）。
- 2026-11-29 SH-M4-5: Σ値は動かせない・値の名前は「合計 / 列名」・数値なら合計それ以外は個数・値の箱からは移す・フィルターは1項目か(すべて)（D-056）。
- 2026-11-29 SH-M5-3: 自動保存の共用部品を ppew-ui の files に、外での変更の選択肢は Sheets の3つ（Slides と食い違い、後で揃える）、.xls は上書きしない（D-059）。
- 2026-11-29 SH-M4-6: ピボットの作成を SH-M4-7a・7b として M4 に足し、版上げはその後。ピボットの保存は SH-M5-1 に（D-060）。
- 2026-11-29 SH-M5-3b: 元の zip の無い .xlsx は IronCalc の書き出しで、PPEW だけの中身があれば断る（D-061）。
- 2026-11-29 SH-M4-7a: ピボットの作成の形・名前・置き場所（D-062）。
- 2026-11-29 SH-M5-3c: CSV の開き方・上書き・切れた CSV は上書きを断る（D-063）。
- 2026-11-29 SH-M5-1a: 幅・高さ・非表示の保存の書き方、自動の高さは customHeight なし（D-064）。
- 2026-11-29 SH-M5-3e: 置き換えて読んだ CSV の上書きは断る、UTF-16 は入れない（D-065）。
- 2026-11-29 SH-M5-1b: 古いシート名の式を書き直せない（CDATA・コメント入りなど）ときは保存を断る（黙って残すと #REF!）。
- 2026-11-29 SH-M5-3e2: 文字コードの欄の初期値は EUC-JP（UTF-8・Shift_JIS は判定で既に試した）、区切りの選択とプレビューは入れない（SPEC 5章は文字コードだけ）。
- 2026-11-29 SH-M4-2b: 新しいグラフは範囲の右に1列あけ 8列×15行（TwoCell）、道具バーの「グラフ」は棒、Backspace もグラフを消す、押された状態の種類は押しても当てない（横棒・積み上げの書式を守る）。
- 2026-11-29 SH-M4-2a: グラフの編集のデータ範囲の形・軸のタイトルの決め方ほか（D-057）。SH-M4-2c: ppew-ooxml に部品の追加・削除ができる保存の入口を公開（D-058）。
- 2026-11-29 SH-M3-10a: 条件付き書式は IronCalc の API、入力規則は PPEW が XML から読み写しで判定（D-050）。覆すとき: ppew-sml/src/edit/cond.rs・validation.rs。
- 2026-11-29 SH-M3-9a: ワイルドカードは自前、置換は入力し直しと同じ、SetInputsInBook を足した（D-049）。覆すとき: ppew-sml/src/edit/find.rs。
- 2026-11-29 SH-M3-8a: 並べ替え・フィルターは ppew-sml に自前、フィルターの状態は PPEW 側（D-048）。覆すとき: ppew-sml/src/edit/sort_filter.rs。
- 2026-11-29 SH-M3-7a: オートフィルは IronCalc の auto_fill を使わず自前（D-047）。覆すとき: ppew-sml/src/edit/autofill.rs。
- 2026-11-29 SH-M3-6a: 他のアプリから貼るタブ区切りの文字はセルの入力と同じ（= で数式）。参照のずらしは ppew-sml で数式の木を書き直す（D-046）。覆すとき: ppew-sml/src/edit/clipboard.rs。
- 2026-11-27 SH-M3-5a: 行・列の挿入削除の元に戻すはブック全体の控え、参照の縮め・名前の移動・定数の置き直しは ppew-sml で（D-045）。覆すとき: ppew-sml/src/edit.rs。
- 2026-11-27 SH-M3-4a2: 数値の表示の丸めは ppew-sml で先に丸めて Excel と同じに。TEXT 関数の偶数丸めは既知の差（D-044、アドバイザーに確認）。覆すとき: ppew-sml/src/round.rs。
- 2026-11-27 SH-M3-1: Sheets の元に戻すは IronCalc の UserModel を使わず自前の履歴（D-043）。保存の original は開いた時のバイト列を渡し続けること（画面の配線で）。覆すとき: ppew-sml/src/edit.rs。

- 2026-11-29 SH-M5-1a3・1c: 列の幅の単位・行列の挿入削除の保存（D-066）。覆すとき: crates/ppew-sml/src/layout_save.rs。
- 2026-11-23 SH-M2-7: IronCalc は fork しない、足りない関数は実物の見本待ち（D-040）。覆すとき: DECISIONS D-040。
- 2026-11-23 SH-M1-7: Sheets の PoC は仮の合格（1.5.2）、実物の見本で判定し直す（D-039、アドバイザーに確認）。覆すとき: ROADMAP SH-M1-2。
- 2026-11-23 SH-M0-4: 依存は ironcalc 0.9.1・csv・encoding_rs（D-038）。覆すとき: crates/ppew-sml/Cargo.toml。
- 2026-11-23 SH-M0-1: Sheets に着手、Sheets の節目は小さい番号（1.5.x）、MVP で真ん中を上げる（D-037）。覆すとき: DECISIONS D-037。
- 2026-11-23 SL-M10-14: Slides は 1.5.0 で M10 まで、2.0.0 は M8 の保存の後（D-036）。
- 2026-11-23 SL-M10-2: Picture.media を足す（公開 API、D-034）。
- 2026-11-23 SL-M9-10b: TransitionKind に出典で確かめた種類を足す、p14・p15 は Other（D-031）。
- 2026-11-26 SH-M2-12: mutants の印は関数全体に掛かる（impl 全体には掛けない）。関数全体の untested でも計算は切り出してテスト（D-042、アドバイザーに確認）。覆すとき: docs/MUTANTS.md「grader の手順」2。
- 2026-11-26 SH-M2-12: 1.5.3（Sheets M2）。未完: 手動の改ページと「高さを N ページに」、実物の見本での判定（アドバイザーに確認）。
- 2026-11-23 SL-M10-13: M10 は 2.0.0 でなく 1.5.0（D-035。AC-041・043 のコメント保存が見本待ちで未達）。Windows は動画・音声を再生しない（D-033）。覆すとき: D-035。
- 2026-11-23 SL-M9-15: 1.4.0（D-032）。Spin は未描画・モーションパスの単位は仮定・M8 の保存は見本待ち。覆すとき: D-032。
- 2026-11-23 SL-M7-2・3: mutants の equivalent を2件とも取り下げてテストで殺した（D-027、アドバイザーに確認）。覆すとき: 該当テストと docs/MUTANTS.md。
- 2026-11-23 SL-M9-11: スライドショーで強調の回転（Spin）はまだ描かない（paint_layer が回転できない。値は計算済み・テスト済み。shortcut 印）。切り替えの形状系（Circle・Diamond・Checker など）は近似。PowerPoint との比較は手動確認待ち。
- 2026-11-23 SL-M9-2: 公開 API を足した（D-030）。EffectKind は動作の要素から決める。属性が未確認の切り替えの種類は io が確かめてから足す。
- 2026-11-23 SL-M9-1: G-02 の出典を ooxmlsdk から Microsoft Learn の公開ページに替えた（D-029。ooxmlsdk のソースが Mac に無い）。verb・cmd は実行しない。
- 2026-11-23 SL-M8-8: G-01=A（D-028）。M8 の書く部分（SL-M8-9〜13）は見本待ちで ⏸、M9 へ。M9 が 1.4.0 になる（PLAN は 1.5.0）。`p:pos` の単位が分かったら直すのは ppew-ooxml の読み込みだけ（ui の marker_emu は触らない）。

## るりあに確認すること（未決）
- D-134: SPEC:148 は「編集の前に権限パスワードを求める」だが、暗号化した PDF は聞かずに「署名・編集できません」と出す。推奨はこのまま断り SPEC を直す。
- 書記素の境目は ppew-ui/line_input.rs で近似（結合文字・濁点・肌の色・ZWJ・国旗）。本格的にするなら unicode-segmentation（Cargo.lock に既にある 1.13.3）を ppew-ui の依存に足す（依存の追加なので未実施。shortcut 印あり）。
- `target/` が大きい（2026-11-26 に 32GB → 21GB に掃除）。`Cargo.toml` の `[profile.dev] debug = "line-tables-only"` でさらに減らすか（未回答。入れるとデバッガで変数が見えにくくなる）。
- mutants を夜だけ全コアで回すか（2026-11-29: 常に 6 コアまでと決まった）。
- AC-009 の再計算の速さ: テスト recalc_cost_is_small は 200ms・10列の見本で、SPEC の「5,000行で100ms」はまだ測っていない（実物の見本で SH-M5-4 で測る）。

- 台帳がまだ旧形式（README の表だけで `projects/ppew/project.toml` が無い）。version-registry スキルの手順では勝手に変換しない。移行するか。
- 使い終わったリモートブランチを消せない（エージェントのプロキシが削除を 403 で断る）。`claude/upbeat-johnson-30v54k`・`claude/sharp-thompson-p6di3a`・`claude/mutants-missed`・`claude/m4-*`・`claude/mvp-*`・`claude/v1.0.0` などは GitHub の画面から消してもらう。
- 画像の切り抜きの段階の食い違い（PLAN:124 は M2、SPEC:53 は第4段階）。
- 新しく足した文字のフォント: いまは実際の名前（例 ＭＳ Ｐゴシック）で保存し、テーマを替えても追従しない。テーマ参照（+mn-lt）のまま持つには ppew-core / ppew-ooxml の公開 API の変更が要る。

## 既知の問題・メモ

- Sheets の既知の差（2026-12-02、SH-M5-5s13）: IronCalc の `&` の連結は 32,767 字を超えた文字を作る（REPT 2つで 60,000 字）。直すには IronCalc の fork が要る（D-040 で fork しない）。入力規則のリストで名前の中身が `Sheet1!$C$1:$C$1048576` だと候補が出ない（前から。IronCalc が列まるごとに書き換えている可能性、未確認）。

- Sheets の既知の差（2026-11-27、SH-M3-5b）: 幅・高さの 0 は断る（隠すのは非表示の操作）、削除したシートへの参照は `=#REF!`（Excel は `=#REF!A1`）、シート名の全角半角を同じとみなさない、テーブルの構造化参照は IronCalc で評価できず名前変更・削除での追従も未確認。列・行全体の書式はブックの既定の書式を元にするよう直した（前は IronCalc の Inter 12pt）。
- Sheets の既知の差（2026-11-27、SH-M3-5a）: 指していたセルを消した名前の定義は #REF! でなく #NAME?、行列の挿入削除でコメント・XML から読んだ印刷設定が動かない、テーブルは未確認、`A1:INDEX(...)` の範囲は縮めない。書式 `@` のセルに 00123 を入れると数値 123 になる（Excel は文字のまま。前からの不具合）。
- Sheets の既知の制限（2026-11-27）: IronCalc 0.9.1 は XNPV(1,2) などの評価で panic する。入力・元に戻すでは受け止めて前に戻すが、戻した後の計算でも落ちると以後の編集を断る（History.broken）。計算で必ず落ちる数式を含むファイルは、別のセルを先に編集するとそこで編集できなくなる（そのセル自体を先に直せば直る）。印の後の保存はまだ止めていない（SH-M5-1 で断る）。
- Sheets の既知の不具合（2026-11-26、未修正・M3 で）: 幅 0（隠れた）列の空のセルが、右隣が空のとき右へはみ出して空白の四角として描かれることがある（`sheet_view.rs` の plan_grid。移す前からある）。
- 共有の target で worktree を並列にすると、古いテストのバイナリが使われ件数が合わないことがある。検証の前に `touch crates/*/src/lib.rs crates/*/tests/*.rs`。

- ディスクが少ない（約8GB）。`target/` が肥大しやすいので、`CARGO_PROFILE_DEV_DEBUG=0` を使い、足りなければ `target/debug/incremental` を消す。cargo mutants は `--jobs 1` と範囲の絞り込みで。
- レイアウトから追加・変更で日付・フッター・番号のプレースホルダも空の枠で入る（PowerPoint と違う。edit の判断待ち）。
- fuzz は stable に入らないので、回すときはこのコンテナに `rustup toolchain install nightly --profile minimal` と `cargo install cargo-fuzz` を入れて `cargo +nightly fuzz run <入口>`（入口: open_package・load_pptx・open_ppt。open_ppt は ASan なし・`-fork=3` で。詳しくは `crates/ppew-core/fuzz/Cargo.toml` の先頭）。2026-11-21 に3つとも問題なし。

- 行間（100%）を「フォントの高さ × 倍率」で計算しており、PowerPoint より広い可能性（POC-001 で比べる）。
- 未知のプリセット形状は四角形で代用（M2-T01 で見本の崩れが目立つものから足す）。
- office_oxide で .ppt の図形の位置が取れるかは未確認（M2-T05 の最初に確かめる）。
- office_oxide は quick-xml 0.42、ooxmlsdk は 0.41 を使う（導入時に2版並ぶ）。
- クラウドのコンテナで ppew-slides をビルド（check.sh）・画面を出すには `apt-get update` のあと `libxkbcommon-dev libxkbcommon-x11-dev mesa-vulkan-drivers` が要る。Xvfb で `DISPLAY=:99` にしてスクリーンショットで確かめられる。
- 自作の見本は `python3 scripts/make_fixtures.py`（python-pptx）で作り直せる。

## 2026-12-12 PDF M1 の仮の方式（自走、D-125）
- 7b `text_edit::edit_block`: 折り返しは parley でなく埋め込みフォントの送り幅（hmtx）で貪欲に行う（カーニング・禁則なし）。parley に寄せるなら ppew-core に「文字列と幅から行を返す」公開関数が要る。回転ページ・MediaBox 原点が (0,0) でないページ・フォーム XObject 内の文字は Unsupported。
- 5b `sign::verify_signatures`: 信頼する根を渡さない版は常に「確認できない」。有効を出すには `verify_signatures_with_roots`。UI が OS の信頼の一覧につなぐ手順は後続。証明書の有効期間と失効は見ない。
- 5a: 見た目の文字は Helvetica（日本語の名前は CMS に入るが見た目には出ない）。署名値の入れ物は固定 12 KiB。
- 2026-12-14 10b の監査（D-126）: 中-1・中-2・低-1〜4 は直した（PR #119）。**残し**: 中-3 署名者の証明書の CA の資格・有効期間・失効を見ない（UI は「署名者の信頼を保証しない」文言に。PD-M4-2c）、低-5 OCR に渡す画像の画素数・待ち時間の上限は呼び出し側（pdf-ui）が守る（OCR 画面で）。穴の中身の不一致は統合テストで作れず、ユニットテスト `hole_matches` で固定。
- 2026-12-14 PDF M2（D-128 ほか）: (1) パスワードで開いた PDF はしおりを読まない（lopdf にパスワードを持ち越さないため。直すなら pdfcore に復号済みの文書から読む入口が要る。PD-M2-9 の前に仮決めして直す）。(2) 権限パスワードの通知（5c）は状態機械とテストまで。編集の操作が入る M3 でつなぐ（`Purpose::Owner`）。(3) 高倍率の描画は `render_page` の画素数上限（24M）で倍率を下げて引き伸ばす。見えている部分だけのタイル描画（`render_tile`）は未配線（性能の手順で）。(4) 5c のパスワード欄 `LineInput` は打鍵中の古い領域を zeroize できない（コードに `shortcut:`）。
- 2026-12-14 PDF M2 の監査（PD-M2-9b・9c、指摘は PR #143・#144 で修正済み）の残り: 9b の既知（M3 以降）＝⌘K・開く/結合・サムネイル・道具ボタン・右パネル。9c の未対応＝hayro の `Vec<u8>` 値渡しの複製、L-6 パスワードの IME 経由のコピー。

- 2026-12-14 PD-M3-2f 必要な変更（pdf-engine）: ppew-pdfcore にページの回転・MediaBox（原点・大きさ）を返す公開関数が無く、画面は回転 0・原点 (0,0) で渡している。回転や原点つきの PDF では注釈の位置がずれるので、関数が出たら `page_geom`（ppew-pdf main.rs）につなぐ。→ 済み（PR #213・#216）。
- 2026-12-14 PDF M3 の既知の限界（PD-M3-5a）: (1) パスワード付き PDF のフォームは読めない。(2) `save_changes` 経由のフォーム欄は Unsupported（画面は save_form_values を直に呼ぶ）。(3) 文字とスタンプの新規は save_changes が Unsupported。(4) ページ回転・MediaBox の公開関数が無く、画面は回転 0 固定。(5) 署名欄を選ぶ入口と文字ブロックの編集画面が未配線（4a の dead_code）。(6) ラジオ・リストボックスの外観は簡易（ラジオは ON の名前が出るまで選べない）。(7) 元の PDF にある注釈の選択・編集は未対応（3a の読み込み後）。(8) フォームのある PDF では Tab がリンク選択に使えない。
- 2026-12-14 PD-M3-5b（ui-reviewer の指摘のうち直さなかったもの）: (7) フォーカスの見た目（道具・欄・リンクの枠の統一）、(9) 案内の追加（空の状態・初回の説明）、(10) 道具の1キーショートカット、(12)〜(15) 低の指摘。いずれも後で。直した分の限界: 控えは「開いた時点の写し」を保存の初回だけ同じフォルダの `<名前>.bak`（あれば `.bak.2`…）に置く暫定で、SPEC AC-021 の「アプリのフォルダの backups/ に最新10個・30日」は PD-M5-2（自動保存）で置き換える。保存後の開き直しに失敗した場合、画面の注釈の状態はそのまま残るので再保存すると二重になりうる（開き直しを促す文言のみ）。⌘Q は gpui に標準の終了の経路が無いため、このアプリのキーで同じ確認に通す（Dock の終了・ログアウトでは確認が出ない）。
- 2026-12-14（M4 途中）: 1b の既知の限界＝署名の画像は矩形の左40%に置く簡易版・署名欄のクリックは `sign::list_signature_fields`（#182）の配線がまだ・最近の証明書は設定に未保存・ドラッグ中の枠表示なし（署名欄の配線は PR #216、枠は PR #217 で済み）。2b の限界＝置いた後の移動/拡縮なし（削除して置き直し）・置くには保存済みが必要。3a/3b の限界＝/StructTreeRoot・PageLabels は捨てる、結合は /Names・OpenAction を持ち込まない。4a の限界＝フォントは同梱 NotoSansJP のみ（元フォントの再利用・太字/斜体なし）。`docs/vendor/gpui/API-NOTES.md` に credentials API（`App::write_credentials/read_credentials/delete_credentials`）が未記載。mutants の照合は run と同じコミットを checkout して行う（行番号ずれで誤判定するため）。

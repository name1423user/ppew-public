# WordprocessingML 要点メモ（WR-M0-4b、2026-12-08 調べ）

出典の略号
- **X:n** = python-docx が持つ WML スキーマの写しの n 行目（ECMA-376 の原本そのものとは照合していない）
  https://raw.githubusercontent.com/python-openxml/python-docx/e45454602b53e8e572b179ccf1c91093ec9f4ed7/ref/xsd/wml.xsd
- **L** = https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.（クラス名小文字）
- 名前空間 `w` = `http://schemas.openxmlformats.org/wordprocessingml/2006/main`（X:10。Strict の名前空間は未調査）

## 段落・ラン
- `body` = ブロック要素の並び＋末尾の `sectPr`（X:3411）
- `p` = `pPr?` ＋ 内容（X:2237）。内容は `r`・`hyperlink`・`fldSimple`・`sdt`・`smartTag`・`customXml`・`dir`・`bdo`・`subDoc`・変更履歴・範囲の印
- `pPr`（X:1098）: `pStyle keepNext keepLines pageBreakBefore framePr widowControl numPr(ilvl,numId) pBdr shd tabs kinsoku wordWrap overflowPunct topLinePunct autoSpaceDE autoSpaceDN snapToGrid spacing ind contextualSpacing jc textDirection textAlignment outlineLvl` ほか。さらに `rPr`（段落記号）・`sectPr`・`pPrChange`
- `spacing`: `@before @after @beforeLines @afterLines @beforeAutospacing @afterAutospacing @line @lineRule(auto|exact|atLeast)`
- `ind`: `@start @end @left @right @firstLine @hanging` と各 `*Chars`
- `r` = `rPr?` ＋ `t delText br tab cr sym drawing pict object fldChar instrText delInstrText footnoteReference endnoteReference commentReference footnoteRef endnoteRef annotationRef ruby ptab noBreakHyphen softHyphen lastRenderedPageBreak` ほか（X:1743）
- `rPr`（X:1819）: `rStyle rFonts b bCs i iCs caps smallCaps strike dstrike vanish color spacing w kern position sz szCs highlight u shd vertAlign em lang eastAsianLayout` ほか
- スタイル: `style` は `basedOn next link pPr rPr tblPr trPr tcPr tblStylePr` を持つ（X:3232）。既定は `docDefaults`（`rPrDefault`・`pPrDefault`）

## 改ページ
- `br @type = page | column | textWrapping`（＋`@clear`）（X:1665）
- `pageBreakBefore`、セクション区切り（下記）
- `lastRenderedPageBreak` はランの中の空要素（X:1743）。どれだけ信用できるかは未調査
- `keepNext`: 次の段落と同じページに（少なくとも一部を）置く。連続指定はひとまとまりになり、1ページに収まらないときは新しいページから始めて流す。どの階層にも指定がなければ無効（L keepnext）
- `widowControl`: 1行だけがページに取り残されるのを防ぐ。**どの階層にも指定がなければ有効**。止めるには `w:val="off"`（L widowcontrol）
- `keepLines`: 段落内で改ページしない指定（要素は X:1098。細部の規則は今回未取得）
- ON/OFF 要素は省略時、スタイル階層の値を引き継ぐ（L keepnext・widowcontrol）

## 表
- `tbl` = 範囲の印・`tblPr`・`tblGrid`・行（X:2531）
- `tr` = `tblPrEx? trPr? tc*`。`trPr`: `cantSplit trHeight tblHeader gridBefore gridAfter wBefore wAfter jc hidden tblCellSpacing`（X:2389）＋ `ins del trPrChange`
- `tc` = `tcPr?` ＋ ブロック要素。`tcPr`: `tcW gridSpan hMerge vMerge tcBorders shd noWrap tcMar textDirection vAlign hideMark`（X:2320）
- `tblHeader`: その行を表がまたぐ各ページの先頭で繰り返す。複数行可。**先頭行から途切れず続く行だけ有効**。省略時は繰り返さない（L tableheader）

## セクション・段組み・ヘッダーフッター
- `sectPr` は区切りの最後の段落の `pPr` 内、最後のセクションは `body` の末尾（X:1098 付近の CT_PPr、X:3411）
- 中身（X:1607）: `headerReference footerReference footnotePr endnotePr type pgSz pgMar pgBorders lnNumType pgNumType cols vAlign titlePg textDirection docGrid` ほか＋ `sectPrChange`
- `type`: `nextPage | nextColumn | continuous | evenPage | oddPage`
- `pgSz @w @h @orient @code`、`pgMar @top @right @bottom @left @header @footer @gutter`（全部必須）
- `docGrid @type @linePitch @charSpace`（日本語の行送りに関係する見込み。計算規則は不明）
- `cols @num @space @equalWidth @sep`、子 `col @w @space`（X:1543）
- `headerReference`/`footerReference`: `@type = default | first | even`（必須、X:1591）と `r:id`（必須）。先頭ページ別は `titlePg`、奇偶別は settings の `evenAndOddHeaders`
- 部品の根は `hdr` / `ftr`（X:3441）

## 脚注・文末脚注
- 部品の根 `footnotes` / `endnotes`（X:3434・3440）。各 `footnote`/`endnote` は `@id`（必須）`@type = normal | separator | continuationSeparator | continuationNotice` ＋ ブロック要素（X:2589）
- 本文側 `footnoteReference` / `endnoteReference @id @customMarkFollows`。脚注の中の番号は `footnoteRef` / `endnoteRef`
- `footnotePr`: `pos numFmt numStart numRestart`（X:2602）。`pos = pageBottom | beneathText | sectEnd | docEnd`（X:2548）。文書全体の指定は settings、区切りごとは `sectPr`

## フィールド
- 簡易形: `fldSimple @instr(必須) @fldLock @dirty`、中身は表示結果（X:1231）
- 複合形: `r/fldChar @fldCharType = begin | separate | end`（`@fldLock @dirty`）の間に `instrText`、separate の後が保存済みの結果（X:1284）。削除中の命令は `delInstrText`
- settings の `updateFields`（開くとき更新）。AC-028（SPEC:136）: INCLUDETEXT などは実行せず保存済みの値を出す

## 変更履歴
- 共通属性 `@id`（必須）`@author`（必須）`@date`（X:844 CT_TrackChange）
- ランの範囲: `ins` `del` `moveFrom` `moveTo`（X:3398 の EG_RunLevelElts）。削除内の文字は `delText`
- 移動の範囲の印: `moveFromRangeStart/End` `moveToRangeStart/End`（X:1032）
- 段落記号の挿入・削除: `pPr/rPr` の中の `ins del moveFrom moveTo`。行は `trPr/ins|del`、番号は `numPr/ins`
- 書式の変更（変更前の値を子に持つ）: `rPrChange` `pPrChange` `sectPrChange` `tblPrChange` `trPrChange` `tblGridChange`（ほかに `tcPrChange`・`tblPrExChange` は今回未出力）
- settings: `trackRevisions` `revisionView` `doNotTrackMoves` `doNotTrackFormatting`（X:2890）

## コメントの部品
- 本文: `commentRangeStart/End @id`（X:1032）と `r/commentReference @id`
- `comments` 部品: `comment @id @author @date @initials` ＋ ブロック要素（X:897）
- Microsoft 拡張（ECMA-376 の外。[MS-DOCX]）
  - commentsExtended: 根 `w15:commentsEx`、`commentEx @paraId(必須) @paraIdParent(返信先) @done(解決)`。https://learn.microsoft.com/en-us/openspecs/office_standards/ms-docx/31f689cd-4192-4c2d-8d2f-202b1f8f20e9 、属性は https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.office2013.word.commentex （検索結果の要約で確認）
  - commentsIds https://learn.microsoft.com/en-us/openspecs/office_standards/ms-docx/02925842-a9e7-431b-8516-795e1407cff5 、commentsExtensible、people
  - これら拡張部品の content type と中の細部: **不明**（WR-M4-3a の前に各節を読む）

## 部品の型（python-docx の定数）
https://github.com/python-openxml/python-docx/blob/e45454602b53e8e572b179ccf1c91093ec9f4ed7/src/docx/opc/constants.py （130-150・190-283 行目）
- content type: `application/vnd.openxmlformats-officedocument.wordprocessingml.` ＋ `document.main` / `comments` / `footnotes` / `endnotes` / `header` / `footer` / `settings` / `styles` / `numbering` ＋ `+xml`
- 関係の型: `http://schemas.openxmlformats.org/officeDocument/2006/relationships/` ＋ `comments footnotes endnotes header footer numbering settings styles`
- .docm（マクロ有効）の content type は今回未取得: **不明**

## compat（互換性オプション）
- `settings/compat`（X:2728）。ページ割りに効きそうな子（名前からの推定、挙動は不明）: `suppressTopSpacing suppressSpBfAfterPgBrk suppressSpacingAtTopOfPage noColumnBalance footnoteLayoutLikeWW8 usePrinterMetrics noLeading noExtraLineSpacing adjustLineHeightInTable useFELayout balanceSingleByteDoubleByteWidth doNotExpandShiftReturn doNotUseEastAsianBreakRules splitPgBreakAndParaMark doNotBreakWrappedTables layoutTableRowsApart useWord2002TableStyleRules`
- `compatSetting @name @uri @val`
- `name="compatibilityMode"`、`uri="http://schemas.microsoft.com/office/word"`、`val`: 11=.doc の機能、12=ECMA-376（**既定**）、14=Word 2010 相当、15=ISO 29500＋MS-DOCX すべて
  https://learn.microsoft.com/en-us/openspecs/office_standards/ms-docx/90138c4d-eb18-4edc-aa6c-dfb799cb1d0d
- ほかの compatSetting 名（[MS-DOCX] 2.3）: `overrideTableStyleFontSizeAndJustification doNotFlipMirrorIndents enableOpenTypeFeatures differentiateMultirowTableHeaders`（意味は未読）

## 不明（仕様だけでは決まらない・未取得）
- Word の実際の行送り・禁則・表の分割・脚注と段組みの高さ配分の規則
- 長さの単位（twips、半ポイントなど）の細部、新規文書の Word 既定値（WR-M3-3f1 用）
- `numbering` 部品の中の形（`abstractNum`/`num`）、`drawing` の中の形（今回の範囲外）

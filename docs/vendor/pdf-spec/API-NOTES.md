# PD-M0-4c: ISO 32000 の要点（注釈・フォーム・署名・追記保存・暗号化・アクション・添付）

調査日 2026-12-08。ISO 本文(PDF)は取得していない。キー名の出典は PDF Association の Arlington PDF Model（ISO 32000 の機械可読版）
A = https://github.com/pdf-association/arlington-pdf-model/tree/master/tsv/latest （節ごとの [名前] は A/<名前>.tsv）
`*`=必須。条件付き必須や版の条件は TSV を確認。章番号は(追記保存以外)未確認。

## 注釈（AC-007。ページの /Annots）
- 共通 [Annot*]: Type Subtype* Rect* Contents P NM M F AP AS Border C StructParent OC CA ca BM Lang AF
- マークアップ系の追加: T Popup RC CreationDate IRT Subj RT IT ExData
- 付箋 Text: Open Name State StateModel / Popup: Parent Open
- Highlight・Underline・StrikeOut・Squiggly: QuadPoints*
- Ink(手書き): InkList* BS / Line(矢印は LE): L* LE BS IC / Square・Circle: BS IC BE RD
- FreeText(文字): DA* Q DS CL LE BE RD BS / Stamp: Name（Approved, Draft, Confidential など。独自名可）
- 外観: AP = { N* R D }。他ビューアで同じに見せるため自分で AP を書く（多くの型で PDF 2.0 は条件付き必須）
- /F のビット(値): Invisible1 Hidden2 Print4 NoZoom8 NoRotate16 NoView32 ReadOnly64 Locked128 ToggleNoView256 LockedContents512
  出典 https://github.com/chromium/pdfium/blob/main/constants/annotation_flags.h

## フォーム（AC-008/009。Catalog /AcroForm）
- [InteractiveForm]: Fields* NeedAppearances SigFlags CO(計算順) DR DA Q XFA（XFA があれば表示だけ）
- [Field*] 共通: FT Parent Kids T TU TM Ff V DV AA。欄と見た目(Subtype=Widget: MK H A AA AS)は1辞書に兼ねることも、Kids に分かれることもある
- FT: Tx(MaxLen DA Q RV) / Btn(Opt) / Ch(Opt TI I) / Sig(Lock SV)
- チェック・ラジオ: V と各 widget の AS に「オンの状態名」か Off（pdf.js src/core/annotation.js:3592-3595）
- 文字欄を書き換えたら AP を作り直す（NeedAppearances=true は任せる方法。同 2381, 2626 行）
- /Ff の値: ReadOnly1 Required2 NoExport4 / Tx: Multiline 1<<12, Password 1<<13, Comb 1<<24 / Btn: NoToggleToOff 1<<14, Radio 1<<15, Pushbutton 1<<16, RadiosInUnison 1<<25 / Ch: Combo 1<<17, Edit 1<<18, MultiSelect 1<<21
  出典 https://github.com/chromium/pdfium/blob/main/constants/form_flags.h

## 電子署名（AC-010/011/020）
- 署名欄 FT=Sig の V → [Signature]: Type=Sig Filter*(Adobe.PPKLite) SubFilter Contents* ByteRange Reference Name M Location Reason ContactInfo Cert Prop_Build
- SubFilter: adbe.pkcs7.detached / ETSI.CAdES.detached（adbe.pkcs7.sha1 は 2.0 で非推奨）
- ByteRange=[0 a b c]: 署名するのは /Contents の値（両端の < > を含む）を除いた全体。先に固定長の場所取り→範囲を確定→ハッシュ→CMS を16進で埋め、余りは0
  < > が除く範囲に入る根拠: https://github.com/apache/pdfbox/blob/trunk/pdfbox/src/main/java/org/apache/pdfbox/pdfwriter/COSWriter.java 877-887, 979, 1242-1247 行
  出典(二次) https://github.com/kotoba-lang/org-etsi-pades 、https://docs.rs/crate/pdf_oxide/0.3.37/source/src/signatures/byterange.rs
- SigFlags: 1=SignaturesExist, 2=AppendOnly（署名したら3）。1ビット目は pdf.js src/core/document.js:1597-1600、2の意味は
  https://docs.devexpress.com/OfficeFileAPI/DevExpress.Pdf.PdfSignatureFlags?f=tables （数値2は二次情報の「3=両方」から）
- 認証署名: Catalog /Perms {DocMDP, UR3}。Reference=[SigRef: TransformMethod=DocMDP, TransformParams{Type=TransformParams, P, V=1.2}]
  P: 1=変更不可 / 2=記入と署名可(省略時) / 3=さらに注釈可（二次 https://docs.rs/crate/rpdfium-doc/latest/source/src/signature.rs ）
- 欄のロック: Lock{Action* = All|Include|Exclude, Fields, P}、FieldMDP の TransformParams も Action/Fields
- 長期検証(第2段階以降): Catalog /DSS {VRI Certs OCSPs CRLs}
- 提案: AC-011 の「署名後に変更あり」は ByteRange の後ろに追記があるかだけでは足りない（DocMDP/FieldMDP の許す変更かの判定が要る）

## 追記保存（AC-019。ISO 32000-1 7.5.6）
- 元のバイトは変えず、末尾に 変更/追加オブジェクト + 新しい xref + trailer(/Prev=前の xref の位置) + startxref + %%EOF
- [FileTrailer]: Size* Root* Prev Encrypt Info ID XRefStm / [XRefStream]: Type=XRef* Size* W* Index Prev Root* Info ID Encrypt
- 前の trailer の項目は引き継ぐ。出典(二次) https://github.com/devfire/typewriter/issues/26
- 不明: 元が xref ストリーム/表のとき同じ形式にする必要の本文上の根拠、lopdf の挙動（4b の範囲）

## 暗号化と権限（AC-006、SPEC:148。trailer /Encrypt）
- [EncryptionStandard]: Filter=Standard* V* R* O* U* P* Length CF StmF StrF EFF EncryptMetadata / OE UE Perms(R5/6)
- V/R: 1/2・2〜3/3・4/4 は 2.0 で非推奨。V5/R6 が 2.0。CryptFilter: CFM=None|V2|AESV2|AESV3, AuthEvent, Length
- P のビット(値): 印刷4 内容変更8 コピー16 注釈32 フォーム記入256 支援技術への抽出512 ページ組み立て1024 高品質印刷2048
  出典 https://github.com/mozilla/pdf.js/blob/master/src/shared/util.js (PermissionFlag)
- 提案（一般論・出典なし）: 権限はアプリ側で守る約束事。ユーザーパスワードが空なら開けるので、P を見て編集前に権限パスワードを求める（SPEC:148）
- 不明: 暗号化 PDF に追記する時の lopdf の対応（追記分も同じ鍵で暗号化が必要なはず。要実験）

## アクション（AC-009/026）
- 入口: Catalog /OpenAction・/AA(DC WS DS WP DP)、ページ /AA(O C)、欄 /AA(K F V C)、
  widget /AA(E X D U Fo Bl PO PC PV PI)、Link・widget の /A、各アクションの /Next(連鎖)、Catalog /Names（文書レベル JavaScript）
- 共通 Type=Action, S*, Next
- URI(URI* IsMap) / GoTo(D*) / GoToR(F* D* NewWindow) / GoToE(F D* T NewWindow) / Launch(F Win Mac Unix NewWindow)
- SubmitForm(F* Fields Flags CharSet) / ImportData(F*) / ResetForm(Fields Flags) / JavaScript(JS*) / Named(N*)
- 提案: 実行するのは GoTo だけ即時。URI・GoToR・GoToE・Launch・SubmitForm・ImportData は確認後、JavaScript は実行しない。未知の S は何もしない

## 添付ファイル（AC-027）
- 置き場所: Catalog /Names /EmbeddedFiles（名前ツリー）、注釈 FileAttachment(FS* Name)、/AF
- [FileSpecification] の /FS=URL は URL を指す指定（通信の入口。AC-026 の確認対象に含める。FS キーは TSV、URL の値は未確認）
- [FileSpecification]: Type=Filespec F UF Desc EF{F UF} AFRelationship / [EmbeddedFileStream]: Type=EmbeddedFile Subtype Params{Size CreationDate ModDate CheckSum}
- 提案: F/UF は信用しない（パス区切り・.. を除く）。展開サイズに上限

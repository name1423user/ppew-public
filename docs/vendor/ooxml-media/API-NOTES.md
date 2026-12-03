# OOXML 動画・音声の埋め込みメモ（M10）

## 0. 照合の状態

出典は Microsoft Learn の Open XML SDK リファレンス（DocumentFormat.OpenXml 3.0.1）の公開ページ（下の M1〜M12）。ページ本文に引用された ISO/IEC 29500-1 と [MS-PPTX] の文だけを使った。**記憶で書いた行は載せない。確認できなかった点は「未確認」と書く。** 資料（人から受け取った文書）の文字列は書いていない。
ベース URL: `https://learn.microsoft.com/en-us/dotnet/api/`（すべて末尾に `?view=openxml-3.0.1`）。

| 番号 | パス | 確認したこと |
|---|---|---|
| M1 | `documentformat.openxml.drawing.videofromfile` | `a:videoFile` |
| M2 | `documentformat.openxml.drawing.audiofromfile` | `a:audioFile` |
| M3 | `documentformat.openxml.drawing.quicktimefromfile` | `a:quickTimeFile` |
| M4 | `documentformat.openxml.office2010.powerpoint.media` | `p14:media`（[MS-PPTX] 2.3.24・2.5.14 の引用） |
| M5 | `documentformat.openxml.office2010.powerpoint.mediatrim` | `p14:trim`（[MS-PPTX] 2.5.10） |
| M6 | `documentformat.openxml.office2010.powerpoint.mediafade` | `p14:fade`（[MS-PPTX] 2.5.11） |
| M7 | `documentformat.openxml.presentation.video` | `p:video`（再生ノード） |
| M8 | `documentformat.openxml.presentation.commonmedianode` | `p:cMediaNode` |
| M9 | `documentformat.openxml.packaging.mediareferencerelationship` | メディア参照の関係（クラスの説明のみ） |
| M10 | `documentformat.openxml.packaging.videoreferencerelationship` | 同上（video） |
| M11 | `documentformat.openxml.packaging.audioreferencerelationship` | 同上（audio） |
| M12 | `documentformat.openxml.presentation.command`（このリポジトリの `docs/vendor/ooxml-animation/API-NOTES.md` の U22 と 2.6 の記述。今回は Learn のページを直接読んでいない） | `p:cmd` |

## 1. 質問ごとの答え

### (1) `p:nvPr` の中の媒体要素と `p14:media`

| 項目 | 内容 | 出典 |
|---|---|---|
| 置き場所 | `a:videoFile` / `a:audioFile` / `a:quickTimeFile` はどれも親が `p:nvPr`（`p:pic/p:nvPicPr/p:nvPr`）。「オブジェクトの非視覚プロパティ内に置く。実際の再生は `p:timing` のノードで行う」 | M1・M2・M3 |
| `a:videoFile` の属性 | `r:link`（名前空間 `.../officeDocument/2006/relationships`、`ST_RelationshipId`。「ファイル内にないオブジェクトの場所」と説明）、`contentType`（文字列。省略時は関係の対象の中身から判断。「処理できない型なら無視してよい」） | M1 |
| `a:audioFile` の属性 | `r:link`、`contentType`（省略可。相互運用には `audio/mpeg` を使うよう記載） | M2 |
| `a:quickTimeFile` の属性 | `r:link` のみ（`contentType` は載っていない） | M3 |
| 子要素 | 3 要素とも `a:extLst` のみ | M1〜M3 |
| 例 | `<p:nvPr><a:videoFile r:link="rId1" contentType="video/ogg"/></p:nvPr>`、`p:cNvPr` の中に `<a:hlinkClick r:id="" action="ppaction://media"/>` | M1・M7 |
| `a:wavAudioFile` | **未確認**（`drawing.wavaudiofile` の Learn ページは 404。クラス名を名前空間ページで引いていない） | — |
| `p14:media` の属性 | `r:embed`・`r:link`（どちらも `ST_RelationshipId`）。`r:embed` は埋め込みの場所、`r:link` はリンクの場所。「`r:link` が無ければ `r:embed` が必須。両方あれば `r:link` が優先」 | M4 |
| `p14:media` の子 | `p14:trim`・`p14:fade`・`p14:bmkLst`（この順、各 0〜1）・`p14:extLst` | M4 |
| `p14:media` の親と `p:ext` の `uri` | **未確認**（Learn の `p14:media` ページに親・`uri` の記載なし。`p:extLst/p:ext` の下にあることも、この調査では出典で確認していない） | — |

### (2) 関係の種類と外部かどうか

| 項目 | 内容 | 出典 |
|---|---|---|
| 関係の Type URI（video・audio・media） | **未確認**。Learn ページはプロパティ名（`RelationshipType`・`VideoReferenceRelationshipType` など）を示すだけで URI 文字列は出ない | M9〜M11 |
| 関係クラスの種類 | `VideoReferenceRelationship`・`AudioReferenceRelationship`・`MediaReferenceRelationship`（説明は「MediaDataPart への内部の参照関係」）。3 つとも `DataPartReferenceRelationship` を継承。`MediaReferenceRelationship` は Office 2010 以降 | M9〜M11 |
| 外部かどうか | SDK の参照関係に `IsExternal`（「関係の対象がパッケージの内か外か」）がある。**属性名 `r:link` が外部を意味するかは出典で確認できていない**。`a:videoFile` の `r:link` は「ファイル内にないオブジェクト」と説明されるが、対象が内部の部品でも `r:link` を使う例が実在するかは未確認。`TargetMode="External"` だけで決まるかも**未確認**（確認できたのは `IsExternal` の存在まで） | M1・M9〜M11 |

### (3) ポスター画像

**未確認。** 調べたページ（M1〜M8）に `p:blipFill` の記載はない。`p:pic` のページ（`documentformat.openxml.presentation.picture`）は読んでいない。

### (4) 再生設定

| 設定 | 場所 | 出典 |
|---|---|---|
| 再生のきっかけ | `p:timing` の下の `p:video` / `p:audio`（親は `p:childTnLst` / `p:subTnLst` / `p:tnLst`）。どの図形かは `p:cMediaNode/p:tgtEl/p:spTgt@spid` で指し、ファイルは `a:videoFile` で指定する | M7 |
| `p:video` の属性 | `fullScrn`（boolean。全画面）。子は `p:cMediaNode` 1 つ | M7 |
| `p:cMediaNode` の属性 | `vol`（`ST_PositiveFixedPercentage`。音量）、`mute`（boolean）、`numSld`（unsignedInt。メディアを再生し続けるスライド数）、`showWhenStopped`（boolean）。子は `p:cTn`・`p:tgtEl` | M8 |
| ループ | **未確認**（調べたページに専用属性なし。`p:cTn` の `repeatCount` 等との対応は未確認） | — |
| `p:cmd` | 属性 `type`（`CommandValues`）・`cmd`（文字列）。メディア命令（`PlayFrom(0.0)`・`togglePause` など）にも使う。値の完全な一覧は未確認 | M12 |
| `p14:trim` | `st`・`end`（どちらも `ST_UniversalTimeOffset`、省略可、既定 0）。開始・終了から除く時間。`st` は「全長 − end」より小さいこと、`end` は「全長 − st」より小さいこと | M5 |
| `p14:fade` | `in`・`out`（`ST_UniversalTimeOffset`、省略可、既定 0）。始めと終わりのフェード時間。`in` は「全長 − out」以下、`out` は「全長 − in」以下 | M6 |
| `ST_UniversalTimeOffset` の単位 | **未確認** | — |
| `p14:bmkLst`（ブックマーク） | 要素の存在のみ確認。属性・子は未確認 | M4 |

読み書きの範囲の案（出典なし。判断）: 対象は「種類・部品・外部か・`p:cMediaNode` の `vol` / `mute`・`p:video@fullScrn`・`p14:trim`」まで。残り（`p14:fade`・`bmkLst`・`p:cmd`・`numSld`・`showWhenStopped`・ループ）は生の XML のまま保持する（CLAUDE.md の「触っていない要素は書き戻す」）。

### (5) 保持（部品名・contentType）

**未確認。** 部品の contentType（`video/mp4`・`audio/mpeg` 等）と `/ppt/media/` の慣習は、調べた Learn ページに載っていない。確認できた周辺の事実は、`a:videoFile@contentType` の例に `video/ogg`（M7）、`a:audioFile` の推奨に `audio/mpeg`（M2）のみ。`[Content_Types].xml` の扱いは未確認。
方針の案（出典なし。実装側の判断）: 部品はバイトのまま保持し、名前と contentType は読み込み時の値を変えない。

## 2. ppew-core に足す `Media` の形の案（実装は別手順）

```rust
pub enum MediaKind { Video, Audio, QuickTime, Other(String) } // Other: 未確認の要素名を生で
pub struct Media {
    pub kind: MediaKind,
    pub part: String,                  // 部品名（読み込み時のまま）
    pub external: bool,                // 関係の TargetMode が External か（r:link の有無ではない。1章(2)が未確認のため）
    pub content_type: Option<String>,  // a:*File@contentType
    pub trim: Option<(String, String)>,// p14:trim の st/end（単位未確認のため生の値）
}
```

- **案A `Picture` に付ける**: `Picture { media: Option<Media>, .. }`。出典の例（M1〜M3・M7）は全て `p:pic` の `p:nvPr` に載るので、モデルが仕様に素直。ポスター画像は既存の画像欄を使える（ただし(3)未確認）。
- **案B `Shape` に付ける**: `Shape { media: Option<Media>, .. }`。`p:timing` が図形 ID（`spid`）で指す設計（M7）とは合うが、`p:pic` 以外に付く例は出典で確認できていない。
- 推奨: 案A。確認できた例が `p:pic` だけのため。`a:wavAudioFile`・`p14:media` の親と `uri`・Type URI が出典で確認できるまで、`nvPr` と `p:extLst` は生の XML で保持し、解釈は後から足す。

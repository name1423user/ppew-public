# OOXML コメント（PowerPoint）API メモ

略記: [SDK] = `/tmp/claude-0/ooxmlsdk-src/ooxmlsdk-0.15.0/src/`、[OO] = `~/.cargo/registry/src/*/office_oxide-0.1.17/src/pptx/`。
「不明」は出典に無いもの。推測では埋めていない。

## 1. 新しい形式（modern comments）

名前空間 p188 = `http://schemas.microsoft.com/office/powerpoint/2018/8/main`（[SDK] namespaces.rs:224, 880）

### 部品・関係・content type
| 項目 | 値 | 出典 |
|---|---|---|
| スライド→コメント部品の関係 | `http://schemas.microsoft.com/office/2018/10/relationships/comments` | [SDK] parts.rs:753-754。スライド側は slide_part.rs:83-85 (`comment_parts`) |
| コメント部品名 | `ppt/comments/modernComment*.xml`（接頭 `../comments`、名前 `modernComment`。番号の付け方は不明） | [SDK] parts.rs:754-755 |
| コメント部品の content type | `application/vnd.ms-powerpoint.comments+xml` | [SDK] parts.rs:756 |
| 資料→作者部品の関係 | `http://schemas.microsoft.com/office/2018/10/relationships/authors` | [SDK] parts.rs:744。資料側は presentation_part.rs:44-45 (`authors_part`)。[OO] mod.rs:65-66 も同じ |
| 作者部品名 | `ppt/authors.xml`（SDK は接頭なし・名前 `authors` と定義。ppt/ 直下の読み。実ファイルでの確認は不明） | [SDK] parts.rs:745-746 |
| 作者部品の content type | `application/vnd.ms-powerpoint.authors+xml` | [SDK] parts.rs:747 |

スライドからの参照:
- スライド内の `p:sld/p:extLst/p:ext` に `p188:commentRel r:id="rIdN"` を置く（r:id はスライドの関係の id）。[SDK] presentationml 2006 main の Slide（:1117）→ SlideExtensionList（:1149-1151）→ SlideExtension（:3542）→ choice の `p188:commentRel`（:3551）。
- `p:ext` の uri 属性の値: 不明（SDK にも [OO] にも無い）。

### 要素と属性（[SDK] schemas_microsoft_com_office_powerpoint_2018_8_main.rs）
- `p188:cmLst`（xml_header。xmlns ＋ `p188:cm`*）: :51-58
- `p188:cm`（Comment）: :153-222
  - 属性: `id`（token・必須）、`authorId`（token・必須）、`status`（省略可。`active` / `resolved` / `closed`。:8-18）、`created`（dateTime・必須）、`tags` / `likes` / `assignedTo`（リスト・省略可）、`startDate` / `dueDate`（省略可）、`complete`（0〜100000）、`priority`（0〜10）、`title`（省略可）
  - 子: 位置の指定（choice, 0個以上。`pc:sldMkLst` / `pc:sldLayoutMkLst` / `pc:sldMasterMkLst` / `oac:deMkLst` / `oac:txBodyMkLst` / `oac:txMkLst` / `oac:tcMkLst` / `oac:trMkLst` / `oac:gridColMkLst` / `p188:unknownAnchor`。choice は :196-208、enum は :224-235）
  - `p188:pos`（省略可。x・y は Int64、範囲 ±27273042329600〜27273042316900。:132-143）
  - `p188:replyLst`（省略可。`p188:reply`*。:145-151）
  - `p188:txBody`（省略可。:20-31）
  - `p188:extLst`（省略可）
- `p188:reply`（CommentReply）: :100-130。属性 `id`・`authorId`・`created`（必須）、`status`・`tags`・`likes`（省略可）。子 `p188:txBody`・`p188:extLst`（省略可）。**位置（pos）と返信の列は無い。**
- `p188:txBody`（TextBodyType）: `a:bodyPr`（必須）、`a:lstStyle`（省略可）、`a:p`（0個以上）。:20-31
- `p188:authorLst`（xml_header。xmlns ＋ `p188:author`*）: :42-49
- `p188:author`（Author）: :76-98。属性 `id`（token）・`name`・`userId`・`providerId`（必須）、`initials`（省略可）。子 `p188:extLst`（省略可）。
- `p188:extLst`: :34-40（コメント内）、:68-74（作者内）

注意: `status` の省略時の意味は不明（SDK の `#[default] Active` は Rust 側の既定で、スキーマの既定ではない）。`userId` / `providerId` に何を入れるかは不明（PowerPoint が書く値の出典が無い）。

## 2. 従来の形式（legacy comments）

| 項目 | 値 | 出典 |
|---|---|---|
| スライド→コメント部品の関係 | `http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments` | [SDK] parts.rs:951-952 |
| コメント部品名 | `ppt/comments/comment*.xml`（接頭 `../comments`、名前 `comment`。番号は不明） | [SDK] parts.rs:952-953 |
| content type | `application/vnd.openxmlformats-officedocument.presentationml.comments+xml` | [SDK] parts.rs:954 |
| 資料→作者部品の関係 | `http://schemas.openxmlformats.org/officeDocument/2006/relationships/commentAuthors` | [SDK] parts.rs:223-224。[OO] mod.rs:60-62 |
| 作者部品名 | `ppt/commentAuthors.xml` | [SDK] parts.rs:224。[OO] mod.rs:60（doc コメント） |
| 作者部品の content type | `application/vnd.openxmlformats-officedocument.presentationml.commentAuthors+xml` | [SDK] parts.rs:225 |

要素（[SDK] schemas_openxmlformats_org_presentationml_2006_main.rs）:
- `p:cmAuthorLst`（xml_header ＋ `p:cmAuthor`*）: :944-951
- `p:cmAuthor`: :2449-2470。属性 `id`（UInt32）・`name`・`initials`・`lastIdx`・`clrIdx`（すべて必須）。子 `p:extLst`（省略可）。
- `p:cmLst`（xml_header ＋ `p:cm`*）: :953-959
- `p:cm`: :2472-2490。属性 `authorId`（UInt32・必須）、`dt`（dateTime・省略可）、`idx`（UInt32・必須）。子 `p:pos`（必須）、`p:text`（テキストの子・必須）、`p:extLst`（省略可）。
- `p:pos`: :3336-3347。属性 `x`・`y`（Int64、範囲は新しい形式と同じ）。**座標の単位は不明。**

従来の形式には、解決（status）・返信・タイトルの要素が無い（:2472-2490 の欄の一覧）。

## 3. 両方が同じ資料にあるとき

- 構造としては併存できる: 資料の部品に両方の関係の欄がある（[SDK] presentation_part.rs:33-34 `comment_authors_part`、:42-45 `comment_parts`・`authors_part`）。スライドにも `slide_comments_part`（従来、slide_part.rs:56-58）と `comment_parts`（新しい、:83-85）がある。
- [OO] は両方の関係を読む（mod.rs:558 `ends_with("/comments")` で両方に当たる）。作者は両方の表を1つにまとめる（mod.rs:311-331、`extend`）。同じスライドの両方のコメントは一覧に並ぶ。
- **PowerPoint が両方を書くか、両方あるときどちらが正か: 不明**（出典に無い）。TBD-007 の A を実装するなら、「新しく書くのは新形式だけ」で足りるが、従来の部品と新形式の部品が同じコメントを指す場合の扱いは不明のまま。M8-T02 で実ファイルの確認が要る。

## 4. PPEW の資料モデルとの対応（PLAN M8-T01 の `Slide.comments`）

D-020 の決定: TBD-007 = A（新しい形式で読み書き。従来は読んで表示し、触らなければ保存で残す。新しく作るのは新形式のみ）、TBD-008 = A（`settings.toml` の作者名）。

| PPEW の欄 | 新しい形式 | 従来の形式 | 注 |
|---|---|---|---|
| 作者 | `cm/@authorId` → `author/@id` の `name` | `p:cm/@authorId` → `cmAuthor/@id` の `name` | 新規作成の作者名は TBD-008。`userId`・`providerId` の値は不明 |
| 日時 | `cm/@created`（必須） | `p:cm/@dt`（省略可） | |
| 本文 | `cm/p188:txBody` の `a:p`（段落） | `p:cm/p:text` | |
| 位置 | `cm/p188:pos`（省略可）の x・y | `p:cm/p:pos`（必須）の x・y | 単位は不明。位置の無い新形式のコメントは不明 |
| 解決の有無 | `cm/@status = resolved`（`closed` の扱いは不明） | 要素なし | 従来は解決を表せない |
| 返信 | `cm/p188:replyLst/p188:reply`（本文・作者・日時） | 要素なし | [OO] は返信を独立したコメントとして並べる（slide.rs:1950-1952）。PPEW の列の扱いは未決 |
| 識別子 | `cm/@id`（token） | `p:cm/@idx`（UInt32） | |
| 位置の印（アンカー） | `cm` の choice（図形・文字範囲・表への参照） | なし | 読み込み時のまま保持。編集対象にするかは未決 |
| 削除 | 当該 `cm`（返信なら `reply`）を外す | 当該 `p:cm` を外す | 他の要素は読み込み時のまま保つ（CLAUDE.md 0章） |

## 5. 読み込みの実装の参考（office_oxide）

- 関係の種類の定数: mod.rs:60-66
- スライドのコメント部品の探し方: mod.rs:549-574（`/comments` で終わる内部の関係。`TargetMode::Internal` のみ）
- 解析: slide.rs:127-132（`SlideComment` は作者名と本文だけ）、slide.rs:1946-1958（`parse_comments`。新旧両方を扱う）、slide.rs:2060-2067（`parse_comment_authors`。`cmAuthor` と `author` の両方）

[OO] の `SlideComment` は作者と本文しか持たないため、位置・解決・返信は [SDK] の型から読む。

## 6. 追補（2026-11-21）: 不明の欄の調べ直し

調べた範囲: Apache POI 5.2.5（poi-ooxml-sources.jar と poi-ooxml-full-5.2.5-sources.jar、Maven Central）、pptxgenjs（npm の latest tarball）、python-pptx 1.0.2（手元の site-packages）、LibreOffice 24.2.7.2（手元の soffice）。略記: [POI] = `/tmp/claude-0/ooxml-research/poi/src/`（実装の出典）、[LO] = LibreOffice の実行結果。

| 項目 | 結論 | 出典 |
|---|---|---|
| (a) p:ext の uri | **不明**。POI・pptxgenjs・python-pptx・ooxmlsdk・office_oxide・LO の 24.2 のバイナリのどこにも、p188:commentRel を入れる拡張の uri は無い（文字列検索で確認） | 上の調査範囲の全体 |
| (b) 単位 | **不明（読みが分かれる）**。[POI] XSLFComment.java:126-127 は `Units.toEMU` で書く（EMU として扱う）。[LO] は次の結果: 従来の p:pos が x=1000000 のとき、取り込み後の注釈位置は 4408.686cm（y=500000 は 2204.343cm）。x=2000000・y=1000000 は 8817.372cm・4408.686cm で線形。1 単位あたり約 0.0044087cm、つまり約 1/576 インチと読める（差は約 0.02%）。LO で pptx→pptx に書き戻すと 999765・499883 になる（丸めの差）。EMU と 1/576 インチは両立しないので、PowerPoint の実値は未確認 | [POI] XSLFComment.java:113-127。[LO] /tmp/claude-0/ooxml-research/lo/legacy/ の変換結果（リポジトリの外） |
| (b') 新しい形式の pos の単位 | **不明**。新形式の実装は調べた範囲に無い（POI は従来のみ。LO 24.2 は新形式の文字列を持たない）。範囲は従来と同じだが、単位の出典は無い | ooxmlsdk 2018_8 main の Point2DType（:132-143） |
| (c) 新しい author の userId・providerId | **不明**。調べた実装はどれも新形式の author を書かない。POI の Excel の threadedComments（CTPerson）は userId・providerId を読み書きするが、値の意味の記述は無い（javadoc は属性名のみ）。よって値の決め方は出典が無い | [POI] schemas/com/microsoft/schemas/office/spreadsheetml/x2018/threadedcomments/CTPerson.java:94-129（Excel。PowerPoint の出典ではない） |
| (d) 部品名の番号 | **従来の形式のみ分かる**: POI は `/ppt/comments/comment#.xml` の `#` を「使われていない最小の正の番号」で埋める（[POI] XSLFRelation.java:105-109、PackagePartCollection.java:118-143 の getUnusedPartIndex）。LO の pptx 書き出しは元の comment1.xml の名前をそのまま残した。新形式の番号の付け方: **不明** | [POI] 上記。[LO] legacy-in.pptx → pptx の結果（ppt/comments/comment1.xml、ppt/commentAuthors.xml） |
| (e) 新旧を両方書くか | **不明**。POI は従来のみ書く（[POI] XSLFComment.java は CTComment のみ）。LO 24.2 は新形式を持たない（バイナリに `modernComment`・`2018/10/relationships`・`ms-powerpoint.comments` の文字列が無い）。pptxgenjs は両方とも扱わない（tarball を検索、ヒット無し） | 上記。python-pptx 1.0.2 にもコメントの機能は無い |

### 補足
- LO 24.2 の取り込み（従来の形式）: 作者は commentAuthors.xml の cmAuthor、位置は p:pos、本文は p:text、日時は dt。`officeooo:annotation` として読み込まれる。
- 取り込めなかったこと: 手書きの flat ODP（.fodp）に `office:annotation` を入れて Impress で読ませる試みは、Writer では読めたが Impress では「source file could not be loaded」で失敗（原因は未特定）。このため LO の新形式の書き出しは確かめられていない（従来の pptx を経由して確かめた）。
- PPEW の使い方への影響: (b) が決まるまで、従来の pos の換算（EMU か 1/576 インチか）は固定しない。M8-T02 で PowerPoint の実ファイルを一つ用意して確かめるのが要る（手動確認待ち）。

## 7. PowerPoint の実物で確かめたこと（2026-12-09、SL-M8-8。Mac 版 PowerPoint 16 が保存した自分の見本1つ、作者1人）

6章の「不明」より、この章が正しい。資料の文字列と作者の値は書かない。

- 部品: `ppt/comments/modernComment_<sldId の16進>_<p14:creationId の16進8桁>.xml`（大文字の16進。コメントのあるスライドごとに1つ）と `ppt/authors.xml`（関係は presentation.xml.rels）。ContentType と関係の Type は1章のとおり。
- スライド側: `p:sld` の最後の `p:extLst/p:ext uri="{6950BFC3-D8DA-4A85-94F7-54DA5524770B}"` の中に `p188:commentRel r:id`。`p14:creationId` は `p:cSld/p:extLst/p:ext uri="{BB962C8B-B14F-4D97-AF65-F5344CB8AC3E}"`。
- `p188:cm` の子の順: 位置の指定 → `replyLst`（返信があるときだけ）→ `txBody`。
  - スライドに付けた: `pc:sldMkLst`（`pc:docMk`、`pc:sldMk cId="<creationId の10進>" sldId="<p:sldId/@id>"`）
  - 図形に付けた: `ac:deMkLst`（`pc:docMk`、`pc:sldMk`、`ac:spMk id="<p:cNvPr/@id>" creationId="<図形の a16:creationId>"`）
  - `pc`・`ac` の名前空間はルートではなく各要素で宣言する。
- `p188:pos` は1つも書かれていない（単位は不明のまま）。
- 解決済み: `status="resolved" complete="100000"` が対。未解決は両方省く。返信に status・位置は無い。
- `created`: `YYYY-MM-DDThh:mm:ss.fff`（Z なし、UTC）。
- 作者: `p188:author id name initials userId providerId`。この見本の userId は16文字の小文字16進、providerId は "Windows Live"。
- 従来の形式（commentAuthors.xml・comment*.xml）は併記されない。mc:Ignorable も無い。

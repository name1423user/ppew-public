# OOXML アニメーション（p:timing）と画面切り替え（p:transition）メモ

## 0. 照合の状態（章ごと）

照合の出典は Microsoft Learn の Open XML SDK リファレンス（DocumentFormat.OpenXml 3.0.1）の公開ページ（下の U1〜U24）。ooxmlsdk 0.15.0 のソース・docs.rs は読んでいない。[MS-PPTX]・ISO/IEC 29500 の本文は、Learn のページに引用された文だけを使った。

| 章 | 状態 |
|---|---|
| 2.1 時間ノード要素の存在 | 照合済み（U16）。`p:seq` のクラスだけ不明 |
| 2.2 `p:animEffect` | 照合済み（U7・U8）。`filter` の値の一覧は不明 |
| 2.3 `presetClass` | 照合済み（U3） |
| 2.4 `nodeType` | 照合済み（U2） |
| 2.5 時間まわり | 属性名と説明は照合済み（U17）。型の範囲は一部のみ。`restart`・`fill`・`evt`・`iterate` の値は照合済み |
| 2.6 動作要素ごとの属性 | `p:anim`・`p:animMotion`・`p:animClr`・`p:animScale`・`p:animRot`・`p:cmd` は照合済み（U18〜U22）。`p:set`・`p:audio`・`p:video`・`p:cBhvr` は不明 |
| 2.7 列挙型の値 | 値まで照合済みなのは 2.3〜2.5・3.3 に載せたもの。他は名前だけ確認で、値は不明 |
| 3.1〜3.2 切り替えの属性と種類 | 照合済み（U1・U16） |
| 3.3 向きの値 | 4 方向・斜め 4・in/out・horz/vert・左右・pattern 2 種は照合済み。8 方向とリップルの方向は文字列型で、例示の値のみ |
| 3.4 各切り替えの専用属性（`thruBlk` `spokes` `pattern` など） | p: 17 要素と p14 19 要素は照合済み（U24〜U26）。p14 の `dir` の既定値の一部・`ripple` の値は不明。`prstTrans` は 3.2 |
| 4 ppew の実装との対応 | リポジトリのコードとの突き合わせ（出典 URL の対象外） |

本文の行は、出典 URL（U 番号）が付いたものだけを残した。記憶で書いた行は載せない。
**分類の主役は動作の要素と `presetClass`・`nodeType`。`presetID`・`presetSubtype` は PowerPoint の画面用の印で、往復用に値をそのまま持つだけにする。**
**文字列属性（`animEffect/@filter`・`prstTrans/@prst`・`p:attrName` など）は「既知の値＋生の文字列」で持つ。** 既知の値だけを列挙型にすると、知らない値で壊れる（読み書きで元の文字列を失わない）。
資料（人から受け取った文書）の文字列は書いていない。

## 1. 出典

ベース `https://learn.microsoft.com/en-us/dotnet/api/` に続けて（すべて `?view=openxml-3.0.1`）:

| 番号 | パス | 確認したこと |
|---|---|---|
| U1 | `documentformat.openxml.presentation.transition` | `p:transition` の子の一覧、属性 `spd` `advClick` `advTm` `dur`（`dur` は Office 2010 以降） |
| U2 | `documentformat.openxml.presentation.timenodevalues` | `nodeType` の値 |
| U3 | `documentformat.openxml.presentation.timenodepresetclassvalues` | `presetClass` の値 |
| U4 | `documentformat.openxml.presentation.timenodefillvalues` | `fill` の値 |
| U5 | `documentformat.openxml.presentation.timenoderestartvalues` | `restart` の値 |
| U6 | `documentformat.openxml.presentation.triggereventvalues` | `p:cond/@evt` の値 |
| U7 | `documentformat.openxml.presentation.animateeffecttransitionvalues` | `p:animEffect/@transition` の値 |
| U8 | `documentformat.openxml.presentation.animateeffect` | `p:animEffect` の属性（`filter` `prLst` `transition`）と子（`p:cBhvr` `p:progress`）、例 `filter="blinds(horizontal)"` |
| U9 | `documentformat.openxml.office2013.powerpoint.presettransition` | `p15:prstTrans` の `prst` `invX` `invY` と、[MS-PPTX] の引用 |
| U10 | `documentformat.openxml.presentation.transitionspeedvalues` | `spd` の値 |
| U11 | `documentformat.openxml.presentation.transitionslidedirectionvalues` | `l` `u` `r` `d` |
| U12 | `documentformat.openxml.presentation.transitioncornerdirectionvalues` | `lu` `ru` `ld` `rd` |
| U13 | `documentformat.openxml.presentation.transitioninoutdirectionvalues` | `in` `out` |
| U14 | `documentformat.openxml.presentation.directionvalues` | `horz` `vert` |
| U15 | `documentformat.openxml.presentation.iteratevalues` | `p:iterate/@type` の値 |
| U16 | `documentformat.openxml.presentation`（名前空間ページ） | クラス名と列挙型名の一覧（要素の存在の確認） |
| U17 | `documentformat.openxml.presentation.commontimenode` | `p:cTn` の属性・子（ISO/IEC 29500 の説明を引用） |
| U18 | `documentformat.openxml.presentation.animate` | `p:anim` の属性・子 |
| U19 | `documentformat.openxml.presentation.animatemotion` | `p:animMotion` の属性・子 |
| U20 | `documentformat.openxml.presentation.animatecolor` | `p:animClr` の属性・子 |
| U21 | `documentformat.openxml.presentation.animatescale` | `p:animScale` の属性・子 |
| U22 | `documentformat.openxml.presentation.animaterotation` と `...presentation.command` | `p:animRot`・`p:cmd` の属性・子 |
| U23 | `documentformat.openxml.presentation.covertransition` | `p:cover` の `dir`（`ST_TransitionEightDirectionType`）と例 |
| U24 | `documentformat.openxml.presentation.<要素>transition`（`blinds` `checker` `circle` `comb` `cut` `diamond` `dissolve` `newsflash` `plus` `pull` `random` `randombar` `split` `strips` `wedge` `wheel` `zoom`。`...eightdirectiontransitiontype.direction` を含む） | p: の各切り替えの属性・型・例（ISO/IEC 29500-1 の引用） |
| U25 | `documentformat.openxml.office2010.powerpoint.<要素>transition`（`vortex` `switch` `flip` `ripple` `honeycomb` `prism` `doors` `window` `ferris` `gallery` `conveyor` `pan` `glitter` `warp` `flythrough` `flash` `shred` `reveal` `wheelreverse`） | p14 の各切り替えの属性・型・既定値（[MS-PPTX] 2.3〜2.5 の引用） |
| U26 | `documentformat.openxml.office2010.powerpoint.transitionleftrightdirectiontypevalues` / `...transitionpatternvalues` / `...transitionshredpatternvalues` | `l` `r` / `diamond` `hexagon` / `strip` `rectangle` |

その他: [REPO] = このリポジトリの現在のコード。名前空間 p = `http://schemas.openxmlformats.org/presentationml/2006/main`、p14 = `.../office/powerpoint/2010/main`、p15 = `http://schemas.microsoft.com/office/powerpoint/2012/main`（U9）。

## 2. アニメーション（p:timing）

### 2.1 時間ノードの要素（U16 のクラス名。`p:childTnLst` の中身）
動作: `p:set`（SetBehavior）、`p:anim`（Animate）、`p:animEffect`（AnimateEffect。U8）、`p:animMotion`（AnimateMotion）、`p:animScale`（AnimateScale）、`p:animRot`（AnimateRotation）、`p:animClr`（AnimateColor）、`p:cmd`（Command）。
入れ物: `p:par`（ParallelTimeNode）、`p:excl`（ExclusiveTimeNode）、`p:seq`（[REPO] が読む。U16 の一覧と U17 の親の記述（`par` `seq` `excl`）で存在は分かるが、クラス名・属性ページは未取得で**不明**）。
メディア: `p:audio`、`p:video`（M10）。
合計: 動作 8 ＋ 入れ物 2 確認（`p:seq` は未確認）＋ メディア 2。
共通: `p:cBhvr`（CommonBehavior）。各動作要素の属性・子は 2.6。

### 2.2 `p:animEffect` の属性（U7・U8）
- `transition` = `in` / `out` / `none`（3 値。U7）。
- `filter`: **文字列属性**。公式の例は `blinds(horizontal)`（U8）。**値の一覧は不明**（U8 は例示のみで列挙していない）。→ ppew は「既知の値＋生の文字列」で持つ（知らない値も元の文字列のまま保持して書き戻す）。
- `prLst`: 文字列（U8）。子: `p:cBhvr`・`p:progress`（U8）。

### 2.3 分類 `presetClass`（U3。6 値）
`entr`（入場）、`exit`（退場）、`emph`（強調）、`path`（軌跡）、`verb`、`mediacall`。
動作の要素との対応（どの分類がどの動作要素を使うか）は**スキーマに無い**。実物の PowerPoint のファイルで確かめる必要がある（不明）。

### 2.4 開始のきっかけ `nodeType`（U2。9 値）
`clickEffect`（クリック）、`withEffect`（直前と同時）、`afterEffect`（直前の後）、`mainSeq`、`interactiveSeq`、`clickPar`、`withGroup`、`afterGroup`、`tmRoot`。

### 2.5 時間まわりの値
| 項目 | 値 | 出典 |
|---|---|---|
| `fill` | `remove` `freeze` `hold` `transition`（4） | U4 |
| `restart` | `always` `whenNotActive` `never`（3） | U5 |
| 開始条件 `p:cond/@evt` | `none` `onBegin` `onEnd` `begin` `end` `onClick` `onDblClick` `onMouseOver` `onMouseOut` `onNext` `onPrev` `onStopAudio` `onMediaBookmark`（13。最後の 1 つは Office 2010 以降） | U6 |
| 繰り返しの単位 `p:iterate/@type` | `el`（要素）`wd`（単語）`lt`（文字）（3） | U15 |
| `repeatCount` は 1000 分の 1 単位、`accel`・`decel` は正の固定百分率、`autoRev` は bool、`repeatDur` は時間型（`ST_TLTime`） | 属性名と型名のみ。数値の範囲は**不明** | U17 |
| 要素の存在 | `p:cond`（Condition）、`p:stCondLst`（StartConditionList）、`p:endCondLst`（EndConditionList）、`p:endSync`（EndSync）、`p:iterate`、`p:tmAbs`（TimeAbsolute）、`p:tmPct`（TimePercentage）、`p:subTnLst`、`p:childTnLst` | U16 |

### 2.6 動作要素ごとの属性（U17〜U22。出典に載っていたものだけ）
| 要素 | 属性 | 子 | 出典 |
|---|---|---|---|
| `p:cTn`（共通時間ノード） | `id` `dur` `fill` `restart` `nodeType` `presetClass` `presetID`（int）`presetSubtype`（int。ビットのフラグ）`grpId` `accel` `decel`（正の百分率）`autoRev` `afterEffect` `display` `nodePh`（bool）`bldLvl`（int）`repeatCount`（1000 分の 1）`repeatDur` `spd`（百分率）`evtFilter` `tmFilter`（文字列）`masterRel` `syncBehavior`、`p14:presetBounceEnd` | `p:stCondLst` `p:endCondLst` `p:endSync` `p:iterate` `p:childTnLst` `p:subTnLst`。親: `cBhvr` `cMediaNode` `excl` `par` `seq` | U17 |
| `p:anim` | `by` `from` `to`（文字列）`calcmode` `valueType`、`p14:bounceEnd` | `p:cBhvr` `p:tavLst` | U18 |
| `p:animMotion` | `origin` `path`（`M L C Z E`。大文字=絶対・小文字=相対）`pathEditMode` `ptsTypes`（`A F T S a f t s`）`rAng`（角度）、`p14:bounceEnd` | `p:by` `p:from` `p:to` `p:rCtr` `p:cBhvr` | U19 |
| `p:animClr` | `clrSpc`（`rgb` / `hsl`）`dir`（`cw` / `ccw`） | `p:by` `p:from` `p:to` `p:cBhvr` | U20 |
| `p:animScale` | `zoomContents`（bool） | `p:by` `p:from` `p:to` `p:cBhvr` | U21 |
| `p:animRot` | `by` `from` `to`（角度。60000 分の 1 度） | `p:cBhvr` | U22 |
| `p:cmd` | `type`（CommandValues）`cmd`（文字列） | `p:cBhvr` | U22 |
| `p:set` `p:audio` `p:video` `p:cBhvr` | **不明（未取得）** | – | – |

- `p:cmd` の用途（U22）: イベント・関数呼び出し・動詞（`verb`。"Object Action"）・メディア命令（`PlayFrom(0.0)`・`togglePause` など）。
- **`presetClass="verb"` と `p:cmd` は往復用に値を持つだけで、実行しない**（CLAUDE.md の「マクロ等を実行しない」に沿う）。`presetClass="mediacall"` と `p:audio` / `p:video` は M10。
- 値まで確かめた列挙型: `clrSpc`・`dir`（animClr）と 2.5・3.3 の表。**名前だけで値は不明（未取得）**: `AnimateBehaviorCalculateModeValues`（`calcmode`）、`AnimateBehaviorValues`（`valueType`）、`AnimateMotionBehaviorOriginValues`（`origin`）、`AnimateMotionPathEditModeValues`（`pathEditMode`）、`CommandValues`、`TimeNodeMasterRelationValues`、`TimeNodeSyncValues`、`BehaviorAdditiveValues`・`BehaviorAccumulateValues`・`BehaviorOverrideValues`・`BehaviorTransformValues`、`NextActionValues`・`PreviousActionValues`、`TriggerRuntimeNodeValues`、`ParagraphBuildValues`・`DiagramBuildValues`・`OleChartBuildValues`・`ChartSubElementValues`（U16）。

### 2.7 対象とビルド（要素の存在のみ。U16）
対象 `p:tgtEl`（TargetElement）の子: `p:spTgt`（ShapeTarget）、`p:sldTgt`（SlideTarget）、`p:sndTgt`（SoundTarget）、`p:inkTgt`（InkTarget）。図形の中の指定: `p:subSp`、`p:oleChartEl`、`p:txEl`、文字範囲 `p:charRg`（CharRange）。ビルド一覧 `p:bldLst`（BuildList）の子: `p:bldP`（BuildParagraph）、`p:bldDgm`（BuildDiagram）、`p:bldGraphic`（BuildGraphics）、`p:bldOleChart`（BuildOleChart）、`p:bldAsOne`、`p:bldSub`（BuildSubElement）。属性は不明（未取得）。

### 2.8 `presetID`・`presetSubtype`（往復用に持つだけ）
- 値の意味・対応表はスキーマに無い（**不明**）。読んだ数値をそのまま保持し、書き戻す。
- [REPO] は入場の 10・2・23/53 を Fade・FlyIn・Zoom と仮に読んでいる。これは実物での確認が無い仮の対応。新しい種類は presetID ではなく、中の動作の要素で見分ける（方針）。

## 3. 画面切り替え（p:transition）

### 3.1 属性（U1）
`spd`（`slow` `med` `fast`。U10、3 値）、`advClick`（Advance on Click。省略時 true）、`advTm`（クリック等の後の自動送りまでのミリ秒）、`dur`（`p14:dur`。ミリ秒。Office 2010 以降）。子に `p:sndAc`（SoundAction）と拡張リスト（U1）。`mc:AlternateContent` で包まれることがある（[REPO] が対応済み）。

### 3.2 種類の要素（U1。41 要素）
- **p:（21）**: `blinds` `checker` `circle` `dissolve` `comb` `cover` `cut` `diamond` `fade` `newsflash` `plus` `pull` `push` `random` `randomBar` `split` `strips` `wedge` `wheel` `wipe` `zoom`
- **p14:（19、Office 2010）**: `flash` `vortex` `switch` `flip` `ripple` `glitter` `honeycomb` `prism` `doors` `window` `shred` `ferris` `flythrough` `warp` `gallery` `conveyor` `pan` `reveal` `wheelReverse`
- **p15:（1、Office 2013）**: `prstTrans`。属性 `prst`（xsd:string）、`invX`・`invY`（bool、既定 false）。U9 に出る `prst` の値は `pageCurlDouble` と `pageCurlSingle`。**全値の一覧は不明**（例示か列挙か断定できない。旧版の 12 個は記憶なので削除）。

### 3.3 向きなどの値（列挙型。要素ごとの使い分けは 3.4）
- 4 方向 `l` `u` `r` `d`（U11）
- 斜め 4 `lu` `ru` `ld` `rd`（U12）
- `in` / `out`（U13）
- `horz` / `vert`（U14）
- 8 方向 `ST_TransitionEightDirectionType`: `p:cover` と `p:pull` の `dir`（U23・U24）。.NET 側の型は `StringValue`（列挙型ではない）。例に出た値は `d` `l` `r` `u` `ld` `lu` `rd` `ru`（8 値）。完全性は**不明** → 「既知の値＋生の文字列」で持つ。
- 左右 `ST_TransitionLeftRightDirectionType` = `l` / `r`（p14。U26）。
- パターン `ST_TransitionPattern` = `diamond` / `hexagon`（p14 `glitter`。U26）。
- シュレッドのパターン `ST_TransitionShredPattern` = `strip` / `rectangle`（p14 `shred`。U26）。
- `ST_TransitionCornerAndCenterDirectionType`（p14 `ripple` の `dir`）: .NET 側は `StringValue`。値は既定の `center` と、図の例の `center` だけ確認。**ほかの値は不明**（Learn に列挙型のページが無い）。

### 3.4 各切り替えの専用の属性（U24・U25。p14 の既定値は [MS-PPTX] の引用）
`p:` 要素（ISO/IEC 29500-1。属性の既定値はこの出典に書かれていないので不明）:

| 要素 | 属性 | 型（値） | 例で確認した値 |
|---|---|---|---|
| `blinds` `checker` `comb` `randomBar` | `dir` | `ST_Direction`（`horz` / `vert`。U14） | `horz` `vert` |
| `circle` `diamond` `dissolve` `newsflash` `plus` `random` `wedge` | なし（`CT_Empty`） | – | – |
| `cut` | `thruBlk` | boolean | `0` `1` |
| `cover` `pull` | `dir` | 8 方向（上記） | `d l r u ld lu rd ru` |
| `split` | `orient`、`dir` | `orient` = `ST_Direction`（`horz` / `vert`）、`dir` = `in` / `out`（U13） | `horz`・`vert` × `in`・`out` の 4 通り |
| `strips` | `dir` | 斜め 4（`ld` `lu` `rd` `ru`。U12） | 4 値 |
| `wheel` | `spokes` | unsignedInt | `1` `2` `3` `4` `8` |
| `zoom` | `dir` | `in` / `out`（U13） | `in` `out` |
| `fade` `push` `wipe` | このセッションでは Learn ページ未読（`push`・`wipe` の `dir` は 4 方向を [REPO] が読む）。`fade` の属性は**不明（未取得）** | – | – |

`p14:` 要素（[MS-PPTX]。属性の既定値つき）:

| 要素 | 属性（型 / 既定値） | 備考 |
|---|---|---|
| `vortex` `pan` | `dir`（`ST_TransitionSideDirectionType` = `l` `u` `r` `d` / 既定は出典に無く**不明**） | 例 `r`、`u` |
| `switch` `flip` `ferris` `gallery` `conveyor` | `dir`（`l` / `r` / 既定は**不明**） | |
| `ripple` | `dir`（`ST_TransitionCornerAndCenterDirectionType` / 既定 `center`） | 値の一覧は不明 |
| `honeycomb` `flash` | なし（`CT_Empty`） | |
| `prism` | `dir`（`l u r d`。例の既定は不明）、`isContent`（bool）、`isInverted`（bool） | 例: `l`/`r`/`u` × 真偽 |
| `doors` `window` | `dir`（`ST_Direction` = `horz` / `vert`） | 例 `vert` |
| `glitter` | `dir`（`l u r d` / 既定 `l`）、`pattern`（`diamond` `hexagon` / 既定 `diamond`） | |
| `warp` | `dir`（`in` / `out`） | 例 `in` |
| `flythrough` | `dir`（`in` / `out` / 既定 `in`）、`hasBounce`（bool / 既定 false） | |
| `shred` | `pattern`（`strip` `rectangle` / 既定 `strip`）、`dir`（`in` / `out` / 既定 `in`） | |
| `reveal` | `thruBlk`（bool / 既定 false）、`dir`（`l` / `r` / 既定 `l`） | |
| `wheelReverse` | `spokes`（unsignedInt。`p:CT_WheelTransition`） | 例 `1` |
| `prstTrans`（p15） | `prst`（文字列）、`invX` `invY`（bool / 既定 false） | 3.2 |

### 3.5 TransitionKind の variant を決めるための「持つべき値」の一覧
1 つの切り替えに必要な値の型は次の組み合わせに集約できる（出典 U24〜U26）。

- なし: circle diamond dissolve newsflash plus random wedge honeycomb flash
- `horz`/`vert`（orient）: blinds checker comb randomBar doors window
- `in`/`out`: zoom warp ＋ `has_bounce`（flythrough）／ ＋ pattern（shred）
- `l u r d`（4 方向）: vortex pan push wipe ＋ glitter（＋ pattern）、prism（＋ is_content・is_inverted）
- `l`/`r`: switch flip ferris gallery conveyor reveal（reveal は ＋ thru_blk）
- 斜め 4: strips
- 8 方向（生の文字列で保持）: cover pull
- ripple: `center` など（生の文字列）
- `thru_blk`（bool）: cut reveal（`fade` は未確認で不明）
- `spokes`（u32）: wheel wheelReverse
- split: `orient`（horz/vert）＋ `dir`（in/out）
- prstTrans: `prst`（生の文字列）＋ `inv_x` `inv_y`（bool）

## 4. [REPO] との対応

### 4.1 読む範囲（`crates/ppew-ooxml/src/pml/timing/mod.rs`）
- 画面切り替え: `p:fade`・`p:push`・`p:wipe` だけ解釈（push・wipe は `dir` の 4 方向）。ほかは `TransitionKind::Other(要素名)`。長さは `p14:dur` か `spd`（500 / 750 / 1000 ms）。
- アニメーション: `nodeType="mainSeq"` だけ。クリックの組 → 組の `cond delay` → 効果の `p:cTn`。対象は最初の `p:spTgt/@spid`。`presetClass` は `entr` / `exit` / それ以外。長さは中の `p:cBhvr/p:cTn` の `delay + dur` の最大。

### 4.2 読まない部分
`interactiveSeq`、`p:bldLst`、`prevCondLst` / `nextCondLst`、`p:iterate`、`p:txEl`（段落・文字ごと）、`p:animMotion` の `path`、`p:animScale`・`p:animRot`・`p:animClr` の値、`repeatCount` / `repeatDur` / `autoRev` / `accel` / `decel`、`p:sndAc`、`advClick` / `advTm`、`p:audio` / `p:video` / `p:cmd`、`p:animEffect` の `filter` と `transition`、p14 / p15 の中身。出典で確認できた属性（2.6）のうち、特に `cTn` の `presetClass` `presetID` `presetSubtype` `grpId` `nodeType`、`animEffect/@filter`、`animMotion/@path` が保持されていない（往復で消さない配慮が要る）。

### 4.3 ppew-core の model（`crates/ppew-core/src/model/mod.rs:221-282`）
- `TransitionKind`: `Fade` / `Push` / `Wipe` / `Other(String)`。足りない種類: p: の 18（blinds checker circle dissolve comb cover cut diamond newsflash plus pull random randomBar split strips wedge wheel zoom）、p14 の 19、p15 の 1。`Direction` は 4 方向のみで、斜め・`horz` / `vert` / `in` / `out`・`cover` の 8 方向（`ld` `lu` `rd` `ru`）を表せない。`prst`（p15）の生の文字列を持つ場所も無い。`Transition` に `advClick`・`advTm`・音・`spd` の元の値が無い。
- `EffectClass`: `Entrance` / `Exit` / `Other`。足りない: `Emphasis`・`Path`。`verb` は往復用に生の値だけ持ち実行しない、`mediacall` は M10。
- `EffectKind`: `Fade` / `FlyIn` / `Zoom` / `Other(u32)`。足りない: 動作の要素ごとの種類と、`filter` の生の文字列（animEffect の filter、anim、set、animMotion、animScale、animRot、animClr）。`Other` は presetID だけなので分類が混ざる。
- `Effect`・`AnimationStep`: 足りない: 開始のきっかけ（`clickEffect` / `withEffect` / `afterEffect`）の保持、繰り返し、`autoRev`、加速・減速、段落・文字ごとの対象、`fill`。

## 5. 不明（スキーマだけ・今回の出典だけでは分からない）
- `presetID` の番号と見た目の対応、`presetSubtype` の意味、`presetClass` と動作の要素の対応。実物の PowerPoint のファイルが要る。
- `filter` の値の一覧と引数（`blinds(horizontal)` 以外）。
- `p:seq`・`p:set`・`p:cBhvr`・`p:audio`・`p:video` の属性。2.6 の列挙型の値（`calcmode` `valueType` `origin` `pathEditMode` `CommandValues` ほか）。
- 8 方向の値の完全な一覧、`ripple` の `dir` の値、p: 各要素の属性の既定値、p14 の `dir` の既定値の一部（`vortex` `pan` `switch` `flip` `ferris` `gallery` `conveyor` `prism` `doors` `window` `warp`）。`prstTrans` の `pageCurl…` 以外の値。
- 切り替え・アニメーションの見た目の描き方（時間変化の式）。
- 数の集計: 確認できた列挙値の総数 56（spd 3・方向 4・斜め 4・in/out 2・horz/vert 2・iterate 3・nodeType 9・presetClass 6・fill 4・restart 3・evt 13・animEffect transition 3）。切り替えの要素 41、動作の要素 8（＋入れ物 2・メディア 2）。

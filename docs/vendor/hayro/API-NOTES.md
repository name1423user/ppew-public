# hayro (2026-12-08。下調べは公開ページ、PD-M1-1b で依存を足して 0.10.0 のソースと照合)
出典の略: DR = https://docs.rs/crate
ソースで確かめた: 版・MSRV・ライセンス・feature、interpret/font の forbid(unsafe)、interpret が syntax の unsafe を有効に
すること、Device のメソッド、警告3種、フォームの入れ子 50、オブジェクトの入れ子 512、展開の上限が無いこと。
ほかの行 (OCG・overprint・暗号化の版など) は公開ページのまま。

## 版・ライセンス
- hayro-interpret / hayro-syntax とも 0.10.0 (2026-12-07 公開＝昨日)、Apache-2.0 OR MIT、rust-version 1.92。
  https://crates.io/api/v1/crates/hayro-interpret , https://crates.io/api/v1/crates/hayro-syntax
- 既定の feature: interpret = embed-fonts, embed-cmaps / syntax = std, images。
- 上位の hayro クレートも 0.10.0・同ライセンス (https://crates.io/api/v1/crates/hayro)。Device を自作するなら interpret だけでよい。
- リポジトリの toolchain は 1.98.1 (rust-toolchain.toml、D-003) なので hayro 1.92・lopdf 1.88 は満たす。

## ネットワーク系の依存
- 直接の依存には無い。interpret: bitflags, hayro-cmap, hayro-font, hayro-postscript, hayro-syntax, kurbo, moxcms, rustc-hash, siphasher, smallvec。
  syntax: miniz_oxide, smallvec, (任意) hayro-ccitt, hayro-jbig2, hayro-jpeg2000, memchr, rustc-hash, zlib-rs, zune-jpeg。
  https://crates.io/api/v1/crates/hayro-interpret/0.10.0/dependencies (syntax も同じ形)
- 推移的にも無い (照合: `cargo tree -p ppew-pdfcore -e normal --target all -i` で hyper・reqwest・ureq・rustls・
  native-tls・curl はどれも一致なし)。

## unsafe
- interpret と font は #![forbid(unsafe_code)] (DR/hayro-interpret/0.10.0/source/src/lib.rs, DR/hayro-font/0.6.0/source/src/lib.rs)。
- syntax は forbid なし。feature "unsafe" を切っても unsafe が1か所 (DR/hayro-syntax/0.10.0/source/src/lib.rs)。
  それは CachedPages::new の transmute (DR/hayro-syntax/0.10.0/source/src/page.rs)。
- 注意: hayro-interpret が syntax を features ["std","images","unsafe"] で固定で引く (DR/hayro-interpret/0.10.0/source/Cargo.toml.orig)。
  利用側からは切れず、zlib-rs・memchr・画像の SIMD が入る。SPEC:190「unsafe を使わない」はそのままでは正しくない。
- 依存先 (smallvec, zlib-rs, zune-jpeg 等) は内部で unsafe を使いうる (smallvec は lib.rs の説明に明記)。

## 描画先を自作する口
- trait Device<'a> (DR/hayro-interpret/0.10.0/source/src/device.rs)
  必須: draw_path, draw_glyph_run, draw_image, push_clip_path, pop_clip, push_transparency_group, pop_transparency_group
  既定あり: draw_rect, push_clip_rect, begin_marked_content, end_marked_content
- 呼び出し: interpret_page(page, &mut Context, &mut device) (…/src/interpret/mod.rs)。
- InterpreterSettings: font_resolver, cmap_resolver, warning_sink, render_content (PAGE / ANNOTATIONS)。同上。
- 透明グループ・ソフトマスク・ブレンド・knockout の合成は描画先の仕事になる (引数で渡ってくるだけ)。
  ppew-core の描画命令でこれらを表せるかは不明（未確認） (推測: 足りなければ公開 API の追加が要る)。
- 文字はグリフの並びで届く。抽出・検索用の Unicode の取り方は不明（未確認）。

## 未対応・弱い所
- README: knockout groups, CMYK blending, 3D などは対象外。文書の書き換えも対象外。
  信頼できない入力で timeout・OOM を起こす道がまだ多い、と明記。 https://github.com/LaurenzV/hayro
- lib.rs: interpret は開発途中で文書がほぼ無い。syntax は注釈などの多くの属性を公開していない・読み取り専用。
- 警告は UnsupportedFont / ImageDecodeFailure / UnresolvedAnnotationAppearance の3種だけ (…/interpret/mod.rs)。
- overprint (OP/op/OPM) の処理は state.rs に見当たらず黙って無視 (…/src/interpret/state.rs)。
- OCG: interpret/mod.rs では sh の可視判定のみ確認。path・文字・画像の判定が他ファイルにあるかは不明。
- 埋め込みなしフォント: 既定の resolver は標準14書体に置き換える (…/interpret/mod.rs の Default)。
  推測: 非埋め込みの日本語は出ないので font_resolver の自作 (Noto Sans JP) が要る。

## 読み込みの上限・暗号化
- Pdf::new / new_with_password(data, password) -> Result<_, LoadPdfError{Decryption, Invalid}>。
  ファイルサイズ・オブジェクト数の上限は無い (DR/hayro-syntax/0.10.0/source/src/pdf.rs)。
- 展開に上限も口も無い (照合済み)。`Filter::apply` は非公開、`Stream::decoded*` は無制限の Vec を返す。
  公開の口は `Stream::raw_data()`・`filters()`・`dict()`。
- `Pdf::new` の中で xref ストリームとオブジェクトストリームを展開する (xref.rs の `ObjectStream::new`)。壊れた
  xref の走査 (`fallback`) は見つけたオブジェクトストリームを展開する。
- Flate は zlib の見出しが無くても、窓より前を指しても (0 とみなす) 展開し、途中の失敗でも読めた分を返す
  (filter/lzw_flate.rs)。辞書は /F・/DP を /Filter・/DecodeParms より先に読み、知らないフィルタ名は飛ばす
  (object/stream.rs)。
- xref の鎖は 256 (xref.rs)。ページの木は反復＋訪問済みの記録でたどる (page.rs)。
- 画像: DCT は JPEG の見出しの面積が辞書より大きいと辞書の大きさに書き換える (filter/dct.rs。上限は各辺 65535)。
  CCITT は /Columns × 辞書の高さ。JPX・JBIG2 はデータの中の大きさを使う。dct.rs に unwrap がある。
- 入れ子: Form XObject 等は 50 (…/hayro-interpret/…/src/context.rs MAX_NESTED_INTERPRETATION_DEPTH)。
  オブジェクトは MAX_OBJECT_NESTING_DEPTH=512 (DR/hayro-syntax/0.10.0/source/src/object/mod.rs)。
- 暗号化: Standard のみ。V1/2/4/5 (RC4, AES-128/256)、所有者パスワード可 (…/src/crypto/mod.rs)。
  権限 (P) を読む公開の口は見当たらない → AC の権限表示は lopdf 側で。
- 帰結 (推測): 展開量と時間の上限は外側で用意する必要がある。catch_unwind では OOM・無限ループは止まらない。

## PPEW の下見 (ppew-pdfcore の load) で防げないもの
下見は (1) lopdf の読み込み中にオブジェクトストリームの展開の累計とオブジェクト数を数え (load/counted.rs)、
(2) 読んだ全ストリームを上限つきで展開し (画像の画素数は /W・/Width の大きい方、CCITT の列数、JPX の SIZ・ihdr。
ASCII85 は hayro と同じ読み方、/F・/DP は型が合うときだけ。全ページの内容の合計は 192 MiB、オブジェクトストリームの
累計は 48 MiB、D-119)、(3) hayro に渡す前に生のバイトの `<<` から読めるストリームを全部測り
(load/scan.rs の `raw`)、(4) hayro の側のオブジェクトも測る。

hayro の xref の作り直しは外から分からない (確かめた結果):
- `MapRepr.repaired` と `XRef::repair` は非公開 (xref.rs:451, 616-619)。`Pdf` に旗は無い (pdf.rs:83-119)。
- 開いた後で比べても遅い。`fallback` は走査の途中で見つけたオブジェクトストリームをその場で展開する
  (xref.rs:122-131 → 984-985)。作り直しは後から `get` でも動く (xref.rs:543, 567, 572-588)。
- `objects()` は番号を返さず、lopdf は読めない物を黙って飛ばすので、集合の違いは軽い壊れでも出る。
そのため作り直しの有無を問わず (3) で先に測る。`hayro_syntax::reader` (doc(hidden) の公開。版は固定) の
`read_indirect::<Stream>` は fallback と同じ読み方 (xref.rs:128)。版を上げるときはここを見直す。

残る穴:
- (3) は復号できないので、暗号化した文書 (空のパスワードを含む) で hayro だけが見つけるストリームは測れない。
- (3) は参照をたどらないので、hayro だけが見つけるストリームの /Filter・/DecodeParms が間接参照だと測れない。
  展開の失敗も見逃す (17段以上は断る)。lopdf が緩い読み込みで捨てた物も (3) で測るだけ。
- lopdf の読み込み中の累計は、オブジェクトストリームだけ。間接の /Length を解くための展開と xref ストリームは
  1本ごとの上限だけ。
- (3) の時間は読んだ量の累計の上限までで、閉じない深い `<<` の入れ子は大きさの数百倍かかる。hayro 自身は
  `endstream` の無いストリームが並ぶと二乗の時間になる (object/stream.rs の `parse_fallback`)。
- `declared` は閉じない辞書を残り全部の読み取りと数えて累計の上限で打ち切る (壊れた辞書が多い大きなファイルは断る)。
- xref の項目の表は、数える前に確保される。どちらのパーサーより先に、trailer の /Size と、xref ストリームの
  /Size・/Index の合計と、従来の xref 表の行 (全改訂の合計) を断る (load/scan.rs の `declared`。上限はオブジェクト数 +
  0 番)。圧縮していないストリームに埋めた別の PDF の /Index と行も合計に入る。hayro は区切りを見ずに 20 バイトずつ読む
  ので、その形の表は入力の大きさが上限 (約 670 万行)。
- JBIG2 の本当の画素数、内容ストリームの中のインライン画像 (BI…EI) の展開 (PD-M1-2b の描画前の検査で)。
- JPX の成分の数 (画素数は見るが、成分は最大 16384)。
- 暗号化した文書のオブジェクトストリームは、間接の /Length を解く経路 (lopdf の `object_stream` の控え。filter を
  通らない) では数えられない。
- 重なった見出しを指す xref は値の数の上限で断るが、lopdf は残りの項目も読むので時間はかかる。大きな配列を間接の
  /Length にすると、参照するストリームごとに解析し直す (時間の穴。メモリは1回分)。
- 時間 (フォームの呼び出しが扇形に増えるなど)、メモリ不足、スタックあふれ。`catch_unwind` は panic しか止めない。
- フォームの入れ子 16 は、各フォーム自身の Resources と `/名前 Do` だけを追う (他は hayro の 50)。
- LZW の数え方は lopdf (weezl) で、hayro の実装と受け付ける範囲が同じとは確かめていない。
- 「間接参照の鎖 64」は参照だけのオブジェクトの連なりに当てる (しおりの /Next のような辞書を通る長い鎖は正当)。
- panic の文は標準のフックが stderr に出す (ライブラリではフックを替えない)。
根本から抑えるには、読み込みと描画をメモリ上限つきの別プロセスにする (未決)。

## 値の数の上限とメモリ (PD-M1-1n。数字は release・macOS の実測。上限の値は未決)
lopdf の値は1つ約 128 B (`Object` は `Stream` を直に持つ)。下見は2段で `Limits::max_values` に当てる。
- 開く前: ファイルの値の上界 (ストリームの本体は飛ばす。load/scan.rs の `tokens`) と、オブジェクトストリームの中の値
  (目次が同じ位置を指す回数も掛ける。load/counted.rs の `members`)。
- 読み込み中: lopdf が読んで持つ値の実数 (filter の口)。xref は同じ物の手前を何度でも指せて、lopdf は後ろを
  そのつど読む (`read_object_to` は次の物で区切らない)。

上限 2,000,000 いっぱいの形ごとの `open_lopdf` の最大 RSS (MB): 整数の配列 269、名前の鍵の辞書 371、`<<>>` の並び
137、`<</A 0>>` の並び 362、`[0]` の並び 653、100 MiB の文字列1つ 422、オブジェクトストリームの中の整数の配列 994
(lopdf の元と filter の写しが同時にある)・鍵の辞書 771 (下見 100 万)。
普通の文書: Chrome のタグ付き PDF の表 369 ページ (33 MB) は値 229 万・下見 702 万で、`lopdf::Document::load_mem`
だけで RSS 737 MB (同じファイルを hayro だけで開いて `pages()`・`objects()` をたどると 60 MB)。文章 623 ページ (7 MB) は値 35 万・下見 117 万・117 MB。ppew-core の書き出しは値 1500 未満。
つまり lopdf で全部読む限り、500 MB の中に「大きな普通の文書」と「悪意の形」を分ける値の数は無い。

## 同時に残る物
- 開く途中の最大: 呼び出し側の入力 (<= 128 MiB。`open_hayro` は入力を写さず渡す) + lopdf の `Document` (ストリームの
  本体の写し <= 入力、と値) + 下見の展開1本ぶん (<= 64 MiB を2つ) + オブジェクトストリームの値の写し (filter が返す分) +
  暗号化なら見出しごとの生の写し (<= 128 MiB)。
- `open_hayro` は lopdf の `Document` を hayro を開く前に捨てる。
- 表示中: 入力 + hayro のオブジェクトストリームの控え (<= 48 MiB。下見の `pdf.objects()` で全部できる) + 表示した
  ページの内容の控え (`Page::page_stream` の `OnceLock`、<= 192 MiB) + タイル。下見の `scan::hayro` は `page_stream` を
  呼ばず生のデータを自分で展開して捨てるので、内容の控えは残さない (測定用と表示用を分ける必要はない)。

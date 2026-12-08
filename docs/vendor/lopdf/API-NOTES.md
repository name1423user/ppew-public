# lopdf (2026-12-08。下調べは公開ページ、PD-M1-1b・1d で 0.48.0 のソースと照合)
出典の略: SRC = https://docs.rs/crate/lopdf/0.48.0/source/src
追記保存の節と暗号化の追記保存は未照合 (PD-M1-3a で確かめる)。

## 版・ライセンス・依存
- 0.48.0 (2026-12-04)、MIT のみ (SPEC:179 の「MIT / Apache-2.0」は lopdf には当たらない)、rust-version 1.88。
  https://crates.io/api/v1/crates/lopdf  (SPEC:200 が見たのは 0.41.0)
- PPEW は `default-features = false` (rayon・chrono が入らない)。
- 既定の feature: chrono-clock, rayon。任意: tokio (async。features は fs, io-util で net なし), jiff, serde, image ほか。
- 直接の依存にネットワーク系なし: aes, bitflags, brotli-decompressor, cbc, ecb, encoding_rs, flate2, getrandom,
  indexmap, itoa, log, md-5, nom, rangemap, sha2, stringprep, thiserror, weezl
  https://crates.io/api/v1/crates/lopdf/0.48.0/dependencies (推移的にも通信系なし。cargo tree で照合)
- unsafe: 本体は #![forbid(unsafe_code)] (SRC/lib.rs)。依存先の unsafe は別。
- log で警告を出す (位置・オブジェクト番号・エラーの値)。PPEW は logger を入れていないので出ない。入れるときは確かめる。

## 追記保存 (IncrementalDocument)
- create_from(prev_bytes, prev_document) / new_document / opt_clone_object_to_new_document(id) /
  get_or_create_resources / add_xobject / add_graphics_state (SRC/incremental_document.rs)
- 保存は元のバイト列をそのまま先に書き、更新を後ろに足す (末尾が改行でなければ改行1つ)。xref の形 (表/ストリーム) は
  前の版に合わせる (SRC/writer.rs)。
- /Prev は Document::new_from_prev が設定。ただし xref_start == 0 (走査で復元した壊れたファイル) では付けない
  (SRC/document.rs)。推測: その場合の追記保存は断るか書き直しにする (Document::xref_recovery で判別)。
- IncrementalDocument::load / load_from はパスワードも LoadOptions も受けない (SRC/reader.rs)。
  → Document::load_mem_with_options で読んでから create_from(bytes, doc) を使う。bytes と doc は完全一致が条件。
- 署名済み PDF の署名が保たれるかは不明（未確認） (POC-002 で確かめる)。

## 暗号化
- Standard ハンドラのみ。V1, V2, V4, R5, V5(AES-256)。利用者・所有者の両パスワード可。他は
  UnsupportedSecurityHandler (SRC/encryption.rs)。権限は Permissions (print/modify/copy/annotate/fill/assemble 等)。
- 読み込み: LoadOptions.password。空パスワードは自動で試す。読込後 trailer の /Encrypt は外し ID を保持 (SRC/reader.rs)。
- 追記保存: 前の版の暗号化状態で追加オブジェクトを暗号化し /Encrypt を付け直す。未復号のままの文書は
  Unsupported で拒否 (SRC/writer.rs check_incremental_save_supported, lopdf issue #520)。
- README は「空パスワードのみ対応」と書くがソースと食い違う (古い記述と推測)。実ファイルで確かめる。
  https://github.com/J-F-Liu/lopdf

## 読み込みの上限
- ある: LoadOptions.max_decompressed_size = 1ストリームの展開後の上限。既定 256 MiB、None で無制限。
  対象は読込中の object/xref ストリーム (SRC/load_options.rs)。strict(既定 false=壊れた xref を修復)、filter もある。
- ある: MAX_NESTING_DEPTH=100, MAX_BRACKET=100, 復元時のオブジェクト 1,000,000 (SRC/reader.rs)、
  参照の連鎖 128, ページ木の深さ 256 (SRC/document.rs)。
- 無い (見当たらない): 入力ファイルの大きさ、展開の合計量、展開率、通常読込のオブジェクト数、ページ数、時間。
- 読込後の展開: Stream::decompressed_content / decompress は無制限。信頼できない入力では
  decompressed_content_with_limit / decompress_with_limit / decompress_to_writer を使う (SRC/object.rs)。
- 展開は1ストリームのフィルタは16まで (`Stream::MAX_FILTERS`)、上限は段ごと。`decompress_to_writer` も一度
  全部をメモリに持つ。Flate は zlib で何も出ないときだけ生の deflate (3バイト目から) を試し、途中の失敗は読めた分を返す。
  知らないフィルタ・画像のフィルタは Err。hayro と受け付ける形が違うので、下見はそのままは呼ばない (load/scan.rs)。
- 読み込み中の MemoryLimitExceeded は Err。緩い読み込み (既定) は読めないオブジェクトを黙って捨てる。
- 暗号化でパスワードが無い・合わないと、Ok で中身が空 (trailer に /Encrypt が残る) か `InvalidPassword`。
- `Object::as_float` は f32 (大きな整数が丸まる)。数は `as_float_f64`。
- `/Root` が無い物を指すなど、ページの木が読めないと走査で作り直して開くことがある。
- panic しないことの保証は無い (`catch_unwind` で包む)。

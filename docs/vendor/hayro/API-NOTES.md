# hayro 下調べ (2026-12-08、公開ページの読み取りのみ。ビルドなし)
手元の ~/.cargo/registry/src には hayro は無い。出典の略: DR = https://docs.rs/crate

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
- 推移的な依存の全体は不明（未確認） (導入時に cargo tree で確かめる)。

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
- Flate / LZW の展開後サイズに上限なし (…/src/filter/lzw_flate.rs。呼び出し側に無いかは不明（未確認）)。
- 入れ子: Form XObject 等は 50 (…/hayro-interpret/…/src/context.rs MAX_NESTED_INTERPRETATION_DEPTH)。
  オブジェクトは MAX_OBJECT_NESTING_DEPTH=512 (DR/hayro-syntax/0.10.0/source/src/object/mod.rs)。
- 暗号化: Standard のみ。V1/2/4/5 (RC4, AES-128/256)、所有者パスワード可 (…/src/crypto/mod.rs)。
  権限 (P) を読む公開の口は見当たらない → AC の権限表示は lopdf 側で。
- 帰結 (推測): 展開量と時間の上限は外側で用意する必要がある。catch_unwind では OOM・無限ループは止まらない。

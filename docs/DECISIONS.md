# 設計判断の記録（リードが書く）

1件ずつ: 日付・決めたこと・理由・捨てた案。

- D-001 2026-11-20: PPEW Slides / Sheets / Writer / PDF を、この `ppew` リポジトリの1つの Cargo workspace に同居させる。ppew-core・ppew-ooxml は path 依存。理由: るりあの指示（用意したリポジトリが1つ）。共用 crate の変更を全アプリで同時に検証できる。捨てた案: アプリごとに別リポジトリ＋ppew-core を git 依存（各 SPEC の当初案）。これで Slides 以外の SPEC の「ppew-core を別リポジトリにするか」（Sheets TBD-001 / Writer TBD-002 / PDF TBD-003）は解消。
- D-002 2026-11-20: 版番号は `VERSION` をリポジトリで1つ持ち、台帳には `ppew` で登録。当面は Slides の PLAN の節目で上げる。理由: 台帳が1リポジトリ1行。捨てた案: アプリごとに版番号ファイルと台帳の行を分ける（Sheets 着手時に再検討）。
- D-003 2026-11-20: GPUI は Zed のタグ v1.29.2（コミット 2de9e435a5d98657f35c260b5f4dd0979df659e6）に固定する（Slides TBD-001 の解消）。`gpui_platform` も同じ rev。Rust は Zed に合わせて 1.98.1（`rust-toolchain.toml`）。理由: M0 時点の Zed の最新リリース（2026-11-20 に `git ls-remote` で確認、プレリリースを除く）。gpui-component は M0 では使わない（必要になったら確認する）。捨てた案: crates.io の gpui 0.2 系（更新停止）。
- D-004 2026-11-20: M1-T01 のため `zip` と `quick-xml` を直接の依存に加える（るりあ許可済み、2026-11-20）。版は ooxmlsdk が使う版（zip 9.2 系・quick-xml 0.41 系）にそろえ、重複させない。M1 で SPEC 8章の parley・krilla・ooxmlsdk・office_oxide も導入する。
- D-005 2026-11-20: CHECKS 作成時に見つかった PLAN の書き方のずれを、次のとおり読み替える（PLAN 本文は直さない）。
  - 往復保存テストは `crates/ppew-ooxml/tests/roundtrip.rs` に置く（ルートは package の無い workspace なので、ルートの `tests/` はビルドされない）。自作見本はルートの `tests/fixtures/`。
  - `cargo test -p X a b` のように絞り込みを2つ書いた検証コマンドは、`cargo test -p X -- a b` として実行する。
  - `cargo fuzz` は nightly が要る。stable 固定の check.sh には入れず、fuzz ターゲットはビルドできる形で置き、実行は nightly がある環境で行う。
  - check.sh は `tests/fixtures/` の自作見本で往復保存を必ず確かめる。`PPEW_FIXTURES` が無いときは実物の見本を使うテストを skip する。
  - `bench-input`（M4-T05）は perf-engineer が作る。
- D-006 2026-11-20: フォントの代わりの最後の砦として Noto Sans JP（可変フォント、SIL OFL 1.1）を `assets/fonts/` に同梱する（SPEC 7章）。出典: google/fonts の `ofl/notosansjp/`。
- D-007 2026-11-20: パッケージ読み込みの上限のうち SPEC に数字が無いものを、部品数 10,000、展開率を当てはめない最小の大きさ 1 MiB とする（io-engineer の案を採用）。部品名の `:`・UTF-8 以外の名前、UTF-16 の XML は拒否する（Office は使わない。他ソフト製のファイルで問題が出たら見直す）。
- D-008 2026-11-21: 往復保存（TBD-002）は ooxmlsdk の保存をやめ、自前の保存層にする。変えた部品だけ書き直し、他の zip 項目は `zip::ZipWriter::raw_copy_file` で元の圧縮データのまま写す。理由: ooxmlsdk は `[Content_Types].xml` と全 `.rels` を毎回書き直す（属性順・宣言の引用符が変わり、OPC 外の拡張が消えうる）。製品として「触っていない部品はバイト単位で同じ」を保証したい。M4-T01（変えた所だけ書き換える）にもそのまま使える。読み込みも ooxmlsdk の型を使わず quick-xml の小さな木で行っている（SourceRef の正確さと上限の扱いのため）。ooxmlsdk は当面、検証用（テストで PowerPoint 互換の構造かを確かめる）に残し、不要になれば外す。
- D-009 2026-11-21: ppew-ooxml が workspace の `quick-xml` を依存に、`zip` を dev-dependency に使うことを承認（D-004 の範囲。新しい crate ではない）。
- D-010 2026-11-21: マスター・レイアウト由来の飾りの図形は、スライドの `shapes` の先頭に入れ、`Shape::inherited = true` で区別する（UI は選べない・編集できないものとして扱う）。改行（`a:br`）は Run の文字 `"\n"` で表す。
- D-011 2026-11-21（るりあ）: .ppt の読み込み（M2-T05）は案 A。文字・画像・表は office_oxide で読み、図形の位置・大きさとスライドの大きさは `office_oxide::cfb::CfbReader` で取り出したストリームのレコード（anchor など）を自前で読む。office_oxide 0.1.17 の公開 API に位置が無いため（docs/vendor/office_oxide/API-NOTES.md）。
- D-012 2026-11-21（るりあ）: .ppt を開いた資料の保存は .pptx で別名保存させる形でよい。文言は「.ppt には上書きできません。.pptx として保存してください」（SPEC 5章の表）。保存するまで自動保存しない。実装は M4-T02 で `save_target` を使う。
- D-013 2026-11-21（io-engineer 案をリードが採用）: スライドの複製・レイアウトから追加の保存方針。新しいスライドはスライドの `source` を空にし（新しい部品として書く印）、図形の `source` は「写す元」として残す（複製は元のスライドの要素、レイアウトから追加はレイアウトの `p:sp`）。M4-T01 の保存は、`source` が空のスライドを新しい部品 `slideN.xml` として書き、図形は `source` の要素を写して変えた所だけ書き換える（レイアウトのプレースホルダは `p:nvPr/p:ph` を写し、`p:spPr` の位置は書かずに継承させる）。関係（画像・グラフ）は元の部品の関係を辿って新しい部品の関係として足す（グラフ・埋め込み Excel は部品ごと複製し、元と共有しない）。`slide.layout` の番号で `Presentation::layouts[i].part` への slideLayout の関係を書く。理由: 図形の `source` を空にすると、理解しない要素（拡張・効果）を複製で失う（AC-011 の「理解しない要素も消さない」）。UI の `slide_ops::duplicate` は既にこの形（スライドの `source` だけ空）。捨てた案: 複製時に図形の `source` も空にして資料モデルから一から書く（理解しない要素が消える）。
- D-014 2026-11-21（るりあ）: SPEC 5章にあって PLAN にタスクの無い「スライド一覧の右クリックメニュー」「道具バーの挿入ボタン（文字・図形・画像・表・グラフ）」は M4（MVP 1.0.0）の後に回す。M3 はこれらを含めずに 0.4.0 とする。
- D-015 2026-11-21（るりあ、io-engineer 案）: 保存（M4-T01）は `edit::Change` を受け取らず、`ppew_ooxml::save_presentation(pkg, base, pres, path)` が開いた時の資料モデル `base` と今の資料モデルを比べて、違う部品だけ書き直す（D-008 を補う）。画面は開いている間 `Package` と `base` を持ち続け、保存後も差し替えず履歴も消さない（SourceRef が有効なまま、元に戻すが保存をまたぐ）。公開 API の変更: `save_presentation`・`save_presentation_to_vec` の公開、`SaveError` に `Broken`・`Unsupported(&'static str)`・`Chart` を追加。未対応（新しいグラフ・写し元の無い SmartArt など）は `Unsupported` で断る。捨てた案: Change を受け取る（保存のたびに take_changes すると前回分が漏れる）。
- D-016 2026-11-21（るりあ）: 開いている資料が外で消された・移動されたときの文言は「このファイルが見つかりません（移動または削除されました）。自分の編集を別名で保存してください」（SPEC に無い分。M4-T03 の external.rs）。
- D-017 2026-11-21（るりあ）: ライセンスは Cargo.toml の記載どおり MIT OR Apache-2.0 とし、LICENSE-MIT・LICENSE-APACHE を置く。fuzz（AC-023/024/028）は MVP 前にクラウドで nightly を一時的に入れて各入口を一度回す（check.sh・rust-toolchain は stable のまま、D-003）。MVP 1.0.0 は UI・保存の安全性の修正後に、手動確認・実機計測を「待ち」として記録して上げる。
- D-018 2026-11-21（るりあ、io-engineer 案）: MVP 前の security 監査の修正に伴う公開 API の追加（既存の形は変えない）。ppew-ooxml に `save_presentation_with(pkg, base, pres, path, before_replace)`（差し替え直前に呼ぶ確認の口。Err で取りやめ、一時ファイルを消す。D-015 の延長）。ppew-core に `Limits::max_xml_part_size`（既定 64 MiB、`read_xml_part` で当てる）と `Package::nested_limits()`（グラフの中の Excel を外側の残りの上限で開く。D-007 の延長）。保存は一時ファイル（create_new・0600・ランダムな名前）へ直接書き、元の権限を写し、シンボリックリンクは指す先に保存する。
- D-019 2026-11-21（るりあ）: 第2段階（SPEC:51、TBD-003）は7項目（検索と置換・アニメーションの再生と編集・画面切り替えの編集・動画と音声の再生・発表者ツール・ノートの編集・コメント）をまとめて SPEC・PLAN に書き、M6 から順に並列で進める。完了で 2.0.0（PLAN:316）。途中の節目は 1.x を上げる。台帳の旧形式（project.toml 無し）は今は移行しない。
- D-020 2026-11-21（るりあ）: 第2段階の未決事項を推奨どおりに決定。TBD-004 動画・音声は A（OS の再生部品: macOS AVFoundation・Windows Media Foundation。依存の追加は M10-T00 で crate 名を出して確認）。TBD-005 は A（公式資料を fresh-docs で docs/vendor に取り込み全種類）。TBD-006 は A（2ウィンドウ。GPUI で表示先を指定できなければ B）。TBD-007 は A（新しい形式で読み書き、従来は表示・保持）。TBD-008 は A（settings.toml の作者名、空なら入力）。TBD-009 は A（文字・ラベル・ノート、正規表現なし、大文字小文字を区別しない）。TBD-010 は A（保存時に最小のノートマスターを作る）。M6 の公開 API の追加（ppew-core の search モジュール・display_list の一致の強調・Op::SetTransition）を承認。
- D-021 2026-11-22（るりあ）: M7 の公開 API の追加（ppew-core の `Slide.notes: Option<TextBody>`・`Op::SetNotes`・`Change::Notes`）を承認。M7-T00 の TBD-006・010 は D-020 で決定済み。GPUI の表示先の指定ができるかは M7-T04 の最初に ui-engineer が gpui のソースで確かめる（できなければ B: 1ウィンドウ内）。 追加で `TextTarget::notes(slide)`・`is_notes()`（shape.path が空ならノート）をリードが事後承認（既存の形は変えない補助）。
- D-022 2026-11-22（るりあ）: 公開 API の追加（既存の形は変えない）。(1) 新しいノートの書式は、ppew-ooxml が読み込み時にノートの既定の書式（ノートマスターの本文の第1段）を `Presentation` の欄に入れ、ui はそれでノートを作る（RunProps を Option にする案は捨てた: 変更が大きい）。(2) 読み込み時の警告の一覧を `Presentation` に足し、壊れたノートなど資料全体は開けたが読めなかった部品を画面の通知バーで知らせる（コメント・アニメーションの壊れた部品にも使う）。
- D-023 2026-11-22（るりあ「そのまま M8 まで進めて」）: M8 の PLAN に書いた公開 API の追加（`Slide.comments: Vec<Comment>`・`Op::InsertComment`・`Op::DeleteComment`・`Op::SetCommentResolved`・`Change::Comments`）を、M8 まで進める指示に含まれるものとして承認と扱う。返信の追加など PLAN に無い Op が要るときは追加だけなら同じ扱い、既存の形を変えるときは確認する。コメントの形式の出典は learn.microsoft.com がプロキシで拒否されるため、承認済みの依存 ooxmlsdk 0.15.0 の生成スキーマを使う（docs/vendor/ooxml-comments/）。
- D-024 2026-11-22（リード。D-020 の TBD-007=A の範囲の実装の決め事）: (1) 新しい形式（p188）のコメントがあればそれを読む。無いスライドだけ従来の形式を読み、表示のみ（編集不可）、従来の部品は触らずバイト単位で残す。(2) 解決は bool: status の resolved・closed を true とし、書くときは resolved。読んだ closed は変えなければそのまま残す。(3) 返信は Comment の返信の列で持つ（従来の形式には返信が無い）。(4) 作者の userId・providerId、p:ext の uri、pos の単位は出典を調べてから決める（spec-analyst が POI などのオープンソース実装と LibreOffice の出力で確認中。分からないままなら PowerPoint での手動確認待ちとして仮の値で実装し、shortcut の印を付ける）。
- D-025 2026-11-22（リード。D-024 (1) の修正）: 従来の形式だけのスライドに新しいコメントを足すと、D-024 (1) の読み方では次に開いたとき従来のコメントが見えなくなる。そのため、読むときは新旧の両方を読む（従来の分は legacy の印つきで表示のみ、部品はそのまま残す）。両方が同じコメントを指す可能性は PowerPoint の見本（るりあが送る）で確かめる。新しい形式を書く細部（p:ext の uri・pos の単位・作者の userId/providerId）も、その見本で確定するまで M8-T02c（書く）に着手しない。
- D-026 2026-11-23（るりあ）: 自走モード。プロンプトを1回渡したら、ロードマップの最後まで止まらずに進める。確認作業（検証・監査・外部ツールでの確認）はしてよいが、判断のたびに止まらない。判断の分かれ目（docs/ROADMAP.md の 🛑）は、ROADMAP 2章の「既定の答え」で仮決めして進め、D-xxx に「仮決め（自走）」と書き、HANDOFF「仮決めしたこと」に足す（るりあが後でまとめて見て、覆すなら直す）。るりあの物が要る手順（見本など）は ⏸ にして飛ばし、先へ進む。止まるのは ROADMAP 0章「本当に止まる条件」だけ。CLAUDE.md の「止まって聞く」「先に確認する」は、この決まりで読み替える（0章の絶対ルールは除く）。版は終わった順に上げる（M8 が見本待ちで後になれば、先に終わったマイルストーンが次の番号を取る）。
- D-027 2026-11-23（仮決め（自走）。アドバイザーに確認）: M7 の mutants で、(1) save_pml/notes.rs:52 の早期 return を equivalent と印を付けようとしたが、変異すると壊れたノートが保存で失われる副作用があると分かり、印を取り下げてテスト `notes_untouched_when_only_slide_changes` で殺した。(2) notes_pane.rs の `needed > min_h` も、min_h が小数になりうるため equivalent をやめ、境界のテストで殺した。印を認める前に副作用と前提を確かめる決まりとする。GPUI・OS 時計に依存する presenter.rs・clock.rs の12件は `untested`（docs/MUTANTS.md）。覆すとき: 該当の印とテスト。Windows の `cargo check`（clock.rs 改修後）は rust のターゲットが Mac に無く、取得はダウンロードなので入れていない → PROGRESS の手動確認待ち。
- D-028 2026-11-23（仮決め（自走）。アドバイザーに確認）: G-01 = A。M8 の「書く」（SL-M8-9〜13）は、るりあの PowerPoint の見本（SL-M8-8）が届くまで ⏸ にして M9 へ進む。M9 が先に終わるので 1.4.0 は M9、M8 は後で 1.5.0 以降（PLAN の版番号とずれる）。M8 の画面（追加・削除・返信・解決）は保存が未対応の間 SaveError::Unsupported で守る（SL-M8-5b）。`p:pos` の単位が分かったら、換算は ppew-ooxml の読み込みだけで直し、ui の `marker_emu` は触らない（二重に換算しない）。覆すとき: ROADMAP の ⏸ を外す。
- D-029 2026-11-23（仮決め（自走）。アドバイザーに確認）: G-02（SL-M9-1）。出典は、ooxmlsdk 0.15.0 のソースがこの Mac に無い（どの crate も使っておらず、取得はダウンロードになる）ため、Microsoft Learn の Open XML SDK リファレンス（DocumentFormat.OpenXml 3.0.1）の公開ページに替えた。最初に担当が ECMA-376 の記憶で書いた資料は「推測で仕様を作らない」に反するので捨て、全行に出典 URL を付けて作り直した（`docs/vendor/ooxml-animation/API-NOTES.md`）。範囲は動作の要素（animEffect・anim・set・animMotion・animScale・animRot・animClr・cmd）と presetClass・nodeType の値で決める。presetID と見た目の対応は公式の出典が無いので往復用に持つだけにし、見た目は動作の木から描く（知らない preset も再生できる）。**実行しない決まり: presetClass `verb` と動作要素 `cmd`（verb・call・evt）は往復用に持つだけで、何も実行しない（マクロを実行しないのと同じ理由）。`mediacall` は M10。** 新しい公開 enum は `#[non_exhaustive]` で `Other` を残し、後から見つかる種類は足すだけにする。filter・prst のような文字列属性は「既知の値＋生の文字列」で持つ。照合できなかった部分は SL-M9-1b で埋め、まだ不明なものは生のまま保持して「表示のみ」にする。M9 の置き場所は `crates/ppew-core/src/layout/animation.rs`（render の持ち場。新しい最上位 module は作らない）。覆すとき: ROADMAP の SL-M9-1b 以降と API-NOTES。
- D-030 2026-11-23（仮決め（自走）。アドバイザーに確認）: SL-M9-2 公開 API の追加（足すだけ。Slides だけが使う型で、Sheets・Writer・PDF の SPEC は使わない）。ppew-core::model: `EffectClass` に Emphasis・Path、`EffectKind` に Appear・Spin{by}・Scale{by_x,by_y}・ColorChange・Motion（presetID でなく動作の要素から決める。単位は出典 U21・U22 のまま）、`Effect` に start（EffectStart: OnClick・WithPrevious・AfterPrevious）・motion_path・preset（EffectPreset: id・subtype・group。書き戻し用）、`AnimationStep.trigger_shape`、`TransitionKind::Cover(EightDirection)`（8 方向は出典 U23 で確認済みの cover だけ）。`EffectClass`・`EffectKind`・`EffectStart`・`TransitionKind` は `#[non_exhaustive]`。edit: `Op::SetAnimation{slide,steps}`（逆操作は元の手順。スライドに無い図形を指す手順は WrongTarget）。属性が未確認の切り替え（cut・dissolve・pull・split ほか）と filter 系の効果（wipe など）は足さず、SL-M9-10・9-8 で io が確かめてからリードが足す（持つ値の形が出典と合うまで足さない。後から値を持たせると壊れる変更になるため）。リードが他の持ち場に触ったのは、コンパイルを通すための初期化の追加（timing/mod.rs・slideshow/mod.rs のテスト）、view.rs の `_` の表示のみ、slide_ops.rs の Op の分類、save_pml/transition.rs の Cover の書き出しだけ。覆すとき: model の該当 enum。
- D-031 2026-11-23（仮決め（自走））: SL-M9-10b。`TransitionKind` に、出典（docs/vendor/ooxml-animation の 3.4・3.5、Learn の U24〜U26）で属性と型が確かめられた p: の切り替えを足した: Pull(EightDirection)・Cut{thru_black}・Dissolve・Circle・Diamond・Newsflash・Plus・Random・Wedge・Blinds/Checker/Comb/RandomBar(Orient)・Zoom(InOut)・Split{orient,dir}・Strips(EightDirection)・Wheel{spokes}。足した型 `Orient`・`InOut`（足すだけ）。8 方向（cover・pull）と ripple の dir は出典では文字列属性なので、既知の 8 値だけを `EightDirection` に入れ、それ以外の値は `Other(要素名)` のまま元の XML を残す。**p14・p15 の切り替え（vortex・switch・flip・ripple ほか 20 種）は M9 では `Other`（表示のみ・元の XML を保つ。編集・再生はしない）**とし、PLAN の「残りの種類」の一部を第3段階以降に回す。理由: p14 は `mc:AlternateContent` で包まれ、書き方の確認に PowerPoint の実物が要る。覆すとき: ROADMAP に手順を足して TransitionKind に variant を足す（`non_exhaustive` なので足すだけ）。
- D-032 2026-11-23（仮決め（自走）。アドバイザーに確認）: M9（1.4.0）の既知の差。(1) Spin（回転）は画面から足せて PowerPoint 向けに正しく保存するが、PPEW のスライドショーでは回転して描かない（`paint_layer` が回転を持たない。GPUI のソース（rev 2de9e435）を調べた結果: 回転できるのは `paint_svg` の単色 SVG（`TransformationMatrix`）だけで、`paint_quad`・`paint_image`・`paint_glyph`・`paint_surface` に変形は無い。パス（`PathBuilder::rotate`）は形を自分で回して作れば回せる。図形・画像・文字をそのまま回して描く手段は無い）。(2) モーションパスの単位は出典で確定できておらず、スライド寸法に対する相対と仮定している（`shortcut:` の印つき）。(3) 図形の種類で動く切り替えは近似で描く。(4) p14・p15 の切り替えは D-031 のとおり表示のみ。(5) 1.4.0 には M8 のコメント画面も入るが、保存は `SaveError::Unsupported` で守る（D-028。PowerPoint の見本待ち）。(6) wipe の `y < 0.0` の equivalent は、全方向が (0,0) にならない不変条件をテスト `direction_vectors_never_zero` で固定した。覆すとき: 該当箇所と PROGRESS の手動確認待ち。
- D-033 2026-11-23（仮決め（自走）。アドバイザーに確認）: G-03（SL-M10-1）動画・音声の依存。GPUI のソースで確認: macOS は `Window::paint_surface`（CVPixelBuffer、CPU コピー無し。macOS・iOS のみ）があり、Windows には動画のフレームを描く専用の手段が無い（`RenderImage`＋`paint_image` を毎フレーム作り直す方法のみ。atlas の回収は未確認）。決め: (1) macOS: `objc2` 0.6・`objc2-foundation`・`objc2-core-foundation`・`objc2-core-video`・`objc2-core-media` は GPUI と同じ `=0.3.2` に揃え（型の不一致と二重ビルドを避ける）、`objc2-av-foundation` を足す（AVPlayer で音声、`AVPlayerItemVideoOutput` でフレームを CVPixelBuffer にして `paint_surface`）。(2) 置き場所は `crates/ppew-slides/Cargo.toml` の `[target.'cfg(target_os = "macos")'.dependencies]` だけ。ppew-core・ppew-ooxml にプラットフォームの依存を入れない。(3) **ネットワークを使わない**: 再生器に渡すのはローカルの一時ファイルのパス（`fileURLWithPath`）だけ。文書の中の URL 文字列は渡さない。外部を指す関係は再生器に届かない（AC-045）。埋め込みの動画は上限つきで一時ファイルに出し、スライドショーの終了で消す。(4) **Windows は今回は再生しない**: Rust の Windows ターゲットがこの Mac に無く、コンパイルの確認ができないコード（Media Foundation）は書かない（D-027 と同じ）。Windows では動画も音声もポスターと「この動画は再生できません」の枠で出し、PROGRESS の手動確認待ち・既知の差に載せる（`windows` 0.62.2 は GPUI が既に使う版なので、後で足すときはその版に揃える）。SL-M10-7 はこの形に縮める。(5) 型の置き場所は SL-M10-1b の出典調査を見て SL-M10-2 で決める。覆すとき: この D-033 と SL-M10-6・7。
- D-034 2026-11-23（仮決め（自走））: SL-M10-2 公開 API の追加（足すだけ）。`Picture.media: Option<Media>`、`Media{kind: MediaKind(Video|Audio, non_exhaustive), part: Option<String>, external: bool}`。`Shape` でなく `Picture` に付けた（動画・音声は p:pic で、出典の例は全て p:pic。struct の初期化が壊れる範囲も小さい）。再生設定（trim・fade・音量・ループ）は持たず元の XML のまま残す。出典調査（docs/vendor/ooxml-media）で未確認の点（p14:media の ext の uri・関係の Type URI・wavAudioFile・ポスターの位置）があるため、読み込みは uri や Type URI に頼らず**要素名**（a:videoFile・a:audioFile・a:quickTimeFile・p14:media）で見つけ、外部かどうかは関係の `TargetMode="External"`（OPC の決まり）だけで決める。実物の PowerPoint の見本での確認は手動確認待ち。覆すとき: model の Media。
- D-035 2026-11-23（仮決め（自走）。アドバイザーに確認）: M10（動画・音声）は **1.5.0** に上げ、2.0.0 は上げない。理由: PLAN の 2.0.0 は AC-033〜046 の全項目が自動合格が条件で、AC-041・043（コメントの保存）が PowerPoint の見本待ち（D-028）で未達のため。版は終わった順に上げる（D-026）。2.0.0 は M8 の書き込み（SL-M8-8〜13）と AC-041・043 の再判定の後。macOS は動画・音声を再生、Windows は再生しない（D-033）。覆すとき: ROADMAP SL-M10-13・SL-M8-14。
- D-036 2026-11-23（仮決め（自走））: G-04（SL-M10-14）。Slides は 1.5.0 で M10 まで完了（2.0.0 は M8 の保存の後。D-035）。次は ROADMAP の順番どおり Sheets → Writer → PDF の MVP を先にする（Slides の第3段階は全アプリの MVP の後）。覆すとき: ROADMAP の順番。
- D-037 2026-11-23（仮決め（自走））: Sheets に着手（G-10: Slides の ⏸ を除く手順が終わったので着手）。G-11=A（`VERSION` は1つのまま。Sheets の節目ごとに小さい番号、Sheets の MVP 完成で真ん中の番号を上げる）。G-12 の読み替えに従い、`crates/ppew-sml`・`crates/ppew-sheets` を同じ workspace に足す。担当 `sheets-engine`・`sheets-ui` を `.claude/agents/` に作り、CLAUDE.md 2章の表に足した（Sheets の実物の見本 `~/ppew-fixtures/sheets/` はまだ無い。G-14: 待たずに自作見本で進め、見本が来たら実物で再判定）。覆すとき: ROADMAP の SH-M0。
- D-038 2026-11-23（仮決め（自走））: SH-M0-4（docs/vendor/ironcalc/API-NOTES.md の結論）。(1) 依存は `ironcalc` 0.9.1（`ironcalc::base` でエンジンも出る）と `csv` 1.4.0・`encoding_rs` 0.8.44。ライセンスは MIT OR Apache-2.0（encoding_rs は BSD-3 を含む → compliance の許可を確認）、ネットワーク系の依存なし、zip は PPEW と同じ 1 つに統合。依存は ppew-sml だけに足す（`[workspace.dependencies]` で版を固定）。(2) 読み込みはバイト列版 `load_from_xlsx_bytes` を使い、**先に `ppew_core::package::open_package_bytes` で検証してから同じバイト列を渡す**（IronCalc の zip 展開には上限が無いため。SH-M2-1 の「上限つき」はこの形で満たす）。パス版・`save_to_xlsx`（unwrap あり）は使わない。(3) **保存は IronCalc に任せない**: IronCalc は xlsx をゼロから組み直し、グラフ・ピボット・入力規則・VBA・印刷設定を落とすので「触っていない部品はそのまま書き戻す」に反する。IronCalc は計算とメモリ上のモデルに使い、保存は元のパッケージを保持して、変えたシートの XML（と必要な sharedStrings・styles）だけを書き換える（Slides の D-015 と同じ考え方。SH-M1-3・4 で部品の一覧とテスト）。(4) 関数の追加は `language.bin` を変える必要があり、IronCalc のソースをリポジトリに取り込んで path 依存にする fork 方式（SH-M2-7 の既定。ライセンス表記を残す）。(5) 文字コードの自動判定は無いので、BOM → 厳密な UTF-8 → Shift_JIS（エラーなら失敗）→ ダイアログ、の順で判定する。検出用の追加 crate は足さない。(6) csv は列数の違う行を許す `flexible(true)` にする。覆すとき: ROADMAP の SH-M1-3・4、SH-M2-1・2。
- D-039 2026-11-23（仮決め（自走）。アドバイザーに確認）: SH-M1-7 Sheets M1 の PoC 判定は**仮の合格（1.5.2）**。個別: POC-001（IronCalc が Excel と一致するか）は**未判定**（実物の見本待ち。自作見本 calc_basic の `<v>` は手書きなので Excel との一致の証拠にならない。AS-003 の賭けのまま。実物が来たら SH-M1-2 で判定し、不合格なら G-15）。POC-002（往復保存）は**一部確認**: 何も変えない保存は全部品が同一バイト、1セル編集の出力は openpyxl で読めて入力規則も残る（外部ツールで確認）。Excel で修復ダイアログが出ないかは手動確認待ち。POC-003（開く速さ）は**合格（参考値）**: 5000行×10列で 81.8ms（基準 1 秒）、最大 RSS 14.8MB（AC は 20 列なので実物で再確認、再計算は値が変わらない再実行で代表的でない）。`panic = "abort"` はどの profile にも無く、IronCalc の panic の `catch_unwind` はリリースでも働く。決め: (1) 関数の fork（SH-M2-7）は、IronCalc の関数表から 7 分類の足りない関数を先に一覧にし、空でなければ・実物の見本で不一致が出たときだけソースを取り込む。(2) 編集後の数式セルの保存値（`<v>`）が古いままになるのは正しさの不具合なので、保存を画面に配線する前に「IronCalc の再計算結果で変わった数式セルの `<v>` を書く」手順を入れる（SH-M2-9a）。(3) G-11=A の「小さい番号」は naming-rules の MINOR と食い違うが、ROADMAP の既定に従い patch で上げている（覆すとき: D-037）。覆すとき: SH-M1-2・G-15。
- D-040 2026-11-23（仮決め（自走））: SH-M2-7（関数の足し方）。IronCalc 0.9.1 に無いのは調べた 7 分類 288 関数のうち 6 個だけ（AGGREGATE、JIS・PHONETIC・BAHTTEXT、GETPIVOTDATA・RTD。docs/sheets/MISSING_FUNCTIONS.md。候補名は記憶で並べたので網羅は要確認）。**fork（ソースの取り込み）はしない**（D-039 の決め）。SH-M2-8（7 分類を足す）は IronCalc に既にあるので「足す」作業は無く、足りない 6 個は実物の見本で不一致が出てから（AGGREGATE を優先）。RTD は外部通信になるので作らない。SH-M2-8 は SH-M2-9 の「未対応の関数は保存値を表示して印」で受ける。覆すとき: MISSING_FUNCTIONS.md と ROADMAP SH-M2-8。
- D-041 2026-11-26（るりあ）: 画面の共通部品の crate `crates/ppew-ui` を作る（案 A。B: 既製の GPUI 部品集は固定 rev との相性と依存の大きさで捨てた。C: アプリごとに作るは手間が4倍で捨てた）。ppew-core は GPUI に依存させない（CLAUDE.md 3章）ので、GPUI を使う部品だけを ppew-ui に置く。先回りで一式は作らない: Slides にあって Sheets M3 ですぐ使う部品（ボタン・配色・コマンド検索・文字の入力・パネル・通知）を移し、新しい部品は2つ目のアプリが要るときに足す。移すときは Slides の振る舞いを変えない（check.sh）。持ち場は ui-engineer。手順は ROADMAP の SH-M3-0a〜0c（SH-M3-2 の前）。
- D-042 2026-11-26（仮決め（自走）。アドバイザーに確認）: mutants の印の範囲。関数の宣言（または `///`）の直前の印はその関数全体に掛かる（cargo-mutants の span と同じ）。`impl` の前の印はブロック全体に掛けない。関数全体の untested でも座標・寸法・境界の計算は純粋な関数に切り出してテストする（SH-M2-12 で main.rs の計算を `sheet_view.rs` へ）。捨てた案: 印の次の行だけ（関数の前の印が何も外さない）、impl 全体（キー操作・座標まで外れる）。覆すとき: docs/MUTANTS.md の「grader の手順」2。
- D-043 2026-11-27（仮決め（自走））: SH-M3-1 Sheets の元に戻すは IronCalc の UserModel の履歴を使わず、ppew-sml の `Edit` と自前の履歴（200回、edit.rs）で持つ。変更箇所は開いた時のセルと比べる（D-015 に倣う。全部戻せば保存はバイト単位で同じ）。理由: UserModel の履歴は pub(crate)・上限なし、set_user_input が行の高さを自動で変え保存が追えない、PPEW 側の frozen・dirty を載せられない。捨てた案: UserModel を使う。注意: 保存の original は開いた時のバイト列を渡し続ける（画面の配線で守る）。行・列の挿入削除（SH-M3-5）は履歴・dirty の位置を付け直す。覆すとき: crates/ppew-sml/src/edit.rs。
- D-044 2026-11-27（仮決め（自走）。アドバイザーに確認）: SH-M3-4a2 IronCalc の数値の表示の偶数丸め（1234.5 を ¥1,234）は fork せず、ppew-sml の表示の経路で値を先に丸めて（有効15桁→書式の小数桁で 0 から遠い方へ）Excel と同じにした。TEXT 関数の偶数丸め（TEXT(1234.5,"#,##0")="1,234"）は計算の結果で外から直せないので既知の差として残す（fork は実物の見本の後で判断。消費税の .5 はよく出るので軽く扱わない）。捨てた案: 直さず既知の差として記録するだけ（私の最初の案）、IronCalc を fork。覆すとき: crates/ppew-sml/src/round.rs。
- D-045 2026-11-27（仮決め（自走））: SH-M3-5a 行・列の挿入削除の元に戻すは、操作の前のブック全体（IronCalc の Workbook と PPEW の frozen・dirty・base・書式の控え）を控えて戻す（逆の操作では削除で #REF! になった参照や消えたセルを戻せないため）。範囲の端を消したときの縮め（SUM(A1:#REF!)→SUM(A1:A4)）・名前の定義の移動・動かした定数セルの置き直し（IronCalc の移動で文字の 0012 などが数値に化ける）は fork せず ppew-sml で前後に処理。挿入削除が当たっている間と、構造の歩が200歩の履歴から落ちたセッションは保存を断る（SH-M5-1 で書く）。捨てた案: 逆の操作で戻す、IronCalc を fork。注意: 1歩ごとにブックを複製するので大きな表で重い（shortcut 印）。覆すとき: crates/ppew-sml/src/edit.rs。
- D-046 2026-11-29（仮決め（自走））: SH-M3-6a コピー貼り付け。(1) 他のアプリから貼るタブ区切りの文字は利用者のセルの入力と同じに扱う（`=` で始まれば数式）。CLAUDE.md の「CSV を数式として評価しない」はファイルを開く話で、貼り付けは利用者の操作（Excel も同じ）。既存の SetInputs を通るので数式の長さ・入れ子の上限がかかり、IronCalc に通信する関数は無い。(2) 参照のずらしは IronCalc の `extend_copied_value`（最後の行を超えても #REF! にしない）・切り取りの関数（pub(crate)・別シートを追わない）を使わず、ppew-sml で数式の木を書き直す（fork しない）。既知の差: 切り取りで名前の定義・条件付き書式・リンク・コメント・入力規則の参照は追従しない、結合を含む範囲の別シートへの切り取り・配列数式は断る。捨てた案: 貼った文字を数式として評価しない（Excel と違い、表計算どうしの貼り付けが壊れる）。覆すとき: crates/ppew-sml/src/edit/clipboard.rs と `paste_text_edit`。
- D-047 2026-11-29（仮決め（自走））: SH-M3-7a オートフィルは IronCalc の `auto_fill_rows`・`auto_fill_columns` を使わず ppew-sml（edit/autofill.rs）に自前で書いた。理由: UserModel を使わない（D-043）、連続の判定 `detect_progression` は pub(crate)、数値が等差のときしか進まず1セルの日付や「Item 1」も進まない（Excel と違う）、日本語の曜日・月の名前が無い。参照のずらしは clipboard.rs と共通。既知の差: 結合が掛かると断る（Excel は同じ形なら繰り返す）、月ずつは日が全部同じときだけ、時刻だけのセルも1日ずつ進む（Excel は1時間ずつ）、全角数字は連番にしない。捨てた案: IronCalc の auto_fill を使う。覆すとき: crates/ppew-sml/src/edit/autofill.rs。
- D-048 2026-11-29（仮決め（自走））: SH-M3-8a 並べ替えとオートフィルター。IronCalc 0.9.1 にシートの並べ替え・オートフィルターの API が無い（SORT 関数とテーブルの autoFilter だけ）ので ppew-sml（edit/sort_filter.rs）に自前で書いた（fork しない）。並べ替えは clipboard.rs の `commit_plan`・`moved_formula` を使い回す。フィルターの状態とフィルターで隠した行は PPEW 側（History）に持ち、手で隠した行と分ける。並べ替えは隠れた行を動かさない（Excel の決まり。出典は記憶の Microsoft サポート記事で要確認）。ファイルで隠れていた行は ws.rows の hidden も残す（開いただけで SUBTOTAL が変わらないように）。フィルターの保存は SH-M5-1 まで Unsupported。既知の差: 文字の順はコードポイント順、`*`・`?` のワイルドカード無し、IronCalc の SUBTOTAL はこのフィルターで隠した行を無視しない、編集で再適用しない、隠れた行もコピーされる、列の並べ替え無し。覆すとき: crates/ppew-sml/src/edit/sort_filter.rs。
- D-049 2026-11-29（仮決め（自走））: SH-M3-9a 検索・置換と枠の固定。ワイルドカード（`*`・`?`・`~`）の照合は自前（regex を足さない）。複数シートへの1歩の入力に `Edit::SetInputsInBook` を足した。置換は入力し直すのと同じ扱い（"abc1" から abc を消すと数値 1）で、値だけで当たったセルと配列数式は置換しない。置換の結果には数式でなくても入力の上限（check_formula）をかける。全件の一覧とすべて置換の上限は 10 万（FIND_MAX_CELLS）。枠の固定は IronCalc の `set_frozen_rows/columns` を使い SheetSnap で元に戻す、保存は SH-M5-1 まで Unsupported。既知の差: 全角半角を常に区別、`*` は左から最長、8,192 文字を超えるセルがあるとすべて置換を断る、空の検索語は何にも当たらない、sheetView が複数・frozenSplit は固定なしに見える、行列の挿入削除での固定の追従は未確認。覆すとき: crates/ppew-sml/src/edit/find.rs。
- D-050 2026-11-29（仮決め（自走））: SH-M3-10a 条件付き書式と入力規則の編集。(1) 条件付き書式は IronCalc の API（add・update・delete・raise・lower）を使う（fork しない）。IronCalc の中の優先順位は大きいほど勝つ（読み込みで `max+1-p` に裏返す。ironcalc-0.9.1 import/conditional_formatting.rs:727）ので、PPEW の一覧は Excel の向き（1 が先）に直して返す。元に戻すはシートの控えに CF の一覧を足して入れ替える。(2) 入力規則は IronCalc が読まないので、PPEW が開くときにシートの XML（`<dataValidations>` と x14 の extLst）から読み、シートごとに履歴側に持つ。判定は Excel の判定を数式にし、ブックの写しに入力を入れて一時的な条件付き書式として評価する（公開 API にセルの位置で数式を評価する入口が無い。重いので shortcut 印）。(3) 変更が残る間の保存は Unsupported（SH-M5-1。読めなかった規則・x14 由来・imeMode などはモデルに無いので、保存は元の XML に合わせ込む）。記憶で決めた値（要確認）: 直書きのリストの 255 文字、上位下位の 1000・% の 100、日本語の既定のエラー文、リストの照合は大文字小文字を区別しない。既知の差: 貼り付け・切り取り・並べ替え・オートフィルで規則が付いて行かない、行列の挿入削除で入力規則の中の数式は動かない、重なる入力規則は断る、条件付き書式で黒い文字にできない（Dxf::apply_to が #000000 を重ねない）。覆すとき: crates/ppew-sml/src/edit/cond.rs・validation.rs。
- D-051 2026-11-29（仮決め（自走）。アドバイザーに確認）: SH-M4-1 Sheets のグラフの表示に、共有の層へ足すだけの公開 API を入れる。(1) ppew-core model: `ChartKind::Area`（enum は non_exhaustive でないので、ppew-ooxml の網羅的な match（save_pml/new_chart.rs）を同じ手順で直す）。(2) ppew-ooxml: `pub fn read_chart_part(pkg: &Package, part: &str) -> Result<(Chart, Vec<SeriesRefs>, Vec<String>), LoadError>`（SeriesRefs{name,cat,val,x: Option<String>} は Chart::series と同じ並び・同じ数。最後は plotArea の中のグラフの要素名の全部＝3D・組み合わせの判断用）、`kind()` で areaChart→Area。model の Series に欄を足さないのは他の crate の初期化を壊さないため。(3) ppew-core chart: `&Chart` と `Size` から描画命令を返す公開の入口と、折れ線・円・散布図・面の描画（いまは棒だけで、Slides でもこれらは枠だった。Slides の見た目が変わるので snapshot を意図して更新し、PowerPoint との見比べを手動確認待ちへ）。`&Package`＋部品名の形は Writer の .docx のグラフ（同じ c:chartSpace）でもそのまま使え、Writer・PDF の SPEC と食い違わない。それまで ppew-sml は種類名だけを仮に判定する（shortcut）。手順は ROADMAP の SH-M4-1a〜1e。覆すとき: ppew-ooxml/src/chart.rs と ppew-core/src/chart/。
- D-052 2026-11-29（るりあ）: cargo mutants はマイルストーンごとの全体の検査をやめ、保存・読み込み（ファイルを書き換える・解釈する所: ppew-ooxml の save 系、ppew-sml の save.rs・guard.rs・読み込み、ppew-core::package など）を変えたときだけ、そのファイルに絞って回す。版上げは check.sh の合格で行う。理由: M3 の範囲が 4,755 件で半日〜1日かかり、自分専用のアプリでは表示・操作の細かいテストの穴は使いながら直せるが、保存でファイルが壊れるのは痛いため。SH-M3-13 の途中で止めた結果（target/mut/m3-*）は使わない。覆すとき: CLAUDE.md 4章・ROADMAP 5章。
- D-053 2026-11-29（仮決め（自走）。アドバイザーに確認）: Slides の canvas（walk・paint・face・FontRegistry）を ppew-ui に移して Slides と Sheets で共用する（SH-M4-1g）。そのため ppew-ui が ppew-core に path 依存する（ppew-core・ppew-ooxml は GPUI に依存しないまま。CLAUDE.md 3章と矛盾しない）。公開するのは Slides と Sheets が呼ぶものだけ。理由: SH-M4-1f で Sheets が paint を写し、face.rs を `#[path]` で Slides から読み込んでおり、face.rs が `crate::` を使うと Sheets のビルドが壊れるため。覆すとき: crates/ppew-ui/Cargo.toml と canvas の移動。
- D-054 2026-11-29（仮決め（自走））: SH-M4-3 ピボットの読み込み。上限を超えた・壊れたピボットは読まずに飛ばし、警告を1つ出してファイルは開く（表示は保存されたセルの値のまま、部品は元のバイトのまま書き戻す）。上限は SmlLimits の既存の欄を使い回す（レコード数≦max_rows、フィールド数≦max_cols、値の数と共有項目の合計≦max_cells）。フィルターの item はそのフィールドの `<items>` の並びの位置として読み、共有項目の番号に引き直す（仕様書の原文では未確認）。覆すとき: crates/ppew-sml/src/pivot/mod.rs。
- D-055 2026-11-29（仮決め（自走））: SH-M4-4 ピボットの集計と「更新」。(1) `compact` 属性の無い表はコンパクト形式（ECMA-376 の既定値が true で Excel は true のとき書かない。依頼の「分からなければ表形式」より仕様を優先）。(2) 見出しの既定の文言は日本語版 Excel（行ラベル・列ラベル・総計・「〇〇 集計」・(空白)・(すべて)・値）、ファイルに属性があればそれを使う。(3) 隠した項目（h="1"）は軸に無いフィールドでもレコードから除く。(4) 更新は見出しの名前（大文字小文字を区別しない）でフィールドを対応させ古い共有項目を引き継ぐ。列が無い・見出しが空なら断る。(5) 行・列の挿入削除の後の更新・差し替えは断る（location と元の範囲をずらさないため）。定義・キャッシュを変えたピボットの保存は Unsupported（SH-M5-1）。覆すとき: crates/ppew-sml/src/pivot/calc.rs（PivotLayout::default）・edit/pivot.rs。
- D-056 2026-11-29（仮決め（自走））: SH-M4-5 ピボットの画面。(1)「Σ 値」は箱に出さず動かせない（ppew-sml が列の最後に置き直すので、Σ を行に置いたファイルは最初の変更で列へ移る）。(2) 値に足した・集計を変えたフィールドの名前は「合計 / 列名」の形に付け直す。(3) 値に足すときは数値だけの列なら合計、それ以外は個数。(4) 値の箱から行・列・フィルターへはコピーでなく移す。(5) フィルターは1項目か (すべて) だけ。覆すとき: crates/ppew-sheets/src/pivot_ui.rs。
- D-057 2026-11-29（仮決め（自走））: SH-M4-2a グラフの編集。データ範囲は「1行目が系列名、1列目が分類（散布図は x）、残りの列が1列ずつ系列」（2行・2列以上）。読み込んだグラフの範囲は参照を全部囲む範囲として出し、変えない限り元の参照を使う。軸のタイトルは位置で決める（下=x・左=y、円は無し）。MoveChart は置き方（2セル・1セル・絶対）を変えない。色の不透明度は捨てる。c:f のシート名は常に '…' で囲む。空のタイトルは「無し」で autoTitleDeleted=1。種類か範囲を変えると plotArea のグラフ要素と軸を作り直す（データラベル・軸の書式・gapWidth は消える）。覆すとき: crates/ppew-sml/src/edit/chart.rs・chart_save.rs。
- D-058 2026-11-29（仮決め（自走）。アドバイザーに確認）: ppew-ooxml に部品の追加・削除ができる保存の入口 `save_with_parts_to_vec(pkg, changes, removed)` を公開する（中身は既存の pub(crate) write_zip を allow_new=true で包むだけ。save_presentation* と同じ使い方）。理由: Sheets のグラフの作成・削除で chart・drawing・rels の部品と Content_Types の Override を足し外す必要があり、いまの save_with_changes_to_vec は新しい部品を UnknownPart で断る。.pptx の new_chart の書き手は埋め込み Excel 前提で Sheets には使えない。覆すとき: crates/ppew-ooxml/src/lib.rs。
- D-059 2026-11-29（仮決め（自走））: SH-M5-3 自動保存。(1) ppew-ui に GPUI に依存しない `files`（控え・外での変更の検出・一時ファイルに書いて差し替える write_unless_changed）を置き Slides と共用（ppew-ui の「GPUI の部品だけ」の例外）。(2) 外での変更の選択肢は Sheets が「読み直す / このまま上書き / 別名で保存」、Slides は「読み直す / 自分の編集を別名で保存」で食い違う（SPEC 5章は「Slides と同じ」）。Sheets の3つの方が上書きの前に外の版も控えに取るので安全で、Slides を合わせる方向で後で揃える（ui-engineer）。(3) 保存のバイト列は主スレッドで作る（Workbook を別スレッドへ渡せない、shortcut）。(4) .xls は上書きせず自動保存も止める（.xlsx での別名保存は SH-M5-3b・3c）。覆すとき: crates/ppew-ui/src/files.rs・crates/ppew-sheets/src/autosave.rs。
- D-060 2026-11-29（仮決め（自走））: SH-M4-6 でピボットを新しく作る操作が無いと分かった（AC-022 の「作る」、PLAN M4 の終わりの状態）。SH-M4-7a（ppew-sml の Edit）・7b（画面の入口）を M4 に足し、終わってから M4 の版（1.5.5）を上げる。変えた・作ったピボットの保存は SH-M5-1 の範囲に入れる（M4 では Unsupported のまま）。
- D-061 2026-11-29（仮決め（自走））: SH-M5-3b 元の zip が無いとき（.xls・.csv を開いた後の .xlsx での別名保存）は `save_xlsx_new(wb)` で IronCalc の書き出し（save_xlsx_to_writer、catch_unwind で包む）を使う。元の部品が無いので D-038 の「部品を落とす」理由は当てはまらない。PPEW だけが持つ中身（グラフ・ピボット・入力規則・オートフィルター・既定から変えた印刷設定・外部参照の保存値）が1つでもあれば Unsupported で断る（shortcut）。行列の挿入削除やシートの変更の後でも断らない。覆すとき: crates/ppew-sml/src/save.rs。
- D-062 2026-11-29（仮決め（自走））: SH-M4-7a ピボットの作成。`Edit::AddPivot{source_sheet,source,dest: PivotDest{NewSheet|Cell},rows,cols,pages,data}`。新しい表の名前は「ピボットテーブルN」、新しいシートでは A3（フィルターが2つ以上なら「フィルターの数＋2」行目）、作るたびに別のキャッシュ、行列の挿入削除の後は作成も断る。sheet_charts.xlsx はわざと壊した chart8.xml と関係の無い rId77 があるので openpyxl では開けないままで正しい（外部ツールでの確認は別の見本で）。覆すとき: crates/ppew-sml/src/edit/pivot.rs。
- D-063 2026-11-29（仮決め（自走））: SH-M5-3c CSV。先頭バイトで .xlsx/.xls と分かればそちらで開き、拡張子が .csv/.tsv のときだけ CSV として開く。上書き保存は元の文字コードと区切りのまま。行の上限で途中までしか読めなかった CSV は上書きを断る（別名保存はできる。切れたかは警告の有無で判定、shortcut）。文字コードを選ぶダイアログは ppew-sml に置き換えありの読み込みが無いので SH-M5-3e へ。覆すとき: crates/ppew-sheets/src/csv_open.rs。
- D-064 2026-11-29（仮決め（自走））: SH-M5-1a 幅・高さ・非表示の保存。変えたシートだけ `<cols>`（変えた所の境目で分け、他の属性を写し、隣の同じ片はまとめる）と `<row>`（違う行だけ ht・customHeight・hidden）を書き換える。自動で広げた行の高さは customHeight なしで ht だけ、編集したセルのある行だけ（根拠 ironcalc-0.9.1 import/sheet_data.rs:306-308、ECMA-376 §18.3.1.73 は未確認）。新しい `<col>` の width はモデルの値。覆すとき: crates/ppew-sml/src/layout_save.rs。
- D-065 2026-11-29（仮決め（自走））: SH-M5-3e CSV の文字コード。置き換えて読んだ（U+FFFD）ファイルの上書きは警告でなく断る（元の文字が失われるため、MSG_CSV_REPLACED）。文字コードを指定せず置き換えを選ぶと UTF-8 として置き換える。UTF-16 は encoding_rs が書けないので入れない。覆すとき: crates/ppew-sml/src/csv.rs。

## D-066 列の幅の単位・行列の挿入削除の保存（仮決め（自走）、2026-11-29）
- 列の幅: モデルとファイルはどちらも余白込みの値（ファイルの width）で持つ。換算は画面へ出すとき（col_widths）と文字数で受け取るとき（SetColumnWidth）だけ。式は ECMA-376 Part 1 §18.3.1.13（文字数→width `Truncate([{n×7+5}/7]×256)/256`、width→px `Truncate(((256×w+Truncate(128/7))/256)×7)`）。最大桁幅は Calibri 11 の 7px に固定（既定の文字が違う本でも。shortcut 印）。見本 style_basic・style_fonts の B:C を 20.7109375 に。
- 行・列の挿入削除の保存（SH-M5-1c、struct_save.rs）: 元の XML を操作順に動かす。式は開き直したブックと今の式を比べて違うものだけ書く。理解できないもの（ピボット・同じ向きの改ページ・sqref を含む extLst・知らない関係・コメントのあるセルの削除・テーブル列の中・式の変わる配列数式など）が影響を受けるときは黙って壊さず Unsupported で保存を断る。calcChain は外す。

## D-067 自動保存・控え・外での変更の共通化の置き場所（仮決め（自走）、2026-11-30）
- SH-M5-2（🛑）: 既定の答えは「ppew-slides の実装を ppew-core に移す」だが、D-059 で GPUI に依存しない `crates/ppew-ui/src/files.rs` に共通化済み（ppew-slides の autosave.rs・external.rs・open.rs も `ppew_ui::files` を使い、二重の実装は無い。各アプリの autosave.rs は保存の時機の状態だけ）。ppew-ui のまま済みにする。理由: 使う側（Slides・Sheets・Writer・PDF）はすべて GPUI アプリで ppew-ui に依存する、ppew-core に移すと公開 API が変わり SH-M5-5s5（files.rs の修正）とぶつかる、後で機械的に移せる。捨てた案: ppew-core へ移す。アドバイザーに確認。
- 外での変更の選択肢の食い違い（D-059 (2)、SPEC 5章「Slides と同じ」）は SH-M5-2b で Slides を Sheets の3つに揃える。覆すとき: crates/ppew-ui/src/files.rs を ppew-core へ移し、各アプリの use を直す。

## D-068 書式の保存（仮決め（自走）、2026-11-30、SH-M5-1d）
- 元の styles.xml の numFmt・font・fill・border・xf はそのまま残し、新しい書式だけを末尾に足して count を合わせる。新しい書式は開いた時の xf の XML を写して変わった所だけ差し替える（10.5pt・charset・二重下線・protection・indent を残すため）。元にある xf の番号は開いた時と違っても元の XML ごと使う（並べ替え・書式の貼り付けで動いた xf を運ぶため）。新しい numFmt の番号は 164 以上の空き番号。罫線の種類名は自前の対応表（IronCalc の Display が仕様と違う綴りを返す）。History.broken の本は保存を Unsupported で断る。
- 既知の差: 10.5pt は画面で 11（IronCalc が "10.5" を整数で読めない）。IronCalc が同じ見た目の元の xf を選ぶと読み落とした中身は戻らない（shortcut 印）。書式を外したセルは空の `<c/>` で残る。覆すとき: crates/ppew-sml/src/style_save.rs。

## D-069 枠の固定・オートフィルター・並べ替えの保存（仮決め（自走）、2026-11-30、SH-M5-1e1）
- 並べ替えはセルの保存だけで、シート直下の `<sortState>` は元のまま（Excel で古い矢印が出ることがある＝既知の差）。
- `<autoFilter>` を書き直すとき、元の sortState は範囲が同じときだけ残し extLst はいつも残す。xr:uid・hiddenButton・showButton は引き継がない。PPEW が読めない列の条件（色・上位など）がある元のフィルターを変えて保存すると Unsupported（解除は保存できる）。文字の条件の `*`・`?`・`~` は `~` を付けて書く（読み込みでは読めず、開き直すと「読めない条件」）。`_xlnm._FilterDatabase` は足しも直しも消しもしない（既知の差）。
- 枠の固定: 区画を指す selection を外し、固定した区画の selection を1つ書く。sheetView が2つ以上のシートは Unsupported（IronCalc が固定なしと読む）。CT_Worksheet の scenarios・sortState・dataConsolidate・customSheetViews の位置は要確認。覆すとき: crates/ppew-sml/src/view_save.rs。

## D-070 道具バーの並びと貼り付けのボタン（仮決め（自走）、2026-11-30、SH-M5-5u7）
- 幅 1280 に収めるため、道具バーを SPEC 9章（SPEC:103）の並び（書式 → 昇順・降順 → フィルター → グラフ → ピボット → PDF、検索は右端）にし、表示形式の6ボタン（右パネルに残る）と値だけ・書式だけの貼り付けの2ボタン（SPEC の並びに無い）を外した。貼り付けの2つはコマンド検索からだけ使える。捨てた案: 2段の道具バー・ボタンを小さくする。覆すとき: crates/ppew-sheets/src/ui_layout.rs の `Tool`。
- 循環参照の文言は SPEC:155 の「循環参照があります: Sheet1!A1」（複数は「… ほか n か所」）。

## D-071 閉じるときの保存（仮決め（自走）、2026-11-30、SH-M5-5u8）
- ⌘W・⌘Q・閉じるボタンで、書ける本の残りの編集は書いてから閉じ、保存中は書き終わるまで待つ。書けない本（上書きしない・外で変わって止まった・書けない場所・控えを作れない・まだ保存できない編集・前の保存が失敗）は問いを出す。見出し「保存していない変更があります」、ボタン「別名で保存 / 保存せずに閉じる / やめる」（SPEC に文言が無いので仮）。答えずに閉じた・知らない番号は「やめる」。前の保存が失敗した本は閉じるときにもう一度は書かずに聞く（Dock の終了・ログアウトだけは `on_app_quit` で一度書く。200ms しか待たれないので同期で書く。その時に裏で保存中なら後の編集は残らない＝shortcut）。保存先の無い本（--demo）はそのまま閉じる。覆すとき: crates/ppew-sheets/src/autosave.rs の `on_close`・save_view.rs。

## D-072 入力規則の保存（仮決め（自走）、2026-11-30、SH-M5-1e2）
- 規則を変えたシートだけ `<dataValidations>` を書き直す。元の規則を読み直して今の規則と同じものは元の XML のまま（imeMode など）、読めない規則も元の文字のまま、新しい・変えた規則は後ろに足して count を合わせる。開始タグの属性は残し、0個なら要素ごと外し、元に無ければ CT_Worksheet の順に入れる。x14（extLst）の規則は触らず、変えた・消したときは Unsupported。挿入削除をしたシートの規則を変えたときも Unsupported（規則の式が動かないため）。
- 既知の差: 変えた規則の imeMode などは落ちる、開き直すと並びが「本体の後に x14」、日付は `DATE(y,m,d)` で書く、`9:30` は文字で書く、シート名の変更で規則の中のシート名は直らない、題・文の長さに上限なし。覆すとき: crates/ppew-sml/src/view_save.rs。

## D-073 開く・読み直す前の確認（仮決め（自走）、2026-11-30、SH-M5-5u8b）
- ⌘O で別のファイルを開くときは D-071 と同じ決まり（書ける本は書いてから、書けない本は「別名で保存 / 保存せずに開く / やめる」）。「読み直す」は外の版を採る操作なので同じ場所へは書かず、編集があれば必ず聞く（見出し「読み直すと、保存していない変更は消えます」、ボタン「別名で保存 / 保存せずに読み直す / やめる」）。途中で別名で保存しても読み直すのは元の場所。文言は SPEC に無いので仮。
- 重なった頼みは「終了 > 閉じる > 開く・読み直す」で強い方を残し、2つ目の開く・読み直すは捨てる。待つ間は通知に「保存中…（書き終えてから続けます）」。既知: 問いの最中に ⌘Q が来て「やめる」を選ぶと終了の頼みも消える、「保存せずに開く」の後で開けなかったとき前の本は戻らない。覆すとき: crates/ppew-sheets/src/autosave.rs の `Leave`、save_view.rs の request_close・finish_close。

## D-074 条件付き書式の保存（仮決め（自走）、2026-11-30、SH-M5-1e3。D-050 (3) の条件付き書式の Unsupported を置き換える）
- 変えたシートだけ書き直す。元の XML を IronCalc と同じ順（本体 → x14 の expression・iconSet）に歩いて開いた時の規則に当て、数・範囲・種類が合わなければ Unsupported。同じ規則は元の XML のまま priority だけ付け直し、読めない規則は元の文字のまま。新しい・変えた規則は本体の最後の `<conditionalFormatting>` の後に足す（セルの値・上位下位・データバー・カラースケール・数式の5種類。ほかは Unsupported）。priority は IronCalc の番号の大きい順に 1..N（D-050 の向き）、x14 の priority も同じ並びで書き換える。x14 の規則・x14 の id でつながったデータバーを変えた・消したら Unsupported、挿入削除と同じシートでの変更も Unsupported。新しい dxf は `<dxfs>` の末尾に足し番号は「ファイルの dxf 数 + j」、同じ見た目はまとめる。
- 既知の差: 新しいデータバーは Excel 2007 の形（x14 なし）、読めない規則が上にあると足した規則と同じ番号になり足した方を先にする、`<b val="0"/>` を IronCalc が太字と読む、変えた規則の余分な属性は引き継がない。覆すとき: crates/ppew-sml/src/cond_save.rs。

## D-075 Slides の外での変更の選択肢を Sheets と揃える（仮決め（自走）、2026-11-30、SH-M5-2b。D-067 の続き）
- Slides の通知バーを「読み直す / このまま上書き / 別名で保存」にした（前は「読み直す / 自分の編集を別名で保存」）。このまま上書きは外の版を控えに写してから書き、写す前後で形が変わった・控えが作れない・消えたときは書かない。.ppt・パッケージの無い資料・閲覧モードでは出さない。読み直す前の問いは D-073 と同じ文言。slides/SPEC.md・CHECKS.md の AC-020 の文言を直した。新しい文言（MSG_OVERWRITE_NO_BACKUP ほか）は仮。ppew-ui の MSG_MISSING は前のまま。覆すとき: crates/ppew-slides/src/external.rs・viewer/save.rs と SPEC の AC-020。

## D-076 既存のピボットの保存（仮決め（自走）、2026-11-30、SH-M5-1f1）
- 開いた時の控えと比べて変えた表とキャッシュの部品だけを書き直す（変えていないものは元のバイト）。書き直した表からは rowItems・colItems を外し、そのキャッシュに refreshOnLoad="1" を付けて Excel に開くとき作り直させる（同じキャッシュの触っていない表も開くとき集計し直される）。共有項目は元の並びの後ろに足すだけ（隠した項目・並び・フィルターの番号を守る）。共有項目を並べるのは元から並べていた・軸やフィルターに置いた・隠した項目や並びがあるフィールドだけで、ほかはレコードに値を直接書く。項目の sd・n は付け直さない（shortcut）。ピボットのあるシートの削除は保存できる（表はシートと消え、キャッシュは残る）。
- まだ Unsupported: 行・列の挿入削除と一緒、新しく作った表（1f2）、fieldGroup・OLAP のあるキャッシュ、元データから列が無くなった更新、書式・ラベルの絞り込みのある表でフィールドの並びが動く変更。覆すとき: crates/ppew-sml/src/pivot/write.rs。

## D-077 新しいピボットの保存（仮決め（自走）、2026-11-30、SH-M5-1f2）
- 新しく作った表は保存のとき `free_name` で空いた部品番号を取り、骨組みを書いてから 1f1 の write_table・write_cache で中身を入れる（表・キャッシュ・レコード・関係・Content_Types・workbook.xml の pivotCaches）。
- 元データのシート名の変更は「直す」: 名前の変更でメモリ上のキャッシュの元シート名も追い、保存ではキャッシュの worksheetSource の sheet だけ書き換える（グラフの参照と同じ考え。元に戻すは whole_snap）。捨てた案: Unsupported にする。
- ピボットのある本での行・列の挿入削除は Unsupported のまま（struct_save::guard が断る。location・元の範囲・pivotArea の3部品にまたがるため）。捨てた案: ずらして書く。
- 既知: 表を消して残ったキャッシュは名前変更を追わない。項目の sd・n は書かない（shortcut）。覆すとき: crates/ppew-sml/src/pivot/write.rs・edit/pivot.rs の rename_pivot_sources・edit.rs の run_sheet。

## D-078 未対応の関数の綴りと入力した印（仮決め（自走）、2026-11-30、SH-M5-5u3b）
- IronCalc が小文字で返す未対応の関数は、数式バー・formula_cells・保存の `<f>` で大文字に戻す。保存では AGGREGATE にだけ `_xlfn.` を付ける（付けないと Excel が #NAME?）。ユーザー定義の関数は式の綴り（行列の挿入で IronCalc が読み直すと小文字に戻る、shortcut）。
- 開いた後に入力した未対応の関数のセルは「評価しないセル」の控えに FrozenKind::Typed を足して印を付ける（元に戻す・移動・コピーに付いていく）。値は IronCalc の結果。1x1 の動的配列になるそのセルだけ普通の `<f>` で書く。save_xlsx_new が断るのは保存値を持つ外部参照・Web 関数のセルだけに狭めた。
- 捨てた案: 知らない関数を含む 1x1 の動的配列を全部普通の式で書く（5u3c で扱う）。覆すとき: crates/ppew-sml/src/fn_case.rs・save.rs の render_cell・fix_new_formulas。

## D-079 関数の保存の綴りを IronCalc の書き出しに揃える（仮決め（自走）、2026-11-30、SH-M5-5u3c）
- 元の .xlsx を残す保存の `<f>` は IronCalc 自身の `to_excel_string` で作る（`_xlfn.`・LET の `_xlpm.` が付く。一覧の出典は ironcalc_base 0.9.1 functions/mod.rs の to_xlsx_string、MS-XLSX の原文とは未照合）。IronCalc が CEILING にも `_xlfn.` を付けるので保存で外す（CEILING.MATH などは残す）。
- 知らない関数を含む 1x1 の動的配列は普通の `<f>` で書く（D-078 で捨てた案を採った。打ち間違い1つで本全体が保存できなくなるため）。SEQUENCE などの本当の配列は断るまま。
- 残り: 元を残す保存で LET を入れると断る、名前の定義・条件付き書式・入力規則の式は `_xlfn.` なし、開き直すと知らない関数は小文字。覆すとき: crates/ppew-sml/src/fn_case.rs・save.rs の render_cell。

## D-080 新しい表（仮決め（自走）、2026-11-30、SH-M5-5u2b）
- 新しい表は file なし・題名「無題」で、保存するまで自動保存と見張りを止める。⌘S は別名保存へ（ホーム・無題.xlsx）。起動画面からはそのウィンドウ、編集画面からは新しいウィンドウ。起動引数 `--new`。
- D-071 を広げ、編集のある新しい表は閉じる前に「別名で保存 / 保存せずに閉じる / やめる」を聞く。編集のある新しい表で「開く」は断って通知、編集が無ければそのまま置き換える。文言（「この表はまだ保存していません」ほか）は仮。
- shortcut: 問いを出せない終了（Dock・ログアウト）では新しい表の編集は残らない。覆すとき: crates/ppew-sheets/src/save_view.rs・sheet_view.rs。

## D-081 ピボットの読み込みの上限（仮決め（自走）、2026-11-30、SH-M5-5s3）
- H5: 共有項目からレコードへ写す文字（Text・Error・Date）の合計を `max_cells × 16` バイト（既定 160MB）までにし、超えたキャッシュは読まずに警告（D-054 と同じ）。捨てた案: CacheValue::Text を Arc<str> に（ppew-sheets の pivot_ui.rs が壊れる）。係数 16 は値1つの大きさ（約32バイト）との釣り合いで決めた仮の値。
- M4: location が i32 に入らない・max_rows / max_cols / max_cells を超える表は飛ばして警告。print.rs の parse_cell の列の桁あふれも直した（5s4 の L1 は済み）。覆すとき: crates/ppew-sml/src/pivot/mod.rs の read_records・location_fits。

## D-082 非表示のシートとタブの色（仮決め（自走）、2026-11-30、SH-M5-5u6b）
- 全部のシートが非表示の壊れたファイルは全部見せる。非表示のシートが残り見えるシートが1枚のときは削除を断る（Excel と同じ。文言「見えているシートが1枚だけのため削除できません」は仮）。色つきタブの文字は TEXT と BACKGROUND のうちコントラストの高い方。
- 残り: 検索・置換が非表示のシートに当たるとそのシートを出す（Excel は探さない。ppew-sml の検索側で飛ばす）。覆すとき: crates/ppew-sheets/src/sheet_tabs.rs。

## D-083 数式の演算子の上限と計算のスタック（仮決め（自走）、2026-11-30、SH-M5-5s4）
- SmlLimits.max_formula_ops = 1,024（debug で1段約 6.5KB、64MB のスタックで約8倍の余裕）。読み込み・入力・貼り付け・置換・入力規則・条件付き書式の式すべてで check_formula が数え、1つでも超えればファイル全体を断る。数え方は多め（`1E-5` の `-`・`<=` の2文字・引用符のシート名の中も数える）。捨てた案: 構文木を作って深さを測る。
- `on_calc_stack`（64MB のスレッド、thread::scope）を ppew-sml に置き、画面からの差し替えは sheets-ui（5s4b）。CSV の上書きは save_csv_checked（元の文字コードに無い文字は MSG_CSV_UNMAPPABLE で断る）。
- 5u6c: ブック全体の検索・置換は非表示のシートを飛ばす（全部非表示のファイルと今のシートだけの検索は探す）。覆すとき: crates/ppew-sml/src/guard.rs の check_formula・lib.rs の on_calc_stack・edit/find.rs の scan。

## D-084 画面から計算のスタックを使う形（仮決め（自走）、2026-11-30、SH-M5-5s4b）
- 深い再帰が起きる操作（開く・入力・元に戻す・写しの cell_input・検索置換・入力規則の判定・保存・本を捨てる）を呼ぶたびに on_calc_stack で包む（1回の確定でスレッド最大3本）。捨てた案: Workbook を持つスレッドを1本立てる（doc.wb を読む所が多く変更が大きい）。スレッドを作る費用は AC-032 の計測（SH-M5-4）で見る。
- CalcPanicked: 本を変える操作なら Doc.broken を立てて以後の編集と保存を断る、読むだけなら通知だけ。
- 元の文字コードに無い文字で CSV の上書きを一度断ると、別名で保存するまで断ったまま（置き換えた CSV と同じ）。覆すとき: crates/ppew-sheets/src/sheet_view.rs の Doc::calc・csv_open.rs の save_bytes。

## D-085 挿入削除の元に戻すの控えを to_bytes で詰める（仮決め（自走）、2026-11-30、SH-M5-4d・4f）
- D-045 の whole_snap を IronCalc の Model::to_bytes（bitcode）にし、戻すときは from_bytes で作り直す。5000行で挿入200歩の RSS が +1430MB → +257MB、速さは同じ（挿入200歩 130秒・戻す 47秒は前から遅い）。run_structure は操作の前に対象のシートだけ一時的に複製する。
- 4f: 計算が落ちた本の文言は ppew_sml::CALC_BROKEN_MSG（既存の edit::BROKEN、SPEC に文言なし）に揃え、refuse_broken もこれで断る。覆すとき: crates/ppew-sml/src/edit.rs の whole_snap・restore_structure。

## D-086 AC-010 の「更新」は MVP の後へ（仮決め（自走）、2026-12-01、SH-M5-5r3）
- 決めたこと: AC-010 を (a)「保存済みの値を出し、他のファイルを読まない」と (b)「確認して更新したときだけ外部ブックを読む」に分ける。(a) は満たしている（`ppew_sml::Workbook::external_ref_cells` は FrozenKind::External で凍らせたセル）。(b) は MVP の後に回す。CHECKS の AC-010 は「一部合格」に直す（SH-M5-6 で grader）。
- 理由: IronCalc は外部リンク（externalLink）を読まない（docs/vendor/ironcalc/API-NOTES.md:76）。「更新」で直せるのは externalLink のキャッシュだけで、それを参照する数式は再計算されないため、MVP の1手順で済まない（自前の評価か fork が要る）。アドバイザーに確認。
- 捨てた案: いま engine → ui で「更新」を作る（キャッシュの値を差し替えるだけで、式の結果は変わらず中途半端）。
- 将来作るときの条件: externalLink の Target が URL・UNC（`http:`・`\\server`）なら断る（ネットワーク禁止）。読む外部ファイルにも guard と上限をかける。
- 覆すとき: ROADMAP の SH-M5-5r3、docs/CHECKS.md の AC-010。

## D-087 AC-005 の警告は開いたときに1回（仮決め（自走）、2026-12-01、SH-M5-5r5）
- 決めたこと: .xls・.csv の「保存すると失われるものがある」警告は、保存の前ではなく開いたときに1回出す（crates/ppew-sheets/src/csv_open.rs:484）。
- 理由: 自動保存があり「保存の前」に毎回聞けないため。開いた時点で知らせれば、編集する前に判断できる（release 監査 指摘11）。
- 覆すとき: crates/ppew-sheets/src/csv_open.rs。

## D-088 広い範囲の書式は長方形で持つ（仮決め（自走）、2026-12-01、SH-M5-4c2）
- 決めたこと: 65,536 セル以上の範囲への書式は、セルを作らずシートごとの重ならない長方形と書式番号で持つ（crates/ppew-sml/src/edit/wide.rs、シートあたり 4,096 個まで、超えたらセルを作る）。効く順はセル＞範囲の書式＞行＞列＞既定。結合・貼り付け・オートフィル・並べ替え・ピボット・狭い範囲の書式は、掛かる所をセルにしてから当てる。動的配列がこぼれたら、そのシートの長方形を全部セルにしてやり直す。
- 理由: A1:Z100000 の書式で 260 万セルを作り apply 1.64秒・RSS +1.1GB だった（AC-032・メモリ）。長方形で 27ms・+22MB。同じ操作22種を前のやり方と比べる試験で同じ結果を確かめた（tests/wide_format.rs）。
- 捨てた案: 全セルを作る（今まで）、行・列の書式で近似する（範囲の外まで効いてしまう）。
- 既知の差: 長方形の所の空のセルで行が広がらない件は SH-M5-4c3 で解消（ppew-sheets の wide_need）。こぼれの見直しはセルの操作のときだけ（挿入削除で配列に変わると合わない。こぼれのある表は保存を断る）。materialize で分けた長方形は上限と比べていない（shortcut 印）。
- 覆すとき: crates/ppew-sml/src/edit/wide.rs（`set_wide_min_cells(i64::MAX)` で前のやり方に戻る）。

## D-089 印刷設定の改ページ・fitToPage（仮決め（自走）、2026-12-01、SH-M5-5r2b）
- 決めたこと: PrintSetupInfo に fit_to_page・fit_to_width_pages（属性なし=1、0=None）・row_breaks・col_breaks（手動 man="1" だけ、id＝新しいページの先頭の行・列 0 始まり、昇順・重複なし）を足す（足すだけの公開 API の変更）。上限は行・列それぞれ 1,026（crate 内の定数 MAX_PAGE_BREAKS。Excel の公表の上限、手元の資料では未確認）、超えた分は無視。
- 理由: AC-026 の手動の改ページと「N ページに合わせる」（release 監査の指摘）。自動の改ページは Excel が印刷のたびに計算し直すので読まない。
- 捨てた案: SmlLimits の欄にする（read_print_setups が SmlLimits を受け取らない）。
- 既知の差: 改ページ・fitToPage（自動・自動）だけのシートを含む本も「印刷設定のある本は新しい .xlsx に保存できない」の断りに当たるようになった（前は黙って捨てていた）。行・列の挿入削除で改ページはずれない（元の XML はそのまま保存）。
- 覆すとき: crates/ppew-sml/src/print.rs。

## D-090 保存の写し save_copy の費用は受け入れる（仮決め（自走）、2026-12-01、SH-M5-4e3、アドバイザーに確認）
- 決めたこと: `Workbook::save_copy()`（IronCalc の workbook を clone して Model::from_workbook で作り直し、PPEW 側の控えを写し、undo/redo は空）で保存を裏のスレッドに移す。写しを作る費用（共有の式で約 2〜3ms、1つずつ違う式 5 万個で約 57〜75ms）は画面のスレッドに残るが受け入れる。
- 理由: 費用の大半は IronCalc が式を読み直す時間で、詰めるには IronCalc に手を入れる必要がある（D-040: fork しない）。自動保存のときだけの一時的な止まりで、AC-032 の入力の経路ではない。
- 捨てた案: IronCalc を fork して式の木を写す。
- 覆すとき: ui 側の計測で目に見える止まりが出たら crates/ppew-sml/src/lib.rs の save_copy を見直す。

## D-091 PDF 書き出しの上限（仮決め（自走）、2026-12-01、SH-M5-5s6）
- 決めたこと: PDF は 1万ページ（MAX_PDF_PAGES）・100万セル（MAX_PDF_CELLS）を超えたら書き出しを断り「印刷範囲を狭めてください」と出す。内容の幅・高さは最低 72pt（余白の方を縮める、負・NaN・無限大の余白は 0）。非表示の行・列にかかる行・列全体の書式は印刷しない（Excel と同じ。非表示の行のセルの中身は今までどおり描く）。一時ファイルは pid＋通し番号、sync_all の後に閉じて rename。断る文言は ppew-core の PdfError::Encode を借りる（専用の種類は後で）。
- 理由: security 監査 H-1（悪意のある .xlsx で約105万ページ・数千万ページになり画面が固まる）・L-1。
- 捨てた案: 上限なしで裏のスレッドに逃がすだけ（メモリが尽きる）。
- 覆すとき: crates/ppew-sheets/src/pdf_export.rs の定数。
- 追記（2026-12-01 SH-M5-5u9）: D-091 の「非表示の行のセルの中身は描く」は取り消し。高さ 0 の行・幅 0 の列にかかるセルは描かない（結合はセル全体の大きさで判定）。断る文言は「PDF に書き出せません。ページ数が上限（1万ページ）を超えます。Excel で印刷範囲か拡大縮小を設定し直してください」の形（pdf_export::error_text）。D-073: 待つ間は「保存中…（書き終えてから続けます。やめるには Esc）」、Esc で離れるのをやめられる（保存は続く）。D-071: ⌘Q を通らない終了で裏の保存中なら、後の編集を今のスレッドで書き直す（Autosave::quit_rewrite。裏の保存が確かめてから差し替えるまでの隙間は shortcut 印の既知の差）。D-090: 写し・スレッドを作れないときは MSG_FAILED で次の編集で再試行、新しい表の初めての保存も裏で書く。保存中の表示は Slides・Sheets とも「保存中…」（ppew-ui Status::label）。

## D-092 グラフの系列と点の上限（仮決め（自走）、2026-12-01、SH-M5-5s14）
- 決めたこと: ppew-ooxml の chart.rs で、系列は 255 まで（ppew-sml の CHART_MAX_SERIES と同じ）、グラフ1つの点の枠は合計 1,000,000（各列の長さ＝ptCount と実際の idx の最大＋1 の大きい方を確保の前に枠から引く。1系列 100,000 は今のまま）。超えたら LoadError::Open(OpenError::PartTooLarge)（Slides はグラフ無し扱い、Sheets は Broken）。ptCount は末尾の空の点を数えるので長さには使い続ける。
- 理由: security 全体監査 H-2（ptCount だけで巨大な確保、系列の数に上限なし）。
- 捨てた案: ptCount で確保しない（末尾が空のセルの普通のグラフで軸の数が変わる）。Excel 2007 の「1グラフ 256,000 点」は出典未確認のため使わない。
- 覆すとき: crates/ppew-ooxml/src/chart.rs の MAX_SERIES・MAX_CHART_POINTS。

## D-093 結合の索引と IronCalc 0.9.1 への依り（仮決め（自走）、2026-12-01、SH-M5-4c5）
- 決めたこと: Edit::Merge の重なり判定を PPEW 側の索引で行い、IronCalc の merge_cells には結合の一覧を mem::take で外して渡す（1万個 112ms→19ms、10万個 10秒→171ms）。元に戻す用の控えは一覧の長さだけ持つ。
- 理由: 結合を1つずつ当てると件数の2乗。IronCalc 0.9.1 は一覧を重なりと隠れるセルの判定にしか使わない（行・列の挿入で IronCalc 自身も同じことをしている）。
- 危うさ: IronCalc を上げると前提が崩れうる。版は `=0.9.1` 固定で、tests の merge_indexed_same_as_ironcalc が気づく。数式のあるシートでは操作ごとの全セル走査（circular_cells・has_spill）が残る（shortcut の印）。
- 覆すとき: crates/ppew-sml/src/edit/merge.rs。

## D-094 XML の木のメモリ上限 256MB（仮決め（自走）、2026-12-01、SH-M5-5s15）
- 決めたこと: ppew-ooxml xml.rs で、木の見積もり（要素・属性・文字）を確保の前に引き、MAX_TREE_BYTES = 256MB を超えたら LoadError::Open(OpenError::PartTooLarge)。閉じた要素は shrink_to_fit。64MB の部品のピークは 1.1〜2.0GB → 380〜450MB（debug・parse 単体）。
- 理由: security 監査 L-3。根拠は Slides AC-024・AC-030（500MB 以下、docs/slides/SPEC.md:149,155）、Sheets AC-033（docs/sheets/SPEC.md:146）。実メモリは見積もりの最大 1.5 倍。
- 影響: 項目つきのグラフは値がおよそ 50 万点で D-092 の 100 万枠より先にこの上限に当たる（普通のグラフには無関係）。上限超えのノートのマスター・drawing・テーマが黙って「無い」扱いになる所は 5s16 で直す。
- 覆すとき: crates/ppew-ooxml/src/xml.rs の MAX_TREE_BYTES。

## D-095 空のセルははみ出さない・結合の索引（仮決め（自走）、2026-12-01、SH-M5-5s10）
- 決めたこと: ppew-sheets render_format.rs の overflow_cols で、空のセルは右へはみ出さない。描く表で幅 0 の列の空のセルは書式を引く前に外す。結合は MergeIndex（始めの行の順＋終わりの行の最大）で引き、答えは前の線形の merge_at と同じ。
- 理由: 空のセルが右の空の列を全部なめて列の数の2乗（2,000 列で 1.6 秒）。Excel でも空のセルははみ出さない。結合10万個のスクロール 152.88ms → 0.25ms。
- 変わる見た目: 幅 8px 未満の列の空のセルの塗り・選択の色が右の列へ広がらない。試験の本で図形 74,002 → 76。手動確認待ちに残した。
- 覆すとき: crates/ppew-sheets/src/render_format.rs の overflow_cols。

## D-096 Writer・PDF の手順を細かくしたときの仮決め（仮決め（自走）、2026-12-01）
- 決めたこと: docs/writer/STEPS.md（137 手順）と docs/pdf/STEPS.md（129 手順）を ROADMAP 1章の Writer・PDF 節に置き換えた（旧 ID との対応は各 STEPS の表）。その中の分かれ目は既定の案で:
  - Writer: .docx は ppew-wml が読み、保存は ppew-ooxml の既存の入口（ppew-ooxml の公開 API は変えない。XML の木の上限は ppew-wml 側に持つ）。版は G-11=A（番号は Sheets MVP の後で）。自作の見本は Python zipfile で XML を直接書く。ページ割りの持ち場（G-20）と ppew-ui への文字入力の移し替えは WR-M0-3・WR-M3-0 で決める。
  - PDF: 担当は ROADMAP 側の3人（pdf-engine・pdf-ocr・pdf-ui）、文書モデルと編集の型は pdf-engine。PDF の上限は ppew-pdfcore に持つ。テスト用の証明書はテストの中で毎回作りコミットしない（compliance.py が秘密鍵として止めるため）。AC-026 の「送信」は作らず、URL は確認の後に OS のブラウザへ（Slides の link.rs と同じ）。自動保存は ppew-ui files.rs（D-067）を使う。描画の流し方（PD-M1-2a）と依存の実名（PD-M0-4e）はその手順の 🛑 で決める。
- 理由: るりあの「手順を細かくしておく」（2026-12-01）。決めないと ROADMAP に入れられない所だけ既定で埋め、PoC の結果が要る所はその手順に残した。
- 覆すとき: docs/writer/STEPS.md の A 章・docs/pdf/STEPS.md の B・C 章。

## D-097 読み込みの上限を足す（ハイパーリンク・名前・結合・sheet の id）（仮決め（自走）、2026-12-01、SH-M5-5s11）
- 決めたこと: ppew-sml guard.rs で開く前に断る。ハイパーリンクの ref の面積を cells に足す（IronCalc の MAX_HYPERLINK_RANGE_CELLS と同じ: 1万以下はその面積、超えは 1。読めない ref は 1万）。tooltip・location・シートの rels の Target は 2,083 字まで、シート名 31 字・定義名 255 字まで（超えたら `Xlsx("名前か文字が長すぎる")`）。写すセル数×(tooltip＋location＋1＋最長の Target) の合計を SmlLimits::max_copy_bytes（256MiB）まで。(シート名＋名前と数式のバイト)×ワークシート数 256MB まで。シートごとの結合 SmlLimits::max_merges（10万）まで。局所名が id の属性が2つ以上の sheet は broken。
- 理由: security 全体監査 H-1・H-4・M-1・M-3。面積と長さだけでは 1万セル×1000個で約 60GB 写せるため写す量の合計も見る。
- 危うさ: 31・255・2,083 は Excel の仕様の値として書いた（出典未確認、コードのコメントにも明記）。日本語の URL が %エンコードで書かれると早く 2,083 に届くかもしれない（未確認）。SmlLimits に公開の欄が2つ増えた（既存は ..default() で壊れない）。
- 覆すとき: crates/ppew-sml/src/guard.rs の check_len・SmlLimits::default。
- 直し（2026-12-02、SH-M5-5s19）: シートの rels の Target の 2,083 字・シート名 31 字・定義名 255 字の断りはやめた（32 字・1000 字のシート名と 256 字の名前は IronCalc で開ける）。Target は写す量の予算だけで見て、数えるのは Type が hyperlink の関係だけ。量は「名前のバイト×ワークシート数 ≦ 256MB」で抑える。結合は1シート 10 万に加え、各シートの件数の2乗の本全体の合計を SmlLimits::max_merge_work（20 億）まで（実質 1シート 44,721）。ハイパーリンクで広げるセルの本全体の合計を SmlLimits::max_link_cells（100 万）まで。`f`・`formula`・`definedName`・`xm:sqref` の入れ子は broken。tooltip・location の 2,083 字は残す。長いシート名はそのままタブに届く（画面の切り詰めは SH-M5-5s24）。覆すときは max_merge_work・max_link_cells も見る。
- 直し（2026-12-02、SH-M5-5s25）: シート名は 255 バイトまでに戻した（31 字を超える名前は通したまま）。IronCalc が数式のセルごとに `シート名!セル` を作り、名前の定義を読み直すたびに全シートの名前を写すため、量が「数式の数×名前の長さ」になる。`conditionalFormatting` の入れ子は broken。sqref は大文字にしてから面積を数える。名前の定義の数を SmlLimits::max_names（10 万）まで、探す手間を SmlLimits::max_name_work（20 億。単位は「識別子の（バイト＋1）の合計×名前の数＋識別子の数×名前の（バイト＋1）の合計」。共有数式の子は IronCalc が解析しないので数えない）まで。release の実測: 手間 1.8×10^8 で約 3.5〜3.9 秒、1.8×10^7 で 0.38 秒、名前だけ 10 万個で 0.43 秒。20 億は最悪約 38 秒（わざと作ったファイルだけ。データは失わない）。2 億（約 4 秒）に下げる案は、普通の本（名前 500 個×数式 20 万）を誤って断るので捨てた（SPEC の 1 秒は普通の規模の話。アドバイザーに確認）。既知の制限: 名前 500 個×数式 20 万の本は 20 億でも断られる。数式の文字列・シート名の引用は閉じたものだけを外して数える（mask_literals。シート名の `"` で後ろを隠さない）。覆すときは guard.rs の MAX_SHEET_NAME_BYTES・Refs・mask_literals・SmlLimits::default。

- D-094 の追記（2026-12-01、SH-M5-5s20）: 「64MB の部品1本で 450MB 以下」は1本の木の話で、Slides の読み込み・保存では木が同時に何本も残るため 500MB の根拠としては成り立たない（pml/mod.rs のマスター・レイアウトのキャッシュ、raw.rs の予算なし）。5s21 で Loader 全体の予算にして直す。

- D-094 の直し（2026-12-02、SH-M5-5s21）: ppew-ooxml の xml.rs に Budget を作り、Slides の読み込み全体・保存全体でそれぞれ1つを共有する。根拠は「1回の読み込み・保存で同時に生きている XML の木（読み込みではグラフのモデルのキャッシュと写しも）の見積もりの合計が 256MB 以下。実メモリは最大 1.5 倍で約 384MB、解析中の部品のバイト列（64MB 以下）を足して約 450MB」。予算の外: Package の zip のバイト列・画像の Arc キャッシュ・資料モデル本体と Rels の表・Writer の出力・ppew-sml 側。AC-030 の 500MB は D-094 だけでは言い切れない（計測は手動確認待ち）。グラフは枠ごとに clone して予算から引く（本当の共有は ppew_core::model::ChartRef.chart を Option<Arc<Chart>> にする公開 API の変更が要る。いまは見送り、仮決め（自走）: 変える範囲が小さい案）。保存の予算切れは SaveError::Unsupported（variant は足さない）、予算切れで知らない要素を落とさないよう doc_or_none で Err にする。

## D-098 SmartArt の drawing が読めないときは警告して開く（仮決め（自走）、2026-12-02、SH-M5-5s18）
- 決めたこと: ppew_core::model::LoadWarningKind に BrokenDiagram を足す（公開 API に足すだけ、non_exhaustive）。データ・描画の部品・描画の関係が読めない、または読み込みの予算（D-094）が尽きたときは、その SmartArt を未対応の枠（代わりの画像があればそれ）で出して警告し、資料全体は開く。drawing を持たない普通の SmartArt は黙ったまま。同じスライド・同じ種類の警告は1件にまとめる。
- 理由: ノート・コメントの「壊れている・上限を超える」を警告にして開く既存の決まり（D-022a）に合わせた。変える範囲が一番小さい。
- 危うさ: 描画の関係が壊れた資料は保存の Writer::reachable() が全部の関係を読むため触らなくても保存できない（SaveError::Broken。データは消えない。SH-M5-5s28 で直す）。文言の「保存しても元のデータはそのまま残ります」はこの場合言い過ぎ。レイアウト・マスターの壊れた SmartArt は警告が重なる。
- 覆すとき: crates/ppew-ooxml/src/pml/mod.rs の diagram・graphic_frame、crates/ppew-slides/src/open.rs の warnings_message。

- D-098 の追記（2026-12-02、SH-M5-5s27）: SmartArt の描画の中では diagram() を辿らない（自己参照の再帰を断つ）。部品名でキャッシュし写しを予算から引く。読み込みで notes=None になった（壊れた・予算切れ）スライドのノートを変えて保存すると、部品が読めて本文があるときは SaveError::Unsupported で断る（元の文を消さない、AC-011）。ノートの継承でマスター・テーマが予算に入らないときも Unsupported。壊れたマスター・テーマは従来どおり書式を全部書いて保存を続ける。

## D-099 名前を Forma から PPEW（ぺう）に変える（決定（るりあ）、2026-12-03）
- 決めたこと: プロジェクトの名前を PPEW（ぺう）にする。由来は Pages・Presentations・Equations・Words（PDF・スライド・表計算・文書）。crate は ppew-*（ppew-core・ppew-ooxml・ppew-ui・ppew-slides・ppew-sml・ppew-sheets）、アプリ名は PPEW Slides・PPEW Sheets。bundle id は io.github.name1423user.ppew.slides / .sheets、環境変数は PPEW_*（例: PPEW_FIXTURES）、アプリのデータのフォルダは PPEWSheets・PPEWSlides。README に由来を書いた。
- 版: 1.6.0（途中の節目。るりあが選んだ。前の名前のデータが見えなくなる互換の切れ目だが、計画の「段階の完了で MAJOR」に合わせて 2.0.0 にはしない）。
- 理由: るりあの「Forma じゃなくしたい」（2026-12-03）。Forma は同じ名前のアプリが多い。PPEW で探して同じ名前のアプリは見つからなかった。ソースを公開するので、名前がぶつからないうちに変える。
- 捨てた案: rForma（Forma と紛れる）。PPEW を PDF・PowerPoint・Excel・Word の略とする案（他社の製品名を由来にしない）。
- 変わること: 前の名前で保存したアプリの設定・自動保存（FormaSheets・FormaSlides のフォルダ）は新しい名前のアプリから見えない。必要なら手で移す。環境変数 FORMA_* は読まない。
- 残したもの: tests/fixtures の見本ファイルに埋め込んだ文字（「Forma 見本」「Forma Missing Font」「urn:forma-test」「xmlns:forma」など）と、それを作る scripts/make_fixtures.py・それを確かめる試験の文字、検索の試験（crates/ppew-core/src/search/tests.rs）の見本の語は変えない（見本を作り直さずに済むように。中身の文字列なので動作に関係しない）。

## D-100 日本語の名前（定義された名前）は IronCalc で計算できない（記録（自走）、2026-12-03）
- 分かったこと: Excel で保存した見本 02_budget.xlsx の #ERROR!（数式 44 のうち 42 が不一致）は、日本語の名前（定義された名前）が原因。日本語のシート名は原因ではない（`=前提!B4` は一致、`前提!$B$2` を指す ASCII の名前も計算できる）。IronCalc 0.9.1 の `is_valid_a1_identifier`（ironcalc_base src/expressions/utils/mod.rs:228）が名前の1文字目を ASCII の英字・`_`・`\` に限っており、`new_defined_name` は「Invalid defined name」で断り、読み込んだ名前もセルの式から引けない。
- 決めたこと: 直さずに既知の制限とする。IronCalc は fork しない（D-040）。ppew-sml 側で名前を ASCII の別名に置き換えて保存で戻す案は、式の書き換えと往復保存の両方に手を入れる大きな変更なので MVP の後に回す。
- 影響: 日本語の名前を使う式は #ERROR! と表示される。保存では元の式と名前をそのまま書き戻す（データは消えない）。見本全体の不一致は 42 / 25,305（0.17%、AC の 1% 未満は満たす）。
- 覆すとき: IronCalc が名前の1文字目に英字以外（is_alphabetic）を許したら、版を上げて 02_budget を calc_match で再確認する。

## D-101 作業場所を ppew-public に、CI と個人情報の検査を入れた（決定（るりあ）、2026-12-03）
- 決めたこと: これからの作業は公開リポジトリ `name1423user/ppew-public` で行う。非公開の `name1423user/ppew` は古い履歴の保管庫にして公開しない（履歴に Mac のユーザー名入りのパスが残るため）。ppew の main（049c233）の作業ツリーだけを履歴なしで写した。
- 個人情報の検査: `scripts/privacy_check.py`（標準ライブラリだけ、許可リストは `privacy.json`）を check.sh の最初・pre-commit・pre-push・CI で回す。禁止語の一覧はローカル `~/.config/ppew/privacy-denylist.txt`・CI の secret `PPEW_PRIVACY_DENYLIST`。一覧が無い・空なら落とす。見本（`~/forma-fixtures`・`~/ppew-fixtures`）との一致はローカルだけ。自作の見本 `tests/fixtures/5000rows.xlsx` は見本と名前だけ同じなので名前の照合から外した（中身と作者欄は検査する）。
- CI: `.github/workflows/ci.yml`。privacy・docs は ubuntu で毎回、macos-15・windows-latest で check.sh を docs 以外の変更のときだけ。Linux 向けのビルドはしない。成果物は上げない、action は SHA で固定、pull_request_target は使わない。見本を使うテストは CI では飛ぶ。
- Git: PR なしで main にマージするやり方（2026-11-21）をやめ、`claude/<機能名>` を push → `gh pr create` → `gh pr merge --auto --merge`。必須チェック privacy・docs・macos・windows は main の Ruleset で設定する（るりあ）。
- 理由: ソースを公開する（D-099）にあたり、本名・ユーザー名・見本（作者欄に本名）の誤った公開を機械で止めるため。
- 覆すとき: CLAUDE.md 冒頭・0章・4章・5章・8章、ROADMAP 0章・4章・6章、`scripts/privacy_check.py`・`privacy.json`・`.githooks/`・`.github/workflows/ci.yml`。

## D-102 重いビルドとテストは Mac で回さず GitHub の CI で確かめる（決定（るりあ）、2026-12-03）
- 決めたこと: Mac では cargo build / test / clippy / check.sh を回さない。担当もリードも、push して下書きの PR を作り、ppew-public の CI（privacy・docs・macos・windows）で確かめる。Mac で動かしてよいのは cargo fmt と Python の軽いスクリプトだけ。
- 例外: 見本（~/forma-fixtures、作者欄に本名が入るので GitHub に置けない）を使う roundtrip・calc_match・ppt_open は CI で飛ぶため、保存・読み込みを変えた PR と版上げの前だけ、リードが Mac で3つに絞って -j 2 で回す（るりあの選択）。
- 理由: 担当2人が別々の作業フォルダで同時に cargo test を回し、Mac が 90 度まで熱くなった（2026-12-03）。
- 覆すとき: CLAUDE.md 4章・8章「担当を並列で動かすときの決まり」、.claude/agents/*.md の冒頭の一文。前の決まり（6コアまで・ビルドする担当は2人まで）はこれで実質なくなる。

## D-103 再監査の直しで決めた上限（仮決め（自走）、2026-12-03、SH-M5-5s23・5s28・5s29）
- Sheets（5s23、PR #3）: SmlLimits::max_tree_bytes を新設、既定は部品ごとに 256MB（見積もりは1要素 112＋名前の長さ、1属性 48＋キーと値の長さ、文字は長さ）、超えたら TooManyCells で断る。dataValidation は1シート 65,536 件まで（超えた分は読まず「読めなかった」に数える、ファイルには残る）。ピボットの表の pivotField・item・field・pageField・dataField を1件ずつ予算から引く（pivot_basic で上限ちょうど 76）。同じ pivotTable 部品は2回目から読まない。
- Slides（5s28、PR #2）: 資料モデルの図形の総数は 200,000（.ppt の MAX_SHAPES と同じ、グループ・SmartArt の子も数える）、超えたら後ろを切って TooManyShapes を警告。sldIdLst の同じ部品の2つ目以降は読まずに DuplicateSlide を警告し、保存では元の項目を残す。Rels の表は1件 3×String＋48＋文字数で見積もる。保存の reachable は流し読みにし、読めない関係の先は辿らずそのまま残す（壊れた SmartArt の drawing があっても触らなければ保存できる、D-098 の危うさを解消）。
- 見積もりの係数（5s29、PR #5）: 確保の切り上げ分として ELEMENT_COST・ATTR_COST に 32B ずつ足した（MAX_TREE_BYTES はそのまま、同じ部品が前より早く上限に当たる）。実メモリで 1.5 倍以内かの計測はしていない。
- 残りは ROADMAP の SH-M5-5s31。
- 覆すとき: crates/ppew-sml/src/guard.rs・pivot/mod.rs・edit/validation.rs、crates/ppew-ooxml/src/pml/mod.rs・save_pml/mod.rs・xml.rs・raw.rs。

## D-104 ミュータント検査は GitHub の手動ワークフローで回す（決定（るりあ）、2026-12-03）
- 決めたこと: `.github/workflows/mutants.yml`（workflow_dispatch）で cargo mutants を回す。対象は GPUI に依存しない ppew-core・ppew-ooxml・ppew-sml、ubuntu-latest で `--shard` に分けて最大16並列。成果物は上げず、missed の一覧（コードの場所だけ）をログと Summary に出す。
- 理由: Mac では重いものを回さない（D-102）。ppew-public は公開リポジトリなので Actions の時間に上限がない（るりあ）。Linux 向けのアプリのビルドはしない方針（D-101）だが、GPUI を含まないライブラリの検査は Linux で回せる。
- 覆すとき: `.github/workflows/mutants.yml`、CLAUDE.md 4章。

## D-105 ppew-core に read_part_shared・open_package_shared を追加（決定（るりあ承認）、2026-12-04、SH-M5-5s32）
- 決めたこと: 公開 API に `Package::read_part_shared(&self, name) -> Result<Arc<[u8]>, OpenError>` と `open_package_shared(bytes: Arc<Vec<u8>>, limits) -> Result<Package, OpenError>` を足す（既存の関数のシグネチャは変えない。`open_package_bytes` は `open_package_shared` を呼ぶ）。検査は `read_part`・`open_package_bytes` と同じ。
- 使い道: 画像は宣言の大きさの `Arc<[u8]>` に直接読む（Vec→Arc の写しを消す、L-3）。グラフの中の Excel は編集済みの中身を `changes` から外して共有で開き、失敗したら同じ鍵で写さずに戻す（L-4、失敗時に編集を失わない）。
- 理由: security 再監査 L-3・L-4（SH-M5-5s29・5s31）。共用 crate への追加だけなので、他のアプリの SPEC と矛盾しない。
- 覆すとき: crates/ppew-core/src/package/mod.rs、crates/ppew-ooxml/src/pml/mod.rs・chart.rs。

## D-106 Sheets は 1.6.2 とし MVP 完成（1.7.0）は SH-M5-7 に分ける（仮決め（自走）、2026-12-08、SH-M5-6）
- 決めたこと: AC がすべて合格ではない（SPEC:65）ので D-035 の前例で小さい番号にする。AC-008・009・010・POC-001 は自走では「認めた」ことにせず、SH-M5-7（⏸）でるりあに聞く。アドバイザーに確認。
- 捨てた案: 1.7.0 にする／版を上げずに待つ。
- 既知の穴: SH-M5-1m の対象のうち ppew-sheets・ppew-ui・ppew-slides の保存系は mutants.yml で回せず（GPUI に依存する crate）、Mac でも回さない（D-102）ので未検査のまま。

## D-107 Writer のページ割りは ppew-wml に置く（仮決め（自走）、2026-12-08、WR-M0-1b）
- 決めたこと: G-20=A。`crates/ppew-wml/src/pagination/` で parley を直接使う。フォントは ppew-core の公開の `layout::FontSystem` を使い、別のフォントの読み込みを作らない。ppew-core の公開 API は変えない。CLAUDE.draft.md の「文字の配置は ppew-core」は「ppew-core の FontSystem と parley で自前で行う」と読み替え、render の持ち場に pagination を足す。アドバイザーに確認。
- 捨てた案: ppew-core に置く（SPEC 8章）。覆すとき: crates/ppew-wml。

## D-108 .docx の読みは ppew-wml、保存は ppew-ooxml の今の公開 API（仮決め（自走）、2026-12-08、WR-M0-1c）
- 決めたこと: 読みは ppew-wml（`ppew_core::package` と workspace の quick-xml 0.41。版は増やさない＝依存の追加は ppew-wml への1行）、保存は `save_unchanged_to_vec`・`save_with_changes_to_vec`・`save_with_parts_to_vec`。ppew-ooxml の公開 API は変えない。アドバイザーに確認。
- 捨てた案: 読みを ppew-ooxml に置く。覆すとき: crates/ppew-wml。

## D-109 Mac でテストを回してよい。mutants は GitHub（決定（るりあ）、2026-12-08）
- 決めたこと: D-102 の「Mac では cargo build / test / clippy / check.sh を回さない」を解き、並列を抑えて（`-j 3`・`nice`、ビルドする担当は2人まで）回してよい。cargo mutants は Mac で回さず GitHub（D-104）。

## D-110 Writer より PDF を先に作る（決定（るりあ）、2026-12-08）
- 決めたこと: Sheets の締め（SH-M5-6）の後は PDF（pdf/PLAN.md）。Writer はその後。CLAUDE.md 7章の「いま作っているアプリ以外は始めない」は PDF を「いま作っているアプリ」と読む。

## D-112 PDF の読み書きは hayro と lopdf（仮決め（自走）、2026-12-08、PD-M0-4a）
どれも要約を通して読んだ内容で**仮・PD-M0-5a でソースと照合**する（docs/vendor/hayro・lopdf）。
- hayro は版を固定（0.10.0 は 2026-12-07 公開）。入力・展開の上限が無いので、外側の上限と別スレッド（または catch_unwind）で包む。hayro-interpret が hayro-syntax の `unsafe` を有効にするので、SPEC:190「unsafe を使わない」は文の誤りとして扱う（G-13 で確認済みの依存なので捨てない）。
- lopdf 0.48.0 は MIT のみ（プロジェクトの MIT/Apache と両立）。`IncrementalDocument::load` はパスワードと上限を受けないので `load_mem_with_options` → `create_from`。アドバイザーに確認。

## D-113 PDF の「要確認」の依存（仮決め（自走）、2026-12-08、PD-M0-4e）
- OCR: Windows は `windows =0.62.2`（gpui と同じ。Media_Ocr・Graphics_Imaging・Storage_Streams・Globalization）、Mac は `objc2-vision =0.3.2`（default-features なし。SPEC:194 の apple-vision の代わり）。
- 画像: `image` 0.25（png・jpeg だけ）。外から来る画像は必ず `image::Limits`。
- キーチェーン: gpui の credentials API（依存を足さない）。呼ぶのは ppew-pdf だけで、pdfcore・ocr は借りた slice を受ける。PPEW の控えは消すが、gpui 内の写しは消えない（SPEC:173 の残り。呼ぶ所に shortcut 印）。
- 署名（版は PD-M1-4 で固定）: RustCrypto の cms・x509-cert・rsa・p256・sha2 の新しい世代。.p12 は `pkcs12` で古い暗号化（3DES・RC2）の .pfx が開けるかを先に確かめ、だめなら p12-keystore（der の版が合うこと）。M1-4 で確かめる: RUSTSEC-2023-0071 の修正版の記載（無ければ「署名は手元で通信しないので時間の計測はできない」を理由に）、各 crate の最低 Rust 版と 1.98.1。
- 依存を足す手順では `cargo tree -e normal -i` で hyper・reqwest・ureq・rustls・native-tls・curl が無いことを確かめる。アドバイザーに確認。

## D-111 PDF に着手（G-10・G-11・G-12）（仮決め（自走）、2026-12-08、PD-M0-1）
- G-10: D-110 の順なので「前のアプリ」は Sheets。SH-M5-6 まで完了（残りは ⏸ SH-M5-7）、版上げの PR の CI（run 47983094213）で macos・windows の check.sh が合格（main のマージの run 47983899161 は後の push で取り消し）。
- G-11=A: PDF の節目で小さい番号を上げる（M0 は 1.6.3）。MVP を終えたアプリが次の真ん中の番号を取る（SH-M5-7 の 1.7.0 は仮）。
- G-12: このリポジトリに crate を足す。`/adapt` しない。ppew-core は workspace 依存、テストは各 crate の tests/、計測の bin は `pdf-bench-open`。アドバイザーに確認。

- D-112・D-113 の追記（2026-12-08）: PD-M0-5a の crate は空で依存を足していないので、ソースとの照合と `cargo tree -e normal -i`（通信系が無いこと）は、hayro・lopdf・OCR・画像・署名の依存を最初に足す M1 の手順でする。

## D-114 PDF の読み込みの上限（仮決め（自走）、2026-12-08、PD-M1-1a。仮・実物の見本で測り直す）
AC-028（全ページ表示で 500MB 以下）から逆に決める（空の画面と描画の控えに約 200MB を残す仮定。空の ppew-pdf の実測は未）。ppew-core の `Limits`（zip 用、2GiB）は使わず、`ppew-pdfcore` の `load/limits` に1つの型で置く。
| 対象 | 値 | 効かせる場所 |
|---|---|---|
| 入力ファイル | 128 MiB（読み込み中ずっと持つ） | hayro・lopdf に渡す前に長さで |
| ストリーム1つの展開後 | 64 MiB（lopdf の既定 256 MiB は上書き） | 展開する所 |
| 展開後の累計（1つの文書） | 1 GiB（同時には持たない） | 同上 |
| 展開率 | 展開後 32 MiB 以上は 1000 倍まで（D-187。8 MiB では白紙のスキャンが開けなかった） | 同上 |
| オブジェクトの入れ子・間接参照の鎖（循環を含む） | 64 | 描く前の下見 |
| フォーム XObject の入れ子 | 16 | 描く前の下見か解釈の口 |
| オブジェクト数／ページ数 | 100万／1万 | 描く前の下見 |
| 画像1枚の画素数 | 4000万（RGBA 約 160 MiB。2026-12-25 に 2400万から上げた。A4・600dpi のスキャン 3480万画素が開けなかったため） | 画像を展開する前に宣言の幅×高さで |
- 展開の3つと画素数は、hayro-syntax が展開に上限か口を持つか、pdfcore が自分で展開できるかで効かせる。**1b で依存を足したときにソースで確かめ**（D-112 の照合）、どちらも無ければ穴として書く。別スレッドと catch_unwind は panic を止めるだけでメモリは抑えない。アドバイザーに確認。
- 捨てた案: ppew-core の Limits の数字をそのまま使う（どれも 500MB を超える）。

## D-115 hayro の展開の上限の穴は、下見＋測定＋guard で受け入れる（仮決め（自走）、2026-12-08、PD-M1-1b）
- 決めたこと: hayro-syntax は展開に上限も口も無いので、lopdf の上限つきの下見、hayro 側の測定、panic を止める `guard` で守る。累計・オブジェクト数の数え漏れと、壊れた xref の作り直しの検出は pdfcore で塞ぐ（続きの依頼）。
- 残る経路: docs/vendor/hayro/API-NOTES.md の最後の節（Pdf::new の中の展開、JPX・JBIG2 とインライン画像の実寸、時間・メモリ不足・スタックあふれ、ASCII85・Hex の失敗した段、フォームの入れ子の追い漏れ）。
- 別の案（残す）: メモリ上限つきの別プロセス（担当の提案）。1e・1f の fuzz で OOM・停止が出るか、1g の監査で高と判定されたら採る。macOS で上限がどう効くかは先に確かめる。
- 捨てた案: hayro の fork（D-040）、上限つきの全体アロケータ（確保の失敗でアプリごと落ちる）、上流への issue（外に出る操作）。アドバイザーに確認。

## D-116 PDF の fuzz の入口は crates/ppew-core/fuzz に置く（仮決め（自走）、2026-12-08、PD-M1-1e）
- 決めたこと: 案 A（SH-M5-5s2f の前例）。公開の `open_hayro`・`open_lopdf` を呼び、種は 1c の壊れた PDF。1f は Mac で `nice`・`-jobs=1`・`-rss_limit_mb=500`（ASan が組めなければ `-s none`）。アドバイザーに確認。
- 捨てた案: crates/ppew-pdfcore/fuzz を新しく作る（足場が二重になる）。

- D-115 の追記（#65 の後の残り）: 暗号化した文書で hayro だけが見つけるストリーム、/Filter が間接参照か展開に失敗する隠れたストリーム、xref の項目の表は数える前に確保される（生のバイトで先に数えて塞ぐ＝続きの依頼）、/Length の解決と xref ストリームは1本ごとの上限だけ。別プロセス化の引き金は「下見で塞げない OOM（Pdf::new の中など hayro だけの経路）」。
- D-112 の追記: `hayro_syntax::reader` は doc(hidden)。=0.10.0 を上げるときは見直す。

## D-117 PDF の描画は hayro でタイルを画像にして描画命令に流す（仮決め（自走）、2026-12-09、PD-M1-2a）
- 決めたこと: 依存に `hayro = "=0.10.0"`（MIT/Apache、ネットワークなし、`forbid(unsafe_code)`。vello_cpu 0.4 は rayon が既定外）を足す。`render_into` で決まった大きさのタイルだけを描き（ページ全体の `render()` は使わない）、不透明な白の背景の無圧縮 BMP にして `DisplayItem::Image` で流す。注釈と強調は描画命令。共用 crate の型は増やさない。
- 根拠: 固定の GPUI に合成モード・マスク・グループ透明の口が無い（window.rs の `paint_layer` は重ね順の束だけ）。PDF の埋め込みフォントは GPUI に登録できないものが多い。このため DisplayItem に流し直す案では AC-003 を満たせない。SPEC:190・PLAN:34 の「描画命令の一覧に流す」の中に収まる。
- 費用: タイル1枚は Arc・GPUI の写し・BGRA の3倍で数える（AC-028、2d・M5-3b で測る）。GPUI の画像の解読は非同期（低解像度を先に出して吸収）。SIMD の unsafe を持つ依存（pic-scale・fearless_simd）が入る（SPEC:190「unsafe を使わない」は元々 API-NOTES のとおり不正確）。文字の取り出し用の Device は別に要る。
- 2b で確かめる: `initial_transform` と平行移動の合成、`Pdf`・`RenderCache` が Send か。
- 捨てた案: A（DisplayItem に透明グループ・マスク・合成を足す）。アドバイザーに確認。

## D-118 PowerPoint のコメントの印は、図形の角かスライドの隅に出す（仮決め（自走）、2026-12-09、SL-M8-7b）
- 決めたこと: 実物は `p188:pos` を持たないので、コメントのモデルに付け先の図形の番号（`ac:spMk` の id、無ければ None）を足し、画面は図形の枠の右上、スライドに付けたものはスライドの右上に並べる。新しいコメントには pos を書かない。解決を外すときは status と complete を両方消す。新しい作者は `providerId="None"`・`userId` は作者名（自作見本と同じ形）。
- 捨てた案: 位置の無いコメントは印を出さない（AC-044 を満たせない）。アドバイザーに確認。

## D-119 PDF の監査の「高」は下見と描画前の検査で塞ぎ、別プロセスは後で決める（仮決め（自走）、2026-12-09、PD-M1-1g）
- 状況: D-115 の本文の条件（監査で高）は満たしたが、追記の条件（下見で塞げない OOM）にはまだ当たらない。
- 決めたこと: H1〜H5・M1〜M3・L1・JPX の実寸は下見（ppew-pdfcore の load）で直す。インライン画像などの実寸は、2b で描画の前に検査だけの Device で `interpret_page` を回して断る（hayro-interpret の `Image` は解く前の width・height・stream を公開している: types.rs:27-130。これは D-117 の B と両立する）。
- 上限の追加（D-114 の追記、仮）: オブジェクトストリームの展開の累計 48 MiB、全ページの内容の展開の合計 192 MiB（開いている間ずっと残る物。AC-028 の 500MB にタイル分の余裕を残す）。
- 別プロセスを採る条件: 上の検査で塞げない OOM がある／非圧縮の巨大な配列で `open_lopdf` の RSS が 500MB を超え、入力の上限を下げても直らない／直した後の fuzz（1m）で OOM か停止が出る。
- D-118 の補足: アドバイザーに確認したのは印の場所だけ。新しい作者の providerId・userId の形は出典が無いままの仮決め。アドバイザーに確認。

- D-119 の追記（2026-12-09、仮決め（自走））: 非圧縮の `[0 0 …]` で `open_lopdf` の RSS が 8 MiB の入力で 1.07 GB（lopdf 単体 533 MB）。入力の上限を約 4 MiB に下げれば収まるが実用にならないので、別の下見（lopdf と hayro に渡す前に値の数を多めに数えて断る）で塞ぐ（PD-M1-1n）。別プロセスは、macOS のメモリ上限の効き方が未確認で（効かなければ見張って殺す仕組みが要る）すぐの解にならない。切り替える条件: 500MB に収まる値の数の上限では普通の文書を断ってしまう場合。アドバイザーに確認。

## D-120 PDF は hayro だけで開き、lopdf は保存・編集のときだけ読む（仮決め（自走）、2026-12-09、PD-M1-1n）
- 状況: 普通の大きな PDF（Chrome のタグ付き 369 ページ・33MB、値 229万）が lopdf で読むだけで RSS 737MB（hayro だけなら 60MB）。値の数の上限では 500MB と両立しない。D-119 の別プロセスの条件に当たったが、別プロセスにしても普通の大きな文書は開けないので採らない。
- 決めたこと: 開く経路から lopdf の全部読みを外す（PD-M1-1o）。保存は、変えるオブジェクトだけを読んで追記できるかをソースで確かめて 3a で決める。できなければ保存時だけ値の数の上限つきで lopdf に読ませ、超えたら断る（大きな文書に注釈を付けられない既知の差になる）。書き直し保存（M4）の扱いは M4 で決める。
- 捨てた案: B 別プロセス（上のとおり）、C 上限を上げて AC-025 を読み替える。アドバイザーに確認。

## D-121 コメントの保存の細部（仮決め（自走）、2026-12-09、SL-M8-9・10）
- 新しい作者は、同じ名前の既存の作者がいれば使い回す（PowerPoint のアカウントの作者も含む）。コメントを全部消しても空の `cmLst` の部品は残す。図形への `deMkLst` は `a16:creationId` を持つ `p:sp` にだけ書き、ほかはスライドに付ける。開いた時に読めなかったコメントの変更・部品の形が想定と違う・作者の部品が壊れたままの追加は `Unsupported` で断る。
- アドバイザーには確認していない。

## D-122 CI の必須を privacy・docs・macOS に、Mac では重い cargo を回さない（るりあの指示、2026-12-12）
- 決めたこと: (1) ruleset「main」の必須チェックは privacy・docs・macos（windows は外したまま）。`ci.yml` の windows ジョブは手動実行だけにして止める（Windows 対応に入るとき戻す）。(2) PR の前に Mac で `bash scripts/check.sh` を回す決まりはやめ、cargo の build・test・clippy は GitHub の CI（macos）に任せる（D-109「Mac で回してよい」を取り消し、D-102 に戻す。見本を使う3つのテストだけはリードが Mac で回す）。(3) `ci.yml` の concurrency は PR のときだけ古い実行を取り消す（main への push は sha ごとの別グループ）。直前は main の実行が次のマージで毎回 cancelled になり、macOS が最後まで回らなかった。(4) DECISIONS で決め済みの依存は担当が足してよい（CLAUDE.md 0章）。
- 理由: 今は Mac だけを使い、Windows は将来。macOS を必須にすれば、Mac でビルドしなくてもマージ前に壊れが分かる。待ちは担当を並行で動かして吸収する。
- 捨てた案: macOS・Windows を必須から外し Mac のローカルの check.sh だけで確認する（2026-12-12 の途中の運用。CI が赤でも気づけない）。
- 覆すとき: GitHub の ruleset「main」、`.github/workflows/ci.yml`、CLAUDE.md 4章。

## D-123 Mac と CI の分担（るりあの指示、2026-12-12）
- 決めたこと: **Mac でやるのは数秒〜1分で終わる軽いものだけ**: `cargo fmt`、変更したクレートだけの `cargo check -p <crate>`、プライバシーチェック、いま直している1本のテスト（`cargo test -p <crate> <テスト名> -j 2`）。**CI（GitHub）でやるのは重いもの**: clippy 全体、全テスト（`bash scripts/check.sh`）、macOS の必須チェック、mutants。Mac で全テスト・clippy 全体・check.sh は回さない。D-122 の「Mac では cargo を回さない」を、この分担に具体化して置き換える（見本を使う3テストをリードが Mac で回す例外は D-102 のまま）。
- 理由: Mac が熱くなる（D-102）のを避けつつ、直している最中の確認は Mac の速さで回したい。
- 覆すとき: CLAUDE.md 4章・8章、HANDOFF「担当への決まり」、ROADMAP の依頼のひな形。

## D-124 PDF の電子署名の crate を新しい世代の RC で固定する（るりあの選択、2026-12-12、PD-M1-4）
- 決めたこと: 署名は RustCrypto の新しい世代を `=` で固定する。**cms 0.3.0-rc.2・pkcs12 0.2.0-rc.0**（どちらも正式版が無い）、rsa 0.10.0・x509-cert 0.3.1（builder の機能あり）・p256 0.14.0・sha2 0.11.3・der 0.8 系、.p12 / .pfx は p12-keystore 0.4.2（古い 3DES・RC2 の暗号化は des・rc2・cbc の機能で）。依存を足すときは `cargo tree -e normal -i` で hyper・reqwest・ureq・rustls・native-tls・curl が無いことを確かめ、最低 Rust 版（いずれも 1.88 以下）が 1.98.1 以下であることは確認済み。
- 理由: rsa の RUSTSEC-2023-0071（Marvin attack）は rsa 0.10.0 で修正済み。旧世代の正式版（cms 0.2.3）は rsa 0.9.6 を引き、修正版が無い。cms 0.3.0-rc の依存は rsa ^0.10、p12-keystore 0.4.2 も cms 0.3.0-rc.2・pkcs12 0.2.0-rc.0 を引くので、世代がそろう。
- 捨てた案: 旧世代の正式版（rsa の穴が残る。署名は手元で通信しないので時間を測られる場面はほぼ無いが、受け入れなかった）、署名を作らず検証だけにする（AC-010・US-006 の変更になる）。
- 覆すとき: ppew-pdfcore の署名の依存。RC に正式版が出たら `=` を正式版に上げる（API の追随が要る）。.pfx が古い暗号化で開けるかは 5a で確かめる（開けなければ p12-keystore の機能・別の読み方を再検討）。
- PD-M1-4b（仮決め（自走）、既定の答え）: テスト用の証明書は**テストの中で毎回作り、コミットしない**。パスワードもログに出さない（CLAUDE.md の PDF の決まり、C-13）。鍵を作る乱数の crate が dev-dependencies に要るなら、5a で D-xxx にして足す。

## D-125 開発の進め方（るりあの指示、2026-12-12）
- 決めたこと: CLAUDE.md 8章「開発の進め方」の7項目。(1) PR を出したらマージを待たず、関係ない次の作業を main から切った別ブランチで進める（積まない。依存する作業だけ待つ）。(2) 確認を取らずに ROADMAP を続け、止まるのは「るりあにしかできないこと」（見本の用意・アカウントや設定の操作・仕様そのものの変更）だけ。それ以外の選択は自分で決めて D-xxx に理由を残す。(3) リード（Opus）は振り分けと判断だけ、grep・ファイル読み・調べものはしない。実装・テストは Sonnet、雑務（探す・grep・決まった形の書き換え）は Haiku のサブエージェント。渡す資料は必要な所だけ。(4) PR の全体テストは CI（D-123 のまま）。(5) advisor を必ず呼ぶのは設計の判断と依存を足すときだけ。(6) docs だけの修正はコードの PR に含めるか1本にまとめる。(7) 会話が重くなったら /compact（決まった区切りは設けない）。
- 理由: 待ちとやり取りでリードの時間と使用量を使いすぎていた。判断を任された範囲を明確にして、並行して進める。
- 前の決まりとの関係: 「PD-M1-4 の crate を聞く」のように、これまで止まって聞いた種類の分かれ目は、今後は自分で決めて D-xxx に残す（D-124 は聞いた結果としてそのまま有効）。ROADMAP 2章の「アドバイザーに相談する場面」のうち、必ず呼ぶのは (5) だけにする。
- 覆すとき: CLAUDE.md 8章、ROADMAP 0章。

## D-126 署名検証の監査（10b）の仮決めと「待ちでターンを終えない」（2026-12-14、仮決め（自走）。るりあの指示を含む）
- 決めたこと: (1) 後ろの署名が前の署名の末尾追記を打ち消すのは、後ろの署名のダイジェストと署名値が合い、かつ信頼する根が渡されたときは根まで届くときだけ（根を渡さないときはダイジェストと署名値が合えばよい）。穴の中身は /Contents と16進で一致を見る。署名ごとの上限超えはその署名だけ Unverifiable。RSA の法は 4096 ビットまで。(2) 直さず記録: 中-3（CA の資格・有効期間・失効を見ない。UI は「署名者の信頼を保証しない」旨の文言にする。PD-M4-2c で）、低-5（OCR に渡す画像の画素数・待ち時間の上限は呼び出し側＝pdf-ui が守り、スレッドを分けてキャンセルできるようにする。PD-M2 の OCR 画面で）。(3) 運用: CI・マージ待ちでターンを終えない。`gh pr checks <番号> --watch` で待つか、関係ない次の作業を別ブランチで進め、結果が出たら続ける（CLAUDE.md 8章 D-125 の1の具体化、2026-12-14 るりあの指示）。
- 理由: (1) 根を渡さない版でも、正しい2つ目の署名が付いた文書の1つ目を Modified にしないため。根ありなら攻撃者が自分の鍵で付けた2つ目で打ち消せない。アドバイザーには、この小さな方針のため呼ばず lead が決めた。(3) 待ちでターンが切れ、自走が止まっていた。
- 捨てた案: 根なしでも後ろに Valid を必須（正しい2つ目の署名が付くと1つ目が Modified になり誤り）。
- 覆すとき: ppew-pdfcore の sign/verify.rs。OS の信頼の一覧につないだとき。

## D-127 PDF M1 の PoC の判定（仮）と M1 の版 1.6.5（仮決め（自走）、2026-12-14、PD-M1-10c。アドバイザーに確認）
- 決めたこと: **M1 は「仮の合格（一部不合格つき）」で 1.6.5 とする。** 個別: POC-001（表示）は仮（自作の100ページ見本で開く 2.2ms。見本10個と Acrobat の目視は見本待ち・手動確認待ち）。POC-002（追記保存と署名）は仮の合格（pdfsig で署名は有効のまま。Acrobat は手動確認待ち）。POC-003（段落内の文字の編集）は仮の合格（自作の見本。5個と Acrobat は見本待ち・手動確認待ち）。**POC-004（OCR）は字面どおり「初回は不合格」**: SPEC:74 は1ページ3秒以内で、Mac の Vision は初回 28 秒（起動・モデル読み込み）、2回目以降 0.16〜0.18 秒。日本語スキャン3個と Windows 実機は見本待ち・手動確認待ち。
- 「PoC の不合格」の既定の答え（変える範囲が一番小さい案）: エンジンは Vision のまま変えない（SPEC TBD-002 は Windows の精度の話で、この件には当てはまらない。別エンジンへの切り替えはしない）。初回の待ちは、OCR を使う画面（PD-M4-5b）の作業に足す: アプリの起動後に裏で Vision をウォームアップする、ウォームアップ中と初回の実行中は「OCR の準備中」と進み具合を出して操作を止めない（AC-018 は初回を別に測る）。M4 の判定でまだ初回が基準を大きく超えるなら、そのときに SPEC の基準を「2回目以降3秒、初回は進み具合表示」へ改めるか決める。
- 同じ日に直したこと: 10b の署名検証の監査（D-126）。署名検証 verify.rs の mutants は印なし 0（印9）、font_embed.rs は34件をテストで捕まえ、残り1件（`metrics - 1` の引き算）を `saturating_sub` にして捕まえる。見本を使う pdf のテストは、見本が無い（`~/ppew-fixtures/pdf` が無い）ので Mac では回せず、CI の自作の見本のテストが緑であることに頼る。
- 理由: M1 の目的は「作れるかの確認」で、4つとも作れることは仮に確かめた。初回 OCR の遅さはエンジンの性質で、画面の作りで隠せるため、代わりの案（別エンジン）は変える範囲が大きい。アドバイザーに確認。
- 捨てた案: OCR の基準を黙って「2回目以降」と読み替える（字面と違う）、Vision をやめて別のエンジンにする（依存の追加が大きい）、M1 を不合格として止める（見本待ちの部分が多く、止める意味が小さい）。
- 覆すとき: PD-M4-5b（OCR の画面）、POC-004 の実物の見本での再判定、SPEC:74。

## D-128 ppew-pdf に既存の workspace 依存 zeroize を足す（仮決め（自走）、2026-12-14、PD-M2-5c）
- 決めたこと: `crates/ppew-pdf/Cargo.toml` に `zeroize.workspace = true`。パスワードのダイアログが `load::open_hayro_with_password`（`Zeroizing<String>` を取る）を呼ぶため。新しい crate ではなく、ppew-pdfcore が使っている版と同じ。
- 捨てた案: ppew-pdfcore の `load` に `pub use zeroize::Zeroizing;`（公開 API の追加で、再公開の型が増える）。
- 覆すとき: crates/ppew-pdf/Cargo.toml。


## D-129 mutants は2時間に1回の定期実行にする（2026-12-14、るりあの指示）
- 決めたこと: `mutants.yml` に `schedule`（`0 */2 * * *`）を足す。定期実行は直近3時間の変更（ppew-core・ppew-ooxml・ppew-sml・ppew-pdfcore の `src/` の .rs、テスト専用を除く）があった crate だけを、crate ごとに4分割で回し、変更が無ければ何も回さず成功で終わる。前の定期実行が終わらないうちに次が来たら取り消す（group 固定・cancel-in-progress）。手動（workflow_dispatch の package・files・shards）は今までどおり残す。PR では回さず、必須チェックは privacy・docs・macos のまま。
- 理由: 開発速度。PR のたびに mutants を待たない。
- 捨てた案: PR ごとに回す（待ちが増える）、全 crate 全体を毎回回す（重い・無駄）。
- 覆すとき: `.github/workflows/mutants.yml`。

## D-130 M4 の署名まわりの決め（仮決め（自走）、2026-12-14、PD-M4-1a・2a。advisor 確認済み）
- 決めたこと: (1) キーチェーン保存は gpui の credentials API を使う（D-094 付近の決め済み。crate は足さない。呼ぶのは ppew-pdf だけ）。1a の報告にあった keyring crate は採らない。(2) JPEG の背景透明化（AC-013）のため、ppew-pdfcore の直接依存に `zune-jpeg` を足す。Cargo.lock に hayro 経由で既に入っている版に固定し、新しいコードはコンパイルしない（JPEG デコードのみ。上限つきで使う）。(3) 証明書の主体と期限を返す `sign::read_cert_summary(p12, password, &Limits)` を ppew-pdfcore に足す（公開 API は足すだけ）。(4) 1a は「決まり」だけ済みで、画面は 1b に移す（ROADMAP に明記）。
- 理由: (1)(2)(3) 依存・API を最小に。(4) 実装の実態を ROADMAP に正直に。
- 捨てた案: keyring crate を足す、JPEG の透明化を未対応にして AC-013 を一部不合格にする、自前の JPEG デコーダ。
- 覆すとき: crates/ppew-pdfcore/Cargo.toml、ppew-pdf の保存まわり。

## D-131 ppew-pdf の dev-dependencies に署名テスト用の既存 workspace 依存を足す（仮決め（自走）、2026-12-14、PD-M4-1b）
- 決めたこと: `crates/ppew-pdf/Cargo.toml` の `[dev-dependencies]` に `p12-keystore`・`p256`・`x509-cert`（builder）を足す。どれも D-124 で決めた既存の workspace 依存で、Cargo.lock は増えない（テスト専用）。
- 理由: 署名の保存の結線（`sign_ui::sign_and_write`）を、自作の .p12（毎回乱数のパスワード）で `Valid` まで自動で確かめるため。pdfcore のテストの証明書は ppew-pdf から使えない。
- 捨てた案: pdfcore に証明書を作るテスト用の公開関数を足す（本番の API が増える）、結線のテストを書かない。
- 覆すとき: crates/ppew-pdf/Cargo.toml。

## D-132 署名まわりの監査の指摘の決め（仮決め（自走）、2026-12-19、PD-M4-6e）
- 鍵の消去の限界: `p12-keystore` が取り出した秘密鍵は zeroize されない。パスワードと自分で持つ写し以外は、解放後もメモリに残り得る。直すには依存の差し替えか fork が要るので、いまは受け入れる。
- 暗号化した PDF は、利用者パスワードが空でも署名・注釈・フォーム・ページ操作などの保存を断る（前は通っていて、権限の制限を素通りしていた）。
- 署名の後の追記は判定の3値を変えず、`appended_after_signatures` で画面に伝える。追記の中身が署名の追加だけかは比べない。
- 覆すとき: crates/ppew-pdfcore の load/mod.rs（`open_for_edit`）、save/fill.rs、sign/。

## D-133 OCR の画面の決め（仮決め（自走）、2026-12-20、PD-M4-5a）
- 追記保存だがページの内容に文字を足すので、署名がある PDF では始める前に確認する。
- 文字があるページと、内容に `3 Tr` があるページは飛ばす。
- 言語は「日本語・英語」の固定表示（`ppew_ocr::recognize` に言語の引数が無い）。日本語の言語パックが無い Windows では英語だけの OCR もできない（SPEC:130 との差。直すなら ppew-ocr に引数を足す）。
- 渡す画像は約200dpi・長い辺4000画素まで、1ページの待ちは120秒まで。`ppew-pdf` は `ppew-ocr` を path 依存する（PLAN M4-T04）。
- 覆すとき: crates/ppew-pdf/src/ocr_ui/、crates/ppew-ocr。

## D-134 暗号化した PDF は権限パスワードを聞かずに断る（仮決め（自走）、2026-12-20、PD-M4-6a）
- 決めたこと: SPEC:148 は編集の前に権限パスワードを求めるが、暗号化した PDF は書き込みが未対応なので、聞かずに「暗号化した PDF は署名・編集できません」を出す（D-132、PD-M4-6g）。SPEC は変えず、るりあの返事を待つ。
- 理由: パスワードを入れても保存できない。
- 捨てた案: パスワードを聞いてから断る、暗号化の書き込みをいま作る。
- 覆すとき: crates/ppew-pdfcore の load・save、crates/ppew-pdf の帯。
- **覆した（2026-12-20、るりあ）→ D-136 の 1。**

## D-135 信頼していない証明書の正しい署名は「有効（証明書は信頼されていません）」（仮決め（自走）、2026-12-20、PD-M5-4e6）
- 決めたこと: `SignatureStatus::ValidUntrusted` を足す。ダイジェストと署名値が合い、署名の範囲がファイルの末尾まで届き、信頼する根に届かないとき。後ろに何か足されていれば（後の署名で打ち消される場合も）今までどおり「確認できない」。「署名後に変更あり」の判定と D-126 の打ち消しの条件は変えない。
- 理由: SPEC:72・122-123。画面は根を持たないので、正しい署名が一度も有効にならなかった。
- 捨てた案: `SignatureInfo` に bool を足す（ありえない組み合わせができ、画面の取りこぼしをコンパイラが見つけない）。打ち消された署名も有効にする（自分の鍵で署名を足せば、間の改変があっても有効と出る）。
- 覆すとき: ppew-pdfcore の sign/verify.rs、ppew-pdf の signature_ui/verify.rs。OS の信頼の一覧につないだとき。

## D-136 未決の8項目への回答（るりあの決定、2026-12-20）
1. **暗号化した PDF（D-134 を覆す）:** 権限パスワードを入れれば署名・注釈・フォーム・ページ操作をできるようにし、暗号を保ったまま保存する。条件は (a) 開く→編集→保存→開き直して、中身が残り暗号もかかったままかの往復テストを必ず入れる、(b) 対応していない暗号方式は今どおり断る。SPEC:148 は変えない。今回の PDF の区切りに含める（ROADMAP PD-M5-4e9）。D-132 の「暗号化した PDF は保存を断る」もこれで置き換える。
2. **書記素の境目:** ppew-ui に `unicode-segmentation =1.13.3`（Cargo.lock に既にある版）を足し、line_input.rs の近似を置き換える。
3. **開発ビルドのデバッグ情報:** ルートの Cargo.toml に `[profile.dev] debug = "line-tables-only"`。
4. **mutants を夜だけ全コアで回す件:** 不要（GitHub で回している）。閉じる。
5. **AC-009 の再計算の速さ:** 後の最適化の段階で測る。
6. **台帳の新形式への移行:** 今はしない。後でるりあがやる。
7. **画像の切り抜き（Slides）:** 分ける。PowerPoint で切り抜かれた画像を切り抜いた形で表示するのは M2、Forma Slides の中で切り抜く操作と補正は第4段階（slides の PLAN・SPEC を直した。表示は `a:srcRect` の読み込み・描画・保存が実装済み）。
8. **新しく足した文字のフォントのテーマ参照:** 第3段階（テーマ編集）と一緒に、テーマ参照で持つ形に直す。今はこのまま。

## D-137 暗号化した PDF の保存の作り（仮決め（自走）、2026-12-20、PD-M5-4e9a。D-136 の 1）
- 対応する方式（往復テストで確かめた組だけ）: /Filter /Standard の R2・R3（RC4）、R4（StmF・StrF の CFM が V2 か AESV2）、R6（AESV3）。R5、Identity・名前の無い CF、`/EFF` を持つ文書、ほかの方式は `Open(Invalid)` で何も書かない。lopdf は知らない方式を黙って RC4 にするので、`load::open_for_save_with_password` が復号後の状態を見て断る。
- 権限: 所有者パスワードか、編集（内容・注釈・フォーム・ページ）がすべて許された利用者パスワードだけ（`access` と同じ判定）。足りなければ `Required`。
- 書き方: 追記保存は lopdf が同じ鍵で暗号化して trailer に /Encrypt を戻す。ページ操作（書き直し）は `into_bytes` の中で同じ鍵で `encrypt` する。/O /U /P /R と /ID は変わらない。署名辞書の /Contents は暗号化しない（ISO 32000-2 7.6.2 の例外。lopdf 0.48 の encryption.rs も同じ）。
- 範囲外（暗号化した PDF では断ったまま）: 結合・分割・他の文書へのページの挿入元・文字の編集・OCR。抽出は暗号を保って出す。
- 画面はパスワードをそのウィンドウを開いている間だけメモリ（`Zeroizing`）に持つ。監査 6c の「使い終わったら消す」は「ウィンドウを閉じたら消す」に変える（保存のたびに開き直すため）。ディスク・ログ・エラー文には出さない。
- shortcut: lopdf の読み込みは壊れた AES の物の復号の失敗を知らせないので検出しない（元から読めない物）。
- 覆すとき: ppew-pdfcore の load・save・sign・pages の `_with_password`。


## D-138 PDF の今回の区切り: 自動で確かめられる部分が合格、残りは手動確認待ち・後の段階（仮決め（自走）、2026-12-21、PD-M5-5c・5d）
- 決めたこと: PPEW PDF の MVP を「自動で確かめられる部分が合格、残りは手動確認待ち／後の段階」として締め、版を 1.6.8（小さい番号）にする。大きい版は上げない（AC が未達のため。CLAUDE.md 8章の方針、D-035 の前例）。
- 一部合格の3件: AC-016（別の書体を選べない）・AC-017（同じ系統の別フォントを選ばない）・AC-023（ページ操作・文字の編集・OCR・署名は元に戻せない。注釈とフォームの記入は元に戻せる）。次の段階以降に直す。
- 後の段階・手動確認待ち: 性能 AC-001/002/028/030 と PD-M5-3a〜3d は Mac に Metal Toolchain が無く画面の release ビルドができないため手動確認待ち（るりあの「後の最適化の段階」、2026-12-20）。画面の目視・Windows・Acrobat での確認も同じ。
- 根拠: release-auditor の確認（失敗 0）と main の CI（privacy・docs・macos）が緑。mutants は定期実行（D-129）で確認、直近 success。check.sh は Mac で回さない（D-123）。
- 捨てた案: 一部合格3件を直してから版を上げる（Writer への着手が遅れる。直す対象は ROADMAP に残す）。
- 覆すとき: 3件を直したとき、または性能を計測したときに版と判定を更新する。

## D-141 CFF（OpenType）・.ttc の埋め込み: 既存の subsetter で部分化し CIDFontType0・FontFile3 で入れる（仮決め（自走）、2026-12-21、PD-AC016-cff。AC-016・017）
- 決めたこと: 依存は足さない（`subsetter` 0.2.6 が CFF と .ttc の番号指定に対応）。`font_embed::embed_subset_at(font, 番号, 名前, 文字)` が TrueType・OpenType/CFF（OTTO）・.ttc を受け、CFF は `CIDFontType0`＋`FontFile3 /OpenType`（CIDToGIDMap なし。CID＝部分化後のグリフ ID）で埋め込む。TrueType は従来どおり。`system_fonts` の候補に Mac の `/System/Library/Fonts/ヒラギノ明朝 ProN.ttc`（通常=0番 W3、太字=2番 W6、斜体は無く傾けて作る）を足した（決まった名前のみ・フォルダは走査しない）。順は Times New Roman・Georgia の後ろ（英数字だけなら従来の書体、日本語が混ざるとヒラギノ明朝）。
- 限界: CFF2・可変 CFF は断る（`SaveError::Font`）。縦書きは別。Acrobat の目視は手動確認待ち。
- 覆すとき: 候補に Yu Mincho など他の Mac の書体を足す。

## D-140 文字の編集の書体: OS の TrueType フォントを決まった名前だけ読んで系統に合わせる（仮決め（自走）、2026-12-21、PD-AC016-fonts。AC-016・017）
- 決めたこと: 依存・フォントの同梱を足さず、`ppew-pdfcore::system_fonts` が決まった名前のファイル（Mac: Times New Roman・Georgia、Windows: 游明朝・Times New Roman・Georgia。フォルダは走査しない・32MiB まで・TrueType のみ）を読む。元のフォントの名前と Flags から系統（明朝/セリフ か ゴシック）を推し、`FontChoice::Auto` は元がセリフなら全文字が入る OS のセリフ体、無ければ Noto Sans JP。`FontChoice::System(i)` で書体を選べる（画面の一覧は `font_choices()`）。選んだ書体に無い文字（日本語など）が混ざると Noto Sans JP に戻る。太字・斜体は元に合わせ、書体に太字・斜体のファイルがあればそれを使う。通知は「元のフォントではなく〇〇」（〇〇は実際に使った書体）。
- 根拠: Mac の日本語の明朝（ヒラギノ明朝など）は .otf/.ttc で、いまの埋め込み（TrueType の glyf）に載せられない。CFF・ttc の対応は別の手順。
- 限界: 日本語の明朝が使えるのは Windows の游明朝だけ。Mac では英数字のセリフ体まで。画面の目視と Acrobat は手動確認待ち。
- 覆すとき: CFF・ttc の埋め込みを足したら候補にヒラギノ明朝などを足す（D-141 で対応済み）。

## D-139 ファイル全体を書き換える操作の元に戻す: 前後のバイト列のスナップショット（仮決め（自走）、2026-12-21、PD-AC023-rest）
- 決めたこと: ページ操作（回転・削除・並べ替え・挿入）・文字の編集・OCR・署名（署名画像の配置を含む）は、ファイルを書き直す操作なので、`ppew_pdfcore::snapshot::FileHistory`（操作の前後のバイト列を一本の鎖で持つ）で戻す。注釈・フォームの `edit::History` はそのまま。⌘Z は注釈・記入の履歴を先に使い、無ければファイルの鎖を使う（`PdfApp::history_step`）。
- 上限: 200 回（`edit::MAX_HISTORY` と同じ）、持つバイト列の合計 256MB（アプリ全体の 500MB より小さく）。超えたら古い方から捨てる。1回分すら入らない大きさなら記録せず戻せない。テスト: ちょうど200回、1つ超えると最古が落ちる、メモリ上限。
- 戻す・やり直す = その版でファイルを書き直す（`commit`: 一時ファイル経由、読んだ後に外で変わっていたら書かない、変更前は控えに残す）。元ファイルを控えなしで上書きしない決まりは変えない。開けない版は書かない。
- 署名: いまのファイルに署名があれば、戻す前に警告する（追記で付けた署名は書き直した版へ戻すと消える。署名後に書き直した操作を戻すと署名は戻るが、書く前に聞く）。キャンセルなら鎖を元の位置に戻す。
- 追記保存（注釈・記入）で中身が変わったら鎖を捨てる（追記した分が、古い版へ戻すと失われるため）。保存済みの注釈・記入の取り消しは従来どおり `History`（書き直さず追記で書く）。
- 暗号化した PDF は、パスワードを保ったまま同じ経路で戻せる。
- 捨てた案: 逆操作を操作ごとに作る（ページ操作は PageDoc の組み直しなので、前後のバイト列のほうが確実）、差分で持つ（実装が重い）。
- 覆すとき: 上限が足りない・遅いとき（`snapshot::MAX_BYTES`）。


## D-142 Writer の土台: 版・ページ割り・読み書きの場所（仮決め（自走）、2026-12-21、WR-M0-1a〜1c・M0-2）
- 版（G-11=A、WD-01）: PLAN の 0.1.0〜1.0.0 は使わず、Writer の各区切りは「次の小さい番号」、MVP で真ん中の番号。G-10 は PDF 先行（D-110）で Sheets の ⏸ SH-M5-7 だけ残るので、着手してよいと仮決め。
- ページ割りは `crates/ppew-wml/src/pagination/`、parley を直接使い、ppew-core は変えない（G-20=A、WD-02〜04）。render の持ち場に pagination を足した。
- .docx の読みは ppew-wml（quick-xml と `ppew_core::package`、自前の上限）、保存は ppew-ooxml の `save_unchanged_to_vec`・`save_with_changes_to_vec`・`save_with_parts_to_vec`。ppew-ooxml の公開 API は変えない（WD-05）。
- 外部の画像・テンプレート・フィールドの外部参照は確認なしに読まない。ブランチは `claude/<手順ID>`、bin は `writer-bench-open`、テストと期待値は `crates/ppew-wml/tests/`。

## D-143 Writer の依存: pulldown-cmark（SPEC 8章の技術スタックで決め済み、仮決め（自走）、2026-12-21、WR-M2-3）
.md の読み込みに `pulldown-cmark 0.13.6` を ppew-wml だけが使う。parley（ページ割り）も ppew-wml が workspace 依存で使う。リンク先・画像は取得しない（AC-028）。

## D-144 Writer の貼り付けの扱いと新しい文書の既定値（仮決め（自走）、2026-12-21、WR-M3-3c・3f1）
- 貼り付け（D-046 を前例）: `\r\n` は改行にし、タブ以外の制御文字（改ページ U+000C を含む）は落とし、上限は 100 万文字。
- 新しい文書: A4 縦（11906×16838 twip）、余白は上 35mm・下左右 30mm、本文 10.5pt、游明朝（無ければ Noto Serif JP）、見出し1〜3。値は日本語版 Word の既定の記憶に基づく仮の値で、実機の Word での照合は手動確認待ち（`docs/PROGRESS.md`）。

## D-145 Writer の .rtf は自作、.doc は office_oxide（仮決め（自走）、2026-12-21、WR-M2-2b・4a・4b）
- .rtf は自作（`crates/ppew-wml/src/rtf.rs`）。候補の crate は unwrap・深さの上限なしで、上限と Result を守れないため。深さ64・入力の大きさ・`\bin` の範囲に上限。覆すとき: この1ファイルを差し替える。
- .doc は `office_oxide 0.1.17`（SPEC 8章の技術スタック。ppew-wml だけが使う）。先頭バイト（OLE）で判定。正常な .doc の読みは見本が無く未確認（手動確認待ち）。

## D-146 .docm を .docx で別名保存するのは断る（仮決め（自走）、2026-12-21）
- 案B: マクロ（VBA）を勝手に消して .docx にしない。.docx への別名保存は断って案内する。マクロは実行も解釈もしない（CLAUDE.md 0章）。

## D-147 テキスト系の入力上限と XML の要素数上限（仮決め（自走）、2026-12-21）
- テキスト系の入力上限は 64MiB、ブロック数は 100 万。XML の要素数は 100 万で打ち切り、超えたら Result のエラーにする。
- 覆すとき: 上限が足りない・遅いとき（上限の定数を1か所で変える）。

## D-148 commentsExtended の関係の型・内容の種類・名前空間（仮決め（自走）、2026-12-21）
- 関係の型: `http://schemas.microsoft.com/office/2011/relationships/commentsExtended`。内容の種類: `application/vnd.openxmlformats-officedocument.wordprocessingml.commentsExtended+xml`。
- 名前空間: w14 = `http://schemas.microsoft.com/office/word/2010/wordml`、w15 = `http://schemas.microsoft.com/office/word/2012/wordml`。
- 読んだ部分は書き戻し、Writer が理解しない要素は消さない（0章）。Word での見え方は手動確認待ち（`docs/PROGRESS.md`）。

## D-149 変更履歴の作成者名の初期値と記録の限界（仮決め（自走）、2026-12-21）
- 変更履歴の作成者名の初期値は「るりあ」。
- 記録できないのは Enter（段落の追加）と段落の結合。段落をまたぐ削除・貼り付けは記録する。覆すとき: 段落の追加と結合を記録する操作を足すとき。

## D-150 開発の進め方を作り直し、正を CLAUDE.md 8章の1か所にした（るりあの依頼で Claude が作成、2026-12-22）
- 決めたこと: (1) 進め方の正は CLAUDE.md 8章だけにし、ROADMAP 0章には自走の判断・止まる条件・依頼文のひな形を、HANDOFF には参照だけを残す。(2) push の前の手元の関門に `cargo clippy -p <変更したクレート> --all-targets -j 2 -- -D warnings` を足す（D-123 の `cargo check -p` を置き換える。全クレートの clippy・全テストが CI なのは変えない）。(3) 担当は通常3人・最低2人を同時に動かす（るりあの指示）。同じクレートでも触るファイルが重ならなければよく、混むファイル（`lib.rs`・`model/mod.rs` など）を触る手順だけ同時に1人。共有の型は先に main に入れ、まとめ直し用のブランチは作らない。(4) 担当のモデルを `.claude/agents/*.md` に書く（実装は Sonnet。D-125 の3のとおり）。(5) 同じ PR が3回落ちたら新しい手順を止めて切り分ける。
- 理由: 2026-12-12〜21 の PR の CI 200回のうち失敗は31回で、25回が clippy、2回が fmt。158ブランチ中127本は1回目で通った。clippy は CI まで行かないと分からない決まりだった。12-21 は同じ `ppew-wml` を複数の担当が同時に書き、まとめ直しの PR 2本がそれぞれ4回目の CI でやっと通った。決まりも食い違っていた（ROADMAP「check.sh が緑まで PR を作らない」と D-123、担当の定義に残った D-102・D-109 など）。
- 捨てた案: 1クレート1人（ぶつからないが、Writer の並列が減る。るりあが2人以上の維持を選んだ）。Mac で全クレートの clippy や check.sh を回す（熱くなる、D-102）。CI に下書きの PR で何度も出して直す（1往復に数分かかり、並列の PR が詰まる）。
- 置き換えるもの: D-125・D-126 の (3) の運用の決まりは 8章に取り込んだ。D-123 は (2) の点だけ変わる。
- 覆すとき: CLAUDE.md 1章・4章・8章、ROADMAP 0章、`.claude/agents/*.md` の冒頭の一文と model、`.claude/commands/{check,parallel}.md`。clippy -p で Mac が熱くなる・1分を大きく超えるなら (2) を `cargo check -p` に戻す。

## D-151 mutants の定期実行を「前回の実行の後の変更」にし、ppew-wml を足す（るりあ承認、2026-12-22）
- 決めたこと: 定期実行の起点を「3時間前」から「前回成功した定期実行のコミット」に変える（前回が無ければ24時間前）。対象と手動の選択肢に ppew-wml を足す。次の定期実行が来ても前の実行を取り消さない（D-129 の cancel-in-progress を置き換える）。GitHub の「マージ後にブランチを自動で消す」もオンにした。
- 理由: 2時間ごとの指定でも実際は4〜9時間空き、間の変更が漏れていた。12-21 の3回は何も検査していない。Writer の保存・読み込みは一度も対象になっていなかった。取り消しがあると、長い検査が終わらないまま繰り返す。
- 残り: この変更より前の ppew-wml は定期実行では拾わない。ROADMAP の `WR-*m` の手順で手動で回す。
- 捨てた案: 幅を12時間に広げる（同じ変更を何度も検査し、それより空けば漏れる）。
- 覆すとき: `.github/workflows/mutants.yml`。

## D-152 .docx の読み込みの上限を文書全体で「要素＋属性 400万」にする（仮決め（自走）、2026-12-22）
- 決めたこと: 部品ごとに100万要素だった上限を、文書全体の要素と属性の合計 400万にする（WR-M5-4d-5、ppew-public#278）。`XmlLimits::max_elements` の意味は「要素と属性の合計」になる。
- 理由: 部品ごとだと大きいヘッダーを多数並べてメモリを使い切れる。400万は1000ページ級（150万〜300万）からの見積もりで、実測していない。最悪時の解析中の木は約500MBの見積もり。
- 捨てた案: 部品ごとの上限のまま（合計が抑えられない）。
- 覆すとき: 正しい大きい文書が断られたら値を上げる（WR-M5-3a の計測で確かめる）。

## D-153 Writer の上付き・下付きの見た目と、入れ子の上限（仮決め（自走）、2026-12-22）
- 決めたこと: (1) 上付き・下付きは文字を 0.65 倍にし、ベースラインを元の大きさの -0.35（上付き）・+0.14（下付き）ずらす（ppew-public#285）。(2) `ins`・`del`・`fldSimple` の入れ子は合わせて8段まで。超えたら `TooComplex` で断る（ppew-public#281）。
- 理由: (1) Word との見比べはしていない仮の値。(2) 中の文字を段ごとに写すので、上限256段だとメモリと時間が最大約256倍になる。
- 捨てた案: (2) 写しを無くす（`RevisionMark::text`・`Field::cached` の型を変える必要がある）。
- 覆すとき: (1) `crates/ppew-wml/src/pagination/`。(2) 正しい文書が断られたら段数を上げる。

## D-154 Writer の Tab と F6 の割り当て（仮決め（自走）、2026-12-22）
- 決めたこと: 本文の Tab はタブ文字を入れる。F6／Shift+F6 で本文とボタンを行き来し、ボタンの上は Tab／Shift+Tab で移る（ppew-public#292）。
- 理由: Word と同じく本文の Tab は文字の入力にし、キーボードだけでもボタンへ移れるようにする。
- 捨てた案: 本文の Tab で次のボタンへ移る（タブ文字が打てない）。
- 覆すとき: `crates/ppew-writer/src/screen_text.rs` の `focus_key`。

## D-155 使い勝手の14案を全部採る（るりあ決定、2026-12-22。順番と書き方は仮決め）
- 決めたこと（るりあ）: 見本で見せた14案（`docs/UX-IDEAS.md` の UX-01〜14）を全部採る。実装は後でよい。
- 仮決め（Claude）: (1) 着手は全アプリの MVP の後。順番はおすすめ3つ（UX-07・02・01）→ 手間の小さい物 → 中 → 大。(2) 第2〜第5段階の番号は変えず、「使い勝手」を別の行にする。(3) 中身は `docs/UX-IDEAS.md` の1か所に書き、AC は着手時に各 SPEC に足す。(4) UX-09 は What-If 分析の簡単な形の先取りで、第4段階の What-If はそのまま残す。
- 理由: いまの Writer の MVP の範囲と判定を動かさない。4アプリ共通の案を4つの SPEC に写すとずれる。
- 捨てた案: いまの MVP の AC に足す（判定がやり直しになる）。Office と同等にする第2段階より後に回す（毎日の使い勝手に効くのが遅くなる）。
- 覆すとき: ROADMAP 1章「使い勝手の追加」の並びと着手の条件。

## D-156 画面を先に作り、中身は後から埋める（るりあ決定、2026-12-22。進め方の細部は仮決め）
- 決めたこと（るりあ）: 承認済みのモックアップの見た目で、画面から先に作る。後日としていた WR-M3-14 をここで始める（ROADMAP UI-2）。
- 確かめたこと: Writer の編集画面を GPUI で描いた試作は、モックアップとほぼ同じ見た目になった（`crates/ppew-writer/examples/mock_shell.rs`）。この Mac で debug の画面を組めた。Metal Toolchain も入っている（D-138 の時は無かった）。release のビルドは試していない。
- 仮決め（Claude）: (1) 順番は 共通の部品 → Writer → Slides・Sheets・PDF → 14案。(2) 中身がまだの物は `PPEW_UI_PREVIEW=1` の時だけ見せる。(3) 色と寸法の正は `docs/UI-DESIGN.md`。(4) D-155 の着手の時期を変え、14案の画面は先、中身は Writer の MVP の後。
- 理由: 見た目は決まっていて、Writer の中身も大部分できている。先に画面があれば、中身を作り込む前に使いにくい所を直せる。
- 捨てた案: Writer の MVP の後に画面を直す（右の欄や道具バーを二度作ることになる）。動かないボタンを普段の画面に出す（使えると誤解する）。
- 影響: Writer の MVP の判定は、UI-1・UI-2 の分だけ遅れる。
- 覆すとき: ROADMAP 1章「★ 画面を先に作る」の節。
- 追記（るりあ決定、2026-12-22）: 古い画面は壊してよく、新しく作る。読み込み・保存・編集操作などの中身は残して、新しい画面から呼ぶ。作りかけの間は、画面から使えない機能があってもよい（ROADMAP の「いま動く機能を落とさない」の決まりは外した）。まだつないでいない機能は ROADMAP の各手順の下に一覧で残す。

## D-157 Writer の画面は紙を主役にし、情報を減らす（るりあの指摘、2026-12-22。並べ方は仮決め）
- 指摘（るりあ）: 文字の大きさを1ずつ上げ下げしたい。「標準」が何のボタンか分からない。PDF だけでなく色々な形式で書き出したい。ページの縦横・見開き・紙の大きさを変えたい。コメントのせいで書類が狭い。情報が点在して疲れる。
- 仮決め（Claude）: `docs/UI-DESIGN.md`「並べ方の決まり」。始めは左右の欄を閉じる、同じ操作を2か所に置かない、コメントは余白の印にする。文字の大きさは文書と同じ pt で1ずつ変える（Word の値とずれないように px にしない）。
- 書き出しは「書き出し」のメニューにまとめる。まだ処理が無い形式は、できるまで普段の画面に出さない。
- 捨てた案: 吹き出しを紙の横に並べ続ける（いつも幅を取る）。道具バーに形式ごとのボタンを置く（ボタンが増えて点在する）。
- 4アプリとも同じ決まりにする。覆すとき: `docs/UI-DESIGN.md` の「並べ方の決まり」。

## D-158 画面の文字を、書体の輪郭から描けるようにする。ppew-ui に skrifa を足す（仮決め（自走）、2026-12-22）
- 問題: 同梱の Noto Sans JP は可変フォントで既定が 100（極細）。GPUI の `paint_glyph` は軸を渡せず、画面の文字が全部極細になる。太字・合成の斜体・回転も反映されない。Slides の PDF は軸を渡しているので正しい。Writer は `ppew-wml` がふつうの文字に太さを渡しておらず、PDF も細かった（同じ手順で 400 を渡すように直した）。
- 決めたこと: `paint_glyph` で正しく出ない文字（可変の軸・合成の太字・斜体・回転）だけ、`skrifa` で輪郭を読んで描く。`skrifa` は parley 0.13.0 がすでに使っている 0.49 と同じ版にし、新しい crate は増やさない。
- 捨てた案: 太さごとの静的なフォントを同梱する（約10MB 増え、文字の配置に使う書体と別の物になる）。GPUI を改造する（固定コミットを自分で保守することになる）。
- 覆すとき: `crates/ppew-ui/src/canvas/paint.rs`。GPUI が可変の軸を受けるようになったら戻す。

## D-159 表のセルの編集は、セルの中身を小さな本文とみなして行う（仮決め（自走）、2026-12-22）
- 決めたこと: `cell_edit.rs` がセルの中身（`Vec<Block>`）から小さな `Editor` を作り、本文と同じ `Edit`・貼り付け・変更履歴の処理を当てて、1つの元に戻す段（`Step::Cell`）で書き戻す。`Pos` は変えない（`Pos::block` はセルの中の位置として使う）。節は渡さず、変更履歴の id は文書全体から採番する。
- 結合の持ち方（UI-2j で変更）: 読み込むときに横の結合を隠れたセルへ広げ、`cells` の添字を格子の列にそろえる。縦も横も `layout.merges` に入れ、行の始まりのずれは `TableRow::grid_before`、元のセルとの対応は `cell_from` に持つ。前の `Table::loaded_merges` はやめた。
- 捨てた案: `Pos` にセルの場所を足す（使う所すべてに波及）。打鍵ごとに表全体を差し替える（元に戻す履歴が表の写しで膨らむ）。
- 覆すとき: `crates/ppew-wml/src/cell_edit.rs`。表の中の表は編集を断る（`shortcut:`）。

## D-160 窓にクリックとキーを流すテストのため、gpui の `test-support` をテストの時だけ使う（仮決め（自走）、2026-12-22）
- **決めたこと:** ppew-writer と ppew-slides の dev-dependencies で、同じ固定コミットの gpui に `test-support` を付ける。Cargo.lock に41の crate が増える（proptest・criterion など。どれも gpui のテスト用の依存）。
- **理由:** 本物の窓を操作したら、選択の色・メニュー・⌘B など、窓なしのテストでは見つからない不具合が続けて出た。毎回手で確かめる代わりに、CI で同じ操作を流したい。
- **確かめたこと:** workspace は resolver 2。`cargo tree -p ppew-writer -e no-dev` の gpui に `test-support` は付かず、proptest も出ない（配るアプリには入らない）。
- **捨てた案:** `raw-window-handle` で偽の窓を自作する（crate は増えないが、イベントの配り方まで自分で真似ることになり、本物とずれる）。
- **限界:** 描く順番の間違い（選択の色が紙の下に隠れるなど）はこのテストでは捕まらない。画面の目視は続ける。

## D-161 段落を割る・つなぐ保存は、段落の XML を元のランと目印から組み直す（UI-2k、2026-12-22）
- **決めたこと:** 元の段落をランと「ラン以外の物」（ブックマーク・コメントの範囲・フィールドの区切りなど）に分け、ランは元の入れ物（リンク・単純フィールド・コンテンツコントロール）に包み直し、目印は隣の残るランの位置に置く（`ppew-wml/src/save/source.rs`）。それでも保存できない形になる操作は、画面が保存の試し組みをして、その場で取り消す（`SaveCheck`）。
- **理由:** 保存の時に断ると、それまでの編集がまとめて保存できなくなる。試し組みは2000段落で数ミリ秒（release、クラウドの Linux）。
- **捨てた案:** 操作ごとに「断る条件」を画面側に書く（保存側の条件と二重になり、ずれる）。
- **限界:** 節の区切りのある段落どうしをつなぐ編集、記号・図形など文字に出ない中身を失う編集、読み込んだフィールドの表示値の更新は、まだ保存できない（取り消して知らせる）。

## D-162 Writer のフォントは端末のものを引き、テストは同梱だけで組む（仮決め（自走）、2026-12-22、WR-M2-16a）
- **決めたこと:** アプリ（ppew-writer）は起動時に `use_system_fonts()` を呼び、端末のフォントも使う。呼ばなければ同梱の Noto Sans JP だけで、テストの数値はどの端末でも同じ。文字ごとに「欧文の指定 → 似た名前（`ppew_core::layout::similar_families`）→ 和文の指定 → 似た名前 → 同梱」の順に探す。指定はラン → 段落スタイル → 文書の既定の順で、テーマの指定（`word/theme`）も引く。新しい文書の既定は游明朝、`Code` は Menlo。
- 表示用の指定は `Run.face` などに分けて持ち、保存は今までどおり `Run.font` と元の XML を使う（触らない指定は変わらない）。
- ppew-core に `similar_families` を公開し、等幅（Menlo・Consolas・Courier New）の代わりの行を足した（Slides の代わりのフォントにも効く）。
- **捨てた案:** 游明朝・Noto Serif JP を同梱する（容量が大きい。WR-M3-3e で別に決める）。ppew-ooxml の保存の形を変える。
- **覆すとき:** `crates/ppew-wml/src/pagination/faces.rs`。

## D-163 ページ番号は描くときに計算する。日付のために ppew-wml に chrono を足す（仮決め（自走）、2026-12-22、WR-M2-15）
- **決めたこと:** 読み込んだ `PAGE`・`NUMPAGES`・`DATE` のランに印（`Run.field`）を付け、ランの文字が保存値のままのときだけ計算した値に差し替えて描く（保存は変えない）。`w:pgNumType` の開始番号と形式、`w:sdt` の中のヘッダー・フッターの段落も表示する。日付は端末の今日（`chrono`。すでに Cargo.lock にある版）。
- **限界:** 本文のページ番号は一度ページを割ってからもう一度配置するだけ（値の長さでページがずれても直さない）。表の中と変更履歴のある段落は保存値のまま。
- **覆すとき:** `crates/ppew-wml/src/fields.rs`・`page_display/mod.rs`。

## D-164 スライドの大きさの変更は、中身を縮尺して中央に置き、マスターとレイアウトも同じに縮める（仮決め（自走）、2026-12-22）
- **決めたこと:** PowerPoint の「サイズに合わせて調整」を手本に、縮尺は幅と高さの比の小さい方、余りは両側に半分ずつ。位置・大きさ・文字の大きさ・字下げ・段落の間隔・表の列幅と行の高さ・SmartArt の描画済みの図形に掛ける。スライドだけでなく、レイアウトとマスターにも同じ縮尺を掛ける。
- **保存のしかた:** 開いた時の資料モデルと元の XML の両方に同じ縮尺を掛けてから、いつもの「違う所だけ書く」保存をする（`save_pml/resize.rs`）。`Presentation::prev_sizes` に変える前の大きさを順に覚え、画面と保存で同じ計算（`SlideFit`）を繰り返す。大きさを変えた保存では、スライド・レイアウト・マスター・SmartArt の描画・`presentation.xml` を書き直す。ほかの要素と属性はそのまま。元に戻せば元のバイト列に戻る。
- **元に戻す:** 逆の縮尺ではなく、変える前の資料を丸ごと持つ（`Op::ReplacePresentation`）。逆の縮尺だと丸めと中央寄せで元の位置に戻らない。
- **捨てた案:** スライドにだけ書く（飾りと新しいスライドが元の位置に残る）。資料モデルの差分として書く（継承が切れて、スライド番号などのフィールドが普通の文字になる）。文字の大きさを変えない（0.75 倍の枠から文字があふれる）。
- **限界:** 線の太さ・影・文字の枠の余白・コメントの印の位置・ノートは変えない。`p:sldSz` の `type` は外す（custom の扱い）。大きさは4つから選ぶだけで、縦向き・数値の入力・「最大化」は無い。文字を縮める計算と PowerPoint の結果は見比べていない（手動確認待ち）。
- **覆すとき:** `crates/ppew-core/src/edit/slide_size.rs` の `SlideFit`。

## D-169 ⌘K の計算は分数で誤差なく解き、区切りなしでコピーする（2026-12-23、るりあ「いいね」）
- **決めたこと:** 四則と括弧だけを i128 の分数で解く（大きい数でも桁が落ちない）。表示は整数部を3桁区切り、コピーは区切りなし（貼った先で数として読める）。割り切れない値は小数10桁ほどで四捨五入。日本語入力のまま打った「。」「・」も小数点・割り算として読む。
- **捨てた案:** f64 で有効12桁（試作。1,234,567,890,123+1 が狂う）。多倍長の crate（依存が増える）。
- **限界:** 約 1.7×10³⁸ を超える値は候補を出さない。
- **覆すとき:** `crates/ppew-ui/src/quick.rs` の `Ratio`。

## D-168 なんでも打てる検索の試しは表示の位置だけ（UX-04、2026-12-22）
- **決めたこと:** 行き先（セル・スライド・ページ・本文の当たり）だけ選んでいる間に試す。文字の大きさ・色は Enter で当てるだけ。PDF の本文は裏で探すので、件数を出さず検索の欄に回す。PDF の色は既存の「色を〇にする」が当たるので足さない。計算は結果をコピーする。
- **捨てた案:** 書式を当てて元に戻すで取り消す（やり直しの履歴が消え、自動保存に残りうる）。
- **限界:** 大きさ・色は試せない。Writer は 2026-12-22 に接続（AC-037）。
- **覆すとき:** 描画の時だけ書式を重ねる仕組みを各アプリに足す。

## D-165 Sheets の UX-07〜09 を順番より先に作り、PDF にグラフとデータバーを描く（2026-12-22）
- **決めたこと:** るりあの指示（未実装を大量に進める）で、「UI-6 と Writer の MVP の後」を待たずに UX-07〜09 の中身と画面を作った。目盛り線の切り替えに合わせ、PDF 書き出しがグラフを描いていなかったのを直した（印刷範囲の指定が無ければグラフの終わりまで）。データバーも描く。
- **捨てた案:** 中身だけ作って画面を UI-6 に残す。
- **限界:** 目盛り線を消すのは、描画命令から色と太さの合う線を抜いている（`chart_render.rs`。ppew-core の `Chart` に欄が無い）。`rowGrandTotals`／`colGrandTotals` の向きが Excel と同じかは未確認。

## D-166 Writer の PNG 書き出しは、作った PDF を ppew-pdfcore の描画で画像にする（仮決め（自走）、2026-12-22、WR-M5-7）
- **決めたこと:** PDF 書き出しと同じ描画命令から PDF をメモリに作り、`ppew_pdfcore::render::render_page` で1ページずつ描く。150 dpi、1辺 4096px まで、500 ページまで。ppew-writer に `ppew-pdfcore` を足し、画素を PNG にするために `hayro`（workspace の同じ版の `vello_cpu::Pixmap`）も使う。新しい外部 crate は増えない。2ページ以上は `名前-1.png`…で、今あるファイルは上書きしない。
- **捨てた案:** 描画命令を直接ラスタ化する処理を書く（今ある描画と二重になる）。PNG の符号化を自作する。
- **覆すとき:** `crates/ppew-writer/src/png_export.rs`。符号化を ppew-pdfcore に移せば hayro の依存は外せる。

## D-167 仮決め（自走）UX-03「つながった数字」の保存先（2026-12-23）
- **決めたこと:** 文書（.pptx・.docx）の中の customXml 部品 1 つに、元のファイル・シート・セル・入れた文字・文書内の場所を書く（`ppew-core::links`）。元のファイルは、文書のフォルダから見た相対パスだけ（同じフォルダかその下。絶対パス・`..`・URL は書かないし読まない）。元を動かしたら、同じ相対パス → 文書と同じフォルダの同じ名前の順に探し、無ければ利用者に選んでもらう（ディスクを探し回らない）。読むのは確認の後で、保存済みの値だけ。
- **理由:** customXml は Office が開いて保存しても持ち続ける仕組み。本文の XML に独自の要素を足さないので、本文を壊さない。
- **捨てた案:** 文書の外の控えファイル（渡すと消える）。図形や段落の extLst・ブックマークに直接書く（Office で保存すると消える恐れ、アプリごとに別の作りになる）。絶対パス（利用者名が漏れる）。
- **まだ:** 部品を .pptx・.docx に足す保存の配線は、入れる操作を作る時に足す。Office で保存し直して残ることは実機で未確認。**るりあが決めること:** 数字の入れ方（貼り付けたら自動でつなぐか、メニューから選ぶか）と、古くなった数字の一覧の出し方。
- **直す場所:** `crates/ppew-core/src/links.rs`。
- **追記（画面。仮の決定。るりあ未確認）:** (1) つなぐのはメニューから選んだ時だけ（Sheets の「つなげる形でコピー」→ Slides の「表の数字をつないで貼り付ける」。普通のコピー・貼り付けは変えない）。(2) 古い数字は右の「書式」の一番上に一覧を出し、1件ずつか全部を押して更新する。勝手には書き換えない。表を読むのは「元の表と比べる」を押した時だけ。依存を足した: ppew-slides → ppew-sml（表の値を読む）。文字を打っている図形にだけ貼れる（ノートは対象外）。**Writer の画面は未対応**（`ppew-core::links` をそのまま使える）。題名・本文は対象、グラフの中の数字は対象外。

## D-173 仮決め（自走）UX-03 の Writer の画面と、元の表を読む所の共用（2026-12-22）

- **決定:** 依存を足した: ppew-writer → ppew-sml（元の表の値を読む）・ppew-ooxml（保存の失敗の型）。表を開く所は ppew-slides から ppew-sml（`linked.rs`）へ移し、2つのアプリが共用する。形は Slides と同じ（D-167 の追記）。Writer は右の欄のどちらの見出しでも一番上に出し、比べた後は最初の古い数字を本文で選ぶ。「全部更新」の元に戻すは1件ずつ。

## D-171 游明朝が無いときのために Noto Serif JP を同梱する（仮決め（自走）、2026-12-22、WR-M3-3e1・3e2）
- **決めたこと:** 可変フォント `assets/fonts/NotoSerifJP-wght.ttf`（SIL OFL 1.1、`OFL-NotoSerifJP.txt`。google/fonts の `ofl/notoserifjp/`）を同梱する。明朝の代わりの候補の最後に置き、端末の明朝が1つも無いときに使う（游明朝のほか MS 明朝なども同じ）。`privacy.json` の大きいファイルの許可にこの1つを足した。
- **理由:** AC-032 の「本文 游明朝相当、無ければ Noto Serif JP」。同梱しないと端末によってゴシックになり、改行もそろわない。
- **捨てた案:** 同梱せず端末の明朝だけに任せる（無い端末でゴシックになる）。静的な Regular だけを入れる（太字が擬似になる）。使う文字だけに削る（入力する文字が決まらない）。
- **代償:** 実行ファイルとリポジトリが約 13.6 MB 大きくなる。

## D-170 PDF の BMP・TIFF は `image` で復号して入れる（仮決め（自走）、2026-12-22、AC-022）
- **決めたこと:** ppew-core に `image = 0.25.10`（`default-features = false`、`bmp`・`tiff` だけ。Cargo.lock に既にある版）を足す。画素数の上限は今の `drawable`（1億画素）、復号の確保は `image::Limits` で抑える。EMF は対象外。
- **理由:** krilla は BMP・TIFF を読めず、画面には出るのに PDF から抜ける。
- **捨てた案:** BMP だけ自前で復号（TIFF が残り、外から来る画像の解釈を自分で持つことになる）。
- **直す場所:** `crates/ppew-core/src/pdf/mod.rs` の `decode_bitmap`。

## D-172 IronCalc を1クレートだけ写して直す（仮決め（自走）、2026-12-23。D-040・D-086・D-100 を覆す）
- **決めたこと:** `ironcalc_base` 0.9.1 を `vendor/ironcalc_base` に写し、`[patch.crates-io]` で差し替える。直したのは (1) 定義された名前の1文字目に日本語を許す (2) 指定したセルを計算せず渡した値にする（`Model::pinned`）の2つ（`vendor/ironcalc_base/PPEW.md`）。
- **理由:** (1) は AC-008・POC-001 の残りの原因（D-100）。上流の main も直っていない。(2) が無いと、外部参照・Web 関数・未対応の関数を参照する式が、どこかを編集するたびに `#ERROR!` になった。AC-010 の「更新」（`Workbook::refresh_external`、コマンド検索の「外部参照を更新」）も (2) の上に作った。
- **捨てた案:** 名前を ASCII の別名に置き換えて保存で戻す（式の通る所すべてを直すことになり、漏れると利用者のファイルに別名が残る）。
- **残り:** 「外部参照を更新」は元に戻せない。名前の定義の中の外部参照は読み直さない。AC-009 の「依存するセルだけ再計算」は全体の再計算のまま（100 ms 以内は満たす）。
- **覆すとき:** 上流が直したら `vendor/` と `[patch.crates-io]` を消す。

## D-174 PDF のページ画像の控えの上限を 64MB にする（仮決め（自走）、2026-12-23）
- **決めたこと:** `MAX_CACHE_BYTES` を 128MB から 64MB にする。見えているページの本解像度の合計がそれを超える倍率では、見えている分まで広げる（`RenderCache::fit`）。
- **理由:** AC-028（500MB 以下）。M1 の実際の窓で 100ページを順に表示すると 128MB では最大 527〜591MB、64MB では 456〜474MB。窓なしの計測（425MB）では超えが見えなかった。見えている分を広げるのは、上限で追い出し合うと描き直しが止まらなくなるため（128MB でも約280%以上で2ページ並ぶと起こり得た）。
- **捨てた案:** OCR の先読みをやめる（20MB ほどしか減らず、初回の認識が遅くなる）。ファイルの中身を2つ持つのをやめる（36MB ほど減るが pdfcore の公開の形が変わる。次に超えたら行う）。

## D-175 仮決め（自走）普段使いのための操作と印刷（2026-12-23）
- **印刷:** アプリ内の直接印刷は作らない。今の状態（未保存を含む）を利用者だけが読める一時フォルダに PDF で書き出し、Mac は Preview で開いて、そちらの ⌘P で刷る。理由: 依存を足さず、既存の PDF 書き出しがそのまま使える。捨てた案: OS の印刷 API を直接呼ぶ。残り: 一時 PDF は OS の掃除まで残る。
- **Slides の新規:** 白紙・タイトル スライド・タイトルと本文のレイアウトを持たせる。最初の1枚は白紙のまま。足すスライドは、今のスライドに枠が無ければ「タイトルと本文」。
- **Slides の枠:** 「図形を文字に合わせる」指定の枠だけ、文字が増えたら下へ伸ばす。縮めない。
- **Slides の発表:** F5 と ⌘Enter（Ctrl+Enter）が最初から、Shift を足すと今のスライドから。
- **空の段落:** Slides は箇条書きの記号を描かない（番号も進めない。PowerPoint の実機では未確認）。

## D-176 入力の反映の 16ms は処理時間で測る（2026-12-23、るりあ）
- **決定:** Slides AC-029・Sheets AC-032・Writer AC-029・PDF AC-030 の「入力から画面反映まで16ms以内」は、画面の更新待ちを除いた処理時間の95パーセンタイルで合否を決める（るりあがカードで「処理時間で16ms以内にする」を選んだ）。
- **処理時間:** アプリが打鍵・ドラッグを受け取ってから、そのコマを提出し終わるまで（ハンドラ＋組み直し＋描画＋提出）。前の処理で主スレッドがふさがって待った時間は含める。
- **理由:** 60Hz の画面では更新待ちだけで95%が約16ms になり、空の文書でも送信→present の95%が 20ms だった（PROGRESS 2026-12-23 の基準値）。アプリの直しでは縮まない。
- **変えないもの:** スクロール・ズームの基準（Sheets AC-003、PDF AC-003）。
- **Writer の「後ろのページは後から割る」（SPEC AC-029 の2文目）:** 基準には不要と分かったので今は作らない（ページ割りは40ページで約0.06ms）。SPEC の条件としては残し、**未実装**として扱う。

## D-177 右クリックで使う編集操作を足す（仮決め（自走）、2026-12-23）
- **決定:** `ppew_core::edit::Op::MoveShape`（重ね順）、`ppew_wml` の `Editor::unlink`・`Editor::delete_image` と `Run::link`・`Run::image`、`ppew_sml::Edit::DuplicateSheet` を公開 API に足す。
- **理由:** るりあの「実用レベル」の依頼。右クリックで普段使う操作に、元の編集操作が無かった。
- **捨てた案:** 画像を消すときに部品と rels も消す（参照の数え違いでファイルが壊れる恐れがあるので残す）。写せない物があるシートの複製を全部断る（値と書式だけ欲しい場面が多いので、知らせて複製する）。

## D-178 Sheets: 保存できなくなる操作の断り方と「保存されていません」の帯（仮決め（自走）、2026-12-23）
- 判定は `ppew-sml` の `save_gate.rs`（`Workbook::apply`）の1か所。元の .xlsx に書き戻す本は、危ない操作だけ当てたあと試しに保存し、保存できなければ戻して理由を返す。元の無い .xlsx は `new_refusal`。
- 捨てた案: 断る条件を画面側に写す（XML の中身に依存する条件が多く、ずれる）。全操作で試しに保存する（入力のたびに重い）。
- すり抜けと、ディスク・権限などの失敗は、閉じられない帯で出し続ける。CSV に残らない変更は、閉じる・終了・開き直しの前に聞く。

## D-179 Sheets: 行・列の挿入削除とシートの操作を混ぜて保存する（仮決め（自走）、2026-12-23）
- **決定:** シートの操作は参照の「シート名」だけ、挿入削除は「番地」だけを変えるので、順を入れ替えても結果は同じ。挿入削除の記録はシートの操作のたびに今の番号へ付け直し、保存のときに「開いた時のシート」へ直して、元のシート名のまま元の XML に全部当て、そのあとで改名・削除（`#REF!`）を当てる。足した・複製したシートは元の XML が無いので、今のモデルから書く。
- **安全網:** D-178 の試しの保存は残す。シートか番地が動いた保存は、書いた結果を読み直してシート名が合うことまで確かめてから渡す。
- **一緒に直した不具合:** 挿入削除のあと一部の普通の式が動的配列に変わり、古い値のまま保存された。改名・削除とほかのシートへの挿入削除に、条件付き書式・入力規則の式が付いていかなかった。
- **捨てた案:** 操作を1つずつ当てた中間のファイルを作る（自動保存のたびに操作の数だけ書き直しになる）。記録をシートの ID で持つ（ほかの控えはすべて番号を付け直す作りで、二重の方式になる）。混在を断り続ける。
## D-180 Sheets: 新しい表のグラフ・ピボット・入力規則・フィルターを保存する（仮決め（自走）、2026-12-23）
- **決定:** `save_xlsx_new` は、IronCalc が書き出した .xlsx を開き直し、IronCalc が書かない中身（グラフ・ピボット・入力規則・フィルター）を「後から足したもの」として移して、往復保存（`save_xlsx_preserving`）に渡す。無ければ今までどおり書き出しだけ。
- **理由:** 部品の書き手を往復保存の1つだけにできる。足りない中身を黙って落とさない。
- **門（D-178）:** 新しい表も、中身があるときは危ない操作のあとで試しに保存する。断りを残すのは、ピボットのある表の行・列の挿入削除、印刷設定、外部参照・Web 関数。
- **グラフ:** 参照・データ範囲・置き場所を、画面の上でも行・列の挿入削除とシートの並べ替えに付いていかせる（前は開き直すまで古い範囲のままで、新しい表では間違った範囲を保存することになる）。
- **捨てた案:** IronCalc の書き出しに部品を足す（写しへの手入れが増え、書き手が二重になる）。最初の保存のあとに自動で開き直す（元に戻すの履歴が消える）。
## D-181 Windows 11 対応の入れ方（2026-12-23、るりあの依頼）
- ビルド済みのアプリは配らない。るりあの Windows で `scripts/windows/install.cmd` をダブルクリックし、release でビルドして `%LOCALAPPDATA%\Programs\PPEW` に入れる（管理者の権限は使わない。`.reg` のパスは入れる時に差し替える）。手順は `docs/WINDOWS.md`。
- 速さは未計測（るりあ 2026-12-23「Mac で行けたんやから Windows でも速い」）。
- 仮決め（自走）: CI の `windows` は PR では回さず必須にもしない（check.sh で約18分、release ビルドでさらに約18分）。main に入った後に check.sh、手動実行で入れる道具と起動まで確かめる。
- 仮決め（自走）: 入れる道具は PowerShell（Windows に最初からあるもの。Rust や Python で書くと、入れる前の準備が増える）。

## D-182 Sheets: 印刷設定の画面・ピボットのある本の行列の挿入削除・シート複製のグラフとコメント（2026-12-24）
- 印刷設定は右の欄（用紙・向き・拡大縮小・印刷範囲）。書き戻すのは変えた側だけ。余白・ヘッダー/フッター・改ページの編集は AC-026 の範囲外なので入れない。
- ピボットのある本の行・列の挿入削除は、表と元の範囲を壊さない場合だけ通し、ほかは始める前に断る。
- シートの複製は drawing ごと写し（画像の実体は共有）、グラフの参照先は写しのシートに直す。
- 同じ日の速さ・メモリの最適化は、るりあの指示（12/24 22:37）で止めた。


## D-183 署名の後の追記は「追記あり、内容は未判定」にする（2026-12-24、るりあの依頼）

## D-184 聞けない終了で消える編集は別のファイルに退避する（仮決め（自走）、2026-12-24）
- Dock の「終了」・ログアウトで、保存先の無い新しい文書や書けなかった編集は、控えフォルダの隣の `recovered/<名前>（回復 <時刻>）.<拡張子>` に書き、「最近使ったファイル」に足す。元のファイルは変えない。退避は自動では消さない。
- Slides の .ppt は書き戻す部品が無いので退避できない（開いただけでは編集を保存できない形式）。
- **捨てた案:** 次の起動で問いを出して戻す（画面と状態が増える。一覧に出れば開ける）。
## D-185 注釈のまとめの .docx は ppew-wml で作る（仮決め（自走）、2026-12-24）
- **決定:** `ppew-pdf` が `ppew-wml`（workspace の path 依存）の `Document` と `save::save_new` で .docx を書く。色の意味（大事・注意・する事）はアプリの設定フォルダの `colors.txt` に置き、PDF には書かない。
- **理由:** 新しい .docx を書く道が既にある。同じ物を2つ作らない。
- **捨てた案:** `ppew-pdf` で zip と XML を直に書く（保存の決まりが2か所になる）。色の意味を PDF に書く（元の PDF を変えない、という UX-14 の条件に反する）。

## D-186 署名の検証を他のソフトの署名に合わせる（仮決め（自走）、2026-12-25）
- 決めたこと: ダイジェストは SHA-1・256・384・512、鍵は RSA（PKCS#1 v1.5・PSS、8192 ビットまで）と ECDSA（P-256・P-384）。文書タイムスタンプ（ETSI.RFC3161）、adbe.pkcs7.sha1、BER の CMS、署名属性なし、SKI で指す署名者、BMPString などの署名者名を読む。SHA-1 は「有効」にしない。後ろの署名までの追記がある信頼していない署名は「追記あり、内容は未判定」（D-135 の「確認できない」を置き換え）。依存に p384・sha1 を足した。
- 理由: 公開の実物 PDF で、正しい署名の多くが「署名後に変更あり」「確認できない」になった。長期検証つきの文書はタイムスタンプが必ず改ざん扱いだった。
- 捨てた案: Ed25519・Ed448・DSA・SHA-3（実物で少なく、依存が増える）。追記ありでも有効にする（自分の鍵の署名で改ざんを隠せる）。

## D-187 開けない PDF を減らす（仮決め（自走）、2026-12-25）
- 決めたこと: 展開率の検査を始める大きさを 8 MiB から 32 MiB へ。中身の無いページの節（/Kids []）の繰り返しは循環と見なさない。
- 理由: 白紙に近いスキャンは 1000 倍を超えて縮み、実在の PDF にこの形のページの木があった。累計とストリームの上限は変えない。
- 捨てた案: 倍率の検査をやめる。

## D-188 同じページを2回指す PDF と SHA-1 の署名（仮決め（自走）、2026-12-25）
- 決めたこと: 表示用の写しにだけページの複製を追記して、2回とも表示する（元のバイト列は変えない）。SHA-1 を使う合った署名は `ValidWeak`（注意: 古い方式の署名（偽造の恐れ））で出し、「有効」とは言わない。
- 理由: hayro は同じ参照のページを1回しか持たず、ページが欠けて以降の番号が保存側とずれた。SHA-1 は衝突が作れる。
- 残り: 利用者パスワードが空の暗号化 PDF は写しを作らない。ページの整理（並べ替え・削除）はこの形の文書を今までどおり断る。

## D-189 資料を横に置いて書く（UX-12a、仮決め（自走）、2026-12-24）
- **決定:** Writer の左に .xlsx を読むだけで置く。読み込みは `ppew_sml::open_table`（上限・計算用スタックは Sheets と同じ、D-083。依存は UX-03 で追加済みの `ppew-sml`）で、表示どおりの文字だけを取り出して本は捨てる。セルを押すと本文のキャレットにただの文字として入れる。どのファイルのどのセルかはアプリの設定フォルダの `sources.txt`（新しい順に最大500件）に残し、.docx と元の表には書かない。.pptx・.pdf は UX-12b。
- **理由:** 出どころは自分の控えで、文書を渡す相手に手元の場所を見せない。表が文書と別のフォルダでも、保存前の文書でも使える。
- **捨てた案:** UX-03 のつながりにする（保存済みの .docx と同じフォルダの表が要り、押しただけで文書に部品が増える。つなぎたい時は Sheets の「つなげる形でコピー」がある）。
## D-190 PDF の出す前の点検で見る物（仮決め（自走）、2026-12-24）
- **決定:** 残っている注釈・メモ、添付ファイル、作成者の名前（/Info の /Author、圧縮していない XMP の dc:creator）の3つ。知らせて、その場所へ移るだけで、PDF は変えない。
- **理由:** UX-02 は PDF で見る物が未決。渡すと困る物で、誤検出が起きにくいものに絞る。
- **捨てた案:** 空のフォーム欄（空が正しい欄が多い）。その場で消す操作（作成者名を消すには書き直し保存が要り、署名に影響する）。

## D-191 出す前の点検の Slides・Sheets で見る物（仮決め（自走）、2026-12-24）
- **決定:** Slides は空いたままの枠（日付・フッター・番号の枠は除く）・枠から縦にはみ出した文字・返事も解決もしていないコメント・残った発表者ノート。Sheets はエラー値のセル・中身のある非表示の行と列・非表示のシート・コメント。一覧を出して移るだけで、元は変えない（まとめて直す操作も無し）。開くのはコマンド検索（Sheets は「データ」のメニューからも）。PDF の書き出しの前に勝手には開かない。
- Sheets の調べる所は `ppew-sml` の `preflight.rs`（コメントは IronCalc のモデルにある物を読む。公開するのは `Workbook::preflight` と `PreflightFinding`）。Slides は `ppew-slides` の `preflight.rs`。共有の型は変えない。
- **捨てた案:** 作成者名・書体も見る（Slides の書体は開いた時の知らせが既にある。作成者名は移る先が無い）。4アプリ共通の型を `ppew-ui` に作る（移る先がアプリごとに違う）。

## D-192 共通部分の最適化とリリース版のビルド設定（仮決め（自走）、2026-12-25）
- `[profile.release]` は lto = "thin"・codegen-units = 1・strip = "symbols"。Linux で Slides 90.6→68.7MB、Sheets 92.0→69.8MB、Writer 123.3→97.3MB、PDF 90.9→59.4MB。開く速さは Writer が約2割、Sheets が約6%速く、Slides の bench-open は約3ms（約15%）遅い。release のビルドは約26分。panic は既定（unwind）のまま、落ちた場所の表示（ファイル:行）は残る。
- 端末フォントの列挙はプロセスで1回だけにする。起動した後に入れたフォントは、再起動するまで使えない。
- 捨てた案: fat LTO（ビルドがさらに長い。未計測）。フォントを写さず共有の型で渡す（ppew-core の公開 API が変わる）。

## D-195 写真は画面に出るピクセル数に合わせて縮小して持つ（2026-12-25、るりあの指示）
- 描画（`ppew-ui` の `canvas/thumb.rs`）で、長辺 320・640・1280…の段のうち画面の大きさ以上の段に縮小する。元が段の1.25倍以下なら元を使う。保存と PDF 書き出しは元のまま。
- 320 の段（一覧）は JPEG（透明があれば PNG）で持ち、見えている間だけ広げる。Slides は開いている1枚が変わったら、ほかの写真の大きい分を捨てる。発表は元の画像のまま。
- 作り直しは段が変わった時だけ（裏で1回。その間は今ある写しを伸び縮み）。捨てた案: 窓の大きさの変化を聞いてタイマーで作り直す（段があれば要らない）。画素を半分にする形式で持つ（差が小さく画質が落ちる）。

## D-193 依存するセルだけを再計算する（仮決め（自走）、2026-12-25。AC-009。D-172 の写しに足す）
- **決めたこと:** セルの入力とその元に戻す・やり直すは、変えたセルに依存する式だけを計算する（`Model::evaluate_changed`）。参照先は前回読んだセルではなく式の形から取る（どの分岐でも漏れない）。INDIRECT・OFFSET・乱数・日時・SUBTOTAL・`A1:INDEX(..)`・範囲の大きさが違う SUMIF 系などは毎回計算する。複数のセルに広がる式がある本と、対象が式の半分を超えるときは、全部を計算する。行・列・シートの操作、貼り付け、並べ替えなどは今までどおり全部。
- **理由:** AC-009。依存の関係を覚えておかず入力のたびに式の形を読むので、作り直し忘れが起きない（3万式で set_input 全体が約14ms）。
- **捨てた案:** 読んだセルを記録して逆引きを持つ（全列の参照は使っている範囲より先を読まないので漏れる。操作のたびの作り直しも要る）。
- **覆すとき:** `crates/ppew-sml/src/edit.rs` の `recalculate_slots` を `recalculate` に戻す。

## D-194 定番フォントを圧縮して同梱し、フォントは写さずに渡す（2026-12-25、るりあ）
- 決定: BIZ UDPゴシック（2）・Zen丸ゴシック（2）・Carlito（4）・Caladea（4）を `assets/fonts/extra.zip` で同梱する（すべて OFL）。初めて使う時にキャッシュ（Mac は `~/Library/Caches/ppew/fonts-v1`、4アプリで共有）へ展開し、メモリマップで読む。zip なのは、るりあの案で 20.0MB が 11.7MB になるため（展開はいちばん大きい書体で約 30ms）。依存は増やさない（zip は使用中）。
- 決定: `DisplayList` のフォントは `Arc<[u8]>` でなく parley の `Blob`（公開 API の変更）。端末のフォントをヒープに写さない。
- 捨てた案: 全部をそのまま埋め込む（アプリが約 8MB 大きい）。既にある Noto 2書体の圧縮（起動してすぐ使うので今回は対象外）。

## D-196 保存の圧縮は強さ 4、同じ中身の控えは増やさない（仮決め（自走）、2026-12-25）
- 保存で書き直す部品の deflate は強さ 4（前は既定の 6）。クラウドの Linux release・zlib-rs: 9.7MB のシートの XML で 98→49ms・大きさ 1.457→1.473MB、0.8MB の本文の XML で 18→6ms・0.115→0.128MB。
- 控えは、直前の控えと中身が同じなら新しい方に置き換える（開くだけで10個が同じ中身で埋まり、前の版が押し出されるのを防ぐ）。
- **見送り: 控えの丸ごと圧縮。** zstd は写真の多い .pptx（46MB）で 0〜0.2%、.docx で約1% しか縮まない。.xlsx は10〜25% 縮むが、Mac の控えは clonefile で一瞬なので、圧縮すると遅くなる。
- 版どうしで写真を共有する専用の形式は D-197。

## D-197 古い控えは塊に分けて、同じ部分を1つだけ持つ（2026-12-25 るりあ「作る」）
- 一番新しい控えは今までどおりの写し（手を付けない元のファイル。最後の保険）。それより古い 1 MiB 以上の控えは、中身で区切った塊（平均 約320 KiB）に分けて `backups/chunks/<SHA-256>` に置き、控えのファイルは塊の一覧にする。版の画面で読む前に元のバイト列へ戻す。塊と全体の SHA-256 が合わなければ「読めません」にして一覧は残す。前の形の控えはそのまま開け、次に控えを取るときに小さくなる。
- 塊は、どの控えも使わなくなり、1時間より古いものだけ消す。一覧が1つでも読めなければ何も消さない。
- 実測（クラウドの Linux release、写真の多い 46MB の .pptx を10版）: 約460MB → 約94MB。控え1回 約0.12秒（裏）、戻す 約0.08秒。
- 依存: ppew-ui に sha2（workspace にあるもの）。
- 分かっている制限: 古い控えは Finder から直接は開けない。元のファイルを移す・名前を変えると、版の画面に出なくなるのは今までと同じだが、古い控えを手で拾うこともできなくなる。
- 捨てた案: 全部を塊にする（約46MB になるが、塊が1つ壊れると全部の版に響く）。zip の項目ごとに分ける（PDF に効かず、zip の解釈が要る）。

## D-198 Writer の自動保存は裏で作り、読み直して確かめてから差し替える（2026-12-25、るりあの指示。D-194 は別の作業で使用中）
- **決めたこと:** 自動保存の .docx は文書の写し（元に戻す履歴を除く）を裏のスレッドに渡して作る。作った .docx を読み直し、文章とランの書式をハッシュで比べ、書いた一時ファイルも読み直して比べる。合わなければ読み置きを使わずに作り直し、それでも合わなければ元のファイルを残して知らせる（⌘S も同じ）。打つたびの「保存できるか」の確認は、段落1つの中の変更ならそのブロックだけ組み立てる。
- **比べないもの:** 保存で表し方が変わる所（ランの分け方、空の段落、未対応の要素、XML に書けない制御文字、脚注の前の空白、参照の無い脚注）。タブ位置は比べる（前は新しい段落の `w:tabs` を書いていなかったので、この時に直した）。
- **捨てた案:** 打つ間の差分を別ファイルに書きためる（裏の自動保存で固まりを避けられるので作らない）。段落ごとの保存済みの部品を覚えておく（変えていない段落は今も元のバイト列を写すだけで、裏で走るので効き目が小さい）。
- **覆すとき:** `crates/ppew-writer/src/autosave.rs` の `autosave` を `save` の呼び出しに戻す。
- **2部持ち（同日）:** `Paragraph::runs` を共有の型 `Runs`（`Arc`、書き換える時だけ写す）にした。開いた時の本文と今の本文は、変えていない段落のランを1つだけ持つ。捨てた案: 開いた時の本文を「変えた段落の元」だけにする（保存の全部が `original` を番号で引くので直す所が数百か所になる）。
## D-199 注釈の追記保存は1版にまとめる（2026-12-25、るりあが「2つとも直す」を選択）
- **決めたこと:** `save_changes` は文書を追記用と読み取り用に1回ずつ開き、削除・変更・新規をすべて1つの版に書く。あわせて `object_values` がストリームの本体を飛ばすようにした。
- **理由:** 36MB の PDF で注釈20件の保存に約12秒かかった。9割は、本体まで数える下見を注釈ごとに繰り返していたため。
- **捨てた案:** 前の自動保存の続きから追記する（開いた内容に全件を足す今の作りを変える必要がある）。
- **覆すとき:** `crates/ppew-pdfcore/src/save/mod.rs` の `changes` で1件ごとに `write_increment` する。
## D-200 Sheets の日付・時刻の入力は自前で値にする（2026-12-25）
- **決めたこと:** IronCalc が読まない `12/2`・`12月2日`・`2026年12月2日`・`9:30` を、Excel と同じくシリアル値と表示形式にする（`ppew-sml` の `date_or_time`）。今年の判定に `chrono`（ppew-wml と同じ指定）を ppew-sml にも足した。
- **理由:** 文字のまま入ると、日付の並べ替えや勤務時間の引き算ができない。
- **捨てた案:** vendor の ironcalc_base を直す（差分を増やさない）。`1-2` も日付にする（品番や番地が化ける）。

## D-201 Slides の表示のための資料モデルの追加（2026-12-25、自走の仮決め）
- **決めたこと:** `Geometry.arrows`（線の端の矢印）、`Table.style`（中間スタイル2の色。描くときだけ使い、セルには書かない）、`Chart.data_labels`・`legend_bottom`・`text_pt` を足した。PowerPoint のグラフは文字の指定が無ければ 18pt、凡例の位置が無ければ右。
- **理由:** python-pptx や PowerPoint で作った資料で、矢印・表の色・数値ラベルが出ず、グラフの文字が小さかった。
- **捨てた案:** 表の様式を読み込み時にセルの塗りへ焼き込む（見出し行の切り替えが反映できず、保存で書き出される）。
- **覆すとき:** 中間スタイル2以外の表の様式を足すなら `medium_style_2_accent` の代わりに様式の定義表を作る。

## D-202 Slides の新しい資料は保存先を後で聞く（2026-12-25、るりあの指示）
- **決めたこと:** 「新しい資料」は `PPEWSlides/drafts` に控えを書いて開き、自動保存は控えに書く。⌘S で保存先を聞き、書けたら控えを消す。閉じる時は聞き、何も足していなければ黙って消す。落ちた後は起動画面の「保存していない資料」から戻す。控えの持ち主の印（.lock）は Writer と共通の `ppew_ui::drafts` に移した。
- **理由:** 試しに作るたびに保存先を決めるのは手間。Writer と同じ形にそろえる。
- **捨てた案:** 保存先が無いまま資料を持つ（自動保存・見張り・写真の扱いをすべて場合分けすることになる）。

## D-203 Slides の線と図形のつなぎ方（2026-12-25、自走の仮決め）
- **決めたこと:** 「直線」「矢印」は `p:cxnSp`（straightConnector1）で足す。選ぶと両端のつまみが出て、端を図形の接続点の近くへ落とすとつながる（`a:stCxn`・`a:endCxn`）。つないだ図形を動かす・大きさを変えると端が付いていき、線だけを動かすと外れる。`Geometry` に `connect` を足した。
- **理由:** PowerPoint と同じ操作と保存の形にする。
- **捨てた案:** 2つの図形を選んで「つなぐ」命令を足す（端を引けないと向きや長さも直せない）。
- **範囲（同日に広げた）:** 「カギ線矢印」「曲線矢印」も足し、つないだ点の向きで曲がり方（bentConnector2・3、curvedConnector2・3）を選ぶ。グループの中の図形にもつながり、付いていく。接続点は形の定義（apache/poi の presetShapeDefinitions.xml の `cxnLst`）に合わせ、定義を持たない形は上下左右の4点。
- **残る差:** グループの中の線は追従しない（グループごと動く）。同じ向きの点どうし（右と右など）でも PowerPoint のように外へ回り込まず、図形に重なることがある。

## D-204 Sheets の写真はグラフと同じ並び・同じ操作にする（2026-12-25、自走の仮決め）

- 写真は `ChartContent::Picture` として持ち、選択・移動・大きさ・削除・元に戻すはグラフの仕組みに乗せる。描画は画像1つの `DisplayList`（画面の縮小と PDF が共用できる）。
- 新しい写真は `oneCellAnchor`（セルと一緒に動くが伸び縮みしない）。挿入時は 480×360px まで縮める。
- 捨てた案: 写真専用のモデルと画面の操作（同じ操作の二重実装になる）。

## D-205 Sheets の「円」「△」の入力と、印刷の見出し行（2026-12-25、自走の仮決め）

- `1200円`・`△500`・`▲500` は数値にし、打った形に見える表示形式を付ける。CSV へは見た目のまま書き戻す（数だけにすると単位や印が消えるため）。
- 印刷の見出し行（`_xlnm.Print_Titles` の行の指定）は読んで PDF と印刷に出すだけで、アプリからは設定しない。列の見出しは対象外。
- 結合した大きい表題の行の高さは変えない（Excel も結合したセルに合わせて行を広げない、という今の決まりのまま）。

## D-206 ファイルを書く・消す処理は ppew-core の fsio に集め、直接の呼び出しを clippy で弾く（2026-12-26、自走の仮決め）

- `crates/ppew-core/src/fsio.rs`（std だけ）に、置き換え・書き出し・新規作成・削除をまとめた。ルートの `clippy.toml` の `disallowed_methods` が、ほかの場所の `std::fs` の書き込み・改名・削除を弾く（テストは crate の根の `cfg_attr` で許可）。
- 共有の公開 API を足した・変えた: `fsio`、`Existing`（控え済み・開いた本体・アプリ自身のファイル）。`write_unless_changed`・`export_pdf` 系・`save_presentation` 系・`save_unchanged`・`save_with_changes` は `Existing` が必須の引数。
- `Existing` は呼び手の宣言で、控えが本当にあるかは確かめない。控えの実体は今も `keep_before_overwrite` などの呼び手側。
- 捨てた案: 控えの仕組みごと core に移して置き換え関数に取らせる（控えの塊化が sha2 などを要し、移す量が大きい）／各アプリで直接の書き込みを残して許可の印を付ける（増えても気付けない）。
- 一時ファイル名はすべて「元の名前を150バイトに切ったもの＋乱数」。控え・下書き・退避などアプリ自身のファイルは Unix で 0600 になる。利用者が選んだ先への PDF 書き出しの権限とリンクの扱いは前のまま。

## D-207 Sheets の「正確に見せる」は表示だけ分数で計算し直す（2026-12-26、るりあの依頼と仮決め）

- 本ごとの設定を `docProps/custom.xml` の `PPEW.Precision`（`excel`／`exact-view`）に持つ。計算エンジンと保存する値・式は変えない（`crates/ppew-sml/src/exact.rs`）。分数は i128 の自作で、依存は足さない。
- 丸めの「！」は「正確に見せる」の時だけ出す（仮決め。「Excelと同じ」の画面は今までと変えない）。直すのは値の直書きではなく式（丸めの中身を `ROUND(x, n)` で包み、真の値になると確かめた時だけ）。
- 捨てた案: 全体を分数や10進数で計算する（IronCalc の大改造）／値を書き込んで直す（Excel で再計算すると戻る）。
- 画面は見えているセルだけ分数で計算する（PDF は全部）。列を点に合わせて広げるのは数式 2000 セル以下のシートだけ。無関係なセルの覚え直しと、約分をまとめるのは後回し（1万行で直した時の増えは約 0.05 秒）。
- 後回し: √をそのまま持つ、手で数値を直す、メモを残す、全部正確、10進数の計算。

## D-208 Windows の手動実行で、配る zip から入れて開く・打つ・保存・開き直しを確かめる（2026-12-27、自走の仮決め）
- 決定: `scripts/windows/smoke.ps1` を CI の手動実行だけで回し、画面の写真（見本ファイルだけ）を成果物に3日残す。Slides と PDF は開くまで。
- 捨てた案: キー操作を CI に入れず実機だけで見る（実機でしか分からない所が増える）。

## D-209 mutants の定期実行は1日1回、件数に合わせて分ける（2026-12-27、るりあ）

- 決めたこと: `mutants.yml` の定期実行を2時間ごとから1日1回（日本時間の午前3時）にする。分ける数は固定の4ではなく `cargo mutants --list` の件数から決め（1分割が約3時間、同時は10まで）、テストの各プロセスのメモリを 8GiB に制限する。検査する範囲と合否の扱いは D-151 のまま。
- 原因: (1) 起点が「前回成功した定期実行」なのに12/22から一度も成功せず、範囲がほぼ全コードまで増えた。(2) sml・pdfcore・wml の分割が6時間の上限を超えた。(3) wml の分割はランナーが応答を失って落ちた（変異でメモリを食い尽くしたと推定）。
- 捨てた案: 変えた行だけ検査する（`--in-diff`。軽いが、見る範囲が減る）／失敗しても起点を進める（抜けを隠す）。
- 覆すとき: `.github/workflows/mutants.yml`、CLAUDE.md 4章。
- 追記（2026-12-29）: 全体の回で pdfcore の2分担が6時間を超え、wml の1分担がまた応答を失った。pdfcore は1分割150件にする。メモリの上限は 8GiB の ulimit から、テストの実行だけに掛ける 4GiB（runner の prlimit）にする（3GiB は pdfcore の結合の上限のテストが落ちた）。
- 追記（2027-01-02）: 全体の回で156分担のうち sml の1分担だけが6時間を超えた（exact.rs の生き残る変異が固まり、1件約6分半）。sml は1分割50件にする。

## D-210 控えの2か所目、最後の1つは残す、開けるかの確認（2026-12-27、るりあの承認と仮決め）

- 30日を過ぎても、同じファイルの一番新しい控えは消さない。
- 利用者が選んだフォルダの `PPEW控え/` に、保存のたびに最新の写し `<名前> [印].<拡張子>`（アプリなしで開ける）を置き、控えを作るたびに `versions/` にも置く（同じファイルは最新10個。2か所目は日数で消さない）。設定は4アプリ共通の `PPEW/mirror.txt`。選んだフォルダが無ければ作らずに知らせる。
- 書くのは裏のスレッド。本体の保存は止めない。終了の時は最大5秒待つ。書けなかった分は次の保存で書き直す（閉じると忘れる）。
- 控えは1日に1回まで起動時に裏で開いてみる（zip の形式は全部の部品と CRC、PDF は構造の解釈、塊に分けた控えは SHA-256）。壊れた控えは1回だけ知らせる。
- 公開 API を足した: `ppew_core::fsio::on_saved`（利用者のファイルを置き換えた後の通知）。
- 捨てた案: 最新の写しを置かず控えだけ写す（開いた後の編集がパソコンの中にしか無い）／保存のたびに版を足す（自動保存で10個がすぐ埋まり、古い版が消える）。
- 2か所目を選んだ直後には、今ある控えはまとめて写さない（次に開く・保存する時から）。下書きと退避は写さない。

## D-211 Sheets の表は、クリップボードの添え書きで見た目ごと渡す（2026-12-27、自走の仮決め）

- ⌘C は今まで通りタブ区切りの文字を書き、添え書き（metadata）に `ppew_core::clip_table::ClipTable`（列幅・行高・太字・斜体・下線・大きさ・文字色・塗り・揃え・罫線・結合）を付ける。Slides と Writer の ⌘V は、添え書きがあれば表として貼る。
- 上限は 200行・63列・2,000マス。超える範囲は文字だけ。隠れた行・列は表に入れない。
- Writer の罫線は表全体で1種類（どこかに罫線があれば既定の線、無ければ線なし）。セルごとの罫線は Slides だけ。
- Slides では、スライドの幅か高さの 9 割まで拡大して貼る（4倍まで。文字も同じ倍率）。Sheets の大きさのままだと発表に使えないため（2026-12-27 るりあ）。
- PDF への貼り付けとグラフは作っていない（るりあが要るかを見て決める）。
- 捨てた案: HTML や RTF をクリップボードに載せる（GPUI は文字と添え書きと画像だけ）／画像にして貼る（直せない）。
- 添え書きは Mac と Windows ではアプリをまたいで届く。Linux の X11 では同じアプリの中だけ（対応 OS ではない）。

## D-212 よそのソフトで作った .xlsx は、開く前に直して読む（2026-12-27、自走の仮決め）

- styles.xml やその節（cellStyles など）が無い、`<row>` `<c>` に番地が無いファイルは IronCalc が開けない。開くときと保存の元の両方で、足りない分だけを足した形にする（`crates/ppew-sml/src/repair.rs`）。直す所が無いファイルは変えない。
- IronCalc が読めない式と 3D 参照（`SUM(Sheet1:Sheet3!A1)`）は、未対応の関数と同じく保存された値を見せる。
- `vendor/ironcalc_base` の4つ目の直し: 式を文字に戻すとき、要るかっこを残す（`(50+50)%` が `50+50%` になっていた）。
- 追記（同日）: BOM・要素の接頭辞・`Default` の無い `[Content_Types].xml` も直す。`.xls` は表示形式を取り込む。日本の組み込み番号（14・22・27〜36・50〜58）は日本の Excel の形にする。
- 追記: 当初は見送った ironcalc 本体の vendor（`vendor/ironcalc`）を入れた。"!" を含むシートに式があると保存したブックが開けなくなり、直す所が読み込み側の1か所しかないため。
- 追記: ふりがな（rPh）は値に入れない。時刻は秒に丸めてから分ける。CSV の16桁以上の整数は文字のまま（指数の表示にしない）。
- 捨てた案: シート名の "!" を断る（Excel で使える名前で、よそのファイルが開けないまま）。

## D-213 audit の RUSTSEC-2026-0724（zbus）を無視にする（2026-12-28、仮決め（自走））

- 決めたこと: `.cargo/audit.toml` でこの1件だけを無視する。上げられる zbus 6.4.0 は 6.9.0 に上げた。
- 理由: 残る 5.19.0 は、固定した GPUI の下の accesskit_unix・atspi・ashpd・oo7 が使っていて、直し（6.9.0 以上）に上げられない。Linux 向けのビルドにだけ入り、Mac と Windows の製品には入らない。弱点は、知らないヘッダの付いた1通で D-Bus の接続が切られること（情報の漏れや書き換えは無い）。
- 捨てた案: 落としたままにする（本当の失敗の通知が埋もれる）。
- 外すとき: GPUI の固定コミットを上げるとき、または Linux 版を配る前。同じ番号の無視なので、外すまで zbus のこの警告は出ない。
- **解消（2026-12-30）:** 直しが 5.x にも出た（5.19.2）ので、zbus 5.19.2・6.11.0、zvariant 5.15.2 に上げて無視を外した（`.cargo/audit.toml` は削除）。同じ日に公開された RUSTSEC-2026-0740・0741 もこれで消える。

## D-214 1904年起点の日付は、数を変えずに数⇔暦の変換だけをずらす（2026-12-28、仮決め（自走））
- **決めたこと:** `workbookPr date1904` の .xlsx は、セルの数を 1904/1/1 = 0 のまま持ち、IronCalc の日付の変換の土台（`formatter::dates`）に起点を持たせる。起点はブックの設定（`WorkbookSettings::date1904`）にあり、入力・計算・表示の入口で `Model::date_scope` を取る（スレッドごと。抜けると戻る）。.xls は保存が新しい .xlsx になるので、開くときに日付の数へ 1462 を足して 1900年起点にする。workbookPr を書けない新しい .xlsx の書き出しは、このブックでは断る。
- **理由:** 変換を使う所が100を超え、引数で渡すと写し（vendor）の差分が大きくなる。変換は全部ここを通るので、漏れるのは入口の付け忘れだけで、入口は数か所しかない。
- **捨てた案:** 開くときに数を 1900年起点へ直して保存で戻す（どの数が日付かは表示形式の推測になり、触っていないセルを書き換える危険がある）。全部の関数に起点を引数で渡す。

## D-215 IronCalc の写しに入れた直し3件（2026-12-28、仮決め（自走））

- 決めたこと: (1) OFFSET の高さ・幅が空欄なら参照の大きさを使う (2) 検索の関数は列全体の参照でも使っている範囲までを読む (3) 条件が複数セルの SUMIF は「未対応」として保存値を残す。
- 理由: よその表で、直していない式が保存でエラーになる・開き終わらない不具合が出た。
- 捨てた案: (3) は配列の結果を作る（Excel の値の出し方を確かめていない）。そのマスは入力を変えても再計算されない。
- 詳しくは `vendor/ironcalc_base/PPEW.md`。

## D-216 表を組む部品は共通の ppew-core に置き、文字認識は Mac の認識を活かして補う（るりあの選択、2026-12-28）
- 決めたこと: `ppew_core::table_grid` が、文字の位置と罫線から表（`ClipTable`）を組む。PDF の右クリック「表としてコピー」が最初の使い手で、貼る先は Sheets（タブ区切り）・Slides・Writer（表）。罫線を1本も描いていないページはスキャンとみなし、描いた絵から罫線を拾う。文字認識は OS の認識のまま、小さい字（行の高さの中央値が 25 画素未満）は2倍で読み直し、桁区切りが崩れた数字に黄色の印を付ける。
- 理由（自作見本17枚・591マス、12/28）: Mac の Vision 91.9%、NDLOCR-Lite 84.3%、Tesseract 約60%。下ごしらえは2倍拡大が効き（6pt で 14→39／43）、濃さの調整は効かなかった。Vision の confidence は 0.3・0.5・1.0 の3値で、誤りの半分が 1.0 なので印に使わない。
- 捨てた案: NDLOCR-Lite の同梱（約180MB、モデルに DINOv3 の条件、全体では Vision に劣る。かすれだけは上）。Tesseract。
- 残り: かすれた紙（43マス中10〜19）、縦書き（認識が1行も返さない）、Windows の認識は未計測。文字の層に入れるフォントに無い字を認識が返すと、そのページの層が丸ごと作れない（`NoGlyph`、前からの挙動）。

## D-217 保存で、直していないマスの保存値を守る（2026-12-28、るりあの承認と仮決め）

- 決めたこと: 元の .xlsx へ書き戻す保存では、中身を直したマスと、それに依存する式だけを新しい計算値にし、ほかの式は元の `<v>` と `t` を残す（`crates/ppew-sml/src/untouched.rs`）。書式だけ直した式の値も残す。
- 理由: IronCalc の計算が Excel と違うと（VBA の関数は #NAME? など）、触っていない式の保存値が壊れていた。
- 依存は式の形から調べる（`Model::affected_by`）。形から分からない式（INDIRECT・OFFSET・SUBTOTAL・CELL・スピルのある本など）と、行・列の挿入、シートの追加・改名・並べ替えの後は、開いた時の本と今の本を全部計算し、値が同じ式だけ残す。
- いつも新しい値にするもの: 日時・乱数・LAMBDA とそれを読む式。これらがある本では、形から分からない式も。シートを消した後は本全体。行・列を消した後は、消す前に「消すマスを読んでいた式」を覚えて、それとその先だけを新しい値にする（DC-3、2026-12-28）。
- 捨てた案: 計算値の比較だけで決める（IronCalc がいつも同じエラーを返す式は、参照元を直しても古い値が残る）／再計算のたびに変わったマスを覚える（全部の再計算に落ちる場合が多く、元に戻す・行の挿入とも合わせる必要がある）。
- 限界: (1) INDIRECT などの先を直しても IronCalc の値が前後で同じ（同じエラーなど）なら、古い保存値が残る (2) 計算できない関数や名前の定義（VBA の関数の中、`=OFFSET(…)` の名前）が、引数のほかに読むマスを直しても残る (3) 依存する式の新しい値は、画面と同じ IronCalc の値なので、読む先が IronCalc の誤った値なら引き継ぐ (4) 守った式は、画面の値とファイルの値が違うことがある (5) 配列の式とこぼれたマスの保存値は、前から書き直していない (6) .xls・.csv から新しい .xlsx を作る保存は対象外。

## D-218 総点検の23件の直し方（2026-12-29、るりあの選択）

- 決めたこと: 書けないファイルの手での保存は断って「別名で保存」を案内する。答えが複数マスに広がる式は入力時に断り、1マスの式は保存できるようにする。シートの削除は中身がある時だけ確かめる。PDF の注釈の入力の Esc は確定。
- 捨てた案: 広がる式の保存に対応する（後の大きな仕事にする）。

## D-219 Sheets の1マスの式の保存と、IronCalc の写しの手直し（2026-12-29、仮決め（自走））

- 決めたこと: `ironcalc` は `t="n"` で値も式も無いマスを空に読む。`ironcalc_base` は SUMPRODUCT・LOOKUP の引数と INDEX の配列の中（IF を除く）に `@` を足さず、1マスを指す名前は1つの値と数える。保存では、配列として計算しないと Excel で答えが変わる式を、1マスの配列数式（CSE）で書く。
- 捨てた案: 動的配列のメタデータ（`cm="1"` と `metadata.xml`）を足す（部品・関係・content types の追加が要る）。

## D-220 総点検の続きで決めたこと（2026-12-29、仮決め（自走））

- IronCalc の写しに `lift.rs` を足し、1つの値を取る関数に範囲を渡した時は1つずつ計算する。`ppew-core` に `layout_slide_clipped` を足し、表の PDF はセルの枠で切る。
- PDF の同じ完全修飾名の欄は1つの欄として扱う（ISO 32000-1 12.7.3.2。記憶による参照で、原文は未照合）。
- 保存結果が 128MB を超える時は、元のファイルに触らず大きさを理由に断る。


## D-220 65件の直しで公開の型・API を足した（仮決め・自走、2026-12-30）

- `ppew-core`: `RunProps` に `strike`・`baseline`、`LoadWarningKind::VerticalText`、`layout::Ink` を色と上下位置を持つ構造体に（210〜212）。`ppew-sml`: `CsvSaveInfo.newline`、`Workbook::has_rules`（347・191）、`Workbook::formula_error`（47）。
- 理由: 画面・PDF・保存が同じ情報を要る。捨てた案: アプリ側だけで持つ（PDF と画面がずれる）。
- 縦書き（211）は横書きのまま知らせる。縦書きの表示は機能追加になるので作らない。

## D-221 残り233件の直し（第1便）で足した公開 API と依存（仮決め・自走、2027-01-03）

- `ppew-core`: `PdfLink`・`PageLinks`・`export_pdf_with_links`（243）、`chart_display_list_with_axis_titles`（198）。`ppew-writer` に workspace 既存の `unicode-segmentation`（228）。`vendor/ironcalc_base` の日付関数は空のセルを 0 とする（195）。
- 理由: 追加だけで既存の呼び出しを変えない。捨てた案: 既存の関数に引数を足す。

## D-222 残り233件の直し（第2便）の公開型・依存・上限（仮決め・自走、2027-01-03）

- `ppew-core`: `model::Picture` に `shown`・`line`（213・324）、`image` の `gif`・`png` 機能。`ppew-pdfcore`: `SignError::NoGlyph`、`FormInfo::too_big`、`ViewAnnotations` の要素1つ。`ppew-ui`: `LineInput` の `max_chars`・`clipped`。
- 読み込みの上限: 付箋の文字 64KiB→1MiB、手書きの線 256→4096（点の総数は据え置き）、文字の総量 64MiB を追加（338）。添付のストリームだけ 64MB→256MB（340、展開の累計は同じ）。理由: 普通のファイルが黙って欠ける。捨てた案: 上限を外す。

# PPEW Slides 実装計画

参照: SPEC.md（最終更新 2026-11-21。第2段階は D-019。M6〜M10 を「MVP のあと」の前に追記）

- 順序: 準備 → PoC（最も不確かな描画・往復保存・グラフ）→ 表示と発表 → 編集 → 保存と仕上げ。
- 大きいタスク（M3-T03 文字編集など）は、着手時にこの計画の中でさらに分割してよい。分割したら対応表も更新する。
- 各マイルストーンの完了時に版を上げる（M0: 0.1.0 → M1: 0.2.0 → M2: 0.3.0 → M3: 0.4.0 → M4: 1.0.0）。`VERSION` と台帳 ruria-versions-registry を一緒に更新する。

---

## M0: 準備
終わったときの状態: 空の GPUI ウィンドウが Mac と Windows で開き、`bash scripts/check.sh` が通る。
確認手順: `cargo run -p ppew-slides` / `bash scripts/check.sh`

### M0-T01: リポジトリと台帳
- 目的（技術的な目的）: 作業の土台を作り、版番号を台帳と一致させる
- 対応: 基盤タスク
- 依存: なし
- 関係するファイル: リポジトリ全体、`VERSION`、`CLAUDE.md`
- やること: agentsTemplate から `ppew-slides` リポジトリを作る。`/adapt` で CLAUDE.md を埋める（下書きは同梱の CLAUDE.md）。version-registry スキルで台帳に 0.1.0 を登録。SPEC.md と PLAN.md を `docs/` に置く。
- 範囲外: コードを書くこと
- 完了の判定: 台帳と `VERSION` が 0.1.0 で一致。CLAUDE.md に `{{` が残っていない。
- 検証コマンド: `grep -c '{{' CLAUDE.md`（0件）

### M0-T02: 公式資料の取り込み
- 目的: GPUI など新しいライブラリで古い API や存在しない API を使わないようにする
- 対応: 基盤タスク
- 依存: M0-T01
- 関係するファイル: `docs/vendor/`、`CLAUDE.md`
- やること: fresh-docs スキルで、固定する GPUI のコミット・parley・krilla・ooxmlsdk・office_oxide の公式資料とサンプルを取り込み、CLAUDE.md から参照する。固定する GPUI のコミットを `docs/DECISIONS.md` に記録（TBD-001）。
- 範囲外: 実装
- 完了の判定: `docs/vendor/` に5ライブラリ分があり、各版がリンクで確かめられる。
- 検証コマンド: `ls docs/vendor/`

### M0-T03: workspace と空のウィンドウ
- 目的: 3つの crate の骨組みと検証の入口を作る
- 対応: 基盤タスク
- 依存: M0-T02
- 関係するファイル: `Cargo.toml`、`crates/*`、`scripts/check.sh`、`.github/workflows/`（任意）
- やること: `ppew-core` / `ppew-ooxml` / `ppew-slides` を作る。`ppew-slides` はダークの空ウィンドウを開くだけ。`check.sh` に fmt・clippy・test を設定。
- 範囲外: ファイルを開くこと
- 完了の判定: Mac と Windows で空ウィンドウが開き、`check.sh` が合格。
- 検証コマンド: `bash scripts/check.sh`

## M1: PoC（描画・往復保存・グラフ）
終わったときの状態: .pptx をダブルクリックで開いて閲覧でき、何も変えずに保存でき、棒グラフの値を1つ変えて保存できる。POC-001〜003 の合否が出ている。
確認手順: 見本10個で POC の手順を実行し、結果を `docs/PROGRESS.md` に記録

### M1-T01: 安全なパッケージ読み込み
- 目的: 人からもらったファイルを安全に読む土台を先に作る
- 対応: AC-023 / AC-024 / AC-025 / AC-028
- 依存: M0-T03
- 関係するファイル: `crates/ppew-core/src/package/`
- やること: zip の展開上限（合計2GB、1部品512MB、展開率100倍、部品数上限）、部品名の正規化とパッケージ外の拒否、DTD と外部実体の無効化、すべて `Result` で返す。危ないファイルの見本と fuzz ターゲットを作る。
- 範囲外: スライドの中身の解釈
- 受け入れ条件: AC-023, AC-024, AC-025, AC-028
- 検証コマンド: `cargo test -p ppew-core package` / `cargo fuzz run open_package -- -max_total_time=300`

### M1-T02: .pptx から資料モデルへ
- 目的: 描画に必要な最小の資料モデルを作る
- 対応: POC-001
- 依存: M1-T01
- 関係するファイル: `crates/ppew-ooxml/src/pml/`、`crates/ppew-core/src/model/`
- やること: スライド・図形（矩形などのプリセット形状）・テキスト・画像・表・グループ・テーマとマスターとレイアウトの継承を、ooxmlsdk で読み資料モデルに変換する。元の XML への対応づけを保持する（往復保存用）。
- 範囲外: グラフ、.ppt、アニメーション
- 受け入れ条件: 見本10個が panic せず資料モデルになる
- 検証コマンド: `PPEW_FIXTURES=~/ppew-fixtures cargo test -p ppew-ooxml load_fixtures`

### M1-T03: 配置の計算と描画命令の一覧
- 目的: 画面と PDF で共通に使う描画の中心を作る
- 対応: POC-001
- 依存: M1-T02
- 関係するファイル: `crates/ppew-core/src/layout/`、`crates/ppew-core/src/display_list/`
- やること: parley で文字を配置（自動調整・行間・箇条書き・縦方向の配置）。図形の形を描画命令（パス・塗り・線・画像・グリフ）に変換。フォントの代わりの仕組み（最後は同梱の Noto Sans JP）。
- 範囲外: 画面への表示
- 受け入れ条件: 描画命令の一覧のスナップショットテストが通る
- 検証コマンド: `cargo test -p ppew-core layout display_list`

### M1-T04: GPUI での表示と開く速さ
- 目的: ダブルクリックから1秒以内に1枚目を出せるか確かめる
- 対応: POC-001 / AC-001 / AC-003
- 依存: M1-T03
- 関係するファイル: `crates/ppew-ui/src/canvas/`、`crates/ppew-slides/src/bin/bench-open.rs`
- やること: 描画命令の一覧を GPUI のキャンバスに描く。1枚目を最優先で描き、残りは後回しで読む。コマンドライン引数とファイルを開く OS イベントで開けるようにする。開く時間の計測ツールを作る。
- 範囲外: 編集、スライド一覧
- 受け入れ条件: AC-001、POC-001 の再現度の基準
- 検証コマンド: `cargo run --release --bin bench-open -- ~/ppew-fixtures/50slides.pptx`

### M1-T05: 何も変えない往復保存
- 目的: PowerPoint で崩れない保存ができるか確かめる
- 対応: POC-002 / AC-011(a)
- 依存: M1-T02
- 関係するファイル: `crates/ppew-ooxml/src/save/`、`tests/roundtrip.rs`
- やること: 触っていない部品とXML要素を読み込み時のまま書き戻す保存。部品と XML 要素を比べるテストを作る。ooxmlsdk で足りなければ TBD-002 の代わりの案を `docs/DECISIONS.md` に記録して進める。
- 範囲外: 編集した内容の保存
- 受け入れ条件: POC-002
- 検証コマンド: `PPEW_FIXTURES=~/ppew-fixtures cargo test --test roundtrip`

### M1-T06: グラフの描画と数値の往復
- 目的: グラフ編集の一番難しい部分（中の Excel データとの同期）を先に確かめる
- 対応: POC-003
- 依存: M1-T03, M1-T05
- 関係するファイル: `crates/ppew-ooxml/src/chart/`、`crates/ppew-core/src/chart/`
- やること: 棒グラフを読んで描く。値を1つ変える関数を作り、グラフの XML のキャッシュ値と中に埋め込まれた Excel の両方を書き換えて保存する。
- 範囲外: 棒以外のグラフ、UI
- 受け入れ条件: POC-003
- 検証コマンド: `cargo test -p ppew-ooxml chart_edit_roundtrip`（PowerPoint での確認は手動）

### M1-T07: PoC の判定
- 目的: 続けるか、方針を変えるかを決める
- 対応: POC-001 / POC-002 / POC-003
- 依存: M1-T04, M1-T05, M1-T06
- やること: 3つの PoC の結果を `docs/PROGRESS.md` に記録。不合格があれば原因と代わりの案をまとめて、るりあに判断を仰ぐ（自分で方針を変えない）。合格なら版を 0.2.0 に上げる。
- 完了の判定: 3つすべてに合否と根拠が書かれている
- 検証コマンド: なし（記録の確認）

## M2: 表示と発表
終わったときの状態: 見本10個を正しく表示・PDF 書き出し・発表でき、.ppt も開ける。Windows でも動く。

### M2-T01: 表示の再現度を上げる
- 対応: AC-003 / AC-019
- 依存: M1-T07
- 関係するファイル: `crates/ppew-core/src/layout/`、`crates/ppew-ooxml/src/pml/`
- やること: M1 で崩れた見本を直す。影・グラデーション・PowerPoint で切り抜かれた画像の切り抜いた形での表示・未対応部品の代わりの画像表示。無いフォントの通知。
- 受け入れ条件: AC-003, AC-019
- 検証コマンド: `cargo test -p ppew-core snapshot` ＋ 手動比較

### M2-T02: PDF 書き出し
- 対応: AC-014
- 依存: M2-T01
- 関係するファイル: `crates/ppew-core/src/pdf/`
- やること: 描画命令の一覧を krilla で PDF にする。フォントは部分埋め込み、文字は検索・コピーできる形で。
- 受け入れ条件: AC-014
- 検証コマンド: `cargo test -p ppew-core pdf` ＋ 手動比較

### M2-T03: 編集画面の骨組み
- 対応: AC-031
- 依存: M1-T04
- 関係するファイル: `crates/ppew-slides/src/ui/`
- やること: レイアウト A（道具バー・スライド一覧・中央・右パネルの枠）、ダークテーマ、幅1280未満で右パネルを畳む、起動画面と最近のファイル。
- 受け入れ条件: AC-031
- 検証コマンド: `cargo test -p ppew-slides ui_layout` ＋ 手動確認

### M2-T04: スライドショー
- 対応: AC-015 / AC-016
- 依存: M2-T01
- 関係するファイル: `crates/ppew-slides/src/slideshow/`、`crates/ppew-ooxml/src/pml/timing/`
- やること: 全画面表示、クリックで進む・戻る、画面切り替え（フェード・プッシュ・ワイプ）と登場アニメーション（フェード・スライドイン・ズーム）の再生、それ以外は表示のみ、動画は最初の1コマ。
- 受け入れ条件: AC-015, AC-016
- 検証コマンド: `cargo test -p ppew-ooxml timing_order` ＋ 手動確認

### M2-T05: .ppt を開く
- 対応: AC-004
- 依存: M1-T02
- 関係するファイル: `crates/ppew-ooxml/src/ppt/`
- やること: office_oxide で .ppt を読み資料モデルへ変換。保存時は .pptx で別名保存を求める。
- 受け入れ条件: AC-004
- 検証コマンド: `PPEW_FIXTURES=~/ppew-fixtures cargo test -p ppew-ooxml ppt_open`

### M2-T06: Windows 対応と速さ
- 対応: AC-002
- 依存: M2-T03
- やること: Windows でビルド・表示・PDF を確認し、開く速さを計測して2秒以内にする。
- 受け入れ条件: AC-002
- 検証コマンド: Windows で `cargo run --release --bin bench-open -- <50枚の見本>`

### M2-T07: 外部参照とマクロの扱い
- 対応: AC-026 / AC-027
- 依存: M1-T05
- やること: 外部画像は取りに行かず枠を表示。リンクは確認ダイアログの後に既定ブラウザで開く。vbaProject 部品はそのまま保持。
- 受け入れ条件: AC-026, AC-027
- 検証コマンド: `cargo test -p ppew-ooxml macro_preserved external_refs`

## M3: 編集
終わったときの状態: 文字・図形・画像・表・グラフ・スライドを編集でき、⌘K と右パネルで全機能に届き、元に戻せる。

### M3-T01: 編集操作の仕組みと元に戻す
- 対応: AC-021
- 依存: M2-T03
- 関係するファイル: `crates/ppew-core/src/edit/`
- やること: すべての編集を「操作」として資料モデルに適用し、逆操作を持つ。履歴200回。変更箇所を往復保存に伝える。
- 受け入れ条件: AC-021
- 検証コマンド: `cargo test -p ppew-core edit_undo`

### M3-T02: 選択・移動・サイズ変更・整列
- 対応: AC-007
- 依存: M3-T01
- やること: クリック・範囲選択・複数選択、ドラッグで移動、ハンドルでサイズ変更（Shift で比率固定）、左右上下揃えと等間隔。
- 受け入れ条件: AC-007
- 検証コマンド: `cargo test -p ppew-slides selection_transform` ＋ PowerPoint で確認

### M3-T03: 文字の編集と書式
- 対応: AC-005 / AC-006
- 依存: M3-T01
- やること: カーソル・選択・入力・削除・IME（Mac / Windows）、フォント・大きさ・色・太字・斜体・下線・箇条書き。parley の編集補助を使う。
- 受け入れ条件: AC-005, AC-006
- 検証コマンド: `cargo test -p ppew-core text_edit` ＋ 手動で IME 確認

### M3-T04: 右パネル
- 対応: AC-018
- 依存: M3-T02
- やること: 選んだ物の種類ごとの設定（位置とサイズ・塗りと線・文字・表・グラフ・スライド背景とレイアウト）。
- 受け入れ条件: AC-018
- 検証コマンド: `cargo test -p ppew-slides inspector`

### M3-T05: コマンド検索
- 対応: AC-017
- 依存: M3-T04
- やること: 全機能をコマンドとして登録し、⌘K / Ctrl+K であいまい検索して実行。道具バーと右パネルの機能はすべて登録する。
- 受け入れ条件: AC-017
- 検証コマンド: `cargo test -p ppew-slides command_palette`

### M3-T06: 表の編集
- 対応: AC-008
- 依存: M3-T03
- やること: セルの文字の編集、行と列の追加・削除。
- 受け入れ条件: AC-008
- 検証コマンド: `cargo test -p ppew-ooxml table_edit_roundtrip`

### M3-T07: グラフの編集
- 対応: AC-009
- 依存: M1-T06, M3-T04
- やること: 折れ線・円・散布図の描画を足し、右パネルのデータ表で値を編集。未対応の種類は「未対応のグラフ」表示。
- 受け入れ条件: AC-009
- 検証コマンド: `cargo test -p ppew-ooxml chart_edit_roundtrip`

### M3-T08: スライド操作
- 対応: AC-010
- 依存: M3-T01
- やること: レイアウトを選んで追加、複製、削除、ドラッグで並べ替え。
- 受け入れ条件: AC-010
- 検証コマンド: `cargo test -p ppew-ooxml slide_ops_roundtrip`

### M3-T09: 閲覧モード（Reader）
- 対応: AC-032 / 依存: M3-T05
- やること: 編集モードと閲覧モードの切り替え（⌘⇧R / Ctrl+Shift+R、道具バーのボタン、コマンド検索にも登録）。閲覧モードでは道具バーと右パネルを隠し、入力を編集に渡さず、自動保存を止める。スライド一覧と大きなスライドだけを表示。矢印キーとスクロールでスライドを移動、ズーム、資料内の文字の全文検索。
- 検証コマンド: `cargo test -p ppew-slides reader_mode`

## M4: 保存と仕上げ（MVP 完成）
終わったときの状態: MVP の完成条件をすべて満たし、普段の PowerPoint の代わりに使える。

### M4-T01: 編集した内容の保存
- 対応: AC-011(b)
- 依存: M3-T08
- やること: 変更箇所だけを書き換え、他は読み込み時のまま保存。M3 のすべての編集で往復テスト。
- 受け入れ条件: AC-011
- 検証コマンド: `PPEW_FIXTURES=~/ppew-fixtures cargo test --test roundtrip`

### M4-T02: 自動保存と控え
- 対応: AC-012 / AC-013
- 依存: M4-T01
- やること: 開いた時点の控え（最新10個、30日で削除）、手が止まって2秒後に一時ファイルへ書いて差し替え、保存状態の表示、失敗時の文言。
- 受け入れ条件: AC-012, AC-013
- 検証コマンド: `cargo test -p ppew-slides autosave_atomic`

### M4-T03: 外での変更の検知
- 対応: AC-020
- 依存: M4-T02
- やること: ファイルの監視、3秒以内に通知、選ぶまで自動保存を止める。
- 受け入れ条件: AC-020
- 検証コマンド: `cargo test -p ppew-slides external_change`

### M4-T04: 既定アプリ登録とビルド
- 対応: AC-022
- 依存: M2-T06
- やること: Mac は .app にまとめアドホック署名、.pptx / .ppt を Info.plist に登録。Windows は関連づけの登録。手順を README に書く（署名や登録の実行は人間が行う）。
- 受け入れ条件: AC-022
- 検証コマンド: 手動でダブルクリック確認

### M4-T05: 速さとメモリの仕上げ
- 対応: AC-029 / AC-030 / AC-001 / AC-002
- 依存: M4-T03
- やること: 入力反映とドラッグの計測、メモリの計測、遅い所の改善。
- 受け入れ条件: AC-029, AC-030, AC-001, AC-002
- 検証コマンド: `cargo run --release --bin bench-input` / OS の計測ツール

### M4-T06: MVP の判定と 1.0.0
- 対応: 全 AC
- 依存: M4-T01〜T05
- やること: AC-001・AC-002・AC-003・AC-004・AC-005・AC-006・AC-007・AC-008・AC-009・AC-010・AC-011・AC-012・AC-013・AC-014・AC-015・AC-016・AC-017・AC-018・AC-019・AC-020・AC-021・AC-022・AC-023・AC-024・AC-025・AC-026・AC-027・AC-028・AC-029・AC-030・AC-031・AC-032 を全部確かめ、`docs/CHECKS.md` を更新。`/preflight`。`docs/POWERPOINT_PARITY.md` を作り、現状を記録。版を 1.0.0 に上げて台帳を更新。
- 完了の判定: SPEC 4章の MVP の完成条件を満たす
- 検証コマンド: `bash scripts/check.sh` ＋ 10章の end-to-end 手順

---

## M5: MVP の残りの画面（D-014）→ 1.1.0
終わったときの状態: SPEC 2章「画面一覧」2 の道具バーの挿入ボタンとスライド一覧の右クリックメニューが使える。

### M5-T01: スライド一覧の右クリックメニュー
- 対応: SPEC 画面一覧 2（左: 右クリックで追加・複製・削除）、AC-010 / 依存: M3-T08
- やること: サムネイルの右クリックで「新しいスライド（レイアウトを選ぶ）・複製・削除」のメニュー。既存の `slide_ops`・`new_slide_from_layout_op` を使い、Esc・キー操作で閉じる。閲覧モードでは出さない。
- 検証コマンド: `cargo test -p ppew-slides slide_context_menu`

### M5-T02: 道具バーの挿入（文字・図形・画像・表）
- 対応: SPEC 画面一覧 2（上: 文字・図形・画像・表）、AC-007 / AC-008 / 依存: M3-T04
- やること: 無効にしていた挿入ボタンを有効にし、`Op::InsertShape` で今のスライドの中央に足して選ぶ。文字はテキストボックス、図形は四角形・楕円・矢印などの選択、画像はファイルを選んで PNG / JPEG / GIF を中身で判定（上限つき、外部取得なし）、表は行と列の数を選ぶ。コマンド検索にも登録。保存の往復テストを足す。
- 検証コマンド: `cargo test -p ppew-slides insert_tools` / `cargo test -p ppew-ooxml insert_roundtrip`

### M5-T03: グラフの挿入
- 対応: SPEC 画面一覧 2（上: グラフ）、AC-009 / 依存: M3-T07
- やること: 棒・折れ線・円・散布図の新しいグラフ（見本の値つき）を足す。保存は新しいグラフの部品と中の Excel を作って書き出す（いまは `SaveError::Unsupported`、D-015）。右パネルのデータ表で値を直せる。
- 検証コマンド: `cargo test -p ppew-ooxml new_chart_roundtrip`（python-pptx・openpyxl でも読めること）

---

## 第2段階（D-019）: M6〜M10 → 1.2.0〜2.0.0
対象: SPEC.md 3章の第2段階の7項目と、5章「第2段階の受け入れ条件」（AC-033・AC-034・AC-035・AC-036・AC-037・AC-038・AC-039・AC-040・AC-041・AC-042・AC-043・AC-044・AC-045・AC-046）。決定は `docs/DECISIONS.md` の D-019。
進め方（各マイルストーン共通）:
1. 先頭の「リードが先に作る」タスク（担当: リード（先））で、共有の型（ppew-core の model・edit・display_list）を足す。公開 API の追加は着手前にるりあに確認する（CLAUDE.md 0章）。
2. 持ち場の担当（ui / io / render）を並列で動かす。同じ保存の関数（`save_pml`）を触るものは io の中で順番にする。
3. grader が検証（`bash scripts/check.sh`、`PPEW_FIXTURES` の往復、mutants の範囲は変えた所に絞る）。手動の確認は `docs/PROGRESS.md` の手動確認待ちに溜める。
4. 完了で `VERSION` と台帳 ruria-versions-registry を同時に上げる（リード）。
TBD の扱い: TBD-004（動画の方式）・TBD-005（全種類の一覧）・TBD-006（発表者ツールの画面）・TBD-007・008（コメント）・TBD-010（ノートマスター）は、SPEC 12章に仮の値がある。るりあの返事を待つタスク（M*-T00）を各マイルストーンの先頭に置く。

### M6: 検索と置換・画面切り替えの編集 → 1.2.0
終わったときの状態: 編集画面で ⌘F / Ctrl+F の検索と置換ができ（すべて置換は ⌘Z の1回で戻る）、右パネルで画面切り替えの種類（フェード・プッシュ・ワイプ・なし）・方向・長さを変えて保存できる。残りの種類は M9。
確認手順: `bash scripts/check.sh`、見本での往復（`PPEW_FIXTURES=~/ppew-fixtures cargo test --test roundtrip`）、PowerPoint での確認は手動待ち。

#### M6-T01: 検索・置換・切り替えの土台（リードが先に作る）
- 目的（技術的な目的）: 検索と置換と画面切り替えの編集で共有する関数と操作を、画面より先に決める
- 対応: AC-033 / AC-034 / AC-037
- 担当: リード（先）
- 依存: なし
- 関係するファイル: `crates/ppew-core/src/search/`（新しい module。CLAUDE.md 2章の持ち場に無いため、リードが作る）、`crates/ppew-core/src/edit/mod.rs`、`crates/ppew-core/src/display_list/`
- やること: (1) 文字の一致を探す関数を ppew-core に置く。`crates/ppew-slides/src/reader.rs:155-165` の `Search` の一致の決まりを移し、閲覧モードも同じ関数を使う。(2) 一致の矩形を出す描画命令（強調）を display_list に足す。(3) すべて置換は `History::apply_group`（`edit/mod.rs:580`）で1回分にする。(4) `Op::SetTransition { slide, transition: Option<Transition> }` を足し、逆操作を持たせる（変更箇所は既存の `Change::Slide`、`edit/mod.rs:166`）。
- 範囲外: 画面、ファイルの読み書き
- 完了の判定: 上の関数と操作が ppew-core のテストで通り、閲覧モードの全文検索（`reader_mode_full_text_search`）が変わらず通る。公開 API の追加はるりあの確認後。
- 検証コマンド: `cargo test -p ppew-core search` / `cargo test -p ppew-core edit_undo`

#### M6-T02: 当たりの位置の描画
- 目的: 当たりの文字を画面で選んで見せるための矩形を、parley の配置から出す
- 対応: AC-033
- 担当: render-engineer
- 依存: M6-T01
- 関係するファイル: `crates/ppew-core/src/layout/`、`crates/ppew-core/tests/snapshots/`
- やること: 文字の範囲を行ごとの矩形にする（改行をまたぐ一致は行ごとに分ける）。数値はスナップショットで固定する（座標の決まり、HANDOFF の検証の知見）。
- 検証コマンド: `cargo test -p ppew-core layout highlight`（新規・仮）、`cargo test -p ppew-core snapshot`

#### M6-T03: 検索と置換の画面
- 目的: 編集画面で検索・置換を操作できるようにする
- 対応: AC-033 / AC-034 / AC-042 / AC-044（検索と置換の登録）
- 担当: ui-engineer
- 依存: M6-T01、M6-T02
- 関係するファイル: `crates/ppew-slides/src/`（検索欄は既存の `ui/line_input.rs`、閲覧モードの検索と共通化）、`crates/ppew-slides/src/viewer/`
- やること: ⌘F / Ctrl+F で検索欄（件数・次は ⌘G、前は ⇧⌘G。Windows は F3 / Shift+F3）。置換欄で「1件」「すべて」。当たりゼロは「見つかりません」。閲覧モードでは置換を出さない（AC-042）。⌘K に「検索」「置換」を登録。
- 検証コマンド: `cargo test -p ppew-slides find_replace`（新規・仮）、`cargo test -p ppew-slides command_palette`
- 手動: IME 変換中の検索欄、Tab の順番（手動待ち）

#### M6-T04: 検索・置換の保存
- 目的: 置換した段落だけを書き換えて保存する
- 対応: AC-034 / AC-043（置換の分）
- 担当: io-engineer
- 依存: M6-T01
- 関係するファイル: `crates/ppew-ooxml/src/save_pml/`、`crates/ppew-ooxml/tests/roundtrip/`
- やること: 変えた段落は既存の書式（a:rPr）を残して書く。変えた部品だけ書き換える（D-008）。
- 検証コマンド: `PPEW_FIXTURES=~/ppew-fixtures cargo test --test roundtrip find_replace_roundtrip`（新規・仮）。python-pptx で文字を読む（外部ツール）

#### M6-T05: 画面切り替えの保存
- 目的: `Op::SetTransition` の結果を `p:transition` として書く
- 対応: AC-037 / AC-043（切り替えの分）
- 担当: io-engineer（M6-T04 の後。同じ `save_pml` を触るため）
- 依存: M6-T01、M6-T04
- 関係するファイル: `crates/ppew-ooxml/src/save_pml/mod.rs`（`SLD_ORDER` の `p:transition` の位置）、`crates/ppew-ooxml/src/pml/timing/mod.rs`（読み方の対応）
- やること: `mc:AlternateContent` の2つの分岐を同じ内容にする。読んだときの知らない属性・要素は残す。
- 検証コマンド: `PPEW_FIXTURES=~/ppew-fixtures cargo test -p ppew-ooxml transition_edit_roundtrip`（新規・仮）

#### M6-T06: 画面切り替えの右パネル
- 目的: 何も選ばないときのスライド設定に、画面切り替えの欄を出す
- 対応: AC-037 / AC-018（右パネルの欄）
- 担当: ui-engineer
- 依存: M6-T01
- 関係するファイル: `crates/ppew-slides/src/inspector.rs`、`crates/ppew-slides/src/slideshow/`
- やること: 種類・方向・長さ・「なし」。未対応の種類は名前を出し、変えるまで残す（SPEC 5章 第2段階のエッジケース）。
- 検証コマンド: `cargo test -p ppew-slides inspector` / `cargo test -p ppew-slides transition_panel`（新規・仮）

#### M6-T07: M6 の検証と 1.2.0
- 対応: AC-033・AC-034・AC-035・AC-036・AC-037, AC-042・AC-043・AC-044
- 担当: grader（版はリード）
- 依存: M6-T03〜T06
- やること: 検証を回し、結果を `docs/CHECKS.md` と `docs/PROGRESS.md` に記録。mutants は変えた範囲（ppew-core の search と edit、ppew-ooxml の save_pml の切り替え）。合格で `VERSION` と台帳を 1.2.0 に（リード）。
- 検証コマンド: `bash scripts/check.sh`

---

### M7: ノートの編集と発表者ツール → 1.3.0
終わったときの状態: 編集画面の下の欄でノートを書いて保存でき、発表者ツールで今のスライド・次のスライド・ノート・経過時間・現在時刻が見られる。
確認手順: `bash scripts/check.sh`、python-pptx でノートの文字を読む、PowerPoint の表示と2つのディスプレイでの確認は手動待ち。

#### M7-T00: 判断（るりあ）
- 内容: TBD-010（ノートマスターの無い資料へのノート追加。推奨 A）と TBD-006（発表者ツールの画面。推奨 A、確認できなければ B）の返事をもらう。GPUI の複数ウィンドウの資料が無いときは `docs/vendor/gpui` を fresh-docs で取り込んでから決める（リード）。
- 担当: リード

#### M7-T01: ノートの土台（リードが先に作る）
- 目的: ノートを資料モデルに持ち、編集の操作にする
- 対応: AC-040
- 担当: リード（先）
- 依存: M7-T00
- 関係するファイル: `crates/ppew-core/src/model/mod.rs`（`Slide` は103-115行）、`crates/ppew-core/src/edit/mod.rs`
- やること: `Slide.notes: Option<TextBody>`（既存の `TextBody` を使う、`model/mod.rs:392`）。`Op::SetNotes`、`Change::Notes { slide_part }`。`Slide` に欄を足すと、構造体を作る別の担当のコードが壊れるので、リードが合わせる（HANDOFF の注意）。
- 完了の判定: `cargo test -p ppew-core edit_undo` が通る。公開 API の追加はるりあの確認後。

#### M7-T02: ノートの読み書き
- 対応: AC-040 / AC-043（ノートの分）
- 担当: io-engineer
- 依存: M7-T01
- 関係するファイル: `crates/ppew-ooxml/src/pml/`、`crates/ppew-ooxml/src/save_pml/`
- やること: スライドの関係から `notesSlide` を辿って読む。変えたノートの部品だけ書く。ノートマスターが無い資料は TBD-010 の決まりで作る。
- 検証コマンド: `PPEW_FIXTURES=~/ppew-fixtures cargo test -p ppew-ooxml notes_roundtrip`（新規・仮）。python-pptx の `notes_text_frame` で読む（外部ツール）

#### M7-T03: ノート欄
- 対応: AC-040 / AC-042
- 担当: ui-engineer
- 依存: M7-T01
- 関係するファイル: `crates/ppew-slides/src/`（既存の文字の書式のボタンを使う）
- やること: 中央のスライドの下に欄（推奨の置き場所。9章のワイヤーに追記する）。閲覧モードでは隠す。
- 検証コマンド: `cargo test -p ppew-slides notes_pane`（新規・仮）

#### M7-T04: 発表者ツール
- 対応: AC-039
- 担当: ui-engineer
- 依存: M7-T01、M7-T02（ノートを読む）
- 関係するファイル: `crates/ppew-slides/src/slideshow/`
- やること: TBD-006 の決まりで出す。次の枚（アニメーションの途中は含めない）、ノート、経過時間、現在の時刻。観客の画面にはノートを出さない（描画の入力を分け、テストで確かめる）。Esc で終わる（既存の操作）。
- 検証コマンド: `cargo test -p ppew-slides presenter_view`（新規・仮）
- 手動: 2つのディスプレイ（Mac・Windows）

#### M7-T05: M7 の検証と 1.3.0
- 対応: AC-039・AC-040・AC-041・AC-042
- 担当: grader（版はリード）
- 依存: M7-T02〜T04
- やること: 検証と記録。mutants は ppew-core の edit（ノート）と ppew-ooxml の notes の範囲。合格で `VERSION` と台帳を 1.3.0 に。
- 検証コマンド: `bash scripts/check.sh`

---

### M8: コメント → 1.4.0
終わったときの状態: コメントを追加・返信・解決・削除でき、保存後の PowerPoint で同じコメントが出る。既存のコメントは触らなければ残る。
確認手順: `bash scripts/check.sh`、外部ツールでの読み込み、PowerPoint での表示は手動待ち。

#### M8-T00: 判断と出典（リード）
- 内容: TBD-007（形式）と TBD-008（作者名）をるりあに確認する。コメントの部品名と形式の出典を fresh-docs で `docs/vendor/` に取り込む（`docs/vendor/` に OOXML の資料が無いため。SPEC 12章 TBD-007）。
- 担当: リード

#### M8-T01: コメントの土台（リードが先に作る）
- 対応: AC-041
- 担当: リード（先）
- 依存: M8-T00
- 関係するファイル: `crates/ppew-core/src/model/mod.rs`、`crates/ppew-core/src/edit/mod.rs`
- やること: `Slide.comments: Vec<Comment>`（作者・日時・本文・位置・解決の有無・返信の列）。`Op::InsertComment`・`Op::DeleteComment`・`Op::SetCommentResolved`。`Change::Comments { slide_part }`。
- 検証コマンド: `cargo test -p ppew-core edit_undo`

#### M8-T02: コメントの読み書き
- 対応: AC-041 / AC-043（コメントの分）
- 担当: io-engineer
- 依存: M8-T01
- 関係するファイル: `crates/ppew-ooxml/src/`（新しい部品の読み書き）、`crates/ppew-core/fuzz/`（入口の確認）
- やること: TBD-007 の形式で読む。触らなければ部品をそのまま残す。作者部品は TBD-008 の決まりで。
- 検証コマンド: `PPEW_FIXTURES=~/ppew-fixtures cargo test -p ppew-ooxml comments_roundtrip`（新規・仮）。python-pptx で読む（外部ツール）

#### M8-T03: コメントの画面
- 対応: AC-041 / AC-042 / AC-044
- 担当: ui-engineer
- 依存: M8-T01
- 関係するファイル: `crates/ppew-slides/src/`
- やること: スライド上の印（クリックで一覧）、右パネルの一覧（追加・返信・解決・削除）、作者名の入力（TBD-008）。閲覧モードでは追加・削除を出さない（AC-042）。⌘K に登録。
- 検証コマンド: `cargo test -p ppew-slides comments_panel`（新規・仮）

#### M8-T04: M8 の検証と 1.4.0
- 対応: AC-041・AC-042・AC-043・AC-044
- 担当: grader（版はリード）
- 依存: M8-T02、M8-T03
- やること: 検証と記録。合格で `VERSION` と台帳を 1.4.0 に。
- 検証コマンド: `bash scripts/check.sh`

---

### M9: アニメーションの再生と編集（全種類）・画面切り替えの残り → 1.5.0
終わったときの状態: TBD-005 の一覧の種類を PowerPoint と同じ順番で再生し、右パネルでアニメーションを編集でき、画面切り替えの残りの種類も編集と再生ができる。
確認手順: `bash scripts/check.sh`、種類ごとの見本（`scripts/make_fixtures.py` の `animation()` を拡張）、PowerPoint と並べた確認は手動待ち。

#### M9-T00: 判断と出典（リード）
- 内容: TBD-005 の A（fresh-docs で一覧を `docs/vendor/` に取り込む）の返事をもらう。取り込みの後に範囲を決める。
- 担当: リード

#### M9-T01: 種類と操作の土台（リードが先に作る）
- 目的: 全種類を資料モデルで表し、編集の操作にする
- 対応: AC-035 / AC-036 / AC-037
- 担当: リード（先）
- 依存: M9-T00
- 関係するファイル: `crates/ppew-core/src/model/mod.rs`（`EffectKind` は171-178行、`AnimationStep` は143-147行、`TransitionKind` は134-140行）、`crates/ppew-core/src/edit/mod.rs`
- やること: `EffectKind` と `TransitionKind` を一覧どおりに増やす（`Other` は残す）。`AnimationStep` にトリガーの図形（`trigger_shape: Option<u32>`）。`Op::SetAnimation { slide, steps }`（手順の列の全体を置き換え、逆操作は元の列）。
- 完了の判定: `cargo test -p ppew-core edit_undo`。公開 API の変更はるりあの確認後。

#### M9-T02: 効果の見た目の計算
- 目的: 発表で効果の進み具合から見た目（位置・大きさ・透明度など）を出す計算を、画面から切り離す
- 対応: AC-035
- 担当: render-engineer（置き場所はリードが決める。`layout/` の中か、新しい module）
- 依存: M9-T01
- 関係するファイル: `crates/ppew-core/src/layout/` または新しい module、`crates/ppew-core/tests/`
- やること: 種類ごとの計算を純粋な関数にする。時刻を渡してテストできる形にする。
- 検証コマンド: `cargo test -p ppew-core animation`（新規・仮）、`cargo test -p ppew-core snapshot`

#### M9-T03: アニメーションの読み書き
- 対応: AC-035 / AC-036 / AC-043（アニメーションの分）
- 担当: io-engineer
- 依存: M9-T01
- 関係するファイル: `crates/ppew-ooxml/src/pml/timing/mod.rs`、`crates/ppew-ooxml/src/save_pml/mod.rs`（`fix_timing` は1255行）
- やること: 全種類とトリガーまで読む（`timing/mod.rs:5` が「読まない・第2段階」と書いている部分）。`Op::SetAnimation` の結果を `p:timing` に書く（既存の `fix_timing` の決まりに従う）。
- 検証コマンド: `cargo test -p ppew-ooxml timing_kinds`（新規・仮）、`PPEW_FIXTURES=~/ppew-fixtures cargo test -p ppew-ooxml animation_edit_roundtrip`（新規・仮）

#### M9-T04: 画面切り替えの残りの種類
- 対応: AC-037
- 担当: io-engineer（M9-T03 の後。同じ `pml/timing` を触るため）
- 依存: M9-T01、M9-T03
- 関係するファイル: `crates/ppew-ooxml/src/pml/timing/mod.rs`（`:28-30` の fade・push・wipe）
- やること: 一覧の残りの種類を読み書きする。
- 検証コマンド: `cargo test -p ppew-ooxml timing_kinds transition_edit_roundtrip`

#### M9-T05: スライドショーの再生
- 対応: AC-035（AC-015 の置換）/ AC-037
- 担当: ui-engineer
- 依存: M9-T02、M9-T03、M9-T04
- 関係するファイル: `crates/ppew-slides/src/slideshow/mod.rs`（`playable` は193-194行、退場は241行）、`crates/ppew-slides/src/slideshow/view.rs`（`transition_xf` は296行）
- やること: 全種類を再生する。一覧に無い種類は表示のみ。退場は終わったときに消す。
- 検証コマンド: `cargo test -p ppew-slides slideshow`
- 手動: PowerPoint と並べて順番と見た目

#### M9-T06: アニメーションの右パネル
- 対応: AC-036 / AC-044
- 担当: ui-engineer
- 依存: M9-T01
- 関係するファイル: `crates/ppew-slides/src/inspector.rs`、`crates/ppew-slides/src/command_palette.rs`
- やること: 一覧・追加・削除・順番・開始（クリック・直前・同時）・遅れ・長さ・種類。⌘K に登録。
- 検証コマンド: `cargo test -p ppew-slides animation_panel`（新規・仮）、`cargo test -p ppew-slides command_palette`

#### M9-T07: M9 の検証と 1.5.0
- 対応: AC-035・AC-036・AC-037, AC-043・AC-044
- 担当: grader（版はリード）
- 依存: M9-T03〜T06
- やること: 検証と記録。mutants は ppew-core の animation と ppew-ooxml の pml/timing。合格で `VERSION` と台帳を 1.5.0 に。
- 検証コマンド: `bash scripts/check.sh`

---

### M10: 動画・音声の再生と第2段階の判定 → 2.0.0
終わったときの状態: 動画・音声を発表で再生でき（方式は TBD-004 の決まり）、保存しても消えない。第2段階の AC-033・AC-034・AC-035・AC-036・AC-037・AC-038・AC-039・AC-040・AC-041・AC-042・AC-043・AC-044・AC-045・AC-046 がすべて自動で合格し、手動の分が記録されている。
確認手順: `bash scripts/check.sh`、`PPEW_FIXTURES` の往復、`cargo +nightly fuzz run load_pptx`（既存の入口）、`cargo run --release --bin bench-open -- <50枚の見本>`、手動（Mac・Windows の再生と PowerPoint との比較）。

#### M10-T00: 判断（るりあ）
- 内容: TBD-004（動画・音声の再生の方式）。A は新しい依存（OS の再生部品の薄いラッパー）なので、るりあの確認が要る（CLAUDE.md 0章）。確認が取れるまで M10-T04 は止める。M10-T02・T03 は方式によらず進められる。
- 担当: リード

#### M10-T01: 動画・音声の土台（リードが先に作る）
- 対応: AC-038
- 担当: リード（先）
- 依存: M10-T00
- 関係するファイル: `crates/ppew-core/src/model/mod.rs`（`ShapeKind::Picture` は `Picture` 構造体。`:288-293`）
- やること: 図形に動画・音声の印（`media: Option<Media>`、種類と部品名と外部かどうか）。公開 API の変更はるりあの確認後。
- 検証コマンド: `cargo test --workspace`

#### M10-T02: 動画・音声の読み込みと保持
- 対応: AC-038 / AC-045
- 担当: io-engineer
- 依存: M10-T01
- 関係するファイル: `crates/ppew-ooxml/src/pml/`、`crates/ppew-ooxml/tests/timing.rs`（既存の保持の確認を拡張）
- やること: `a:videoFile`・`a:audioFile` と関係を読む。外部を指す関係（`TargetMode="External"`）は再生しない印にする。保存は読んだ部品をそのまま残す。
- 検証コマンド: `PPEW_FIXTURES=~/ppew-fixtures cargo test -p ppew-ooxml media_roundtrip external_media`（新規・仮）

#### M10-T03: 動画の枠の描画
- 対応: AC-038（編集画面の最初の1コマ）、SPEC 5章のエッジケース
- 担当: render-engineer
- 依存: M10-T01
- 関係するファイル: `crates/ppew-core/src/display_list/`、`crates/ppew-core/src/layout/`
- やること: ポスターの枠と、「この動画は再生できません」「外部の動画は再生しません」の枠の描画命令。
- 検証コマンド: `cargo test -p ppew-core snapshot media`（新規・仮）

#### M10-T04: 再生
- 対応: AC-038
- 担当: ui-engineer
- 依存: M10-T00、M10-T01、M10-T03
- 関係するファイル: `crates/ppew-slides/src/slideshow/`
- やること: TBD-004 の方式で再生する。停止・一時停止・先頭に戻す。次のスライドへ進むと止まる。
- 検証コマンド: `cargo test -p ppew-slides media_playback`（新規・仮）
- 手動: Mac・Windows で再生と音量、PowerPoint と並べて比較

#### M10-T05: 第2段階の判定と 2.0.0
- 対応: AC-033・AC-034・AC-035・AC-036・AC-037・AC-038・AC-039・AC-040・AC-041・AC-042・AC-043・AC-044・AC-045・AC-046 のすべて
- 担当: grader（判定）、release-auditor・security-auditor（読むだけ）、perf-engineer（AC-046）、版はリード
- 依存: M10-T02〜T04、M6〜M9 のすべて
- やること: AC-033・AC-034・AC-035・AC-036・AC-037・AC-038・AC-039・AC-040・AC-041・AC-042・AC-043・AC-044・AC-045・AC-046 を全部確かめて `docs/CHECKS.md` を更新。security-auditor が新しく読む部品（ノート・コメント・動画・アニメーション）の上限と外部参照を確かめる（AC-045）。perf-engineer が AC-046 を計測する。`docs/POWERPOINT_PARITY.md` の 2〜12 節と 14.1 を更新。手動の分は `docs/PROGRESS.md` に残す。`/preflight` を通す。合格で `VERSION` と台帳を 2.0.0 に。
- 完了の判定: 自動で確かめられる項目がすべて合格。手動の項目は記録済み。
- 検証コマンド: `bash scripts/check.sh` / `cargo +nightly fuzz run load_pptx -- -max_total_time=300` / `cargo run --release --bin bench-open -- <50枚の見本>`

---

### UX-01: 前の版をのぞく
- 対応: AC-047・AC-048・AC-049・AC-050。`crates/ppew-slides/src/viewer/versions.rs`（違いと画面）。目盛りと「この時／いま」は `ppew_ui::versions`。
- 検証コマンド: `cargo test -p ppew-slides versions`
- 手動確認: 「写しとして開く」の保存先の選択画面（Mac）、大きい資料での版の読み込みと「全部戻す」の待ち時間。

### UX-04: なんでも打てる検索
- 対応: AC-051。`crates/ppew-ui/src/quick.rs`（打った文字の解析）と `command_palette.rs` の `update_quick`、`crates/ppew-slides` の候補・試し・実行。
- 検証コマンド: `cargo test -p ppew-ui quick`、`cargo test -p ppew-slides palette`
- 手動確認: 日本語入力で「文字 48」「朱」を打つ操作（Mac）。

## MVP のあと（PowerPoint と同等までの続き）

この計画は MVP までの順番。MVP の完成後も、SPEC.md 3章の段階表（第2〜第5段階）の順に PowerPoint の編集機能をすべて追加していく。「後回し」は「やらない」ではない。

- 各段階の始めに、その段階の SPEC（受け入れ条件）と PLAN（マイルストーンとタスク）を、この形式で追記してから実装する。
- 進み具合は `docs/POWERPOINT_PARITY.md`（M4-T06 で作る）で管理し、段階を終えるたびに更新する。
- 版: MVP が 1.0.0。各段階の完了で 2.0.0、3.0.0 … と上げる（途中の節目は小さい番号を上げる）。

| 段階 | 中身 | 版の目安 |
|---|---|---|
| 第2段階 | SPEC 3章の第2段階を M6〜M10（D-019、上の節）で実施 | 1.2.0〜1.5.0 の節目、完了で 2.0.0 |
| 第3段階 | SPEC 3章の第3段階 | 3.0.0 |
| 第4段階 | SPEC 3章の第4段階 | 4.0.0 |
| 第5段階 | SPEC 3章の第5段階（PowerPoint と同等の達成） | 5.0.0 |
| 画面を先に（D-156） | 共通の部品 UI-1、このアプリの画面 UI-3、14案の画面 UI-6。ROADMAP 1章「★ 画面を先に作る」（MVP の残りより先） | 節目ごとに小さい番号 |
| 使い勝手（D-155） | `docs/UX-IDEAS.md` の UX-01〜04（共通）と UX-05、UX-06。順番は ROADMAP 1章「使い勝手の追加」。AC とタスクは着手時に足す | 節目ごとに小さい番号 |

## 対応表

| AC / POC | タスク |
|---|---|
| POC-001 | M1-T02, M1-T03, M1-T04, M1-T07 |
| POC-002 | M1-T05, M1-T07 |
| POC-003 | M1-T06, M1-T07 |
| AC-001 | M1-T04, M4-T05 |
| AC-002 | M2-T06, M4-T05 |
| AC-003 | M1-T04, M2-T01 |
| AC-004 | M2-T05 |
| AC-005 | M3-T03 |
| AC-006 | M3-T03 |
| AC-007 | M3-T02 |
| AC-008 | M3-T06 |
| AC-009 | M3-T07 |
| AC-010 | M3-T08 |
| AC-011 | M1-T05, M4-T01 |
| AC-012 | M4-T02 |
| AC-013 | M4-T02 |
| AC-014 | M2-T02 |
| AC-015 | M2-T04 |
| AC-016 | M2-T04 |
| AC-017 | M3-T05 |
| AC-018 | M3-T04 |
| AC-019 | M2-T01 |
| AC-020 | M4-T03 |
| AC-021 | M3-T01 |
| AC-022 | M4-T04 |
| AC-023 | M1-T01 |
| AC-024 | M1-T01 |
| AC-025 | M1-T01 |
| AC-026 | M2-T07 |
| AC-027 | M2-T07 |
| AC-028 | M1-T01 |
| AC-029 | M4-T05 |
| AC-030 | M4-T05 |
| AC-031 | M2-T03 |
| AC-032 | M3-T09 |
| AC-047・AC-048・AC-049・AC-050 | UX-01 |
| AC-051 | UX-04 |
| 基盤 | M0-T01, M0-T02, M0-T03 |
| AC-033 | M6-T01, M6-T02, M6-T03 |
| AC-034 | M6-T01, M6-T03, M6-T04 |
| AC-035 | M9-T01, M9-T02, M9-T03, M9-T05 |
| AC-036 | M9-T01, M9-T03, M9-T06 |
| AC-037 | M6-T01, M6-T05, M6-T06, M9-T04, M9-T05 |
| AC-038 | M10-T01, M10-T02, M10-T03, M10-T04 |
| AC-039 | M7-T04 |
| AC-040 | M7-T01, M7-T02, M7-T03 |
| AC-041 | M8-T01, M8-T02, M8-T03 |
| AC-042 | M6-T03, M7-T03, M8-T03 |
| AC-043 | M6-T04, M6-T05, M7-T02, M8-T02, M9-T03（往復保存の拡張。M10-T05 で全体を確認） |
| AC-044 | M6-T03, M8-T03, M9-T06 |
| AC-045 | M8-T02, M10-T02, M10-T05 |
| AC-046 | M10-T05（計測）。動画の再生中のメモリは TBD-004 |

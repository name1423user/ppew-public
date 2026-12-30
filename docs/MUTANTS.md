# ミュータント検査の印

`cargo mutants` が missed と報告しても直さなくてよい変異に、コードへ印を付けている。依存（`mutants` クレートの `#[mutants::skip]`）は足さず、コメントだけで示す。

## 印の意味

印は対象の行の直前に書く。

- `// mutants: equivalent — <理由>` … 変異しても結果が変わらない（等価な変異）。テストでは捕まえられないので無視してよい。
- `// mutants: untested — <理由>` … 結果は変わるがテストで捕まえていない。今は試せない（見本が無いなど）。試せるようになったらテストを足して印を消す。

## grader の手順（cargo mutants を回したあと）

**GitHub の run のときは `python3 scripts/mutants_missed.py <run-id>` が1〜4をまとめて行う**（ログの MISSED を全件集め、下の印の規則で外し、印なしだけを `ファイル:行:列: 変異` で出す。`--selftest` あり）。ローカルで回したときは次の手順。

1. `grep -rn "mutants: " crates` で印の一覧を出す。
2. `mutants.out/missed.txt` の各行（`ファイル:行:列: 変異の説明`）について、同じファイルで印の**次の行**に当たるものを報告から外す（`chart/mod.rs` の 0 の境界の印は次の2行 `hi`・`lo` の両方に当たる）。印の後にコードが動いて行がずれたら、印の直後の行の中身で照らす。
   - 印が関数の宣言（または `///` の説明）の直前にあるときは、その**関数全体**に掛かる（cargo-mutants の関数の範囲 span と同じ）。`impl` ブロックの前の印は、ブロック全体には掛けない（2026-11-26 リード。印1つでキー操作や座標の計算まで外さないため）。関数全体の `untested` でも、中に座標・寸法・境界の計算があるなら純粋な関数に切り出してテストする（リードが理由を読んで判断）。
3. `untested` に当たったものは外したうえで、件数だけ報告の末尾に書く。
4. 印の無い missed だけを担当に振り分ける。新たに等価だと判断したものは、担当が印を足してこの表に行を足す。

## いまの印

| ファイル | 関数 | 種類 | 理由 |
|---|---|---|---|
| crates/ppew-core/src/package/mod.rs | `impl Debug for Package` | equivalent | Debug の出力は動作に効かない |
| crates/ppew-core/src/package/mod.rs | `open_package_bytes`（`archive.len() > limits.max_parts`） | equivalent | `==` にしても手前の宣言項目数の `>` が先に止める |
| crates/ppew-core/src/package/path.rs | 部品名の検査（`s == "."`・`s == ".."`） | equivalent | `ends_with('.')` と重複する |
| crates/ppew-core/src/chart/mod.rs | `category_chart`（積み上げの `v >= 0.0`） | equivalent | 反転しても正と負の累計の役が入れ替わるだけで、出力は同じ |
| crates/ppew-core/src/chart/mod.rs | `value_range`（`*v > 0.0`・`*v < 0.0`） | equivalent | 境界を `>=`/`<=` にしても 0 を足すだけ |
| crates/ppew-core/src/chart/mod.rs | `legend`（文字の枠の幅 `iw - sq - 4.0`） | equivalent | 左寄せ・折り返しなしなので枠の幅は文字の位置に効かない |
| crates/ppew-core/src/layout/caret.rs | `selection_rects`（`from < to`） | equivalent | from == to の選択は parley が四角形を返さない |
| crates/ppew-core/src/layout/caret.rs | `move_lines`（`c.height / 2.0`） | equivalent | c.y は行の上端で行の高さは 2pt 超なので、`%` にしても同じ行の中に収まる |
| crates/ppew-core/src/layout/caret.rs | `move_lines`（`mid < bottom`） | equivalent | mid は行の中央なので下端ちょうどにならない |
| crates/ppew-core/src/layout/caret.rs | `move_lines`（`delta < 0`） | equivalent | delta == 0 で範囲外になるのは行が無いときだけで、先頭も末尾も同じ位置 |
| crates/ppew-wml/src/formats.rs | `load_markdown_with_blocks`（`Options` の `\|`） | equivalent | 別々のビットなので `^` でも同じ値 |
| crates/ppew-ooxml/src/chart.rs | `find_chart_value`（`f_text.clear()` の分岐） | equivalent | f_text は End の `mem::take` で毎回空になる |
| crates/ppew-ooxml/src/chart.rs | `replace_cell`（`Event::Start(e) if found.is_some()`） | equivalent | 通しても、セルを見つけた時点で depth を 1 に戻す |
| crates/ppew-ooxml/src/chart.rs | `replace_cell`（`Event::Empty(e) if found.is_some()`） | equivalent | セルの外に f は無い |
| crates/ppew-wml/src/revisions.rs | `t_insert`・`tracked_paste`（挿入の中かの `m.start < at` の `<=`） | equivalent | 範囲のある印は入れた分だけ後ろへずれ、空の印はもう一方の条件で外れる |
| crates/ppew-wml/src/legacy.rs | `Cx::list`（`depth > 32`） | equivalent | 深さ 32 では項目の中身も入れ子も読まないので出力は同じ |
| crates/ppew-wml/src/revisions.rs | `t_format`（前の印の `m.start < m.end`） | equivalent | 空の印は他の条件で効かない |
| crates/ppew-ooxml/src/ppt/mod.rs | `load_ppt`（`PptError::Encrypted`） | untested | 暗号化 .ppt の見本が無い |
| crates/ppew-ooxml/src/ppt/mod.rs | スライドの組み立て（`source: SourceRef::default()`） | equivalent | `..Slide::default()` があるので欄を消しても同じ |
| crates/ppew-ooxml/src/ppt/mod.rs | 図形の変換（旗の `FSP_DELETED \| ...`） | equivalent | ビットが重ならないので `\|` と `^` は同じ |
| crates/ppew-ooxml/src/ppt/text.rs | 段落の組み立て（区切りの `start < c && c < end`） | equivalent | `<=` で増える区切りは空のランになり、後の `retain` で消える |
| crates/ppew-core/src/edit/table_edit.rs | `blocks_of`（はみ出しの `\|\|`） | equivalent | `&&` にしても、はみ出した側は直後の `get(..)?` で `None` になる |
| crates/ppew-core/src/edit/table_edit.rs | `Grid::delete_row`（`b.r > r`） | equivalent | `b.r == r` は手前の分岐で済んでいるので `>=` と同じ |
| crates/ppew-core/src/edit/text_edit.rs | `format_op`（`from > to \|\| to > len`） | equivalent | どちらか片方だけ成り立つときも `split_runs` の末尾の検査が BadOffset を返す |
| crates/ppew-ooxml/src/chart.rs | `find_chart_value`（Text・GeneralRef の条件の `&&`→`\|\|`、`stack.len() - 1`→`/ 1`） | equivalent | 余分な文字は値の f の始まりで消える。末尾の f は numRef の判定に効かない |
| crates/ppew-core/src/search/mod.rs | `replace_ranges`（`s < e`→`<=`） | equivalent | 始まり < 終わりなので s <= e は常に成り立ち、s == e の空の置き換えは何も変えない |
| crates/ppew-slides/src/slideshow/presenter.rs | `Presenter::ensure_notes`・`key_down`・`render` の `!ended` | untested | GPUI の Context・Window が要り、ウィンドウなしで動かせない（手動確認待ち。サイズ計算は純関数でテスト済み） |
| crates/ppew-slides/src/slideshow/clock.rs | Windows 版・その他の環境用の `local_hm_at` | untested | OS の時計で、macOS・Linux の検査では build されない |
| crates/ppew-slides/src/slideshow/view.rs | `paint`（座標は `layer_boxes` に出してテスト済み）と `Slideshow::slide` の canvas コールバック（`n == 0`） | untested | GPUI の Window が要る（gpui test-support が dev-deps に無い）。手動確認待ち |
| crates/ppew-slides/src/viewer/animation.rs | `Viewer::add_animation`・`delete_animation`・`move_animation`・`tweak_animation` と `*_selected` | untested | GPUI の Context が要る転送だけ（Op は `animation_panel::*_op`、対象の決定は `last_effect_target`・`shape_id_of` でテスト済み） |
| crates/ppew-slides/src/viewer/palette.rs | `Viewer::run_command` | untested | GPUI の Window・Context が要るコマンドの振り分けだけ（可否は `cp::available`、各操作は個別にテスト済み） |
| crates/ppew-slides/src/media_backend.rs | macOS の `Player::open`・`paint_frame` の AVFoundation の配線 | untested | 実機の主スレッドと動画ファイルが要る。手動確認待ち |
| crates/ppew-slides/src/media_playback.rs | `Session::open`（一時ファイルと再生器の作成） | untested | 実際の Package と AVPlayer が要る。手動確認待ち |
| crates/ppew-slides/src/slideshow/view.rs | `Slideshow::media_overlay` の canvas コールバック | untested | GPUI の Window と動画が要る。位置は `item_box` でテスト済み |
| crates/ppew-sml/src/save.rs | `patch_cell`（`<sheetData>` の後の探し始め `sd_tag_end + 1`） | equivalent | `- 1`・`* 1` にしても探し始めが `>` かその1つ前になるだけで、そこから `<row ` は始まらない |
| crates/ppew-sml/src/save.rs | `patch_cell`（`patch_in_row` に渡す `tag_end + 1`） | equivalent | 探し始めを `>` やその1つ前にしても、そこから `<c ` は始まらない |
| crates/ppew-sml/src/save.rs | `save_preserving`（`fixed != xml`） | equivalent | fmt_sheets は layout に入るので touched は既に true |
| crates/ppew-sml/src/save.rs | `patch_cells`（行を探す `s < sd_end`） | equivalent | sd_end は `</sheetData>` の位置で、そこから `<row ` は始まらない |
| crates/ppew-sml/src/edit/clipboard.rs | `run_paste`（切り取りの数式の直しの `\|\|` 2つ） | equivalent | 元の範囲と貼り付け先の数式セルは全部計画にあり、計画はその外に無い |
| crates/ppew-sml/src/edit/clipboard.rs | `paste_text_edit`（`h == 0 \|\| w == 0`） | equivalent | parse_tsv は空の入力で0行、各行は値が1つ以上 |
| crates/ppew-wml/src/outline_move.rs | `move_section`（`to > e`） | equivalent | `to == e` は手前で断るので `>=` と同じ |

## M10 の検査（SL-M10-11、2026-11-23、範囲 `git diff 27f4769..HEAD -- crates`、`--jobs 1`、結果 /private/tmp/claude-501/mut4/）

印を外した後の印なし missed: ppew-ooxml 2（save_pml/animation.rs:66 `>`）、ppew-core 4（layout/mod.rs:263 の `-l * full.width`、layout/animation.rs:159 `>`）、ppew-slides 74（media_backend.rs 17、media_playback.rs 27、slideshow/view.rs 28、open.rs 1。viewer.rs の2件は対象外）。印で外したのは media_backend.rs:52 と media_playback.rs:225 の2件（`untested`）。担当に振り分け済み（リードの報告参照）。印の足し方は上の手順に従う。

### SL-M10-11u（M10 の印なし missed の処理、2026-11-23）

純関数に切り出してテストで殺したもの: `slide_point`・`link_at`・`update_media`・`media_overlay` の座標と条件（`screen_to_slide`・`link_on`・`media_slide`・`stage_still`・`wants_frame`・`caption_box`・`key_kind`）、`Session::open` の書き出し（`stage_file`・`within_limit`）、`Session::dir`・`click`・`poll`（busy）・`restart`・`drop`・`create_private_dir`、`is_ended`、`AnimationTruncated` の文言。残りは `untested`:

| ファイル | 対象 | 印 | 理由 |
|---|---|---|---|
| crates/ppew-slides/src/media_backend.rs | macOS の `Player::play`・`pause`・`rewind`・`paint_frame`・`Drop`・`health` の `status() == Failed` | untested | AVPlayer（実機の主スレッドと動画）が要る。手動確認待ち |
| crates/ppew-slides/src/media_backend.rs | `none::Player` の `play`・`pause`・`rewind`・`health`・`paint_frame` | untested | 作れない型（Infallible）なので呼べない。`open` が常に `None` なのは Linux・Windows でだけ走るテストで固定 |
| crates/ppew-slides/src/media_playback.rs | `Item::player_mut`・`Session::items_mut` | untested | 再生器（AVPlayer）が作れる環境でしか中身が出ない。手動確認待ち |
| crates/ppew-slides/src/slideshow/view.rs | `key` の TogglePlay の腕・`media_overlay` の caption 表示 | untested | GPUI の Context・Window が要る振り分け（キー対応は `key_kind`、文言は `caption` でテスト済み）。手動確認待ち |
| crates/ppew-slides/src/media_playback.rs | `Session::restart` の `is_none() && !open` の `&&`→`\|\|`、`Session::poll` の Failed・Ended の腕 | untested | 再生器が既にある状態（AVPlayer）が要る |
| crates/ppew-slides/src/slideshow/view.rs | `Slideshow::prepare`・`ensure`・`advance`・`mouse_down`・`slide_point`・`link_at`・`key`・`update_media`・`media_overlay`・`render` の転送・振り分け | untested | GPUI の Window・Context が要る。条件・座標・キーの対応は純関数でテスト済み |

### SL-M10-11u2（2026-11-23）

| ファイル | 対象 | 印 | 理由 |
|---|---|---|---|
| crates/ppew-slides/src/viewer.rs | `Viewer::start_show`・`start_presenter`（`WindowOptions` の window_bounds・display_id・focus を含む） | untested | GPUI の Window・Context の配線だけ（`Show::new`・`begin_show` は別にテスト済み） |
| crates/ppew-slides/src/media_backend.rs | `none::Player::open` | untested | ほかの OS 専用。`None` を返すことは Linux・Windows のテストで固定 |

`Session::open` の `kind == Video` は純関数 `is_video` に出してテストで殺した。

## Sheets

| ファイル | 対象 | 区分 | 理由 |
|---|---|---|---|
| crates/ppew-sheets/src/main.rs | `main` | untested | GPUI のウィンドウ配線だけ（ほかの関数は下の `SheetsApp` の行） |
| crates/ppew-sheets/src/grid.rs | `CellSource::merges` の既定（`&[]`） | equivalent | `Vec::leak(Vec::new())` も同じ空のスライス |
| crates/ppew-sheets/src/grid.rs | `follow`（`GridState::select` から切り出し。`abs + size > …` の `>`→`>=`） | equivalent | 等しいとき `top + rh - bh`（`left + cw - bw`）は今の scroll と同じ。同じ行の `+` の変異はテストで捕まえる |
| crates/ppew-sheets/src/ui_layout.rs | `format_number`（`n < 0.0`→`<=`） | equivalent | 増えるのは n が 0 か -0 のときだけで、そのとき out は "0" なので `out != "0"` が止める |
| crates/ppew-sheets/src/recent.rs | `app_dir`・`load`・`record` | untested | 本物の環境変数・ユーザーの設定フォルダを使う入口だけ。中身は `app_dir_with`・`load_from`・`record_in` で一時フォルダと差し替えた環境変数でテスト済み |
| crates/ppew-sheets/src/main.rs | `SheetsApp::{viewport,open,prompt_open,export_pdf,key_down,mouse_down,mouse_move,mouse_up,scroll,start_screen,editor,render}`・`impl EntityInputHandler for SheetsApp` の各関数・`caret`・`current_pane`・`pane_key`・`press_editor`・`drag_editor`・`popup`・`SheetsApp::{run_format,open_field,field_box,format_panel}`・`SheetsApp::run_structure`・`SheetsApp::{click_tab,drop_tab,sheet_op,run_paste,book_op,grid_op,toggle_palette,run_command}`・`palette_view`・`cond_section`・`cf_form`・`valid_section`・`dv_form`・`swatch_row`・`list_menu`・`find_section`・`grid_button`・`paste_button`・`op_button`・`check_button`・`sort_section`・`filter_section`・`input_children`・`DraggedTab::render`・`SheetsApp::{toggle_reader,panel_open,chart_layer,pivot_section,chart_section}`・`chart_outline`・`pivot_button`・`pivot_chip`・`pivot_pick`・`DraggedField::render`・`chart_frame`・`reader`・`struct_button`・`cmd_button`・`swatch`・`cmd_swatch`・`mixed_hint`・`grid_cells`・`edge`・`main`（印は各関数の直前。SH-M2-12・SH-M3-2 で計算を `sheet_view.rs` に切り出した） | untested | Window・Context・イベント・選択画面・cx.notify が要る GPUI の配線だけ。計算は sheet_view.rs でテスト済み: 描き方の計画（座標・可視範囲・罫線・はみ出しと描く順・データバー・選択の塗り・見出し）は `plan_grid`、キーの対応は `cell_key`、編集の状態と移動は `Book::{key,click_cell,plan,edit_bounds}` ほか、書式の操作・押された状態・混在は `format_panel.rs`、縦の配置・行の自動の高さは `render_format.rs` の `text_top`・`text_lines`・`grow_rows`、F6 の順は `Pane::next`・`Book::pane_step`、行・列の操作・境目の当たり判定とドラッグは `structure.rs`（`StructCmd`・`hit_border`）と `Book::{begin_resize,drag_resize,end_resize}`、見出しの当たり判定と列・行全体の選択は `GridState::hit_head`・`Book::{click_head,drag_head}`、数式の参照の選択・F4・候補は `formula_input.rs` と `Book::{pick_click,pick_drag,end_pick_drag}` ほか、座標の換算は `to_grid`、ホイールの向きは `wheel_scroll`、ドラッグの継続は `keep_dragging`、シートの切り替え・空の判定・タブは `Book`、シートタブの追加・削除・名前変更・並べ替えは `sheet_tabs.rs`、`Applied.sheets` の作り直しは `sheets_changed`、コピー貼り付けの決まり・点線の範囲は `clipboard.rs` と `GridPlan.copy_box`、オートフィルのつまみ・ドラッグ・⌘D/⌘R は `autofill.rs` と `GridPlan.{fill_handle,fill_box}`、並べ替え・フィルターの範囲の推定・見出しの判定・▼の当たり判定・条件の欄は `sort_filter.rs`、検索と置換の欄は `find_replace.rs`、枠の固定と固定のある座標の換算・当たり判定は `freeze.rs`・`grid.rs`、グラフの作成の範囲・既定の置き場所・当たり判定・つまみ・ドラッグの換算・選択のキーは `chart_edit.rs` と `Book::chart_sel` ほか、ピボットの当たり判定・箱・落とし先・Edit の組み立ては `pivot_ui.rs`、閲覧モードの許可・止める入口・入るときの片付けは `reader_mode.rs` と `Book::{accepts_text,reader}`、コマンド検索の一覧・使える状態・キーは `command_palette.rs`（`entries`・`Ctx::available`・`Book::palette_key`）、条件付き書式・入力規則の欄・▼・確定前の判定は `conditional_format.rs`・`validation.rs`（`Book::commit_checked`）、読み込みは `load`・`Book::from_parts`、PDF の書き出しの裏の仕事は `pdf_export.rs` の `PdfJob`（`pdf_job_runs_on_copy`、SH-M5-5s8）。寸法・畳み・合計は ui_layout.rs |
| crates/ppew-sheets/src/print_ui.rs | `SheetsApp::{open_print,print_section}` | untested | 印刷の設定の欄の GPUI の配線。変更は `Book::set_print`（window_tests::print_panel_sets_and_undoes）、選び方と範囲は `scale_choice`・`choose_scale`・`step_scale`・`area_of`（print_ui_*） |
| crates/ppew-sheets/src/save_view.rs・main.rs | `SheetsApp::{file_mut,file_opened,sync_edits,schedule_autosave,save_now,save_manual,save_as,save_as_command,start_watch,reload,overwrite,external_bar}`・`open_window`・`main`（SH-M5-3） | untested | 自動保存・控え・見張りの GPUI の配線（タイマー・裏の仕事・選択画面・on_open_urls）。決まりは autosave.rs の `autosave_atomic_*`・`external_change_*` と ppew-ui の files.rs でテスト済み（SH-M5-4e3: 保存の決まりは試験 csv_open::autosave_job_same_bytes_as_now・autosave_job_drops_copy_on_calc_stack で確かめる） |
| crates/ppew-sheets/src/main.rs・save_view.rs | `SheetsApp::{open,open_with,encoding_picker}`・`SheetsApp::reload` の読み直しの設定（SH-M5-3e2） | untested | 文字コードを選ぶ欄の GPUI の配線（クリック・裏の読み込み）。欄を出すか・選んだ設定・文言・読み直しの設定は csv_open.rs の `pick_after_error`・`EncodingPick::{options,message}`・`reopen_options`（`csv_open_pick_encoding_and_reopen`・`csv_open_replaced_not_overwritten`）でテスト済み |
| crates/ppew-sheets/src/main.rs | `disabled`・`on_bar`・`start_key`・`cancel_pick`・`list_menu` の track_scroll の配線（SH-M5-5u1） | untested | GPUI の焦点と描画の配線だけ。決まりは `csv_open::start_key`・`EncodingPick::step`・`Book::{ask_key,list_key,has_bar,has_external}`・`Pane::next` でテスト済み（`csv_open_start_and_picker_keys`・`validation_ask_keys`・`validation_list_keys`・`external_change_bar_in_f6_and_palette`） |
| crates/ppew-sheets/src/main.rs・save_view.rs | 開いた後の `overwrite_refusal` の配線・PDF 書き出しのエラーの腕・通知の帯の色、`SheetsApp::{file_opened,save_manual,save_now,save_as,overwrite,save_label,external_bar}` の中の止める理由の配線（SH-M5-5u5。既存の印の範囲） | untested | GPUI の配線だけ。決まりは `csv_open::overwrite_refusal`・`ui_layout::notice_is_error`・`Autosave::refused`・`OpenFile::can_overwrite`・`EncodingPick::message`・`Status::NoOverwrite` のラベルでテスト済み（SH-M5-4e3: 保存の決まりは試験 csv_open::autosave_job_same_bytes_as_now・autosave_job_drops_copy_on_calc_stack で確かめる） |
| crates/ppew-sheets/src/main.rs | `format_panel`（欄の振り分け）・`run_command` の `C::MoveSheet`（SH-M5-5u6） | untested | GPUI の配線だけ。出す欄は `Book::panel_plan`、移動は `Book::{can_move_sheet,move_sheet}` でテスト済み |
| crates/ppew-sheets/src/main.rs | `set_app_menus`（SH-M5-5u7） | untested | GPUI のメニューとキーの配線だけ（キーは `ui_layout::app_keys` でテスト済み） |
| crates/ppew-sheets/src/save_view.rs | `quit_all`・`close_active`・`finish_close`・`watch_close`・`request_close`・`close_action`・`resume_close`・`ask_close`・`flush_on_quit`（SH-M5-5u8） | untested | GPUI のウィンドウを閉じる・終了・問いの配線だけ。決まりは `Autosave::on_close`・`OpenFile::on_close`・`close_choice` でテスト済み（`autosave_close_*`） |
| crates/ppew-sheets/src/save_view.rs・main.rs | `open_after_leave`・`note_saving`、`request_close`・`ask_close`・`reload`・`finish_close`・`open` の開く・読み直すの配線（SH-M5-5u8b） | untested | GPUI の配線だけ。決まりは `Leave::{wins_over,action,prompt}`・`saving_notice` でテスト済み（`autosave_leave_*`） |
| crates/ppew-ui/src/crash.rs | `install_panic_hook`（SH-M5-5s5） | untested | プロセス全体の hook なので、テストで入れると他のテストの失敗の表示を消す。文言は `panic_text` でテスト済み |
| crates/ppew-slides/src/viewer/save.rs・autosave.rs | `save_as_then`・`reload`・`can_overwrite`・`overwrite`・`external_bar`、`make_backup`（SH-M5-2b） | untested | GPUI の配線とファイルの写しだけ。決まりは `external::{can_overwrite,backup_for_overwrite,overwrite,reload_choice}` でテスト済み |
| crates/ppew-sheets/src/autosave.rs | `backup_dir`・`make_backup` | untested | 本物の環境変数・控えフォルダを使う入口だけ（中身は `backup_in`・`recent::app_dir_with` でテスト済み） |
| crates/ppew-ui/src/files.rs | `sync_parent` | untested | フォルダの fsync。結果を外から確かめられない |
| crates/ppew-ui/src/canvas/paint.rs | `FontRegistry::resolve`・`PreparedSlide::new`・`color`・`bounds`・`build`・`background`・`paint_slide`・`paint_layer`・`GpuiSink::masked`・`GpuiSink` の `fill`・`stroke`・`image`・`glyphs` | untested | GPUI の Window／TextSystem が要る（SH-M4-1g で ppew-slides から移した。Slides と Sheets が共用）。変換・切り抜きは canvas/mod.rs の `walk` のテスト、画像の判定と控えは `image_format`・`FontRegistry::images` のテストで確かめ済み。手動確認待ち |
| crates/ppew-sheets/src/chart_paint.rs | `bounds`・`paint` | untested | GPUI の Window に描くだけ（中身は ppew-ui の canvas。SH-M4-1g で写しを消した）。位置・切り抜きは chart_render.rs、px の換算は chart_render.rs の `chart_list_fills_its_frame_at_px_scale` でテスト済み |
| crates/ppew-sml/src/chart.rs | `range_numbers`（`n.is_finite()`） | equivalent | IronCalc の数値のセルに無限大・NaN は入らない（ファイルの 1e999・inf・NaN は 0、入力の 1e999 は文字、=1E308*10 は #NUM!）。`chart_render_infinite_cells_are_not_numbers` で固定 |
| crates/ppew-sml/src/save.rs | `save_preserving`（`dup` の `is_new &&` を `\|\|`） | equivalent | 足しただけのシートも固定を書き直すが、固定の無い空のシートは変わらない |
| crates/ppew-sml/src/save.rs | `save_preserving`（書いた後の読み直しの `map.changed \|\| !ops.is_empty()`） | untested | 読み直せないのは保存の不具合のときだけで、その入力を作れない |
| crates/ppew-sml/src/save.rs | `add_shared_followers`（早く戻る `\|\|` を `&&`） | equivalent | 直すセルか共有の式が無ければ何も足さない |
| crates/ppew-sml/src/chart_save.rs | `patch_chart`（`Some(l) if !now.legend`・`None if now.legend` を常に真） | equivalent | was は同じ XML から読んだ控えで was.legend は c:legend の有無そのもの。このブロックは was.legend != now.legend のときだけ通るので「凡例がある ⇔ now.legend が偽」が常に成り立つ |
| crates/ppew-ui/src/files.rs | `Status::label`（`cfg!(target_os = "macos")` の腕） | equivalent | macOS で回すと「→true」は同じ文言（「→false」は status_failed_label が捕まえる） |
| crates/ppew-ui/src/files.rs | `create_temp`（AlreadyExists の腕） | untested | 一時ファイルの名前が乱数なので衝突を起こせない。「→true」は等価（他の誤りも16回試した後に同じ誤りを返す） |

## Sheets M2 の検査（SH-M2-12、2026-11-24、範囲 `git diff 690ec67..HEAD -- crates/ppew-sml crates/ppew-sheets`、`-j 2 --timeout-multiplier 3`、途中で中止）

1462 件中 1412 件まで。caught 978 / missed 345 / unviable 78 / timeout 11。印の突き合わせ（印の次の行を外す）は**未実施**で、印なし missed の確定は次回。ファイル別 missed: sheets main.rs 122（GPUI の画面配線が大半の見込み＝untested 候補）、pdf_export.rs 69、sml save.rs 22、sheets grid.rs 22・book.rs 22・bin/sheets-bench-open.rs 17、sml guard.rs 14、sheets theme.rs 14・render_format.rs 11、sml lib.rs 9・csv.rs 8、sheets recent.rs 8、sml print.rs 4・style.rs 2、ui_layout.rs 1。担当: ppew-sml は sheets-engine、ppew-sheets は sheets-ui。結果は scratchpad の `mut/mutants.out/missed.txt`（リポジトリ外）。再開は同じ引数に `--iterate` を足す。

**ppew-sml 分（2026-11-26、`-p ppew-sml --in-diff target/mut/sh-m2.diff -j 2 --timeout-multiplier 3`、632 件・46分）**: caught 513 / missed 87 / unviable 25 / timeout 7。ppew-sml には `mutants:` の印が0件なので、missed 87 件はすべて印なし（一覧は `target/mut/sml/unmarked.txt`）。ファイル別: save.rs 24（refresh_formula_values・patch_cell・patch_in_row の位置計算）、xls.rs 23（import の上限判定と件数の加算）、guard.rs 14（check_formula・scan_sheet の文字列内判定・上限・実体参照）、lib.rs 10（classify・in_grid・cell_text の型別の腕）、csv.rs 7（区切りの推定・上限判定・save_csv の型別の腕）、style.rs 5、print.rs 4。timeout 7 件は読み込みループの `Event::Eof` の腕の削除（無限ループ＝検出扱いでよい）5件と save.rs:307・351 の `+`→`-`。担当: sheets-engine。

**ppew-sheets 分（2026-11-26、範囲は main.rs と `src/bin/**` を除く、`-p ppew-sheets --in-diff target/mut/sheets.diff -e crates/ppew-sheets/src/main.rs -j 2`、差分は `git diff 690ec67..HEAD -- crates/ppew-sheets` を作り直したもの、662 件・28分）**: caught 475 / missed 147 / unviable 37 / timeout 3。`mutants:` の印は main.rs にしか無い（範囲外）ので、missed 147 件はすべて印なし（一覧は `target/mut/sheets/unmarked.txt`）。ファイル別: pdf_export.rs 69（page_shapes の座標・寸法の計算、text_body・plan・print_range、write_atomic）、book.rs 22（to_style の欄・SheetGrid::from_sheet の条件・rows/cols/input）、grid.rs 22（move_sel・select・hit_test の境界、DemoSource::style）、theme.rs 14（rgb_const のビット演算）、render_format.rs 11（luminance・contrast・overflow_cols）、recent.rs 8（app_dir・parse・load・record）、ui_layout.rs 1（format_number の `<`）。timeout 3 件は pdf_export.rs:163・165（page_breaks の加算）と render_format.rs:83:53（overflow_cols の `&&`→`||`）＝無限ループで検出扱い。担当: sheets-ui。

**ppew-sheets main.rs 分（2026-11-26、`CARGO_BUILD_JOBS=2 cargo mutants -p ppew-sheets --in-diff target/mut/sheets.diff -f crates/ppew-sheets/src/main.rs -j 2`、`--timeout-multiplier` なし、145 件・7分39秒）**: caught 9 / missed 122 / unviable 14 / timeout 0（missed 122 は中止した回の main.rs 122 と同数）。印の突き合わせ: main.rs の印7件（118・368・380・404・572・876・895 行）は、どれも直後が `///` の説明・`impl SheetsApp {`・関数の宣言の行で、missed は関数の本体の行に出るため、「印の次の行」の読みでは**外れるものが0件**。missed 122 件はすべて `target/mut/main/unmarked.txt`（関数名つき）に残した。印を関数全体に掛かると読むと 65 件（grid_cells 57・merge_end 4・main 4）が外れて 57 件、さらに 118 行の印を `impl SheetsApp`（119〜366 行）全体に掛かると読むと 46 件（viewport 9・key_down 8・mouse_move 7・mouse_down 5・open 4・switch_sheet 4・prompt_open 3・scroll 3・export_pdf 2・mouse_up 1）が外れて 11 件（editor 4・is_blank 3・Book::src 2・load 1・rgb_white 1）。印の範囲の読みはリードが決める（決まったら上の「grader の手順」2 に書き足す）。担当: sheets-ui。
| crates/ppew-sheets/src/save_view.rs | `refuse_open_unsaved`・`save_key`・`save_new`・`new_save_bytes` | untested | 保存先の選択画面とウィンドウの配線。判定は sheet_view・autosave の試験で（SH-M5-5u2b） |
| crates/ppew-sheets/src/main.rs | `new_command`・`start_new`・`new_book_action` | untested | GPUI のウィンドウを開く配線（SH-M5-5u2b） |
| crates/ppew-sml/src/edit.rs | `Workbook::apply`（結合以外で索引を消す `!`） | equivalent | 索引を使うのは結合だけ。`!` を消すと結合のたびに作り直すだけで結果は同じ（SH-M5-1m-b） |
| crates/ppew-sml/src/edit.rs | `Workbook::cells_in`（`r1 - r0 < 4_096`） | equivalent | どちらの枝も範囲の行を昇順に引く。分け目は速さだけ（SH-M5-1m-b） |
| crates/ppew-sml/src/edit.rs | `Workbook::open_col_styles`（重なりの `&&`→`\|\|`・`min < at`→`<=`） | equivalent | 重ならない列の端は `min < at <= max` で外れる。at == min は先頭の書式と同じで dedup で消える（SH-M5-1m-b） |
| crates/ppew-sml/src/edit.rs | `shrink_range`（`x2 > b`・`x1 < a` の境界） | equivalent | 境界に当たると両端とも消える範囲で、手前の `#REF!` の枝で返している（SH-M5-1m-b） |
| crates/ppew-ooxml/src/save_pml/shape.rs | `patch_ppr`（既定の段落の `line_spacing: 1.0` の欄の削除。SH-M5-1m-c） | equivalent | 既定の段落は新しい段落（fresh）のときだけ使い、行間を比べる条件は fresh で常に真 |
| crates/ppew-ooxml/src/save_pml/shape.rs | `Writer::rebuild_tree`（`s.source.path.len() > n` の `>`→`>=`。SH-M5-1m-c） | equivalent | 長さ n の path は `get(n)` が None なので同じ。同じ行の `&&`・`<`・`==` は `rebuild_tree_*` で捕まえる |
| crates/ppew-ooxml/src/save_pml/shape.rs | `Writer::rebuild_tree`（`cross && !part.is_empty()` の `&&`→`\|\|`。SH-M5-1m-c） | equivalent | src_doc（祖先）は cross のときの remap にしか使わない。`!` の削除は `rebuild_tree_from_another_part_declares_namespaces` で捕まえる |
| crates/ppew-ooxml/src/save_pml/shape.rs | `Writer::patch_shape`（画像の腕の `bp != np` を常に真。SH-M5-1m-c） | equivalent | 同じ画像なら patch_picture の条件はどれも偽で何も書かない。`!=`→`==`・常に偽は `patch_shape_touches_only_what_changed` で捕まえる |
| crates/ppew-sml/src/layout_save.rs | `patch_cols`（`None if !out.is_empty()` を常に真） | equivalent | 変えた片が1つ以上あるときだけここへ来て、どの片も out に書くので out は空にならない（SH-M5-1m-a） |
| crates/ppew-sml/src/layout_save.rs | `patch_rows`（`s < sd_end` を `<=`） | equivalent | sd_end は `</sheetData>` の位置で、そこから `<row ` は始まらない（SH-M5-1m-a） |
| crates/ppew-sml/src/cond_save.rs | `fix_cond`（挿す位置の `**n != "conditionalFormatting"` を `==`） | equivalent | after に conditionalFormatting が混ざるだけで、この枝はシート直下にその要素が無いときだけ通る（SH-M5-1m-a） |
| crates/ppew-sml/src/view_save.rs | `fix_validations`（`Some(r) if bad == 0` を常に真） | equivalent | 1つの dataValidation の文字を読むと、読めた規則か bad のどちらか1つだけが立つ（SH-M5-1m-a） |
| crates/ppew-sml/src/view_save.rs | `fix_validations`（`None if n == 0` を常に偽） | equivalent | 本体が無く n == 0 なのは今の規則が x14 の元の規則と同じときで、並べ替えの操作が無いので規則は開いた時と同じ＝保存はここを呼ばない（SH-M5-1m-a） |
| crates/ppew-sml/src/edit/clipboard.rs | `Workbook::run_paste`（切り取りで数式を直す所の1つ目の `\|\|`→`&&`） | equivalent | 計画にある位置は元の範囲か貼り付け先だけで、元の範囲のセルはすべて計画にあるので `(計画 && 元) \|\| 先` と同じ（SH-M5-1m-g） |
| crates/ppew-sml/src/edit/wide.rs | `Workbook::may_go_wide`（常に真） | equivalent | 長方形が無ければ前後の処理は何もせず、`run` と同じ結果を返す。分け目は速さだけ（SH-M5-1m-g） |
| crates/ppew-sml/src/edit/wide.rs | `Workbook::wide_plan`（列の書式の重なり `a <= range.3 && b >= range.1` の `&&`→`\|\|`） | equivalent | 範囲に重ならない列の書式の切れ目は範囲の外か左端で、範囲の中の片を切らない。`<=`・`>=` の変異は `mut_1m_g_column_style_inside_range_splits_wide` で捕まえる（SH-M5-1m-g） |
| crates/ppew-sml/src/save.rs | `patch_cells`（`</row>` を探す `e < sd_end` を `<=`） | equivalent | sd_end は `</sheetData>` の位置で、そこから `</row>` は始まらない（SH-M5-1m-f） |
| crates/ppew-sml/src/save.rs | `patch_in_row`（`<c ` の `s < to`・`</c>` の `e < to` を `<=`） | equivalent | to は行の末尾の `</row>` の位置で、そこから `<c `・`</c>` は始まらない（SH-M5-1m-f） |
| crates/ppew-sml/src/sheet_save.rs | `rename_formulas`（中身の始まり `tag_end + 1` を `* 1`） | equivalent | raw の頭に `>` が付くだけで、`<` の有無もシート名の一致も変わらない。`- 1` は `mut_rename_formulas_positions` で捕まえる（SH-M5-1m-f） |
| crates/ppew-sml/src/struct_save.rs | `rewrite_formulas`（元の式のセルが消えたときの `g.0 \|=` を `&=`） | equivalent | 消える（None）のは操作したシートだけで、そのとき残る従うセルは structured で必ず g.0 を真にする（残らなければほどく物が無い）（SH-M5-1m-f） |
| crates/ppew-sml/src/edit/sort_filter.rs | `run_sort`（`None if ws.cell(dr, c).is_none()` を常に偽） | equivalent | 空の行き先を Remove しても空のままで、commit_plan が変わらないセルとして控えから外す（SH-M5-1m-e） |
| crates/ppew-sml/src/edit/sort_filter.rs | `run_filter`（`Edit::ClearAutoFilter` の腕を消す） | equivalent | `_ => None` に落ち、フィルターが無ければ `new == snap.filter` で同じく何もせず返る（SH-M5-1m-e） |
| crates/ppew-sml/src/chart_save.rs | `axis_titles`（`!start && name.is_none()` の `!` を消す） | equivalent | 対の無い終了タグは quick_xml が Err にするので、End で stack が空にならない（SH-M5-1m-e） |
| crates/ppew-sml/src/chart_save.rs | `chart_rid`（`a.idx + 1` を `*`） | equivalent | アンカー自身から見るだけで、アンカーの名前は chart・Fallback でない（SH-M5-1m-e） |
| crates/ppew-sml/src/round.rs | `round_for_format`（2 セクションの `v < 0.0` を `<=`） | equivalent | 増えるのは v == 0 だけで、0 はどのセクションでも丸めが 0 になり元の v を返す（SH-M5-1m-h） |
| crates/ppew-sml/src/round.rs | `round_for_format`（3・4 セクションの `v < 0.0` を `<=`） | equivalent | 同上（SH-M5-1m-h） |
| crates/ppew-sml/src/round.rs | `round_for_format`（3・4 セクションの `v == 0.0` を常に偽） | equivalent | v == 0 がセクション 0 に行っても元の v を返す（SH-M5-1m-h） |
| crates/ppew-sml/src/round.rs | `round_half_away`（符号の `v < 0.0` を `<=`） | equivalent | v == 0 は r == 0 で、-0.0 == 0.0 なので元の v を返す（SH-M5-1m-h） |
| crates/ppew-sml/src/edit/autofill.rs | `month_step`（月数の `- 1` を `+ 1`・`/ 1`） | equivalent | 全部の月が同じだけずれ、使うのは差だけ（SH-M5-1m-h） |
| crates/ppew-sml/src/edit/autofill.rs | `run_autofill`（向きの6つの枝の `>`・`<` を `>=`・`<=`） | equivalent | 増えるのは to == from だけで、手前で返している（SH-M5-1m-h） |
| crates/ppew-sml/src/edit/autofill.rs | `run_autofill`（連続の切れ目の `s < n` を `<=`） | equivalent | s == n の回は `take(n + 1).skip(n)` が空で何も変えない（SH-M5-1m-h） |
| crates/ppew-sml/src/edit/find.rs | `Pattern::spans`（`Some(e) if e > i` を `true`・`>=`） | equivalent | i < t.len() で一致があれば e > i（空に一致するのは `*` だけの検索語で、末尾まで伸びる）（SH-M5-1m-i） |
| crates/ppew-sml/src/edit/find.rs | `find_next`（`k < n`・`k < w` を `<=`、`k > n`・`k > w` を `>=`） | equivalent | 同じキーは同じセルなので置き換えても結果は同じ。同じ行の `==` はテストで殺す（SH-M5-1m-i） |
| crates/ppew-ooxml/src/pml/mod.rs | `saturate`（`v < 0` を `<=`） | equivalent | 違うのは v == 0 だけで、0 は i64 に収まるので使われない。同じ行の `==`・`>` はテストで殺す（SH-M5-1m-j） |
| crates/ppew-ooxml/src/save.rs | `sync_parent`（関数全体） | untested | 親フォルダの fsync は電源断のあとにしか効かず、テストで観測できない（SH-M5-1m-k。1m-l で印を `#[cfg(unix)]` の後・`fn` の直前へ移した。`delete !` も開くフォルダが変わるだけで観測できない） |
| crates/ppew-ooxml/src/save_pml/mod.rs | `fix_sections`（直前のスライドの区分けを探す `*i == p`） | equivalent | 割り当て済みの区分けはどれも prev 以下なので、どれを見つけても `.max(prev)` で prev になる（SH-M5-1m-k） |
| crates/ppew-pdfcore/src/load/counted.rs | `load`（`Reconstructed \|\| Encrypt` の `\|\|`） | equivalent | `Reconstructed` だけなら強制の作り直しは自動の作り直しと同じ関数で同じ文書。`Encrypt` だけ（パスワード待ち）なら lopdf は読めない物を読み飛ばし（reader.rs `should_rebuild`）作り直しても木は得られず、失敗は捨てて同じ読み直しを返す。前提は `a_locked_file_has_nothing_to_rebuild` で固定 |
| crates/ppew-pdfcore/src/load/mod.rs | `open_hayro`（`PasswordProtected` の腕） | untested | 守りの腕。`/Encrypt` を #xx で書いても・xref ストリームや追記の trailer にだけ置いても、手前の `before_hayro` が先に `Password` にするので届かない（`encrypt_cannot_hide_from_the_scan` で固定） |
| crates/ppew-pdfcore/src/load/scan.rs | `decode`（zlib 見出しの `cmf << 8 \| flg`） | equivalent | `cmf << 8` は上位 8 ビット、`flg` は u8 を広げた値で下位 8 ビットだけ。重ならないので `\|` と `^` は同じ |
| crates/ppew-pdfcore/src/load/scan.rs | `ascii85`（`flush` の `*digits > 1`） | equivalent | `digits == 1` は 1 つ上の `if` で返すので、届く値は 0 か 2 以上。`>` と `>=` は同じ答え |
| crates/ppew-pdfcore/src/load/scan.rs | `raw`（最後の endstream の探し `w == END`） | equivalent | hayro-syntax の stream.rs は endstream を必ず要り（332・356・350 行）、手前から始まるストリームの最初の endstream は切り取りの内側にある。先から始まる物はどちらでも読めない。切るのは探し直しを減らすだけ。lopdf（`count_values` の経路）も endstream の無い ObjStm は読まない（相互参照が正しくても作り直しでも。`lopdf_cannot_read_an_unterminated_object_stream` で固定） |
| crates/ppew-pdfcore/src/load/scan.rs | `tokens`（`last_end` の探し `w == END`・`at == start && last_end…` の `&&`） | equivalent | `last_end` が偽でも変異は `end` が 0 で何も数えず飛ばさず、元と同じく本体を普通に数える（数え漏れ無し。境目は `unskipped_body_values_are_counted`）。`at` は始まりを飛び越えない。変わるのは深さ等の状態の戻しだけで、数には効かない |
| crates/ppew-pdfcore/src/load/scan.rs | `tokens`（`stop > at`） | equivalent | `stop == at` で `continue` しても `body` は空にしてあり、同じ処理を 1 回余分に回すだけ（無限ループにならない） |
| crates/ppew-pdfcore/src/render/mod.rs | `size_of`（`scale > 0.0` の `>=`） | equivalent | 倍率0では幅も高さも0になり、後の `ok`（1以上）が落として同じ `Invalid` |
| crates/ppew-pdfcore/src/sign/mod.rs | `sign`（ByteRange の `at = p + 10`） | equivalent | 置き換えた `p` の10バイトは本物の値に上書き済みなので、`p - 10` から探しても次の `9999999999` は同じ所 |
| crates/ppew-pdfcore/src/sign/mod.rs | `sign`（`der.len() > CAPACITY` の `>=`） | untested | 署名がちょうど CAPACITY バイトのときだけ違い、その長さの証明書を作れない（`==` は `signature_too_big_for_the_container` で固定） |
| crates/ppew-pdfcore/src/sign/verify.rs | `der_prefix`（`l < 0x80`・`n == 0 \|\| n > 4`） | equivalent | 変異で通る極端に短い・不定長・5バイト以上の長さは、後の DER の読みで必ず落ち同じ「確認できない」。4バイト長は 16 MiB 以上で上限に届かない |
| crates/ppew-pdfcore/src/sign/verify.rs | `der_prefix`（`2 + n` の `2 * n`） | untested | n = 2（256〜65535 バイト）だけ同じ。1・3 バイト長の CMS は自作では作れない |
| crates/ppew-pdfcore/src/sign/verify.rs | `der_prefix`（`(a << 8) \| x` の `^`） | equivalent | `a << 8` の下位 8 ビットは 0、`x` は 8 ビットで重ならない |
| crates/ppew-pdfcore/src/sign/verify.rs | `check`（署名者の証明書を探す `issuer && serial` の `\|\|`） | untested | 自作の署名では署名者の証明書が鎖の先頭で、先頭より前に発行者か番号だけ同じ証明書がある署名を作れない |
| crates/ppew-pdfcore/src/model.rs | `Model::empty`（`Default::default()` への置換） | equivalent | `empty` の本体が `Self::default()` で、置換後と同一 |
| crates/ppew-pdfcore/src/save/mod.rs | `stamp_appearance`（`em > 0` を `>=`） | equivalent | 増えるのは em == 0（全文字の送り幅が 0）だけ。`>=` は `w*0.85*1000/0 = inf` と `h*0.5` の min、元は `h` と `h*0.5` の min で、どちらも `h*0.5`（PD-M3-2g-b） |
| crates/ppew-pdfcore/src/save/mod.rs | `shape_appearance`（`wing` の `0.5 * sign` を `/`） | equivalent | `wing` を呼ぶのは `1.0` と `-1.0` だけで、±1 では `0.5 / sign` と `0.5 * sign` が同じ値（PD-M3-2g-c） |
| crates/ppew-pdfcore/src/save/image.rs | `jpeg`（区画の長さ・高さ・幅の `<< 8 \| x` の `^`） | equivalent | `<< 8` の下位 8 ビットは 0、`x` は 8 ビットで重ならない（PD-M4-3e-a） |
| crates/ppew-pdfcore/src/pages.rs | `flatten`（子の深さ `depth + 1` の `*`） | equivalent | 手前の `open_lopdf` の下見が同じ木・同じ上限で先に `Nesting` にする（境目は `pages_nesting_limit_is_exact`）（PD-M4-3e-a） |
| crates/ppew-pdfcore/src/text_edit/mod.rs | `draw_glyph_run`（`big = size > 0.1`） | untested | 大きさがちょうど 0.1 pt になる行列は作れない（0.1 Tf は丸めで 0.1 を超える） |
| crates/ppew-pdfcore/src/text_edit/mod.rs | `draw_glyph_run`（`forward = a > 0.0`） | equivalent | a = 0 なら `b.abs() < 0.02 * a` が偽なので `>=` でも同じ |
| crates/ppew-pdfcore/src/text_edit/edit.rs | `advance_of`（`unit.abs() < 1e-6` の `<=`） | equivalent | `\|a\| >= 1e-4` なので unit が 1e-6 近くなら 2^-66 の倍数。1e-6 の f64 はそうでないのでちょうどにならない（PD-M4-3e） |
| crates/ppew-wml/src/save/body.rs | `run_rpr`（太字・斜体の `orig_v && !matches!` の `\|\|`） | equivalent | 読み込みの太字・斜体は同じ `val` の判定なので、要素があれば両辺が一致する |
| crates/ppew-wml/src/save/body.rs | `revision_runs_xml`（挿入の印の `a < m.end`） | equivalent | `<=` にしても a == m.end の空でない断片は `b <= m.end` で外れる |
| crates/ppew-wml/src/save/body.rs | `formatted_chars`（`r.text.is_empty() && r.note_ref.is_some()`） | equivalent | 比べる2つの段落は同じ承諾・却下で作り、空のランの並びが一致する |
| crates/ppew-wml/src/save/defs.rs | `styles_xml`（`Some(s) if s != o`） | equivalent | 同じスタイルを書き直しても何も置き換えない |
| crates/ppew-wml/src/save/parts.rs | `insert_el`（`rank(&k.name) > rank(name)`） | equivalent | 同じ順位は同じ名前の要素だけで、足すのは無いときだけ |
| crates/ppew-wml/src/save/comments.rs | `save_comments`（`range: o.range`） | equivalent | 読み込んだコメントの範囲を動かす操作が無い |
| crates/ppew-wml/src/save/comments.rs | `save_comments`（消したコメントを探す `c.source == o.source && c.id == o.id`） | equivalent | 残すコメントは両方が一致し、同じ id はまとめて消える |
| crates/ppew-wml/src/save/comments.rs | `save_comments`（`None if !new.is_empty()`） | equivalent | 部品が無ければ元のコメントも無く、新しいコメントが無ければ手前の一致で戻る |
| crates/ppew-sheets/src/clean_ui.rs | `check_box`・`clean_button`・`clean_section`・`clean_item` | untested | GPUI の要素とクリックの配線。選び方・直し方は `clean_ui_*` と window_tests の `clean_data_*` で |

**Sheets のセルの canvas 描画（2026-12-23、AC-029 の最適化）**

| ファイル | 関数 | 印 | 理由 |
|---|---|---|---|
| crates/ppew-sheets/src/cell_paint.rs | `paint`・`paint_cell`・`paint_text` | untested | GPUI の Window に塗るだけ（画面外の描画で前後14場面の画素一致を確認） |
| crates/ppew-sheets/src/precision_ui.rs ほか | 「正確に見せる」の印・右の欄・点の描画 | untested | GPUI の要素と描画。流れは window_tests、値は ppew-sml の precision テストで確認 |

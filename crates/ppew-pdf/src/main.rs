//! PPEW PDF の入口。引数のファイルを開いて1ページ目を出す（PD-M1-2c）。
#![cfg_attr(test, allow(clippy::disallowed_methods))]
// 配布版を Windows でダブルクリックしたとき、黒いコンソール窓を出さない。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod annot_summary;
mod annotate_ui;
mod attachments_ui;
mod autosave;
mod command_palette;
mod context_menu;
mod file_undo;
mod form_ui;
mod inspector;
#[cfg(test)]
mod keep_tests;
mod link_confirm;
mod merge_dialog;
mod navigation;
mod ocr_ui;
mod page_list;
mod page_view;
mod password_dialog;
mod peek;
mod preflight_ui;
mod reader_mode;
mod render_cache;
mod screen;
mod search_ui;
mod settings;
mod sign_cert_ui;
mod sign_ui;
mod signature_ui;
#[cfg(test)]
#[path = "../../ppew-ui/testkit/window.rs"]
mod testkit;
mod text_edit_ui;
mod text_select;
mod ui_layout;
mod versions_ui;
mod view_mode;
mod viewer;
#[cfg(test)]
mod window_tests;

use ppew_ui::line_input::with_caret;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use gpui::{
    App, Bounds, Context, ElementInputHandler, EntityInputHandler, ExternalPaths, FocusHandle,
    KeyDownEvent, MouseButton, ObjectFit, Pixels, ScrollEvent, UTF16Selection, Window,
    WindowBounds, WindowOptions, canvas, div, img, prelude::*, px, size,
};
use link_confirm::{Pending, Plan};
use navigation::{OutlineState, parse_page_input};
use password_dialog::{PasswordDialog, Submit};
use ppew_pdfcore::attachments::Attachment;
use ppew_pdfcore::model::Model;
use ppew_ui::files::{External, Stamp, Watcher};
use ppew_ui::line_input::LineInput;
use ppew_ui::print;
use ppew_ui::{button, shell, theme};
use screen::APP;
use search_ui::SearchState;
use ui_layout::{CommonKey, KeyRoute, LeftTab, Panels, WindowKey};
use view_mode::{wheel_zoom, zoom_in, zoom_out};
use viewer::{Job, Viewer};

const COPY_BLOCKED: &str = "この PDF は文字のコピーが許可されていません";
const TABLE_COPIED: &str = "表をコピーしました";
const TABLE_UNSURE: &str =
    "表をコピーしました。行や列がずれているかもしれません。貼った先で確かめてください";
const NOT_TABLE: &str = "選んだ所を表にできません。罫線か隙間で2列以上に分かれる所を選んでください";
const ERR_FIELD_HELD: &str = "入力中の欄は保存していません。直すか、Esc で取り消してください";
const ERR_NO_PATH: &str = "パスワード付きの PDF には、まだ注釈を保存できません";

enum State {
    NoFile,
    Loading,
    Ready(Box<Viewer>),
    /// パスワードが要る PDF。読んだバイト列と入力のダイアログ（PD-M2-5c）。
    Locked {
        data: Arc<Vec<u8>>,
        dialog: Box<PasswordDialog>,
    },
    Failed(&'static str),
}

/// 文字を打ち込む欄（同時に1つだけ）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    None,
    Search,
    Page,
    Password,
    /// ページ上のフォームの文字欄（PD-M3-3d）。
    Form,
    /// コマンド検索の入力欄（PD-M3-4b）。
    Palette,
    /// 署名の設定の入力欄（PD-M4-1b）。パスワードか名前かは `SignFlow` が持つ。
    Sign,
    /// 画面の署名の名前の入力欄（PD-M4-2b）。
    SigName,
    /// 分割の範囲・ページ数の入力欄（PD-M4-3d）。
    Merge,
    /// 段落の文字の入力欄（PD-M4-4b）。
    Text,
    /// 付箋・文字の注釈の本文の入力欄。
    AnnotText,
    /// 右パネルのメモ・太さ・濃さの入力欄。
    AnnotProp,
}

struct PdfApp {
    field: Field,
    search: SearchState,
    outline: OutlineState,
    page_input: LineInput,
    input_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    state: State,
    panels: Panels,
    tab: LeftTab,
    /// 開いている PDF のあるフォルダ（他のファイルを開く先の基準）。
    base_dir: Option<PathBuf>,
    actions: Vec<ppew_pdfcore::actions::ActionItem>,
    /// 添付の一覧。None は読み込み中。
    attachments: Option<Result<Vec<Attachment>, ppew_pdfcore::load::OpenError>>,
    save: attachments_ui::SaveState,
    focus: FocusHandle,
    /// ダイアログの箱（Tab をその中に留める）。
    modal_focus: FocusHandle,
    /// 道具バーで選んでいる種類。
    tool_tab: screen::ToolTab,
    /// 文書名のプルダウンを開いているかと、その焦点。
    file_menu: bool,
    over: FocusHandle,
    /// 題名の帯をつかんでいる（次に動かしたら窓を動かす）。
    moving_window: bool,
    /// 最近使ったファイル（新しい順）。
    recent: Vec<PathBuf>,
    /// 覚えておくことの置き場所。テストでは None（利用者のフォルダに書かない）。
    settings_dir: Option<PathBuf>,
    /// 暗号化した PDF の帯の文（このときは編集できない）。
    lock: Option<&'static str>,
    /// 暗号化した PDF の権限パスワード。このウィンドウを開いている間だけ持つ（ディスク・ログには出さない。D-137）。
    password: Option<zeroize::Zeroizing<String>>,
    /// このファイルのパスワードがキーチェーンにある（⌘K から消せる）。
    saved_password: bool,
    /// 検索欄・ページ番号欄の焦点（Tab で入れる。入力欄のキーはその欄に焦点があるときだけ扱う）。
    search_focus: FocusHandle,
    page_focus: FocusHandle,
    focused: bool,
    /// 中央の表示領域の大きさ（論理 px）。操作の計算に使う。
    view_px: (f32, f32),
    /// 注釈の道具と作成中の状態（PD-M3-2e）。
    annot: annotate_ui::AnnotState,
    /// 本文ページの右クリックのメニュー。
    context: Option<context_menu::Menu>,
    /// ドラッグで選んでいる文字（文字の行は `annot.lines`）。
    select: Option<text_select::Selection>,
    /// このファイルは文字のコピーを許していない（権限パスワードなしで開いた）。
    copy_blocked: bool,
    /// ページを並べた領域の窓での位置（押した点をページの座標にするのに使う）。
    canvas_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// 開いているファイル（注釈の保存先。パスワード付き・開いていないときは None）。
    path: Option<PathBuf>,
    /// フォームの欄と記入した値（PD-M3-3d）。
    form: form_ui::FormState,
    /// コマンド検索（開いている間だけ Some）と、その入力・一覧・直前に検索した語。
    palette: Option<command_palette::Palette>,
    palette_input: LineInput,
    palette_query: String,
    /// コマンド検索で行き先を試している間の、元のページと位置。
    preview: Option<(usize, (f32, f32))>,
    commands: Vec<command_palette::Entry>,
    /// ページ一覧の選びと右クリックのメニュー（PD-M4-3c）。
    pages: page_list::Ui,
    /// 結合・分割の設定のダイアログ（開いている間だけ Some。PD-M4-3d）。
    merge: Option<merge_dialog::Dialog>,
    /// 文字の編集（PD-M4-4b）。
    text: text_edit_ui::Ui,
    /// OCR（PD-M4-5a）。
    ocr: ocr_ui::Ui,
    /// 署名の操作（開いている間だけ Some。PD-M4-1b）。
    sign: Option<sign_ui::SignFlow>,
    /// 画面の署名の登録・一覧・配置（PD-M4-2b）。
    sigui: signature_ui::Ui,
    /// 未署名の署名欄（クリックで置き場所にできる）。
    sign_fields: Vec<sign_ui::SigField>,
    /// 開いているファイルの署名の検証結果と署名欄の状態（署名が無ければ空。PD-M4-2c）。
    signatures: signature_ui::verify::Report,
    /// 古い検証の結果を捨てるための番号。
    signatures_gen: u64,
    /// 最近使った証明書の場所だけ（鍵・パスワードは持たない）。
    recent_certs: sign_cert_ui::RecentCerts,
    /// 保存中（裏で書いている間）。true の間は編集・再保存を受け付けない（保存中の編集は保存した内容に入らず消えるため）。
    saving: bool,
    /// 未保存の確認に答えた（またはその必要がない）ので、閉じてよい。
    close_ok: bool,
    /// 未保存の確認を出している最中（二重に出さない）。
    asking_close: bool,
    /// 「保存して閉じる」を選んだ。保存が成功したら閉じる。
    close_after_save: bool,
    /// この窓で開いた時点の控えを作った。
    backed_up: bool,
    /// 外での変更の見張り（知っている形は、開いた時点か自分が書いた後）。
    watcher: Watcher,
    watch_task: Option<gpui::Task<()>>,
    /// 直前の保存が失敗したまま（閉じるときに聞く）。
    save_failed: bool,
    /// 本体に書けない間の編集の退避先（本体に書けたら消す）。
    rescue: Option<PathBuf>,
    /// 前に退避した後の編集がある。
    rescue_due: bool,
    /// 注釈・記入を書き足す元の内容（開いた時点。ページ操作などで開き直したら入れ替える）。
    base: Option<Arc<Vec<u8>>>,
    /// ファイル全体を書き換えた操作の元に戻す（AC-023、`file_undo`）。
    file_hist: ppew_pdfcore::snapshot::FileHistory,
    /// 戻す・やり直しの書き込み（次の `rebase` で記録しない）。
    file_stepping: bool,
    /// 注釈・記入を裏で書いている間。編集は受け付け、他の書き込みは `unsaved` で止める。
    writing: bool,
    /// 次の自動保存は待たずに行う（注釈を消した直後）。
    save_now: bool,
    autosave_task: Option<gpui::Task<()>>,
    /// 自動保存を予約した時点の編集の状態。
    seen: (u64, BTreeMap<String, String>, BTreeMap<String, f32>),
    /// 表示中のページの画像に含まれている注釈の編集の回数。
    shown: u64,
    /// 保存などの失敗（目立つ帯に出し、次の操作まで残す）。
    error: Option<&'static str>,
    /// 印刷の失敗（理由つき）。失敗の帯に出す。
    print_error: Option<String>,
    /// 直前の結合でできた PDF（状態の帯の「開く」の行き先）。
    merged: Option<PathBuf>,
    /// 開いている「前の版をのぞく」。
    versions: Option<versions_ui::Versions>,
    /// 注釈のまとめ（UX-14）。
    summary: annot_summary::Ui,
    /// その場でのぞく（UX-13）。
    peek: peek::Peek,
    /// 出す前の点検（UX-02）。
    preflight: preflight_ui::Ui,
    /// GPUI に描かせた画像（画像の id → 画像）。使わなくなったら `release_images` が手放す。
    drawn: std::collections::HashMap<u64, Arc<gpui::Image>>,
    /// しおり・注釈の一覧で「さらに表示」を押した回数。
    outline_more: usize,
    annots_more: usize,
}

/// 退避のファイル（PDF と、足せなかったときの .txt）を消す。
fn remove_rescue(path: &std::path::Path) {
    for p in [path.to_path_buf(), path.with_extension("txt")] {
        if let Err(e) = ppew_ui::files::remove_file(&p)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("退避を消せませんでした: {e}");
        }
    }
}

impl PdfApp {
    fn blank(state: State, cx: &mut Context<Self>) -> Self {
        Self {
            field: Field::None,
            search: SearchState::default(),
            outline: OutlineState::default(),
            page_input: LineInput::default(),
            input_bounds: Rc::default(),
            state,
            panels: Panels::default(),
            tab: LeftTab::default(),
            base_dir: None,
            actions: Vec::new(),
            attachments: None,
            save: attachments_ui::SaveState::Idle,
            // 入力欄もこの焦点で打つので、Tab で戻れるようにする。
            focus: cx.focus_handle().tab_stop(true),
            modal_focus: cx.focus_handle(),
            tool_tab: screen::ToolTab::default(),
            file_menu: false,
            over: cx.focus_handle(),
            moving_window: false,
            recent: Vec::new(),
            settings_dir: None,
            lock: None,
            password: None,
            saved_password: false,
            file_hist: Default::default(),
            file_stepping: false,
            search_focus: cx.focus_handle().tab_stop(true),
            page_focus: cx.focus_handle().tab_stop(true),
            focused: false,
            view_px: (800.0, 600.0),
            annot: annotate_ui::AnnotState::default(),
            context: None,
            select: None,
            copy_blocked: false,
            canvas_bounds: Rc::default(),
            path: None,
            form: form_ui::FormState::default(),
            palette: None,
            palette_input: LineInput::default(),
            palette_query: String::new(),
            preview: None,
            commands: Vec::new(),
            pages: page_list::Ui::default(),
            merge: None,
            text: text_edit_ui::Ui::default(),
            ocr: ocr_ui::Ui::default(),
            sign: None,
            sigui: signature_ui::Ui::default(),
            sign_fields: Vec::new(),
            signatures: Default::default(),
            signatures_gen: 0,
            recent_certs: sign_cert_ui::RecentCerts::default(),
            saving: false,
            close_ok: false,
            asking_close: false,
            close_after_save: false,
            backed_up: false,
            watcher: Watcher::new(None),
            watch_task: None,
            save_failed: false,
            rescue: None,
            rescue_due: false,
            base: None,
            writing: false,
            save_now: false,
            autosave_task: None,
            seen: Default::default(),
            shown: 0,
            error: None,
            print_error: None,
            merged: None,
            versions: None,
            summary: Default::default(),
            peek: Default::default(),
            preflight: Default::default(),
            drawn: Default::default(),
            outline_more: 0,
            annots_more: 0,
        }
    }

    /// 編集の受け付け状態（閲覧中・保存中は編集できない）。
    fn edit_mode(&self) -> reader_mode::Mode {
        if self.saving {
            reader_mode::Mode::Saving
        } else {
            reader_mode::Mode::from_reader(self.panels.reader || self.lock.is_some())
        }
    }

    fn unsaved(&self) -> bool {
        self.writing || self.annot.pending.is_some() || self.annot.edit.is_some() || self.changed()
    }

    /// まだファイルに書いていない注釈・記入がある。
    fn changed(&self) -> bool {
        self.annot.dirty || self.form.is_dirty()
    }

    /// 開いた PDF が外で消された（編集していなくてもここにしか無い）。
    fn file_gone(&self) -> bool {
        self.path
            .as_deref()
            .is_some_and(|p| Stamp::read(p).is_none())
    }

    /// 窓を閉じてよいか。未保存なら、書いてから閉じる（書けないときだけ聞く）。false なら後で自分で閉じる。
    fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // 結合・分割の書き込み中に終了すると、分割の一部だけが残る。
        if self.merge.as_ref().is_some_and(|d| d.busy) {
            return false;
        }
        if self.close_ok {
            return true;
        }
        if self.ocr_running() {
            self.ask_close_ocr(window, cx);
            return false;
        }
        // 打ちかけの段落は、聞かずに捨てない。欄の記入と注釈の本文は確定する。
        if self.text_keep(cx) {
            return false;
        }
        if !self.form_commit() {
            return false;
        }
        self.annot_text_done(true, cx);
        if self.annot.pending.is_some() {
            return false;
        }
        let external = if self.file_gone() {
            External::Missing
        } else {
            self.watcher.state()
        };
        let action = autosave::close_action(
            self.changed(),
            self.writing,
            self.panels.reader,
            external,
            self.save_failed,
        );
        match action {
            autosave::CloseStep::Close => return true,
            autosave::CloseStep::Wait => self.close_after_save = true,
            autosave::CloseStep::Save => self.save_then(window, true, cx),
            autosave::CloseStep::Ask(why) => self.ask_close(why, window, cx),
        }
        false
    }

    /// ⌘W・⌘Q: 閉じてよければ閉じる。
    fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.should_close(window, cx) {
            self.close_ok = true;
            window.remove_window();
        }
    }

    fn ask_close(&mut self, why: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking_close {
            return;
        }
        self.asking_close = true;
        // Return は「別名で保存」、Esc は「やめる」（捨てる側はどちらのキーにも割り当てない）。
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            autosave::CLOSE_ASK,
            Some(why),
            &[
                gpui::PromptButton::ok(autosave::SAVE_AS),
                gpui::PromptButton::new(autosave::DISCARD),
                gpui::PromptButton::cancel(autosave::CANCEL),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let a = answer.await.unwrap_or(2);
            let _ = this.update_in(cx, |app, window, cx| {
                app.asking_close = false;
                match a {
                    0 => app.save_as(true, window, cx),
                    1 => {
                        app.drop_rescue();
                        app.close_ok = true;
                        window.remove_window();
                    }
                    _ => {}
                }
            });
        })
        .detach();
    }

    /// 文字認識の途中で閉じると結果が捨てられるので、先に聞く。
    fn ask_close_ocr(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking_close {
            return;
        }
        self.asking_close = true;
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            ocr_ui::CLOSE_ASK,
            Some(ocr_ui::CLOSE_DETAIL),
            &[
                gpui::PromptButton::new(ocr_ui::CLOSE_STOP),
                gpui::PromptButton::cancel(autosave::CANCEL),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let a = answer.await.unwrap_or(1);
            let _ = this.update_in(cx, |app, window, cx| {
                app.asking_close = false;
                if a == 0 {
                    app.ocr_cancel(cx);
                    app.close_window(window, cx);
                }
            });
        })
        .detach();
    }

    /// 本体に書けない間（外で変わった・書き込みの失敗・閲覧中）の編集を、退避先の1ファイルに書く。
    /// 落ちても残り、最近使った一覧から開ける。
    fn keep_rescue(&mut self, cx: &mut Context<Self>) {
        let Some(job) = self.job() else {
            return;
        };
        let path = match &self.rescue {
            Some(p) => p.clone(),
            None => {
                let now = std::time::SystemTime::now();
                let Some(Ok(path)) = autosave::backup_dir()
                    .map(|dir| ppew_ui::files::recovery_path(&dir, Some(&job.path), "pdf", now))
                else {
                    return;
                };
                path
            }
        };
        self.rescue = Some(path.clone());
        self.rescue_due = false;
        // PDF に足せないときは、本文と記入の値だけでも残す。
        let text = self.export_text(&self.typed_text());
        cx.spawn(async move |this, cx| {
            let dest = path.clone();
            let done = cx
                .background_executor()
                .spawn(async move {
                    autosave::write_rescue(&job, &dest).inspect_err(|_| {
                        let txt = dest.with_extension("txt");
                        if let Err(e) = ppew_ui::files::replace_file(&txt, text.as_bytes()) {
                            eprintln!("退避できませんでした: {e}");
                        }
                    })
                })
                .await;
            let _ = this.update(cx, |app, _| {
                if app.rescue.as_ref() != Some(&path) {
                    // 書いている間に要らなくなった。
                    remove_rescue(&path);
                } else if done.is_ok()
                    && let Some(settings) = &app.settings_dir
                {
                    settings::add_recent(settings, &path);
                }
            });
        })
        .detach();
    }

    /// 本体に書けた・捨てると決めた: 退避は要らない。
    fn drop_rescue(&mut self) {
        self.rescue_due = false;
        if let Some(path) = self.rescue.take() {
            remove_rescue(&path);
        }
    }

    /// Dock の「終了」・ログアウトなど、⌘Q を通らない終了（聞けない）: 書ける変更だけ今ここで書く。
    fn flush_on_quit(&mut self, cx: &mut Context<Self>) {
        self.form_commit();
        self.prop_commit();
        self.annot_text_done(true, cx);
        let typed = self.typed_text();
        // `close_ok` は「保存せずに閉じる」を選んだ後（捨てた変更を書かない）。
        let gone = self.file_gone();
        if self.close_ok || (!gone && !self.changed() && !self.writing && typed.is_empty()) {
            return;
        }
        // shortcut: 裏の書き込みが先に差し替えていたら、外での変更と区別できないので書かない
        // （その後の編集は残らない）。裏の仕事を待つ手段が要るなら直す。
        let written = (!gone && !self.changed() && !self.writing)
            || self
                .job()
                .filter(|_| !self.panels.reader && self.watcher.state() == External::None)
                .is_some_and(|job| autosave::run(job).is_ok());
        if written {
            self.drop_rescue();
        }
        // 元の場所に書けなかった編集と、確定していない打ちかけは、別のファイルに退避する。
        if (!written || !typed.is_empty())
            && let Err(e) = self.recover(&typed)
        {
            eprintln!("終了の前に保存できませんでした: {e}");
        }
    }

    /// 確定できずに残っている打ちかけ（注釈の本文・右の欄・フォームの欄・段落）。
    fn typed_text(&self) -> Vec<String> {
        let annot = self.annot.pending.as_ref().map(|p| p.input.committed());
        let prop = self.annot.edit.as_ref().map(|e| e.input.committed());
        let form = (self.field == Field::Form).then(|| self.form.edit.committed());
        [annot, prop, form, self.text_typed()]
            .into_iter()
            .flatten()
            .filter(|t| !t.is_empty())
            .collect()
    }

    /// 編集を足した PDF（作れなければ元の写しと、本文・記入の値のテキスト）を退避先に書き、
    /// 次の起動で開けるように最近使った一覧に足す。
    fn recover(&self, typed: &[String]) -> Result<(), String> {
        let job = self.job().ok_or("開いている PDF がありません")?;
        let dir = autosave::backup_dir().ok_or("退避先が分かりません")?;
        let now = std::time::SystemTime::now();
        let path = ppew_ui::files::recovery_path(&dir, Some(&job.path), "pdf", now)
            .map_err(|e| e.to_string())?;
        let original = job.path.clone();
        let edited = autosave::save_to(job, &path).is_ok();
        let copied = if edited {
            Ok(())
        } else {
            match &self.base {
                Some(b) => ppew_ui::files::replace_file(&path, b.as_slice()),
                None => ppew_ui::files::copy_own(&original, &path),
            }
        };
        if !edited || !typed.is_empty() {
            ppew_ui::files::replace_file(
                &path.with_extension("txt"),
                self.export_text(typed).as_bytes(),
            )
            .map_err(|e| e.to_string())?;
        }
        copied.map_err(|e| e.to_string())?;
        if let Some(settings) = &self.settings_dir {
            settings::add_recent(settings, &path);
        }
        Ok(())
    }

    fn export_text(&self, typed: &[String]) -> String {
        let mut out = String::from("保存できなかった内容\n");
        for e in &self.annot.model.annotations {
            let a = &e.value;
            if e.change != ppew_pdfcore::model::Change::Unchanged && !a.contents.is_empty() {
                out.push_str(&format!(
                    "\n[{} ページの注釈]\n{}\n",
                    a.page + 1,
                    a.contents
                ));
            }
        }
        for (name, value) in &self.form.values {
            out.push_str(&format!("\n[記入: {name}]\n{value}\n"));
        }
        for t in typed {
            out.push_str(&format!("\n[打ちかけ]\n{t}\n"));
        }
        out
    }

    /// 開いているファイルを1秒ごとに見る（読むのは裏で）。
    fn watch_file(cx: &mut Context<Self>) -> gpui::Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(ppew_ui::files::POLL).await;
                // 書いている間は見ない。読んでいる間に自分の保存が済んだら、その読みは捨てる。
                let Ok((path, known)) =
                    this.update(cx, |app, _| (app.path.clone(), app.watcher.known()))
                else {
                    break;
                };
                let Some(path) = path else {
                    break;
                };
                let p = path.clone();
                let now = cx
                    .background_executor()
                    .spawn(async move { Stamp::read(&p) })
                    .await;
                let seen = this.update(cx, |app, cx| {
                    if app.path.as_ref() == Some(&path)
                        && app.watcher.known() == known
                        && !app.writing
                        && !app.saving
                        && app.watcher.check(now)
                    {
                        cx.notify();
                    }
                });
                if seen.is_err() {
                    break;
                }
            }
        })
    }

    /// 外で変わっていれば真（通知の帯を出す）。ファイルを直接書き換える操作の前に呼ぶ
    /// （画面と中身がずれたまま、別の版を操作しない）。
    pub(crate) fn external_now(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(path) = &self.path
            && !self.writing
            && !self.saving
            && self.watcher.check(Stamp::read(path))
        {
            cx.notify();
        }
        self.watcher.state() != External::None
    }

    /// 「読み直す」: 自分の変更があれば、聞いてから開き直す。
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.writing {
            return;
        }
        if !self.form_commit() {
            return;
        }
        if !self.changed() && self.annot.pending.is_none() && self.text.edit.is_none() {
            return self.reload_now(cx);
        }
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            autosave::RELOAD_ASK,
            Some(autosave::RELOAD_DETAIL),
            &[
                gpui::PromptButton::ok(autosave::SAVE_AS),
                gpui::PromptButton::new(autosave::DISCARD_RELOAD),
                gpui::PromptButton::cancel(autosave::CANCEL),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let a = answer.await.unwrap_or(2);
            let _ = this.update_in(cx, |app, window, cx| match a {
                0 => app.save_as(false, window, cx),
                1 => {
                    app.drop_rescue();
                    app.reload_now(cx)
                }
                _ => {}
            });
        })
        .detach();
    }

    fn reload_now(&mut self, cx: &mut Context<Self>) {
        if self.saving || self.writing {
            return;
        }
        let Some(path) = self.path.clone() else {
            return;
        };
        self.reopen(path, cx);
    }

    /// この窓を `path` を開き直した状態にする。覚えておく場所と最近使った一覧は引き継ぐ。
    pub(crate) fn reopen(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let mut next = Self::new(Some(path.clone()), cx);
        next.recent_certs = std::mem::take(&mut self.recent_certs);
        next.signatures_gen = self.signatures_gen;
        if let Some(dir) = self.settings_dir.take() {
            next.use_settings(dir, Some(&path));
        }
        *self = next;
        cx.notify();
    }

    /// 「このまま上書き」: 外で変わった版の控えを取ってから、自分の版で上書きする。
    fn overwrite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving
            || self.writing
            || !autosave::can_overwrite(self.watcher.state(), self.panels.reader)
            || self.text_keep(cx)
        {
            return;
        }
        if !self.form_commit() {
            return;
        }
        self.annot_text_done(true, cx);
        let Some(path) = &self.path else {
            return;
        };
        self.watcher.saved(Stamp::read(path));
        self.backed_up = false;
        // 帯ごとボタンが消えるので、焦点は根に戻す。
        window.focus(&self.focus, cx);
        self.write_changes(None, window, cx);
    }

    /// 「別名で保存」。`close` なら書けたあとで閉じる。
    fn save_as(&mut self, close: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        if self.saving || self.writing || self.text_keep(cx) {
            return;
        }
        if !self.form_commit() {
            return;
        }
        self.annot_text_done(true, cx);
        let dir = path.parent().map(PathBuf::from).unwrap_or_default();
        let name = path
            .file_stem()
            .map(|s| format!("{} のコピー.pdf", s.to_string_lossy()));
        let rx = cx.prompt_for_new_path(&dir, name.as_deref());
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(dest))) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |app, window, cx| {
                let dest = autosave::pdf_path(dest);
                if app.saving || app.writing {
                    return;
                }
                app.close_after_save = close;
                // 開いている場所を選んだら、上書きと同じ流れ。
                if !ppew_ui::files::same_file(&path, &dest) {
                    app.write_changes(Some(dest), window, cx);
                } else if app.watcher.state() == External::None {
                    app.write_changes(None, window, cx);
                } else {
                    app.overwrite(window, cx);
                    // 上書きできなかった（閲覧モード）ときに、後の保存で勝手に閉じない。
                    app.close_after_save &= app.writing;
                }
            });
        })
        .detach();
    }

    /// 追記保存できない PDF を作り直して別の名前で保存し、そちらを開く。元のファイルは変えない
    /// （`write_new` は既にあるファイルを上書きしない）。
    fn rebuild_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        if self.saving || self.writing {
            return;
        }
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            password_dialog::REBUILD_ASK,
            Some(password_dialog::REBUILD_DETAIL),
            &[
                gpui::PromptButton::ok(password_dialog::REBUILD),
                gpui::PromptButton::cancel(autosave::CANCEL),
            ],
            cx,
        );
        let dir = path.parent().map(PathBuf::from).unwrap_or_default();
        let name = path
            .file_stem()
            .map(|s| format!("{} の作り直し.pdf", s.to_string_lossy()));
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let Ok(rx) = cx.update(|_, cx| cx.prompt_for_new_path(&dir, name.as_deref())) else {
                return;
            };
            let Ok(Ok(Some(dest))) = rx.await else {
                return;
            };
            let dest = autosave::pdf_path(dest);
            let to = dest.clone();
            let written = cx
                .background_executor()
                .spawn(async move {
                    let data = page_list::read_pdf(&path)?;
                    let limits = ppew_pdfcore::load::Limits::default();
                    let bytes = ppew_pdfcore::save::rebuild(&data, &limits)
                        .map_err(|_| password_dialog::REBUILD_FAILED)?;
                    page_list::write_new(&to, &bytes)
                })
                .await;
            let _ = this.update(cx, |app, cx| match written {
                Ok(()) => app.reopen(dest, cx),
                Err(t) => {
                    app.error = Some(t);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn new(path: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let Some(path) = path else {
            return Self::blank(State::NoFile, cx);
        };
        let base_dir = path.parent().map(PathBuf::from);
        let saved_path = path.clone();
        // 読む前の形を覚える（読んでいる間の外の変更も、書く前に気づける）。
        let disk = Stamp::read(&path);
        // 読み込みと描画は裏で行い、画面の入力を止めない。
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { page_view::open_document(&path) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.state = match result {
                    Ok(page_view::Opened::Doc(doc)) => {
                        app.base = Some(Arc::clone(&doc.bytes));
                        app.annot.init_pages(&doc.sizes);
                        app.annot.model.annotations = doc.annotations.clone();
                        State::Ready(Box::new(Viewer::new(doc)))
                    }
                    Ok(page_view::Opened::Locked(data)) => {
                        app.field = Field::Password;
                        app.load_saved_password(cx);
                        State::Locked {
                            data,
                            dialog: Box::new(PasswordDialog::new()),
                        }
                    }
                    Err(text) => State::Failed(text),
                };
                app.load_outline(cx);
                cx.notify();
            });
        })
        .detach();
        let mut app = Self::blank(State::Loading, cx);
        app.base_dir = base_dir;
        app.path = Some(saved_path);
        app.watcher = Watcher::new(disk);
        app.watch_task = Some(Self::watch_file(cx));
        app
    }

    /// しおり・リンク・添付を裏で読む（パスワード付きでも、開いた文書から読む）。
    fn load_outline(&mut self, cx: &mut Context<Self>) {
        let State::Ready(v) = &self.state else {
            return;
        };
        let (acts, atts) = (Arc::clone(&v.doc.actions), Arc::clone(&v.doc.attachments));
        cx.spawn(async move |this, cx| {
            let (a, b) = cx
                .background_executor()
                .spawn(async move { (acts(), atts()) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.actions = a.unwrap_or_default();
                app.attachments = Some(b);
                cx.notify();
            });
        })
        .detach();
        let (f, n) = (Arc::clone(&v.doc.outline), v.page_count());
        cx.spawn(async move |this, cx| {
            let r = cx.background_executor().spawn(async move { f() }).await;
            let _ = this.update(cx, |app, cx| {
                app.outline = OutlineState::from_result(r, n);
                cx.notify();
            });
        })
        .detach();
        self.load_form(cx);
        self.load_signatures(cx);
    }

    /// 署名の検証と暗号化の確認は裏で行う。開く・保存・署名のたびに読み直す。
    fn load_signatures(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        self.signatures = signature_ui::verify::Report::note(signature_ui::verify::CHECKING);
        self.signatures_gen += 1;
        self.sign_fields.clear();
        let generation = self.signatures_gen;
        let pw = self.password.clone();
        cx.spawn(async move |this, cx| {
            let (r, lock, fields, copy_blocked) = cx
                .background_executor()
                .spawn(async move {
                    match std::fs::read(&path) {
                        Ok(data) => {
                            let p = pw.as_ref().map(|p| p.as_str());
                            let (report, fields) = signature_ui::verify::check_and_fields(&data, p);
                            let (lock, copy_blocked) = password_dialog::lock_and_copy(&data, p);
                            // 追記できない PDF は、編集させてから保存で失敗させない。
                            let lock = lock.or_else(|| {
                                let limits = ppew_pdfcore::load::Limits::default();
                                (!ppew_pdfcore::save::can_append(&data, p, &limits))
                                    .then_some(password_dialog::NO_APPEND_TEXT)
                            });
                            (
                                report,
                                lock,
                                fields.map(sign_ui::unsigned_fields).unwrap_or_default(),
                                copy_blocked,
                            )
                        }
                        Err(_) => (
                            signature_ui::verify::Report::note(signature_ui::verify::FAILED),
                            None,
                            Vec::new(),
                            false,
                        ),
                    }
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.signatures_gen == generation {
                    app.signatures = r;
                    app.lock = lock;
                    app.copy_blocked = copy_blocked;
                    app.sign_fields = fields;
                    app.sig_checked(cx);
                }
            });
        })
        .detach();
    }

    /// 検索を裏で動かす。古い結果は `SearchState::finish` が捨てる。
    fn run_search(&mut self, cx: &mut Context<Self>) {
        let State::Ready(v) = &self.state else {
            return;
        };
        let (f, from) = (Arc::clone(&v.doc.search), v.current);
        if let Some((generation, q, cs)) = self.search.begin() {
            cx.spawn(async move |this, cx| {
                let r = cx
                    .background_executor()
                    .spawn(async move { f(&q, cs) })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if app.search.finish(generation, r, from) {
                        app.show_current_hit();
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn show_current_hit(&mut self) {
        if let (State::Ready(v), Some(h)) = (&mut self.state, self.search.current_hit()) {
            v.goto_hit(h);
        }
    }

    /// 次／前の当たりへ。語や設定が変わっていたら先に検索し直す。
    fn search_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.search.open = true;
        if self.search.needs_search() {
            self.run_search(cx);
        } else if self.search.step(forward) {
            self.show_current_hit();
        }
        cx.notify();
    }

    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form_commit();
        self.search.open = true;
        self.field = Field::Search;
        window.focus(&self.search_focus, cx);
        // 閉じる前の語が残っていれば、件数と強調を出し直す。
        if self.search.needs_search() {
            self.run_search(cx);
        }
        cx.notify();
    }

    /// 検索の箱を閉じる。強調も消す（打った語は残す）。
    fn close_search(&mut self, cx: &mut Context<Self>) {
        self.search.open = false;
        self.search.invalidate();
        if self.field == Field::Search {
            self.field = Field::None;
        }
        cx.notify();
    }

    fn open_page_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form_commit();
        self.field = Field::Page;
        self.page_input = LineInput::default();
        window.focus(&self.page_focus, cx);
        cx.notify();
    }

    /// 入力欄に焦点があるか（ボタンなどへ Tab で移っていたら false）。
    fn field_focused(&self, window: &Window) -> bool {
        match self.field {
            Field::None => false,
            Field::Search => self.search_focus.is_focused(window),
            Field::Page => self.page_focus.is_focused(window),
            Field::Password
            | Field::Form
            | Field::Palette
            | Field::Sign
            | Field::SigName
            | Field::Merge
            | Field::Text
            | Field::AnnotText
            | Field::AnnotProp => self.focus.is_focused(window),
        }
    }

    /// Tab で欄に焦点が入ったら、その欄を開く。欄から焦点が出たら閉じる。
    fn sync_field(&mut self, window: &Window) {
        if self.field == Field::AnnotProp && !self.focus.is_focused(window) {
            self.prop_commit();
        }
        if self.search_focus.is_focused(window) {
            self.form_commit();
            self.field = Field::Search;
        } else if self.page_focus.is_focused(window) {
            self.form_commit();
            if self.field != Field::Page {
                self.page_input = LineInput::default();
            }
            self.field = Field::Page;
        } else if matches!(self.field, Field::Search | Field::Page) {
            self.field = Field::None;
        }
    }

    /// 持たなくなった画像を GPUI から手放す。GPUI は一度描いた画像の展開後の画素とテクスチャを
    /// 自分では捨てないので、放っておくと通ったページの分だけメモリが増える（AC-028）。
    fn release_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut now: Vec<&Arc<gpui::Image>> = self.pages.thumbs.held().collect();
        if let State::Ready(v) = &self.state {
            now.extend(v.images.values().map(|(_, i)| i));
        }
        if let Some(v) = &self.versions {
            now.extend(v.held());
        }
        now.extend(self.peek.image());
        let now: std::collections::HashMap<u64, Arc<gpui::Image>> =
            now.into_iter().map(|i| (i.id(), Arc::clone(i))).collect();
        for (id, old) in std::mem::replace(&mut self.drawn, now) {
            if !self.drawn.contains_key(&id) {
                if let Some(r) = Arc::clone(&old).get_render_image(window, cx) {
                    cx.drop_image(r, Some(window));
                }
                old.remove_asset(cx);
            }
        }
    }

    fn go_to(&mut self, page: usize, cx: &mut Context<Self>) {
        self.with_viewer(cx, |v, _| v.goto_page(page));
    }

    fn active_input(&mut self) -> Option<&mut LineInput> {
        match self.field {
            Field::None => None,
            Field::Search => Some(&mut self.search.input),
            Field::Page => Some(&mut self.page_input),
            Field::Form => Some(&mut self.form.edit),
            Field::Palette => Some(&mut self.palette_input),
            Field::Merge => self.merge.as_mut().map(|d| &mut d.input),
            Field::Text => self.text.edit.as_mut().map(|e| e.active_input()),
            Field::AnnotText => self.annot.pending.as_mut().map(|p| &mut p.input),
            Field::AnnotProp => self.annot.edit.as_mut().map(|e| &mut e.input),
            Field::Sign => self.sign.as_mut().and_then(sign_ui::SignFlow::input_mut),
            Field::SigName => self.sigui.register.as_mut().map(|r| &mut r.name),
            Field::Password => match &mut self.state {
                State::Locked { dialog, .. } => dialog.input_mut(),
                _ => None,
            },
        }
    }

    /// パスワードの「開く」。確かめは裏で行い、結果は `password_done` が受ける。
    fn password_submit(&mut self, cx: &mut Context<Self>) {
        let State::Locked { data, dialog } = &mut self.state else {
            return;
        };
        if let Submit::Attempt(pw) = dialog.submit() {
            let data = Arc::clone(data);
            self.password_attempt(data, pw, cx);
        }
        cx.notify();
    }

    /// 裏で開けるか確かめる。
    fn password_attempt(
        &mut self,
        data: Arc<Vec<u8>>,
        pw: zeroize::Zeroizing<String>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    let r = page_view::document_with_password(data, pw.clone());
                    (r, pw)
                })
                .await;
            let _ = this.update(cx, |app, cx| app.password_done(r.0, r.1, cx));
        })
        .detach();
    }

    fn password_done(
        &mut self,
        result: Result<page_view::Doc, ppew_pdfcore::load::PasswordError>,
        password: zeroize::Zeroizing<String>,
        cx: &mut Context<Self>,
    ) {
        let State::Locked { dialog, .. } = &mut self.state else {
            return;
        };
        let (remember, saved) = (dialog.remember(), dialog.is_saved_attempt());
        match result {
            Ok(doc) => {
                dialog.finish(Ok(()));
                self.saved_password = saved;
                if remember && !saved {
                    self.save_password(&password, cx);
                }
                self.password = Some(password);
                self.base = Some(Arc::clone(&doc.bytes));
                self.annot = annotate_ui::AnnotState::default();
                self.select = None;
                self.annot.init_pages(&doc.sizes);
                self.annot.model.annotations = doc.annotations.clone();
                self.state = State::Ready(Box::new(Viewer::new(doc)));
                self.field = Field::None;
                self.load_outline(cx);
            }
            Err(e) => {
                let stale = saved && matches!(e, ppew_pdfcore::load::PasswordError::Wrong);
                dialog.finish(Err(e));
                // 合わなくなった保存は消す（開くたびに失敗させない）。
                if stale {
                    self.forget_password(false, cx);
                }
            }
        }
        cx.notify();
    }

    /// リンクのクリック。実行は確認の後だけ（C-8）。
    fn click_link(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.actions.get(index) else {
            return;
        };
        match Plan::of(item, self.base_dir.as_deref()) {
            Plan::Ask(Pending::OpenUrl(url)) => ppew_ui::link::confirm_open(&url, window, cx),
            Plan::Ask(Pending::OpenFile(path)) => {
                let (title, detail) = link_confirm::file_prompt(&path);
                let base = self.base_dir.clone();
                let answer = window.prompt(
                    gpui::PromptLevel::Info,
                    title,
                    Some(&detail),
                    &[
                        gpui::PromptButton::ok("開く"),
                        gpui::PromptButton::cancel("キャンセル"),
                    ],
                    cx,
                );
                window
                    .spawn(cx, async move |cx| {
                        if answer.await == Ok(0) {
                            // 確認の間に差し替えられていないか、開く直前にもう一度確かめる。
                            let Some(real) = base.and_then(|b| link_confirm::confine(&path, &b))
                            else {
                                return;
                            };
                            let ok = Pending::OpenFile(real).approve();
                            if let Pending::OpenFile(p) = ok.action() {
                                let _ = cx.update(|_, cx| cx.open_with_system(p));
                            }
                        }
                    })
                    .detach();
            }
            Plan::Refuse => drop(window.prompt(
                gpui::PromptLevel::Warning,
                link_confirm::REFUSE_TITLE,
                Some(link_confirm::REFUSE_DETAIL),
                &[gpui::PromptButton::ok("閉じる")],
                cx,
            )),
            Plan::Peek => self.peek_open(index, cx),
            Plan::Ignore => {}
        }
    }

    /// 添付の「保存」: 保存先を OS の画面で選ぶ。
    fn save_attachment(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(Ok(list)) = &self.attachments else {
            return;
        };
        let Some(a) = list.get(index) else {
            return;
        };
        let dir = self.base_dir.clone().unwrap_or_default();
        let rx = cx.prompt_for_new_path(&dir, Some(&attachments_ui::suggested_name(a)));
        self.save = attachments_ui::SaveState::Idle;
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = rx.await {
                let _ = this.update(cx, |app, cx| app.after_pick(index, path, cx));
            }
        })
        .detach();
    }

    fn after_pick(&mut self, index: usize, path: PathBuf, cx: &mut Context<Self>) {
        match attachments_ui::after_pick(index, path.clone(), path.exists()) {
            attachments_ui::SaveStep::Ask(s) => {
                self.save = s;
                cx.notify();
            }
            attachments_ui::SaveStep::Write {
                index, overwrite, ..
            } => self.write_attachment(index, path, overwrite, cx),
        }
    }

    fn write_attachment(
        &mut self,
        index: usize,
        path: PathBuf,
        overwrite: bool,
        cx: &mut Context<Self>,
    ) {
        use ppew_pdfcore::load::{Limit, OpenError};
        let (State::Ready(v), Some(Ok(list))) = (&self.state, &self.attachments) else {
            return;
        };
        let Some(att) = list.get(index).cloned() else {
            return;
        };
        if self
            .path
            .as_deref()
            .is_some_and(|p| ppew_ui::files::same_file(p, &path))
        {
            self.save = attachments_ui::SaveState::Message(attachments_ui::SAME_FILE_TEXT);
            cx.notify();
            return;
        }
        let extract = Arc::clone(&v.doc.extract);
        self.save = attachments_ui::SaveState::Idle;
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    let bytes = extract(&att).map_err(|e| match e {
                        OpenError::TooLarge(Limit::Extract) => attachments_ui::SAVE_TOO_LARGE_TEXT,
                        _ => attachments_ui::SAVE_FAILED_TEXT,
                    })?;
                    attachments_ui::write_file(&path, &bytes, overwrite).map_err(|e| {
                        if e.kind() == std::io::ErrorKind::AlreadyExists {
                            attachments_ui::EXISTS_TEXT
                        } else {
                            attachments_ui::SAVE_FAILED_TEXT
                        }
                    })
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.save = attachments_ui::SaveState::Message(match r {
                    Ok(()) => attachments_ui::SAVED_TEXT,
                    Err(t) => t,
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn password_cancel(&mut self, cx: &mut Context<Self>) {
        if let State::Locked { dialog, .. } = &mut self.state {
            dialog.cancel();
            self.state = State::Failed("パスワードが入力されなかったので開きませんでした");
            self.field = Field::None;
            cx.notify();
        }
    }

    /// 入力欄にいるときのキー。扱ったら true（打った文字そのものは IME の経路で入る）。
    fn field_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let shift = event.keystroke.modifiers.shift;
        let field = self.field;
        if field == Field::Password {
            match event.keystroke.key.as_str() {
                "escape" => self.password_cancel(cx),
                "enter" => self.password_submit(cx),
                _ => {}
            }
            if matches!(event.keystroke.key.as_str(), "escape" | "enter") {
                return true;
            }
        }
        // Enter は改行（確定は ⌘Enter。`on_key` が受ける）。
        if field == Field::AnnotText
            && let Some(input) = self.active_input()
            && !input.is_composing()
        {
            match event.keystroke.key.as_str() {
                "enter" => {
                    input.replace_multiline(None, "\n");
                    cx.notify();
                    return true;
                }
                "escape" => {
                    self.annot_text_done(true, cx);
                    return true;
                }
                _ => {}
            }
        }
        if field == Field::AnnotProp && self.prop_key(event.keystroke.key.as_str(), cx) {
            return true;
        }
        if field == Field::Form && self.form_key(event, cx) {
            return true;
        }
        let Some(input) = self.active_input() else {
            return false;
        };
        // 変換中のキー（Enter での確定・Esc での取り消しを含む）は IME に任せる。
        if input.is_composing() {
            return false;
        }
        match event.keystroke.key.as_str() {
            "escape" if field == Field::Search => self.close_search(cx),
            "escape" => self.field = Field::None,
            "enter" if field == Field::Search => return self.enter_search(shift, cx),
            "enter" => {
                let text = input.committed();
                let n = match &self.state {
                    State::Ready(v) => v.page_count(),
                    _ => 0,
                };
                self.page_input = LineInput::default();
                self.field = Field::None;
                if let Some(p) = parse_page_input(&text, n) {
                    self.go_to(p, cx);
                }
            }
            "backspace" => input.backspace(),
            "delete" => input.delete(),
            k @ ("left" | "right" | "home" | "end") => input.move_key(k, shift),
            _ => return false,
        }
        cx.notify();
        true
    }

    /// パスワードを打つ欄か。
    fn secret_field(&self) -> bool {
        match self.field {
            Field::Password => true,
            Field::Sign => self
                .sign
                .as_ref()
                .is_some_and(|f| f.focus == sign_ui::Focus::Password),
            _ => false,
        }
    }

    /// ⌘C / ⌘X: 開いている入力欄の選んだ字を写す（切り取る）。中身はログに出さない。
    fn copy_field(&mut self, cut: bool, cx: &mut Context<Self>) {
        if self.secret_field() {
            return;
        }
        // コピーを禁じた PDF の中身（欄の値・本文の字）は写さない。
        let blocked = self.copy_blocked && matches!(self.field, Field::Form | Field::Text);
        let Some(input) = self.active_input().filter(|i| !i.is_composing()) else {
            return;
        };
        let Some(text) = input.selection().and_then(|r| input.text().get(r)) else {
            return;
        };
        if blocked {
            self.error = Some(COPY_BLOCKED);
        } else {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_string()));
            if cut {
                input.replace_multiline(None, "");
            }
        }
        cx.notify();
    }

    /// ⌘V: 開いている入力欄のカーソル位置へ。中身はログに出さない。
    fn paste(&mut self, cx: &mut Context<Self>) {
        let multi = match self.field {
            Field::AnnotText => true,
            Field::Form => self
                .form
                .active
                .and_then(|i| self.form.info.fields.get(i))
                .is_some_and(|f| f.multiline),
            Field::AnnotProp => self
                .annot
                .edit
                .as_ref()
                .is_some_and(|e| e.prop == annotate_ui::Prop::Memo),
            _ => false,
        };
        let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) else {
            return;
        };
        let text = ui_layout::paste_text(&text, multi);
        if let Some(input) = self.active_input()
            && !input.is_composing()
        {
            // 改行が残るのは、複数行の欄のときだけ（`paste_text`）。
            input.replace_multiline(None, &text);
            cx.notify();
        }
    }

    fn enter_search(&mut self, shift: bool, cx: &mut Context<Self>) -> bool {
        self.search_step(!shift, cx);
        true
    }

    /// 見えるページを決め、描く仕事を裏で動かす。古い結果は Viewer が捨てる。
    fn pump(&mut self, dpr: f32, cx: &mut Context<Self>) -> Option<view_mode::Layout> {
        let (vw, vh) = self.view_px;
        let State::Ready(v) = &mut self.state else {
            return None;
        };
        let (layout, mut jobs) = v.plan(vw, vh, dpr);
        if jobs.is_empty() {
            jobs = v.prefetch(vh, dpr);
        }
        let render = Arc::clone(&v.doc.render);
        for job in jobs {
            let render = Arc::clone(&render);
            let live = v.live(&job);
            cx.spawn(async move |this, cx| {
                for (key, scale) in job.low.into_iter().chain([job.full]) {
                    // 速いスクロール中は低解像度だけ。本解像度は止まってから。
                    if key == job.full.0 {
                        loop {
                            let now = cx.background_executor().now();
                            let left = this.update(cx, |app, _| match &app.state {
                                State::Ready(v) => v.settle_left(now),
                                _ => None,
                            });
                            let Ok(Some(left)) = left else { break };
                            cx.background_executor().timer(left).await;
                        }
                    }
                    let r = Arc::clone(&render);
                    let page = job.page;
                    let wanted = Arc::clone(&live);
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            wanted
                                .load(Ordering::Relaxed)
                                .then(|| r(page, scale).map(|p| render_cache::image_of(&p)))
                        })
                        .await;
                    let r = Arc::clone(&render);
                    let Some(result) = result else {
                        let _ = this.update(cx, |app, cx| {
                            if let State::Ready(v) = &mut app.state
                                && Arc::ptr_eq(&v.doc.render, &r)
                            {
                                v.cancelled(&job);
                                cx.notify();
                            }
                        });
                        break;
                    };
                    let _ = this.update(cx, |app, cx| {
                        // 文書が入れ替わったあとの古い結果は捨てる（ページの番号が変わる）。
                        if matches!(&app.state, State::Ready(v) if Arc::ptr_eq(&v.doc.render, &r)) {
                            app.deliver(&job, key, result, cx)
                        }
                    });
                }
            })
            .detach();
        }
        Some(layout)
    }

    fn deliver(
        &mut self,
        job: &Job,
        key: render_cache::Key,
        result: Result<Arc<gpui::Image>, ppew_pdfcore::load::OpenError>,
        cx: &mut Context<Self>,
    ) {
        if let State::Ready(v) = &mut self.state
            && v.apply(job, key, result)
        {
            cx.notify();
        }
        // 認識の読み込みは、1ページ目が本解像度で出てから（開くのを遅くしない）。
        if key == job.full.0 {
            ocr_ui::start_warm_up(cx);
        }
    }

    fn toggle_reader(&mut self, cx: &mut Context<Self>) {
        if !self.form_commit() || self.text_keep(cx) {
            cx.notify();
            return;
        }
        // 打ちかけの注釈は捨てずに確定する。
        self.annot_text_done(true, cx);
        let m = reader_mode::Mode::from_reader(self.panels.reader).toggled();
        self.panels.reader = m.is_reader();
        self.text_off();
        // 閲覧モードではファイルを書かない。
        self.ocr_cancel(cx);
        self.ocr.open = false;
        cx.notify();
    }

    fn with_viewer(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Viewer, (f32, f32))) {
        let px = self.view_px;
        if let State::Ready(v) = &mut self.state {
            f(v, px);
            cx.notify();
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let cmd = ks.modifiers.secondary(cx);
        let key = ks.key.as_str();
        let ready = matches!(self.state, State::Ready(_));
        let (shift, alt) = (ks.modifiers.shift, ks.modifiers.alt);
        match ui_layout::window_key(key, cmd, shift, alt) {
            Some(WindowKey::Close) => {
                cx.stop_propagation();
                // ⌘Q はほかの窓も閉じる（未保存の窓はそれぞれが聞く）。
                if key == "q" {
                    ppew_ui::about::close(cx);
                    let this = window.window_handle();
                    for other in cx.windows().into_iter().filter(|w| *w != this) {
                        if let Some(other) = other.downcast::<PdfApp>() {
                            // 閉じている途中の窓は飛ばす。
                            let _ =
                                other.update(cx, |app, window, cx| app.close_window(window, cx));
                        }
                    }
                }
                self.close_window(window, cx);
                return;
            }
            // 結合の画面が出ている間は開かない（起動画面の窓が閉じ、書き込み中の結合が切れる）。
            Some(WindowKey::Open) if self.merge.is_none() => {
                cx.stop_propagation();
                return self.pick_and_open(window, cx);
            }
            Some(WindowKey::Open) | None => {}
        }
        if self.versions.is_some() {
            return self.versions_key(event, window, cx);
        }
        if cmd && key == "p" && !shift && !alt {
            cx.stop_propagation();
            if self.merge.is_none() && !self.modal_open() && self.field != Field::Password {
                self.run_command(command_palette::Command::Print, window, cx);
            }
            return;
        }
        // 入力欄の全選択と貼り付け（ダイアログの ⌘ 止めより先）。
        if cmd && key == "a" && !shift && !alt && self.field_focused(window) {
            cx.stop_propagation();
            if let Some(input) = self.active_input() {
                input.select_all();
                cx.notify();
            }
            return;
        }
        if cmd
            && key == "enter"
            && self.field == Field::AnnotText
            && self.field_focused(window)
            && self.active_input().is_some_and(|i| !i.is_composing())
        {
            cx.stop_propagation();
            return self.annot_text_done(true, cx);
        }
        if cmd && (key == "c" || key == "x") && !shift && !alt && self.field_focused(window) {
            cx.stop_propagation();
            return self.copy_field(key == "x", cx);
        }
        if cmd && key == "v" && !shift && !alt && self.field_focused(window) {
            cx.stop_propagation();
            return self.paste(cx);
        }
        if self.palette.is_none() {
            let composing = self.active_input().is_some_and(|i| i.is_composing());
            let on_button = ![&self.focus, &self.search_focus, &self.page_focus]
                .iter()
                .any(|h| h.is_focused(window));
            match ui_layout::common_key(key, cmd, shift, alt, composing, on_button) {
                Some(CommonKey::FocusNext) => return self.on_tab(false, window, cx),
                Some(CommonKey::FocusPrev) => return self.on_tab(true, window, cx),
                // 押すのは GPUI（キーを離したとき）。
                Some(CommonKey::ButtonPress) => return,
                None => {}
            }
        }
        if self.file_menu && !cmd {
            return;
        }
        if self.merge.is_some() {
            self.merge_key(event, window, cx);
            return;
        }
        if !cmd
            && self.field == Field::None
            && self.page_grid_shown()
            && self.palette.is_none()
            && !self.modal_open()
            && self.page_grid_key(event, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        if self.summary.dialog.is_some() {
            if key == "escape" {
                self.summary_close(cx);
                cx.stop_propagation();
            }
            return;
        }
        if self.preflight.open() {
            if key == "escape" {
                self.preflight_close(cx);
                cx.stop_propagation();
            }
            return;
        }
        if key == "escape"
            && self.field == Field::None
            && self.palette.is_none()
            && !self.modal_open()
            && self.peek.card.is_some()
        {
            self.peek_close(cx);
            cx.stop_propagation();
            return;
        }
        if key == "escape" && self.page_menu_close(cx) {
            cx.stop_propagation();
            return;
        }
        // ダイアログや段落の入力中は下の画面へ通さない（⌘F の後の文字が検索欄に入る）。
        if cmd && (self.field == Field::Password || self.modal_open()) {
            cx.stop_propagation();
            return;
        }
        if self.sig_open() && !cmd {
            if self.sig_key(event, cx) {
                cx.stop_propagation();
                return;
            }
            if self.sigui.register.is_some() {
                return;
            }
        }
        if self.sign.is_some() && !cmd {
            if self.sign_key(event, window, cx) {
                cx.stop_propagation();
                return;
            }
            if self
                .sign
                .as_ref()
                .is_some_and(|f| f.stage == sign_ui::Stage::Setup)
            {
                return;
            }
        }
        if ready && command_palette::is_palette_key(key, cmd, ks.modifiers.shift) {
            self.toggle_palette(window, cx);
            cx.stop_propagation();
            return;
        }
        if self.palette.is_some() {
            // 開いている間は、文書への ⌘ 系のショートカットを通さない。
            // 止めると IME を使わない英字が欄に届かない（gpui_macos window.rs の handle_key_event）。
            if self.palette_key(event, window, cx) || (!cmd && self.field_key(event, cx)) {
                cx.stop_propagation();
            }
            return;
        }
        if self.field == Field::Text
            && !cmd
            && self.field_focused(window)
            && self.text_key(event, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        match ui_layout::route_key(ready, self.field_focused(window), cmd) {
            KeyRoute::Ignore => return,
            KeyRoute::Field => {
                let was = self.field;
                if self.field_key(event, cx) {
                    cx.stop_propagation();
                }
                if was != Field::None && self.field == Field::None {
                    window.focus(&self.focus, cx);
                }
                return;
            }
            KeyRoute::Shortcut => {}
        }
        if reader_mode::is_toggle_shortcut(cmd, ks.modifiers.shift, key) {
            self.toggle_reader(cx);
            cx.stop_propagation();
            return;
        }
        match (cmd, key) {
            (true, "g") if ks.modifiers.alt => self.open_page_field(window, cx),
            (true, "f") => self.open_search(window, cx),
            (true, "g") => self.search_step(!ks.modifiers.shift, cx),
            (true, "s") if ks.modifiers.shift => self.save_as(false, window, cx),
            (true, "s") => self.save_annotations(window, cx),
            (true, "c") => self.copy_selection(cx),
            (true, "a") => self.select_page(cx),
            (false, "escape") if self.select.is_some() => {
                self.select = None;
                cx.notify();
            }
            (false, "home") => self.with_viewer(cx, |v, _| v.goto_page(0)),
            (false, "end") => self.with_viewer(cx, |v, _| v.goto_page(usize::MAX)),
            (false, "]" | "[") if self.annot.tool.is_none() => self.select_step(key == "]", cx),
            (false, "left" | "right" | "up" | "down")
                if self.annot.selected.is_some() && self.annot.tool.is_none() =>
            {
                self.nudge_key(key, ks.modifiers.shift, ks.modifiers.alt, cx)
            }
            (false, "left" | "right" | "up" | "down")
                if self.annot.tool.is_none() && self.form_arrow(key, cx) => {}
            (false, "escape")
                if self.annot.tool.is_some()
                    || self.annot.selected.is_some()
                    || self.form.active.is_some() =>
            {
                if self.form.open_choice.take().is_none() {
                    self.annot.tool = None;
                    self.annot.selected = None;
                    self.annot.draft = None;
                    self.annot.moving = None;
                    self.form.active = None;
                }
                cx.notify();
            }
            (false, "escape") if self.search.open => {
                self.close_search(cx);
                window.focus(&self.focus, cx);
            }
            (false, "space" | "enter") if self.form.active.is_some() => {
                self.form_activate_key(cx);
                cx.stop_propagation();
            }
            (true, "z") if ks.modifiers.shift => self.history_step(true, window, cx),
            (true, "z") => self.history_step(false, window, cx),
            (false, "delete" | "backspace") if self.annot.selected.is_some() => {
                self.delete_selection(cx)
            }
            (true, "=" | "+") => self.with_viewer(cx, |v, _| v.set_zoom(zoom_in(v.zoom))),
            (true, "-") => self.with_viewer(cx, |v, _| v.set_zoom(zoom_out(v.zoom))),
            (true, "0") => self.with_viewer(cx, |v, _| v.set_zoom(1.0)),
            (true, "1") => self.with_viewer(cx, |v, p| v.fit_width(p.0)),
            (true, "2") => self.with_viewer(cx, |v, p| v.fit_page(p.0, p.1)),
            (false, "pagedown" | "right") => self.with_viewer(cx, |v, _| v.step_page(true)),
            (false, "pageup" | "left") => self.with_viewer(cx, |v, _| v.step_page(false)),
            (false, "down") => self.with_viewer(cx, |v, _| v.scroll_by(0.0, 40.0)),
            (false, "up") => self.with_viewer(cx, |v, _| v.scroll_by(0.0, -40.0)),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn toggle_file_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_menu {
            return self.close_file_menu(window, cx);
        }
        self.file_menu = true;
        window.focus(&self.over, cx);
        cx.notify();
    }

    fn close_file_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.file_menu = false;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// 左右の欄を開け閉めし、次に開いたときのために覚える。
    fn toggle_side(&mut self, left: bool, cx: &mut Context<Self>) {
        let side = if left {
            &mut self.panels.left
        } else {
            &mut self.panels.right
        };
        *side = !*side;
        if let Some(dir) = &self.settings_dir {
            settings::save_panels(dir, self.panels.left, self.panels.right);
        }
        cx.notify();
    }

    /// 覚えていた欄の開閉と最近使ったファイルを読み、開くファイルを記録する。
    fn use_settings(&mut self, dir: PathBuf, path: Option<&std::path::Path>) {
        (self.panels.left, self.panels.right) = settings::panels(&dir);
        if let Some(p) = path.filter(|p| p.is_file()) {
            // 別の場所から開いても同じ物と分かるように絶対パスで持つ。
            settings::add_recent(&dir, &std::path::absolute(p).unwrap_or_else(|_| p.into()));
        }
        self.recent = settings::recent(&dir);
        self.settings_dir = Some(dir);
    }

    /// ダイアログを開いている（Tab を中に留める）。
    fn modal_open(&self) -> bool {
        matches!(self.state, State::Locked { .. })
            || self.merge.is_some()
            || self.text.edit.is_some()
            || self.annot.pending.is_some()
            || self.summary.dialog.is_some()
            || self.preflight.open()
            || self.sigui.register.is_some()
            || self.sigui.menu.is_some()
            || self.sigui.cert_view.is_some()
            || self
                .sign
                .as_ref()
                .is_some_and(|f| f.stage == sign_ui::Stage::Setup)
    }

    /// Tab / Shift+Tab: フォームの欄、なければ次のボタン・欄へ。ダイアログ中はその中だけを回る。
    fn on_tab(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        cx.notify();
        let at_root = self.focus.is_focused(window);
        // 署名の設定は、まずパスワードと名前の欄を行き来する。
        if at_root
            && let Some(f) = &mut self.sign
            && f.stage == sign_ui::Stage::Setup
            && let Some(next) = f.focus.step(back)
        {
            f.focus = next;
            return;
        }
        let modal = self.modal_open();
        // 欄の列の端を出る Tab は、下の焦点移動へ。
        if !modal
            && at_root
            && self.form.fillable()
            && !self.form.info.fields.is_empty()
            && self.form_tab(back, cx)
        {
            return;
        }
        let input = matches!(
            self.field,
            Field::Password
                | Field::Sign
                | Field::SigName
                | Field::Merge
                | Field::Text
                | Field::AnnotText
        );
        // shortcut: 窓の Tab の順を回して箱の中を探す（上限つき）。gpui に焦点の閉じ込めができたら置き換える。
        for _ in 0..1000 {
            if back {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            if !modal
                || self.modal_focus.contains_focused(window, cx)
                || (input && self.focus.is_focused(window))
            {
                break;
            }
        }
        if self.focus.is_focused(window)
            && let Some(f) = &mut self.sign
        {
            f.focus = if back {
                sign_ui::Focus::Reason
            } else {
                sign_ui::Focus::Password
            };
        }
    }

    /// ダイアログの箱。箱の中の地を押しても、入力欄の焦点を保つ。
    fn modal_card<E: InteractiveElement>(&self, card: E, cx: &mut Context<Self>) -> E {
        card.track_focus(&self.modal_focus).on_mouse_down(
            MouseButton::Left,
            cx.listener(|app, _, window, cx| {
                // ボタンが先に焦点を取ったときはそのまま。
                if !window.default_prevented() {
                    window.focus(&app.focus, cx);
                    window.prevent_default();
                }
            }),
        )
    }

    /// 道具バーの「フォーム」: 次の欄へ入る。
    fn open_form(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.tool_tab = screen::ToolTab::Form;
        if self.form.fillable() && !self.form.info.fields.is_empty() {
            // 端の欄の先は反対の端へ。
            if !self.form_tab(back, cx) {
                self.form_tab(back, cx);
            }
        } else {
            self.annot.status = Some("この PDF には記入できる欄がありません");
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// 道具を選んでいないとき、現在のページの注釈を順に選ぶ（`]` / `[`）。
    fn select_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let State::Ready(v) = &self.state else {
            return;
        };
        let mode = self.edit_mode();
        let page = v.current;
        self.annot.status = if self.annot.select_step(mode, page, forward) {
            None
        } else {
            Some("このページに選べる注釈がありません")
        };
        cx.notify();
    }

    /// 選んでいる注釈を矢印キーで 1pt（⇧で 10pt）動かす。⌥（Alt）を足すと署名などの大きさを変える。
    fn nudge_key(&mut self, key: &str, shift: bool, resize: bool, cx: &mut Context<Self>) {
        let State::Ready(v) = &self.state else {
            return;
        };
        let Some(page) = self
            .annot
            .selected
            .and_then(|i| self.annot.model.annotations.get(i))
            .map(|e| e.value.page)
        else {
            return;
        };
        let d = if shift { 10.0 } else { 1.0 };
        let (dx, dy) = match key {
            "left" => (-d, 0.0),
            "right" => (d, 0.0),
            "up" => (0.0, -d),
            _ => (0.0, d),
        };
        let mode = self.edit_mode();
        let geom = page_geom(v, page);
        if resize {
            self.annot.resize_selected(mode, &geom, dx, dy);
        } else {
            self.annot.nudge_selected(mode, &geom, dx, dy);
        }
        cx.notify();
    }

    /// 注釈の道具で押した。ページの上でなければ・道具が無ければ・閲覧中なら何もしない。
    fn annot_down(
        &mut self,
        e: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 欄の外を押した: 打った文字を確定し、欄の選びも外す（矢印が欄の値に効かないように）。
        cx.notify();
        if !self.form_commit() {
            return;
        }
        self.form.active = None;
        self.form.open_choice = None;
        if self.sig_placing() {
            return self.sig_down(e, cx);
        }
        if self.sign_placing() {
            return self.sign_down(e, cx);
        }
        // 本文の入力中は、ページを押しても何も起きない（打った文字を捨てない）。
        if self.annot.pending.is_some() {
            return;
        }
        self.select = None;
        if self.text.on && self.annot.tool.is_none() && !self.panels.reader {
            return self.text_down(e, window, cx);
        }
        let State::Ready(v) = &self.state else {
            return;
        };
        let Some(cb) = self.canvas_bounds.get() else {
            return;
        };
        let mode = self.edit_mode();
        let (ox, oy): (f32, f32) = (cb.origin.x.into(), cb.origin.y.into());
        let pos = (f32::from(e.position.x) - ox, f32::from(e.position.y) - oy);
        let layout = v.layout();
        let off_x = ((self.view_px.0 - layout.width) / 2.0).max(0.0) - v.scroll.0;
        let Some(b) = annotate_ui::box_at(&layout.boxes, off_x, v.scroll.1, pos) else {
            return;
        };
        let disp = v.doc.sizes[b.page];
        let p = annotate_ui::to_display(b, disp, off_x, v.scroll.1, pos);
        // 道具が無いときは、作った注釈を選んで動かし始める。
        let page = b.page;
        if e.click_count == 2
            && self.annot.tool.is_none()
            && mode.allows_edit()
            && self.page_double_click(page, p, window, cx)
        {
            return;
        }
        let State::Ready(v) = &self.state else {
            return;
        };
        // 閲覧中は道具が残っていても、文字を選ぶだけ。
        if self.annot.tool.is_none() || self.panels.reader {
            // 注釈の上ならつかむ。それ以外は文字を選び始める。
            if !self.annot.select_at(mode, &page_geom(v, page), page, p) {
                self.select = Some(text_select::Selection::start(page, p));
                self.load_lines(page, cx);
            }
            cx.notify();
            return;
        }
        let Some(d) = annotate_ui::Draft::begin(self.annot.tool, mode, page, p) else {
            return;
        };
        self.load_lines(page, cx);
        self.annot.draft = Some(d);
        cx.notify();
    }

    /// そのページの文字の行を裏で読む（マーカーと文字の選択が使う）。
    fn load_lines(&mut self, page: usize, cx: &mut Context<Self>) {
        let State::Ready(v) = &self.state else {
            return;
        };
        if self.annot.lines.as_ref().is_some_and(|(q, _)| *q == page) {
            return;
        }
        self.annot.lines = None;
        let f = Arc::clone(&v.doc.text_lines);
        cx.spawn(async move |this, cx| {
            let r = cx.background_executor().spawn(async move { f(page) }).await;
            let _ = this.update(cx, |app, cx| {
                if let Ok(l) = r {
                    app.annot.lines = Some((page, l));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 選んでいる部分の矩形と文字。
    fn selection(&self) -> Option<(usize, Vec<[f32; 4]>, String)> {
        let sel = self.select.as_ref()?;
        let (_, lines) = self.annot.lines.as_ref().filter(|(p, _)| *p == sel.page)?;
        let (rects, text) = text_select::selected(lines, sel);
        Some((sel.page, rects, text))
    }

    fn copy_selection(&mut self, cx: &mut Context<Self>) {
        let Some((_, _, text)) = self.selection().filter(|s| !s.2.is_empty()) else {
            return;
        };
        if self.copy_blocked {
            self.error = Some(COPY_BLOCKED);
        } else {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
        cx.notify();
    }

    /// 選んでいる部分を囲む範囲を表にして写す。Sheets にはタブ区切り、Slides・Writer には表が貼れる。
    fn copy_table(&mut self, cx: &mut Context<Self>) {
        let Some((page, rects, _)) = self.selection().filter(|s| !s.1.is_empty()) else {
            return;
        };
        if self.copy_blocked {
            self.error = Some(COPY_BLOCKED);
            cx.notify();
            return;
        }
        let State::Ready(v) = &self.state else {
            return;
        };
        let area = rects.iter().skip(1).fold(rects[0], |a, r| {
            [
                a[0].min(r[0]),
                a[1].min(r[1]),
                a[2].max(r[2]),
                a[3].max(r[3]),
            ]
        });
        let f = Arc::clone(&v.doc.table);
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { f(page, area) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Ok(Some(g)) = r {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string_with_metadata(
                        g.tsv(),
                        g.table.encode(),
                    ));
                    app.annot.status = Some(if g.unsure.is_empty() {
                        TABLE_COPIED
                    } else {
                        TABLE_UNSURE
                    });
                } else {
                    app.error = Some(NOT_TABLE);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// ⌘A: 今のページの文字を全部選ぶ。
    fn select_page(&mut self, cx: &mut Context<Self>) {
        let State::Ready(v) = &self.state else {
            return;
        };
        let page = v.current;
        self.annot.selected = None;
        self.select = Some(text_select::Selection::all(page));
        self.load_lines(page, cx);
        cx.notify();
    }

    fn annot_move(&mut self, e: &gpui::MouseMoveEvent, cx: &mut Context<Self>) {
        if self.sig_placing() {
            return self.sig_move(e, cx);
        }
        if self.sign_placing() {
            return self.sign_move(e, cx);
        }
        let (State::Ready(v), Some(cb)) = (&self.state, self.canvas_bounds.get()) else {
            return;
        };
        if e.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let selecting = self.select.filter(|s| s.dragging).map(|s| s.page);
        let Some(page) = self
            .annot
            .draft
            .as_ref()
            .map(|d| d.page)
            .or(self.annot.moving.map(|m| m.page))
            .or(selecting)
        else {
            return;
        };
        let (ox, oy): (f32, f32) = (cb.origin.x.into(), cb.origin.y.into());
        let pos = (f32::from(e.position.x) - ox, f32::from(e.position.y) - oy);
        let layout = v.layout();
        let off_x = ((self.view_px.0 - layout.width) / 2.0).max(0.0) - v.scroll.0;
        if let Some(b) = layout.boxes.iter().find(|b| b.page == page) {
            let p = annotate_ui::to_display(b, v.doc.sizes[page], off_x, v.scroll.1, pos);
            if let Some(s) = self.select.as_mut().filter(|s| s.dragging) {
                s.to = p;
            } else if let Some(d) = &mut self.annot.draft {
                d.update(p);
            } else {
                self.annot.drag(p);
            }
            cx.notify();
        }
    }

    fn annot_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sig_placing() {
            return self.sig_up(cx);
        }
        if self.sign_placing() {
            return self.sign_up(cx);
        }
        let dragged = self
            .select
            .as_mut()
            .is_some_and(|s| std::mem::replace(&mut s.dragging, false));
        // 引いて文字を選んだら、押した所のマーカーの選びは外す（Delete が注釈に届かないように）。
        if dragged && self.selection().is_some_and(|s| !s.2.is_empty()) {
            self.annot.selected = None;
            cx.notify();
        }
        let State::Ready(v) = &self.state else {
            return;
        };
        if let Some(m) = self.annot.moving {
            let mode = self.edit_mode();
            self.annot.drop_move(mode, &page_geom(v, m.page));
            cx.notify();
            return;
        }
        let Some(page) = self.annot.draft.as_ref().map(|d| d.page) else {
            return;
        };
        self.annot.commit(&page_geom(v, page));
        if self.annot.pending.is_some() {
            self.field = Field::AnnotText;
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// 選んでいる注釈を削除し、戻せることを状態行に出す。
    pub(crate) fn delete_selection(&mut self, cx: &mut Context<Self>) {
        let had = self.annot.selected.is_some();
        self.annot_edit(cx, |a, m| {
            a.delete_selected(m);
        });
        if had && self.annot.selected.is_none() {
            self.annot.status = Some(if cfg!(target_os = "macos") {
                "注釈を削除しました（⌘Z で戻せます）"
            } else {
                "注釈を削除しました（Ctrl+Z で戻せます）"
            });
        }
    }

    /// 付箋・文字の本文の入力を終える。`ok` なら確定、そうでなければ取りやめる。
    fn annot_text_done(&mut self, ok: bool, cx: &mut Context<Self>) {
        if self.saving || self.annot.pending.is_none() {
            return;
        }
        if ok {
            let mode = self.edit_mode();
            if let (Some(q), State::Ready(v)) = (&self.annot.pending, &self.state) {
                let geom = page_geom(v, q.created.annotation.page);
                self.annot.fit_pending(mode, &geom);
            }
            self.annot.status = None;
            self.annot.confirm_text(mode);
        } else {
            self.annot.pending = None;
        }
        if self.annot.pending.is_some() {
            self.error = Some(match self.annot.status {
                Some(t) => t,
                None => "この本文は追加できません。短くしてください",
            });
        } else if self.field == Field::AnnotText {
            self.field = Field::None;
        }
        cx.notify();
    }

    /// 付箋・文字の本文の入力欄（画面の下に重ねる）。
    fn annot_text_view(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let p = self.annot.pending.as_ref()?;
        let (entity, focus, cell) = (cx.entity(), self.focus.clone(), self.input_bounds.clone());
        let ok_label = if p.edit.is_some() {
            if cfg!(target_os = "macos") {
                "決定（⌘Enter）"
            } else {
                "決定（Ctrl+Enter）"
            }
        } else {
            if cfg!(target_os = "macos") {
                "追加（⌘Enter）"
            } else {
                "追加（Ctrl+Enter）"
            }
        };
        // 注釈を置く場所のすぐそばに出す（窓からはみ出すときは内側へ寄せる）。
        let at = self.annot_window_point(&p.created.annotation);
        let field = ppew_ui::a11y::named(
            div().id("annot-text-field"),
            gpui::Role::TextInput,
            "注釈の文字",
        )
        .aria_value(p.input.text().to_string())
        .debug_selector(|| "annot-text-field".into())
        .relative()
        // shortcut: 長い文はカーソルを追って動かない（手で送る）。
        .max_h(px(240.0))
        .overflow_y_scroll()
        .p_1()
        .border_1()
        .border_color(screen::APP.accent)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|app, _, window, cx| {
                app.field = Field::AnnotText;
                window.focus(&app.focus, cx);
                cx.notify();
            }),
        )
        .child(
            div()
                .when(p.input.is_composing(), |d| d.underline())
                .child(with_caret(&p.input, screen::APP.tint)),
        )
        .child(
            gpui::canvas(
                move |b, _, _| cell.set(Some(b)),
                move |bounds, (), window, cx| {
                    window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx)
                },
            )
            .absolute()
            .size_full(),
        );
        let card = div()
            .w(px(320.0))
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .bg(theme::PANEL)
            .border_1()
            .border_color(theme::BORDER)
            .rounded_md()
            .occlude()
            .child(screen::note("注釈の本文（Enter で改行）"))
            .child(field)
            .child(
                screen::row()
                    .child(
                        button::normal("annot-text-ok", ok_label, APP)
                            .on_click(cx.listener(|app, _, _, cx| app.annot_text_done(true, cx))),
                    )
                    .child(
                        button::normal("annot-text-cancel", "やめる", APP)
                            .on_click(cx.listener(|app, _, _, cx| app.annot_text_done(false, cx))),
                    ),
            );
        Some(gpui::deferred(
            gpui::anchored()
                .position(at)
                .snap_to_window_with_margin(px(8.0))
                .child(self.modal_card(card, cx)),
        ))
    }

    /// 編集の操作を画面の状態に適用したあとの共通の後始末。
    fn annot_edit(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut annotate_ui::AnnotState, reader_mode::Mode),
    ) {
        if self.saving {
            self.annot.status = Some("保存しています…");
            cx.notify();
            return;
        }
        if !self.prop_commit() {
            cx.notify();
            return;
        }
        let mode = self.edit_mode();
        let shown = self.annot.live();
        f(&mut self.annot, mode);
        // 消した注釈はページの画像に残って見えるので、待たずに保存して描き直す。
        self.save_now |= self.annot.live() < shown;
        // 元に戻す・やり直すで変わった記入を、欄の表示と保存の値に合わせる。
        self.form.sync_from(&self.annot.model.fields);
        self.error = None;
        self.annot.status = None;
        cx.notify();
    }

    /// ⌘S: 変更を追記保存して、保存した PDF を開き直す。
    fn save_annotations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_then(window, false, cx);
    }

    /// 保存。元のファイルは、開いた時点の控えを作ってから、一時ファイルを経て差し替える。
    /// `close` なら保存できたあとで窓を閉じる。
    fn save_then(&mut self, window: &mut Window, close: bool, cx: &mut Context<Self>) {
        // 入力中の欄の値を受け付けられないときも、ほかの欄と注釈は保存し、その欄は保存していないと出す。
        let mut held = false;
        if !self.form_commit() {
            cx.notify();
            if self.field != Field::Form {
                return;
            }
            held = true;
        }
        let mode = reader_mode::Mode::from_reader(self.panels.reader);
        if self.saving || !mode.allows_save() || !matches!(self.state, State::Ready(_)) {
            return;
        }
        if self.path.is_none() {
            self.error = Some(ERR_NO_PATH);
            cx.notify();
            return;
        };
        if self.annot.pending.is_some() {
            self.annot_text_done(true, cx);
            // 適用できなければ、入力を残して保存しない。
            if self.annot.pending.is_some() {
                return;
            }
        }
        if self.writing {
            self.close_after_save |= close;
            return;
        }
        // 外で変わっている間は、通知の帯で選ぶまで書かない。
        if self.external_now(cx) {
            return;
        }
        if held {
            self.error = Some(ERR_FIELD_HELD);
        }
        if !self.changed() {
            if held {
                cx.notify();
                return;
            }
            self.annot.status = Some("保存する変更はありません");
            if close {
                self.close_ok = true;
                window.remove_window();
            }
            cx.notify();
            return;
        }
        self.close_after_save = close;
        self.write_changes(None, window, cx);
        if held {
            self.error = Some(ERR_FIELD_HELD);
            cx.notify();
        }
    }

    /// 印刷（⌘P）: 未保存の変更を含む写しを一時フォルダに書き、閲覧ソフトで開く。元のファイルは書かない。
    fn print(&mut self, cx: &mut Context<Self>) {
        self.print_error = None;
        self.error = None;
        cx.notify();
        // 書いている最中は、記入の差分が取れない。
        if self.saving || self.writing {
            self.annot.status = Some("保存しています…");
            return;
        }
        if self.text_keep(cx) || !self.form_commit() {
            return;
        }
        self.annot_text_done(true, cx);
        if self.annot.pending.is_some() || !matches!(self.state, State::Ready(_)) {
            return;
        }
        let Some(job) = self.job() else {
            return;
        };
        let name = job
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move {
                    let path = print::temp_pdf(&name)?;
                    autosave::print_copy(&job, &path)?;
                    print::open(&path)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                match done {
                    Ok(()) => app.annot.status = Some(print::MSG_OPENED),
                    Err(e) => app.print_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn job(&self) -> Option<autosave::Job> {
        Some(autosave::Job {
            path: self.path.clone()?,
            base: self.base.clone(),
            known: self.watcher.known(),
            // 記入は `values` で追記する。注釈の保存には欄を渡さない。
            model: Model {
                fields: Vec::new(),
                ..self.annot.model.clone()
            },
            values: self.form.pending(),
            sizes: self
                .form
                .sizes
                .iter()
                .map(|(k, v)| (k.clone(), *v))
                .collect(),
            backup: !self.backed_up,
            password: self.password.clone(),
        })
    }

    /// 注釈・記入を裏で書き、書いた内容を表示し直す。編集の履歴は残す。
    /// `dest` があれば別名で保存して、以後はそのファイルを開いているものにする。
    fn write_changes(
        &mut self,
        dest: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(job) = self.job() else {
            return;
        };
        let edits = self.annot.edits;
        let pw = self.password.clone();
        // 書いている間の編集は、また「未保存」になる。
        self.annot.dirty = false;
        let form_saved = std::mem::replace(&mut self.form.saved, self.form.values.clone());
        let sizes_saved = std::mem::replace(&mut self.form.saved_sizes, self.form.sizes.clone());
        self.writing = true;
        self.error = None;
        self.annot.status = Some("保存しています…");
        cx.spawn_in(window, async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    let path = dest.clone().unwrap_or_else(|| job.path.clone());
                    let done = match &dest {
                        Some(d) => autosave::save_to(job, d)?,
                        None => autosave::run(job)?,
                    };
                    let doc = match page_view::open_document_with(&path, pw) {
                        Ok(page_view::Opened::Doc(d)) => Some(d),
                        _ => None,
                    };
                    Ok::<_, &'static str>((done, doc, dest))
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.writing = false;
                let close = std::mem::take(&mut app.close_after_save);
                match r {
                    Ok((done, doc, dest)) => {
                        // 追記で足した注釈・記入は、前のファイル操作の履歴と混ぜない（古い版へ戻すと失われる）。
                        if app.base.as_ref().is_none_or(|b| **b != *done.base) {
                            app.file_hist.clear();
                        }
                        app.base = Some(done.base);
                        app.watcher.saved(done.stamp);
                        app.save_failed = false;
                        app.drop_rescue();
                        // 別名で保存した先は、次に書く前に控えを取る。
                        app.backed_up = dest.is_none();
                        if let Some(dest) = dest {
                            window.set_window_title(&ui_layout::window_title(Some(&dest)));
                            app.base_dir = dest.parent().map(PathBuf::from);
                            app.path = Some(dest);
                            app.saved_password = false;
                        }
                        app.annot.status = Some("保存しました");
                        match (doc, &mut app.state) {
                            (Some(doc), State::Ready(v)) => {
                                v.replace_doc(doc);
                                app.shown = edits;
                                app.load_signatures(cx);
                            }
                            _ => {
                                app.error =
                                    Some("保存しましたが、開き直せませんでした。開き直してください")
                            }
                        }
                        // 書いている間の編集があれば、それも書いてから閉じる。
                        if close && app.should_close(window, cx) {
                            app.close_ok = true;
                            window.remove_window();
                        }
                    }
                    Err(t) => {
                        app.annot.dirty = true;
                        app.form.saved = form_saved;
                        app.form.saved_sizes = sizes_saved;
                        app.save_failed = true;
                        app.annot.status = None;
                        app.error = Some(t);
                        app.external_now(cx);
                        app.keep_rescue(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// 編集があれば、手が止まって2秒後の保存を予約し直す（編集の入口が多いので、描画の時に1か所で見る）。
    fn watch_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.seen.0 == self.annot.edits
            && self.seen.1 == self.form.values
            && self.seen.2 == self.form.sizes
        {
            return;
        }
        self.rescue_due = true;
        self.seen = (
            self.annot.edits,
            self.form.values.clone(),
            self.form.sizes.clone(),
        );
        let mut wait = if std::mem::take(&mut self.save_now) {
            std::time::Duration::ZERO
        } else {
            ppew_ui::files::DELAY
        };
        self.autosave_task = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                if !wait.is_zero() {
                    cx.background_executor().timer(wait).await;
                }
                wait = ppew_ui::files::DELAY;
                let done = this.update_in(cx, |app, window, cx| app.autosave(window, cx));
                if !matches!(done, Ok(false)) {
                    break;
                }
            }
        }));
    }

    /// 自動保存を試す。欄の打ちかけは `form.values` に、注釈の本文の打ちかけは `annot.model` に入っていないので、
    /// その編集中でも確定した分は書く。それ以外の打ちかけ・操作の途中・閲覧中は待つ（偽を返すと2秒後にもう一度）。
    /// 失敗したら次の編集まで試さない。
    fn autosave(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.changed() || self.path.is_none() {
            return true;
        }
        let busy = self.saving
            || self.writing
            || self.panels.reader
            || self.lock.is_some()
            || self.annot.draft.is_some()
            || self.annot.moving.is_some()
            || self.text.edit.is_some()
            || self.sign.is_some()
            || self.sig_placing()
            || self.merge.is_some()
            || self.watcher.state() != External::None;
        if self.rescue_due
            && !self.saving
            && !self.writing
            && (self.panels.reader || self.watcher.state() != External::None)
        {
            self.keep_rescue(cx);
        }
        if busy || !matches!(self.state, State::Ready(_)) {
            return false;
        }
        self.write_changes(None, window, cx);
        true
    }

    /// ファイルを直接書き換える操作の後: 編集の状態を作り直す。`base` は開き直した中身（開けなければ None）。
    fn rebase(&mut self, base: Option<Arc<Vec<u8>>>) {
        // ファイル全体を書き換えた操作は、前後の中身を履歴に残す（戻す・やり直しの書き込みは残さない）。
        match (&self.base, &base) {
            _ if std::mem::take(&mut self.file_stepping) => {}
            (Some(b), Some(a)) if !Arc::ptr_eq(b, a) => {
                self.file_hist.record(Arc::clone(b), Arc::clone(a));
            }
            (_, None) => self.file_hist.clear(),
            _ => {}
        }
        self.annot.saved();
        self.context = None;
        // ページの並びが変わると、行き先と戻る先は古い。
        self.peek.reset();
        // 中身が変わったら、読んだ文字の行と選びは古い。
        if !matches!((&self.base, &base), (Some(b), Some(a)) if Arc::ptr_eq(b, a)) {
            self.annot.lines = None;
            self.select = None;
        }
        // 書き換えた後の中身（`base`）にある注釈を読み直す。自動保存の後は `base` が変わらないので読み直さない。
        if let (Some(_), State::Ready(v)) = (&base, &self.state) {
            self.annot.model.annotations = v.doc.annotations.clone();
        }
        self.form.values.clear();
        self.form.saved.clear();
        self.form.sizes.clear();
        self.form.saved_sizes.clear();
        self.annot.model.fields = self.form.model_fields();
        self.base = base;
        self.shown = self.annot.edits;
        self.save_failed = false;
        self.watcher
            .saved(self.path.as_deref().and_then(Stamp::read));
    }

    /// 作った注釈と選びの枠（ページの上のオーバーレイ。移動中は動かした先を出す）。
    fn annot_items_overlay(
        &self,
        v: &Viewer,
        b: &view_mode::PageBox,
        off_x: f32,
    ) -> Option<gpui::Canvas<()>> {
        let geom = page_geom(v, b.page);
        let items: Vec<OverlayItem> = self
            .annot
            .model
            .annotations
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                e.value.page == b.page && e.change != ppew_pdfcore::model::Change::Deleted
            })
            // 画像に描かれているもの（元からある注釈も）は、選んだものだけ枠を出す。
            .filter_map(|(i, e)| {
                let pending = e.change != ppew_pdfcore::model::Change::Unchanged
                    && self.annot.edits != self.shown;
                if !pending && self.annot.selected != Some(i) {
                    return None;
                }
                let mut r = e.value.rect;
                if let Some(m) = self.annot.moving.filter(|m| m.index == i) {
                    r = m.target(&geom);
                }
                let style = e.value.style;
                Some(OverlayItem {
                    rect: geom.rect_to_display(r),
                    color: e.value.color,
                    selected: self.annot.selected == Some(i),
                    grip: self.annot.selected == Some(i) && annotate_ui::resizable(&e.value),
                    // 保存前の物だけ形を描く（保存後はページの画像に出ている）。
                    shape: pending
                        .then(|| annotate_ui::preview(&e.value, r, &geom))
                        .flatten(),
                    width: style.map_or(1.0, |s| s.width),
                    opacity: match e.value.kind {
                        ppew_pdfcore::save::AnnotationKind::Highlight => 0.4,
                        _ => style.map_or(1.0, |s| s.opacity),
                    },
                })
            })
            .collect();
        if items.is_empty() {
            return None;
        }
        let scale = b.w / v.doc.sizes[b.page].0.max(1.0);
        let (l, t) = (off_x + b.x, b.y - v.scroll.1);
        Some(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    for item in &items {
                        let r = item.rect;
                        let pt = |x: f32, y: f32| {
                            gpui::point(
                                bounds.origin.x + px(l + x * scale),
                                bounds.origin.y + px(t + y * scale),
                            )
                        };
                        let c = annotate_ui::to_rgba(item.color);
                        let ink = gpui::Rgba {
                            a: item.opacity,
                            ..c
                        };
                        for prim in item.shape.iter().flatten() {
                            match prim {
                                annotate_ui::Prim::Fill(f) => window.paint_quad(gpui::fill(
                                    Bounds::from_corners(pt(f[0], f[1]), pt(f[2], f[3])),
                                    ink,
                                )),
                                annotate_ui::Prim::Stroke(pts) => {
                                    let w = (item.width * scale).max(1.5);
                                    let mut pb = gpui::PathBuilder::stroke(px(w));
                                    for (i, p) in pts.iter().enumerate() {
                                        if i == 0 {
                                            pb.move_to(pt(p[0], p[1]))
                                        } else {
                                            pb.line_to(pt(p[0], p[1]))
                                        }
                                    }
                                    if let Ok(path) = pb.build() {
                                        window.paint_path(path, ink);
                                    }
                                }
                            }
                        }
                        let b = Bounds::from_corners(pt(r[0], r[1]), pt(r[2], r[3]));
                        // 形を描いた物は、選んだときの枠だけ足す（塗らない）。
                        if item.selected || item.shape.is_none() {
                            let (border, w) = if item.selected {
                                (screen::APP.accent, 2.0)
                            } else {
                                (c, 1.0)
                            };
                            let a = if item.shape.is_some() { 0.0 } else { 0.15 };
                            window.paint_quad(gpui::quad(
                                // 選びの枠は外側に出す（中の文字に重ねない）。
                                if item.selected { b.dilate(px(3.0)) } else { b },
                                px(0.0),
                                gpui::Rgba { a, ..c },
                                px(w),
                                border,
                                gpui::BorderStyle::Solid,
                            ));
                        }
                        if item.grip {
                            // 右下の拡大縮小のつまみ。
                            let c = pt(r[2], r[3]);
                            let h = gpui::point(px(5.0), px(5.0));
                            window.paint_quad(gpui::fill(
                                Bounds::from_corners(c - h, c + h),
                                screen::APP.accent,
                            ));
                        }
                    }
                },
            )
            .absolute()
            .size_full(),
        )
    }

    /// 作成中の注釈の見た目（ページの上のオーバーレイ。ページの画像は描き直さない）。
    fn annot_overlay(
        &self,
        b: &view_mode::PageBox,
        off_x: f32,
        scroll_y: f32,
        disp: (f32, f32),
    ) -> Option<gpui::Canvas<()>> {
        let d = self.annot.draft.clone()?;
        if d.page != b.page {
            return None;
        }
        let scale = b.w / disp.0.max(1.0);
        let (l, t) = (off_x + b.x, b.y - scroll_y);
        Some(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    let pt = |p: [f32; 2]| {
                        gpui::point(
                            bounds.origin.x + px(l + p[0] * scale),
                            bounds.origin.y + px(t + p[1] * scale),
                        )
                    };
                    let color = d.tool.color();
                    let c = gpui::rgba(
                        (u32::from((color[0] * 255.0) as u8) << 24)
                            | (u32::from((color[1] * 255.0) as u8) << 16)
                            | (u32::from((color[2] * 255.0) as u8) << 8)
                            | 0xff,
                    );
                    let faint = gpui::Rgba { a: 0.25, ..c };
                    let stroke = |window: &mut Window, pts: &[[f32; 2]]| {
                        let mut pb = gpui::PathBuilder::stroke(px(2.0));
                        for (i, p) in pts.iter().enumerate() {
                            if i == 0 {
                                pb.move_to(pt(*p))
                            } else {
                                pb.line_to(pt(*p))
                            }
                        }
                        if let Ok(path) = pb.build() {
                            window.paint_path(path, c);
                        }
                    };
                    match d.tool {
                        annotate_ui::Tool::Ink => stroke(window, &d.points),
                        annotate_ui::Tool::Line | annotate_ui::Tool::Arrow => {
                            stroke(window, &[d.start, d.cur])
                        }
                        annotate_ui::Tool::Note => {}
                        tool => {
                            let r = d.preview_rect();
                            let (a, z) = (pt([r[0], r[1]]), pt([r[2], r[3]]));
                            let bb = Bounds::from_corners(a, z);
                            let radius = if tool == annotate_ui::Tool::Circle {
                                (bb.size.width.min(bb.size.height)) / 2.0
                            } else {
                                px(0.0)
                            };
                            let fillc = if matches!(
                                tool,
                                annotate_ui::Tool::Square | annotate_ui::Tool::Circle
                            ) {
                                gpui::Rgba { a: 0.0, ..c }
                            } else {
                                faint
                            };
                            window.paint_quad(gpui::quad(
                                bb,
                                radius,
                                fillc,
                                px(2.0),
                                c,
                                gpui::BorderStyle::Solid,
                            ));
                        }
                    }
                },
            )
            .absolute()
            .size_full(),
        )
    }

    fn on_pinch(&mut self, e: &gpui::PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.with_viewer(cx, |v, _| v.set_zoom(v.zoom * (1.0 + e.delta)));
    }

    fn on_scroll(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let d = e.delta.pixel_delta(px(20.0));
        let (dx, dy): (f32, f32) = (d.x.into(), d.y.into());
        if e.modifiers.secondary(cx) {
            self.with_viewer(cx, |v, _| v.set_zoom(wheel_zoom(v.zoom, dy)));
        } else if let State::Ready(v) = &mut self.state {
            v.note_wheel(dy, cx.background_executor().now());
            v.scroll_by(-dx, -dy);
            cx.notify();
        }
    }

    /// 「開く」。選んだら別のウィンドウで開き、起動・失敗の画面は閉じる。
    fn pick_and_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 文書を開いている窓は閉じない（未保存の確認を通らずに消えないように）。
        let replace = matches!(self.state, State::NoFile | State::Failed(_));
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |_, cx| {
            if let Ok(Ok(Some(v))) = rx.await {
                let _ = cx.update(|window, cx| open_each(v, replace, window, cx));
            }
        })
        .detach();
    }

    /// 画面に落とした PDF は別の窓で開く（開いている文書の未保存の変更には触らない）。
    fn open_dropped(
        &mut self,
        dropped: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let files = pdf_files(dropped);
        if files.is_empty() {
            self.error = Some(DROP_NOT_PDF_TEXT);
            cx.notify();
            return;
        }
        let replace = matches!(self.state, State::NoFile | State::Failed(_));
        // いま描いている窓の中から窓を開くので、次の機会にする。
        window.defer(cx, move |window, cx| open_each(files, replace, window, cx));
    }

    fn open_recent(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let replace = matches!(self.state, State::NoFile | State::Failed(_));
        // いま描いている窓の中から窓を開くので、次の機会にする。
        window.defer(cx, move |window, cx| {
            if open_window(Some(path), cx) && replace {
                window.remove_window();
            }
        });
    }

    fn page_area(
        &mut self,
        layout: Option<view_mode::Layout>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let base = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .justify_center()
            .text_color(theme::TEXT_MUTED);
        match &self.state {
            // 起動・読み込み中・失敗・パスワードは render が単純な画面にする。
            State::NoFile | State::Loading | State::Locked { .. } | State::Failed(_) => base,
            State::Ready(v) => {
                let (vw, _) = self.view_px;
                let layout = layout.unwrap_or_default();
                let off_x = ((vw - layout.width) / 2.0).max(0.0) - v.scroll.0;
                let mut canvas = div().flex_1().min_h_0().relative().overflow_hidden();
                let selection = self.selection();
                // 署名の場所をドラッグしている間の範囲。
                let drag = self
                    .sign
                    .as_ref()
                    .and_then(|f| f.drag)
                    .or_else(|| self.sigui.placing.as_ref().and_then(|p| p.drag));
                for b in &layout.boxes {
                    // ページは PDF の色のまま（ダークにしない）。画像が来るまでは白。
                    let mut page = div()
                        .absolute()
                        .left(px(off_x + b.x))
                        .top(px(b.y - v.scroll.1))
                        .w(px(b.w))
                        .h(px(b.h))
                        .bg(gpui::white());
                    if let Some((_, image)) = v.images.get(&b.page) {
                        page =
                            page.child(img(image.clone()).size_full().object_fit(ObjectFit::Fill));
                    } else {
                        page = page
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(theme::TEXT_MUTED)
                            .child(ui_layout::PAGE_PLACEHOLDER);
                    }
                    let hits = search_ui::page_range(&self.search.hits, b.page);
                    let scale = b.w / v.doc.sizes[b.page].0.max(1.0);
                    for i in hits.take(search_ui::MAX_HIGHLIGHTS_PER_PAGE) {
                        let (x, y, w, h) = search_ui::highlight_rect(&self.search.hits[i], scale);
                        let now = self.search.current == Some(i);
                        page = page.child(
                            div()
                                .absolute()
                                .left(px(x))
                                .top(px(y))
                                .w(px(w))
                                .h(px(h))
                                .bg(if now {
                                    gpui::rgba(0xff8a0099)
                                } else {
                                    gpui::rgba(0xffe03366)
                                }),
                        );
                    }
                    if let Some((_, rects, _)) = selection.as_ref().filter(|s| s.0 == b.page) {
                        for [x0, y0, x1, y1] in rects {
                            page = page.child(
                                div()
                                    .absolute()
                                    .left(px(x0 * scale))
                                    .top(px(y0 * scale))
                                    .w(px((x1 - x0) * scale))
                                    .h(px((y1 - y0) * scale))
                                    .bg(gpui::rgba(0x3b82f655)),
                            );
                        }
                    }
                    // リンクの範囲（後のものが上）。押すと確認してから開く。
                    let geom = page_geom(v, b.page);
                    // 署名の場所を選ぶ間は、見た目の無い未署名の欄を枠で示す。
                    if self.sign_placing() {
                        for f in self.sign_fields.iter().filter(|f| f.page == b.page) {
                            let [x0, y0, x1, y1] = geom.rect_to_display(f.rect);
                            page = page.child(
                                div()
                                    .absolute()
                                    .left(px(x0 * scale))
                                    .top(px(y0 * scale))
                                    .w(px((x1 - x0) * scale))
                                    .h(px((y1 - y0) * scale))
                                    .border_1()
                                    .border_color(screen::APP.accent),
                            );
                        }
                    }
                    if let Some(d) = drag.filter(|d| d.page == b.page) {
                        let [x0, y0, x1, y1] = d.rect();
                        page = page.child(
                            div()
                                .absolute()
                                .left(px(x0 * scale))
                                .top(px(y0 * scale))
                                .w(px((x1 - x0) * scale))
                                .h(px((y1 - y0) * scale))
                                .border_1()
                                .border_color(screen::APP.accent),
                        );
                    }
                    // 文字から見つけた番号。本物のリンクが重なれば、後に置くリンクが上。
                    page = page.children(self.ref_overlay(b.page, scale, cx));
                    for lb in link_confirm::link_boxes(&self.actions, b.page, &geom, scale) {
                        let i = lb.index;
                        let (l, t, w, h) = (px(lb.x), px(lb.y), px(lb.w), px(lb.h));
                        page = if lb.active {
                            // Tab で選べ、Enter で確認ダイアログへ。
                            page.child(
                                ppew_ui::button::button(
                                    ("link", i),
                                    format!("リンク {} を開く", i + 1),
                                )
                                .absolute()
                                .left(l)
                                .top(t)
                                .w(w)
                                .h(h)
                                .on_click(cx.listener(
                                    move |app, _, window, cx| app.click_link(i, window, cx),
                                )),
                            )
                        } else {
                            page.child(div().absolute().left(l).top(t).w(w).h(h))
                        };
                    }
                    let page = page
                        .children(self.form_overlay(v, b, scale, cx))
                        .children(self.text_outline(b, scale))
                        .children(self.ocr_outline(b, scale));
                    canvas = canvas.child(page);
                    if let Some(o) = self.annot_items_overlay(v, b, off_x) {
                        canvas = canvas.child(o);
                    }
                    if let Some(o) = self.annot_overlay(b, off_x, v.scroll.1, v.doc.sizes[b.page]) {
                        canvas = canvas.child(o);
                    }
                }
                let cell = self.canvas_bounds.clone();
                canvas = canvas.child(
                    gpui::canvas(move |b, _, _| cell.set(Some(b)), |_, (), _, _| ())
                        .absolute()
                        .size_full(),
                );
                // ページ上のドラッグは、注釈の作成（道具あり）か、注釈の移動・文字の選択（道具なし・閲覧中）。
                canvas = canvas
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|app, e, window, cx| app.annot_down(e, window, cx)),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|app, e, window, cx| app.context_open(e, window, cx)),
                    )
                    .on_mouse_move(cx.listener(|app, e, _, cx| app.annot_move(e, cx)))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|app, _, window, cx| app.annot_up(window, cx)),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|app, _, window, cx| app.annot_up(window, cx)),
                    );
                div().flex_1().min_w_0().flex().flex_col().child(
                    canvas
                        .on_scroll(cx.listener(Self::on_scroll))
                        .on_pinch(cx.listener(Self::on_pinch)),
                )
            }
        }
    }
}

/// ページの上に重ねる注釈1つ（座標は表示の pt）。
struct OverlayItem {
    rect: [f32; 4],
    color: [f32; 3],
    selected: bool,
    grip: bool,
    shape: Option<Vec<annotate_ui::Prim>>,
    width: f32,
    opacity: f32,
}

fn page_geom(v: &Viewer, page: usize) -> annotate_ui::PageGeom {
    let g = v.doc.geoms[page];
    annotate_ui::PageGeom {
        origin: g.origin,
        width: g.width,
        height: g.height,
        rotation: g.rotation,
    }
}

impl EntityInputHandler for PdfApp {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        // パスワード欄の中身は、IME などの問い合わせにも返さない。
        let secret = self.secret_field();
        let (text, r) = self.active_input()?.text_for_utf16(range);
        *adjusted = Some(r);
        Some(if secret {
            password_dialog::mask_for_ime(&text)
        } else {
            text
        })
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let n = self.active_input()?.cursor_utf16();
        Some(UTF16Selection {
            range: n..n,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        match self.field {
            Field::Search => self.search.input.marked_utf16(),
            Field::Page => self.page_input.marked_utf16(),
            Field::Form => self.form.edit.marked_utf16(),
            Field::Palette => self.palette_input.marked_utf16(),
            Field::Merge => self.merge.as_ref().and_then(|d| d.input.marked_utf16()),
            Field::SigName => self
                .sigui
                .register
                .as_ref()
                .and_then(|r| r.name.marked_utf16()),
            Field::Sign => self.sign.as_ref().and_then(|f| match f.focus {
                sign_ui::Focus::Name => f.name.marked_utf16(),
                sign_ui::Focus::Reason => f.reason.marked_utf16(),
                sign_ui::Focus::Password => f.cert.input().marked_utf16(),
            }),
            Field::Password => match &self.state {
                State::Locked { dialog, .. } => dialog.input().marked_utf16(),
                _ => None,
            },
            Field::Text => self
                .text
                .edit
                .as_ref()
                .and_then(|e| e.size_input.as_ref().unwrap_or(&e.input).marked_utf16()),
            Field::AnnotText => self
                .annot
                .pending
                .as_ref()
                .and_then(|p| p.input.marked_utf16()),
            Field::AnnotProp => self
                .annot
                .edit
                .as_ref()
                .and_then(|e| e.input.marked_utf16()),
            Field::None => None,
        }
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.active_input() {
            i.unmark();
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(i) = self.active_input() {
            i.replace(range, text);
            cx.notify();
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(i) = self.active_input() {
            i.set_marked(range, new_text);
            cx.notify();
        }
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        // shortcut: 範囲によらず欄の枠を返す（変換候補の窓の位置にだけ使われる）。
        self.input_bounds.get()
    }

    fn character_index_for_point(
        &mut self,
        _: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.active_input()?.cursor_utf16())
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.field != Field::None
    }
}

/// 控えの確認（D-210）。パスワードの要る PDF は開けるものとする。
fn opens_backup(bytes: &[u8], ext: &str) -> bool {
    use ppew_pdfcore::load::{Limits, OpenError, open_hayro};
    ext != "pdf"
        || matches!(
            open_hayro(bytes.to_vec(), "", &Limits::default()),
            Ok(_) | Err(OpenError::Password)
        )
}

gpui::actions!(ppew_pdf, [Quit, CloseWindow]);

/// メニューバーの「終了」「ウィンドウを閉じる」。閉じる前の確認は各窓の `close_window` が行う。
// mutants: untested — GPUI のメニューの配線
fn set_app_menus(cx: &mut App) {
    // キーの配り中はその窓を借りられないので、配り終わってから閉じる。
    cx.on_action(|_: &Quit, cx: &mut App| {
        cx.defer(|cx| {
            ppew_ui::about::close(cx);
            for w in cx.windows() {
                if let Some(h) = w.downcast::<PdfApp>() {
                    let _ = h.update(cx, |app, window, cx| app.close_window(window, cx));
                }
            }
        })
    });
    cx.on_action(|_: &CloseWindow, cx: &mut App| {
        cx.defer(|cx| {
            if let Some(h) = cx.active_window().and_then(|w| w.downcast::<PdfApp>()) {
                let _ = h.update(cx, |app, window, cx| app.close_window(window, cx));
            }
        })
    });
    if cfg!(target_os = "macos") {
        cx.bind_keys([
            gpui::KeyBinding::new("cmd-q", Quit, None),
            gpui::KeyBinding::new("cmd-w", CloseWindow, None),
        ]);
    } else {
        cx.bind_keys([gpui::KeyBinding::new("ctrl-w", CloseWindow, None)]);
    }
    let close = gpui::MenuItem::action("ウィンドウを閉じる", CloseWindow);
    let [file, edit] = ppew_ui::app_menu::menus(cx, None, close);
    let about = ppew_ui::about::menu_item(&command_palette::ABOUT, cx);
    cx.set_menus([
        gpui::Menu::new("PPEW PDF").items([about, gpui::MenuItem::action("PPEW PDF を終了", Quit)]),
        file,
        edit,
    ]);
}

const DROP_NOT_PDF_TEXT: &str = "PDF のファイルを落としてください";

/// 落とされた中の PDF（拡張子で見る。中身は開くときに確かめる）。
fn pdf_files(dropped: &ExternalPaths) -> Vec<PathBuf> {
    dropped
        .paths()
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")))
        .cloned()
        .collect()
}

/// 1つずつ別の窓で開く。`replace` なら、開けた後で起動・失敗の画面の窓を閉じる。
fn open_each(files: Vec<PathBuf>, replace: bool, window: &mut Window, cx: &mut App) {
    let mut opened = false;
    for p in files {
        opened |= open_window(Some(p), cx);
    }
    if opened && replace {
        window.remove_window();
    }
}

fn open_window(path: Option<PathBuf>, cx: &mut App) -> bool {
    let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
    let title = ui_layout::window_title(path.as_deref());
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(shell::titlebar_options(title)),
            // これより小さいと帯とダイアログが切れる。
            window_min_size: Some(size(px(900.), px(560.))),
            ..Default::default()
        },
        move |window, cx| {
            let view = cx.new(|cx| {
                let mut app = PdfApp::new(path.clone(), cx);
                if let Some(dir) = settings::app_dir() {
                    app.use_settings(dir, path.as_deref());
                }
                app
            });
            // 焦点のあるボタンが消えたら根に戻す（キーが届かなくなる）。
            view.update(cx, |_, cx| {
                cx.on_focus_lost(window, |app, window, cx| window.focus(&app.focus, cx))
                    .detach();
                cx.on_app_quit(|app, cx| {
                    app.flush_on_quit(cx);
                    async {}
                })
                .detach();
            });
            // 閉じるボタン・⌘Q: 未保存なら確認してから閉じる。
            let weak = view.downgrade();
            window.on_window_should_close(cx, move |window, cx| {
                weak.update(cx, |app, cx| app.should_close(window, cx))
                    .unwrap_or(true)
            });
            view
        },
    );
    if let Err(error) = &opened {
        eprintln!("ウィンドウを開けませんでした: {error:#}");
    }
    opened.is_ok()
}

/// Finder から渡されたファイル。アプリの準備ができる前に届いた分は `pending` に置く。
#[derive(Default)]
struct OpenQueue {
    cx: Option<gpui::AsyncApp>,
    pending: Vec<PathBuf>,
}

fn main() {
    ppew_ui::crash::install_panic_hook(
        signature_ui::default_dir().and_then(|d| d.parent().map(Into::into)),
    );
    let queue = std::rc::Rc::new(std::cell::RefCell::new(OpenQueue::default()));
    let app = gpui_platform::application();
    let q = queue.clone();
    app.on_open_urls(move |urls| {
        let paths: Vec<PathBuf> = urls
            .iter()
            .filter_map(|u| ppew_ui::files::path_from_url(u))
            .collect();
        let mut q = q.borrow_mut();
        match q.cx.clone() {
            // 呼び出し元がアプリを借りている最中かもしれないので、次の機会に開く。
            Some(cx) => cx
                .spawn(async move |cx| {
                    cx.update(|cx| {
                        for p in paths {
                            open_window(Some(p), cx);
                        }
                    })
                })
                .detach(),
            None => q.pending.extend(paths),
        }
    });
    app.run(move |cx: &mut App| {
        let mut paths: Vec<PathBuf> = std::env::args_os()
            .nth(1)
            .map(PathBuf::from)
            .into_iter()
            .collect();
        {
            let mut q = queue.borrow_mut();
            q.cx = Some(cx.to_async());
            paths.append(&mut q.pending);
        }
        let opened = if paths.is_empty() {
            open_window(None, cx)
        } else {
            // 全部開く（途中の失敗で残りを飛ばさない）。
            paths
                .into_iter()
                .map(|p| open_window(Some(p), cx))
                .collect::<Vec<_>>()
                .contains(&true)
        };
        if !opened {
            cx.quit();
            return;
        }
        // 30日を過ぎた控えは起動時に消す。
        cx.background_executor()
            .spawn(async {
                if let Some(dir) = autosave::backup_dir() {
                    // フォルダがまだ無いだけのことが多い。
                    let _ = ppew_ui::files::prune_expired(&dir, std::time::SystemTime::now());
                }
            })
            .detach();
        // 最後のウィンドウを閉じたら終了する。
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        set_app_menus(cx);
        ppew_ui::mirror::start(
            autosave::backup_dir(),
            ppew_ui::theme::PDF,
            opens_backup,
            cx,
        );
        cx.activate(true);
        ocr_ui::arm_warm_up();
    });
}

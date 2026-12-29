//! コマンド検索（⌘K / Ctrl+K、PLAN M3-T05、AC-017）の決まり: 機能の一覧、使えるかどうか。
//! あいまい検索・候補の並べ方は `ppew_ui::command_palette`（D-041）。
//!
//! 道具バーと右パネルのボタンはすべてここに同じ名前で登録する。実行は画面（`viewer/palette.rs`）が
//! ボタンと同じ関数を呼ぶ。ウィンドウなしでテストできる。

use crate::animation_panel::{CHOICES, Tweak};
use crate::external::{self as ex, External};
use crate::insert::{ChartPreset, ShapePreset, TABLE_MAX};
use crate::inspector::{
    COLORS, DIRECTIONS, FONTS, Field, PanelKind, TableAction, TransitionChoice, direction_label,
};
use crate::selection_transform::Align;
use crate::slide_ops::SLIDE_SIZES;
use crate::text_editing::Toggle;
use ppew_core::model::{Align as TextAlign, Direction};
use ppew_ui::quick::{self, Quick};

/// 文字の書式（右パネルの「文字」と同じ）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextCmd {
    Toggle(Toggle),
    Bullet,
    Grow(bool),
    /// 段落のそろえ。
    Align(TextAlign),
    /// `FONTS` の番号。
    Font(usize),
    /// `COLORS` の番号。
    Color(usize),
}

/// 道具バーの挿入（M5-T02）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertCmd {
    Text,
    Shape(ShapePreset),
    /// ファイルを選んで画像を足す。
    Image,
    /// 行と列の数。
    Table(usize, usize),
    /// 見本の値のグラフ。
    Chart(ChartPreset),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// 版・主なキー操作・ライセンス表記の場所。
    About,
    /// 控えの2か所目を選ぶ（D-210）。
    Mirror,
    /// 打った文字から作る候補（UX-04）。
    Quick(Quick),
    /// 新しい資料を作る（保存先を選ぶ）。
    New,
    /// 保存（.ppt から開いた資料は .pptx の別名保存）。
    Save,
    /// 別名で保存（外での変更の通知バーの「別名で保存」と同じ）。
    SaveAs,
    /// 外で変わったファイルを読み直す（通知バーと同じ。編集があれば先に聞く）。
    Reload,
    /// 外の版の控えを取ってから、自分の編集で上書きする（通知バーと同じ）。
    Overwrite,
    ExportPdf,
    /// PDF にして閲覧ソフトで開く（⌘P）。
    Print,
    /// 前の版をのぞく（UX-01）。
    Versions,
    /// Sheets でコピーしたセルの数字を、つないで貼り付ける（UX-03）。
    PasteLinked,
    /// つながった数字を元の表と比べる（UX-03）。
    CheckLinks,
    /// 開いている資料はそのままで、.pptx の写しを書き出す。
    ExportCopy,
    StartShow,
    /// 今のスライドから発表する。
    StartShowHere,
    ToggleReader,
    Open,
    TogglePanel,
    /// 左のスライド一覧の開け閉め。
    ToggleList,
    /// 右の欄の「動き」を開く。
    ShowMotion,
    /// 中央のスライドの拡大（真）・縮小。
    Zoom(bool),
    ZoomFit,
    Undo,
    Redo,
    /// スライドの追加（`None` は今のスライドと同じレイアウト）。
    AddSlide(Option<usize>),
    DuplicateSlide,
    DeleteSlide,
    /// 選んだ文字・図形のコピーと切り取り、貼り付け。
    Copy,
    Cut,
    Paste,
    /// 選んだ図形の複製・削除。
    DuplicateShapes,
    DeleteShapes,
    NextSlide,
    PrevSlide,
    Align(Align),
    Text(TextCmd),
    /// 図形の塗り・線（`COLORS` の番号、`None` はなし）。
    Fill(Option<usize>),
    Line(Option<usize>),
    Table(TableAction),
    /// 右パネルの入力欄に移る。
    Focus(Field),
    /// グラフのデータ表の最初のセルに移る。
    EditChart,
    /// 今のスライドの背景（`COLORS` の番号、`None` はなし）。
    Background(Option<usize>),
    /// 今のスライドのレイアウトを変える（`Presentation::layouts` の番号）。
    SetLayout(usize),
    /// 資料のスライドの大きさ（`slide_ops::SLIDE_SIZES` の番号）。
    SlideSize(usize),
    Insert(InsertCmd),
    /// 検索の欄を開く（閲覧モードでは閲覧モードの検索）・置換の欄も開く（M6-T03）。
    Find,
    Replace,
    /// 今のスライドの画面切り替えの種類・方向（M6-T06）。
    Transition(TransitionChoice),
    TransitionDirection(Direction),
    /// 中央の下のノート欄を出す・隠す（M7-T03）。
    ToggleNotes,
    /// 発表者ツールで発表を始める（M7-T04）。
    StartPresenter,
    /// 練習を始める・記録を見る（UX-06）。
    Practice,
    PracticeLog,
    /// ばらつきをそろえる（UX-05）。
    Tidy,
    /// 出す前の点検（UX-02）。
    Preflight,
    /// 今のスライドのコメントの一覧（右パネル）を出す（M8-T03d）。
    ShowComments,
    /// コメントの入力欄に移る（閲覧モードでは使えない）。
    AddComment,
    /// 選んだ図形にアニメーションを足す（`animation_panel::CHOICES` の番号、M9-T06）。
    AnimationAdd(usize),
    /// 選んだ図形の最後のアニメーションを消す。
    AnimationDelete,
    /// 選んだ図形の最後のアニメーションの開始・種類・遅れ・長さを変える。
    AnimationTweak(Tweak),
}

pub static ABOUT: ppew_ui::about::About = ppew_ui::about::About {
    name: "PPEW Slides",
    accent: ppew_ui::theme::SLIDES,
    keys: &[
        ("機能を検索", "⌘K", "Ctrl+K"),
        ("開く", "⌘O", "Ctrl+O"),
        ("保存", "⌘S", "Ctrl+S"),
        ("印刷", "⌘P", "Ctrl+P"),
        ("元に戻す", "⌘Z", "Ctrl+Z"),
        ("やり直し", "⇧⌘Z", "Ctrl+Y"),
        ("検索", "⌘F", "Ctrl+F"),
        ("発表", "⌘↩", "F5"),
        ("閲覧モードの切り替え", "⇧⌘R", "Ctrl+Shift+R"),
    ],
};

/// 一覧の1件（検索・並べ方・描画は `ppew_ui::command_palette`）。
pub type Entry = ppew_ui::command_palette::Entry<Command>;
pub use ppew_ui::command_palette::{Palette, is_palette_key, search};

/// 使えるかどうかを決める今の状態。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ctx {
    pub kind: PanelKind,
    /// 選んだ物に文字がある（または文字の編集中）。
    pub has_text: bool,
    pub reading: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub slides: usize,
    /// 外での変更の状態（AC-020）。
    pub external: External,
    /// 「このまま上書き」ができる（`external::can_overwrite` かつ閲覧モードでない・保存中でない）。
    pub can_overwrite: bool,
}

const MAC: bool = cfg!(target_os = "macos");

fn sc(mac: &'static str, other: &'static str) -> &'static str {
    if MAC { mac } else { other }
}

/// 機能の一覧（登録順 = 検索語が空のときの並び）。`layouts` はレイアウトの名前。
pub fn entries(layouts: &[String]) -> Vec<Entry> {
    let mut v = Vec::new();
    let mut add = |command, name: String, keywords, shortcut| {
        v.push(Entry {
            command,
            name,
            keywords,
            shortcut,
        })
    };
    use Command::*;
    add(
        New,
        "新しい資料を作る".into(),
        "新規 新規作成 new まっさら",
        "",
    );
    add(
        Save,
        "保存".into(),
        "保存 上書き セーブ save 別名 pptx",
        sc("⌘S", "Ctrl+S"),
    );
    add(
        SaveAs,
        ex::SAVE_AS.into(),
        "別名 名前を付けて保存 コピー save as pptx",
        "",
    );
    add(
        Reload,
        ex::RELOAD.into(),
        "読み直す 開き直す 外での変更 別のアプリ 再読み込み reload",
        "",
    );
    add(
        Overwrite,
        ex::OVERWRITE.into(),
        "上書き 外での変更 別のアプリ 自分の編集 overwrite",
        "",
    );
    add(
        Versions,
        "前の版をのぞく".into(),
        "まえのはん 版 履歴 りれき 控え ひかえ 戻す もどす バックアップ version history backup",
        "",
    );
    add(
        PasteLinked,
        "表の数字をつないで貼り付ける".into(),
        "つないで はりつけ 貼り付け 数字 表 sheets セル リンク paste link",
        "",
    );
    add(
        CheckLinks,
        "つながった数字を確かめる".into(),
        "つながった 数字 古い 更新 比べる 表 sheets link update",
        "",
    );
    add(
        ExportPdf,
        "PDF に書き出す".into(),
        "pdf 書き出し エクスポート 出力 保存",
        "",
    );
    add(Print, "印刷".into(), "いんさつ print", sc("⌘P", "Ctrl+P"));
    add(
        ExportCopy,
        ".pptx の写しを書き出す".into(),
        "pptx コピー 複製 書き出し エクスポート powerpoint",
        "",
    );
    add(
        StartShowHere,
        "今のスライドから発表".into(),
        "スライドショー 途中から 現在のスライド プレゼン",
        sc("⇧⌘↩", "Shift+F5"),
    );
    add(
        ToggleList,
        "スライド一覧を開く・閉じる".into(),
        "サムネイル 左の欄",
        "",
    );
    add(
        ShowMotion,
        "動きの欄を開く".into(),
        "アニメーション 画面切り替え 右パネル",
        "",
    );
    add(Zoom(true), "表示を拡大".into(), "ズーム zoom 大きく", "");
    add(Zoom(false), "表示を縮小".into(), "ズーム zoom 小さく", "");
    add(
        ZoomFit,
        "表示を画面に合わせる".into(),
        "ズーム zoom 100",
        "",
    );
    add(
        StartShow,
        "発表".into(),
        "スライドショー プレゼン 開始 再生",
        sc("⌘↩", "F5"),
    );
    add(
        StartPresenter,
        "発表者ツール".into(),
        "発表者 プレゼンター ノート タイマー 次のスライド スライドショー 2画面",
        "",
    );
    add(
        Practice,
        "練習を始める".into(),
        "練習 れんしゅう 時間を計る 記録 リハーサル rehearsal",
        "",
    );
    add(
        PracticeLog,
        "練習の記録を見る".into(),
        "練習 れんしゅう 記録 予定 時間 棒 rehearsal",
        "",
    );
    add(
        Tidy,
        "ばらつきをそろえる".into(),
        "ばらつき ずれ そろえる 揃える 位置 大きさ 間隔 題名 見出し tidy",
        "",
    );
    add(
        Preflight,
        "出す前の点検".into(),
        "点検 てんけん 出す前 送る前 空欄 はみ出し コメント ノート 見直し check preflight",
        "",
    );
    add(
        ToggleReader,
        "閲覧モードの切り替え".into(),
        "閲覧 リーダー reader 読む 編集モード",
        sc("⇧⌘R", "Ctrl+Shift+R"),
    );
    add(Open, "ファイルを開く".into(), "開く open", "");
    add(
        Find,
        "検索".into(),
        "文字を検索 探す 検索 find",
        sc("⌘F", "Ctrl+F"),
    );
    add(
        Replace,
        "置換".into(),
        "文字を置換 置き換え すべて置換 replace",
        "",
    );
    add(
        ToggleNotes,
        "ノートを表示/隠す".into(),
        "ノート 欄 メモ 発表者のメモ notes 表示 隠す",
        "",
    );
    add(
        ShowComments,
        "コメント一覧を開く".into(),
        "コメント 一覧 返信 解決 レビュー comment 右パネル",
        "",
    );
    add(
        AddComment,
        "コメントを追加".into(),
        "コメント 新規 書く 付ける レビュー comment 挿入",
        "",
    );
    add(
        TogglePanel,
        "右パネルを開く・閉じる".into(),
        "設定 パネル インスペクター",
        "",
    );
    add(
        Mirror,
        ppew_ui::mirror::LABEL.into(),
        "控え バックアップ 外付け iCloud 保存先 backup",
        "",
    );
    add(
        About,
        "このアプリについて".into(),
        "版 バージョン ライセンス ショートカット キー about version",
        "",
    );
    add(Undo, "元に戻す".into(), "取り消し undo", sc("⌘Z", "Ctrl+Z"));
    add(Redo, "やり直し".into(), "redo", sc("⇧⌘Z", "Ctrl+Y"));
    add(
        AddSlide(None),
        "スライドを追加".into(),
        "新しいスライド 挿入 ページ",
        "",
    );
    for (i, name) in layouts.iter().enumerate() {
        add(
            AddSlide(Some(i)),
            format!("スライドを追加: {name}"),
            "新しいスライド レイアウト 挿入",
            "",
        );
    }
    for (i, name) in layouts.iter().enumerate() {
        add(
            SetLayout(i),
            format!("レイアウトを変更: {name}"),
            "スライドのレイアウト 変更 適用",
            "",
        );
    }
    for (i, (name, _)) in SLIDE_SIZES.iter().enumerate() {
        add(
            SlideSize(i),
            format!("スライドの大きさ: {name}"),
            "スライドのサイズ 縦横比 ワイド 標準 用紙 slide size",
            "",
        );
    }
    for (i, (c, _)) in COLORS.iter().enumerate() {
        add(
            Background(Some(i)),
            format!("背景: {c}"),
            "スライドの背景 背景色 背景の書式",
            "",
        );
    }
    add(Background(None), "背景なし".into(), "スライドの背景 白", "");
    for c in TransitionChoice::ALL {
        add(
            Transition(c),
            format!("画面切り替え: {}", c.label()),
            "切り替え トランジション 画面の切り替え 効果",
            "",
        );
    }
    for d in DIRECTIONS {
        add(
            TransitionDirection(d),
            format!("画面切り替えの方向: {}", direction_label(d)),
            "切り替え トランジション 向き 方向",
            "",
        );
    }
    for (i, c) in CHOICES.iter().enumerate() {
        add(
            AnimationAdd(i),
            format!("アニメーションを追加: {}", c.label),
            "アニメーション 効果 動き 入場 強調 退場",
            "",
        );
    }
    add(
        AnimationDelete,
        "アニメーションを削除".into(),
        "アニメーション 効果 動き 消す",
        "",
    );
    for t in Tweak::ALL {
        add(
            AnimationTweak(t),
            t.label().into(),
            "アニメーション 効果 動き 開始 遅れ 長さ 種類",
            "",
        );
    }
    add(
        Focus(Field::TransitionDuration),
        "画面切り替えの長さを入力".into(),
        "切り替え トランジション 秒 時間 速さ",
        "",
    );
    add(
        Insert(InsertCmd::Text),
        "文字を挿入（テキストボックス）".into(),
        "テキストボックス 文字 追加 挿入",
        "",
    );
    for p in ShapePreset::ALL {
        add(
            Insert(InsertCmd::Shape(p)),
            format!("図形を挿入: {}", p.label()),
            "図形 シェイプ 追加 挿入",
            "",
        );
    }
    add(
        Insert(InsertCmd::Image),
        "画像を挿入".into(),
        "画像 写真 図 ピクチャ png jpeg gif 追加 挿入",
        "",
    );
    for r in 1..=TABLE_MAX {
        for c in 1..=TABLE_MAX {
            add(
                Insert(InsertCmd::Table(r, c)),
                format!("表を挿入: {r}行×{c}列"),
                "表 テーブル 追加 挿入",
                "",
            );
        }
    }
    for p in ChartPreset::ALL {
        add(
            Insert(InsertCmd::Chart(p)),
            format!("グラフを挿入: {}", p.label()),
            "グラフ チャート 追加 挿入",
            "",
        );
    }
    add(
        Copy,
        "コピー".into(),
        "copy 写す 文字 図形",
        sc("⌘C", "Ctrl+C"),
    );
    add(
        Cut,
        "切り取り".into(),
        "cut カット 文字 図形",
        sc("⌘X", "Ctrl+X"),
    );
    add(
        Paste,
        "貼り付け".into(),
        "paste ペースト はりつけ",
        sc("⌘V", "Ctrl+V"),
    );
    add(
        DuplicateShapes,
        "図形を複製".into(),
        "コピー 複写",
        sc("⌘D", "Ctrl+D"),
    );
    add(DeleteShapes, "図形を削除".into(), "消す", "Delete");
    add(DuplicateSlide, "スライドを複製".into(), "コピー 複写", "");
    add(DeleteSlide, "スライドを削除".into(), "消す", "");
    add(NextSlide, "次のスライド".into(), "進む ページ", "→");
    add(PrevSlide, "前のスライド".into(), "戻る ページ", "←");
    for a in crate::selection_transform::Align::ALL {
        add(Align(a), a.label().into(), "整列 配置 揃える", "");
    }
    let text: [(TextCmd, &str, &str, &str); 6] = [
        (
            TextCmd::Toggle(Toggle::Bold),
            "太字",
            "ボールド bold",
            sc("⌘B", "Ctrl+B"),
        ),
        (
            TextCmd::Toggle(Toggle::Italic),
            "斜体",
            "イタリック italic",
            sc("⌘I", "Ctrl+I"),
        ),
        (
            TextCmd::Toggle(Toggle::Underline),
            "下線",
            "アンダーライン underline",
            sc("⌘U", "Ctrl+U"),
        ),
        (TextCmd::Bullet, "箇条書き", "リスト 行頭記号", ""),
        (
            TextCmd::Grow(true),
            "文字を大きく",
            "フォントサイズ 拡大",
            "",
        ),
        (
            TextCmd::Grow(false),
            "文字を小さく",
            "フォントサイズ 縮小",
            "",
        ),
    ];
    for (t, name, kw, s) in text {
        add(Text(t), name.into(), kw, s);
    }
    for (a, name) in [
        (TextAlign::Left, "文字を左にそろえる"),
        (TextAlign::Center, "文字を中央にそろえる"),
        (TextAlign::Right, "文字を右にそろえる"),
        (TextAlign::Justify, "文字を両端にそろえる"),
    ] {
        add(Text(TextCmd::Align(a)), name.into(), "段落 文字揃え", "");
    }
    for (i, f) in FONTS.iter().enumerate() {
        add(
            Text(TextCmd::Font(i)),
            format!("フォント: {f}"),
            "書体 font",
            "",
        );
    }
    for (i, (c, _)) in COLORS.iter().enumerate() {
        add(
            Text(TextCmd::Color(i)),
            format!("文字の色: {c}"),
            "文字色 フォントの色",
            "",
        );
    }
    for (i, (c, _)) in COLORS.iter().enumerate() {
        add(
            Fill(Some(i)),
            format!("塗り: {c}"),
            "塗りつぶし 背景色 図形の色",
            "",
        );
    }
    add(Fill(None), "塗りなし".into(), "塗りつぶしなし 透明", "");
    for (i, (c, _)) in COLORS.iter().enumerate() {
        add(Line(Some(i)), format!("線: {c}"), "枠線 輪郭", "");
    }
    add(Line(None), "線なし".into(), "枠線なし 輪郭なし", "");
    for f in Field::POSITION {
        add(
            Focus(f),
            format!("{}を入力", f.label()),
            "位置とサイズ 大きさ 座標",
            "",
        );
    }
    for a in TableAction::BUTTONS {
        add(Table(a), a.label().into(), "表 テーブル", "");
    }
    for (i, (c, _)) in COLORS.iter().enumerate() {
        add(
            Table(TableAction::Fill(Some(i))),
            format!("セルの塗り: {c}"),
            "表 テーブル 塗りつぶし",
            "",
        );
    }
    add(
        Table(TableAction::Fill(None)),
        "セルの塗りなし".into(),
        "表 テーブル",
        "",
    );
    add(
        Focus(Field::ColumnWidth),
        "列の幅を入力".into(),
        "表 テーブル",
        "",
    );
    add(
        Focus(Field::RowHeight),
        "行の高さを入力".into(),
        "表 テーブル",
        "",
    );
    add(
        EditChart,
        "グラフのデータを編集".into(),
        "グラフ 値 数値 データ表",
        "",
    );
    v
}

/// 使えるなら `Ok`。使えないなら理由（候補に薄く出し、Enter で知らせる）。
pub fn available(cmd: Command, ctx: &Ctx) -> Result<(), &'static str> {
    // 移動・計算・最近のファイルは何も書き換えない。大きさと色は文字の書式の決まりに従う。
    if let Command::Quick(q) = cmd
        && !matches!(q, quick::Quick::Size(_) | quick::Quick::Color(_))
    {
        return Ok(());
    }
    use Command::*;
    let read_ok = matches!(
        cmd,
        About
            | Mirror
            | New
            | ExportPdf
            | Print
            | ExportCopy
            | StartShow
            | StartShowHere
            | ToggleList
            | Zoom(_)
            | ZoomFit
            | StartPresenter
            | Practice
            | PracticeLog
            | ToggleReader
            | Open
            | NextSlide
            | PrevSlide
            | Find
            | ShowComments
            | Versions
            | CheckLinks
            | SaveAs
            | Reload
    );
    if ctx.reading && !read_ok {
        return Err("閲覧モードでは使えません");
    }
    let single = !matches!(ctx.kind, PanelKind::Slide | PanelKind::Multi);
    match cmd {
        ExportPdf
        | Print
        | StartShow
        | StartShowHere
        | StartPresenter
        | Practice
        | PracticeLog
        | Tidy
        | Preflight
        | ShowMotion
        | NextSlide
        | PrevSlide
        | DuplicateSlide
        | DeleteSlide
        | Paste
        | ShowComments
        | AddComment
        | Background(_)
        | SetLayout(_)
        | Insert(_)
        | Transition(_)
        | TransitionDirection(_)
        | AnimationAdd(_)
        | AnimationDelete
        | AnimationTweak(_)
        | Focus(Field::TransitionDuration)
            if ctx.slides == 0 =>
        {
            Err("スライドがありません")
        }
        Reload | Overwrite if ctx.external == External::None => Err("外での変更はありません"),
        Reload if !ctx.external.can_reload() => Err("元のファイルが見つからないため読み直せません"),
        Overwrite if !ctx.can_overwrite => Err("このファイルには上書きできません"),
        Undo if !ctx.can_undo => Err("元に戻す操作がありません"),
        Redo if !ctx.can_redo => Err("やり直す操作がありません"),
        AnimationAdd(_) | AnimationDelete | AnimationTweak(_) if !single => {
            Err("図形を1つ選んでから使ってください")
        }
        Copy | Cut if ctx.kind == PanelKind::Slide && !ctx.has_text => {
            Err("コピーする文字か図形を選んでから使ってください")
        }
        DuplicateShapes | DeleteShapes if ctx.kind == PanelKind::Slide => {
            Err("図形を選んでから使ってください")
        }
        Align(_) if ctx.kind == PanelKind::Slide => Err("図形を選んでから使ってください"),
        Text(_) | Quick(_) if !ctx.has_text => Err("文字のある図形を選んでから使ってください"),
        Fill(_) | Line(_)
            if !matches!(
                ctx.kind,
                PanelKind::Shape(_) | PanelKind::Text(_) | PanelKind::Multi
            ) =>
        {
            Err("図形を選んでから使ってください")
        }
        Focus(Field::X | Field::Y | Field::Width | Field::Height) if !single => {
            Err("図形を1つ選んでから使ってください")
        }
        Table(_) | Focus(Field::ColumnWidth | Field::RowHeight)
            if !matches!(ctx.kind, PanelKind::Table(_)) =>
        {
            Err("表を選んでから使ってください")
        }
        EditChart if !matches!(ctx.kind, PanelKind::Chart(_)) => {
            Err("グラフを選んでから使ってください")
        }
        _ => Ok(()),
    }
}

/// 打った文字から作る候補（UX-04）。`top` は機能より先、`bottom` は後ろに並べる。
/// `hits` は言葉が当たったスライドの番号。
pub fn quick_entries(
    query: &str,
    ctx: &Ctx,
    hits: &[usize],
    recent: &[std::path::PathBuf],
) -> (Vec<Entry>, Vec<Entry>) {
    let wrap = Command::Quick;
    let mut top: Vec<Entry> = quick::calc_entry(query, wrap).into_iter().collect();
    if let Some(i) = quick::nth(query, &["枚目", "枚"], ctx.slides) {
        let name = format!("{} 枚目へ移動", i + 1);
        top.push(quick::entry(wrap(Quick::Nth(i)), name));
    }
    if let Some(s) = quick::size(query) {
        let name = format!("文字の大きさを {} にする", f64::from(s) / 100.0);
        top.push(quick::entry(wrap(Quick::Size(s)), name));
    }
    if let Some((color, rgb)) = quick::color(query) {
        let name = format!("文字の色を{color}にする");
        top.push(quick::entry(wrap(Quick::Color(rgb)), name));
    }
    // 動かない候補は出さない。
    top.retain(|e| available(e.command, ctx).is_ok());
    let word = quick::excerpt(query.trim());
    let mut bottom: Vec<Entry> = hits
        .iter()
        .take(5)
        .map(|&i| {
            let name = format!("本文の「{word}」: {} 枚目へ", i + 1);
            quick::entry(wrap(Quick::Nth(i)), name)
        })
        .collect();
    bottom.extend(quick::recent_entries(query, recent, wrap));
    (top, bottom)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(kind: PanelKind) -> Ctx {
        Ctx {
            kind,
            has_text: false,
            reading: false,
            can_undo: true,
            can_redo: false,
            slides: 3,
            external: External::None,
            can_overwrite: false,
        }
    }

    #[test]
    fn quick_entries_offer_only_what_works() {
        let c = ctx(PanelKind::Slide);
        let names = |q: &str, c: &Ctx| -> Vec<Command> {
            let (top, bottom) = quick_entries(q, c, &[1], &[]);
            top.iter().chain(&bottom).map(|e| e.command).collect()
        };
        let hit = Command::Quick(Quick::Nth(1));
        assert_eq!(names("3枚目", &c), [Command::Quick(Quick::Nth(2)), hit]);
        assert_eq!(names("4枚目", &c), [hit]);
        // 文字を選んでいなければ、大きさ・色は出さない。
        assert_eq!(names("文字 48", &c), [hit]);
        let text = Ctx {
            has_text: true,
            ..c
        };
        assert_eq!(
            names("朱", &text),
            [Command::Quick(Quick::Color(0xeb6101)), hit]
        );
        let reading = Ctx {
            reading: true,
            ..text
        };
        assert_eq!(names("朱", &reading), [hit]);
    }

    #[test]
    fn external_change_commands_in_palette() {
        use Command::*;
        let e = entries(&[]);
        for (cmd, name) in [
            (Reload, ex::RELOAD),
            (Overwrite, ex::OVERWRITE),
            (SaveAs, ex::SAVE_AS),
        ] {
            assert!(e.iter().any(|x| x.command == cmd && x.name == name));
        }
        let c = ctx(PanelKind::Slide);
        assert!(available(SaveAs, &c).is_ok());
        assert_eq!(available(Reload, &c), Err("外での変更はありません"));
        assert_eq!(available(Overwrite, &c), Err("外での変更はありません"));
        let changed = Ctx {
            external: External::Changed,
            ..c
        };
        assert!(available(Reload, &changed).is_ok());
        assert_eq!(
            available(Overwrite, &changed),
            Err("このファイルには上書きできません")
        );
        let ok = Ctx {
            can_overwrite: true,
            ..changed
        };
        assert!(available(Overwrite, &ok).is_ok());
        let missing = Ctx {
            external: External::Missing,
            ..c
        };
        assert!(available(Reload, &missing).is_err());
        assert!(available(SaveAs, &missing).is_ok());
        // 閲覧モード: 読み直す・別名で保存はできる、上書きはしない（AC-032）。
        let reading = Ctx {
            reading: true,
            ..ok
        };
        assert!(available(Reload, &reading).is_ok());
        assert!(available(SaveAs, &reading).is_ok());
        assert!(available(Overwrite, &reading).is_err());
    }

    fn top(e: &[Entry], q: &str, n: usize) -> Vec<String> {
        search(e, q)
            .into_iter()
            .take(n)
            .map(|i| e[i].name.clone())
            .collect()
    }

    /// AC-017: 「左揃え」「PDF」などが上位3件以内に出る。
    #[test]
    fn command_palette_finds_in_top3() {
        let e = entries(&["タイトル スライド".into(), "白紙".into()]);
        for (q, want) in [
            ("左揃え", "左揃え"),
            ("PDF", "PDF に書き出す"),
            ("ｐｄｆ", "PDF に書き出す"),
            ("pdf", "PDF に書き出す"),
            ("発表", "発表"),
            ("スライドショー", "発表"),
            ("閲覧", "閲覧モードの切り替え"),
            ("太字", "太字"),
            ("元に戻す", "元に戻す"),
            ("行を削除", "行を削除"),
            ("結合", "セルを結合"),
            ("グラフ データ", "グラフのデータを編集"),
            ("グラフ 円", "グラフを挿入: 円"),
            ("散布図", "グラフを挿入: 散布図"),
            ("画像", "画像を挿入"),
            ("白紙", "スライドを追加: 白紙"),
            ("背景 赤", "背景: 赤"),
            ("レイアウト 変更 白紙", "レイアウトを変更: 白紙"),
            ("幅", "幅を入力"),
            ("テキストボックス", "文字を挿入（テキストボックス）"),
            ("楕円", "図形を挿入: 楕円"),
            ("表 3行×4列", "表を挿入: 3行×4列"),
            ("塗り 赤", "塗り: 赤"),
            ("検索", "検索"),
            ("置換", "置換"),
            ("置き換え", "置換"),
            ("find", "検索"),
            ("切り替え", "画面切り替え: なし"),
            ("切り替え フェード", "画面切り替え: フェード"),
            ("トランジション", "画面切り替え: なし"),
            ("切り替え 長さ", "画面切り替えの長さを入力"),
            ("切り替え 方向", "画面切り替えの方向: 右から"),
            ("ノート", "ノートを表示/隠す"),
            ("メモ", "ノートを表示/隠す"),
            ("発表者ツール", "発表者ツール"),
            ("タイマー", "発表者ツール"),
            ("コメント", "コメントを追加"),
            ("コメント 一覧", "コメント一覧を開く"),
        ] {
            let t = top(&e, q, 3);
            assert!(t.iter().any(|n| n == want), "{q}: {t:?}");
        }
        assert_eq!(top(&e, "左揃え", 1), ["左揃え"]);
        assert!(search(&e, "ぬぬぬ").is_empty());
        assert_eq!(search(&e, "").len(), e.len());
    }

    /// 道具バーと右パネルのボタンはすべて登録されている。
    #[test]
    fn command_palette_covers_toolbar_and_panel() {
        let e = entries(&[]);
        let has = |c: Command| e.iter().any(|x| x.command == c);
        use Command::*;
        for c in [
            Save,
            ExportPdf,
            StartShow,
            ToggleReader,
            TogglePanel,
            AddSlide(None),
            DuplicateSlide,
            DeleteSlide,
            Copy,
            Cut,
            Paste,
            DuplicateShapes,
            DeleteShapes,
            EditChart,
        ] {
            assert!(has(c), "{c:?}");
        }
        for a in crate::selection_transform::Align::ALL {
            assert!(has(Align(a)));
        }
        for a in TableAction::BUTTONS {
            assert!(has(Table(a)));
        }
        for f in Field::POSITION
            .into_iter()
            .chain([Field::ColumnWidth, Field::RowHeight])
        {
            assert!(has(Focus(f)));
        }
        for i in 0..COLORS.len() {
            assert!(has(Text(TextCmd::Color(i))) && has(Fill(Some(i))) && has(Line(Some(i))));
            assert!(has(Table(TableAction::Fill(Some(i)))));
        }
        for i in 0..FONTS.len() {
            assert!(has(Text(TextCmd::Font(i))));
        }
        assert!(has(Fill(None)) && has(Line(None)) && has(Table(TableAction::Fill(None))));
        assert!(has(Background(None)) && has(Background(Some(0))));
        assert!(has(Find) && has(Replace));
        assert!(has(ToggleNotes) && has(StartPresenter));
        assert!(has(ShowComments) && has(AddComment));
        // アニメーション（M9-T06、AC-044）
        for i in 0..CHOICES.len() {
            assert!(has(AnimationAdd(i)));
        }
        assert!(has(AnimationDelete));
        for t in Tweak::ALL {
            assert!(has(AnimationTweak(t)));
        }
        // 右パネルの画面切り替え（M6-T06）
        for c in TransitionChoice::ALL {
            assert!(has(Transition(c)));
        }
        for d in DIRECTIONS {
            assert!(has(TransitionDirection(d)));
        }
        assert!(has(Focus(Field::TransitionDuration)));
        for i in 0..SLIDE_SIZES.len() {
            assert!(has(SlideSize(i)));
        }
        // 道具バーの挿入はすべて登録する（AC-017）。
        assert!(has(Insert(InsertCmd::Text)));
        assert!(has(Insert(InsertCmd::Image)));
        for p in ShapePreset::ALL {
            assert!(has(Insert(InsertCmd::Shape(p))));
        }
        assert!(
            has(Insert(InsertCmd::Table(1, 1)))
                && has(Insert(InsertCmd::Table(TABLE_MAX, TABLE_MAX)))
        );
        for p in ChartPreset::ALL {
            assert!(has(Insert(InsertCmd::Chart(p))));
        }
        assert!(e.iter().any(|x| x.name == "グラフを挿入: 散布図"));
        for c in [
            New,
            ExportCopy,
            StartShowHere,
            ToggleList,
            ShowMotion,
            Zoom(true),
            Zoom(false),
            ZoomFit,
        ] {
            assert!(has(c), "{c:?}");
        }
        for a in [
            TextAlign::Left,
            TextAlign::Center,
            TextAlign::Right,
            TextAlign::Justify,
        ] {
            assert!(has(Text(TextCmd::Align(a))));
        }
        // 名前は重ならない
        let mut names: Vec<&str> = e.iter().map(|x| x.name.as_str()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), e.len());
    }

    #[test]
    fn command_palette_availability() {
        use Command::*;
        let c = ctx(PanelKind::Slide);
        assert!(available(ExportPdf, &c).is_ok());
        assert!(available(Print, &c).is_ok());
        assert!(available(Print, &Ctx { reading: true, ..c }).is_ok());
        assert!(
            entries(&[])
                .iter()
                .any(|x| x.command == Print && x.name == "印刷")
        );
        assert!(available(Save, &c).is_ok());
        let reading = Ctx { reading: true, ..c };
        assert_eq!(available(Save, &reading), Err("閲覧モードでは使えません"));
        assert!(available(Align(crate::selection_transform::Align::Left), &c).is_err());
        assert!(available(Redo, &c).is_err());
        assert!(available(Undo, &c).is_ok());
        assert!(available(Table(TableAction::Merge), &ctx(PanelKind::Table(0))).is_ok());
        assert!(available(Table(TableAction::Merge), &ctx(PanelKind::Shape(0))).is_err());
        assert!(available(Fill(None), &ctx(PanelKind::Shape(0))).is_ok());
        assert!(available(Focus(Field::X), &ctx(PanelKind::Multi)).is_err());
        assert!(available(EditChart, &ctx(PanelKind::Chart(1))).is_ok());
        assert!(available(Text(TextCmd::Bullet), &ctx(PanelKind::Text(0))).is_err());
        assert!(available(TogglePanel, &c).is_ok());
        let r = Ctx {
            reading: true,
            ..ctx(PanelKind::Shape(0))
        };
        assert_eq!(available(Fill(None), &r), Err("閲覧モードでは使えません"));
        assert!(available(ToggleReader, &r).is_ok());
        assert!(available(NextSlide, &r).is_ok());
        let empty = Ctx { slides: 0, ..c };
        assert!(available(StartShow, &empty).is_err());
        assert!(available(AddSlide(None), &empty).is_ok());
        assert!(available(Insert(InsertCmd::Text), &empty).is_err());
        assert!(available(Insert(InsertCmd::Image), &c).is_ok());
        // AC-042: 閲覧モードでも検索は使えるが、置換は使えない
        assert!(available(Find, &reading).is_ok());
        assert_eq!(
            available(Replace, &reading),
            Err("閲覧モードでは使えません")
        );
        assert!(available(Replace, &c).is_ok());
        // AC-042: ノート欄は閲覧モードでは出さない
        assert!(available(ToggleNotes, &c).is_ok());
        // AC-042: 発表者ツールは閲覧モードでも使える
        assert!(available(StartPresenter, &reading).is_ok());
        assert!(available(StartPresenter, &empty).is_err());
        assert_eq!(
            available(ToggleNotes, &reading),
            Err("閲覧モードでは使えません")
        );
        // AC-042・044: コメントの一覧は閲覧モードでも開ける。追加は出さない
        assert!(available(ShowComments, &reading).is_ok());
        assert!(available(AddComment, &c).is_ok());
        assert_eq!(
            available(AddComment, &reading),
            Err("閲覧モードでは使えません")
        );
        assert!(available(AddComment, &empty).is_err());
        // AC-044: アニメーションは閲覧モードでは出さない・図形を選んでから
        let shape = ctx(PanelKind::Shape(0));
        assert!(available(AnimationAdd(0), &shape).is_ok());
        assert!(available(AnimationDelete, &shape).is_ok());
        assert!(available(AnimationAdd(0), &c).is_err());
        assert!(available(AnimationTweak(Tweak::Start), &c).is_err());
        let shape_read = Ctx {
            reading: true,
            ..shape
        };
        assert_eq!(
            available(AnimationAdd(0), &shape_read),
            Err("閲覧モードでは使えません")
        );
        assert_eq!(
            available(AnimationDelete, &shape_read),
            Err("閲覧モードでは使えません")
        );
        assert!(available(Transition(TransitionChoice::Fade), &c).is_ok());
        assert!(available(Transition(TransitionChoice::Fade), &empty).is_err());
        assert!(available(Focus(Field::TransitionDuration), &c).is_ok());
        assert_eq!(
            available(TransitionDirection(Direction::Up), &reading),
            Err("閲覧モードでは使えません")
        );
        assert_eq!(
            available(Insert(InsertCmd::Table(2, 2)), &reading),
            Err("閲覧モードでは使えません")
        );
    }
}

//! コマンド検索（⌘K / Ctrl+K、PLAN M3-T08、AC-027）の決まり: 機能の一覧・使えるかどうか・開いている間のキー。
//! あいまい検索・候補の並べ方・一覧の描画は `ppew_ui::command_palette`（D-041）。
//!
//! 道具バーと右パネルのボタンはここに同じ名前で登録する（書式・行と列は `FormatCmd::name`・`StructCmd::name`）。
//! 実行は画面（main.rs の `run_command`）がボタンと同じ関数を呼ぶ。条件付き書式・入力規則・閲覧モードは
//! `Command` に腕を足し、`entries`・`available`・`run_command` に1行ずつ足す。ウィンドウなしでテストできる。

use ppew_sml::{BorderTarget, HAlign, LineStyle, PasteKind, VAlign};
use ppew_ui::line_input::LineInput;
use ppew_ui::quick::{self, Quick};

use crate::chart_edit::{ChartField, NewKind};
use crate::find_replace::FindOpt;
use crate::format_panel::{
    BORDER_TARGETS, Field, Flag, FormatCmd, Inspect, LINE_STYLES, Mixed, NumKind, SWATCHES,
    TOOLBAR_FILL, TOOLBAR_TEXT_COLOR,
};
use crate::grid::{GridState, col_name};
use crate::sheet_view::Book;
use crate::structure::StructCmd;
use crate::ui_layout::{Rect, Whole};

pub use ppew_ui::command_palette::{Palette, is_palette_key};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    /// 版・主なキー操作・ライセンス表記の場所。
    About,
    /// 控えの2か所目を選ぶ（D-210）。
    Mirror,
    /// 打った文字から作る候補（UX-04）。
    Quick(Quick),
    // 書式（`format_cmd` で FormatCmd に写す）
    Flag(Flag),
    NumFmt(NumKind),
    TextColor(Option<u32>),
    Fill(Option<u32>),
    HAlign(HAlign),
    VAlign(VAlign),
    Border(BorderTarget),
    Merge,
    Unmerge,
    MergeToggle,
    /// 罫線のボタンで付ける線の種類・色（右パネルで選ぶ）。
    LineStyle(Option<LineStyle>),
    LineColor(u32),
    /// 文字の大きさを 1pt 上げる（true）・下げる。
    FontStep(bool),
    /// 小数の桁を増やす（true）・減らす。
    Decimals(bool),
    /// 上（無ければ左）の数値の合計の式を入れ始める。
    AutoSum,
    /// 選んだグラフの種類を変える・削除・凡例の出し入れ。
    ChartKind(NewKind),
    /// 写真をファイルから入れる（何枚でも）。
    InsertPicture,
    ChartDelete,
    ChartLegend,
    ChartGridlines,
    PivotGrandTotals,
    /// 表の拡大（true）・縮小と、100% に戻す。
    Zoom(bool),
    ZoomReset,
    /// 右パネルの入力欄に移る（書式コード・フォント・大きさ・幅・高さ）。
    Field(Field),
    /// 行・列の挿入・削除・非表示・再表示。
    Struct(StructCmd),
    AddSheet,
    DuplicateSheet,
    DeleteSheet,
    RenameSheet,
    /// 表示中のシートを左（false）・右（true）の隣と入れ替える。
    MoveSheet(bool),
    Copy,
    Cut,
    Paste(PasteKind),
    FillDown,
    FillRight,
    SortAsc,
    SortDesc,
    /// 右パネルの並べ替えに選択中の列をキーとして足す・キーで並べ替える。
    SortAddKey,
    SortRun,
    ToggleFilter,
    Find,
    Replace,
    FindNext,
    FindPrev,
    /// 検索の欄の中: 置換（1件・すべて）・条件の切り替え・閉じる。
    ReplaceOne,
    ReplaceAll,
    FindOpt(FindOpt),
    CloseFind,
    /// フィルターの欄（▼で開いた列）の中: 適用・条件を外す・閉じる。
    FilterApply,
    FilterClear,
    FilterClose,
    Freeze,
    Unfreeze,
    /// 右パネルの条件付き書式（false）・入力規則（true）の欄を開く。
    OpenRules(bool),
    /// 選んだセルのピボットテーブルを元の範囲から集計し直す。
    RefreshPivot,
    /// 確認してから外部参照の相手を読んで値を取り直す（AC-010）。
    RefreshExternal,
    /// 選んだ範囲（1セルなら周りの表）からピボットテーブルを新しいシートに作る。
    AddPivot,
    CleanData,
    /// 出す前の点検（UX-02）。
    Preflight,
    /// 本全体の計算の見せ方（精度の設定）。
    Precision(ppew_sml::Precision),
    /// 選んだセルの正確な値の欄を開く。
    ExactValue,
    /// 選んだセルの「この数字はどこから」の欄を開く（UX-07）。
    Explain,
    /// 前の版をのぞく（UX-01）。
    Versions,
    /// 選んだセルの数字を、Slides につないで貼れる形でコピーする（UX-03）。
    CopyLink,
    /// 数を仮に動かして結果を見る欄を開く（UX-09）。
    WhatIf,
    /// 選んだ範囲からグラフを作る（種類つき）。
    AddChart(crate::chart_edit::NewKind),
    Undo,
    Redo,
    /// 上書き保存（⌘S）。
    Save,
    /// 別名で保存（.xlsx）。
    SaveAs,
    ExportPdf,
    /// PDF にして閲覧ソフトで開く（⌘P）。
    Print,
    /// 右の欄で用紙・向き・拡大縮小・印刷範囲を変える。
    PrintSettings,
    Open,
    /// 新しい表（⌘N。編集画面からは新しいウィンドウで）。
    NewBook,
    TogglePanel,
    /// 編集モードと閲覧モードの切り替え（⌘⇧R）。
    ToggleReader,
    /// 外での変更の帯の「読み直す」「このまま上書き」と、通知の帯の「閉じる」。
    Reload,
    Overwrite,
    CloseNotice,
}

impl Command {
    /// 書式の操作なら、道具バー・右パネルと同じ `FormatCmd`。
    pub fn format_cmd(self) -> Option<FormatCmd> {
        Some(match self {
            Command::Flag(f) => FormatCmd::Toggle(f),
            Command::NumFmt(k) => FormatCmd::NumFmt(k),
            Command::TextColor(c) => FormatCmd::TextColor(c),
            Command::Fill(c) => FormatCmd::Fill(c),
            Command::HAlign(h) => FormatCmd::HAlign(h),
            Command::VAlign(v) => FormatCmd::VAlign(v),
            Command::Border(t) => FormatCmd::Border(t),
            Command::Merge => FormatCmd::Merge,
            Command::Unmerge => FormatCmd::Unmerge,
            Command::MergeToggle => FormatCmd::MergeToggle,
            Command::Quick(Quick::Size(s)) => FormatCmd::FontSize((s / 100) as i32),
            Command::Quick(Quick::Color(c)) => FormatCmd::TextColor(Some(c)),
            _ => return None,
        })
    }

    /// 実行の後に右パネルを見せる（狭い幅で畳んでいれば開く）か。右パネルの欄・選ぶ状態を使うもの。
    pub fn shows_panel(self) -> bool {
        matches!(
            self,
            Command::Field(_)
                | Command::Find
                | Command::Replace
                | Command::SortAddKey
                | Command::FindOpt(_)
                | Command::OpenRules(_)
                | Command::AddPivot
                | Command::CleanData
                | Command::Preflight
                | Command::Explain
                | Command::ExactValue
                | Command::WhatIf
                | Command::PrintSettings
        )
    }
}

pub static ABOUT: ppew_ui::about::About = ppew_ui::about::About {
    name: "PPEW Sheets",
    accent: ppew_ui::theme::SHEETS,
    keys: &[
        ("機能を検索", "⌘K", "Ctrl+K"),
        ("新しい表", "⌘N", "Ctrl+N"),
        ("開く", "⌘O", "Ctrl+O"),
        ("保存", "⌘S", "Ctrl+S"),
        ("印刷", "⌘P", "Ctrl+P"),
        ("元に戻す", "⌘Z", "Ctrl+Z"),
        ("やり直し", "⇧⌘Z", "Ctrl+Y"),
        ("検索", "⌘F", "Ctrl+F"),
        ("置換", "⌘H", "Ctrl+H"),
        ("閲覧モードの切り替え", "⇧⌘R", "Ctrl+Shift+R"),
    ],
};

/// 一覧の1件（検索・並べ方・描画は `ppew_ui::command_palette`）。
pub type Entry = ppew_ui::command_palette::Entry<Command>;

/// 色の見本（`SWATCHES` と同じ順）の名前。
pub const SWATCH_NAMES: [&str; 10] = [
    "黒",
    "白",
    "灰色",
    "赤",
    "オレンジ",
    "黄",
    "緑",
    "水色",
    "青",
    "紫",
];

const MAC: bool = cfg!(target_os = "macos");

fn sc(mac: &'static str, other: &'static str) -> &'static str {
    if MAC { mac } else { other }
}

pub(crate) fn color_name(c: u32) -> &'static str {
    SWATCHES
        .iter()
        .position(|&s| s == c)
        .and_then(|i| SWATCH_NAMES.get(i))
        .copied()
        .unwrap_or("")
}

/// 書式の言い換え（ひらがな・英語）。
fn format_keywords(cmd: Command) -> &'static str {
    match cmd {
        Command::Flag(Flag::Bold) => "ふとじ 太い bold",
        Command::Flag(Flag::Italic) => "しゃたい イタリック italic",
        Command::Flag(Flag::Underline) => "かせん アンダーライン underline",
        Command::Flag(Flag::Wrap) => "おりかえし 折り返し wrap 改行",
        Command::NumFmt(_) => "すうち 表示形式 書式 けいしき number format",
        Command::TextColor(_) => "もじいろ 文字の色 フォントの色 font color",
        Command::Fill(_) => "ぬりつぶし 背景色 塗り セルの色 fill color",
        Command::HAlign(_) | Command::VAlign(_) => "そろえ 配置 はいち align",
        Command::Border(_) => "けいせん 枠線 罫線 border",
        _ => "けつごう 結合 merge",
    }
}

/// 機能の一覧（登録順 = 検索語が空のときの並び）。
pub fn entries() -> Vec<Entry> {
    use Command::*;
    let mut v = Vec::new();
    let mut add = |command, name: String, keywords, shortcut| {
        v.push(Entry {
            command,
            name,
            keywords,
            shortcut,
        })
    };
    // 書式（道具バー・右パネル）
    let mut fmts: Vec<Command> = [
        crate::format_panel::Flag::Bold,
        crate::format_panel::Flag::Italic,
        crate::format_panel::Flag::Underline,
        crate::format_panel::Flag::Wrap,
    ]
    .into_iter()
    .map(Command::Flag)
    .collect();
    fmts.extend(NumKind::ALL.map(NumFmt));
    fmts.extend([
        HAlign(ppew_sml::HAlign::General),
        HAlign(ppew_sml::HAlign::Left),
        HAlign(ppew_sml::HAlign::Center),
        HAlign(ppew_sml::HAlign::Right),
        VAlign(ppew_sml::VAlign::Top),
        VAlign(ppew_sml::VAlign::Center),
        VAlign(ppew_sml::VAlign::Bottom),
    ]);
    fmts.extend(BORDER_TARGETS.map(|(t, _)| Border(t)));
    fmts.extend([MergeToggle, Merge, Unmerge, TextColor(None), Fill(None)]);
    for c in fmts {
        if let Some(f) = c.format_cmd() {
            add(c, f.name().into(), format_keywords(c), "");
        }
    }
    // 道具バーの色を先に、右パネルの見本を後に（同じ色は1回だけ）。
    let text_colors = std::iter::once(TOOLBAR_TEXT_COLOR)
        .chain(SWATCHES.into_iter().filter(|&c| c != TOOLBAR_TEXT_COLOR));
    for c in text_colors {
        let cmd = TextColor(Some(c));
        add(
            cmd,
            format!("文字色: {}", color_name(c)),
            format_keywords(cmd),
            "",
        );
    }
    let fills =
        std::iter::once(TOOLBAR_FILL).chain(SWATCHES.into_iter().filter(|&c| c != TOOLBAR_FILL));
    for c in fills {
        let cmd = Fill(Some(c));
        add(
            cmd,
            format!("塗りつぶし: {}", color_name(c)),
            format_keywords(cmd),
            "",
        );
    }
    for (s, label) in LINE_STYLES {
        add(
            LineStyle(s),
            format!("罫線の種類: {label}"),
            "けいせん 線の種類 罫線 line style",
            "",
        );
    }
    for c in SWATCHES {
        add(
            LineColor(c),
            format!("罫線の色: {}", color_name(c)),
            "けいせん 線の色 罫線 line color",
            "",
        );
    }
    for (f, name, kw) in [
        (
            crate::format_panel::Field::NumFmt,
            "ユーザー定義の書式コード",
            "すうち 表示形式 書式 コード custom format",
        ),
        (
            crate::format_panel::Field::FontName,
            "フォント名",
            "ふぉんと 書体 font",
        ),
        (
            crate::format_panel::Field::FontSize,
            "文字の大きさ",
            "もじのおおきさ サイズ フォントサイズ font size",
        ),
        (
            crate::format_panel::Field::ColWidth,
            "列の幅",
            "れつのはば 幅 width column",
        ),
        (
            crate::format_panel::Field::RowHeight,
            "行の高さ",
            "ぎょうのたかさ 高さ height row",
        ),
    ] {
        add(Command::Field(f), name.into(), kw, "");
    }
    for (c, name, kw) in [
        (
            FontStep(true),
            "文字を大きく",
            "もじのおおきさ サイズ font size",
        ),
        (
            FontStep(false),
            "文字を小さく",
            "もじのおおきさ サイズ font size",
        ),
        (
            Decimals(true),
            "小数の桁を増やす",
            "しょうすう けた decimal",
        ),
        (
            Decimals(false),
            "小数の桁を減らす",
            "しょうすう けた decimal",
        ),
        (AutoSum, "合計", "ごうけい オートサム sum"),
    ] {
        add(c, name.into(), kw, "");
    }
    for k in NewKind::ALL {
        add(
            ChartKind(k),
            format!("グラフの種類を変更: {}", k.label()),
            "ぐらふ chart type",
            "",
        );
    }
    for (c, name, kw) in [
        (
            ChartDelete,
            "グラフ・画像を削除",
            "ぐらふ がぞう 写真 しゃしん さくじょ delete chart picture",
        ),
        (
            ChartLegend,
            "グラフの凡例の表示を切り替え",
            "ぐらふ はんれい legend",
        ),
        (
            ChartGridlines,
            "グラフの目盛り線の表示を切り替え",
            "ぐらふ めもりせん gridlines",
        ),
        (
            PivotGrandTotals,
            "ピボットの合計の行と列の表示を切り替え",
            "ぴぼっと そうけい ごうけい grand total",
        ),
        (
            Command::Field(crate::format_panel::Field::Chart(ChartField::Title)),
            "グラフのタイトル",
            "ぐらふ 題名 chart title",
        ),
        (
            Command::Field(crate::format_panel::Field::Chart(ChartField::XTitle)),
            "グラフの横軸のタイトル",
            "ぐらふ よこじく axis",
        ),
        (
            Command::Field(crate::format_panel::Field::Chart(ChartField::YTitle)),
            "グラフの縦軸のタイトル",
            "ぐらふ たてじく axis",
        ),
        (
            Command::Field(crate::format_panel::Field::Chart(ChartField::Data)),
            "グラフのデータ範囲",
            "ぐらふ はんい data range",
        ),
    ] {
        add(c, name.into(), kw, "");
    }
    for (c, name, shortcut) in [
        (Zoom(true), "表を拡大", sc("⌘+", "Ctrl++")),
        (Zoom(false), "表を縮小", sc("⌘-", "Ctrl+-")),
        (ZoomReset, "表を 100% にする", sc("⌘0", "Ctrl+0")),
    ] {
        add(
            c,
            name.into(),
            "かくだい しゅくしょう ばいりつ zoom",
            shortcut,
        );
    }
    // 行と列
    for s in StructCmd::BUTTONS {
        let kw = match s {
            StructCmd::InsertCols | StructCmd::InsertRows => "そうにゅう 追加 insert",
            StructCmd::DeleteCols | StructCmd::DeleteRows => "さくじょ 消す delete",
            StructCmd::HideCols | StructCmd::HideRows => "ひひょうじ 隠す hide",
            _ => "さいひょうじ 表示 unhide",
        };
        add(Struct(s), s.name().into(), kw, "");
    }
    // シート
    add(
        AddSheet,
        "シートを追加".into(),
        "しーと 新しいシート 挿入 add sheet",
        "",
    );
    add(
        DuplicateSheet,
        "シートを複製".into(),
        "しーと ふくせい コピー duplicate sheet copy",
        "",
    );
    add(
        DeleteSheet,
        "シートを削除".into(),
        "しーと 消す delete sheet",
        "",
    );
    add(
        RenameSheet,
        "シートの名前を変更".into(),
        "しーと なまえ 名前の変更 rename sheet",
        "",
    );
    add(
        MoveSheet(false),
        "シートを左へ移動".into(),
        "しーと いどう 並べ替え 順番 move sheet left",
        "",
    );
    add(
        MoveSheet(true),
        "シートを右へ移動".into(),
        "しーと いどう 並べ替え 順番 move sheet right",
        "",
    );
    // クリップボード・オートフィル
    add(
        Copy,
        "コピー".into(),
        "こぴー 複写 copy",
        sc("⌘C", "Ctrl+C"),
    );
    add(
        Cut,
        "切り取り".into(),
        "きりとり カット cut",
        sc("⌘X", "Ctrl+X"),
    );
    add(
        Paste(PasteKind::All),
        "貼り付け".into(),
        "はりつけ ペースト paste",
        sc("⌘V", "Ctrl+V"),
    );
    add(
        Paste(PasteKind::Values),
        "値の貼り付け".into(),
        "はりつけ 値だけ あたい paste values",
        "",
    );
    add(
        Paste(PasteKind::Formats),
        "書式の貼り付け".into(),
        "はりつけ 書式だけ しょしき paste formats",
        "",
    );
    add(
        FillDown,
        "下へコピー".into(),
        "したへこぴー フィル オートフィル fill down",
        sc("⌘D", "Ctrl+D"),
    );
    add(
        FillRight,
        "右へコピー".into(),
        "みぎへこぴー フィル オートフィル fill right",
        sc("⌘R", "Ctrl+R"),
    );
    // 並べ替え・フィルター
    add(
        SortAsc,
        "昇順で並べ替え".into(),
        "しょうじゅん ならべかえ ソート sort ascending",
        "",
    );
    add(
        SortDesc,
        "降順で並べ替え".into(),
        "こうじゅん ならべかえ ソート sort descending",
        "",
    );
    add(
        SortAddKey,
        "並べ替えのキーに選択中の列を足す".into(),
        "ならべかえ キー ソート sort key",
        "",
    );
    add(
        SortRun,
        "並べ替え（右パネルのキー）".into(),
        "ならべかえ ソート 複数のキー sort",
        "",
    );
    add(
        ToggleFilter,
        "フィルターの切り替え".into(),
        "ふぃるたー 絞り込み オートフィルター filter",
        "",
    );
    // 検索・枠の固定
    add(
        Find,
        "検索".into(),
        "けんさく 探す find",
        sc("⌘F", "Ctrl+F"),
    );
    add(
        Replace,
        "置換".into(),
        "ちかん 置き換え すべて置換 replace",
        sc("⌘H", "Ctrl+H"),
    );
    add(FindNext, "次を検索".into(), "けんさく 次へ find next", "");
    add(
        FindPrev,
        "前を検索".into(),
        "けんさく 前へ find previous",
        "",
    );
    add(
        ReplaceOne,
        "置換を実行".into(),
        "ちかん 置き換え 1件 replace",
        "",
    );
    add(
        ReplaceAll,
        "すべて置換".into(),
        "ちかん 置き換え 全部 replace all",
        "",
    );
    for o in crate::find_replace::FindOpt::ALL {
        add(
            FindOpt(o),
            format!("検索の条件: {}", o.label()),
            "けんさく じょうけん オプション find option",
            "",
        );
    }
    add(
        CloseFind,
        "検索の欄を閉じる".into(),
        "けんさく とじる close find",
        "",
    );
    add(
        FilterApply,
        "フィルターの条件を適用".into(),
        "ふぃるたー 絞り込み 適用 apply filter",
        "",
    );
    add(
        FilterClear,
        "フィルターの条件を外す".into(),
        "ふぃるたー 絞り込み 解除 clear filter",
        "",
    );
    add(
        FilterClose,
        "フィルターの欄を閉じる".into(),
        "ふぃるたー とじる close filter",
        "",
    );
    add(
        Freeze,
        "枠を固定".into(),
        "わくのこてい ウィンドウ枠の固定 こてい freeze panes",
        "",
    );
    add(
        Unfreeze,
        "枠の固定を解除".into(),
        "わくのこてい 固定の解除 かいじょ unfreeze panes",
        "",
    );
    add(
        OpenRules(false),
        "条件付き書式".into(),
        "じょうけんつきしょしき 条件付き書式 データバー カラースケール 上位 conditional format",
        "",
    );
    add(
        OpenRules(true),
        "入力規則".into(),
        "にゅうりょくきそく データの入力規則 プルダウン リスト data validation",
        "",
    );
    add(
        RefreshExternal,
        "外部参照を更新".into(),
        "がいぶさんしょう 更新 こうしん 外部ブック リンク external link refresh",
        "",
    );
    add(
        RefreshPivot,
        "ピボットの更新".into(),
        "ぴぼっと ピボットテーブル 更新 こうしん 集計 refresh pivot",
        "",
    );
    add(
        AddPivot,
        "ピボットテーブルを作る".into(),
        "ぴぼっと ピボットテーブル 作成 さくせい 挿入 そうにゅう 集計 しゅうけい insert pivot table",
        "",
    );
    add(
        CleanData,
        "データの掃除".into(),
        "そうじ 掃除 クリーン 日付 全角 数字 空白 重複 同じ行 clean data",
        "",
    );
    add(
        Preflight,
        "出す前の点検".into(),
        "点検 てんけん 出す前 送る前 エラー 非表示 コメント 見直し check preflight",
        "",
    );
    for p in [ppew_sml::Precision::Excel, ppew_sml::Precision::ExactView] {
        add(
            Precision(p),
            format!("計算の見せ方: {}", crate::precision_ui::label(p)),
            "せいかく 正確 精度 せいど 分数 ぶんすう 循環小数 excel precision exact",
            "",
        );
    }
    add(
        ExactValue,
        "正確な値を見る".into(),
        "せいかく 分数 丸め まるめ 食い違い ！ exact",
        "",
    );
    add(
        Explain,
        "この数字はどこから".into(),
        "どこから 数式 しき 説明 せつめい 元 もと 参照元 参照先 トレース explain trace",
        "",
    );
    add(
        CopyLink,
        "つなげる形でコピー".into(),
        "つなげて コピー 数字 つながった slides 資料 貼り付け copy link",
        "",
    );
    add(
        Versions,
        "前の版をのぞく".into(),
        "まえのはん 版 履歴 りれき 控え ひかえ 戻す もどす バックアップ version history backup",
        "",
    );
    add(
        WhatIf,
        "試し書き".into(),
        "ためしがき 試す 仮 もしも シミュレーション つまみ 案 what if whatif simulation",
        "",
    );
    // グラフ
    for k in crate::chart_edit::NewKind::ALL {
        add(
            AddChart(k),
            format!("グラフを作る: {}", k.label()),
            "ぐらふ グラフの作成 図表 挿入 chart",
            "",
        );
    }
    add(
        InsertPicture,
        "画像を挿入".into(),
        "がぞう そうにゅう 写真 しゃしん image picture photo",
        "",
    );
    // 履歴・ファイル・画面
    add(
        Undo,
        "元に戻す".into(),
        "もとにもどす 取り消し undo",
        sc("⌘Z", "Ctrl+Z"),
    );
    add(
        Redo,
        "やり直し".into(),
        "やりなおし redo",
        sc("⇧⌘Z", "Ctrl+Y"),
    );
    add(
        Save,
        "保存".into(),
        "ほぞん 上書き保存 うわがき save",
        sc("⌘S", "Ctrl+S"),
    );
    add(
        SaveAs,
        "別名で保存".into(),
        "べつめいでほぞん 名前を付けて保存 コピー save as",
        "",
    );
    add(
        ExportPdf,
        "PDF に書き出す".into(),
        "ぴーでぃーえふ 書き出し エクスポート 出力 pdf export",
        "",
    );
    add(Print, "印刷".into(), "いんさつ print", sc("⌘P", "Ctrl+P"));
    add(
        PrintSettings,
        "印刷の設定".into(),
        "いんさつせってい ページ設定 用紙 ようし 向き 縦 横 印刷範囲 拡大縮小 1ページに収める print setup page",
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
    add(Open, "ファイルを開く".into(), "ひらく 開く open", "");
    add(
        NewBook,
        "新しい表".into(),
        "あたらしいひょう 新規 しんき ブック new",
        sc("⌘N", "Ctrl+N"),
    );
    add(
        TogglePanel,
        "右パネルを開く・閉じる".into(),
        "みぎぱねる 設定 パネル panel",
        "",
    );
    add(
        ToggleReader,
        "閲覧モードの切り替え".into(),
        "えつらん 閲覧 リーダー reader 読む 編集モード へんしゅう",
        sc("⇧⌘R", "Ctrl+Shift+R"),
    );
    add(
        Reload,
        crate::autosave::RELOAD.into(),
        "よみなおす 再読み込み 外での変更 reload",
        "",
    );
    add(
        Overwrite,
        crate::autosave::OVERWRITE.into(),
        "うわがき 外での変更 overwrite",
        "",
    );
    add(
        CloseNotice,
        "通知を閉じる".into(),
        "つうち とじる 通知バー close notice",
        "",
    );
    v
}

/// 使えるかどうかを決める今の状態（道具バー・右パネルのボタンと同じ判定の材料）。
#[derive(Clone, Debug, PartialEq)]
pub struct Ctx {
    /// 計算のモデルがある（デモの本は無い）。
    pub editable: bool,
    /// 保存先のある本（控えがある）。
    pub has_file: bool,
    /// セルの編集中・右パネルの欄の入力中。
    pub editing: bool,
    pub rect: Rect,
    pub whole: Option<Whole>,
    /// 書式を変えられるなら選んだ範囲の書式。
    pub ins: Option<Inspect>,
    pub can_undo: bool,
    pub can_redo: bool,
    pub paste_values: bool,
    pub paste_formats: bool,
    pub sort_keys: bool,
    pub sort_can_add: bool,
    pub find_open: bool,
    pub find_query: bool,
    /// 置換できる条件か（値を対象にすると置換できない）。
    pub can_replace: bool,
    /// フィルターの条件の欄が開いている。
    pub filter_open: bool,
    pub can_freeze: bool,
    pub can_unfreeze: bool,
    pub can_delete_sheet: bool,
    /// 表示中のシートを左・右へ動かせる（端でない）。
    pub can_move_left: bool,
    pub can_move_right: bool,
    /// 選んだセルがピボットテーブルの中。
    pub on_pivot: bool,
    /// グラフを選んでいる。種類などを変えられるのは対応している種類だけ。
    pub chart: bool,
    pub chart_editable: bool,
    /// 閲覧モード（編集の操作は `reader_mode::allows_command` のものだけ）。
    pub reader: bool,
    /// 外での変更の帯で「読み直す」「このまま上書き」を出している。
    pub can_reload: bool,
    /// 「このまま上書き」を出している（上書きしない本では出さない）。
    pub can_overwrite: bool,
    /// 通知の帯が出ている。
    pub notice: bool,
}

impl Ctx {
    pub fn of(b: &Book) -> Self {
        let wb = b.doc.as_ref().map(|d| &d.wb);
        Self {
            editable: b.doc.is_some(),
            has_file: b.file.is_some(),
            editing: b.edit.is_some() || b.field.is_some(),
            rect: b.sel.rect(b.state.sel),
            whole: b.sel.whole,
            ins: b.inspect(),
            can_undo: wb.is_some_and(|w| w.can_undo()),
            can_redo: wb.is_some_and(|w| w.can_redo()),
            paste_values: b.can_paste(PasteKind::Values),
            paste_formats: b.can_paste(PasteKind::Formats),
            sort_keys: !b.sort.keys.is_empty(),
            sort_can_add: b.sort.can_add(),
            find_open: b.find.open,
            find_query: b.find_has_query(),
            can_replace: b.find.can_replace(),
            filter_open: b.filter.is_some(),
            can_freeze: b.can_freeze(),
            can_unfreeze: b.can_unfreeze(),
            can_delete_sheet: b.can_delete_sheet(),
            can_move_left: b.can_move_sheet(false),
            can_move_right: b.can_move_sheet(true),
            on_pivot: b.pivot_here().is_some(),
            chart: b.chart_index().is_some(),
            chart_editable: b.selected_spec().is_some(),
            reader: b.reader,
            can_reload: b
                .file
                .as_ref()
                .is_some_and(|f| f.watcher.state().can_reload()),
            can_overwrite: b.file.as_ref().is_some_and(|f| f.can_overwrite()),
            notice: b.notice.is_some(),
        }
    }
}

pub const NOT_EDITABLE: &str = "この表は編集できません";
pub const OBJECT_SELECTED: &str = "グラフや写真を選んでいる間は使えません（Esc で外せます）";
pub const NO_CHART: &str = "グラフを選んでから使ってください";
pub const WHILE_EDITING: &str = "セルの編集中は使えません";

/// 拡大のキー（⌘＋・⌘−・⌘0）。`=` は Shift なしの ＋。
pub fn zoom_key(key: &str, secondary: bool) -> Option<Command> {
    match key {
        _ if !secondary => None,
        "=" | "+" => Some(Command::Zoom(true)),
        "-" => Some(Command::Zoom(false)),
        "0" => Some(Command::ZoomReset),
        _ => None,
    }
}

/// 合計のキー。Excel と同じく Alt+=、Mac は ⌘⇧T も。
pub fn is_sum_key(key: &str, secondary: bool, alt: bool, shift: bool, mac: bool) -> bool {
    (alt && !secondary && key == "=") || (mac && secondary && shift && key == "t")
}

/// 使えるか。使えなければ理由（候補に薄く出し、選ばれたら通知に出す）。
/// 保存先の無い本には控えが無い。
pub const NO_FILE: &str = "保存したファイルを開いているときに使えます";

pub fn available(cmd: Command, ctx: &Ctx) -> Result<(), &'static str> {
    // 移動・計算・最近のファイルは何も書き換えない。大きさと色は下の書式の決まりに従う。
    if let Command::Quick(q) = cmd
        && !matches!(q, Quick::Size(_) | Quick::Color(_))
    {
        return Ok(());
    }
    if ctx.reader && !crate::reader_mode::allows_command(cmd) {
        return Err(crate::reader_mode::BLOCKED);
    }
    if !ctx.editable
        && !matches!(
            cmd,
            Command::ExportPdf
                | Command::About
                | Command::Mirror
                | Command::Print
                | Command::Open
                | Command::Zoom(_)
                | Command::ZoomReset
                | Command::NewBook
                | Command::TogglePanel
                | Command::Freeze
                | Command::Unfreeze
                | Command::ToggleReader
                | Command::Reload
                | Command::CloseNotice
        )
    {
        return Err(NOT_EDITABLE);
    }
    if matches!(cmd, Command::Versions | Command::CopyLink) && !ctx.has_file {
        return Err(NO_FILE);
    }
    let writes_cells = cmd.format_cmd().is_some()
        || matches!(
            cmd,
            Command::FontStep(_)
                | Command::Decimals(_)
                | Command::AutoSum
                | Command::FillDown
                | Command::FillRight
                | Command::SortAsc
                | Command::SortDesc
                | Command::SortRun
                | Command::Struct(_)
                | Command::AddPivot
        );
    if ctx.chart && writes_cells {
        return Err(OBJECT_SELECTED);
    }
    if let Some(f) = cmd.format_cmd() {
        let Some(ins) = &ctx.ins else {
            return Err(NOT_EDITABLE);
        };
        if !f.enabled(&ctx.rect, ins) {
            return Err(match cmd {
                Command::Unmerge => "結合したセルを選んでから使ってください",
                _ => "2つ以上のセルを選んでから使ってください",
            });
        }
        return Ok(());
    }
    match cmd {
        Command::Field(Field::ColWidth) if !StructCmd::ColWidth(0.0).enabled(ctx.whole) => {
            Err("行全体・全体の選択では使えません")
        }
        Command::Field(Field::RowHeight) if !StructCmd::RowHeight(0.0).enabled(ctx.whole) => {
            Err("列全体・全体の選択では使えません")
        }
        Command::Field(Field::NumFmt | Field::FontName | Field::FontSize | Field::BarSize)
            if ctx.ins.is_none() =>
        {
            Err(NOT_EDITABLE)
        }
        Command::FontStep(up) => match ctx.ins.as_ref().map(|i| &i.size) {
            Some(Mixed::Same(s)) if crate::format_panel::step_size(*s, up).is_some() => Ok(()),
            Some(Mixed::Same(_)) => Err("これ以上は変えられません"),
            Some(Mixed::Mixed) => Err("文字の大きさがそろっていません"),
            None => Err(NOT_EDITABLE),
        },
        Command::Decimals(up) => match ctx.ins.as_ref().map(|i| &i.num_fmt) {
            Some(Mixed::Same(c)) if crate::format_panel::step_decimals(c, up).is_some() => Ok(()),
            Some(Mixed::Same(_)) => Err("この表示形式の桁は変えられません"),
            Some(Mixed::Mixed) => Err("表示形式がそろっていません"),
            None => Err(NOT_EDITABLE),
        },
        Command::AutoSum if ctx.editing => Err(WHILE_EDITING),
        Command::Struct(s) if !s.enabled(ctx.whole) => Err("列・行の見出しを押して選ぶと使えます"),
        Command::Copy
        | Command::Cut
        | Command::FillDown
        | Command::FillRight
        | Command::Undo
        | Command::Redo
            if ctx.editing =>
        {
            Err(WHILE_EDITING)
        }
        Command::FillDown | Command::FillRight if ctx.whole.is_some() => {
            Err("列全体・行全体の選択では使えません")
        }
        Command::Paste(PasteKind::Values) if !ctx.paste_values => Err("切り取りの後は使えません"),
        Command::Paste(PasteKind::Formats) if !ctx.paste_formats => {
            Err("PPEW の中でコピーした後だけ使えます")
        }
        Command::SortAddKey if !ctx.sort_can_add => Err("キーはこれ以上足せません"),
        Command::SortRun if !ctx.sort_keys => Err("並べ替えのキーがありません"),
        Command::FindNext
        | Command::FindPrev
        | Command::ReplaceOne
        | Command::ReplaceAll
        | Command::FindOpt(_)
        | Command::CloseFind
            if !ctx.find_open =>
        {
            Err("先に検索の欄を開いてください")
        }
        Command::FindNext | Command::FindPrev | Command::ReplaceOne | Command::ReplaceAll
            if !ctx.find_query =>
        {
            Err("検索する文字を入れてください")
        }
        Command::ReplaceOne | Command::ReplaceAll if !ctx.can_replace => {
            Err("置換は数式が対象です（値を対象を切ると使えます）")
        }
        Command::FilterApply | Command::FilterClear | Command::FilterClose if !ctx.filter_open => {
            Err("列の▼を押してフィルターの欄を開いてください")
        }
        Command::Freeze if !ctx.can_freeze => Err("選んだセルの位置では固定できません"),
        Command::Unfreeze if !ctx.can_unfreeze => Err("枠を固定していません"),
        Command::DeleteSheet if !ctx.can_delete_sheet => Err("最後のシートは削除できません"),
        Command::MoveSheet(false) if !ctx.can_move_left => Err("いちばん左のシートです"),
        Command::MoveSheet(true) if !ctx.can_move_right => Err("いちばん右のシートです"),
        Command::ChartDelete if !ctx.chart => Err(NO_CHART),
        Command::ChartKind(_)
        | Command::ChartLegend
        | Command::ChartGridlines
        | Command::Field(Field::Chart(_))
            if !ctx.chart_editable =>
        {
            Err(NO_CHART)
        }
        Command::RefreshPivot | Command::PivotGrandTotals if !ctx.on_pivot => {
            Err(crate::pivot_ui::NOT_ON_PIVOT)
        }
        Command::Undo if !ctx.can_undo => Err("元に戻す操作がありません"),
        Command::Redo if !ctx.can_redo => Err("やり直す操作がありません"),
        Command::Reload | Command::Overwrite if !ctx.can_reload => {
            Err("ファイルは外で変わっていません")
        }
        Command::Overwrite if !ctx.can_overwrite => {
            Err("このファイルには上書きしません。別名で保存してください")
        }
        Command::CloseNotice if !ctx.notice => Err("通知はありません"),
        _ => Ok(()),
    }
}

/// コマンド検索を開いている間の状態（検索語の入力・候補・一覧）。
#[derive(Clone, Debug, PartialEq)]
pub struct OpenPalette {
    pub input: LineInput,
    pub palette: Palette,
    pub entries: Vec<Entry>,
    /// 開いたときの最近のファイル（ファイル名を打つと候補になる）。
    pub recent: Vec<std::path::PathBuf>,
}

impl OpenPalette {
    pub fn new() -> Self {
        let entries = entries();
        let mut palette = Palette::default();
        palette.update(&entries, "");
        Self {
            input: LineInput::new(""),
            palette,
            entries,
            recent: Vec::new(),
        }
    }

    pub fn chosen(&self) -> Option<Command> {
        let i = self.palette.chosen()?;
        self.entries.get(i).map(|e| e.command)
    }
}

/// 開いているときのキーの結果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PaletteKey {
    /// 受け取った（入力・選ぶ行が変わった・表へ渡さない）。
    Handled,
    /// 閉じた（Esc・該当なしの Enter）。
    Closed,
    /// 閉じて実行する（Enter）。
    Run(Command),
}

impl Book {
    /// ⌘K: 開く（開いていれば閉じる）。開くときは右パネルの欄を当てて閉じる（セルの編集はそのまま）。
    pub fn toggle_palette(&mut self) {
        if self.palette.take().is_some() {
            return;
        }
        self.leave_field();
        self.palette = Some(OpenPalette::new());
    }

    /// 開いているときのキー。`None` は扱わない（文字は入力の経路へ、変換中は IME へ）。
    pub fn palette_key(&mut self, key: &str, shift: bool) -> Option<PaletteKey> {
        let p = self.palette.as_mut()?;
        if p.input.is_composing() {
            return None;
        }
        match key {
            "escape" => {
                self.palette = None;
                return Some(PaletteKey::Closed);
            }
            "enter" => {
                let c = p.chosen();
                self.palette = None;
                return Some(c.map_or(PaletteKey::Closed, PaletteKey::Run));
            }
            "up" | "down" => p.palette.step(key == "down"),
            "backspace" | "delete" => {
                if key == "backspace" {
                    p.input.backspace();
                } else {
                    p.input.delete();
                }
                self.palette_refresh();
            }
            k @ ("left" | "right" | "home" | "end") => p.input.move_key(k, shift),
            // 焦点を移さない（閉じるまで検索の欄にいる）。
            "tab" | "f6" => {}
            _ => return None,
        }
        Some(PaletteKey::Handled)
    }
}

/// 本文の当たりを候補に出す件数。
const MAX_HITS: usize = 5;

impl Book {
    /// 検索語が変わった: 打った文字から作る候補を足して、候補を引き直す（UX-04）。
    pub fn palette_refresh(&mut self) {
        let Some(p) = &self.palette else {
            return;
        };
        let q = p.input.text().to_string();
        let recent = quick::recent_entries(&q, &p.recent, Command::Quick);
        let mut top: Vec<Entry> = quick::calc_entry(&q, Command::Quick).into_iter().collect();
        let src = self.src();
        if let Some((r, c)) = quick::cell(&q)
            && r < src.rows()
            && c < src.cols()
        {
            let at = Quick::Cell(self.active, r, c);
            let name = format!("{}{} へ移動", col_name(c), r + 1);
            top.push(quick::entry(Command::Quick(at), name));
        }
        if let Some(s) = quick::size(&q).filter(|s| s % 100 == 0) {
            let name = format!("文字の大きさを {} にする", s / 100);
            top.push(quick::entry(Command::Quick(Quick::Size(s)), name));
        }
        if let Some((color, rgb)) = quick::color(&q) {
            let name = format!("文字の色を{color}にする");
            top.push(quick::entry(Command::Quick(Quick::Color(rgb)), name));
        }
        // 動かない候補は出さない。
        let ctx = Ctx::of(self);
        top.retain(|e| available(e.command, &ctx).is_ok());
        let mut bottom = self.quick_hits(&q);
        bottom.extend(recent);
        if let Some(p) = &mut self.palette {
            p.palette.update_quick(&mut p.entries, top, bottom, &q);
        }
    }

    /// 打った言葉を含むセル（表示の文字。非表示のシートは除く）。
    fn quick_hits(&mut self, q: &str) -> Vec<Entry> {
        let q = q.trim();
        let active = self.active;
        let Some(doc) = self.doc.as_mut().filter(|_| !q.is_empty()) else {
            return Vec::new();
        };
        let opts = ppew_sml::FindOptions {
            look_in: ppew_sml::LookIn::Values,
            whole_book: true,
            ..Default::default()
        };
        // 長すぎる語などの断りは、候補を出さないだけでよい。
        let Ok(Ok(found)) = doc.read(|wb, _| wb.find_all(q, &opts, active as u32)) else {
            return Vec::new();
        };
        found
            .cells
            .into_iter()
            .filter_map(|(s, r, c)| {
                let s = s as usize;
                let (r, c) = (usize::try_from(r - 1).ok()?, usize::try_from(c - 1).ok()?);
                let (sheet, src) = self.sheets.get(s)?;
                if self.hidden.get(s) == Some(&true) || r >= src.rows() || c >= src.cols() {
                    return None;
                }
                let place = format!("{}{}", col_name(c), r + 1);
                let place = if s == self.active {
                    place
                } else {
                    format!("{sheet}!{place}")
                };
                let name = format!("本文 {place}: {}", quick::excerpt(&src.value(r, c)));
                Some(quick::entry(Command::Quick(Quick::Cell(s, r, c)), name))
            })
            .take(MAX_HITS)
            .collect()
    }

    /// 選んでいる候補が行き先なら、そこを見せる。そうでなければ（閉じた後も）元の表示に戻す。
    /// 変えるのは表示の位置だけで、セルの編集中は何もしない。
    pub fn palette_preview(&mut self, view: (f32, f32)) {
        let target = self
            .palette
            .as_ref()
            .filter(|_| self.edit.is_none())
            .and_then(OpenPalette::chosen);
        let Some(Command::Quick(Quick::Cell(s, r, c))) = target else {
            if let Some((active, state, sel)) = self.preview.take() {
                self.active = active;
                self.state = state;
                self.sel = sel;
                self.refresh_active();
            }
            return;
        };
        let (active, state, _) = *self
            .preview
            .get_or_insert((self.active, self.state, self.sel));
        if s >= self.sheets.len() {
            return;
        }
        self.active = s;
        self.state = if s == active { state } else { GridState::new() };
        self.sel = Default::default();
        self.refresh_active();
        let fz = self.panes();
        let src = &*self.sheets[self.active].1;
        self.state.select(r, c, src, view, fz);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_palette_quick_preview_leaves_no_trace() {
        let mut b = demo();
        b.toggle_palette();
        let (state, edits) = (b.state, b.edits);
        b.type_text(None, "C5");
        b.palette_preview((800.0, 600.0));
        assert_eq!(b.state.sel, (4, 2));
        assert_eq!(b.palette_key("escape", false), Some(PaletteKey::Closed));
        b.palette_preview((800.0, 600.0));
        assert_eq!((b.state, b.edits), (state, edits));
        // 閲覧できるだけの本では、大きさ・色の候補を出さない。
        b.toggle_palette();
        b.type_text(None, "文字 48");
        assert!(b.palette.as_ref().is_some_and(|p| p.chosen().is_none()));
    }
    use crate::grid::{CellSource, DemoSource};
    use crate::sheet_view::{CellKey, cell_key, load};
    use ppew_ui::command_palette::search;
    use std::path::Path;

    fn book(name: &str) -> Book {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (grids, w, f, prints, doc) =
            load(&dir.join("../../tests/fixtures").join(name)).unwrap_or_else(|e| panic!("{e}"));
        let sheets = grids
            .into_iter()
            .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
            .collect();
        Book::from_parts(sheets, &w, f, prints, Some(doc)).unwrap_or_else(|| panic!("開けるはず"))
    }

    fn demo() -> Book {
        Book::new(vec![(
            "Sheet1".into(),
            Box::new(DemoSource::new(20, 5)) as Box<dyn CellSource>,
        )])
    }

    fn top3(e: &[Entry], q: &str) -> Vec<Command> {
        search(e, q)
            .into_iter()
            .take(3)
            .filter_map(|i| e.get(i).map(|x| x.command))
            .collect()
    }

    #[test]
    fn command_palette_names_are_unique_and_found_in_top3() {
        let e = entries();
        let mut names: Vec<&str> = e.iter().map(|x| x.name.as_str()).collect();
        names.sort_unstable();
        let n = names.len();
        names.dedup();
        assert_eq!(names.len(), n, "同じ名前が2つある");
        for x in &e {
            assert!(!x.name.ends_with(": "), "色の名前が無い: {}", x.name);
            assert!(
                top3(&e, &x.name).contains(&x.command),
                "「{}」で上位3件に出ない",
                x.name
            );
        }
    }

    #[test]
    fn command_palette_registers_toolbar_and_panel_operations() {
        let e = entries();
        let has = |c: Command| e.iter().any(|x| x.command == c);
        for c in [
            Command::Flag(Flag::Bold),
            Command::Flag(Flag::Wrap),
            Command::NumFmt(NumKind::Percent),
            Command::TextColor(Some(TOOLBAR_TEXT_COLOR)),
            Command::Fill(Some(TOOLBAR_FILL)),
            Command::TextColor(None),
            Command::Fill(None),
            Command::HAlign(HAlign::Center),
            Command::VAlign(VAlign::Top),
            Command::Border(BorderTarget::All),
            Command::Merge,
            Command::Unmerge,
            Command::MergeToggle,
            Command::LineStyle(None),
            Command::Field(Field::FontSize),
            Command::Field(Field::ColWidth),
            Command::AddSheet,
            Command::DuplicateSheet,
            Command::DeleteSheet,
            Command::RenameSheet,
            Command::MoveSheet(false),
            Command::MoveSheet(true),
            Command::Copy,
            Command::Cut,
            Command::Paste(PasteKind::All),
            Command::Paste(PasteKind::Values),
            Command::Paste(PasteKind::Formats),
            Command::FillDown,
            Command::FillRight,
            Command::SortAsc,
            Command::SortDesc,
            Command::SortAddKey,
            Command::SortRun,
            Command::ToggleFilter,
            Command::Find,
            Command::Replace,
            Command::FindNext,
            Command::FindPrev,
            Command::ReplaceOne,
            Command::ReplaceAll,
            Command::CloseFind,
            Command::FilterApply,
            Command::FilterClear,
            Command::FilterClose,
            Command::Freeze,
            Command::Unfreeze,
            Command::Undo,
            Command::Redo,
            Command::Save,
            Command::SaveAs,
            Command::ExportPdf,
            Command::Print,
            Command::Open,
            Command::NewBook,
            Command::TogglePanel,
        ] {
            assert!(has(c), "{c:?} が無い");
        }
        for s in StructCmd::BUTTONS {
            assert!(has(Command::Struct(s)), "{s:?} が無い");
        }
        for o in FindOpt::ALL {
            assert!(has(Command::FindOpt(o)), "{o:?} が無い");
        }
        for (_, label) in LINE_STYLES {
            assert!(e.iter().any(|x| x.name == format!("罫線の種類: {label}")));
        }
        // 色は見本の10色すべて（道具バーの色が先）
        let colors: Vec<_> = e
            .iter()
            .filter_map(|x| match x.command {
                Command::TextColor(Some(c)) => Some(c),
                _ => None,
            })
            .collect();
        assert_eq!(colors.len(), SWATCHES.len());
        assert_eq!(colors.first(), Some(&TOOLBAR_TEXT_COLOR));
        assert!(e.iter().any(|x| x.name == "文字色: 赤"));
        assert!(e.iter().any(|x| x.name == "塗りつぶし: 黄"));
        assert!(e.iter().any(|x| x.name == "罫線の色: 青"));
        // 書式・行と列はボタンと同じ名前
        assert!(e.iter().any(|x| x.name == "太字"));
        assert!(e.iter().any(|x| x.name == StructCmd::InsertRows.name()));
    }

    #[test]
    fn command_palette_finds_by_reading_and_english() {
        let e = entries();
        for (q, c) in [
            ("ふとじ", Command::Flag(Flag::Bold)),
            ("bold", Command::Flag(Flag::Bold)),
            ("太字", Command::Flag(Flag::Bold)),
            ("pdf", Command::ExportPdf),
            ("印刷", Command::Print),
            ("ＰＤＦ", Command::ExportPdf),
            ("こてい", Command::Freeze),
            ("枠", Command::Freeze),
            ("ふぃるたー", Command::ToggleFilter),
            ("フィルター", Command::ToggleFilter),
            ("undo", Command::Undo),
            ("元に戻す", Command::Undo),
            ("値の貼り付け", Command::Paste(PasteKind::Values)),
            ("書式だけ", Command::Paste(PasteKind::Formats)),
            ("けんさく", Command::Find),
            ("置換", Command::Replace),
            ("すべて置換", Command::ReplaceAll),
            ("大文字", Command::FindOpt(FindOpt::MatchCase)),
            ("ふぃるたー 適用", Command::FilterApply),
            ("しょうじゅん", Command::SortAsc),
            ("降順", Command::SortDesc),
            ("行を挿入", Command::Struct(StructCmd::InsertRows)),
            ("列 非表示", Command::Struct(StructCmd::HideCols)),
            ("下へ", Command::FillDown),
            ("copy", Command::Copy),
            ("シートを追加", Command::AddSheet),
            ("名前", Command::RenameSheet),
            ("シートを左へ", Command::MoveSheet(false)),
            ("右へ移動", Command::MoveSheet(true)),
            ("中央揃え", Command::HAlign(HAlign::Center)),
            ("文字色 赤", Command::TextColor(Some(TOOLBAR_TEXT_COLOR))),
            ("パネル", Command::TogglePanel),
        ] {
            assert!(
                top3(&e, q).contains(&c),
                "「{q}」で {c:?} が上位3件に出ない"
            );
        }
    }

    #[test]
    fn command_palette_shortcuts_match_handled_keys() {
        let e = entries();
        let sc_of = |c: Command| e.iter().find(|x| x.command == c).map(|x| x.shortcut);
        // 表のキー（sheet_view::cell_key）で同じ操作になるものだけ表示する。
        for (c, key, shift, k, mac, other) in [
            (
                Command::Copy,
                "c",
                false,
                CellKey::Copy { cut: false },
                "⌘C",
                "Ctrl+C",
            ),
            (
                Command::Cut,
                "x",
                false,
                CellKey::Copy { cut: true },
                "⌘X",
                "Ctrl+X",
            ),
            (
                Command::Paste(PasteKind::All),
                "v",
                false,
                CellKey::Paste,
                "⌘V",
                "Ctrl+V",
            ),
            (
                Command::FillDown,
                "d",
                false,
                CellKey::FillDown,
                "⌘D",
                "Ctrl+D",
            ),
            (
                Command::FillRight,
                "r",
                false,
                CellKey::FillRight,
                "⌘R",
                "Ctrl+R",
            ),
            (Command::Undo, "z", false, CellKey::Undo, "⌘Z", "Ctrl+Z"),
            (Command::Redo, "z", true, CellKey::Redo, "⇧⌘Z", "Ctrl+Y"),
        ] {
            assert_eq!(cell_key(key, shift, true, None, false), Some(k));
            assert_eq!(sc_of(c), Some(if MAC { mac } else { other }));
        }
        assert_eq!(cell_key("y", false, true, None, false), Some(CellKey::Redo));
        assert_eq!(crate::find_replace::open_key("f", true), Some(false));
        assert_eq!(crate::find_replace::open_key("h", true), Some(true));
        assert_eq!(sc_of(Command::Find), Some(sc("⌘F", "Ctrl+F")));
        assert_eq!(sc_of(Command::Replace), Some(sc("⌘H", "Ctrl+H")));
        // 配線の無いキーは書かない
        assert_eq!(sc_of(Command::Flag(Flag::Bold)), Some(""));
        assert_eq!(sc_of(Command::ExportPdf), Some(""));
        assert!(crate::reader_mode::is_toggle_key("r", true, true));
        assert_eq!(
            sc_of(Command::ToggleReader),
            Some(sc("⇧⌘R", "Ctrl+Shift+R"))
        );
        assert!(crate::autosave::is_save_key("s", true, false));
        assert_eq!(sc_of(Command::Save), Some(sc("⌘S", "Ctrl+S")));
        assert_eq!(crate::ui_layout::new_key(MAC), sc("cmd-n", "ctrl-n"));
        assert_eq!(sc_of(Command::NewBook), Some(sc("⌘N", "Ctrl+N")));
        for (key, c) in [
            ("=", Command::Zoom(true)),
            ("-", Command::Zoom(false)),
            ("0", Command::ZoomReset),
        ] {
            assert_eq!(zoom_key(key, true), Some(c));
            assert_eq!(zoom_key(key, false), None);
            assert_ne!(sc_of(c), Some(""));
        }
        assert_eq!(sc_of(Command::Print), Some(sc("⌘P", "Ctrl+P")));
        assert_eq!(e.iter().filter(|x| !x.shortcut.is_empty()).count(), 16);
    }

    #[test]
    fn command_palette_format_cmd_and_panel() {
        assert_eq!(
            Command::Flag(Flag::Bold).format_cmd(),
            Some(FormatCmd::Toggle(Flag::Bold))
        );
        assert_eq!(
            Command::Border(BorderTarget::Top).format_cmd(),
            Some(FormatCmd::Border(BorderTarget::Top))
        );
        assert_eq!(
            Command::MergeToggle.format_cmd(),
            Some(FormatCmd::MergeToggle)
        );
        assert_eq!(Command::Copy.format_cmd(), None);
        assert_eq!(Command::LineColor(0).format_cmd(), None);
        for c in [
            Command::Field(Field::FontName),
            Command::FindOpt(FindOpt::MatchCase),
            Command::Find,
            Command::Replace,
            Command::SortAddKey,
            Command::AddPivot,
            Command::OpenRules(false),
            Command::OpenRules(true),
        ] {
            assert!(c.shows_panel(), "{c:?}");
        }
        let names: Vec<(Command, String)> =
            entries().into_iter().map(|e| (e.command, e.name)).collect();
        assert!(names.contains(&(Command::OpenRules(false), "条件付き書式".into())));
        assert!(names.contains(&(Command::OpenRules(true), "入力規則".into())));
        for c in [
            Command::Flag(Flag::Bold),
            Command::Copy,
            Command::FindNext,
            Command::Freeze,
            Command::SortRun,
            Command::TogglePanel,
            Command::LineStyle(None),
        ] {
            assert!(!c.shows_panel(), "{c:?}");
        }
    }

    #[test]
    fn command_palette_demo_book_allows_only_viewing() {
        let b = demo();
        let ctx = Ctx::of(&b);
        assert!(!ctx.editable);
        for x in entries() {
            let r = available(x.command, &ctx);
            match x.command {
                Command::ExportPdf
                | Command::About
                | Command::Mirror
                | Command::Print
                | Command::Open
                | Command::NewBook
                | Command::ToggleReader
                | Command::TogglePanel
                | Command::Zoom(_)
                | Command::ZoomReset => {
                    assert_eq!(r, Ok(()), "{}", x.name)
                }
                Command::Freeze => assert_eq!(r.is_ok(), b.can_freeze()),
                Command::Unfreeze => assert_eq!(r, Err("枠を固定していません")),
                Command::Reload => assert_eq!(r, Err("ファイルは外で変わっていません")),
                Command::CloseNotice => assert_eq!(r, Err("通知はありません")),
                _ => assert_eq!(r, Err(NOT_EDITABLE), "{}", x.name),
            }
        }
        assert_eq!(available(Command::TogglePanel, &Ctx::of(&b)), Ok(()));
    }

    #[test]
    fn command_palette_available_follows_buttons() {
        let mut b = book("style_basic.xlsx");
        let ctx = Ctx::of(&b);
        assert!(ctx.editable && !ctx.editing);
        let ok = |c, ctx: &Ctx| available(c, ctx);
        // 1セル: 結合はできない、太字はできる
        assert_eq!(ok(Command::Flag(Flag::Bold), &ctx), Ok(()));
        assert_eq!(
            ok(Command::Merge, &ctx),
            Err("2つ以上のセルを選んでから使ってください")
        );
        assert_eq!(
            ok(Command::Unmerge, &ctx),
            Err("結合したセルを選んでから使ってください")
        );
        // 行・列は見出しで選んだときだけ（StructCmd::enabled と同じ）
        for s in StructCmd::BUTTONS {
            assert_eq!(ok(Command::Struct(s), &ctx).is_ok(), s.enabled(None));
        }
        assert_eq!(ok(Command::Field(Field::ColWidth), &ctx), Ok(()));
        assert_eq!(ok(Command::Field(Field::FontName), &ctx), Ok(()));
        assert_eq!(ok(Command::Copy, &ctx), Ok(()));
        assert_eq!(ok(Command::FillDown, &ctx), Ok(()));
        assert_eq!(ok(Command::Undo, &ctx), Err("元に戻す操作がありません"));
        assert_eq!(ok(Command::Redo, &ctx), Err("やり直す操作がありません"));
        assert_eq!(ok(Command::Paste(PasteKind::All), &ctx), Ok(()));
        assert_eq!(
            ok(Command::Paste(PasteKind::Formats), &ctx),
            Err("PPEW の中でコピーした後だけ使えます")
        );
        assert_eq!(
            ok(Command::SortRun, &ctx),
            Err("並べ替えのキーがありません")
        );
        assert_eq!(ok(Command::SortAddKey, &ctx), Ok(()));
        assert_eq!(
            ok(Command::FindNext, &ctx),
            Err("先に検索の欄を開いてください")
        );
        assert_eq!(ok(Command::Unfreeze, &ctx), Err("枠を固定していません"));
        assert_eq!(ok(Command::DeleteSheet, &ctx).is_ok(), b.can_delete_sheet());

        // 2セルを選ぶと結合できる
        b.sel.collapse();
        b.state.sel = (0, 0);
        b.sel.extend_from((0, 1));
        let ctx = Ctx::of(&b);
        assert_eq!(ok(Command::Merge, &ctx), Ok(()));
        assert_eq!(ok(Command::MergeToggle, &ctx), Ok(()));

        // 編集中はコピー・元に戻す・下へコピーが使えない（書式は確定してから当てるので使える）
        b.sel.collapse();
        b.type_text(None, "1");
        assert!(b.edit.is_some());
        let ctx = Ctx::of(&b);
        assert!(ctx.editing);
        for c in [
            Command::Copy,
            Command::Cut,
            Command::FillDown,
            Command::FillRight,
            Command::Undo,
            Command::Redo,
        ] {
            assert_eq!(ok(c, &ctx), Err(WHILE_EDITING), "{c:?}");
        }
        assert_eq!(ok(Command::Flag(Flag::Bold), &ctx), Ok(()));

        // 確定すると元に戻せる・コピーすると書式だけも貼れる
        assert!(b.commit_edit());
        assert!(b.copy(false).is_some());
        let ctx = Ctx::of(&b);
        assert_eq!(ok(Command::Undo, &ctx), Ok(()));
        assert_eq!(ok(Command::Paste(PasteKind::Formats), &ctx), Ok(()));
        assert_eq!(ok(Command::Paste(PasteKind::Values), &ctx), Ok(()));
        // 切り取りの後は値だけを貼れない
        assert!(b.copy(true).is_some());
        let ctx = Ctx::of(&b);
        assert_eq!(
            ok(Command::Paste(PasteKind::Values), &ctx),
            Err("切り取りの後は使えません")
        );

        // 検索の欄を開いて文字があれば次へ・前へ
        assert!(b.open_find(false));
        let ctx = Ctx::of(&b);
        assert_eq!(
            ok(Command::FindNext, &ctx),
            Err("検索する文字を入れてください")
        );
        assert_eq!(ok(Command::CloseFind, &ctx), Ok(()));
        assert_eq!(ok(Command::FindOpt(FindOpt::Values), &ctx), Ok(()));
        b.type_text(None, "a");
        let ctx = Ctx::of(&b);
        assert_eq!(ok(Command::FindPrev, &ctx), Ok(()));
        assert_eq!(ok(Command::ReplaceAll, &ctx), Ok(()));
        // 値を対象にすると置換できない（右パネルのボタンと同じ）
        b.toggle_find_opt(FindOpt::Values);
        let ctx = Ctx::of(&b);
        assert_eq!(ctx.can_replace, b.find.can_replace());
        assert_eq!(ok(Command::ReplaceOne, &ctx).is_ok(), b.find.can_replace());
        assert_eq!(ok(Command::FindNext, &ctx), Ok(()));
        // フィルターの欄は▼で開いたときだけ
        assert_eq!(
            ok(Command::FilterApply, &ctx),
            Err("列の▼を押してフィルターの欄を開いてください")
        );
    }

    #[test]
    fn command_palette_whole_selection_limits() {
        let mut b = book("style_basic.xlsx");
        b.sel.whole = Some(Whole::Rows);
        let ctx = Ctx::of(&b);
        assert_eq!(ok_s(&ctx, StructCmd::InsertRows), Ok(()));
        assert_eq!(
            ok_s(&ctx, StructCmd::InsertCols),
            Err("列・行の見出しを押して選ぶと使えます")
        );
        assert_eq!(
            available(Command::Field(Field::ColWidth), &ctx),
            Err("行全体・全体の選択では使えません")
        );
        assert_eq!(available(Command::Field(Field::RowHeight), &ctx), Ok(()));
        assert_eq!(
            available(Command::FillDown, &ctx),
            Err("列全体・行全体の選択では使えません")
        );
        b.sel.whole = Some(Whole::Cols);
        let ctx = Ctx::of(&b);
        assert_eq!(
            available(Command::Field(Field::RowHeight), &ctx),
            Err("列全体・全体の選択では使えません")
        );
    }

    fn ok_s(ctx: &Ctx, s: StructCmd) -> Result<(), &'static str> {
        available(Command::Struct(s), ctx)
    }

    #[test]
    fn command_palette_keys_type_choose_and_close() {
        let mut b = demo();
        assert_eq!(
            b.palette_key("escape", false),
            None,
            "閉じているときは扱わない"
        );
        b.toggle_palette();
        let all = entries().len();
        assert_eq!(
            b.palette.as_ref().map(|p| p.palette.results.len()),
            Some(all)
        );
        // 打った文字はセルでなく検索の欄へ
        b.type_text(None, "ぴーでぃーえふ");
        assert!(b.edit.is_none());
        assert_eq!(b.active_input().map(|i| i.text()), Some("ぴーでぃーえふ"));
        assert_eq!(
            b.palette.as_ref().and_then(OpenPalette::chosen),
            Some(Command::ExportPdf)
        );
        // 文字は入力の経路へ・Tab は焦点を移さない
        assert_eq!(b.palette_key("a", false), None);
        assert_eq!(b.palette_key("tab", false), Some(PaletteKey::Handled));
        // ↓↑ で選ぶ行が動く
        let sel = |b: &Book| b.palette.as_ref().map(|p| p.palette.selected);
        b.type_text(None, "");
        assert_eq!(b.palette_key("backspace", false), Some(PaletteKey::Handled));
        assert_eq!(b.active_input().map(|i| i.text()), Some("ぴーでぃーえ"));
        for _ in 0..6 {
            b.palette_key("backspace", false);
        }
        assert_eq!(
            b.palette.as_ref().map(|p| p.palette.results.len()),
            Some(all)
        );
        assert_eq!(b.palette_key("down", false), Some(PaletteKey::Handled));
        assert_eq!(sel(&b), Some(1));
        assert_eq!(b.palette_key("up", false), Some(PaletteKey::Handled));
        assert_eq!(sel(&b), Some(0));
        // Enter で閉じて実行
        b.type_text(None, "pdf");
        assert_eq!(
            b.palette_key("enter", false),
            Some(PaletteKey::Run(Command::ExportPdf))
        );
        assert!(b.palette.is_none());
        // 該当なしの Enter は閉じるだけ
        b.toggle_palette();
        b.type_text(None, "ぬぬぬ");
        assert_eq!(b.palette_key("enter", false), Some(PaletteKey::Closed));
        assert!(b.palette.is_none());
        // Esc で閉じる、⌘K でも閉じる
        b.toggle_palette();
        assert_eq!(b.palette_key("escape", false), Some(PaletteKey::Closed));
        assert!(b.palette.is_none());
        b.toggle_palette();
        b.toggle_palette();
        assert!(b.palette.is_none());
    }

    #[test]
    fn command_palette_input_priority() {
        let mut b = book("style_basic.xlsx");
        // セルの編集中に開いても、文字は検索の欄へ。閉じるとセルの編集に戻る（編集は消えない）。
        b.type_text(None, "1");
        b.toggle_palette();
        assert!(b.edit.is_some());
        b.active_input_mut().expect("入力").replace(None, "x");
        assert_eq!(b.palette.as_ref().map(|p| p.input.text()), Some("x"));
        b.toggle_palette();
        assert_eq!(
            b.active_input_mut().map(|i| i.text().to_string()),
            Some("1".into())
        );
        assert_eq!(b.active_input().map(|i| i.text()), Some("1"));
        // 右パネルの欄はセルより先
        assert!(b.commit_edit());
        b.open_field(Field::FontName);
        b.active_input_mut().expect("入力").replace(None, "z");
        assert!(
            b.field
                .as_ref()
                .is_some_and(|f| f.input.text().ends_with('z'))
        );
    }

    #[test]
    fn command_palette_ime_and_open_field() {
        let mut b = book("style_basic.xlsx");
        // 右パネルの欄が開いていれば、開くときに当てて閉じる
        b.open_field(Field::FontName);
        assert!(b.field.is_some());
        b.toggle_palette();
        assert!(b.field.is_none());
        // 変換中のキーは IME へ
        b.mark_text(None, "ふ");
        assert_eq!(b.palette_key("enter", false), None);
        assert_eq!(b.palette_key("escape", false), None);
        assert!(b.palette.is_some());
        assert!(b.edit.is_none(), "変換中の文字もセルを編集し始めない");
        b.type_text(None, "太字");
        assert_eq!(
            b.palette_key("enter", false),
            Some(PaletteKey::Run(Command::Flag(Flag::Bold)))
        );
        assert!(is_palette_key("k", true, false));
    }
}

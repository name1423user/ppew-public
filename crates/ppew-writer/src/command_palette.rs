//! コマンド検索（⌘K / Ctrl+K、WR-M3-9b、SPEC:131）の決まり: 機能の一覧・使えるかどうか・開いている間のキー。
//! あいまい検索・候補の並べ方・一覧の描画は `ppew_ui::command_palette`（D-041）。GPUI なしでテストできる。
//! 道具バーと右の欄の操作はここに同じ名前で登録する。実行は main.rs の `run_command`。

use std::path::PathBuf;

use ppew_ui::line_input::LineInput;
use ppew_ui::quick::{self, Quick};

use ppew_wml::model::Align;

use crate::run_style_ui::{COLORS, FONTS};
use crate::styles_ui;
use crate::text_input::{ALIGN_ITEMS, EFFECT_ITEMS, IN_CELL, PARA_ITEMS, Para};

pub use ppew_ui::command_palette::{Palette, is_palette_key};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    /// 版・主なキー操作・ライセンス表記の場所。
    About,
    /// 控えの2か所目を選ぶ（D-210）。
    Mirror,
    New,
    Open,
    Save,
    SaveAs,
    ExportPdf,
    /// PDF にして閲覧ソフトで開く（⌘P）。
    Print,
    ExportPng,
    /// 前の版をのぞく（UX-01）。
    Versions,
    /// Sheets でコピーしたセルの数字を、つないで貼り付ける（UX-03）。
    PasteLinked,
    /// 資料を横に置く・閉じる（UX-12）。
    SourcePane,
    /// つながった数字を元の表と比べる（UX-03）。
    CheckLinks,
    /// 出す前の点検（UX-02）。
    Preflight,
    /// 写しの書き出し（`EXPORT_ITEMS` の番号）。
    Export(usize),
    /// 箇条書き・番号（`LIST_ITEMS` の番号）。
    List(usize),
    Undo,
    Redo,
    Bold,
    Italic,
    /// 文字の飾り（`EFFECT_ITEMS` の番号）。
    Effect(usize),
    /// 段落の揃え（`ALIGN_ITEMS` の番号）。
    Align(usize),
    Copy,
    Cut,
    Paste,
    PasteText,
    SelectAll,
    ToggleOutline,
    ToggleRight,
    /// 段落の書式（`PARA_ITEMS` の番号）。
    Para(usize),
    ReaderMode,
    ReaderSpread,
    ReaderZoomIn,
    ReaderZoomOut,
    ReaderFind,
    /// 文書内の検索（⌘F）・置換（⌘H）。
    Find,
    Replace,
    /// 検索の条件の切り替え（`FIND_OPT_ITEMS` の番号）。
    FindOpt(usize),
    InsertTable,
    InsertImage,
    /// 右パネルのページ設定を開く。
    PageSetup,
    /// ヘッダー・フッターの文字を入れる。
    EditHeader,
    EditFooter,
    /// 表の操作（`table_ui::ITEMS` の番号）。
    Table(usize),
    /// 画像の操作（`image_ui::ITEMS` の番号）。
    Image(usize),
    /// キャレットの段落の画像を消す。
    DeleteImage,
    /// キャレットか選んだ所のリンクを解除する。
    Unlink,
    /// ページ設定の操作（`sections_ui::ITEMS` の番号）。
    Page(usize),
    /// 選んだ範囲にコメントを付ける。
    AddComment,
    /// 余白の吹き出し（変更履歴・コメント・脚注）を出す／隠す。
    ToggleMargin,
    NextMark,
    PrevMark,
    /// 解決済みのコメントを出す／隠す。
    ToggleResolved,
    /// 変更履歴の表示: すべて表示 → 変更後のみ → 変更前。
    CycleRevisionView,
    InsertToc,
    UpdateToc,
    /// 見出しらしい行を調べて右の欄に並べる（UX-11）。
    TidyHeadings,
    /// 入力欄の一覧を右の欄に出す。
    FillFields,
    FigureCaption,
    TableCaption,
    UpdateCaptions,
    InsertFootnote,
    InsertEndnote,
    /// 変更履歴の記録のオン／オフ。
    ToggleTracking,
    /// 変更履歴の作成者名を入れる。
    SetAuthor,
    AcceptAllRevisions,
    RejectAllRevisions,
    /// ページ番号・総ページ数の挿入（`sections_ui::FIELD_ITEMS` の番号）。
    Field(usize),
    /// スタイル定義の変更（`styles_ui::DEF_ITEMS` の番号）。
    StyleDef(usize),
    /// 数値の欄を開く（`VALUE_ITEMS` の番号）。
    Value(usize),
    /// 画像の大きさを数値で入れるとき、縦横の比を保つかの切り替え。
    KeepRatio,
    /// 書体（0 は既定に戻す、1 から `run_style_ui::FONTS`）。
    Font(usize),
    /// 文字の色（0 は既定に戻す、1 から `run_style_ui::COLORS`）。
    Color(usize),
    /// 段落のスタイル（`styles_ui::choices` の番号）。
    Style(usize),
    /// 編集中の1ページ／見開き。
    Spread,
    /// 打った文字から作った候補（UX-04）。
    Quick(Quick),
}

/// 数値で入れる欄（名前・言い換え）。番号は `edit_ui` の `value_field` と同じ並び。
pub const VALUE_ITEMS: [&str; 9] = [
    "行間を数値で指定",
    "段落の前の間隔を数値で指定",
    "段落の後の間隔を数値で指定",
    "1行目の字下げを数値で指定",
    "紙の大きさを数値で指定",
    "上下の余白を数値で指定",
    "左右の余白を数値で指定",
    "画像の幅を数値で指定",
    "画像の高さを数値で指定",
];

/// 検索の条件（`FindBar::toggles` の順）。
pub const FIND_OPT_ITEMS: [&str; 6] = [
    "検索: 大/小を区別を切り替え",
    "検索: 単語のみを切り替え",
    "検索: 太字のみを切り替え",
    "検索: 斜体のみを切り替え",
    "検索: 下線のみを切り替え",
    "検索: スタイルの条件を切り替え",
];

/// PDF 以外の書き出し（名前・拡張子）。
pub const EXPORT_ITEMS: [(&str, &str); 5] = [
    ("Word（.docx）に書き出す", "docx"),
    ("Markdown（.md）に書き出す", "md"),
    ("文字だけ（.txt）に書き出す", "txt"),
    ("リッチテキスト（.rtf）に書き出す", "rtf"),
    ("Web ページ（.html）に書き出す", "html"),
];

/// 箇条書きと番号の操作。
pub const LIST_ITEMS: [&str; 5] = [
    "箇条書き",
    "番号付き",
    "箇条書き・番号を解除",
    "一覧の段を下げる",
    "一覧の段を上げる",
];

pub static ABOUT: ppew_ui::about::About = ppew_ui::about::About {
    name: "PPEW Writer",
    accent: ppew_ui::theme::WRITER,
    keys: &[
        ("機能を検索", "⌘K", "Ctrl+K"),
        ("新しい文書", "⌘N", "Ctrl+N"),
        ("開く", "⌘O", "Ctrl+O"),
        ("保存", "⌘S", "Ctrl+S"),
        ("印刷", "⌘P", "Ctrl+P"),
        ("元に戻す", "⌘Z", "Ctrl+Z"),
        ("やり直す", "⌘⇧Z", "Ctrl+Shift+Z"),
        ("検索", "⌘F", "Ctrl+F"),
        ("置換", "⌘H", "Ctrl+H"),
        ("閲覧モード", "⌘⇧R", "Ctrl+Shift+R"),
    ],
};

pub type Entry = ppew_ui::command_palette::Entry<Command>;

/// Mac と Windows でショートカットの表示を変える。
const fn sc(mac: &'static str, win: &'static str) -> &'static str {
    if cfg!(target_os = "macos") { mac } else { win }
}

fn e(command: Command, name: &str, keywords: &'static str, shortcut: &'static str) -> Entry {
    Entry {
        command,
        name: name.to_string(),
        keywords,
        shortcut,
    }
}

/// 道具バーと右パネルの全機能（登録順が同点のときの並び）。
pub fn entries() -> Vec<Entry> {
    use Command as C;
    let mut v = vec![
        e(
            C::About,
            "このアプリについて",
            "版 バージョン ライセンス ショートカット キー about version",
            "",
        ),
        e(
            C::Mirror,
            ppew_ui::mirror::LABEL,
            "控え バックアップ 外付け iCloud 保存先 backup",
            "",
        ),
        e(C::New, "新しい文書", "new 新規", sc("⌘N", "Ctrl+N")),
        e(C::Open, "開く", "open ファイル", sc("⌘O", "Ctrl+O")),
        e(C::Save, "保存", "save", sc("⌘S", "Ctrl+S")),
        e(
            C::SaveAs,
            "名前を付けて保存",
            "save as 別名",
            sc("⌘⇧S", "Ctrl+Shift+S"),
        ),
        e(C::ExportPdf, "PDF に書き出す", "pdf export 書き出し", ""),
        e(C::Print, "印刷", "いんさつ print", sc("⌘P", "Ctrl+P")),
        e(
            C::ExportPng,
            "PNG 画像に書き出す（ページごと）",
            "png image export 書き出し 画像",
            "",
        ),
        e(
            C::Versions,
            "前の版をのぞく",
            "versions history 控え 履歴 比較 戻す",
            "",
        ),
        e(
            C::PasteLinked,
            "表の数字をつないで貼り付ける",
            "つないで はりつけ 貼り付け 数字 表 sheets セル リンク paste link",
            "",
        ),
        e(
            C::Preflight,
            "出す前の点検",
            "だすまえ てんけん 提出 送る 空欄 計算 表記 コメント 変更履歴 作成者 書体 check preflight",
            "",
        ),
        e(
            C::CheckLinks,
            "つながった数字を確かめる",
            "つながった 数字 古い 更新 比べる 表 sheets link update",
            "",
        ),
        e(C::Undo, "元に戻す", "undo", sc("⌘Z", "Ctrl+Z")),
        e(C::Redo, "やり直す", "redo", sc("⌘⇧Z", "Ctrl+Shift+Z")),
        e(C::Bold, "太字", "bold ボールド", sc("⌘B", "Ctrl+B")),
        e(C::Italic, "斜体", "italic イタリック", sc("⌘I", "Ctrl+I")),
        e(C::Copy, "コピー", "copy", sc("⌘C", "Ctrl+C")),
        e(C::Cut, "切り取り", "cut", sc("⌘X", "Ctrl+X")),
        e(C::Paste, "貼り付け", "paste", sc("⌘V", "Ctrl+V")),
        e(
            C::PasteText,
            "文字だけ貼り付け",
            "paste plain text 書式なし",
            sc("⌘⇧V", "Ctrl+Shift+V"),
        ),
        e(C::SelectAll, "すべて選択", "select all", sc("⌘A", "Ctrl+A")),
        e(
            C::ToggleOutline,
            "見出し一覧を開閉",
            "outline 目次 ナビゲーション",
            "",
        ),
        e(
            C::ToggleRight,
            "右の欄を開閉",
            "書式パネル inspector 右パネル",
            "",
        ),
    ];
    v.extend(
        EXPORT_ITEMS
            .iter()
            .enumerate()
            .map(|(i, (n, _))| e(C::Export(i), n, "export 書き出し 写し", "")),
    );
    v.extend(
        LIST_ITEMS
            .iter()
            .enumerate()
            .map(|(i, n)| e(C::List(i), n, "list bullet number 一覧 段下げ 段上げ", "")),
    );
    v.extend(EFFECT_ITEMS.iter().enumerate().map(|(i, (name, _))| {
        let key = if i == 0 { sc("⌘U", "Ctrl+U") } else { "" };
        e(
            C::Effect(i),
            name,
            "underline strike superscript subscript 文字 書式",
            key,
        )
    }));
    v.extend(ALIGN_ITEMS.iter().enumerate().map(|(i, (name, align))| {
        let key = match align {
            Align::Left => sc("⌘L", "Ctrl+L"),
            Align::Center => sc("⌘E", "Ctrl+E"),
            Align::Right => sc("⌘R", "Ctrl+R"),
            Align::Justify => sc("⌘J", "Ctrl+J"),
            _ => "",
        };
        e(C::Align(i), name, "align 段落 配置 寄せ", key)
    }));
    v.extend(
        PARA_ITEMS
            .iter()
            .enumerate()
            .map(|(i, (name, _))| e(C::Para(i), name, "段落 paragraph 書式", "")),
    );
    v.extend([
        e(
            C::ReaderMode,
            "閲覧モード",
            "reader read-only 読み取り専用 閲覧",
            sc("⌘⇧R", "Ctrl+Shift+R"),
        ),
        e(
            C::ReaderSpread,
            "閲覧: 連続／見開き",
            "reader spread 見開き 連続",
            "",
        ),
        e(C::ReaderZoomIn, "閲覧: 拡大", "reader zoom in ズーム", ""),
        e(C::ReaderZoomOut, "閲覧: 縮小", "reader zoom out ズーム", ""),
        e(
            C::ReaderFind,
            "閲覧: 文書内を検索",
            "reader find 全文検索",
            "",
        ),
        e(C::Find, "検索", "find search 文書内", sc("⌘F", "Ctrl+F")),
        e(C::Replace, "置換", "replace 置き換え", sc("⌘H", "Ctrl+H")),
        e(C::InsertTable, "表を挿入", "table 表 テーブル", ""),
        e(C::InsertImage, "画像を挿入", "image picture 画像 写真", ""),
        e(C::PageSetup, "ページ設定", "page setup セクション", ""),
        e(C::EditHeader, "ヘッダーを編集", "header ヘッダー", ""),
        e(
            C::EditFooter,
            "フッターを編集",
            "footer フッター ページ番号",
            "",
        ),
        e(
            C::AddComment,
            "コメントを追加",
            "comment コメント 注釈 レビュー",
            "",
        ),
        e(
            C::ToggleMargin,
            "余白の印を表示／隠す",
            "balloon 印 吹き出し 変更履歴 コメント 余白",
            "",
        ),
        e(
            C::NextMark,
            "次のコメント・変更・脚注へ",
            "next 次 印 コメント 変更履歴 脚注",
            "",
        ),
        e(
            C::PrevMark,
            "前のコメント・変更・脚注へ",
            "previous 前 印 コメント 変更履歴 脚注",
            "",
        ),
        e(
            C::ToggleResolved,
            "解決済みコメントを表示／隠す",
            "comment resolved 解決",
            "",
        ),
        e(
            C::SourcePane,
            "資料を横に置く・閉じる",
            "しりょう 横 表 xlsx excel 参照 並べる source side",
            "",
        ),
        e(
            C::CycleRevisionView,
            "変更履歴の表示を切り替え",
            "track changes revision 変更履歴 すべて表示 変更後のみ",
            "",
        ),
        e(C::InsertToc, "目次を挿入", "toc table of contents 目次", ""),
        e(C::UpdateToc, "目次を更新", "toc update 目次 ページ番号", ""),
        e(
            C::FillFields,
            "入力欄を記入",
            "form field 記入 欄 コンテンツコントロール 申込書",
            "",
        ),
        e(
            C::TidyHeadings,
            "見出しを整える",
            "heading 見出し 太字 題名 目次 スタイル",
            "",
        ),
        e(
            C::FigureCaption,
            "図の図表番号を挿入",
            "caption 図表番号 キャプション 見出し seq",
            "",
        ),
        e(
            C::TableCaption,
            "表の図表番号を挿入",
            "caption 図表番号 キャプション 見出し seq",
            "",
        ),
        e(
            C::UpdateCaptions,
            "図表番号を振り直す",
            "caption update 図表番号 更新 seq",
            "",
        ),
        e(C::InsertFootnote, "脚注を挿入", "footnote 脚注 注", ""),
        e(C::InsertEndnote, "文末脚注を挿入", "endnote 文末脚注", ""),
        e(
            C::ToggleTracking,
            "変更履歴の記録を切り替え",
            "track changes 変更履歴 記録 校閲",
            "",
        ),
        e(
            C::SetAuthor,
            "変更履歴の作成者名を設定",
            "author 作成者 名前 変更履歴",
            "",
        ),
        e(
            C::AcceptAllRevisions,
            "変更履歴をすべて承諾",
            "accept all 承諾 変更履歴",
            "",
        ),
        e(
            C::RejectAllRevisions,
            "変更履歴をすべて却下",
            "reject all 却下 変更履歴",
            "",
        ),
    ]);
    v.extend(
        FIND_OPT_ITEMS
            .iter()
            .enumerate()
            .map(|(i, n)| e(C::FindOpt(i), n, "find search 条件 書式", "")),
    );
    v.extend(
        crate::table_ui::ITEMS
            .iter()
            .enumerate()
            .map(|(i, (n, _))| e(C::Table(i), n, "table 表 セル 行 列", "")),
    );
    v.extend(
        crate::image_ui::ITEMS
            .iter()
            .enumerate()
            .map(|(i, (n, _))| e(C::Image(i), n, "image 画像 折り返し サイズ", "")),
    );
    v.push(e(
        C::DeleteImage,
        "画像を削除",
        "image delete 画像 消す",
        "",
    ));
    v.push(e(C::Unlink, "リンクを解除", "link unlink リンク 外す", ""));
    v.extend(
        crate::sections_ui::ITEMS
            .iter()
            .enumerate()
            .map(|(i, (n, _))| e(C::Page(i), n, "page 用紙 余白 段組み セクション", "")),
    );
    v.extend(
        crate::sections_ui::FIELD_ITEMS
            .iter()
            .enumerate()
            .map(|(i, (n, ..))| e(C::Field(i), n, "page number NUMPAGES ページ番号", "")),
    );
    v.extend(
        crate::styles_ui::DEF_ITEMS
            .iter()
            .enumerate()
            .map(|(i, (n, _))| e(C::StyleDef(i), n, "style スタイル 更新 見出し", "")),
    );
    v.push(e(
        C::Spread,
        "編集: 1ページ／見開きを切り替え",
        "spread 見開き 並べ方",
        "",
    ));
    let fonts = std::iter::once("書体を既定に戻す".to_string())
        .chain(FONTS.iter().map(|f| format!("書体 {f}")));
    let colors = std::iter::once("文字の色を既定に戻す".to_string())
        .chain(COLORS.iter().map(|c| format!("文字の色 {}", c.0)));
    v.extend(
        fonts
            .enumerate()
            .map(|(i, n)| e(C::Font(i), &n, "font フォント 文字", "")),
    );
    v.extend(
        colors
            .enumerate()
            .map(|(i, n)| e(C::Color(i), &n, "color カラー 色", "")),
    );
    v.push(e(
        C::KeepRatio,
        "画像の縦横の比を保つを切り替え",
        "image 画像 比率 アスペクト",
        "",
    ));
    v.extend(
        VALUE_ITEMS
            .iter()
            .enumerate()
            .map(|(i, n)| e(C::Value(i), n, "数値 大きさ pt mm cm", "")),
    );
    v
}

/// 使えるかどうかを決める状況。
#[derive(Clone, Copy, Debug, Default)]
pub struct Ctx {
    pub has_selection: bool,
    pub reader: bool,
    /// 選んだ所に表がある。
    pub in_table: bool,
    /// キャレットが表のセルの中にある。
    pub in_cell: bool,
    /// 選んだ所に画像がある。
    pub in_image: bool,
    /// 選んだ所に消せる画像がある（読み込んだ画像・表のセルの中も）。
    pub picture: bool,
    /// 画像を押して選んでいる（切り取れる）。
    pub picked: bool,
    /// キャレットか選んだ所にリンクがある。
    pub linked: bool,
}

/// 使えない理由（使えるなら `Ok`）。
pub fn available(c: Command, ctx: &Ctx) -> Result<(), &'static str> {
    use Command as C;
    match c {
        C::Undo
        | C::Redo
        | C::Cut
        | C::Paste
        | C::PasteText
        | C::PasteLinked
        | C::SourcePane
        | C::CheckLinks
        | C::Preflight
        | C::Para(_)
        | C::Align(_)
        | C::Effect(_)
        | C::Bold
        | C::Italic
        | C::List(_)
            if ctx.reader =>
        {
            Err("閲覧モードでは編集できません")
        }
        // 閲覧の検索には条件が無い。
        C::FindOpt(_) if ctx.reader => Err("閲覧モードでは使えません"),
        C::Replace
        | C::InsertTable
        | C::InsertImage
        | C::EditHeader
        | C::EditFooter
        | C::Table(_)
        | C::Image(_)
        | C::DeleteImage
        | C::Unlink
        | C::Page(_)
        | C::AddComment
        | C::InsertToc
        | C::UpdateToc
        | C::TidyHeadings
        | C::FillFields
        | C::FigureCaption
        | C::TableCaption
        | C::UpdateCaptions
        | C::InsertFootnote
        | C::InsertEndnote
        | C::ToggleTracking
        | C::AcceptAllRevisions
        | C::RejectAllRevisions
        | C::Field(_)
        | C::StyleDef(_)
        | C::Value(_)
        | C::Font(_)
        | C::Color(_)
        | C::Style(_)
        | C::Spread
        | C::Quick(Quick::Size(_) | Quick::Color(_))
            if ctx.reader =>
        {
            Err("閲覧モードでは編集できません")
        }
        // 本文の位置に付ける物（`Field` の 0・1 は本文への番号、`Para` の改ページも本文だけ）。
        C::InsertTable
        | C::InsertImage
        | C::InsertToc
        | C::InsertFootnote
        | C::InsertEndnote
        | C::AddComment
        | C::Field(0 | 1)
            if ctx.in_cell =>
        {
            Err(IN_CELL)
        }
        C::Para(i) if ctx.in_cell && matches!(para_of(i), Some(Para::PageBreakBefore(_))) => {
            Err(IN_CELL)
        }
        C::Table(_) if !ctx.in_table => Err("表の中を選んでください"),
        C::Value(7..) if !ctx.in_image => Err("画像のある段落を選んでください"),
        C::Image(_) if !ctx.in_image => Err("画像のある段落を選んでください"),
        C::DeleteImage if !ctx.picture => Err("画像のある段落を選んでください"),
        C::Unlink if !ctx.linked => Err("リンクの上かリンクを含む範囲を選んでください"),
        C::AddComment if !ctx.has_selection => Err("コメントを付ける文字を選んでください"),
        C::Copy if !ctx.has_selection => Err("文字を選んでください"),
        C::Cut if !ctx.has_selection && !ctx.picked => Err("文字を選んでください"),
        C::ReaderSpread | C::ReaderZoomIn | C::ReaderZoomOut | C::ReaderFind if !ctx.reader => {
            Err("閲覧モードで使えます")
        }
        _ => Ok(()),
    }
}

/// 道具バー・右パネルのボタンに対応する段落の書式。
pub fn para_of(i: usize) -> Option<Para> {
    PARA_ITEMS.get(i).map(|(_, p)| *p)
}

/// 打った文字から作る候補（UX-04）。`top` は機能より先、`bottom` は後ろに並べる。
/// `hits` は言葉が当たったページ（0 始まり）。
pub fn quick_entries(
    query: &str,
    ctx: &Ctx,
    pages: usize,
    hits: &[usize],
    recent: &[PathBuf],
) -> (Vec<Entry>, Vec<Entry>) {
    let wrap = Command::Quick;
    let mut top: Vec<Entry> = quick::calc_entry(query, wrap).into_iter().collect();
    if let Some(i) = quick::nth(query, &["ページ目", "ページ", "頁"], pages) {
        let name = format!("{} ページへ移動", i + 1);
        top.push(quick::entry(wrap(Quick::Nth(i)), name));
    }
    if let Some(s) = quick::size(query) {
        // 文書の大きさは 0.5pt 刻みなので、当てる値に丸めて見せる。
        let s = (s + 25) / 50 * 50;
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
            let name = format!("本文の「{word}」: {} ページへ", i + 1);
            quick::entry(wrap(Quick::Nth(i)), name)
        })
        .collect();
    bottom.extend(quick::recent_entries(query, recent, wrap));
    (top, bottom)
}

/// コマンド検索を開いている間の状態。
#[derive(Clone, Debug, PartialEq)]
pub struct OpenPalette {
    pub input: LineInput,
    pub palette: Palette,
    pub entries: Vec<Entry>,
}

impl OpenPalette {
    /// `styles` は開いている文書の段落スタイル（`styles_ui::choices`）。
    pub fn new(styles: &[(String, String)]) -> Self {
        let mut entries = entries();
        entries.extend((0..styles.len()).map(|i| {
            let name = format!("スタイル: {}", styles_ui::label(styles, i));
            e(Command::Style(i), &name, "style 見出し 本文", "")
        }));
        let mut palette = Palette::default();
        palette.update(&entries, "");
        Self {
            input: LineInput::new(""),
            palette,
            entries,
        }
    }

    pub fn refresh(&mut self) {
        self.palette.update(&self.entries, self.input.text());
    }

    /// 打った文字から作った候補を足して引き直す（文書を読むのは呼ぶ側）。
    pub fn refresh_quick(&mut self, top: Vec<Entry>, bottom: Vec<Entry>) {
        let query = self.input.text();
        self.palette
            .update_quick(&mut self.entries, top, bottom, query);
    }

    pub fn chosen(&self) -> Option<Command> {
        let i = self.palette.chosen()?;
        self.entries.get(i).map(|e| e.command)
    }

    /// 開いているときのキー。`None` は扱わない（文字は入力の経路へ、変換中は IME へ）。
    /// 使えないコマンドで Enter したら閉じるだけ。
    pub fn key(&mut self, key: &str, shift: bool, ctx: &Ctx) -> Option<PaletteKey> {
        if self.input.is_composing() {
            return None;
        }
        match key {
            "escape" => return Some(PaletteKey::Closed),
            "enter" => {
                return Some(match self.chosen() {
                    Some(c) if available(c, ctx).is_ok() => PaletteKey::Run(c),
                    _ => PaletteKey::Closed,
                });
            }
            "up" | "down" => self.palette.step(key == "down"),
            "backspace" => {
                self.input.backspace();
                self.refresh();
            }
            "delete" => {
                self.input.delete();
                self.refresh();
            }
            k @ ("left" | "right" | "home" | "end") => self.input.move_key(k, shift),
            "tab" => {}
            _ => return None,
        }
        Some(PaletteKey::Handled)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PaletteKey {
    Handled,
    Closed,
    Run(Command),
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_ui::command_palette::search;

    #[test]
    fn command_palette_names_unique_and_found_in_top3() {
        let es = entries();
        let mut names: Vec<_> = es.iter().map(|e| e.name.clone()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), es.len());
        for (i, e) in es.iter().enumerate() {
            let top: Vec<_> = search(&es, &e.name).into_iter().take(3).collect();
            assert!(top.contains(&i), "{} が上位3件に無い", e.name);
        }
    }

    #[test]
    fn command_palette_registers_toolbar_and_panel() {
        let es = entries();
        for want in [
            "太字",
            "斜体",
            "保存",
            "元に戻す",
            "閲覧モード",
            "行間 1.5",
            "PDF に書き出す",
        ] {
            assert!(es.iter().any(|e| e.name == want), "{want}");
        }
        // 段落の書式は右パネルの全ボタン分
        let n = es
            .iter()
            .filter(|e| matches!(e.command, Command::Para(_)))
            .count();
        assert_eq!(n, PARA_ITEMS.len());
        assert!(para_of(PARA_ITEMS.len()).is_none());
    }

    #[test]
    fn command_palette_finds_by_english_and_enter_runs() {
        let mut p = OpenPalette::new(&[]);
        p.input.replace(None, "bold");
        p.refresh();
        assert_eq!(p.chosen(), Some(Command::Bold));
        let ctx = Ctx {
            has_selection: true,
            ..Ctx::default()
        };
        assert_eq!(
            p.key("enter", false, &ctx),
            Some(PaletteKey::Run(Command::Bold))
        );
        // 使えなければ実行せず閉じるだけ
        let read = Ctx {
            reader: true,
            ..Ctx::default()
        };
        assert_eq!(p.key("enter", false, &read), Some(PaletteKey::Closed));
        assert_eq!(p.key("a", false, &ctx), None);
    }

    #[test]
    fn command_palette_available_follows_reader_and_selection() {
        let edit = Ctx {
            has_selection: true,
            ..Ctx::default()
        };
        let read = Ctx {
            has_selection: true,
            reader: true,
            ..Ctx::default()
        };
        assert!(available(Command::Bold, &edit).is_ok());
        assert!(available(Command::Bold, &read).is_err());
        // 何も選んでいなければ、太字は次に打つ文字に効く。
        assert!(available(Command::Bold, &Ctx::default()).is_ok());
        assert!(available(Command::Copy, &Ctx::default()).is_err());
        assert!(available(Command::Copy, &read).is_ok());
        assert!(available(Command::ReaderZoomIn, &edit).is_err());
        assert!(available(Command::ReaderZoomIn, &read).is_ok());
        assert!(available(Command::Save, &read).is_ok());
    }

    #[test]
    fn quick_entries_offer_only_what_works() {
        let recent = [PathBuf::from("/x/予算.docx")];
        let edit = Ctx::default();
        let names = |q: &str, ctx: &Ctx| -> Vec<Command> {
            let (top, bottom) = quick_entries(q, ctx, 3, &[1], &recent);
            top.iter().chain(&bottom).map(|e| e.command).collect()
        };
        let hit = Command::Quick(Quick::Nth(1));
        // 計算（コピーするだけ）は閲覧モードでも出す。
        let reader = Ctx {
            reader: true,
            ..Ctx::default()
        };
        assert!(matches!(
            names("420-372.9", &reader)[0],
            Command::Quick(Quick::Calc(_))
        ));
        assert_eq!(
            names("3ページ", &edit),
            [Command::Quick(Quick::Nth(2)), hit]
        );
        assert_eq!(names("4ページ", &edit), [hit]);
        assert_eq!(
            names("10.3pt", &edit),
            [Command::Quick(Quick::Size(1050)), hit]
        );
        assert_eq!(
            names("朱", &edit),
            [Command::Quick(Quick::Color(0xeb6101)), hit]
        );
        let read = Ctx {
            reader: true,
            ..Ctx::default()
        };
        assert_eq!(names("朱", &read), [hit]);
        assert_eq!(
            names("予算", &read),
            [hit, Command::Quick(Quick::Recent(0))]
        );
    }

    #[test]
    fn command_palette_keys_edit_query_and_move() {
        let mut p = OpenPalette::new(&[]);
        let ctx = Ctx::default();
        p.input.replace(None, "太");
        p.refresh();
        assert_eq!(p.key("backspace", false, &ctx), Some(PaletteKey::Handled));
        assert_eq!(p.input.text(), "");
        assert_eq!(p.key("down", false, &ctx), Some(PaletteKey::Handled));
        assert_eq!(p.palette.selected, 1);
        assert_eq!(p.key("escape", false, &ctx), Some(PaletteKey::Closed));
    }
}

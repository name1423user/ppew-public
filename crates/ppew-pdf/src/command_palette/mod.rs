//! コマンド検索（⌘K / Ctrl+K、PD-M3-4b、AC-022）の決まり。一覧・使えるか・並べ方はウィンドウなしでテストできる純粋な形。
//! あいまい検索と一覧の描画は `ppew_ui::command_palette`。実装のない機能（回転など）は一覧に出さない。

use ppew_ui::command_palette::Entry as UiEntry;
use ppew_ui::quick::{self, Quick};

use crate::annotate_ui::{PALETTE, Tool};
use crate::page_list::Item;
use crate::view_mode::ViewMode;

#[cfg(test)]
mod tests;
mod view;

pub use ppew_ui::command_palette::{Palette, is_palette_key};

pub type Entry = UiEntry<Command>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    /// 版・主なキー操作・ライセンス表記の場所。
    About,
    /// 控えの2か所目を選ぶ（D-209）。
    Mirror,
    /// 打った文字から作る候補（UX-04）。
    Quick(Quick),
    Tool(Tool),
    TextEdit,
    Ocr,
    ClearSelection,
    SelectNext,
    SelectPrev,
    Delete,
    Undo,
    Redo,
    Save,
    /// いまの状態の写しを閲覧ソフトで開く（⌘P）。
    Print,
    /// キーチェーンに保存した、このファイルのパスワードを消す。
    ForgetPassword,
    Sign,
    SignatureRegister,
    SignaturePlace,
    Merge,
    Split,
    /// 見ているページの操作。
    Page(Item),
    ZoomIn,
    ZoomOut,
    ZoomReset,
    FitWidth,
    FitPage,
    View(ViewMode),
    Find,
    FindNext,
    FindPrev,
    OpenPages,
    OpenOutline,
    OpenAttachments,
    ToggleReader,
    /// 前の版をのぞく（UX-01）。
    Versions,
    /// 注釈のまとめ（UX-14）。
    AnnotSummary,
    /// 出す前の点検（UX-02）。
    Preflight,
    /// 左（一覧）・右（設定）のパネルの開閉（狭い幅のときだけ効く）。
    ToggleLeft,
    ToggleRight,
    FirstPage,
    LastPage,
    NextPage,
    PrevPage,
    GotoPage,
    FormNext,
    FormPrev,
    Color(usize),
    WidthUp,
    WidthDown,
    OpacityUp,
    OpacityDown,
}

/// 使えるかどうかを決める、いまの画面の状態。
#[derive(Debug, Clone, Copy, Default)]
pub struct Ctx {
    /// 文書が開いている。
    pub ready: bool,
    /// 閲覧モード。
    pub reading: bool,
    /// 道具を選んでいる。
    pub tool: bool,
    /// 注釈を選んでいる。
    pub selected: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    /// 記入できるフォームの欄がある。
    pub form_fields: bool,
    /// このファイルのパスワードをキーチェーンに保存している。
    pub saved_password: bool,
    pub pages: usize,
    /// 見ているページ（0 始まり）。
    pub current: usize,
}

pub static ABOUT: ppew_ui::about::About = ppew_ui::about::About {
    name: "PPEW PDF",
    accent: ppew_ui::theme::PDF,
    keys: &[
        ("機能を検索", "⌘K", "Ctrl+K"),
        ("開く", "⌘O", "Ctrl+O"),
        ("保存", "⌘S", "Ctrl+S"),
        ("印刷", "⌘P", "Ctrl+P"),
        ("元に戻す", "⌘Z", "Ctrl+Z"),
        ("やり直す", "⌘⇧Z", "Ctrl+Shift+Z"),
        ("検索", "⌘F", "Ctrl+F"),
        ("閲覧モード", "⌘⇧R", "Ctrl+Shift+R"),
    ],
};

const fn sc(mac: &'static str, win: &'static str) -> &'static str {
    if cfg!(target_os = "macos") { mac } else { win }
}

const TOOL_KEYWORDS: [&str; 11] = [
    "ハイライト highlight まーかー 蛍光ペン",
    "アンダーライン underline かせん",
    "打ち消し strikeout strike とりけしせん",
    "ペン ink pen freehand てがき",
    "ふせん note メモ sticky",
    "テキスト text freetext もじ",
    "しかく 矩形 rectangle box square",
    "まる 円 えん ellipse oval circle",
    "line ちょくせん 直線",
    "arrow やじるし",
    "stamp すたんぷ 印 はんこ",
];

const COLOR_KEYWORDS: [&str; 8] = [
    "color colour いろ red あか",
    "color colour いろ vermilion しゅ",
    "color colour いろ yellow きいろ",
    "color colour いろ green みどり",
    "color colour いろ blue あお",
    "color colour いろ navy こん",
    "color colour いろ black くろ",
    "color colour いろ white しろ",
];

/// 道具バーと右パネルの全機能の一覧（登録順が、同点のときの並び順）。
pub fn entries() -> Vec<Entry> {
    let mut v: Vec<Entry> = Vec::new();
    let mut add = |command, name: &str, keywords, shortcut| {
        v.push(Entry {
            command,
            name: name.into(),
            keywords,
            shortcut,
        });
    };
    for (t, kw) in Tool::ALL.into_iter().zip(TOOL_KEYWORDS) {
        add(Command::Tool(t), t.label(), kw, "");
    }
    add(
        Command::TextEdit,
        "文字を編集",
        "text edit もじ へんしゅう 段落 書き換え",
        "",
    );
    add(
        Command::Ocr,
        "文字認識（OCR）",
        "ocr scan スキャン もじにんしき 検索できる",
        "",
    );
    add(
        Command::SelectNext,
        "次の注釈を選ぶ",
        "next annotation select 選択 つぎ",
        "]",
    );
    add(
        Command::SelectPrev,
        "前の注釈を選ぶ",
        "previous annotation select 選択 まえ",
        "[",
    );
    add(
        Command::ClearSelection,
        "選択解除",
        "deselect 道具をやめる 選択を外す",
        "Esc",
    );
    add(
        Command::Delete,
        "削除",
        "delete remove さくじょ 注釈を削除",
        "Delete",
    );
    add(
        Command::Undo,
        "元に戻す",
        "undo アンドゥ もとにもどす",
        sc("⌘Z", "Ctrl+Z"),
    );
    add(
        Command::Redo,
        "やり直す",
        "redo リドゥ やりなおす",
        sc("⌘⇧Z", "Ctrl+Shift+Z"),
    );
    add(
        Command::Save,
        "保存",
        "save 上書き ほぞん",
        sc("⌘S", "Ctrl+S"),
    );
    add(
        Command::Mirror,
        ppew_ui::mirror::LABEL,
        "控え バックアップ 外付け iCloud 保存先 backup",
        "",
    );
    add(
        Command::About,
        "このアプリについて",
        "版 バージョン ライセンス ショートカット キー about version",
        "",
    );
    add(Command::Print, "印刷", "print いんさつ", sc("⌘P", "Ctrl+P"));
    add(
        Command::ForgetPassword,
        "保存したパスワードを消す",
        "password keychain キーチェーン あんしょう",
        "",
    );
    add(
        Command::Sign,
        "署名する",
        "sign signature 電子署名 しょめい 証明書 p12 pfx",
        "",
    );
    add(
        Command::SignatureRegister,
        "署名を登録",
        "register signature handwriting image 手書き 画像 しょめい とうろく 画面の署名",
        "",
    );
    add(
        Command::SignaturePlace,
        "登録した署名を置く",
        "place signature stamp 署名を置く しょめい おく 登録した署名",
        "",
    );
    add(
        Command::Merge,
        "PDF を結合",
        "merge combine けつごう まとめる",
        "",
    );
    add(
        Command::Split,
        "PDF を分割",
        "split ぶんかつ 分ける わける",
        "",
    );
    for (item, name, kw) in [
        (Item::Right, "ページを右に回転", "rotate right かいてん"),
        (Item::Left, "ページを左に回転", "rotate left かいてん"),
        (
            Item::Earlier,
            "ページを前へ移動",
            "move page 並べ替え ならべかえ",
        ),
        (
            Item::Later,
            "ページを後ろへ移動",
            "move page 並べ替え ならべかえ",
        ),
        (Item::Delete, "ページを削除", "delete page さくじょ"),
        (
            Item::Blank,
            "空白ページを挿入",
            "insert blank page くうはく そうにゅう",
        ),
        (Item::Insert, "別の PDF を挿入", "insert pdf そうにゅう"),
        (
            Item::Extract,
            "ページを抽出",
            "extract ちゅうしゅつ 取り出す",
        ),
    ] {
        add(Command::Page(item), name, kw, "");
    }
    add(
        Command::ZoomIn,
        "拡大",
        "zoom in ズームイン かくだい 大きく",
        sc("⌘+", "Ctrl++"),
    );
    add(
        Command::ZoomOut,
        "縮小",
        "zoom out ズームアウト しゅくしょう 小さく",
        sc("⌘-", "Ctrl+-"),
    );
    add(
        Command::ZoomReset,
        "100% に戻す",
        "actual size 実寸 等倍",
        sc("⌘0", "Ctrl+0"),
    );
    add(
        Command::FitWidth,
        "幅に合わせる",
        "fit width はばにあわせる",
        sc("⌘1", "Ctrl+1"),
    );
    add(
        Command::FitPage,
        "全体表示",
        "fit page ページに合わせる ぜんたい",
        sc("⌘2", "Ctrl+2"),
    );
    for m in [ViewMode::Single, ViewMode::Continuous, ViewMode::Spread] {
        let (name, kw) = match m {
            ViewMode::Single => ("単ページ表示", "single page ひとつ"),
            ViewMode::Continuous => ("連続表示", "continuous scroll れんぞく"),
            ViewMode::Spread => ("見開き表示", "spread two page みひらき"),
        };
        add(Command::View(m), name, kw, "");
    }
    add(
        Command::Find,
        "検索を開く",
        "find search けんさく 探す さがす",
        sc("⌘F", "Ctrl+F"),
    );
    add(
        Command::FindNext,
        "次の検索結果",
        "find next つぎ",
        sc("⌘G", "Ctrl+G"),
    );
    add(
        Command::FindPrev,
        "前の検索結果",
        "find previous まえ",
        sc("⌘⇧G", "Ctrl+Shift+G"),
    );
    add(
        Command::OpenPages,
        "ページ一覧を開く",
        "pages thumbnails サムネイル",
        "",
    );
    add(
        Command::OpenOutline,
        "しおりを開く",
        "bookmark outline 目次 もくじ",
        "",
    );
    add(
        Command::OpenAttachments,
        "添付を開く",
        "attachment 添付ファイル てんぷ",
        "",
    );
    add(
        Command::Versions,
        "前の版をのぞく",
        "まえのはん 版 履歴 りれき 控え ひかえ 戻す もどす バックアップ version history backup",
        "",
    );
    add(
        Command::AnnotSummary,
        "注釈のまとめ",
        "ちゅうしゃく まとめ 一覧 いちらん 色 意味 マーカー メモ word docx 書き出し summary highlight",
        "",
    );
    add(
        Command::Preflight,
        "出す前の点検",
        "だすまえ てんけん 提出 送る メモ 注釈 添付 作成者 名前 確認 check preflight",
        "",
    );
    add(
        Command::ToggleReader,
        crate::reader_mode::COMMAND_NAME,
        "reader read-only 読むだけ えつらん",
        sc("⌘⇧R", "Ctrl+Shift+R"),
    );
    add(
        Command::ToggleLeft,
        "一覧を開閉",
        "list panel pages left 左 いちらん サイドバー",
        "",
    );
    add(
        Command::ToggleRight,
        "設定を開閉",
        "settings panel right 右 せってい インスペクタ",
        "",
    );
    add(
        Command::FirstPage,
        "最初のページへ",
        "first top 先頭 さいしょ",
        "",
    );
    add(
        Command::LastPage,
        "最後のページへ",
        "last end さいご 末尾",
        "",
    );
    add(Command::NextPage, "次のページ", "next page つぎ", "→");
    add(Command::PrevPage, "前のページ", "previous page まえ", "←");
    add(
        Command::GotoPage,
        "ページを指定して移動",
        "go to page jump ページ番号",
        sc("⌘⌥G", "Ctrl+Alt+G"),
    );
    add(
        Command::FormNext,
        "次の欄へ",
        "form next field フォーム 入力欄",
        "Tab",
    );
    add(
        Command::FormPrev,
        "前の欄へ",
        "form previous field フォーム 入力欄",
        "⇧Tab",
    );
    for (i, (name, _)) in PALETTE.into_iter().enumerate() {
        let n = format!("色を{name}にする");
        add(Command::Color(i), &n, COLOR_KEYWORDS[i], "");
    }
    add(Command::WidthUp, "線を太くする", "thick width ふとく", "");
    add(Command::WidthDown, "線を細くする", "thin width ほそく", "");
    add(
        Command::OpacityUp,
        "注釈を濃くする",
        "opacity 不透明 こく",
        "",
    );
    add(
        Command::OpacityDown,
        "注釈を薄くする",
        "opacity 透明 うすく",
        "",
    );
    v
}

const NO_DOC: &str = "文書が開いていません";
const READING: &str = "閲覧モードでは使えません";
const NEED_SELECT: &str = "注釈を選んでください";

/// 行の右に出す分類。
pub fn category(cmd: Command) -> &'static str {
    use Command::*;
    match cmd {
        Tool(_) | ClearSelection | SelectNext | SelectPrev | Delete | Color(_) | WidthUp
        | WidthDown | OpacityUp | OpacityDown | AnnotSummary => "注釈",
        Undo | Redo | Find | FindNext | FindPrev => "編集",
        Save | Print | ForgetPassword | Versions | Preflight | Quick(self::Quick::Recent(_)) => {
            "ファイル"
        }
        Quick(self::Quick::Calc(_)) => "計算",
        Quick(self::Quick::Find) => "検索",
        Quick(_) => "移動",
        Sign | SignatureRegister | SignaturePlace => "署名",
        Merge | Split | Page(_) => "ページ",
        TextEdit => "文字",
        Ocr => "OCR",
        FormNext | FormPrev => "フォーム",
        FirstPage | LastPage | NextPage | PrevPage | GotoPage => "移動",
        ZoomIn | ZoomOut | ZoomReset | FitWidth | FitPage | View(_) | OpenPages | OpenOutline
        | OpenAttachments | ToggleReader | ToggleLeft | ToggleRight | About | Mirror => "表示",
    }
}

/// 文書を変える操作か。
pub fn is_edit(cmd: Command) -> bool {
    use Command::*;
    matches!(
        cmd,
        Tool(_)
            | TextEdit
            | Ocr
            | SelectNext
            | SelectPrev
            | Delete
            | Undo
            | Redo
            | Save
            | Sign
            | SignatureRegister
            | SignaturePlace
            | Merge
            | Split
            | Page(_)
            | FormNext
            | FormPrev
            | Color(_)
            | WidthUp
            | WidthDown
            | OpacityUp
            | OpacityDown
    )
}

/// 打った文字から作る候補（UX-04）。`top` は機能より先、`bottom` は後ろに並べる。
/// 本文の当たりは裏で探すので、件数を出さずに検索の欄へ回す。
pub fn quick_entries(
    query: &str,
    c: &Ctx,
    recent: &[std::path::PathBuf],
) -> (Vec<Entry>, Vec<Entry>) {
    let wrap = Command::Quick;
    let mut top: Vec<Entry> = quick::calc_entry(query, wrap).into_iter().collect();
    if let Some(i) = quick::nth(query, &["ページ目", "ページ", "頁"], c.pages) {
        let name = format!("{} ページへ移動", i + 1);
        top.push(quick::entry(wrap(Quick::Nth(i)), name));
    }
    let mut bottom = Vec::new();
    if !query.trim().is_empty() {
        let name = format!("本文で「{}」を検索", quick::excerpt(query.trim()));
        bottom.push(quick::entry(wrap(Quick::Find), name));
    }
    bottom.extend(quick::recent_entries(query, recent, wrap));
    (top, bottom)
}

/// 実行できるか。できないときは候補に薄く出す理由。
pub fn available(cmd: Command, c: &Ctx) -> Result<(), &'static str> {
    use Command::*;
    if matches!(cmd, About | Mirror) {
        return Ok(());
    }
    if !c.ready {
        return Err(NO_DOC);
    }
    if is_edit(cmd) && c.reading {
        return Err(READING);
    }
    let last = c.current + 1 >= c.pages;
    match cmd {
        ClearSelection if !(c.tool || c.selected) => Err("選んでいるものがありません"),
        Delete | Color(_) | WidthUp | WidthDown | OpacityUp | OpacityDown if !c.selected => {
            Err(NEED_SELECT)
        }
        Undo if !c.can_undo => Err("元に戻す操作がありません"),
        Redo if !c.can_redo => Err("やり直す操作がありません"),
        ForgetPassword if !c.saved_password => Err("保存したパスワードはありません"),
        FormNext | FormPrev if !c.form_fields => Err("記入できる欄がありません"),
        FirstPage | PrevPage | Page(Item::Earlier) if c.current == 0 => Err("最初のページです"),
        LastPage | NextPage | Page(Item::Later) if last => Err("最後のページです"),
        _ => Ok(()),
    }
}

//! 右パネル（インスペクタ）の決まり（PD-M3-4a、AC-022）。選んだ物の設定だけを出す。
//! 選択の種類 → 項目の一覧、署名の状態 → 文言、空の状態は純関数で、ウィンドウなしに試験できる。

use ppew_pdfcore::form::FieldInfo;
use ppew_pdfcore::model::FieldKind;
use ppew_pdfcore::sign::{SignTime, SignatureInfo, SignatureStatus};

mod view;

/// いま選んでいる物の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 何も選んでいない（ページの情報だけ）。
    Page,
    Annotation,
    Field,
    #[allow(dead_code)]
    Signature,
    /// 文字を編集するブロック（画面の編集はまだ無いので表示のみ）。
    #[allow(dead_code)]
    TextBlock,
}

/// 種類ごとの操作（ボタン）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Color,
    Width,
    Opacity,
    Delete,
    Undo,
    Redo,
    Save,
}

/// 種類ごとに出す操作。注釈以外は表示のみ（フォーム・署名・文字は値の変更を別の入口で行う）。
pub fn actions(kind: Kind) -> &'static [Action] {
    use Action::*;
    match kind {
        Kind::Annotation => &[Color, Width, Opacity, Delete, Undo, Redo, Save],
        Kind::Page => &[Undo, Redo, Save],
        Kind::Field | Kind::Signature | Kind::TextBlock => &[],
    }
}

/// 表示のみの行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Item(&'static str, String),
    /// 注意書き。
    Note(String),
}

pub const EMPTY_HINT: &str = "ページ、注釈、フォームの欄、署名を選ぶと、ここに設定が出ます";
pub const READER_HINT: &str = "閲覧モードでは変更できません";

/// 何も選んでいないとき: ページ番号（1 始まりで表示）・サイズ（pt）・回転。
pub fn page_rows(page: usize, size: (f32, f32), rotation: u16) -> Vec<Row> {
    vec![
        Row::Item("ページ", format!("{}", page + 1)),
        Row::Item("サイズ", format!("{:.0} × {:.0} pt", size.0, size.1)),
        Row::Item("回転", format!("{}°", rotation % 360)),
    ]
}

pub fn kind_text(k: FieldKind) -> &'static str {
    match k {
        FieldKind::Text => "テキスト",
        FieldKind::Check => "チェック",
        FieldKind::Radio => "ラジオ",
        FieldKind::Choice => "選択",
        FieldKind::Button => "ボタン",
    }
}

/// フォームの欄。`value` は記入中の値（画面の状態）。
pub fn field_rows(f: &FieldInfo, value: &str) -> Vec<Row> {
    let mut r = vec![
        Row::Item("欄名", f.name.clone()),
        Row::Item("種類", kind_text(f.kind).into()),
        Row::Item("値", value.to_string()),
        Row::Item("必須", yes_no(f.required)),
        Row::Item("読み取り専用", yes_no(f.read_only)),
    ];
    if f.calculated {
        r.push(Row::Note(
            "計算つきの欄です。値は自動では再計算されません".into(),
        ));
    }
    if f.validated || f.formatted || f.keystroke {
        r.push(Row::Note(
            "検証・書式つきの欄です。入力の検査は実行しません".into(),
        ));
    }
    if !f.options.is_empty() {
        let labels: Vec<&str> = f.options.iter().map(|o| o.label.as_str()).collect();
        r.push(Row::Item("選択肢", labels.join("、")));
    }
    r
}

fn yes_no(b: bool) -> String {
    if b { "はい" } else { "いいえ" }.into()
}

#[allow(dead_code)] // 署名・文字の選択の入口は後の手順（署名 4c 以降・文字編集）で配線する
pub fn signature_status_text(s: SignatureStatus) -> &'static str {
    match s {
        SignatureStatus::Valid => "有効（署名の後の変更なし）",
        SignatureStatus::Modified => "改ざんあり（署名の後に内容が変わっています）",
        SignatureStatus::Unverifiable => "信頼できない・検証不能（署名者を確認できません）",
    }
}

#[allow(dead_code)] // 署名・文字の選択の入口は後の手順（署名 4c 以降・文字編集）で配線する
pub fn time_text(t: &SignTime) -> String {
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

/// 署名欄を選んだとき（表示のみ。作成はしない）。
#[allow(dead_code)] // 署名・文字の選択の入口は後の手順（署名 4c 以降・文字編集）で配線する
pub fn signature_rows(s: &SignatureInfo) -> Vec<Row> {
    let none = || "不明".to_string();
    vec![
        Row::Item("署名欄", s.field.clone().unwrap_or_else(none)),
        Row::Item("署名者", s.signer.clone().unwrap_or_else(none)),
        Row::Item("時刻", s.time.as_ref().map_or_else(none, time_text)),
        Row::Item("状態", signature_status_text(s.status).into()),
    ]
}

/// 文字ブロックの書式（表示のみ）。`color` は 0xRRGGBB。
#[allow(dead_code)] // 署名・文字の選択の入口は後の手順（署名 4c 以降・文字編集）で配線する
pub fn text_format_rows(font: &str, size: f32, color: u32) -> Vec<Row> {
    vec![
        Row::Item("フォント", font.to_string()),
        Row::Item("サイズ", format!("{size:.1} pt")),
        Row::Item("色", format!("#{:06X}", color & 0xFF_FFFF)),
    ]
}

#[cfg(test)]
mod tests;

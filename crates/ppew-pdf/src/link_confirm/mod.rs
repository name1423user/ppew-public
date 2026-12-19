//! リンク・アクションのクリックの決まり（PD-M2-7c、AC-026・027、C-8）。ウィンドウなしでテストできる純関数。
//!
//! 流れ: `Plan::of`（種類の分類）→ 確認ダイアログ → 「開く」が押されたときだけ `Pending::approve` で
//! `Approved` を得て実行する。`Approved` はここ以外で作れないので、確認なしの通信・起動は型で起きない。
//! 送信・起動・JavaScript・データ取り込みは実行しない（`Plan::Refuse`）。通信は OS に渡すだけで自分ではしない。
//!
//! shortcut: 注釈の /Next の連鎖は先頭のアクションだけ扱う。GoTo（文書内の移動）は移動先を読んでいないので
//! 何もしない。ページの回転・CropBox は見ない。必要になったら足す。

use std::path::{Component, Path, PathBuf};

use ppew_pdfcore::actions::{ActionItem, ActionKind, Trigger};

use crate::attachments_ui::is_format_char;

pub const REFUSE_TITLE: &str = "この操作は実行できません";
pub const REFUSE_DETAIL: &str =
    "安全のため、送信・外部プログラムの起動・スクリプトの実行は行いません。";
pub const FILE_TITLE: &str = "このファイルを開きますか？";
/// 1ページあたり当たり判定を作るリンクの上限。
pub const MAX_BOXES_PER_PAGE: usize = 500;

/// 確認が済むまで実行できない操作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pending {
    OpenUrl(String),
    OpenFile(PathBuf),
}

/// 確認が済んだ操作。`Pending::approve` だけが作る。
#[derive(Debug, PartialEq, Eq)]
pub struct Approved(Pending);

impl Approved {
    pub fn action(&self) -> &Pending {
        &self.0
    }
}

impl Pending {
    /// 利用者が「開く」を選んだとき（だけ）呼ぶ。ファイルはこの型で確認の済みを示す。
    /// URL は `ppew_ui::link::confirm_open` が確認と起動をするので、ここは通らない。
    pub(super) fn approve(self) -> Approved {
        Approved(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// 確認ダイアログを出す。URL の確認と「開けない URL」の案内は ppew-ui の `link::confirm_open` に任せる。
    Ask(Pending),
    /// 実行できない旨を出すだけ。
    Refuse,
    /// 何もしない（文書内の移動など）。
    Ignore,
}

impl Plan {
    /// `base_dir`＝開いている PDF のあるフォルダ（他のファイルを開く先の基準）。
    pub fn of(item: &ActionItem, base_dir: Option<&Path>) -> Self {
        match (&item.kind, item.target.as_deref()) {
            (ActionKind::Uri, Some(url)) => Self::Ask(Pending::OpenUrl(url.to_owned())),
            (ActionKind::GoToR, Some(name)) => {
                match base_dir.and_then(|b| resolve_remote(name, b).and_then(|p| confine(&p, b))) {
                    Some(p) => Self::Ask(Pending::OpenFile(p)),
                    None => Self::Refuse,
                }
            }
            (ActionKind::GoTo | ActionKind::Named, _) => Self::Ignore,
            (ActionKind::Uri | ActionKind::GoToR, None) => Self::Ignore,
            _ => Self::Refuse,
        }
    }
}

/// 他のファイルを開く先。同じフォルダ以下の `.pdf` だけ（絶対パス・`..`・URL は断る）。
pub fn resolve_remote(name: &str, base: &Path) -> Option<PathBuf> {
    let rel = Path::new(name);
    let plain = rel.components().all(|c| matches!(c, Component::Normal(_)))
        && !name.contains(':')
        && !name.contains('\\');
    let pdf = rel
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    (plain && pdf && !name.is_empty() && !name.chars().any(is_deceptive)).then(|| base.join(rel))
}

/// 確認の画面の表示を偽れる文字。
fn is_deceptive(c: char) -> bool {
    c.is_control() || is_format_char(c)
}

/// 実体（シンボリックリンクをたどった先）が基準フォルダの下の通常ファイルで、拡張子が `.pdf` かを
/// 確かめ、実体のパスを返す。
/// 開く直前にも呼ぶ。存在しない・外へ出るなら None。
pub fn confine(path: &Path, base: &Path) -> Option<PathBuf> {
    let real = path.canonicalize().ok()?;
    let under = real.strip_prefix(base.canonicalize().ok()?).ok()?;
    let ok = real.is_file()
        && real
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        && !under.to_string_lossy().chars().any(is_deceptive);
    ok.then_some(real)
}

/// 確認ダイアログの中身（題・本文）。
pub fn file_prompt(p: &Path) -> (&'static str, String) {
    (FILE_TITLE, p.display().to_string())
}

/// ページ上のクリックできる範囲（ページの左上からの px）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinkBox {
    /// `actions` の一覧の中の位置。
    pub index: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// 押すと何か起きるか（文書内の移動などは何もしないので、ポインタも Tab も付けない）。
    pub active: bool,
}

/// `page` のリンクの範囲。`size`＝ページの大きさ（pt）、`scale`＝pt から px への比。
/// 並びは一覧の順。後のものが上に描かれる（重なったら上のものが当たる）。大きさ 0 の矩形は捨てる。
pub fn link_boxes(items: &[ActionItem], page: usize, size: (f32, f32), scale: f32) -> Vec<LinkBox> {
    let mut out = Vec::new();
    for (index, it) in items.iter().enumerate() {
        let (Some(p), Some(r)) = (it.page, it.rect) else {
            continue;
        };
        if p != page || it.trigger != Trigger::Action || it.depth != 0 {
            continue;
        }
        let (x0, x1) = (r[0].min(r[2]) as f32, r[0].max(r[2]) as f32);
        let (y0, y1) = (r[1].min(r[3]) as f32, r[1].max(r[3]) as f32);
        let (w, h) = ((x1 - x0) * scale, (y1 - y0) * scale);
        if !(w > 0.0 && h > 0.0) || !(w.is_finite() && h.is_finite()) {
            continue;
        }
        // PDF は左下が原点、画面は左上。
        out.push(LinkBox {
            index,
            x: x0 * scale,
            y: (size.1 - y1) * scale,
            w,
            h,
            active: !matches!(Plan::of(it, None), Plan::Ignore),
        });
        if out.len() >= MAX_BOXES_PER_PAGE {
            break;
        }
    }
    out
}

/// 点 `(x, y)`（ページの左上から px）に当たるリンク。重なっていたら上（後ろ）のもの。端も含む。
// 実際の当たり判定は GPUI の重なり順。これは同じ規則を固定するための参照実装。
#[cfg(test)]
pub fn topmost_at(boxes: &[LinkBox], x: f32, y: f32) -> Option<&LinkBox> {
    boxes
        .iter()
        .rev()
        .find(|b| x >= b.x && x <= b.x + b.w && y >= b.y && y <= b.y + b.h)
}

#[cfg(test)]
mod tests;

//! ページ一覧の操作（PD-M4-3c、AC-014）: 並べ替え・回転・削除・空白ページと他の PDF の挿入・抽出。
//! 決まりとファイルの読み書きだけ（GPUI の結線は `view`）。組み直しは ppew-pdfcore の `PageDoc`。

use ppew_ui::files::Stamp;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ppew_pdfcore::load::{Limits, OpenError};
use ppew_pdfcore::pages::{PageDoc, PageError};

use crate::attachments_ui::write_file;
use crate::autosave::{CHANGED_TEXT, Fail, make_backup, replace};

pub mod thumbs;
mod view;
pub use view::Ui;

/// ページの右クリックのメニューとコマンド検索の操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Right,
    Left,
    Earlier,
    Later,
    Delete,
    Blank,
    Insert,
    Extract,
}

pub const ITEMS: [(Item, &str); 8] = [
    (Item::Right, "右に回転"),
    (Item::Left, "左に回転"),
    (Item::Earlier, "前へ移動"),
    (Item::Later, "後ろへ移動"),
    (Item::Delete, "削除"),
    (Item::Blank, "後ろに空白ページを挿入"),
    (Item::Insert, "後ろに PDF を挿入…"),
    (Item::Extract, "抽出して別の PDF に保存…"),
];

/// 実行の前に聞く操作の、確認の題と説明。
// 確認は削除だけ（⌘Z で戻せるが、ページが消えるので聞く。D-139）。
pub fn confirm_text(op: &Op) -> Option<(&'static str, &'static str)> {
    match op {
        Op::Delete(_) => Some((
            "ページを削除しますか？",
            if cfg!(target_os = "macos") {
                "⌘Z で戻せます。変更前のファイルは控えに残します。"
            } else {
                "Ctrl+Z で戻せます。変更前のファイルは控えに残します。"
            },
        )),
        _ => None,
    }
}

pub const SIGNED_TITLE: &str = "この操作をすると、付いている署名が無効になります";
pub const SIGNED_DETAIL: &str =
    "続けると、署名は確認できなくなります。元のファイルは控えに残します。";
pub const SAVE_FIRST_TEXT: &str = if cfg!(target_os = "macos") {
    "未保存の変更があります。先に保存（⌘S）してからページを操作してください"
} else {
    "未保存の変更があります。先に保存（Ctrl+S）してからページを操作してください"
};
pub const NO_PATH_TEXT: &str = crate::sign_cert_ui::ENCRYPTED_TEXT;
pub const BUSY_TEXT: &str = "保存中はページを操作できません";
pub const DONE_TEXT: &str = "ページを変更しました（変更前は控えに残しています）";
pub const EXTRACTED_TEXT: &str = "抽出した PDF を保存しました";
pub const NO_SELECTION_TEXT: &str = "先にページを選んでください";
const BROKEN_TEXT: &str = "この PDF はページを操作できません。元のファイルは変えていません";
const OTHER_TEXT: &str = "挿入する PDF を読めませんでした。元のファイルは変えていません";
const ALL_PAGES_TEXT: &str = "すべてのページは削除できません";
const TOO_MANY_TEXT: &str = "ページ数か大きさの上限を超えるので、できません";
const READ_TEXT: &str = "ファイルを読めませんでした";
const BACKUP_TEXT: &str = "元ファイルの控えを作れなかったので、保存しませんでした";
const WRITE_TEXT: &str = "保存できませんでした。ファイルの場所と書き込み権限を確かめてください";
const EXISTS_TEXT: &str = "同じ名前のファイルがあります。別の名前で抽出してください";

/// ページ番号はすべて 0 始まり。
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    /// `from`（昇順）のページをまとめて、結果の `to` 番目から置く。
    Move {
        from: Vec<usize>,
        to: usize,
    },
    Rotate {
        pages: Vec<usize>,
        degrees: i32,
    },
    Delete(Vec<usize>),
    Blank {
        at: usize,
        width: f32,
        height: f32,
    },
    /// 別の PDF（複数なら順に）の全ページを `at` の前に入れる。
    Insert {
        at: usize,
        others: Vec<PathBuf>,
    },
    Extract(Vec<usize>),
}

impl Op {
    /// 元のファイルを書き換えるか（抽出は新しいファイルを作るだけ）。
    pub fn rewrites_original(&self) -> bool {
        !matches!(self, Op::Extract(_))
    }

    /// 終わったあとも選んでおくページ（番号は操作の後のもの）。
    pub fn selected_after(&self) -> Vec<usize> {
        match self {
            Op::Move { from, to } => (*to..*to + from.len()).collect(),
            Op::Rotate { pages, .. } | Op::Extract(pages) => pages.clone(),
            Op::Delete(_) => Vec::new(),
            Op::Blank { at, .. } | Op::Insert { at, .. } => vec![*at],
        }
    }

    /// 終わったあとに見せるページ。
    pub fn focus(&self) -> usize {
        match self {
            Op::Move { to, .. } => *to,
            Op::Rotate { pages, .. } | Op::Delete(pages) | Op::Extract(pages) => {
                pages.first().copied().unwrap_or(0)
            }
            Op::Blank { at, .. } | Op::Insert { at, .. } => *at,
        }
    }
}

/// `n` ページのうち `from` をまとめて `to` 番目から置いた並び（[`PageDoc::reorder`] の引数）。
pub fn order(n: usize, from: &[usize], to: usize) -> Vec<usize> {
    let (moved, mut v): (Vec<usize>, Vec<usize>) = (0..n).partition(|p| from.contains(p));
    let to = to.min(v.len());
    v.splice(to..to, moved);
    v
}

/// `from`（昇順）を `onto` のページの位置へ落としたときの行き先。下へは `onto` の後ろ、上へは前。
pub fn drop_at(from: &[usize], onto: usize) -> Op {
    let above = from.iter().filter(|&&p| p < onto).count();
    let down = from.first().is_some_and(|&p| p < onto);
    Op::Move {
        from: from.to_vec(),
        to: onto - above + usize::from(down),
    }
}

/// 「前へ移動」（`later` なら後ろへ）。まとめて端にあって動けなければ `None`。
pub fn step(n: usize, from: &[usize], later: bool) -> Option<Op> {
    let (&first, &last) = (from.first()?, from.last()?);
    let end = n.checked_sub(from.len())?;
    let to = if later {
        (last + 2).saturating_sub(from.len()).min(end)
    } else {
        first.saturating_sub(1)
    };
    let op = order(n, from, to);
    op.iter()
        .enumerate()
        .any(|(i, &p)| i != p)
        .then(|| Op::Move {
            from: from.to_vec(),
            to,
        })
}

/// 右クリックした `page` の操作の対象。選んだ中なら選んだ全部、外ならその1枚。
pub fn targets(selected: &BTreeSet<usize>, page: usize) -> Vec<usize> {
    if selected.contains(&page) {
        selected.iter().copied().collect()
    } else {
        vec![page]
    }
}

/// クリック後の選び。`toggle`（⌘/Ctrl）は1枚の付け外し、`range`（Shift）は起点からの範囲。
pub fn select(
    selected: &mut BTreeSet<usize>,
    anchor: &mut usize,
    page: usize,
    range: bool,
    toggle: bool,
) {
    if range {
        *selected = ((*anchor).min(page)..=(*anchor).max(page)).collect();
        return;
    }
    *anchor = page;
    if !toggle {
        selected.clear();
    } else if selected.remove(&page) {
        return;
    }
    selected.insert(page);
}

/// 整理画面の列の数。
pub fn columns(width: f32, card: f32, gap: f32, pad: f32) -> usize {
    (((width - pad * 2.0 + gap) / (card + gap)).floor() as usize).max(1)
}

/// 抽出の保存先の初めの名前。
pub fn extract_name(source: &Path) -> String {
    let stem = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    format!("{stem}-抽出.pdf")
}

/// 上限を超えるファイルは読み込む前に断る。
pub fn read_pdf(path: &Path) -> Result<Vec<u8>, &'static str> {
    let len = std::fs::metadata(path).map_err(|_| READ_TEXT)?.len();
    if len > Limits::default().max_input_bytes as u64 {
        return Err(TOO_MANY_TEXT);
    }
    std::fs::read(path).map_err(|_| READ_TEXT)
}

fn text(e: PageError) -> &'static str {
    match e {
        PageError::NoPages => ALL_PAGES_TEXT,
        PageError::Open(OpenError::Password) => NO_PATH_TEXT,
        PageError::Open(OpenError::TooLarge(_)) => TOO_MANY_TEXT,
        _ => BROKEN_TEXT,
    }
}

/// 操作した結果の PDF。ファイルにはまだ書かない。
#[derive(Debug)]
pub struct Built {
    pub bytes: Vec<u8>,
    /// 元のファイルの署名が無効になる（書き換える前に警告する）。
    pub breaks_signature: bool,
}

#[cfg(test)] // 製品は `build_with` を使う
pub fn build(data: &[u8], op: &Op) -> Result<Built, &'static str> {
    build_with(data, op, None)
}

/// [`build`]。`password` があれば、暗号化した PDF を暗号を保ったまま組み直す。
pub fn build_with(data: &[u8], op: &Op, password: Option<&str>) -> Result<Built, &'static str> {
    let limits = Limits::default();
    let mut doc = match password {
        Some(p) => PageDoc::open_with_password(data, p, &limits),
        None => PageDoc::open(data, &limits),
    }
    .map_err(text)?;
    let breaks_signature = op.rewrites_original() && doc.invalidates_signatures();
    match op {
        Op::Move { from, to } => {
            let n = doc.page_count();
            doc.reorder(&order(n, from, *to)).map_err(text)?;
        }
        Op::Rotate { pages, degrees } => doc.rotate(pages, *degrees).map_err(text)?,
        Op::Delete(pages) => doc.delete(pages).map_err(text)?,
        Op::Blank { at, width, height } => {
            doc.insert_blank(*at, *width, *height).map_err(text)?;
        }
        Op::Insert { at, others } => {
            let mut at = *at;
            for other in others {
                let other = read_pdf(other).map_err(|_| OTHER_TEXT)?;
                let other = PageDoc::open(&other, &limits).map_err(|_| OTHER_TEXT)?;
                let all: Vec<usize> = (0..other.page_count()).collect();
                doc.insert_from(at, &other, &all).map_err(text)?;
                at += all.len();
            }
        }
        Op::Extract(pages) => doc = doc.extract(pages).map_err(text)?,
    }
    Ok(Built {
        bytes: doc.into_bytes().map_err(text)?,
        breaks_signature,
    })
}

/// 元のファイルを差し替える。読んだ後に外で変わっていたら書かない。`backup` なら控えを先に作る。
pub fn commit(path: &Path, read: &[u8], new: &[u8], backup: bool) -> Result<(), &'static str> {
    let known = Stamp::read(path);
    if read_pdf(path)? != read {
        return Err(CHANGED_TEXT);
    }
    if backup {
        make_backup(path).map_err(|_| BACKUP_TEXT)?;
    }
    replace(path, known, ppew_ui::files::Existing::Opened, new)
        .map(|_| ())
        .map_err(|e| match e {
            Fail::Changed => CHANGED_TEXT,
            Fail::Io => WRITE_TEXT,
            Fail::TooLarge => crate::autosave::ERR_TOO_LARGE,
        })
}

/// 抽出した PDF を新しいファイルに書く。既にあるファイル（元のファイルを含む）は上書きしない。
pub fn write_new(dest: &Path, bytes: &[u8]) -> Result<(), &'static str> {
    write_file(dest, bytes, false).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            EXISTS_TEXT
        } else {
            WRITE_TEXT
        }
    })
}

#[cfg(test)]
mod tests;

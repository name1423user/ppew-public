//! 結合・分割の設定のダイアログ（PD-M4-3d、AC-015）の決まりとファイルの読み書き（GPUI の結線は `view`）。
//! 組み直しは ppew-pdfcore の `merge_split`。元のファイルは変えず、新しいファイルだけを作る。

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

use ppew_pdfcore::load::{Limits, OpenError};
use ppew_pdfcore::merge_split::{
    MAX_MERGE_INPUTS, MergeOptions, merge_with, split_by_bookmarks, split_every, split_ranges,
};
use ppew_pdfcore::pages::{PageDoc, PageError};
use ppew_ui::line_input::LineInput;

use crate::page_list::{read_pdf, write_new};
use crate::page_view;

mod view;

pub const SIGNED_DETAIL: &str =
    "できた PDF では、署名は確認できなくなります。元のファイルは変えません。";
pub const MERGED_TEXT: &str = "結合した PDF を保存しました";
pub const SPLIT_TEXT: &str = "分割した PDF を保存しました";
const FEW_TEXT: &str = "結合する PDF を2つ以上追加してください";
const RANGE_TEXT: &str = "ページの範囲は「1-3,5」のように入力してください";
const NAME_TEXT: &str = "保存先のファイル名を入力してください";
/// 保存先の欄の初めの名前。
const DEFAULT_NAME: &str = "結合.pdf";
const COUNT_TEXT: &str = "ページ数は1以上の数字で入力してください";
const OUTSIDE_TEXT: &str = "ページの範囲が、文書のページ数を超えています";
const PASSWORD_TEXT: &str = "パスワード付きの PDF は、結合・分割できません";
const TOO_MANY_TEXT: &str = "ファイル数・ページ数・大きさの上限を超えるので、できません";
const BROKEN_TEXT: &str = "結合・分割できない PDF があります。ファイルは作っていません";
/// 結合の保存。既にあるファイル（入力を含む）は上書きしない。
pub fn write_merged(dest: &Path, bytes: &[u8]) -> Result<(), &'static str> {
    if dest.exists() {
        return Err(MERGE_EXISTS_TEXT);
    }
    write_new(dest, bytes)
}

const MERGE_EXISTS_TEXT: &str =
    "同じ名前のファイルがあります。別の名前で保存してください。元のファイルは変えていません";
const EXISTS_TEXT: &str =
    "保存先に同じ名前のファイルがあります。別のフォルダを選んでください。ファイルは作っていません";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitBy {
    Ranges,
    Every,
    Bookmarks,
}

pub enum Kind {
    Merge {
        files: Vec<PathBuf>,
        options: MergeOptions,
    },
    Split {
        source: PathBuf,
        by: SplitBy,
        /// しおりの2段目でも分ける。
        deep: bool,
    },
}

pub struct Dialog {
    pub kind: Kind,
    /// 分割は範囲かページ数、結合は保存先のファイル名。
    pub input: LineInput,
    /// 結合の保存先のフォルダ（選んでいなければ1つ目のファイルと同じ）。
    pub dir: Option<PathBuf>,
    /// 結合するファイルのページ数（`None` は読めなかった）。
    pub counts: HashMap<PathBuf, Option<usize>>,
    /// 続けて押している ↑・↓（押した行, 下向き, 動かしたファイルの今の位置）。
    pub repeat: Option<(usize, bool, usize)>,
    /// 実行中（操作を受け付けない）。
    pub busy: bool,
    pub error: Option<&'static str>,
}

/// 実行する中身。
#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    Merge {
        files: Vec<PathBuf>,
        options: MergeOptions,
    },
    Ranges(PathBuf, Vec<Range<usize>>),
    Every(PathBuf, usize),
    Bookmarks(PathBuf, usize),
}

/// できた PDF（分割は提案ファイル名つき。結合は1つで名前は使わない）。
#[derive(Debug)]
pub struct Built {
    pub outputs: Vec<(String, Vec<u8>)>,
    pub breaks_signature: bool,
}

impl Dialog {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            input: LineInput::default(),
            dir: None,
            repeat: None,
            counts: HashMap::new(),
            busy: false,
            error: None,
        }
    }

    pub fn merge(files: Vec<PathBuf>) -> Self {
        let mut d = Self::new(Kind::Merge {
            files,
            options: MergeOptions::default(),
        });
        d.input.replace(None, DEFAULT_NAME);
        d
    }

    pub fn split(source: PathBuf) -> Self {
        Self::new(Kind::Split {
            source,
            by: SplitBy::Ranges,
            deep: false,
        })
    }

    /// 文字の入力欄を使うか。
    pub fn has_input(&self) -> bool {
        !matches!(
            &self.kind,
            Kind::Split {
                by: SplitBy::Bookmarks,
                ..
            }
        )
    }

    /// まだページ数を数えていないファイル。
    pub fn uncounted(&self) -> Vec<PathBuf> {
        match &self.kind {
            Kind::Merge { files, .. } => files
                .iter()
                .filter(|f| !self.counts.contains_key(*f))
                .cloned()
                .collect(),
            Kind::Split { .. } => Vec::new(),
        }
    }

    /// 結合後のページ数。数え終わっていて、全部読めたときだけ。
    pub fn total_pages(&self) -> Option<usize> {
        let Kind::Merge { files, .. } = &self.kind else {
            return None;
        };
        if files.is_empty() {
            return None;
        }
        files
            .iter()
            .map(|f| self.counts.get(f).copied().flatten())
            .sum()
    }

    /// 結合の保存先のフォルダ。
    pub fn folder(&self) -> Option<PathBuf> {
        let first = match &self.kind {
            Kind::Merge { files, .. } => files.first(),
            Kind::Split { .. } => None,
        };
        self.dir
            .clone()
            .or_else(|| first.and_then(|p| p.parent()).map(PathBuf::from))
    }

    /// 結合の保存先。拡張子が無ければ .pdf を付ける。
    pub fn destination(&self) -> Result<PathBuf, &'static str> {
        let name = self.input.text().trim();
        if name.is_empty() {
            return Err(NAME_TEXT);
        }
        let mut path = self.folder().ok_or(FEW_TEXT)?.join(name);
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            path.as_mut_os_string().push(".pdf");
        }
        if path.exists() {
            return Err(MERGE_EXISTS_TEXT);
        }
        Ok(path)
    }

    pub fn job(&self) -> Result<Job, &'static str> {
        match &self.kind {
            Kind::Merge { files, options } => {
                if files.len() < 2 {
                    return Err(FEW_TEXT);
                }
                Ok(Job::Merge {
                    files: files.clone(),
                    options: *options,
                })
            }
            Kind::Split { source, by, deep } => {
                let text = half_width(self.input.text());
                let source = source.clone();
                Ok(match by {
                    SplitBy::Ranges => {
                        let last = self.counts.get(&source).copied().flatten().unwrap_or(0);
                        Job::Ranges(source, parse_ranges(&text, last).ok_or(RANGE_TEXT)?)
                    }
                    SplitBy::Every => Job::Every(
                        source,
                        text.trim()
                            .parse()
                            .ok()
                            .filter(|&n| n > 0)
                            .ok_or(COUNT_TEXT)?,
                    ),
                    SplitBy::Bookmarks => Job::Bookmarks(source, usize::from(*deep)),
                })
            }
        }
    }
}

/// 日本語入力のままの数字・区切りを半角にする。
fn half_width(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '０'..='９' => char::from_u32(u32::from(c) - 0xfee0).unwrap_or(c),
            '，' | '、' => ',',
            '－' | 'ー' | '−' | '〜' | '～' => '-',
            '　' => ' ',
            _ => c,
        })
        .collect()
}

/// 「1-3,5」（1始まり・両端を含む）を 0 始まりの半開区間にする。
pub fn parse_ranges(text: &str, last: usize) -> Option<Vec<Range<usize>>> {
    text.split(',')
        .map(|part| {
            let (a, b) = part.split_once('-').unwrap_or((part, part));
            let a: usize = a.trim().parse().ok()?;
            // 「4-」は最後のページまで。
            let b: usize = match b.trim() {
                "" => last,
                b => b.parse().ok()?,
            };
            (1..=b).contains(&a).then(|| a - 1..b)
        })
        .collect()
}

/// `i` 番目を1つ前（`down` なら後ろ）へ。
pub fn move_again(
    files: &mut [PathBuf],
    repeat: Option<(usize, bool, usize)>,
    row: usize,
    down: bool,
) -> (usize, bool, usize) {
    // 同じボタンの押し続けは、入れ替わって来た隣でなく、同じファイルを先へ送る。
    let from = match repeat {
        Some((r, d, at)) if r == row && d == down => at,
        _ => row,
    };
    let to = if down {
        from + 1
    } else {
        from.saturating_sub(1)
    };
    move_file(files, from, down);
    (row, down, to.min(files.len().saturating_sub(1)))
}

pub fn move_file(files: &mut [PathBuf], i: usize, down: bool) {
    let j = if down {
        i.checked_add(1)
    } else {
        i.checked_sub(1)
    };
    if let Some(j) = j
        && i < files.len()
        && j < files.len()
    {
        files.swap(i, j);
    }
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn text(e: PageError) -> &'static str {
    match e {
        PageError::Open(OpenError::Password) => PASSWORD_TEXT,
        PageError::Open(OpenError::TooLarge(_)) => TOO_MANY_TEXT,
        PageError::OutOfRange => OUTSIDE_TEXT,
        _ => BROKEN_TEXT,
    }
}

/// ページ数。開けないファイル（パスワード付きを含む）は `None`。
pub fn page_count(path: &Path) -> Option<usize> {
    open(path).ok().map(|d| d.page_count())
}

fn open(path: &Path) -> Result<PageDoc, &'static str> {
    PageDoc::open(&read_pdf(path)?, &Limits::default()).map_err(text)
}

/// 組み直す。ファイルにはまだ書かない。開けない結果は返さない。
pub fn run(job: &Job) -> Result<Built, &'static str> {
    let (docs, breaks_signature) = match job {
        Job::Merge { files, options } => {
            if files.len() > MAX_MERGE_INPUTS {
                return Err(TOO_MANY_TEXT);
            }
            let mut inputs = Vec::new();
            let mut total = 0usize;
            for f in files {
                let doc = open(f)?;
                // 読み込みすぎないよう、結合の上限はここでも見る。
                total = total.saturating_add(doc.input_bytes());
                if total > Limits::default().max_input_bytes {
                    return Err(TOO_MANY_TEXT);
                }
                inputs.push((stem(f), doc));
            }
            let refs: Vec<(&str, &PageDoc)> = inputs.iter().map(|(n, d)| (n.as_str(), d)).collect();
            let (out, _) = merge_with(&refs, options).map_err(text)?;
            let signed = out.invalidates_signatures();
            (vec![(String::new(), out)], signed)
        }
        Job::Ranges(source, _) | Job::Every(source, _) | Job::Bookmarks(source, _) => {
            let doc = open(source)?;
            let name = stem(source);
            let parts = match job {
                Job::Ranges(_, r) => split_ranges(&doc, &name, r),
                Job::Every(_, n) => split_every(&doc, &name, *n),
                Job::Bookmarks(_, depth) => split_by_bookmarks(&doc, &name, *depth),
                Job::Merge { .. } => Err(PageError::BadArgument),
            }
            .map_err(text)?;
            (parts, doc.invalidates_signatures())
        }
    };
    let outputs = docs
        .into_iter()
        .map(|(name, doc)| {
            let bytes = doc.into_bytes().map_err(text)?;
            page_view::document(std::sync::Arc::new(bytes.clone())).map_err(|_| BROKEN_TEXT)?;
            Ok((name, bytes))
        })
        .collect::<Result<_, &'static str>>()?;
    Ok(Built {
        outputs,
        breaks_signature,
    })
}

/// 分割の結果を `dir` に書く。1つでも同名があれば何も書かず、途中で失敗したら書いた分を消す。
pub fn write_all(dir: &Path, outputs: &[(String, Vec<u8>)]) -> Result<(), &'static str> {
    if outputs.iter().any(|(n, _)| dir.join(n).exists()) {
        return Err(EXISTS_TEXT);
    }
    for (i, (name, bytes)) in outputs.iter().enumerate() {
        if let Err(e) = write_new(&dir.join(name), bytes) {
            for (done, _) in &outputs[..i] {
                let _ = ppew_ui::files::remove_file(dir.join(done));
            }
            return Err(e);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;

//! 注釈のまとめ（UX-14）: ページ順・色ごとの並び、色の意味、引いた文、.docx への書き出し。
//! ここはウィンドウなしでテストできる形。画面は `view`。元の PDF は変えない。

use std::path::Path;

use ppew_pdfcore::model::{Change, Entry};
use ppew_pdfcore::save::{Annotation, AnnotationKind, Geometry};
use ppew_pdfcore::text_edit::TextLine;
use ppew_wml::model::{Block, Document, Paragraph, Run};

use crate::annotate_ui::{self, PALETTE, PageGeom};

mod view;
pub use view::Ui;

/// 色に付けられる意味（番号 0 は「意味なし」）。
pub const MEANINGS: [&str; 4] = ["", "大事", "注意", "する事"];
/// 色（`PALETTE` の番号）ごとの意味の番号。
pub type Meanings = [usize; PALETTE.len()];
const FILE: &str = "colors.txt";

/// 一覧の1件。
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// `model.annotations` の番号。
    pub index: usize,
    pub page: usize,
    /// 一番近い色（`PALETTE` の番号）。
    pub color: usize,
    pub kind: &'static str,
    pub memo: String,
    /// 引いた行（表示の pt）。マーカー・下線・取り消し線だけ。
    pub rows: Vec<[f32; 4]>,
    pub quote: String,
}

pub fn color_index(c: [f32; 3]) -> usize {
    let far = |p: [f32; 3]| (0..3).map(|i| (p[i] - c[i]).powi(2)).sum::<f32>();
    (0..PALETTE.len())
        .min_by(|&a, &b| far(PALETTE[a].1).total_cmp(&far(PALETTE[b].1)))
        .unwrap_or(0)
}

/// 消していない注釈を、ページ順・ページ内は上から左の順で。
pub fn items(anns: &[Entry<Annotation>], geom: impl Fn(usize) -> PageGeom) -> Vec<Item> {
    let mut out: Vec<([f32; 4], Item)> = anns
        .iter()
        .enumerate()
        .filter(|(_, e)| e.change != Change::Deleted)
        .map(|(index, e)| {
            let a = &e.value;
            let g = geom(a.page);
            let at = g.rect_to_display(a.rect);
            let markup = matches!(
                a.kind,
                AnnotationKind::Highlight | AnnotationKind::Underline | AnnotationKind::StrikeOut
            );
            let rows = match &a.geometry {
                _ if !markup => Vec::new(),
                Geometry::Lines(l) => l.iter().map(|r| g.rect_to_display(*r)).collect(),
                _ => vec![at],
            };
            let item = Item {
                index,
                page: a.page,
                color: color_index(a.color),
                kind: annotate_ui::kind_label(a),
                memo: a.contents.trim().to_string(),
                rows,
                quote: String::new(),
            };
            (at, item)
        })
        .collect();
    out.sort_by(|(a, x), (b, y)| {
        (x.page.cmp(&y.page))
            .then(a[1].total_cmp(&b[1]))
            .then(a[0].total_cmp(&b[0]))
    });
    out.into_iter().map(|(_, i)| i).collect()
}

/// 引いた行に中心が入る文字。行のつなぎ目は、欧文どうしのときだけ空白を入れる。
pub fn quote(rows: &[[f32; 4]], lines: &[TextLine]) -> String {
    let mut out = String::new();
    for r in rows {
        let [x0, y0, x1, y1] = r.map(f64::from);
        for l in lines {
            let mid = l.baseline - 0.3 * l.font_size;
            if mid < y0 || mid > y1 {
                continue;
            }
            let part: String = l
                .text
                .chars()
                .zip(crate::text_select::cells(l))
                .filter(|(_, (a, b))| (x0..=x1).contains(&((a + b) / 2.0)))
                .map(|(c, _)| c)
                .collect();
            let part = part.trim();
            if out.ends_with(|c: char| c.is_ascii()) && part.starts_with(|c: char| c.is_ascii()) {
                out.push(' ');
            }
            out.push_str(part);
        }
    }
    out
}

/// 出す順の番号（`items` の中の位置）。`by_color` は色ごと（色の中はページ順のまま）。
pub fn visible(items: &[Item], by_color: bool, only: Option<usize>) -> Vec<usize> {
    let mut v: Vec<usize> = (0..items.len())
        .filter(|&i| only.is_none_or(|c| items[i].color == c))
        .collect();
    if by_color {
        v.sort_by_key(|&i| items[i].color);
    }
    v
}

/// 色の名前と、付いていれば意味。
pub fn color_label(color: usize, m: &Meanings) -> String {
    let name = PALETTE[color].0;
    match m[color] {
        0 => name.to_string(),
        k => format!("{}（{name}）", MEANINGS[k]),
    }
}

/// 色の意味をアプリの設定フォルダから読む。無ければ全部「意味なし」。
pub fn load_meanings(dir: &Path) -> Meanings {
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap_or_default();
    let mut m = Meanings::default();
    for (color, meaning) in text.lines().filter_map(|l| l.split_once('=')) {
        if let Some(c) = PALETTE.iter().position(|(n, _)| *n == color)
            && let Some(k) = MEANINGS.iter().position(|n| *n == meaning)
        {
            m[c] = k;
        }
    }
    m
}

pub fn save_meanings(dir: &Path, m: &Meanings) -> std::io::Result<()> {
    let text: String = (0..PALETTE.len())
        .filter(|&c| m[c] != 0)
        .map(|c| format!("{}={}\n", PALETTE[c].0, MEANINGS[m[c]]))
        .collect();
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(FILE), text)
}

fn para(style: Option<&str>, text: String, bold: bool) -> Block {
    Block::Paragraph(Paragraph {
        style_id: style.map(String::from),
        runs: vec![Run {
            text,
            bold,
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    })
}

/// まとめの .docx。`picked` はこの順で書く。`by_color` なら色ごとに見出しを入れる。
pub fn docx(
    title: &str,
    picked: &[&Item],
    by_color: bool,
    m: &Meanings,
) -> Result<Vec<u8>, &'static str> {
    let mut body = vec![para(Some("Heading1"), title.to_string(), false)];
    let mut last = None;
    for it in picked {
        if by_color && last != Some(it.color) {
            last = Some(it.color);
            body.push(para(Some("Heading2"), color_label(it.color, m), false));
        }
        let head = format!(
            "{}ページ　{}・{}",
            it.page + 1,
            color_label(it.color, m),
            it.kind
        );
        body.push(para(None, head, true));
        if !it.quote.is_empty() {
            body.push(para(None, format!("「{}」", it.quote), false));
        }
        for (i, line) in it.memo.lines().enumerate() {
            let lead = if i == 0 { "メモ: " } else { "" };
            body.push(para(None, format!("{lead}{line}"), false));
        }
    }
    let mut doc = Document::new_blank();
    doc.body = body;
    ppew_wml::save::save_new(&doc).map_err(|_| "Word の文書を作れませんでした")
}

#[cfg(test)]
mod tests;

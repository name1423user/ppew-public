//! UX-03「つながった数字」（D-167）の画面に依らない部分。元の表を読むのは、利用者が
//! 「元の表と比べる」を押した時だけ。勝手には書き換えない。

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use ppew_core::edit::{Op, ShapeAddr};
use ppew_core::links::Link;
use ppew_core::model::{Presentation, Shape, ShapeKind};
use ppew_core::search::{self, Hit, Place};

/// 古くなった数字 1 件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stale {
    /// 一覧（`links`）の番号。
    pub link: usize,
    /// 元の表のいまの文字。`None` は元の表・シート・セルが読めない。
    pub now: Option<String>,
}

/// 文書のどこか（スライドの部品名と図形の番号）。
pub fn place(presentation: &Presentation, addr: &ShapeAddr) -> Option<String> {
    let slide = presentation.slides.get(addr.slide)?;
    let shape = shape_at(&slide.shapes, &addr.path)?;
    Some(format!("{}#{}", slide.source.part, shape.id))
}

fn shape_at<'a>(shapes: &'a [Shape], path: &[usize]) -> Option<&'a Shape> {
    let (first, rest) = path.split_first()?;
    let shape = shapes.get(*first)?;
    match &shape.kind {
        _ if rest.is_empty() => Some(shape),
        ShapeKind::Group { children, .. } => shape_at(children, rest),
        _ => None,
    }
}

/// つながりの数字が、いま文書にある場所。`100` が `1000` の中に当たらないようにする。
pub fn find_in(presentation: &Presentation, link: &Link) -> Option<Hit> {
    let digit = |c: char| c.is_ascii_digit() || c == '.' || c == ',';
    search::find(presentation, &link.value)
        .into_iter()
        .find(|hit| {
            let Place::Text { target, paragraph } = &hit.place else {
                return false;
            };
            if !hit.editable || place(presentation, &target.shape).as_ref() != Some(&link.place) {
                return false;
            }
            let text = ppew_core::edit::text_body(presentation, target)
                .and_then(|b| b.paragraphs.get(*paragraph))
                .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>())
                .unwrap_or_default();
            text.get(hit.range.clone()) == Some(link.value.as_str())
                && !text[..hit.range.start].ends_with(digit)
                && !text[hit.range.end..].starts_with(|c: char| c.is_ascii_digit())
        })
}

/// 文書に残っているつながりだけ（保存の前に、消した数字の分を落とす）。
pub fn present(presentation: &Presentation, links: &[Link]) -> Vec<Link> {
    links
        .iter()
        .filter(|l| find_in(presentation, l).is_some())
        .cloned()
        .collect()
}

/// 元の表の場所。覚えた相対パス、無ければ文書と同じフォルダの同じ名前。
pub fn source_path(document: &Path, link: &Link) -> Option<PathBuf> {
    let dir = document.parent()?;
    let exact = dir.join(&link.file);
    if exact.is_file() {
        return Some(exact);
    }
    let same_name = dir.join(Path::new(&link.file).file_name()?);
    same_name.is_file().then_some(same_name)
}

/// Sheets と同じ上限・同じスタック（D-083）で表を開く。CSV は Sheets と同じ読み方。
fn open_table(path: &Path) -> Option<ppew_sml::Workbook> {
    let max = ppew_core::package::Limits::default().max_total_size;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(max.saturating_add(1)).read_to_end(&mut bytes))
        .ok()?;
    if bytes.len() as u64 > max {
        return None;
    }
    let csv = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("csv"));
    ppew_sml::on_calc_stack(|| {
        if csv {
            ppew_sml::open_csv_bytes(&bytes, &Default::default())
                .map(|(book, _)| book)
                .ok()
        } else {
            ppew_sml::open_bytes(&bytes).ok()
        }
    })
    .ok()
    .flatten()
}

/// 文書にある数字のうち、元の表と違う（か読めない）もの。表を読むので裏の仕事で呼ぶ。
pub fn check(document: &Path, presentation: &Presentation, links: &[Link]) -> Vec<Stale> {
    let mut books: HashMap<PathBuf, Option<ppew_sml::Workbook>> = HashMap::new();
    let mut read = |link: &Link| -> Option<String> {
        let path = source_path(document, link)?;
        let book = books
            .entry(path.clone())
            .or_insert_with(|| open_table(&path));
        let book = book.as_ref()?;
        let sheet = book.sheet_names().iter().position(|n| *n == link.sheet)?;
        let (row, col) = ppew_core::links::parse_cell(&link.cell)?;
        Some(
            book.cell_text(u32::try_from(sheet).ok()?, row, col)
                .trim()
                .to_owned(),
        )
    };
    links
        .iter()
        .enumerate()
        .filter(|(_, l)| find_in(presentation, l).is_some())
        .filter_map(|(i, l)| {
            let now = read(l);
            (now.as_ref() != Some(&l.value)).then_some(Stale { link: i, now })
        })
        .collect()
}

/// 1 件を新しい数字にする操作と、足すつながり。古いつながりは残すので、元に戻しても追える。
pub fn update(presentation: &Presentation, link: &Link, now: &str) -> Option<(Op, Link)> {
    if now.is_empty() {
        return None;
    }
    let hit = find_in(presentation, link)?;
    let op = search::replace_op(presentation, &hit, now).ok()?;
    Some((
        op,
        Link {
            value: now.to_owned(),
            ..link.clone()
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::edit::History;
    use ppew_core::model::{Geometry, Paragraph, Run, Slide, SourceRef, TextBody, Transform};

    fn pres(text: &str) -> Presentation {
        let shape = Shape {
            id: 7,
            name: String::new(),
            transform: Transform::default(),
            kind: ShapeKind::Geometry(Geometry {
                text: Some(TextBody {
                    paragraphs: vec![Paragraph {
                        runs: vec![Run {
                            text: text.into(),
                            ..Run::default()
                        }],
                        ..Paragraph::default()
                    }],
                    ..TextBody::default()
                }),
                ..Geometry::default()
            }),
            source: SourceRef::default(),
            inherited: false,
            hyperlink: None,
            placeholder: None,
        };
        Presentation {
            slides: vec![Slide {
                shapes: vec![shape],
                ..Slide::default()
            }],
            ..Presentation::default()
        }
    }

    #[test]
    fn finds_whole_numbers_and_updates_without_losing_the_old_link() {
        let mut p = pres("予算は100円（合計1000円）");
        let link = Link {
            file: "a.xlsx".into(),
            sheet: "s".into(),
            cell: "A1".into(),
            value: "100".into(),
            place: "#7".into(),
        };
        assert!(find_in(&pres("1000円"), &link).is_none());
        let (op, new) = update(&p, &link, "250").unwrap();
        let mut history = History::default();
        history.apply_group(&mut p, vec![op]).unwrap();
        let both = [link.clone(), new.clone()];
        assert_eq!(present(&p, &both), vec![new]);
        history.undo(&mut p).unwrap();
        assert_eq!(present(&p, &both), vec![link]);
    }

    #[test]
    fn check_reports_unreadable_source_and_writes_nothing() {
        let p = pres("100");
        let link = Link {
            file: "無い.xlsx".into(),
            sheet: "s".into(),
            cell: "A1".into(),
            value: "100".into(),
            place: "#7".into(),
        };
        let got = check(Path::new("/nowhere/a.pptx"), &p, &[link]);
        assert_eq!(got, vec![Stale { link: 0, now: None }]);
    }
}

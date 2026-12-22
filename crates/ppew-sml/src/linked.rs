//! UX-03「つながった数字」（D-167）の元の表を読む所。Slides と Writer が共用する。
//! 呼ぶのは利用者が「元の表と比べる」を押した時だけ。表には書かない。

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use ppew_core::links::Link;

use crate::Workbook;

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
pub fn open_table(path: &Path) -> Option<Workbook> {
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
    crate::on_calc_stack(|| {
        if csv {
            crate::open_csv_bytes(&bytes, &Default::default())
                .map(|(book, _)| book)
                .ok()
        } else {
            crate::open_bytes(&bytes).ok()
        }
    })
    .ok()
    .flatten()
}

/// 各つながりの、元の表のいまの文字（`links` と同じ順）。`None` は表・シート・セルが読めない。
/// 同じ表は1回だけ開く。時間がかかるので裏の仕事で呼ぶ。
pub fn current_values(document: &Path, links: &[Link]) -> Vec<Option<String>> {
    let mut books: HashMap<PathBuf, Option<Workbook>> = HashMap::new();
    links
        .iter()
        .map(|link| {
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
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_cell_next_to_the_document_or_nothing() {
        let dir = std::env::temp_dir().join(format!("ppew-sml-linked-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("t.csv"), "1,42\n").unwrap();
        let (book, _) = crate::open_csv_bytes(b"1,42\n", &Default::default()).unwrap();
        let link = |file: &str, cell: &str| Link {
            file: file.into(),
            sheet: book.sheet_names()[0].clone(),
            cell: cell.into(),
            value: "0".into(),
            place: String::new(),
        };
        let links = [
            link("t.csv", "B1"),
            link("moved/t.csv", "A1"),
            link("no.csv", "A1"),
        ];
        let got = current_values(&dir.join("doc.docx"), &links);
        assert_eq!(got, [Some("42".into()), Some("1".into()), None]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

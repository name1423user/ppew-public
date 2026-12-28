//! 1か所だけ変えて全体を書き直しても、触っていないページは変わらない（DC-2）。
//! ページの削除と文字の編集の後で、残りのページの内容の命令・回転・注釈の数を比べる。
//! 手元の PDF でも回す: `PPEW_UNCHANGED_DIR=<フォルダ> cargo test -p ppew-pdfcore --test unchanged`
//! （ページ番号とファイル名だけを出し、中身は出さない）。
#![allow(clippy::disallowed_methods)]

use std::path::{Path, PathBuf};

use lopdf::{Document, Object, ObjectId};
use ppew_pdfcore::load::{Limits, open_hayro, open_lopdf};
use ppew_pdfcore::pages::PageDoc;
use ppew_pdfcore::save::{SaveRequest, save_document};
use ppew_pdfcore::text_edit::{edit_block, page_text_blocks};

/// ページの見た目を決める中身（内容の命令・回転・注釈の数）。
fn page(doc: &Document, id: ObjectId) -> (Vec<u8>, i64, usize) {
    let content = doc.get_page_content(id);
    let mut node = doc.get_dictionary(id).ok();
    let mut rotate = 0;
    for _ in 0..32 {
        let Some(d) = node else { break };
        if let Ok(r) = d.get(b"Rotate").and_then(Object::as_i64) {
            rotate = r;
            break;
        }
        node = d
            .get(b"Parent")
            .and_then(Object::as_reference)
            .and_then(|p| doc.get_dictionary(p))
            .ok();
    }
    let annots = doc.get_page_annotations(id).map_or(0, |a| a.len());
    (content, rotate, annots)
}

fn pages(data: &[u8]) -> Option<Vec<(Vec<u8>, i64, usize)>> {
    let doc = open_lopdf(data, "", &Limits::default()).ok()?;
    Some(
        doc.get_pages()
            .into_values()
            .map(|id| page(&doc, id))
            .collect(),
    )
}

fn differing(a: &[(Vec<u8>, i64, usize)], b: &[(Vec<u8>, i64, usize)]) -> Vec<usize> {
    (0..a.len().min(b.len()))
        .filter(|&i| a[i] != b[i])
        .collect()
}

/// 失敗の理由。開けない・直せない（断る）ファイルは数えない。
fn check(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let data = std::fs::read(path).ok()?;
    let limits = Limits::default();
    let before = pages(&data)?;
    // 最初のページを消す
    if before.len() > 1
        && let Ok(mut doc) = PageDoc::open(&data, &limits)
        && doc.delete(&[0]).is_ok()
        && let Ok(saved) = save_document(SaveRequest::Pages(Box::new(doc)), &limits)
    {
        let Some(after) = pages(&saved.bytes) else {
            return Some(format!("{name}: 削除の後が開けない"));
        };
        if after.len() != before.len() - 1 {
            return Some(format!(
                "{name}: ページ数 {} → {}",
                before.len(),
                after.len()
            ));
        }
        // 消したページを指すリンクの注釈は外れるので、削除では注釈の数を見ない
        let diff: Vec<usize> = (0..after.len())
            .filter(|&i| (&before[i + 1].0, before[i + 1].1) != (&after[i].0, after[i].1))
            .collect();
        if !diff.is_empty() {
            return Some(format!("{name}: 削除で残りのページが変わる {diff:?}"));
        }
    }
    // 1ページ目の最初の文字のまとまりを直す
    let hayro = open_hayro(data.clone(), "", &limits).ok()?;
    let block = page_text_blocks(&hayro, 0, &limits)
        .ok()?
        .into_iter()
        .next()?;
    let edited = edit_block(&data, 0, &block, "Q", &limits).ok()?;
    let saved = save_document(SaveRequest::Text(&edited), &limits).ok()?;
    let Some(after) = pages(&saved.bytes) else {
        return Some(format!("{name}: 文字の編集の後が開けない"));
    };
    if after.len() != before.len() {
        return Some(format!(
            "{name}: 文字の編集でページ数 {} → {}",
            before.len(),
            after.len()
        ));
    }
    let diff: Vec<usize> = differing(&before, &after)
        .into_iter()
        .filter(|&i| i != 0)
        .collect();
    if !diff.is_empty() {
        return Some(format!("{name}: 文字の編集でほかのページが変わる {diff:?}"));
    }
    None
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pdf")) {
            out.push(p);
        }
    }
}

#[test]
fn rewriting_keeps_untouched_pages() {
    let Some(dir) = std::env::var_os("PPEW_UNCHANGED_DIR") else {
        // 手本に PDF は無いので、テストの中で組んだ PDF は page_ops と text_edit が見る
        return;
    };
    let mut list = Vec::new();
    files(Path::new(&dir), &mut list);
    list.sort();
    let failed: Vec<String> = list
        .iter()
        .filter_map(|p| {
            eprintln!("{}", p.display());
            check(p)
        })
        .collect();
    assert!(
        failed.is_empty(),
        "{}/{} 件\n{}",
        failed.len(),
        list.len(),
        failed.join("\n")
    );
}

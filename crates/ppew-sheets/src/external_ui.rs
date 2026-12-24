//! AC-010: 「外部参照を更新」。確認してから相手のブックを読み、値を取り直す。

use crate::sheet_view::Book;
use crate::{Phase, SheetsApp};
use gpui::{Context, PromptButton, PromptLevel, Window};
use std::path::{Path, PathBuf};

const NONE: &str = "読み直せる外部参照はありません";

impl Book {
    /// 読む相手（`[1]` が先頭）。相対の場所はこの本のフォルダから。読まない先は `None`。
    pub(crate) fn external_sources(&self) -> Result<Vec<Option<PathBuf>>, String> {
        let (Some(doc), Some(file)) = (self.doc.as_ref(), self.file.as_ref()) else {
            return Err(NONE.into());
        };
        let Some(original) = doc.original.as_ref() else {
            return Err(NONE.into());
        };
        if self.reader || doc.broken || doc.wb.external_ref_cells().is_empty() {
            return Err(NONE.into());
        }
        let dir = file.path.parent().unwrap_or(Path::new("."));
        let sources: Vec<_> = ppew_sml::external_links(original)
            .into_iter()
            .map(|t| t.map(|t| dir.join(t)))
            .collect();
        if sources.iter().all(Option::is_none) {
            return Err(NONE.into());
        }
        Ok(sources)
    }

    /// `sources` を読んで値を取り直し、知らせの文を返す。
    // shortcut: 画面のスレッドで読む。大きい相手で固まるようになったら裏のスレッドへ
    pub(crate) fn refresh_external(&mut self, sources: &[Option<PathBuf>]) -> String {
        self.leave_field();
        let mut failed = Vec::new();
        let books: Vec<_> = sources
            .iter()
            .map(|p| {
                let p = p.as_ref()?;
                let book = read(p);
                if book.is_none() {
                    failed.push(name(p));
                }
                book
            })
            .collect();
        let Some(doc) = self.doc.as_mut() else {
            return NONE.into();
        };
        let Ok(n) = doc.wb.refresh_external(&books) else {
            doc.broken = true;
            return ppew_sml::CALC_BROKEN_MSG.into();
        };
        if n > 0 {
            self.changed(&[]);
        }
        let mut message = format!("外部参照を更新しました（値が変わったセル: {n}）");
        if !failed.is_empty() {
            message += &format!("。読めなかったファイル: {}", failed.join("、"));
        }
        message
    }
}

fn name(p: &Path) -> String {
    p.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// 普通のファイルだけを上限つきで読む（`guard` の上限は `open_bytes` が掛ける）。
fn read(path: &Path) -> Option<ppew_sml::Workbook> {
    use std::io::Read;
    let max = ppew_core::package::Limits::default().max_total_size;
    if !std::fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(max.saturating_add(1)).read_to_end(&mut bytes))
        .ok()?;
    if bytes.len() as u64 > max {
        return None;
    }
    ppew_sml::on_calc_stack(|| ppew_sml::open_bytes(&bytes).ok())
        .ok()
        .flatten()
}

impl SheetsApp {
    // mutants: untested — 確認の画面の配線。読む先と取り直しは Book でテスト済み
    pub(crate) fn ask_refresh_external(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        let sources = match b.external_sources() {
            Ok(s) => s,
            Err(why) => {
                b.notice = Some(why);
                cx.notify();
                return;
            }
        };
        let detail = sources
            .iter()
            .flatten()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let answer = window.prompt(
            PromptLevel::Info,
            "次のファイルを読んで、外部参照を更新しますか？",
            Some(&detail),
            &[PromptButton::ok("更新"), PromptButton::cancel("キャンセル")],
            cx,
        );
        cx.spawn(async move |view, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = view.update(cx, |v, cx| {
                if let Phase::Ready(b) = &mut v.phase {
                    b.notice = Some(b.refresh_external(&sources));
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_refresh_reads_the_linked_book() {
        let dir = std::env::temp_dir().join(format!("ppew-external-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 見本の相手は `/other.xlsx`。読めないことと、読めたときの両方を確かめる
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/calc_special.xlsx");
        let path = dir.join("book.xlsx");
        std::fs::copy(fixture, &path).unwrap();
        let (grids, w, f, prints, doc) = crate::sheet_view::load(&path).unwrap();
        let sheets = grids
            .into_iter()
            .map(|(n, g)| (n, Box::new(g) as Box<dyn crate::grid::CellSource>))
            .collect();
        let mut b = Book::from_parts(sheets, &w, f, prints, Some(doc)).unwrap();
        b.file = Some(crate::autosave::OpenFile::new(
            path.clone(),
            None,
            true,
            None,
        ));
        // Windows では本のあるドライブ名が付くので、期待値も本のフォルダから作る。
        #[allow(clippy::join_absolute_paths)]
        let want = dir.join("/other.xlsx");
        assert_eq!(b.external_sources().unwrap(), [Some(want)]);
        let missing = b.refresh_external(&[Some(dir.join("none.xlsx"))]);
        assert!(
            missing.contains("読めなかったファイル: none.xlsx"),
            "{missing}"
        );
        let mut other = ppew_sml::new_workbook().unwrap();
        other.set_input(0, 1, 1, "7").unwrap();
        let other_path = dir.join("other.xlsx");
        std::fs::write(&other_path, ppew_sml::save_xlsx_new(&other).unwrap()).unwrap();
        let done = b.refresh_external(&[Some(other_path)]);
        assert_eq!(done, "外部参照を更新しました（値が変わったセル: 1）");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

//! PNG の書き出し（WR-M5-5、ページごと）。PDF 書き出しと同じ描画命令から PDF を作り、ppew-pdfcore の描画で画像にする（D-166）。

use std::io::Write;
use std::path::{Path, PathBuf};

use hayro::vello_cpu::Pixmap;
use ppew_core::display_list::DisplayList;
use ppew_core::image::MAX_IMAGE_PIXELS;
use ppew_core::pdf::render_pdf;
use ppew_pdfcore::load::{Limits, open_hayro};
use ppew_pdfcore::render::{page_size, render_page};
use ppew_ui::files::{Saved, Stamp, keep_before_overwrite, write_unless_changed};

use crate::autosave::backup_dir;

pub const MSG_FAILED: &str = "PNG に書き出せませんでした";
/// 一度に書き出すページ数の上限。
pub const MAX_PAGES: usize = 500;
/// 画像の1辺の上限（px）。大きい用紙は、この長さに収まるまで解像度を下げる。
const MAX_SIDE: f32 = 4096.0;
/// 150 dpi。
const SCALE: f32 = 150.0 / 72.0;

/// 書き出し先。1ページなら `path` そのもの、2ページ以上は `名前-1.png`…。
fn targets(path: &Path, pages: usize) -> Vec<PathBuf> {
    if pages == 1 {
        return vec![path.to_path_buf()];
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    (1..=pages)
        .map(|i| path.with_file_name(format!("{stem}-{i}.png")))
        .collect()
}

/// 全ページを書き、書いた名前を返す。`confirmed` は選択画面で上書きを確かめた名前で、
/// それ以外の今あるファイルは上書きしない。途中で失敗したら、今回新しく作った分は消す。
pub fn export(
    lists: &[DisplayList],
    path: &Path,
    confirmed: &Path,
) -> Result<Vec<PathBuf>, String> {
    let fail = |why: &dyn std::fmt::Display| format!("{MSG_FAILED}（{why}）");
    if lists.len() > MAX_PAGES {
        return Err(fail(&format!("{MAX_PAGES} ページまでです")));
    }
    let out = targets(path, lists.len());
    if let Some(p) = out.iter().find(|p| *p != confirmed && p.exists()) {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        return Err(fail(&format!(
            "同じ名前のファイルがあります: {name}。別の名前を選んでください"
        )));
    }
    // 自分で作った PDF なので、画像の上限は画面に描ける画像（`drawable`）に合わせる。
    let limits = Limits {
        max_image_pixels: MAX_IMAGE_PIXELS,
        ..Default::default()
    };
    let pdf = render_pdf(lists).map_err(|e| fail(&e))?;
    let pdf = open_hayro(pdf, "", &limits).map_err(|e| fail(&e))?;
    let mut made = vec![];
    let result = out.iter().enumerate().try_for_each(|(i, target)| {
        let (w, h) = page_size(&pdf, i, 1.0).map_err(|e| fail(&e))?;
        let scale = SCALE.min(MAX_SIDE / w.max(h) as f32);
        let page = render_page(&pdf, i, scale, &limits).map_err(|e| fail(&e))?;
        let (Ok(w), Ok(h)) = (u16::try_from(page.width), u16::try_from(page.height)) else {
            return Err(fail(&"ページが大きすぎます"));
        };
        let mut pixmap = Pixmap::new(w, h);
        // 背景は不透明の白なので、乗算済みアルファとそのままの値は同じ。
        let buf = pixmap.data_as_u8_slice_mut();
        if buf.len() != page.rgba.len() {
            return Err(fail(&"描画の大きさが合いません"));
        }
        buf.copy_from_slice(&page.rgba);
        let png = pixmap.into_png().map_err(|e| fail(&e))?;
        let new = !target.exists();
        let known = Stamp::read(target);
        keep_before_overwrite(backup_dir().as_deref(), target, "writer", "png")
            .map_err(|e| fail(&e))?;
        match write_unless_changed(target, known, ppew_ui::files::Existing::BackedUp, |f| {
            f.write_all(&png)
        }) {
            Ok(Saved::Done(_)) => {
                if new {
                    made.push(target.clone());
                }
                Ok(())
            }
            Ok(Saved::External(_)) => Err(fail(&"書き出し先が変わりました")),
            Err(e) => Err(fail(&e)),
        }
    });
    if let Err(e) = result {
        for p in made {
            let _ = ppew_ui::files::remove_file(p);
        }
        return Err(e);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page_view::PageView;
    use ppew_wml::revisions::RevisionView;

    fn lists(text: &str) -> Vec<DisplayList> {
        let mut t = crate::text_input::TextInput::new_blank();
        t.insert(text);
        let view = PageView::new(t.editor().document(), RevisionView::AllMarkup);
        (0..view.page_count())
            .filter_map(|i| view.page(i))
            .collect()
    }

    #[test]
    fn writes_one_png_per_page_and_keeps_existing_files() {
        let d = std::env::temp_dir().join(format!("ppew-writer-png-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("dir");
        let one = lists("PNG の確認");
        let out = d.join("a.png");
        assert_eq!(
            export(&one, &out, &out).expect("1ページ"),
            std::slice::from_ref(&out)
        );
        let png = std::fs::read(&out).expect("read");
        assert!(png.starts_with(b"\x89PNG"));
        // A4 を 150 dpi で（595×842 pt の切り上げ）。
        let (w, h) = ppew_core::image::image_pixels(&png).expect("size");
        assert!(
            (1240..=1243).contains(&w) && (1754..=1756).contains(&h),
            "{w}x{h}"
        );
        // 文字が描かれている（真っ白ではない大きさ）。
        let blank = d.join("blank.png");
        export(&lists(""), &blank, &blank).expect("blank");
        assert!(png.len() > std::fs::read(&blank).expect("read").len());

        let two = [one[0].clone(), one[0].clone()];
        let out = d.join("b.png");
        let names = export(&two, &out, &out).expect("2ページ");
        assert_eq!(names, [d.join("b-1.png"), d.join("b-2.png")]);
        assert!(!out.exists());
        std::fs::remove_file(&names[0]).expect("rm");
        // 2枚目が残っているので、何も書かずに断る。
        assert!(export(&two, &out, &out).is_err());
        assert!(!names[0].exists());
        // 名前を足した先（確かめていない名前）は上書きしない。
        assert!(export(&one, &d.join("a.png"), &d.join("a")).is_err());
        assert!(export(&vec![one[0].clone(); MAX_PAGES + 1], &out, &out).is_err());
        std::fs::remove_dir_all(&d).expect("rm");
    }
}

//! 署名が無効になる前の確認の「写しを作って続ける」。元のファイルは変えず、写しを開いて操作を続ける。
// mutants: untested — 確認の窓と非同期の結線（写しの名前はテスト済み、道は window_tests）

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{AsyncWindowContext, PromptButton, PromptLevel, WeakEntity};
use ppew_ui::files::{Stamp, Watcher};

use crate::page_list::{SIGNED_TITLE, write_new};
use crate::{PdfApp, settings, ui_layout};

const COPY_NOTE: &str = "写しを作って続けると、元のファイルと署名はそのまま残ります。";

/// 確認のボタン（並びが答えの番号）。
fn signed_buttons() -> [PromptButton; 3] {
    [
        PromptButton::ok("写しを作って続ける"),
        PromptButton::new("元のファイルで続ける"),
        PromptButton::cancel("キャンセル"),
    ]
}

/// 確認の答え。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Signed {
    Copy,
    Original,
    Cancel,
}

impl Signed {
    fn from_answer(a: Option<usize>) -> Self {
        match a {
            Some(0) => Self::Copy,
            Some(1) => Self::Original,
            _ => Self::Cancel,
        }
    }
}

/// まだ無い写しの名前（`名前 の写し.pdf`、`名前 の写し 2.pdf` …）。
pub(crate) fn copy_path(path: &Path) -> PathBuf {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = |n: u32| match n {
        1 => format!("{stem} の写し.pdf"),
        n => format!("{stem} の写し {n}.pdf"),
    };
    // shortcut: 1000 個あれば最後の名前を返し、`write_new` が上書きを断る。
    (1..=1000)
        .map(|n| path.with_file_name(name(n)))
        .find(|p| !p.exists())
        .unwrap_or_else(|| path.with_file_name(name(1000)))
}

/// 署名が無効になる操作の前に聞き、書く先と控えを取るかを返す。やめる（写しを作れなかったを含む）は `None`。
/// `data` はいまのファイルの中身。写しを選んだら、画面は写しを開いた形になる（中身は同じ）。
pub(crate) async fn ask_signed(
    app: &WeakEntity<PdfApp>,
    cx: &mut AsyncWindowContext,
    detail: &'static str,
    path: PathBuf,
    data: Arc<Vec<u8>>,
    backup: bool,
) -> Option<(PathBuf, bool)> {
    let detail = format!("{detail}{COPY_NOTE}");
    let answer = app
        .update_in(cx, |_, window, cx| {
            window.prompt(
                PromptLevel::Warning,
                SIGNED_TITLE,
                Some(&detail),
                &signed_buttons(),
                cx,
            )
        })
        .ok()?;
    match Signed::from_answer(answer.await.ok()) {
        Signed::Cancel => None,
        Signed::Original => Some((path, backup)),
        Signed::Copy => {
            let dest = copy_path(&path);
            let to = dest.clone();
            let written = cx
                .background_executor()
                .spawn(async move { write_new(&to, &data) })
                .await;
            app.update_in(cx, |app, window, cx| {
                if let Err(t) = written {
                    app.error = Some(t);
                    cx.notify();
                    return None;
                }
                window.set_window_title(&ui_layout::window_title(Some(&dest)));
                if let Some(dir) = &app.settings_dir {
                    settings::add_recent(dir, &dest);
                    app.recent = settings::recent(dir);
                }
                app.watcher = Watcher::new(Stamp::read(&dest));
                app.base_dir = dest.parent().map(PathBuf::from);
                app.path = Some(dest.clone());
                app.saved_password = false;
                // 写しは今作ったばかりで、元が控えの役をする。
                app.backed_up = true;
                cx.notify();
                Some((dest, false))
            })
            .ok()
            .flatten()
        }
    }
}

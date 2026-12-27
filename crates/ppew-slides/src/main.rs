//! PPEW Slides の入口。引数なしなら起動画面、あれば編集画面で開く（PLAN M1-T04, M2-T03）。
//!
//! 開き方: コマンドライン引数のパス（`--show` を付けると開いたらすぐ発表を始める。PowerPoint の `/s` に当たる）、または OS の「ファイルを開く」（macOS の Finder のダブルクリック）。
//! 読み込みと配置は裏のスレッドで行い、1枚目ができたらすぐ描く。残りは後から順に配置する。
#![cfg_attr(test, allow(clippy::disallowed_methods))]
// 配布版を Windows でダブルクリックしたとき、黒いコンソール窓を出さない。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use ppew_ui::theme;
#[cfg(test)]
#[path = "../../ppew-ui/testkit/window.rs"]
mod testkit;
mod viewer;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{App, AsyncApp, Bounds, WindowBounds, WindowOptions, prelude::*, px, size};

/// OS から開く要求が来たときの受け口。起動が終わる前に来た分は `pending` に溜める。
#[derive(Default)]
struct OpenQueue {
    cx: Option<AsyncApp>,
    pending: Vec<PathBuf>,
}

fn open_window(path: Option<PathBuf>, present: bool, cx: &mut App) {
    // 画面より大きく開かない（狭い画面では右パネルが畳まれた状態で始まる）。
    let screen = cx.primary_display().map(|d| d.visible_bounds().size);
    let w = screen.map_or(px(1280.), |s| s.width.min(px(1280.)));
    let h = screen.map_or(px(800.), |s| s.height.min(px(800.)));
    let bounds = Bounds::centered(None, size(w, h), cx);
    let title = path
        .as_ref()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "PPEW Slides".into());
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(ppew_ui::shell::titlebar_options(title)),
            ..Default::default()
        },
        |window, cx| {
            cx.new(|cx| {
                viewer::Viewer::watch_close(window, cx);
                viewer::Viewer::new(path, present, window, cx)
            })
        },
    );
    if let Err(error) = opened {
        eprintln!("ウィンドウを開けませんでした: {error:#}");
    }
}

fn main() {
    ppew_ui::crash::install_panic_hook(ppew_slides::ui::recent::app_dir());
    let queue = Rc::new(RefCell::new(OpenQueue::default()));
    let app = gpui_platform::application();
    let q = queue.clone();
    app.on_open_urls(move |urls| {
        let paths: Vec<PathBuf> = urls
            .iter()
            .filter_map(|u| ppew_slides::open::path_from_url(u))
            .collect();
        let mut q = q.borrow_mut();
        match q.cx.clone() {
            // 呼び出し元がアプリを借りている最中かもしれないので、次の機会に開く。
            Some(cx) => cx
                .spawn(async move |cx| {
                    cx.update(|cx| {
                        paths
                            .into_iter()
                            .for_each(|p| open_window(Some(p), false, cx))
                    })
                })
                .detach(),
            None => q.pending.extend(paths),
        }
    });
    // 30日より古い控えを消す（SPEC 6章）。起動を待たせないよう裏で。
    std::thread::spawn(|| {
        let Some(dir) = ppew_slides::autosave::backup_dir() else {
            return;
        };
        if let Err(e) = ppew_slides::autosave::prune_expired(&dir, std::time::SystemTime::now())
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("古い控えを消せませんでした: {e}");
        }
    });
    app.run(move |cx: &mut App| {
        let ts = cx.text_system().clone();
        std::thread::spawn(move || ppew_slides::canvas::paint::prepare_fonts(&ts));
        let (mut paths, present) = ppew_slides::open::parse_args(std::env::args_os().skip(1));
        {
            let mut q = queue.borrow_mut();
            q.cx = Some(cx.to_async());
            paths.append(&mut q.pending);
        }
        viewer::set_app_menus(cx);
        ppew_ui::mirror::start(
            ppew_slides::autosave::backup_dir(),
            ppew_ui::theme::SLIDES,
            ppew_ui::mirror::opens,
            cx,
        );
        if paths.is_empty() {
            open_window(None, false, cx);
        }
        for p in paths {
            open_window(Some(p), present, cx);
        }
        // 最後のウィンドウを閉じたら終了する（窓なしで残ると開き直しても何も出ない）。
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}

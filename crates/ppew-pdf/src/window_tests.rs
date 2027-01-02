//! 本物の窓の道（クリック・キー・焦点・メニュー）を流すテスト。土台は ppew-ui の testkit（D-160）。

use std::path::PathBuf;
use std::time::Instant;

use crate::annotate_ui::Tool;
use crate::screen::ToolTab;
use crate::testkit::Win;
#[path = "../../ppew-pdfcore/tests/perf_fixture/mod.rs"]
mod perf_fixture;
use crate::{PdfApp, State, settings};

/// テストごとの空のフォルダ。
fn desk(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ppew-pdf-win-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 1ページの文書を開いた窓。覚えておくことは `dir` に置く。
fn opened(name: &str) -> (Win<PdfApp>, PathBuf) {
    let dir = desk(name);
    let path = dir.join("a.pdf");
    std::fs::write(&path, crate::page_view::tests::tiny_pdf()).unwrap();
    let settings_dir = dir.clone();
    let win = Win::open(1280., 800., move |_, cx| {
        let mut app = PdfApp::new(Some(path.clone()), cx);
        app.use_settings(settings_dir, Some(&path));
        app
    });
    assert!(win.read(|v| matches!(v.state, State::Ready(_))));
    (win, dir)
}

#[test]
fn window_start_screen_lists_recent_files() {
    let dir = desk("start");
    let path = dir.join("old.pdf");
    std::fs::write(&path, b"%PDF-1.4").unwrap();
    settings::add_recent(&dir, &path);
    let settings_dir = dir.clone();
    let mut win = Win::open(1280., 800., move |_, cx| {
        let mut app = PdfApp::new(None, cx);
        app.use_settings(settings_dir, None);
        app
    });
    for id in ["start-open", "start-merge", "recent-0"] {
        assert!(win.shown(id), "{id}");
    }
    win.press("start-merge");
    assert!(win.shown("merge-add"));
    win.keys("escape");
    assert!(!win.shown("merge-add"));
}

#[test]
fn window_sides_start_closed_and_are_remembered() {
    let (mut win, dir) = opened("sides");
    assert!(!win.shown("left-tab-0") && win.read(|v| !v.panels.right));
    win.press("toggle-left");
    win.press("toggle-right");
    assert!(win.shown("left-tab-0") && win.shown("page-row-0"));
    assert_eq!(settings::panels(&dir), (true, true));
    assert_eq!(settings::recent(&dir), vec![dir.join("a.pdf")]);
}

#[test]
fn window_tool_tabs_and_reader_mode() {
    let (mut win, _dir) = opened("tabs");
    win.press(&format!("annot-tool-{}", Tool::Square as usize));
    assert_eq!(win.read(|v| v.annot.tool), Some(Tool::Square));
    win.press("tool-select");
    assert_eq!(win.read(|v| v.annot.tool), None);
    win.press(&format!("annot-tool-{}", Tool::Stamp as usize));
    win.press("annot-stamp-1");
    assert_eq!(win.read(|v| v.annot.stamp), 1);
    win.press("tab-page");
    assert_eq!(win.read(|v| v.tool_tab), ToolTab::Page);
    assert!(win.shown("page-op-0") && win.shown("page-split") && win.shown("page-row-0"));
    assert_eq!(win.read(|v| v.annot.tool), None);
    win.press("tab-sign");
    assert!(win.shown("sign-cert-start") && win.shown("sign-register"));
    win.press("tab-text");
    assert!(win.read(|v| v.text.on));
    win.press("tab-ocr");
    assert!(win.read(|v| !v.text.on && v.ocr.open));
    win.press("mode-read");
    assert!(!win.shown("tab-annot") && win.shown("toggle-left") && win.shown("mode-0"));
    win.press("mode-edit");
    assert!(win.shown("tab-annot"));
}

#[test]
fn window_file_menu_palette_and_search_by_keys() {
    let (mut win, _dir) = opened("menu");
    win.press("tb-file");
    assert!(win.shown("fl-0") && win.shown("fr-0") && win.shown("fl-1") && win.shown("fl-3"));
    win.keys("escape");
    assert!(!win.shown("fl-0"));
    win.press("search-hint");
    assert!(win.read(|v| v.palette.is_some()));
    win.keys("escape");
    assert!(win.read(|v| v.palette.is_none()));
    win.keys("secondary-f");
    assert!(win.shown("search-field") && win.shown("search-next"));
}

#[test]
fn window_buttons_say_why_nothing_happened() {
    let (mut win, _dir) = opened("why");
    win.press("tab-form");
    win.press("form-prev");
    assert_eq!(
        win.read(|v| v.annot.status),
        Some("この PDF には記入できる欄がありません")
    );
    win.press("tab-page");
    // 何も選んでいないと、今のページは対象にしない。
    win.press("page-op-0");
    assert_eq!(
        win.read(|v| v.annot.status),
        Some(crate::page_list::NO_SELECTION_TEXT)
    );
    assert!(win.read(|v| !v.saving && v.pages.selected.is_empty()));
    win.press("page-card-0");
    win.press("page-op-2");
    assert_eq!(win.read(|v| v.annot.status), Some("先頭のページです"));
    win.press("page-op-3");
    assert_eq!(win.read(|v| v.annot.status), Some("最後のページです"));
}

#[test]
fn window_page_grid_selects_and_rotates() {
    let (mut win, dir) = opened("grid");
    win.press("tab-page");
    assert!(win.shown("page-card-0") && win.shown("page-row-0"));
    win.press("page-card-0");
    assert!(win.shown("sel-right") && win.shown("sel-delete"));
    assert!(win.read(|v| v.pages.selected.contains(&0)));
    win.press("sel-right");
    assert_eq!(win.read(|v| v.error), None);
    assert!(win.read(|v| v.pages.selected.contains(&0) && !v.saving));
    assert_ne!(
        std::fs::read(dir.join("a.pdf")).unwrap(),
        crate::page_view::tests::tiny_pdf()
    );
    win.press("tab-annot");
    assert!(!win.shown("page-card-0"));
}

#[test]
fn window_merge_shows_the_page_total_and_saves_to_the_field() {
    let (mut win, dir) = opened("merge");
    let path = dir.join("a.pdf");
    win.update(|v, w, cx| v.merge_open(w, cx));
    win.update(|v, _, cx| {
        if let Some(d) = &mut v.merge
            && let crate::merge_dialog::Kind::Merge { files, .. } = &mut d.kind
        {
            files.push(path.clone());
        }
        cx.notify();
    });
    assert_eq!(
        win.read(|v| v.merge.as_ref().and_then(|d| d.total_pages())),
        Some(2)
    );
    win.press("merge-run");
    assert!(win.read(|v| v.merge.is_none()), "保存して閉じる");
    assert!(dir.join("結合.pdf").exists());
    assert!(win.shown("open-merged"), "できた PDF を開くボタン");

    // 分割の「1-」は最後のページまで（ページ数はいまの文書から）。
    win.update(|v, w, cx| v.split_open(w, cx));
    win.typ("1-");
    assert!(win.read(|v| matches!(
        v.merge.as_ref().map(|d| d.job()),
        Some(Ok(crate::merge_dialog::Job::Ranges(_, r))) if r.len() == 1 && r[0] == (0..1)
    )));
}

/// 記入欄が2つ（うち1つは記入済み）の1ページの PDF。
fn form_pdf() -> Vec<u8> {
    let field = |name: &str, value: &str, y: u32| {
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T ({name}) /V ({value}) /Rect [20 {y} 200 {}] /DA (/Helv 10 Tf 0 g) >>",
            y + 20
        )
    };
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R 5 0 R] >> >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Annots [4 0 R 5 0 R] >>".to_string(),
        field("a", "old", 200),
        field("b", "", 100),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    let n = objs.len() + 1;
    out.extend(format!("xref\n0 {n}\n0000000000 65535 f \n").bytes());
    for o in offs {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {n} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes());
    out
}

#[test]
fn window_form_tint_clear_and_size_survive_save() {
    let dir = desk("form");
    let path = dir.join("f.pdf");
    std::fs::write(&path, form_pdf()).unwrap();
    let (settings_dir, p) = (dir.clone(), path.clone());
    let mut win = Win::open(1280., 800., move |_, cx| {
        let mut app = PdfApp::new(Some(p.clone()), cx);
        app.use_settings(settings_dir, Some(&p));
        app
    });
    win.press("toggle-right");
    win.press("tab-form");
    win.press("form-tint");
    assert!(win.read(|v| v.form.plain));
    win.press("form-clear");
    assert_eq!(win.read(|v| v.form.progress()), (0, 2));
    win.keys("secondary-z");
    assert_eq!(win.read(|v| v.form.progress()), (1, 2));
    win.press("tool-form");
    win.press("form-size+");
    assert_eq!(win.read(|v| v.form.text_size(0)), Some(11.0));
    win.keys("secondary-s");
    let data = std::fs::read(&path).unwrap();
    assert!(data.starts_with(&form_pdf()));
    let f = ppew_pdfcore::form::read_form(&data, &Default::default()).unwrap();
    assert_eq!(
        (f.fields[0].font_size, f.fields[0].value.as_str()),
        (11.0, "old")
    );
}

#[test]
fn window_floating_search_and_reader_bar() {
    let (mut win, _dir) = opened("find");
    win.keys("secondary-f");
    assert!(win.shown("search-field") && win.shown("search-close"));
    assert!(win.read(|v| !v.panels.left), "左の欄は開かない");
    win.keys("escape");
    assert!(!win.shown("search-field") && win.read(|v| !v.search.open));
    win.press("mode-read");
    assert!(win.shown("read-find") && win.shown("mode-2"));
    win.press("read-find");
    assert!(win.shown("search-field"));
    win.press("search-close");
    assert!(!win.shown("search-field"));
    assert!(!win.shown("signed-badge"));
}

#[test]
fn window_password_remember_is_off_until_chosen() {
    let (mut win, _dir) = opened("remember");
    win.update(|v, _, cx| {
        cx.notify();
        v.state = State::Locked {
            data: std::sync::Arc::new(Vec::new()),
            dialog: Box::default(),
        };
    });
    let remember = |v: &PdfApp| match &v.state {
        State::Locked { dialog, .. } => dialog.remember(),
        _ => false,
    };
    assert!(!win.read(remember));
    win.press("pw-remember");
    assert!(win.read(remember));
}

#[test]
fn window_annotation_memo_numbers_colors_and_list_survive_save() {
    let (mut win, dir) = opened("annot-panel");
    win.press("toggle-right");
    win.press(&format!("annot-tool-{}", Tool::Square as usize));
    let area = win.read(|v| v.canvas_bounds.get()).unwrap();
    // ページは 40×20 pt で、表示の上端近くの中央にある。
    let at =
        |dx: f32, y: f32| gpui::point(area.center().x + gpui::px(dx), area.origin.y + gpui::px(y));
    win.drag(at(-15., 17.), at(15., 27.));
    win.press("tool-select");
    assert!(win.shown("ann-row-0"));
    win.press("ann-row-0");
    assert_eq!(win.read(|v| v.annot.selected), Some(0));
    // 紺（PALETTE の 5 番目から数えて 6 個目）。
    win.press("ann-color-5");
    win.press("ann-memo");
    win.typ("ab");
    win.keys("enter");
    win.typ("c");
    win.keys("escape");
    win.press("ann-w-num");
    win.keys("backspace backspace backspace");
    win.typ("7");
    win.keys("enter");
    win.press("ann-o-num");
    win.keys("backspace backspace backspace");
    win.typ("40");
    // 確定せずに保存しても入る。
    win.keys("secondary-s");
    win.settle();
    let data = std::fs::read(dir.join("a.pdf")).unwrap();
    let limits = ppew_pdfcore::load::Limits::default();
    let saved = ppew_pdfcore::save::load_annotations(&data, &limits).unwrap();
    let a = &saved[0].value;
    assert_eq!(a.contents, "ab\nc");
    assert_eq!(a.color, [0.122, 0.247, 0.561]);
    let st = a.style.unwrap();
    assert_eq!((st.width, st.opacity), (7.0, 0.4));
    // 名前は PPEW_PDF_AUTHOR を指定したときだけ書く。
    assert_eq!(
        a.author,
        std::env::var("PPEW_PDF_AUTHOR").unwrap_or_default()
    );
    assert!(crate::annotate_ui::date_label(&a.modified).is_some());
}

#[test]
fn window_ocr_range_language_run_and_list() {
    use crate::ocr_ui::Range;
    use ppew_ocr::Languages;
    use ppew_pdfcore::text_layer::OcrLine;

    let dir = desk("ocr");
    let path = dir.join("scan.pdf");
    std::fs::write(&path, crate::text_edit_ui::tests::text_pdf("")).unwrap();
    let (settings_dir, p) = (dir.clone(), path.clone());
    let mut win = Win::open(1280., 800., move |_, cx| {
        let mut app = PdfApp::new(Some(p.clone()), cx);
        app.use_settings(settings_dir, Some(&p));
        app
    });
    win.press("tab-ocr");
    assert!(win.read(|v| v.panels.right));
    win.press("ocr-range-1");
    win.press("ocr-lang-1");
    assert!(win.read(|v| v.ocr.range == Range::All && v.ocr.languages == Languages::English));
    // Linux は認識できないので案内、Mac は白紙なので飛ばした案内。どちらも書き換えない。
    let before = std::fs::read(&path).unwrap();
    win.press("ocr-start");
    assert!(win.read(|v| v.ocr.job.is_none() && !v.saving && v.ocr.notice.is_some()));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    win.update(|v, _, cx| {
        let State::Ready(view) = &v.state else {
            return;
        };
        v.ocr.found_for = std::sync::Arc::downgrade(&view.doc.bytes);
        let line = OcrLine {
            text: "word".into(),
            x0: 10.0,
            y0: 10.0,
            x1: 50.0,
            y1: 20.0,
        };
        v.ocr.found = vec![(0, line)];
        cx.notify();
    });
    win.press("ocr-line-0");
    assert_eq!(win.read(|v| v.ocr.selected), Some(0));
}

/// 文字認識の途中で閉じようとしたら、先に聞く（結果を黙って捨てない）。
#[test]
fn window_close_during_ocr_asks_first() {
    let (mut win, _dir) = opened("ocr-close");
    win.update(|v, w, cx| {
        v.ocr.job = Some(crate::ocr_ui::Progress::default());
        v.saving = true;
        assert!(!v.should_close(w, cx), "聞かずに閉じない");
    });
    win.settle();
    win.cx.simulate_prompt_answer(crate::autosave::CANCEL);
    win.settle();
    assert!(
        win.read(|v| v.ocr_running() && !v.close_ok),
        "やめると認識は続く"
    );
}

#[test]
fn window_text_panel_makes_a_paragraph_bold_and_centered() {
    let dir = desk("textedit");
    let path = dir.join("a.pdf");
    let pdf = crate::text_edit_ui::tests::text_pdf(
        "BT /F1 12 Tf 50 780 Td (the quick brown fox jumps) Tj 0 -16 Td (over the dog) Tj ET",
    );
    std::fs::write(&path, pdf).unwrap();
    let (settings_dir, p) = (dir.clone(), path.clone());
    let mut win = Win::open(1280., 800., move |_, cx| {
        let mut app = PdfApp::new(Some(p.clone()), cx);
        app.use_settings(settings_dir, Some(&p));
        app
    });
    win.press("tab-text");
    assert!(win.read(|v| v.panels.right && v.text.on));
    // 1行目（上から 62pt）を押す。
    let at = win.read(|v| {
        let State::Ready(view) = &v.state else {
            panic!("開けていない");
        };
        let cb = v.canvas_bounds.get().unwrap();
        let layout = view.layout();
        let b = &layout.boxes[0];
        let off = ((v.view_px.0 - layout.width) / 2.0).max(0.0) - view.scroll.0;
        let scale = b.w / view.doc.sizes[0].0;
        cb.origin
            + gpui::point(
                gpui::px(off + b.x + 60.0 * scale),
                gpui::px(b.y - view.scroll.1 + 58.0 * scale),
            )
    });
    win.press_at(at);
    assert!(win.shown("text-field") && win.shown("text-bold"));
    // 大きさの数字を押して打つと、本文ではなく大きさが変わる。
    let body = win.read(|v| v.text.edit.as_ref().unwrap().input.text().to_string());
    win.press("text-size");
    win.typ("30");
    win.keys("enter");
    win.read(|v| {
        let e = v.text.edit.as_ref().unwrap();
        assert_eq!(e.style.font_size, Some(30.0));
        assert_eq!(e.input.text(), body);
    });
    win.update(|app, _, _| app.text.edit.as_mut().unwrap().style.font_size = None);
    win.press("text-bold");
    win.press("text-center");
    win.press("text-apply");
    assert_eq!(win.read(|v| v.error), None);
    assert!(win.read(|v| v.text.edit.is_none()), "適用できた");
    let (_, block, found) = crate::text_edit_ui::open_block(&path, 0, [100.0, 58.0])
        .unwrap()
        .expect("段落が残っている");
    assert_eq!(block.lines.len(), 2);
    assert_eq!(found, (true, ppew_pdfcore::text_edit::Align::Center));
}

#[test]
fn window_locked_pdf_hides_edit_tools() {
    let (mut win, _dir) = opened("locked");
    win.update(|v, _, cx| {
        v.lock = Some("編集できません");
        cx.notify();
    });
    assert!(!win.shown("tool-select"));
    win.press("tab-text");
    assert!(win.read(|v| !v.text.on));
    win.press("tab-ocr");
    assert!(win.read(|v| !v.ocr.open));
    win.press("tab-form");
    assert!(win.shown("tool-form") && !win.shown("form-clear"));
}

#[test]
fn window_select_all_replaces_the_search_text() {
    let (mut win, _dir) = opened("selall");
    win.keys("secondary-f");
    win.typ("abc");
    win.keys("secondary-a");
    assert!(win.read(|v| v.search.input.all_selected()));
    win.typ("x");
    assert_eq!(win.read(|v| v.search.input.text().to_string()), "x");
}

/// 使わなくなったページ画像は GPUI からも手放す（手放さないと通ったページだけメモリが増える。AC-028）。
#[test]
fn window_replaced_page_images_are_released() {
    let (mut win, _dir) = opened("release");
    let page = |v: &PdfApp| match &v.state {
        State::Ready(v) => v.images.get(&0).map(|(_, i)| std::sync::Arc::clone(i)),
        _ => None,
    };
    let old = win.read(page).unwrap();
    assert!(win.cx.update(|_, cx| old.is_asset_cached(cx)));
    win.update(|v, _, cx| v.with_viewer(cx, |v, _| v.set_zoom(2.0)));
    let new = win.read(page).unwrap();
    assert_ne!(old.id(), new.id());
    assert!(win.cx.update(|_, cx| new.is_asset_cached(cx)));
    assert!(!win.cx.update(|_, cx| old.is_asset_cached(cx)));
}

/// いまの常駐メモリ（MiB）。
fn rss_mib() -> usize {
    std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse::<usize>().ok())
        .map_or(0, |k| k / 1024)
}

/// AC-001・024・028 の参考値（100ページ・36MB の自作 PDF）。窓は画面に出ないので、GPU の描画と OS の起動は含まない。
/// `cargo test --release -p ppew-pdf perf_window -- --ignored --nocapture`
#[test]
#[ignore = "計測。release で回す"]
fn perf_window_open_reader_all_pages() {
    let dir = desk("perf");
    let path = dir.join("big.pdf");
    std::fs::write(&path, perf_fixture::big_pdf()).unwrap();
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    assert!(crate::page_view::open_document(&path).is_ok());
    eprintln!("PERF window AC-001 open_document_ms={:.0}", ms(t));
    let t = Instant::now();
    let mut win = Win::open(1280., 800., {
        let dir = dir.clone();
        move |_, cx| {
            let mut app = PdfApp::new(Some(path.clone()), cx);
            app.use_settings(dir, Some(&path));
            app
        }
    });
    let cached = |v: &PdfApp| match &v.state {
        State::Ready(v) => v.cached_bytes(),
        _ => 0,
    };
    assert!(win.read(cached) > 0, "1ページ目が描けていない");
    eprintln!(
        "PERF window AC-001 open_ms={:.0} rss_mib={}",
        ms(t),
        rss_mib()
    );

    let mut times = Vec::new();
    for i in 0..10 {
        let t = Instant::now();
        win.keys("secondary-shift-r");
        times.push(ms(t));
        assert_eq!(win.read(|v| v.panels.reader), i % 2 == 0);
    }
    times.sort_by(f64::total_cmp);
    eprintln!(
        "PERF window AC-024 toggle_ms median={:.1} max={:.1} limit=100",
        times[5], times[9]
    );

    let (mut peak, mut peak_cache) = (rss_mib(), 0);
    let t = Instant::now();
    for page in 0..perf_fixture::PAGES {
        win.update(|v, _, cx| v.go_to(page, cx));
        peak = peak.max(rss_mib());
        peak_cache = peak_cache.max(win.read(cached));
    }
    eprintln!(
        "PERF window AC-028 all_pages_ms={:.0} peak_rss_mib={peak} peak_cache_mib={} limit=500",
        ms(t),
        peak_cache >> 20
    );
    assert!(peak <= 500, "AC-028 peak {peak}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn window_drag_selects_text_and_copies_it() {
    use gpui::{point, px};
    let (mut win, dir) = opened("copy");
    let path = dir.join("text.pdf");
    std::fs::write(&path, text_pdf()).unwrap();
    let mut win2 = Win::open(1280., 800., move |_, cx| PdfApp::new(Some(path), cx));
    let cb = win2.read(|v| v.canvas_bounds.get()).unwrap();
    let copied =
        |w: &mut Win<PdfApp>| w.update(|_, _, cx| cx.read_from_clipboard().and_then(|c| c.text()));
    // ページ（200x100）は上寄せ・左右中央。その中を左上から右下へ引く。
    let (mid, top) = (
        cb.origin.x + cb.size.width / 2.,
        cb.origin.y + px(crate::view_mode::GAP),
    );
    win2.drag(
        point(mid - px(98.), top + px(2.)),
        point(mid + px(98.), top + px(98.)),
    );
    win2.keys("secondary-c");
    let dragged = copied(&mut win2).unwrap_or_default();
    assert_eq!(dragged, "Hello copy");
    win2.keys("secondary-a secondary-c");
    assert_eq!(copied(&mut win2).unwrap_or_default(), "Hello copy");
    // 文字の無い文書では何も起きない。
    win.keys("secondary-a secondary-c");
    // 入力欄の字も切り取り・コピーできる。
    win2.keys("secondary-f");
    win2.typ("abc");
    win2.keys("secondary-a secondary-x");
    assert_eq!(copied(&mut win2).unwrap_or_default(), "abc");
    assert!(win2.read(|v| v.search.input.text().is_empty()));
}

/// 200x100pt の1ページに "Hello copy" と書いた PDF。
fn text_pdf() -> Vec<u8> {
    let content = "BT /F1 12 Tf 20 60 Td (Hello copy) Tj ET";
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R \
         /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_owned(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    pdf_of(&objs)
}

/// 本体を 1 番から順に並べた PDF（1 番がカタログ）。
fn pdf_of(objs: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offs = vec![];
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    for o in offs {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    let n = objs.len() + 1;
    out.extend(format!("trailer\n<< /Size {n} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes());
    out
}

#[test]
fn window_second_save_keeps_the_fields_filled_before_the_first() {
    let dir = desk("form-twice");
    let path = dir.join("f.pdf");
    let field = |name: &str, y: u32| {
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T ({name}) /Rect [10 {y} 190 {}] /P 3 0 R >>",
            y + 20
        )
    };
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R 5 0 R] >> >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R 5 0 R] >>".to_owned(),
        field("a", 60),
        field("b", 20),
    ];
    std::fs::write(&path, pdf_of(&objs)).unwrap();
    let file = path.clone();
    let mut win = Win::open(1280., 800., move |_, cx| PdfApp::new(Some(path), cx));
    for (i, text) in ["first", "second"].into_iter().enumerate() {
        win.update(|app, window, cx| {
            let mode = app.edit_mode();
            app.form.set_text(i, mode, text).unwrap();
            app.form_flush();
            app.save_annotations(window, cx);
        });
        win.settle();
    }
    let data = std::fs::read(file).unwrap();
    let info = ppew_pdfcore::form::read_form(&data, &Default::default()).unwrap();
    let values: Vec<&str> = info.fields.iter().map(|f| f.value.as_str()).collect();
    assert_eq!(values, ["first", "second"]);
}

#[test]
fn window_save_keeps_other_fields_when_the_typed_one_is_rejected() {
    let dir = desk("form-held");
    let path = dir.join("f.pdf");
    let field = |name: &str, y: u32| {
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T ({name}) /MaxLen 5 /Rect [10 {y} 190 {}] /P 3 0 R >>",
            y + 20
        )
    };
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R 5 0 R] >> >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R 5 0 R] >>".to_owned(),
        field("a", 60),
        field("b", 20),
    ];
    std::fs::write(&path, pdf_of(&objs)).unwrap();
    let file = path.clone();
    let mut win = Win::open(1280., 800., move |_, cx| PdfApp::new(Some(path), cx));
    win.update(|app, window, cx| {
        let mode = app.edit_mode();
        app.form.set_text(0, mode, "ok").unwrap();
        app.form_flush();
        app.form.active = Some(1);
        app.form.edit = ppew_ui::line_input::LineInput::new(String::from("too long"));
        app.field = crate::Field::Form;
        app.save_annotations(window, cx);
    });
    win.settle();
    assert!(win.read(|v| v.error == Some(crate::ERR_FIELD_HELD) && v.field == crate::Field::Form));
    let data = std::fs::read(file).unwrap();
    let info = ppew_pdfcore::form::read_form(&data, &Default::default()).unwrap();
    let values: Vec<&str> = info.fields.iter().map(|f| f.value.as_str()).collect();
    assert_eq!(values, ["ok", ""]);
}

/// 表示の pt の点の、窓の中の位置（1ページ目）。
fn on_page(win: &Win<PdfApp>, x: f32, y: f32) -> gpui::Point<gpui::Pixels> {
    win.read(|v| {
        let State::Ready(view) = &v.state else {
            panic!("開けていない");
        };
        let layout = view.layout();
        let b = &layout.boxes[0];
        let off = ((v.view_px.0 - layout.width) / 2.0).max(0.0) - view.scroll.0;
        let scale = b.w / view.doc.sizes[0].0;
        v.canvas_bounds.get().unwrap().origin
            + gpui::point(
                gpui::px(off + b.x + x * scale),
                gpui::px(b.y - view.scroll.1 + y * scale),
            )
    })
}

fn double_click(win: &mut Win<PdfApp>, at: gpui::Point<gpui::Pixels>) {
    win.press_at(at);
    win.cx.simulate_event(gpui::MouseDownEvent {
        position: at,
        button: gpui::MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    win.settle();
    win.cx
        .simulate_mouse_up(at, gpui::MouseButton::Left, Default::default());
    win.settle();
}

fn right_click(win: &mut Win<PdfApp>, at: gpui::Point<gpui::Pixels>) {
    win.cx
        .simulate_mouse_down(at, gpui::MouseButton::Right, Default::default());
    win.cx
        .simulate_mouse_up(at, gpui::MouseButton::Right, Default::default());
    win.settle();
}

fn anns(win: &Win<PdfApp>) -> Vec<(ppew_pdfcore::save::AnnotationKind, String)> {
    win.read(|v| {
        v.annot
            .listed()
            .into_iter()
            .map(|i| &v.annot.model.annotations[i].value)
            .map(|a| (a.kind, a.contents.clone()))
            .collect()
    })
}

/// 200x100pt の "Hello copy" を開いた窓。
fn opened_text(name: &str) -> (Win<PdfApp>, PathBuf) {
    let path = desk(name).join("t.pdf");
    std::fs::write(&path, text_pdf()).unwrap();
    let p = path.clone();
    let win = Win::open(1280., 800., move |_, cx| PdfApp::new(Some(p), cx));
    (win, path)
}

#[test]
fn window_double_click_adds_and_edits_text() {
    use ppew_pdfcore::save::AnnotationKind::FreeText;
    let (mut win, path) = opened_text("dbl");
    // 文字の行の上では入力欄を出さない。
    let at = on_page(&win, 30., 37.);
    double_click(&mut win, at);
    assert!(!win.shown("annot-text-field"));
    // 空のまま確定しても何も足さない。
    let blank = on_page(&win, 20., 70.);
    double_click(&mut win, blank);
    assert!(win.shown("annot-text-field"));
    win.keys("secondary-enter");
    assert!(!win.shown("annot-text-field") && anns(&win).is_empty());
    double_click(&mut win, blank);
    win.typ("ab");
    win.keys("secondary-enter");
    assert_eq!(anns(&win), [(FreeText, "ab".to_string())]);
    // 同じ所をもう一度: 直す。長くした分は枠が広がる。
    let width = |v: &PdfApp| {
        let r = v.annot.model.annotations[0].value.rect;
        r[2] - r[0]
    };
    let narrow = win.read(width);
    let inside = on_page(&win, 24., 74.);
    double_click(&mut win, inside);
    assert!(win.shown("annot-text-field"));
    win.typ("cdefgh");
    win.keys("secondary-enter");
    assert_eq!(anns(&win), [(FreeText, "abcdefgh".to_string())]);
    assert!(win.read(width) > narrow);
    win.keys("secondary-z");
    assert_eq!(anns(&win), [(FreeText, "ab".to_string())]);
    win.keys("secondary-s");
    let data = std::fs::read(path).unwrap();
    assert!(data.starts_with(&text_pdf()));
    let saved = ppew_pdfcore::save::load_annotations(&data, &Default::default()).unwrap();
    assert_eq!(saved[0].value.contents, "ab");
}

/// 読める上限を超える大きさの欄と注釈は、無いことにせず知らせる。
#[test]
fn window_too_large_for_fields_and_annotations_says_so() {
    let path = desk("too-large").join("big.pdf");
    let big = format!("[{}]", "0 ".repeat(600_000));
    std::fs::write(
        &path,
        pdf_of(&[
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] >>".to_string(),
            big,
        ]),
    )
    .unwrap();
    let mut win = Win::open(1280., 800., move |_, cx| PdfApp::new(Some(path), cx));
    win.settle();
    assert!(win.read(|v| matches!(v.state, State::Ready(_))));
    assert_eq!(
        win.read(|v| v.form.banner().map(|b| b.text)),
        Some(crate::form_ui::BANNER_TOO_LARGE)
    );
}

#[test]
fn window_confirmed_annotations_are_autosaved_while_text_is_being_typed() {
    let (mut win, path) = opened_text("typing-autosave");
    let blank = on_page(&win, 20., 70.);
    double_click(&mut win, blank);
    win.typ("done");
    win.keys("secondary-enter");
    let other = on_page(&win, 100., 30.);
    double_click(&mut win, other);
    win.typ("half");
    win.cx.executor().advance_clock(ppew_ui::files::DELAY * 2);
    win.cx.run_until_parked();
    let data = std::fs::read(&path).unwrap();
    let saved = ppew_pdfcore::save::load_annotations(&data, &Default::default()).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].value.contents, "done");
    // 打ちかけはそのまま続けて確定できる。
    assert!(win.shown("annot-text-field"));
    win.keys("secondary-enter");
    assert_eq!(anns(&win).len(), 2);
}

#[test]
fn window_right_click_menu_follows_the_spot() {
    use ppew_pdfcore::save::AnnotationKind::{Highlight, Note};
    let (mut win, _path) = opened_text("ctx");
    let blank = on_page(&win, 100., 70.);
    right_click(&mut win, blank);
    assert!(win.shown("ctx-text") && win.shown("ctx-in") && !win.shown("ctx-copy"));
    win.keys("escape");
    assert!(!win.shown("ctx-text"));
    right_click(&mut win, blank);
    win.press("ctx-note");
    win.typ("m");
    win.keys("secondary-enter");
    assert_eq!(anns(&win), [(Note, "m".to_string())]);
    let note = on_page(&win, 105., 75.);
    right_click(&mut win, note);
    assert!(win.shown("ctx-edit") && !win.shown("ctx-text"));
    win.press("ctx-delete");
    assert!(anns(&win).is_empty());
    // 文字を選んだ上: コピーと蛍光ペン。
    win.keys("secondary-a");
    let word = on_page(&win, 30., 37.);
    right_click(&mut win, word);
    assert!(win.shown("ctx-marker"));
    win.press("ctx-copy");
    let copied = win.update(|_, _, cx| cx.read_from_clipboard().and_then(|c| c.text()));
    assert_eq!(copied.as_deref(), Some("Hello copy"));
    right_click(&mut win, word);
    win.press("ctx-marker");
    assert_eq!(anns(&win), [(Highlight, String::new())]);
    // 閲覧モードでは足す項目を出さない。
    win.press("mode-read");
    let blank = on_page(&win, 100., 70.);
    right_click(&mut win, blank);
    assert!(win.shown("ctx-in") && !win.shown("ctx-text"));
}

#[test]
fn window_text_annotation_takes_lines_and_menu_pastes() {
    use ppew_pdfcore::save::AnnotationKind::FreeText;
    let (mut win, path) = opened_text("multi");
    let blank = on_page(&win, 20., 60.);
    double_click(&mut win, blank);
    win.typ("ab");
    win.keys("enter");
    win.typ("cd");
    win.keys("shift-enter");
    win.typ("ef");
    assert!(win.shown("annot-text-field"));
    win.keys("secondary-enter");
    assert_eq!(anns(&win), [(FreeText, "ab\ncd\nef".to_string())]);
    win.keys("secondary-z");
    // 文字が無ければ「貼り付け」は出さない。
    win.update(|_, _, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("\n".into())));
    let at = on_page(&win, 100., 70.);
    right_click(&mut win, at);
    assert!(win.shown("ctx-text") && !win.shown("ctx-paste"));
    win.keys("escape");
    win.update(|_, _, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("x\r\ny\tz\n".into()))
    });
    right_click(&mut win, at);
    win.press("ctx-paste");
    assert!(!win.shown("annot-text-field"));
    assert_eq!(anns(&win), [(FreeText, "x\ny z".to_string())]);
    win.keys("secondary-s");
    let data = std::fs::read(path).unwrap();
    let saved = ppew_pdfcore::save::load_annotations(&data, &Default::default()).unwrap();
    assert_eq!(saved[0].value.contents, "x\ny z");
    // 閲覧モードでは出さない。
    win.press("mode-read");
    let at = on_page(&win, 100., 70.);
    right_click(&mut win, at);
    assert!(win.shown("ctx-in") && !win.shown("ctx-paste"));
}

#[test]
fn window_double_click_on_a_form_field_types_into_it() {
    let path = desk("dbl-form").join("f.pdf");
    std::fs::write(&path, form_pdf()).unwrap();
    let mut win = Win::open(1280., 800., move |_, cx| PdfApp::new(Some(path), cx));
    let at = on_page(&win, 100., 190.);
    double_click(&mut win, at);
    assert!(!win.shown("annot-text-field"));
    assert!(win.read(|v| v.field == crate::Field::Form && v.form.active == Some(1)));
}

#[test]
fn window_tab_confirmed_fields_are_autosaved_while_the_next_is_being_typed() {
    let path = desk("tab-autosave").join("f.pdf");
    std::fs::write(&path, form_pdf()).unwrap();
    let p = path.clone();
    let mut win = Win::open(1280., 800., move |_, cx| PdfApp::new(Some(p), cx));
    let at = on_page(&win, 100., 90.);
    double_click(&mut win, at);
    win.typ("new");
    win.keys("tab");
    assert!(win.read(|v| v.field == crate::Field::Form));
    win.typ("half");
    win.cx.executor().advance_clock(ppew_ui::files::DELAY * 2);
    win.cx.run_until_parked();
    let f =
        ppew_pdfcore::form::read_form(&std::fs::read(&path).unwrap(), &Default::default()).unwrap();
    assert_eq!(
        (f.fields[0].value.as_str(), f.fields[1].value.as_str()),
        ("oldnew", "")
    );
    // 打ちかけはそのまま続けられる。
    assert!(win.read(|v| v.field == crate::Field::Form && v.form.edit.text() == "half"));
}

#[test]
fn window_rotated_page_marks_and_copies_the_visible_text() {
    let path = desk("rotated").join("f.pdf");
    let content =
        "BT /F1 24 Tf 50 250 Td (Title line) Tj ET BT /F1 12 Tf 50 200 Td (second row) Tj ET";
    let pdf = pdf_of(&[
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Rotate 90 /Contents 4 0 R /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
    ]);
    std::fs::write(&path, pdf).unwrap();
    let p = path.clone();
    let mut win = Win::open(1280., 800., move |_, cx| PdfApp::new(Some(p), cx));
    // 全部を選ぶと読む順で取れる。
    win.keys("secondary-a");
    win.cx.run_until_parked();
    win.keys("secondary-c");
    let copied = win.update(|_, _, cx| cx.read_from_clipboard().and_then(|c| c.text()));
    assert_eq!(copied.as_deref(), Some("Title line\nsecond row"));
    // 右に回った題名は、表示では右寄りを上から下へ読む（x = 250、y = 50 から）。
    win.update(|app, _, _| app.annot.tool = Some(crate::annotate_ui::Tool::Marker));
    let (from, to) = (on_page(&win, 256., 40.), on_page(&win, 256., 200.));
    win.drag(from, to);
    let rect = win.read(|v| v.annot.model.annotations[0].value.rect);
    // 用紙の座標では題名の行（横長）。
    assert!(
        rect[0] < 52.0 && rect[2] > 130.0 && rect[1] > 240.0 && rect[3] < 275.0,
        "{rect:?}"
    );
}

/// パスワード `user` の暗号化 PDF（欄 `name` 1つ。pdfcore の encrypted_save.rs の作り方で作った R6）を開く。
fn unlocked(path: &std::path::Path) -> Win<PdfApp> {
    let p = path.to_path_buf();
    let mut win = Win::open(1280., 800., move |_, cx| PdfApp::new(Some(p), cx));
    win.keys("u s e r enter");
    win.settle();
    assert!(win.read(|v| matches!(v.state, State::Ready(_))));
    win
}

#[test]
fn window_encrypted_form_fill_saves_and_reopens() {
    use ppew_pdfcore::form::read_form_with_password;
    let dir = desk("enc-form");
    let path = dir.join("a.pdf");
    std::fs::write(
        &path,
        include_bytes!("../../../tests/fixtures/pdf/encrypted_form.pdf"),
    )
    .unwrap();
    // 署名の検証も暗号化した PDF で動くことを一緒に確かめる。
    let made = crate::sign_ui::tests::make_p12(3600);
    let mut job = crate::sign_ui::tests::job(&dir, &made, &made.password);
    job.pdf_password = Some(zeroize::Zeroizing::new("user".into()));
    job.backup = false;
    crate::sign_ui::sign_and_write(job).unwrap();
    let orig = std::fs::read(&path).unwrap();

    let mut win = unlocked(&path);
    assert_eq!(win.read(|v| v.signatures.signed.len()), 1);
    assert_eq!(win.read(|v| v.lock), None);
    let at = on_page(&win, 150., 90.);
    double_click(&mut win, at);
    assert!(win.read(|v| v.field == crate::Field::Form));
    win.keys("h i enter");
    win.keys("secondary-s");
    win.settle();

    let out = std::fs::read(&path).unwrap();
    assert!(out.len() > orig.len() && out.starts_with(&orig), "追記保存");
    let pw = || zeroize::Zeroizing::new("user".to_owned());
    let form = read_form_with_password(&out, pw(), &Default::default()).unwrap();
    assert_eq!(form.fields[0].value, "hi");
    assert!(read_form_with_password(&out, Default::default(), &Default::default()).is_err());
    let again = unlocked(&path);
    assert_eq!(again.read(|v| v.form.value(0).to_owned()), "hi");
}

#[test]
fn window_encrypted_form_without_permission_cannot_be_filled() {
    let path = desk("enc-locked").join("a.pdf");
    let orig = include_bytes!("../../../tests/fixtures/pdf/encrypted_form_locked.pdf");
    std::fs::write(&path, orig).unwrap();
    let mut win = unlocked(&path);
    assert!(win.read(|v| v.lock.is_some() && !v.form.info.fields.is_empty()));
    let at = on_page(&win, 150., 90.);
    double_click(&mut win, at);
    assert!(win.read(|v| v.field != crate::Field::Form));
    assert!(win.update(|v, _, _| {
        let mode = v.edit_mode();
        v.form.set_text(0, mode, "hi").is_err()
    }));
}

/// 2ページで、1ページ目に2ページ目へのリンクとマーカー。
fn linked_pdf() -> Vec<u8> {
    pdf_of(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [5 0 R 6 0 R] >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
            "<< /Type /Annot /Subtype /Link /Rect [50 700 250 750] /Dest [4 0 R /XYZ 0 400 0] >>",
            "<< /Type /Annot /Subtype /Highlight /Rect [50 500 250 520] /C [1 0.9 0] /Contents (memo) >>",
        ]
        .map(String::from),
    )
}

/// xref の無い PDF（開けるが追記保存できない）。
fn no_xref_pdf() -> Vec<u8> {
    let mut s = linked_pdf();
    let end = s
        .windows(5)
        .rposition(|w| w == b"\nxref")
        .unwrap_or(s.len());
    s.truncate(end);
    s.extend_from_slice(b"\ntrailer\n<< /Root 1 0 R /Size 7 >>\n");
    s
}

#[test]
fn window_peek_and_annot_summary() {
    let dir = desk("peek");
    let path = dir.join("a.pdf");
    std::fs::write(&path, linked_pdf()).unwrap();
    let settings_dir = dir.clone();
    let p = path.clone();
    let mut win = Win::open(1280., 800., move |_, cx| {
        let mut app = PdfApp::new(Some(p.clone()), cx);
        app.use_settings(settings_dir, Some(&p));
        app
    });
    // リンク → のぞく → 移る → 戻る。
    win.press("link-0");
    assert!(win.shown("peek-card"));
    assert!(win.read(|v| v.peek.image().is_some()));
    win.keys("escape");
    assert!(!win.shown("peek-card"));
    win.press("link-0");
    win.press("peek-jump");
    assert!(win.read(|v| v.peek.card.is_none()));
    assert!(win.read(|v| matches!(&v.state, State::Ready(v) if v.scroll.1 > 800.0)));
    win.press("peek-back");
    assert!(win.read(|v| matches!(&v.state, State::Ready(v) if v.scroll.1 == 0.0)));
    assert!(!win.shown("peek-back"));

    // まとめ → 意味を付ける → メモを直す。
    win.press("toggle-right");
    win.press("ann-summary");
    assert!(win.shown("sum-export") && win.shown("sum-check-0"));
    win.press("sum-meaning-2");
    assert_eq!(crate::annot_summary::load_meanings(&dir)[2], 1);
    win.keys("escape");
    assert!(!win.shown("sum-export"));
    win.press("ann-summary");
    win.press("sum-memo-0");
    assert!(win.shown("annot-text-field") && !win.shown("sum-export"));
    // まとめを開いて閉じても、元の PDF は変わらない。
    assert_eq!(std::fs::read(&path).unwrap(), linked_pdf());
}

#[test]
fn window_text_refs_and_preflight() {
    let dir = desk("refs");
    let path = dir.join("a.pdf");
    let page = |text: &str| {
        let body = format!("BT /F1 12 Tf 50 700 Td ({text}) Tj ET");
        format!("<< /Length {} >>\nstream\n{body}\nendstream", body.len())
    };
    // 「きまり」などは標準の書体で書けないので、ToUnicode で「図」を当てる。
    let cmap = "1 begincodespacerange <00> <FF> endcodespacerange 2 beginbfrange <20> <7E> <0020> <80> <80> <56F3> endbfrange";
    let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /ToUnicode 8 0 R >>";
    let pdf = pdf_of(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 7 0 R >> >> >>".into(),
        page("see \\2001"),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R /Resources << /Font << /F1 7 0 R >> >> /Annots [9 0 R] >>".into(),
        page("\\2001: sales"),
        font.into(),
        format!("<< /Length {} >>\nstream\n{cmap}\nendstream", cmap.len()),
        "<< /Type /Annot /Subtype /Highlight /Rect [50 500 250 520] /C [1 0.9 0] >>".into(),
    ]);
    std::fs::write(&path, &pdf).unwrap();
    let p = path.clone();
    let mut win = Win::open(1280., 800., move |_, cx| PdfApp::new(Some(p), cx));
    win.press("textref-0");
    assert!(win.shown("peek-card"));
    assert!(win.read(|v| {
        v.peek
            .card
            .as_ref()
            .is_some_and(|c| c.at.is_some_and(|a| a.0 == 1))
    }));
    win.keys("escape");

    win.update(|app, _, cx| app.preflight_open(cx));
    assert!(win.shown("pre-go-0"));
    win.press("pre-go-0");
    assert!(!win.shown("pre-close"));
    assert!(win.read(|v| v.annot.selected == Some(0)));
    assert_eq!(std::fs::read(&path).unwrap(), pdf);
}

/// スクロール・拡大縮小の1回ごとの時間と、描画の回数（100ページの自作 PDF）。
/// 裏の仕事もこのスレッドで走るので、時間は1回の操作にかかる合計の仕事。
/// `cargo test --release -p ppew-pdf perf_window_scroll -- --ignored --nocapture`
#[test]
#[ignore = "計測。release で回す"]
fn perf_window_scroll_zoom() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let dir = desk("perf-scroll");
    let path = dir.join("big.pdf");
    std::fs::write(&path, perf_fixture::big_pdf()).unwrap();
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let mut win = Win::open(1280., 800., {
        let dir = dir.clone();
        move |_, cx| {
            let mut app = PdfApp::new(Some(path.clone()), cx);
            app.use_settings(dir, Some(&path));
            app
        }
    });
    let renders = Arc::new(AtomicUsize::new(0));
    win.update(|v, _, cx| {
        let State::Ready(v) = &mut v.state else {
            panic!("開けていない");
        };
        let mut doc = v.doc.clone();
        let (inner, n) = (Arc::clone(&doc.render), Arc::clone(&renders));
        doc.render = Arc::new(move |page, scale| {
            n.fetch_add(1, Ordering::Relaxed);
            inner(page, scale)
        });
        v.replace_doc(doc);
        cx.notify();
    });
    let report = |name: &str, mut t: Vec<f64>, renders: usize| {
        let sum: f64 = t.iter().sum();
        t.sort_by(f64::total_cmp);
        eprintln!(
            "PERF {name} n={} median_ms={:.1} p95_ms={:.1} total_ms={sum:.0} renders={renders} rss_mib={}",
            t.len(),
            t[t.len() / 2],
            t[t.len() * 95 / 100],
            rss_mib()
        );
    };
    let run = |win: &mut Win<PdfApp>, name: &str, n: usize, f: &dyn Fn(&mut PdfApp, usize)| {
        let before = renders.load(Ordering::Relaxed);
        let times = (0..n)
            .map(|i| {
                let t = Instant::now();
                win.update(|v, _, cx| {
                    f(v, i);
                    cx.notify();
                });
                ms(t)
            })
            .collect();
        report(name, times, renders.load(Ordering::Relaxed) - before);
    };
    let view = |f: fn(&mut crate::viewer::Viewer, usize)| {
        move |v: &mut PdfApp, i: usize| {
            if let State::Ready(v) = &mut v.state {
                f(v, i)
            }
        }
    };
    run(
        &mut win,
        "scroll_40px",
        200,
        &view(|v, _| v.scroll_by(0.0, 40.0)),
    );
    run(
        &mut win,
        "scroll_back_40px",
        200,
        &view(|v, _| v.scroll_by(0.0, -40.0)),
    );
    run(
        &mut win,
        "zoom_step",
        20,
        &view(|v, i| {
            v.set_zoom(if i % 10 < 5 {
                v.zoom * 1.25
            } else {
                v.zoom / 1.25
            })
        }),
    );
    // ホイールの拡大は、裏の描画が終わる前に次の倍率が来る。
    let before = renders.load(Ordering::Relaxed);
    let t = Instant::now();
    for _ in 0..30 {
        win.view.update_in(&mut win.cx, |v, _, cx| {
            if let State::Ready(v) = &mut v.state {
                v.set_zoom(crate::view_mode::wheel_zoom(v.zoom, 4.0));
            }
            cx.notify();
        });
    }
    win.settle();
    eprintln!(
        "PERF zoom_wheel_burst30 total_ms={:.0} renders={}",
        ms(t),
        renders.load(Ordering::Relaxed) - before
    );
    // 速いスクロール: 裏の描画が終わる前に、次の画面へ送り続ける。
    let before = renders.load(Ordering::Relaxed);
    let t = Instant::now();
    for _ in 0..40 {
        win.view.update_in(&mut win.cx, |v, _, cx| {
            if let State::Ready(v) = &mut v.state {
                v.scroll_by(0.0, 900.0);
            }
            cx.notify();
        });
    }
    win.settle();
    eprintln!(
        "PERF scroll_fast40 total_ms={:.0} renders={}",
        ms(t),
        renders.load(Ordering::Relaxed) - before
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// 上限3文字の欄（番号0）と、その上の選択欄（番号1）。選択欄の一覧は下の文字欄に重なる。
fn limited_form_pdf() -> Vec<u8> {
    pdf_of(&[
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R 5 0 R] >> >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Annots [4 0 R 5 0 R] >>".to_string(),
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (a) /MaxLen 3 /Rect [20 100 200 220] /DA (/Helv 10 Tf 0 g) >>".to_string(),
        "<< /Type /Annot /Subtype /Widget /FT /Ch /Ff 131072 /T (c) /Opt [(x) (y) (z)] /V (x) /Rect [20 230 200 250] /DA (/Helv 10 Tf 0 g) >>".to_string(),
    ])
}

fn limited_form(name: &str) -> Win<PdfApp> {
    let path = desk(name).join("f.pdf");
    std::fs::write(&path, limited_form_pdf()).unwrap();
    Win::open(1280., 800., move |_, cx| PdfApp::new(Some(path), cx))
}

#[test]
fn window_form_typing_stops_at_the_limit_and_the_field_can_be_left() {
    let mut win = limited_form("form-limit");
    let at = on_page(&win, 100., 160.);
    double_click(&mut win, at);
    win.typ("abcd");
    assert!(win.read(|v| v.form.edit.text() == "abc" && v.form.edit.clipped));
    win.keys("enter");
    assert!(win.read(|v| v.field == crate::Field::None && v.form.value(0) == "abc"));
    // Esc は打ちかけを捨てる。
    double_click(&mut win, at);
    win.typ("zzz");
    win.keys("escape");
    assert!(win.read(|v| v.field == crate::Field::None && v.form.value(0) == "abc"));
}

#[test]
fn window_form_choice_list_is_above_the_fields_below() {
    let mut win = limited_form("form-list");
    let at = on_page(&win, 100., 60.);
    win.press_at(at);
    win.press("form-opt-2");
    assert!(win.read(|v| v.form.value(1) == "z" && v.field != crate::Field::Form));
}

/// ファイルを窓の `id` の上に落とす。
fn drop_on(win: &mut Win<PdfApp>, id: &str, paths: Vec<PathBuf>) {
    let position = win.find(id).expect("落とす先が出ていない").center();
    let paths = gpui::ExternalPaths(paths.into());
    win.cx
        .simulate_event(gpui::FileDropEvent::Entered { position, paths });
    win.settle();
    win.cx
        .simulate_event(gpui::FileDropEvent::Submit { position });
    win.settle();
}

#[test]
fn window_dropped_pdfs_open_or_go_into_the_pages_at_that_place() {
    let (mut win, dir) = opened("drop");
    let path = dir.join("a.pdf");
    let other = dir.join("b.pdf");
    std::fs::write(&other, crate::page_view::tests::tiny_pdf()).unwrap();
    let pages = |w: &Win<PdfApp>| {
        w.read(|v| match &v.state {
            State::Ready(d) => d.page_count(),
            _ => 0,
        })
    };
    let before = pages(&win);
    // PDF でない物は断る。
    drop_on(&mut win, "search-hint", vec![dir.join("memo.txt")]);
    assert_eq!(win.read(|v| v.error), Some(crate::DROP_NOT_PDF_TEXT));
    // 画面に落とした PDF は別の窓で開き、いまの文書はそのまま。
    drop_on(&mut win, "search-hint", vec![other.clone()]);
    assert_eq!(win.cx.update(|_, cx| cx.windows().len()), 2);
    assert_eq!(win.read(|v| v.path.clone()), Some(path.clone()));
    assert_eq!(pages(&win), before);
    // ページの一覧の上に落とすと、その前に入る。
    win.press("tab-page");
    drop_on(&mut win, "page-card-0", vec![other.clone(), other.clone()]);
    assert_eq!(pages(&win), before + 2);
    // 結合の一覧の行に落とすと、その前に入る。
    win.update(|v, window, cx| v.merge_open(window, cx));
    drop_on(&mut win, "merge-row-0", vec![other.clone()]);
    let files = win.read(|v| match v.merge.as_ref().map(|d| &d.kind) {
        Some(crate::merge_dialog::Kind::Merge { files, .. }) => files.clone(),
        _ => Vec::new(),
    });
    assert_eq!(files, [other, path]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn window_shift_arrows_select_part_of_the_search_text() {
    let (mut win, _dir) = opened("shiftsel");
    win.keys("secondary-f");
    win.typ("abcd");
    win.keys("left shift-left shift-left");
    win.typ("X");
    assert_eq!(win.read(|v| v.search.input.text().to_string()), "aXd");
    win.keys("shift-home");
    win.typ("Y");
    assert_eq!(win.read(|v| v.search.input.text().to_string()), "Yd");
}

#[test]
fn window_deleted_annotation_is_saved_without_the_delay() {
    let (mut win, dir) = opened("delnow");
    win.press("toggle-right");
    win.press(&format!("annot-tool-{}", Tool::Square as usize));
    let area = win.read(|v| v.canvas_bounds.get()).unwrap();
    let at =
        |dx: f32, y: f32| gpui::point(area.center().x + gpui::px(dx), area.origin.y + gpui::px(y));
    win.drag(at(-15., 17.), at(15., 27.));
    win.keys("secondary-s");
    win.settle();
    win.press("tool-select");
    win.press("ann-row-0");
    win.press("ann-del");
    // 時計を進めない（2秒の待ちが残っていれば書かれない）。
    win.settle();
    win.settle();
    let data = std::fs::read(dir.join("a.pdf")).unwrap();
    let limits = ppew_pdfcore::load::Limits::default();
    let saved = ppew_pdfcore::save::load_annotations(&data, &limits).unwrap();
    assert!(saved.is_empty(), "{}", saved.len());
}

fn live_count(win: &Win<PdfApp>) -> usize {
    win.read(|v| v.annot.live())
}

/// 文書の上に四角を1つ置く（未保存の変更）。
fn add_square(win: &mut Win<PdfApp>) {
    win.update(|v, _, cx| {
        let State::Ready(view) = &v.state else {
            return;
        };
        let geom = crate::page_geom(view, 0);
        v.annot.type_at(Tool::Note, &geom, 0, [5.0, 5.0]);
        v.annot_text_done(true, cx);
    });
}

#[test]
fn window_signature_placement_refuses_unsaved_edits() {
    let (mut win, dir) = opened("sig-unsaved");
    add_square(&mut win);
    let ink = crate::signature_ui::Registered {
        id: "x".into(),
        name: "手書き".into(),
        kind: crate::signature_ui::Kind::Ink(vec![vec![[0.0, 0.0], [3.0, 3.0]]]),
    };
    win.update(|v, _, cx| v.sig_run(ink, 0, [1.0, 1.0, 30.0, 15.0], cx));
    win.settle();
    assert_eq!(live_count(&win), 1, "未保存の注釈は残る");
    assert_eq!(win.read(|v| v.error), Some(crate::sign_ui::SAVE_FIRST_TEXT));
    assert_eq!(
        std::fs::read(dir.join("a.pdf")).unwrap(),
        crate::page_view::tests::tiny_pdf()
    );
}

#[test]
fn window_certificate_signing_refuses_unsaved_edits() {
    let dir = desk("sign-unsaved");
    let path = dir.join("a.pdf");
    std::fs::write(&path, crate::page_view::tests::tiny_pdf()).unwrap();
    let made = crate::sign_ui::tests::make_p12(3600);
    let p12 = dir.join("me.p12");
    std::fs::write(&p12, &made.p12).unwrap();
    let p = path.clone();
    let mut win = Win::open(1280., 800., move |_, cx| PdfApp::new(Some(p), cx));
    add_square(&mut win);
    let password = zeroize::Zeroizing::new(made.password.clone());
    win.update(|v, _, cx| {
        let mut f = crate::sign_ui::SignFlow::new();
        f.select_cert(p12.clone());
        f.set_saved(&p12, password);
        assert!(f.next(), "{:?}", f.notice());
        f.press(0, [2.0, 2.0]);
        f.moved([38.0, 18.0]);
        let State::Ready(view) = &v.state else {
            return;
        };
        let target = f.release(&crate::page_geom(view, 0), &[]).unwrap();
        v.sign = Some(f);
        v.sign_run(target, cx);
    });
    win.settle();
    assert_eq!(live_count(&win), 1, "未保存の注釈は残る");
    assert_eq!(
        std::fs::read(&path).unwrap(),
        crate::page_view::tests::tiny_pdf()
    );
}

#[test]
fn window_every_whole_file_rewrite_keeps_a_backup() {
    let (mut win, dir) = opened("backup-each");
    let path = dir.join("a.pdf");
    win.press("tab-page");
    win.press("page-card-0");
    win.press("sel-right");
    win.settle();
    let kept = |bytes: &[u8]| {
        ppew_ui::files::versions_of(&crate::autosave::backup_dir().unwrap(), &path)
            .unwrap()
            .iter()
            .any(|(p, _)| std::fs::read(p).unwrap() == bytes)
    };
    let first = std::fs::read(&path).unwrap();
    // 2回目の書き換え（控えは一度取った後）。
    std::thread::sleep(std::time::Duration::from_millis(5));
    win.press("sel-right");
    win.settle();
    let second = std::fs::read(&path).unwrap();
    assert_ne!(first, second);
    assert!(kept(&first), "2回目の前の内容");
    // ⌘Z の書き戻しも控えを取る。
    std::thread::sleep(std::time::Duration::from_millis(5));
    win.keys("secondary-z");
    win.settle();
    assert_eq!(std::fs::read(&path).unwrap(), first);
    assert!(kept(&second), "戻す前の内容");
}

#[test]
fn window_text_note_with_a_missing_glyph_is_refused_when_confirmed() {
    let (mut win, _dir) = opened("noglyph");
    win.update(|v, _, cx| {
        let State::Ready(view) = &v.state else {
            return;
        };
        let geom = crate::page_geom(view, 0);
        v.annot.type_at(Tool::Text, &geom, 0, [5.0, 5.0]);
        v.field = crate::Field::AnnotText;
        v.annot
            .pending
            .as_mut()
            .unwrap()
            .input
            .replace_multiline(None, "a\u{1F600}");
        v.annot_text_done(true, cx);
    });
    assert_eq!(live_count(&win), 0);
    assert!(win.read(|v| v.annot.pending.is_some()), "打った文は残る");
    assert_eq!(
        win.read(|v| v.error),
        Some(crate::annotate_ui::MSG_NO_GLYPH)
    );
}

#[test]
fn window_pdf_that_cannot_be_appended_is_locked_on_open() {
    let path = desk("noxref").join("a.pdf");
    std::fs::write(&path, no_xref_pdf()).unwrap();
    let mut win = Win::open(1280., 800., move |_, cx| PdfApp::new(Some(path), cx));
    win.settle();
    assert_eq!(
        win.read(|v| v.lock),
        Some(crate::password_dialog::NO_APPEND_TEXT)
    );
}

#[test]
fn window_pdf_that_cannot_be_appended_can_be_rebuilt_under_another_name() {
    let dir = desk("rebuild");
    let (path, dest) = (dir.join("a.pdf"), dir.join("b.pdf"));
    std::fs::write(&path, no_xref_pdf()).unwrap();
    let opened = path.clone();
    let mut win = Win::open(1280., 800., move |_, cx| PdfApp::new(Some(opened), cx));
    win.settle();
    win.press("lock-rebuild");
    assert!(win.cx.has_pending_prompt());
    win.cx
        .simulate_prompt_answer(crate::password_dialog::REBUILD);
    win.settle();
    let to = dest.clone();
    win.cx.simulate_new_path_selection(move |_| Some(to));
    win.settle();
    assert_eq!(std::fs::read(&path).unwrap(), no_xref_pdf());
    assert_eq!(win.read(|v| v.lock), None);
    assert_eq!(win.read(|v| v.path.clone()), Some(dest));
}

/// 退避先のうち、名前が `stem` で始まるもの。
fn recovered(stem: &str, ext: &str) -> Vec<PathBuf> {
    let dir = crate::autosave::backup_dir()
        .unwrap()
        .with_file_name("recovered");
    std::fs::read_dir(dir)
        .map(|d| {
            d.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.extension().is_some_and(|x| x == ext)
                        && p.file_name()
                            .is_some_and(|n| n.to_string_lossy().starts_with(stem))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn window_quit_in_reader_mode_never_writes_the_original() {
    let dir = desk("quit-reader");
    let stem = format!("reader{}", std::process::id());
    let path = dir.join(format!("{stem}.pdf"));
    std::fs::write(&path, crate::page_view::tests::tiny_pdf()).unwrap();
    let p = path.clone();
    let mut win = Win::open(1280., 800., move |_, cx| PdfApp::new(Some(p), cx));
    add_square(&mut win);
    win.update(|v, _, cx| {
        v.panels.reader = true;
        v.flush_on_quit(cx);
    });
    assert_eq!(
        std::fs::read(&path).unwrap(),
        crate::page_view::tests::tiny_pdf()
    );
    assert_eq!(recovered(&stem, "pdf").len(), 1, "別のファイルに退避");
}

#[test]
fn window_quit_that_cannot_save_exports_the_text() {
    let dir = desk("quit-text");
    let stem = format!("noxref{}", std::process::id());
    let path = dir.join(format!("{stem}.pdf"));
    std::fs::write(&path, no_xref_pdf()).unwrap();
    let p = path.clone();
    let mut win = Win::open(1280., 800., move |_, cx| PdfApp::new(Some(p), cx));
    win.settle();
    // 追記できない PDF に、ロックより前に入った編集がある場合。
    win.update(|v, _, _| v.lock = None);
    add_square(&mut win);
    win.update(|v, _, cx| {
        let i = v.annot.model.annotations.len() - 1;
        v.annot.selected = Some(i);
        assert!(
            v.annot
                .edit_prop(v.edit_mode(), crate::annotate_ui::Prop::Memo)
        );
        v.annot
            .edit
            .as_mut()
            .unwrap()
            .input
            .replace_multiline(None, "keep-me");
        v.flush_on_quit(cx);
    });
    assert_eq!(std::fs::read(&path).unwrap(), no_xref_pdf());
    let pdf = recovered(&stem, "pdf");
    assert_eq!(pdf.len(), 1);
    assert_eq!(std::fs::read(&pdf[0]).unwrap(), no_xref_pdf(), "元の写し");
    let txt = recovered(&stem, "txt");
    assert_eq!(txt.len(), 1);
    assert!(
        std::fs::read_to_string(&txt[0])
            .unwrap()
            .contains("keep-me")
    );
}

#[test]
fn window_quit_keeps_a_half_typed_paragraph() {
    let dir = desk("quit-para");
    let stem = format!("para{}", std::process::id());
    let path = dir.join(format!("{stem}.pdf"));
    let pdf =
        crate::text_edit_ui::tests::text_pdf("BT /F1 12 Tf 50 780 Td (the quick brown fox) Tj ET");
    std::fs::write(&path, &pdf).unwrap();
    let p = path.clone();
    let mut win = Win::open(1280., 800., move |_, cx| PdfApp::new(Some(p), cx));
    win.press("tab-text");
    let at = on_page(&win, 60., 58.);
    win.press_at(at);
    win.settle();
    win.typ("typed-now");
    win.update(|v, _, cx| v.flush_on_quit(cx));
    assert_eq!(std::fs::read(&path).unwrap(), pdf);
    let txt = recovered(&stem, "txt");
    assert_eq!(txt.len(), 1);
    assert!(
        std::fs::read_to_string(&txt[0])
            .unwrap()
            .contains("typed-now")
    );
}

#[test]
fn window_reload_and_merge_keep_the_recent_list_place() {
    let (mut win, dir) = opened("reopen");
    win.update(|v, _, cx| v.reload_now(cx));
    win.settle();
    assert_eq!(win.read(|v| v.settings_dir.clone()), Some(dir.clone()));
    assert_eq!(win.read(|v| v.recent.clone()), [dir.join("a.pdf")]);
    let merged = dir.join("m.pdf");
    std::fs::write(&merged, crate::page_view::tests::tiny_pdf()).unwrap();
    let m = merged.clone();
    win.update(|v, w, cx| {
        v.state = State::NoFile;
        v.merge_done(m, true, w, cx);
    });
    win.settle();
    assert_eq!(win.read(|v| v.settings_dir.clone()), Some(dir.clone()));
    assert_eq!(win.read(|v| v.recent.first().cloned()), Some(merged));
}

/// 本体に書けない間（外で変わった）の編集は退避先に書き、本体に書けたら消す。
#[test]
fn window_edits_that_cannot_be_written_are_kept_on_disk() {
    let dir = desk("rescue");
    let stem = format!("held{}", std::process::id());
    let path = dir.join(format!("{stem}.pdf"));
    let original = crate::page_view::tests::tiny_pdf();
    std::fs::write(&path, &original).unwrap();
    let p = path.clone();
    let mut win = Win::open(1280., 800., move |_, cx| PdfApp::new(Some(p), cx));
    let mut changed = original.clone();
    changed.extend_from_slice(b"\n% changed outside\n");
    std::fs::write(&path, &changed).unwrap();
    add_square(&mut win);
    win.cx.executor().advance_clock(ppew_ui::files::DELAY * 2);
    win.settle();
    let kept = recovered(&stem, "pdf");
    assert_eq!(kept.len(), 1, "落ちても残るように書く");
    assert_ne!(std::fs::read(&kept[0]).unwrap(), original);
    assert_eq!(std::fs::read(&path).unwrap(), changed);
    win.update(|v, w, cx| {
        v.external_now(cx);
        v.overwrite(w, cx)
    });
    win.cx.executor().advance_clock(ppew_ui::files::DELAY * 2);
    win.settle();
    assert_ne!(std::fs::read(&path).unwrap(), changed);
    assert!(recovered(&stem, "pdf").is_empty(), "書けたら消す");
}

/// 外で消された PDF は、編集していなくても聞かずに閉じない。
#[test]
fn closing_a_pdf_deleted_outside_asks_first() {
    let (mut win, dir) = opened("close-deleted");
    std::fs::remove_file(dir.join("a.pdf")).unwrap();
    win.update(|v, w, cx| assert!(!v.should_close(w, cx), "聞かずに閉じない"));
    win.settle();
    win.cx.simulate_prompt_answer(crate::autosave::CANCEL);
    win.settle();
    assert!(win.read(|v| !v.close_ok));
}

#[test]
fn window_drag_on_a_marker_selects_text_and_leaves_the_marker() {
    use ppew_pdfcore::save::AnnotationKind::Highlight;
    let (mut win, _path) = opened_text("marker");
    let (from, to) = (on_page(&win, 5., 30.), on_page(&win, 190., 40.));
    win.press(&format!("annot-tool-{}", Tool::Marker as usize));
    win.drag(from, to);
    assert_eq!(anns(&win), [(Highlight, String::new())]);
    let rect = |w: &Win<PdfApp>| w.read(|v| v.annot.model.annotations[0].value.rect);
    let before = rect(&win);
    win.press("tool-select");
    // クリックなら今まで通り注釈を選べる。
    let at = on_page(&win, 30., 37.);
    win.press_at(at);
    assert_eq!(win.read(|v| v.annot.selected), Some(0));
    win.drag(at, to);
    assert_eq!(rect(&win), before);
    assert_eq!(win.read(|v| v.annot.selected), None);
    win.keys("secondary-c");
    let copied = win.update(|_, _, cx| cx.read_from_clipboard().and_then(|c| c.text()));
    assert!(copied.is_some_and(|t| t.contains("copy")));
}

#[test]
fn window_escape_confirms_an_annotation_text() {
    use ppew_pdfcore::save::AnnotationKind::FreeText;
    let (mut win, _path) = opened_text("esc");
    let at = on_page(&win, 20., 70.);
    double_click(&mut win, at);
    win.typ("ab");
    win.keys("escape");
    assert!(!win.shown("annot-text-field"));
    assert_eq!(anns(&win), [(FreeText, "ab".to_string())]);
}

/// 主な画面のボタンと欄に、役割と名前がある（188）。
#[test]
fn window_buttons_and_fields_are_named_for_screen_readers() {
    use gpui::Role;
    let (mut win, _dir) = opened("spoken");
    let s = win.spoken();
    s.has(Role::Button, "選ぶ");
    s.has(Role::Button, "機能を検索");
    s.has(Role::TextInput, "ページ番号");
    win.keys("secondary-f");
    win.spoken().has(Role::TextInput, "検索語");
}

#[test]
fn window_form_multiline_field_follows_the_caret() {
    let path = desk("form-scroll").join("f.pdf");
    let pdf = pdf_of(&[
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Annots [4 0 R] >>".to_string(),
        "<< /Type /Annot /Subtype /Widget /FT /Tx /Ff 4096 /T (a) /Rect [20 190 200 220] /DA (/Helv 10 Tf 0 g) >>".to_string(),
    ]);
    std::fs::write(&path, pdf).unwrap();
    let mut win = Win::open(1280., 800., move |_, cx| PdfApp::new(Some(path), cx));
    let at = on_page(&win, 100., 95.);
    double_click(&mut win, at);
    win.typ("a");
    for _ in 0..6 {
        win.keys("enter");
        win.typ("b");
    }
    let s = win.read(|v| {
        (
            v.field == crate::Field::Form,
            v.form.edit.text().to_string(),
            v.form.edit.cursor(),
            v.form.scroll.get(),
        )
    });
    assert!(s.3 > 0.0, "{s:?}");
}

#[test]
fn window_sign_dialog_buttons_are_reachable_in_a_low_window() {
    let path = desk("sign-low").join("a.pdf");
    std::fs::write(&path, crate::page_view::tests::tiny_pdf()).unwrap();
    let mut win = Win::open(900., 373., move |_, cx| PdfApp::new(Some(path), cx));
    win.update(|v, window, cx| v.sign_start(window, cx));
    let middle = gpui::point(gpui::px(450.), gpui::px(186.));
    win.cx.simulate_event(gpui::ScrollEvent {
        position: middle,
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-2000.))),
        ..Default::default()
    });
    win.settle();
    win.press("sign-cancel");
    assert!(win.read(|v| v.sign.is_none()));
}

#[test]
fn window_page_tools_wrap_in_a_narrow_window() {
    let path = desk("page-narrow").join("a.pdf");
    std::fs::write(&path, crate::page_view::tests::tiny_pdf()).unwrap();
    let mut win = Win::open(900., 700., move |_, cx| PdfApp::new(Some(path), cx));
    win.press("tab-page");
    win.press("page-split");
    assert!(win.shown("merge-run"));
    win.keys("escape");
    win.press("page-merge");
}

#[test]
fn window_search_list_follows_the_current_hit() {
    let (mut win, _dir) = opened("hitlist");
    win.keys("secondary-f");
    win.update(|v, _, cx| {
        v.search.hits = (0..50)
            .map(|_| ppew_pdfcore::search::SearchHit {
                page: 0,
                line: "abc".into(),
                start: 0,
                end: 1,
                x0: 0.,
                y0: 0.,
                x1: 1.,
                y1: 1.,
            })
            .collect();
        v.search.current = Some(0);
        cx.notify();
    });
    win.settle();
    let top = win.find("hit-row-0").unwrap().origin.y;
    win.update(|v, _, cx| {
        v.search.current = Some(40);
        cx.notify();
    });
    win.settle();
    let row = win.find("hit-row-40").unwrap().origin.y;
    assert!(
        row >= top && row < top + gpui::px(240.),
        "{row:?} {top:?}"
    );
}

#[test]
fn window_annotation_list_rows_stay_put_when_pressed() {
    let (mut win, _dir) = opened("annot-still");
    win.press("toggle-right");
    let area = win.read(|v| v.canvas_bounds.get()).unwrap();
    let at =
        |dx: f32, y: f32| gpui::point(area.center().x + gpui::px(dx), area.origin.y + gpui::px(y));
    for dx in [-18., 2.] {
        if win.read(|v| v.annot.tool != Some(Tool::Square)) {
            win.press(&format!("annot-tool-{}", Tool::Square as usize));
        }
        win.drag(at(dx, 17.), at(dx + 12., 27.));
    }
    win.press("tool-select");
    assert_eq!(win.read(|v| v.annot.model.annotations.len()), 2);
    win.update(|v, _, cx| {
        v.annot.selected = None;
        cx.notify();
    });
    win.settle();
    let before = win.find("ann-row-1").unwrap();
    win.press("ann-row-1");
    assert_eq!(win.read(|v| v.annot.selected), Some(1));
    assert_eq!(win.find("ann-row-1").unwrap(), before);
}

#[test]
fn window_merge_arrow_pressed_twice_keeps_moving_that_file() {
    let (mut win, _dir) = opened("merge-twice");
    win.update(|v, window, cx| v.merge_open(window, cx));
    let files = |v: &PdfApp| match v.merge.as_ref().map(|d| &d.kind) {
        Some(crate::merge_dialog::Kind::Merge { files, .. }) => files.clone(),
        _ => Vec::new(),
    };
    win.update(|v, _, cx| {
        if let Some(d) = v.merge.as_mut()
            && let crate::merge_dialog::Kind::Merge { files, .. } = &mut d.kind
        {
            files.extend([PathBuf::from("/x/b.pdf"), PathBuf::from("/x/c.pdf")]);
        }
        cx.notify();
    });
    win.settle();
    let first = win.read(files)[0].clone();
    let at = win.find("merge-down-0").unwrap().center();
    win.press_at(at);
    win.press_at(at);
    assert_eq!(win.read(files)[2], first);
}

#[test]
fn window_outline_list_shows_more_than_500() {
    let (mut win, _dir) = opened("outline-more");
    win.press("toggle-left");
    win.update(|v, _, cx| {
        v.tab = crate::ui_layout::LeftTab::Outline;
        v.outline = crate::navigation::OutlineState::Ready(
            (0..501)
                .map(|i| crate::navigation::OutlineRow {
                    title: format!("{i}"),
                    page: Some(0),
                    indent: 0.,
                })
                .collect(),
        );
        cx.notify();
    });
    win.settle();
    assert!(!win.shown("outline-row-500"));
    win.update(|v, _, cx| {
        v.outline_more += 1;
        cx.notify();
    });
    win.settle();
    assert!(win.find("outline-row-500").is_some());
}

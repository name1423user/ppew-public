use super::*;

fn geom() -> PageGeom {
    PageGeom {
        origin: [0.0, 0.0],
        width: 600.0,
        height: 800.0,
        rotation: 0,
    }
}

fn tmp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let d = std::env::temp_dir().join(format!("ppew-sigui-{tag}-{}-{nanos:x}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn line(n: usize) -> Vec<[f32; 2]> {
    (0..n)
        .map(|i| [i as f32 * 3.0, (i % 5) as f32 * 4.0])
        .collect()
}

fn blank() -> Vec<u8> {
    blank_pdf()
}

// 自作の PNG（保存だけの zlib、CRC は読む側が見ない）。
fn png(w: u32, h: u32) -> Vec<u8> {
    let raw: Vec<u8> = (0..h)
        .flat_map(|_| std::iter::once(0u8).chain((0..w * 3).map(|_| 200u8)))
        .collect();
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65535).peekable();
    while let Some(c) = chunks.next() {
        z.push(u8::from(chunks.peek().is_none()));
        z.extend((c.len() as u16).to_le_bytes());
        z.extend((!(c.len() as u16)).to_le_bytes());
        z.extend(c);
    }
    z.extend((b << 16 | a).to_be_bytes());
    let mut o = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |t: &[u8], d: &[u8]| {
        o.extend((d.len() as u32).to_be_bytes());
        o.extend(t);
        o.extend(d);
        o.extend([0; 4]);
    };
    let mut ihdr = Vec::new();
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    o
}

#[test]
fn signature_ui_settings_dir_per_os() {
    let home = Path::new("/h");
    let app = Path::new("/a");
    assert_eq!(
        signatures_dir(Platform::Mac, Some(home), None),
        Some(PathBuf::from(
            "/h/Library/Application Support/PPEWPDF/signatures"
        ))
    );
    assert_eq!(
        signatures_dir(Platform::Windows, None, Some(app)),
        Some(PathBuf::from("/a/PPEWPDF/signatures"))
    );
    assert_eq!(signatures_dir(Platform::Mac, None, Some(app)), None);
    assert_eq!(signatures_dir(Platform::Windows, Some(home), None), None);
}

#[test]
fn signature_ui_name_validation_edges() {
    assert_eq!(valid_name("  自分 "), Ok("自分".to_string()));
    assert_eq!(valid_name("   "), Err(NAME_EMPTY));
    assert!(valid_name(&"あ".repeat(NAME_MAX_CHARS)).is_ok());
    assert_eq!(valid_name(&"あ".repeat(NAME_MAX_CHARS + 1)), Err(NAME_LONG));
    assert_eq!(valid_name("a\nb"), Err(NAME_BAD));
    assert_eq!(valid_name("a\tb"), Err(NAME_BAD));
}

#[test]
fn signature_ui_pad_thins_clears_and_undoes() {
    let mut p = Pad::default();
    p.begin([10.0, 10.0]);
    p.add([10.1, 10.1]); // 近すぎて足さない
    p.add([20.0, 10.0]);
    p.end([30.0, 20.0]);
    assert_eq!(p.point_count(), 3);
    p.begin([50.0, 50.0]);
    p.end([50.0, 50.0]); // 点だけの線は捨てる
    assert_eq!(p.strokes().len(), 1);
    p.begin([1.0, 1.0]);
    p.end([9.0, 9.0]);
    p.undo();
    assert_eq!(p.strokes().len(), 1);
    p.clear();
    assert!(p.strokes().is_empty() && p.finish().is_none());
}

#[test]
fn signature_ui_pad_point_cap_exact_and_over() {
    let mut p = Pad::default();
    p.begin([0.0, 0.0]);
    for i in 1..MAX_INK_POINTS + 10 {
        p.add([i as f32 * 10.0, 0.0]);
    }
    assert_eq!(p.point_count(), MAX_INK_POINTS);
    p.begin([0.0, 5.0]); // 上限なら新しい線も始めない
    assert_eq!(p.strokes().len(), 1);
}

#[test]
fn signature_ui_finish_moves_origin_to_top_left() {
    let mut p = Pad::default();
    p.begin([100.0, 50.0]);
    p.end([120.0, 90.0]);
    let s = p.finish().unwrap();
    assert_eq!(s, vec![vec![[0.0, 0.0], [20.0, 40.0]]]);
}

#[test]
fn signature_ui_fit_keeps_aspect_and_centers() {
    // 横長の署名（200x50）を 100x100 の矩形へ: 倍率 0.5、縦に中央寄せ。
    let s = vec![vec![[0.0, 0.0], [200.0, 50.0]]];
    let f = fit_strokes(&s, [10.0, 10.0, 110.0, 110.0]).unwrap();
    assert_eq!(f, vec![vec![[10.0, 47.5], [110.0, 72.5]]]);
    for p in f.iter().flatten() {
        assert!(p[0] >= 10.0 && p[0] <= 110.0 && p[1] >= 10.0 && p[1] <= 110.0);
    }
}

#[test]
fn signature_ui_fit_handles_flat_and_degenerate() {
    let flat = vec![vec![[0.0, 5.0], [40.0, 5.0]]];
    let f = fit_strokes(&flat, [0.0, 0.0, 80.0, 20.0]).unwrap();
    assert_eq!(f, vec![vec![[0.0, 10.0], [80.0, 10.0]]]);
    let dot = vec![vec![[3.0, 3.0], [3.0, 3.0]]];
    assert_eq!(fit_strokes(&dot, [0.0, 0.0, 10.0, 10.0]), None);
    assert_eq!(fit_strokes(&[], [0.0, 0.0, 10.0, 10.0]), None);
    assert_eq!(fit_strokes(&flat, [0.0, 0.0, 0.0, 10.0]), None);
    let nan = vec![vec![[f32::NAN, 0.0], [1.0, 1.0]]];
    assert_eq!(fit_strokes(&nan, [0.0, 0.0, 10.0, 10.0]), None);
}

#[test]
fn signature_ui_store_roundtrip_list_delete() {
    let d = tmp_dir("store");
    let strokes = vec![line(6), line(3)];
    let a = register_ink(&d, "自分用", strokes.clone()).unwrap();
    assert_eq!(a.kind, Kind::Ink(strokes));
    assert_eq!(register_ink(&d, " 自分用 ", vec![line(2)]), Err(NAME_DUP));
    assert_eq!(register_ink(&d, "x\ny", vec![line(2)]), Err(NAME_BAD));
    assert_eq!(register_ink(&d, "空", vec![]), Err(NO_INK));
    register_ink(&d, "あ", vec![line(2)]).unwrap();
    let l = list(&d);
    assert_eq!(l.len(), 2);
    assert_eq!(l.iter().find(|r| r.name == "自分用"), Some(&a));
    // ファイル名に利用者の名前を使わない。
    for e in std::fs::read_dir(&d).unwrap() {
        assert!(!e.unwrap().file_name().to_string_lossy().contains("自分"));
    }
    delete(&d, &a.id).unwrap();
    assert_eq!(list(&d).len(), 1);
    assert_eq!(delete(&d, "../x"), Err(MISSING));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn signature_ui_list_skips_broken_files_and_limit() {
    let d = tmp_dir("broken");
    std::fs::write(d.join("abc.sig"), "garbage").unwrap();
    std::fs::write(d.join("zz.sig"), "ppew-sig 1\nink\nn\n0,0 1,1").unwrap(); // id が16進でない
    std::fs::write(d.join("ab.sig"), "ppew-sig 1\nink\nn\n0,0 nan,1").unwrap();
    std::fs::write(d.join("ac.sig"), "ppew-sig 1\nink\nn\n0,0 1,1").unwrap();
    let l = list(&d);
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].id, "ac");
    for i in 0..MAX_SIGNATURES {
        std::fs::write(
            d.join(format!("a{i:02x}.sig")),
            "ppew-sig 1\nink\nn\n0,0 1,1",
        )
        .unwrap();
    }
    assert_eq!(register_ink(&d, "新", vec![line(2)]), Err(TOO_MANY));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn signature_ui_image_limits_and_formats() {
    let small = png(4, 4);
    assert_eq!(check_image(&small, false), Ok(Ext::Png));
    assert_eq!(check_image(&small, true), Ok(Ext::Png));
    assert_eq!(check_image(b"GIF89a....", false), Err(IMAGE_BAD));
    assert_eq!(check_image(&[], false), Err(IMAGE_BAD));
    // 画素数の上限: ちょうど（宣言だけの PNG は中身が足りず断られる）と、1 つ超え。
    let max = Limits::default().max_image_pixels;
    let over = png_header(u32::try_from(max / 1000 + 1).unwrap_or(u32::MAX), 1000);
    assert_eq!(check_image(&over, false), Err(IMAGE_BAD));
    // バイト数の上限。
    let big = vec![0u8; Limits::default().max_input_bytes + 1];
    assert_eq!(check_image(&big, false), Err(IMAGE_BIG));
    assert_eq!(
        check_image(&vec![0u8; Limits::default().max_input_bytes], false),
        Err(IMAGE_BAD)
    );
}

fn png_header(w: u32, h: u32) -> Vec<u8> {
    let mut o = b"\x89PNG\r\n\x1a\n".to_vec();
    o.extend(13u32.to_be_bytes());
    o.extend(b"IHDR");
    o.extend(w.to_be_bytes());
    o.extend(h.to_be_bytes());
    o.extend([8, 2, 0, 0, 0, 0, 0, 0, 0]);
    o
}

#[test]
fn signature_ui_read_image_size_exact_and_over() {
    let d = tmp_dir("size");
    let f = d.join("a.png");
    std::fs::write(&f, [1u8; 10]).unwrap();
    assert!(read_image(&f, 10).is_ok());
    assert_eq!(read_image(&f, 9), Err(IMAGE_BIG));
    assert_eq!(read_image(&d.join("none.png"), 10), Err(IMAGE_BAD));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn signature_ui_register_image_and_place_both_kinds() {
    let d = tmp_dir("place");
    let src = d.join("s.png");
    std::fs::write(&src, png(8, 4)).unwrap();
    assert_eq!(
        register_image(&d, "画像", &d.join("s.txt"), false),
        Err(IMAGE_BAD)
    );
    let img = register_image(&d, "画像", &src, true).unwrap();
    assert_eq!(
        img.kind,
        Kind::Image {
            ext: Ext::Png,
            transparent: true
        }
    );
    let ink = register_ink(&d, "手書き", vec![line(5)]).unwrap();

    let pdf = blank();
    let rect = [10.0, 10.0, 90.0, 50.0];
    let a = place(&pdf, &ink, None, 0, &geom(), rect).unwrap();
    assert!(a.starts_with(&pdf) && a.len() > pdf.len(), "追記保存");
    assert!(String::from_utf8_lossy(&a[pdf.len()..]).contains("/Ink"));
    let bytes = image_bytes(&d, &img).unwrap();
    let b = place(&pdf, &img, Some(&bytes), 0, &geom(), rect).unwrap();
    assert!(b.starts_with(&pdf) && String::from_utf8_lossy(&b[pdf.len()..]).contains("/Stamp"));
    assert_eq!(place(&pdf, &img, None, 0, &geom(), rect), Err(MISSING));
    assert_eq!(place(&pdf, &ink, None, 5, &geom(), rect), Err(BROKEN_PLACE));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn signature_ui_place_and_write_makes_backup_and_replaces() {
    let d = tmp_dir("write");
    let ink = register_ink(&d, "手書き", vec![line(5)]).unwrap();
    let f = d.join("a.pdf");
    std::fs::write(&f, blank()).unwrap();
    let job = |backup| PlaceJob {
        file: f.clone(),
        backup,
        dir: d.clone(),
        sig: ink.clone(),
        page: 0,
        geom: geom(),
        rect: [10.0, 10.0, 90.0, 50.0],
        password: None,
    };
    place_and_write(job(true)).unwrap();
    let key = ppew_ui::files::file_key(&f);
    let kept = ppew_ui::files::list(&crate::autosave::backup_dir().unwrap())
        .unwrap()
        .into_iter()
        .find(|(_, k, _)| *k == key)
        .unwrap()
        .0;
    assert_eq!(std::fs::read(kept).unwrap(), blank());
    assert!(std::fs::read(&f).unwrap().len() > blank().len());
    // 失敗したら元のファイルは変わらない。
    let before = std::fs::read(&f).unwrap();
    let mut bad = job(false);
    bad.page = 9;
    assert!(place_and_write(bad).is_err());
    assert_eq!(std::fs::read(&f).unwrap(), before);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn signature_ui_placing_needs_a_big_enough_drag() {
    let sig = Registered {
        id: "a".into(),
        name: "n".into(),
        kind: Kind::Ink(vec![line(2)]),
    };
    let mut p = Placing::new(sig);
    p.press(1, [10.0, 10.0]);
    p.moved([10.0 + MIN_DRAG, 10.0 + MIN_DRAG]);
    assert_eq!(p.release(), Some((1, [10.0, 10.0, 22.0, 22.0])));
    p.press(0, [10.0, 10.0]);
    p.moved([10.0 + MIN_DRAG - 0.5, 40.0]);
    assert_eq!(p.release(), None);
    assert!(p.notice.is_some());
}

#[test]
fn signature_ui_click_places_a_default_size_inside_the_page() {
    let mut p = Placing::new(Registered {
        id: "a".into(),
        name: "n".into(),
        kind: Kind::Ink(vec![line(2)]),
    });
    p.press(0, [100.0, 100.0]);
    p.moved([103.0, 102.0]);
    assert_eq!(p.release(), Some((0, [100.0, 100.0, 100.0, 100.0])));
    let page = (595.0, 842.0);
    assert_eq!(
        click_rect([300.0, 400.0], [150.0, 60.0], page),
        [225.0, 370.0, 375.0, 430.0]
    );
    assert_eq!(
        click_rect([5.0, 5.0], [150.0, 60.0], page),
        [0.0, 0.0, 150.0, 60.0]
    );
    assert_eq!(
        click_rect([594.0, 841.0], [150.0, 60.0], page),
        [445.0, 782.0, 595.0, 842.0]
    );
    // ページより大きい枠は左上に合わせる。
    assert_eq!(
        click_rect([50.0, 50.0], [150.0, 60.0], (100.0, 40.0)),
        [0.0, 0.0, 150.0, 60.0]
    );
    assert_eq!(click_size(None, &p.sig), [150.0, 60.0]);
}

#[test]
fn signature_ui_register_submit_reports_why() {
    let d = tmp_dir("submit");
    let mut r = Register::default();
    assert_eq!(r.submit(None), None);
    assert_eq!(r.notice, Some(NO_DIR));
    assert_eq!(r.submit(Some(&d)), None);
    assert_eq!(r.notice, Some(NO_INK));
    r.image_mode = true;
    r.select_image(PathBuf::from("a.gif"));
    assert_eq!(r.notice, Some(IMAGE_BAD));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn signature_ui_encrypted_pdf_says_so() {
    let plain = blank_pdf();
    let marker = b"/Root 1 0 R";
    let at = plain
        .windows(marker.len())
        .position(|w| w == marker)
        .unwrap()
        + marker.len();
    let mut enc = plain;
    enc.splice(at..at, *b" /Encrypt << /Filter /Standard >>");
    let reg = Registered {
        id: "1".into(),
        name: "n".into(),
        kind: Kind::Ink(vec![vec![[0.0, 0.0], [10.0, 10.0]]]),
    };
    let geom = PageGeom {
        origin: [0.0, 0.0],
        width: 100.0,
        height: 100.0,
        rotation: 0,
    };
    let r = place(&enc, &reg, None, 0, &geom, [10.0, 10.0, 60.0, 40.0]);
    assert_eq!(r, Err(crate::sign_cert_ui::ENCRYPTED_TEXT));
    let v = [("x".to_string(), "y".to_string())];
    assert_eq!(
        crate::form_ui::save_values(&enc, &v),
        Err(crate::sign_cert_ui::ENCRYPTED_TEXT)
    );
}

#[test]
fn signature_ui_placed_signature_moves_resizes_and_reopens() {
    use crate::annotate_ui::{AnnotState, resized_rect};
    use crate::reader_mode::Mode;
    use ppew_pdfcore::save::{load_annotations, save_changes};

    let limits = Limits::default();
    let geom = PageGeom {
        origin: [0.0, 0.0],
        width: 100.0,
        height: 100.0,
        rotation: 0,
    };
    let ink = Registered {
        id: "a".into(),
        name: "n".into(),
        kind: Kind::Ink(vec![vec![[0.0, 0.0], [20.0, 10.0]]]),
    };
    let placed = place(&blank_pdf(), &ink, None, 0, &geom, [10.0, 10.0, 50.0, 30.0]).unwrap();

    let mut st = AnnotState::default();
    st.init_pages(&[(100.0, 100.0)]);
    st.model.annotations = load_annotations(&placed, &limits).unwrap();
    let rect = |st: &AnnotState| st.model.annotations[0].value.rect;
    let first = rect(&st);
    assert_eq!(first, [9.25, 69.25, 50.75, 90.75]);
    // 本体をつかんで動かす。
    assert!(st.select_at(Mode::Edit, &geom, 0, [20.0, 20.0]));
    st.drag([30.0, 40.0]);
    assert!(st.drop_move(Mode::Edit, &geom));
    let moved = [19.25, 49.25, 60.75, 70.75];
    assert_eq!(rect(&st), moved);
    // 右下のつまみ（表示で [60.75, 50.75]）を引く。左上は動かず、縦横比は保つ。
    assert!(st.select_at(Mode::Edit, &geom, 0, [61.0, 51.0]));
    assert!(st.moving.is_some_and(|m| m.resize));
    st.drag([102.5, 51.0]);
    assert!(st.drop_move(Mode::Edit, &geom));
    let sized = rect(&st);
    let size = |r: [f32; 4]| (r[2] - r[0], r[3] - r[1]);
    assert_eq!((sized[0], sized[3]), (moved[0], moved[3]), "左上は動かない");
    assert!(size(sized).0 > size(moved).0);
    assert!((size(sized).0 / size(sized).1 - size(moved).0 / size(moved).1).abs() < 1e-3);

    let saved = save_changes(&placed, &st.model, &limits).unwrap();
    assert!(saved.starts_with(&placed), "追記保存");
    let back = load_annotations(&saved, &limits).unwrap();
    // PDF には丸めて書くので、許容差で比べる。
    let near = |a: &[f32], b: &[f32]| {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01)
    };
    assert!(near(&back[0].value.rect, &sized));
    let points = |g: &Geometry| match g {
        Geometry::Strokes(s) => s.concat().concat(),
        _ => Vec::new(),
    };
    let made = points(&st.model.annotations[0].value.geometry);
    assert_eq!(made.len(), 4);
    assert!(near(&points(&back[0].value.geometry), &made));

    assert!(st.undo(Mode::Edit) && st.undo(Mode::Edit));
    assert_eq!(rect(&st), first);
    assert!(st.redo(Mode::Edit));
    assert_eq!(rect(&st), moved);

    // キーボード・ページの端・小さくしすぎ。
    assert!(st.resize_selected(Mode::Edit, &geom, 10.0, 0.0));
    assert_eq!(rect(&st)[3], moved[3]);
    assert!(rect(&st)[2] > moved[2]);
    assert!(!st.resize_selected(Mode::Reader, &geom, 10.0, 0.0));
    let plain = [10.0, 70.0, 50.0, 90.0];
    let big = resized_rect(&geom, plain, [0.0, 0.0], [500.0, 0.0]);
    assert_eq!((big[0], big[2], big[3]), (10.0, 100.0, 90.0));
    let small = resized_rect(&geom, plain, [0.0, 0.0], [-500.0, 0.0]);
    assert_eq!(small, [10.0, 86.0, 18.0, 90.0]);
    // 回転したページでも、見た目の左上が動かない。
    let turned = PageGeom {
        rotation: 90,
        ..geom
    };
    let shown = turned.rect_to_display(first);
    let grown = turned.rect_to_display(resized_rect(&turned, first, [0.0, 0.0], [4.0, 0.0]));
    assert_eq!(grown[..2], shown[..2]);
    assert!(grown[2] > shown[2] && grown[3] > shown[3]);
}

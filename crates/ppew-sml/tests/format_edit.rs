//! SH-M3-4a（PLAN sheets M3-T03、AC-011）: 書式の操作と元に戻す・やり直す・保存の扱い。
#![allow(clippy::disallowed_methods)]
use ppew_sml::*;
use std::time::Instant;

const LAST_ROW: i32 = 1_048_576;
const LAST_COL: i32 = 16_384;
/// 時間の上限（ふだんの数十倍。負荷があっても落ちず、セルを1つずつ作る遅さだけを捕まえる）。
const SLOW_MS: u128 = 30_000;

fn read(name: &str) -> Vec<u8> {
    let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(p).unwrap()
}

fn open(name: &str) -> (Vec<u8>, Workbook) {
    let b = read(name);
    let wb = open_xlsx_bytes(&b).unwrap();
    (b, wb)
}

fn fmt(range: CellRange, change: FormatChange) -> Edit {
    Edit::SetFormat {
        sheet: 0,
        range,
        change,
    }
}

/// 何も変えずに保存したもの（比べる基準）。
fn untouched_save(orig: &[u8]) -> Vec<u8> {
    save_xlsx_preserving(orig, &open_xlsx_bytes(orig).unwrap()).unwrap()
}

/// 書式の無いセル（cell_style は既定のフォント名も返す）。
fn plain(wb: &Workbook) -> CellFmt {
    CellFmt {
        font_name: wb.cell_style(0, 100, 100).font_name,
        ..CellFmt::default()
    }
}

fn side(width: f32, color: u32, style: LineStyle) -> Option<BorderSide> {
    Some(BorderSide {
        width,
        color,
        style,
    })
}

#[test]
fn format_edit_each_item_is_reflected_in_cell_style() {
    let (_, mut wb) = open("preserve_parts.xlsx");
    let change = FormatChange {
        num_fmt: Some(NUM_FMT_PERCENT.into()),
        font_name: Some("Arial".into()),
        size: Some(14),
        bold: Some(true),
        italic: Some(true),
        underline: Some(true),
        text_color: Some(Some(0x112233)),
        fill: Some(Some(0xFFEE00)),
        h_align: Some(HAlign::Center),
        v_align: Some(VAlign::Top),
        wrap: Some(true),
        border: Some(BorderChange {
            target: BorderTarget::All,
            line: Some((LineStyle::MediumDashed, 0x0000FF)),
        }),
    };
    wb.apply(fmt((10, 2, 11, 3), change)).unwrap();
    let line = side(2.0, 0x0000FF, LineStyle::MediumDashed);
    let want = CellFmt {
        bold: true,
        italic: true,
        underline: true,
        size: 14.0,
        font_name: Some("Arial".into()),
        text_color: Some(0x112233),
        fill: Some(0xFFEE00),
        h_align: HAlign::Center,
        v_align: VAlign::Top,
        wrap: true,
        num_fmt: "0%".into(),
        left: line,
        right: line,
        top: line,
        bottom: line,
    };
    for (r, c) in [(9, 1), (9, 2), (10, 1), (10, 2)] {
        assert_eq!(wb.cell_style(0, r, c), want, "({r}, {c})");
    }
    // 範囲の外は変わらない。
    assert_eq!(wb.cell_style(0, 9, 3), plain(&wb));
    assert_eq!(wb.cell_style(0, 11, 1), plain(&wb));
}

#[test]
fn format_edit_only_given_items_change() {
    let (_, mut wb) = open("preserve_parts.xlsx");
    wb.apply(fmt(
        (10, 2, 10, 2),
        FormatChange {
            bold: Some(true),
            fill: Some(Some(0x00FF00)),
            ..Default::default()
        },
    ))
    .unwrap();
    wb.apply(fmt(
        (10, 2, 10, 2),
        FormatChange {
            italic: Some(true),
            fill: Some(None),
            ..Default::default()
        },
    ))
    .unwrap();
    let s = wb.cell_style(0, 9, 1);
    assert_eq!((s.bold, s.italic, s.fill), (true, true, None));
}

#[test]
fn format_edit_number_formats_change_the_text() {
    let (_, mut wb) = open("preserve_parts.xlsx");
    // 1234.5 だと IronCalc は ¥1,234（偶数への丸め）、Excel は ¥1,235。既知の差なので端数のない値にしない
    wb.set_input(0, 10, 1, "1234.56").unwrap();
    wb.set_input(0, 11, 1, "46023.75").unwrap();
    let mut texts = Vec::new();
    for code in [
        NUM_FMT_NUMBER,
        NUM_FMT_CURRENCY,
        NUM_FMT_PERCENT,
        NUM_FMT_DATE,
        NUM_FMT_TIME,
        "0.0\"kg\"",
        NUM_FMT_GENERAL,
    ] {
        wb.apply(fmt(
            (10, 1, 11, 1),
            FormatChange {
                num_fmt: Some(code.into()),
                ..Default::default()
            },
        ))
        .unwrap();
        assert_eq!(wb.cell_style(0, 9, 0).num_fmt, code);
        texts.push((wb.cell_text(0, 10, 1), wb.cell_text(0, 11, 1)));
    }
    let t = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(
        texts,
        vec![
            t("1,234.56", "46,023.75"),
            t("¥1,235", "¥46,024"),
            t("123456%", "4602375%"),
            t("1903/5/18", "2026/1/1"),
            t("13:26:24", "18:00:00"),
            t("1234.6kg", "46023.8kg"),
            t("1234.56", "46023.75"),
        ]
    );
}

#[test]
fn format_edit_borders_outline_sides_all_and_clear() {
    let (_, mut wb) = open("preserve_parts.xlsx");
    let thin = side(1.0, 0xFF0000, LineStyle::Thin);
    let border = |target, line| {
        fmt(
            (10, 2, 12, 4),
            FormatChange {
                border: Some(BorderChange { target, line }),
                ..Default::default()
            },
        )
    };
    let sides = |wb: &Workbook, r, c| {
        let s = wb.cell_style(0, r, c);
        (s.top, s.bottom, s.left, s.right)
    };
    wb.apply(border(
        BorderTarget::Outline,
        Some((LineStyle::Thin, 0xFF0000)),
    ))
    .unwrap();
    // B10（左上）・C11（中）・D12（右下）・C10（上辺の中）
    assert_eq!(sides(&wb, 9, 1), (thin, None, thin, None));
    assert_eq!(sides(&wb, 10, 2), (None, None, None, None));
    assert_eq!(sides(&wb, 11, 3), (None, thin, None, thin));
    assert_eq!(sides(&wb, 9, 2), (thin, None, None, None));
    wb.undo().unwrap();

    for (target, want) in [
        (BorderTarget::Top, (thin, None, None, None)),
        (BorderTarget::Bottom, (None, None, None, None)),
        (BorderTarget::Left, (None, None, thin, None)),
        (BorderTarget::Right, (None, None, None, None)),
    ] {
        wb.apply(border(target, Some((LineStyle::Thin, 0xFF0000))))
            .unwrap();
        assert_eq!(sides(&wb, 9, 1), want, "{target:?}");
        wb.undo().unwrap();
    }

    wb.apply(border(BorderTarget::All, Some((LineStyle::Thin, 0xFF0000))))
        .unwrap();
    assert_eq!(sides(&wb, 10, 2), (thin, thin, thin, thin));
    // 外枠だけ消すと、中の線は残る。
    wb.apply(border(BorderTarget::Outline, None)).unwrap();
    assert_eq!(sides(&wb, 9, 1), (None, thin, None, thin));
    assert_eq!(sides(&wb, 10, 2), (thin, thin, thin, thin));
    wb.apply(border(BorderTarget::All, None)).unwrap();
    assert_eq!(sides(&wb, 10, 2), (None, None, None, None));
}

#[test]
fn format_edit_merge_and_unmerge() {
    let (_, mut wb) = open("preserve_parts.xlsx");
    let before = wb.merges(0);
    let a = wb
        .apply(Edit::Merge {
            sheet: 0,
            range: (10, 2, 11, 4),
        })
        .unwrap();
    assert!(wb.merges(0).contains(&(9, 1, 10, 3)));
    assert_eq!(wb.merges(0).len(), before.len() + 1);
    assert!(a.warnings.is_empty());
    wb.apply(Edit::Unmerge {
        sheet: 0,
        range: (11, 3, 11, 3),
    })
    .unwrap();
    assert_eq!(wb.merges(0), before);
    wb.undo().unwrap();
    assert!(wb.merges(0).contains(&(9, 1, 10, 3)));
    wb.undo().unwrap();
    assert_eq!(wb.merges(0), before);
    wb.redo().unwrap();
    assert!(wb.merges(0).contains(&(9, 1, 10, 3)));
}

fn merge(range: CellRange) -> Edit {
    Edit::Merge { sheet: 0, range }
}

/// SH-M5-4c5: 結合の控えは一覧を写さず長さだけ持つ。結合・結合の解除・書式を混ぜて元に戻す・やり直す
/// と、結合の一覧（並びを含む）と保存したバイト列が各歩で前と同じ。
#[test]
fn format_edit_merge_steps_undo_redo_keep_list_and_bytes() {
    let (orig, mut wb) = open("preserve_parts.xlsx");
    let edits = [
        merge((10, 2, 11, 4)),
        merge((20, 1, 20, 3)),
        merge((30, 5, 32, 5)),
        Edit::Unmerge {
            sheet: 0,
            range: (20, 2, 20, 2),
        },
        fmt(
            (30, 5, 30, 5),
            FormatChange {
                bold: Some(true),
                ..Default::default()
            },
        ),
        merge((40, 1, 41, 2)),
        merge((20, 2, 21, 3)),
    ];
    let mut states = vec![(wb.merges(0), save_xlsx_preserving(&orig, &wb).unwrap())];
    for e in edits {
        wb.apply(e).unwrap();
        states.push((wb.merges(0), save_xlsx_preserving(&orig, &wb).unwrap()));
    }
    assert_eq!(states[0].1, untouched_save(&orig));
    // 足した結合は一覧の後ろに付く（保存の XML の順）
    let last = states[7].0.clone();
    assert_eq!(&last[last.len() - 2..], &[(39, 0, 40, 1), (19, 1, 20, 2)]);
    for i in (0..7).rev() {
        wb.undo().unwrap();
        assert_eq!(wb.merges(0), states[i].0, "{i} 歩目まで戻した");
        assert_eq!(
            save_xlsx_preserving(&orig, &wb).unwrap(),
            states[i].1,
            "{i}"
        );
    }
    for (i, s) in states.iter().enumerate().skip(1) {
        wb.redo().unwrap();
        assert_eq!(wb.merges(0), s.0, "{i} 歩目をやり直した");
        assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), s.1, "{i}");
    }
    // 重なる結合は IronCalc と同じ文言で断り、履歴に積まない
    let e = wb.apply(merge((41, 2, 42, 3))).unwrap_err();
    assert_eq!(e, "Range intersects the merged cell at row 40, column 1");
    wb.undo().unwrap();
    assert_eq!(wb.merges(0), states[6].0);
}

/// SH-M5-4c5: 結合を1つずつ当てる時間が件数にほぼ比例する（前は 2 乗で、1 万個 112ms・10 万個 10 秒）。
/// `cargo test -p ppew-sml --release --test format_edit -- --ignored merge_many --nocapture`
#[test]
#[ignore]
fn format_edit_merge_many_one_by_one_is_linear() {
    let run = |n: i32| {
        let mut wb = new_workbook().unwrap();
        // 左上に中身と太字（行がセルで増える形。行を全部なめると 2 乗になる）
        let cells: Vec<_> = (1..=n).map(|r| (r, 1, format!("v{r}"))).collect();
        wb.apply(Edit::SetInputs { sheet: 0, cells }).unwrap();
        // 太字は範囲の書式の長方形で持つ（どちらの件数でも。長方形のあるシートは操作のたびに
        // こぼれを確かめるので、全セルをなめると 2 乗になる）
        wb.set_wide_min_cells(1);
        wb.apply(fmt(
            (1, 1, n, 1),
            FormatChange {
                bold: Some(true),
                ..Default::default()
            },
        ))
        .unwrap();
        let t = Instant::now();
        for r in 1..=n {
            wb.apply(merge((r, 1, r, 3))).unwrap();
        }
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(wb.merges(0).len(), n as usize);
        assert!(wb.cell_style(0, n as u32 - 1, 2).bold);
        ms
    };
    let small = run(10_000);
    let big = run(100_000);
    println!(
        "結合 1 万個 {small:.0} ms、10 万個 {big:.0} ms（{:.1} 倍）",
        big / small
    );
    assert!(big / small < 25.0, "件数の 10 倍で {:.1} 倍", big / small);
}

#[test]
fn format_edit_merge_moves_content_to_anchor_and_undo_puts_it_back() {
    let (_, mut wb) = open("preserve_parts.xlsx");
    wb.set_input(0, 11, 3, "=1+2").unwrap();
    wb.set_input(0, 12, 1, "=C11*2").unwrap();
    let a = wb
        .apply(Edit::Merge {
            sheet: 0,
            range: (10, 2, 11, 3),
        })
        .unwrap();
    assert_eq!(wb.cell_input(0, 10, 2), "=1+2");
    assert_eq!(wb.cell_input(0, 11, 3), "");
    assert!(a.cells.contains(&(0, 10, 2)) && a.cells.contains(&(0, 11, 3)));
    // 移った後は C11 が空なので、参照していた A12 は 0。
    assert_eq!(wb.value(0, 12, 1), Value::Number(0.0));
    wb.undo().unwrap();
    assert_eq!(wb.cell_input(0, 10, 2), "");
    assert_eq!(wb.cell_input(0, 11, 3), "=1+2");
    assert_eq!(wb.value(0, 12, 1), Value::Number(6.0));
}

#[test]
fn format_edit_merge_with_two_contents_is_rejected_and_not_recorded() {
    let (_, mut wb) = open("preserve_parts.xlsx");
    wb.set_input(0, 10, 2, "a").unwrap();
    wb.set_input(0, 11, 3, "b").unwrap();
    let before = wb.merges(0);
    assert!(
        wb.apply(Edit::Merge {
            sheet: 0,
            range: (10, 2, 11, 3),
        })
        .is_err()
    );
    assert_eq!(wb.merges(0), before);
    assert_eq!(wb.cell_input(0, 10, 2), "a");
    assert_eq!(wb.cell_input(0, 11, 3), "b");
    // 履歴の先頭は2つ目の入力のまま。
    wb.undo().unwrap();
    assert_eq!(wb.cell_input(0, 11, 3), "");
    assert_eq!(wb.cell_input(0, 10, 2), "a");
}

#[test]
fn format_edit_undo_redo_returns_cells_and_style() {
    let (_, mut wb) = open("preserve_parts.xlsx");
    let orig = wb.cell_style(0, 0, 0);
    let bold = FormatChange {
        bold: Some(true),
        ..Default::default()
    };
    let a = wb.apply(fmt((1, 1, 2, 2), bold)).unwrap();
    assert_eq!(a.cells, vec![(0, 1, 1), (0, 1, 2), (0, 2, 1), (0, 2, 2)]);
    assert!(wb.cell_style(0, 0, 0).bold);
    let u = wb.undo().unwrap().unwrap();
    assert_eq!(u.cells, a.cells);
    assert_eq!(wb.cell_style(0, 0, 0), orig);
    assert!(!wb.cell_style(0, 1, 1).bold);
    let r = wb.redo().unwrap().unwrap();
    assert_eq!(r.cells, a.cells);
    assert!(wb.cell_style(0, 1, 1).bold);
    // すでに太字の範囲に太字を当てても、変わったセルは無い。
    let again = wb
        .apply(fmt(
            (1, 1, 2, 2),
            FormatChange {
                bold: Some(true),
                ..Default::default()
            },
        ))
        .unwrap();
    assert!(again.cells.is_empty());
}

#[test]
fn format_edit_full_column_is_one_step_and_fast() {
    let (orig, mut wb) = open("5000rows.xlsx");
    let t = Instant::now();
    let a = wb
        .apply(fmt(
            (1, 1, LAST_ROW, 2),
            FormatChange {
                bold: Some(true),
                fill: Some(Some(0xFFFF00)),
                ..Default::default()
            },
        ))
        .unwrap();
    let ms = t.elapsed().as_millis();
    // 速さは数で確かめる: セルを持つところだけを返す（5000 行 × 2 列。行を1つずつ作れば 2 百万）。
    // 時間は負荷で揺れるので、1つずつ作ったときの桁違いの遅さだけを捕まえる上限にする。
    assert!(ms < SLOW_MS, "列全体の書式に {ms} ms");
    assert_eq!(a.cells.len(), 10_000);
    for r in [0, 4999, 5000, (LAST_ROW - 1) as u32] {
        let s = wb.cell_style(0, r, 1);
        assert!(s.bold && s.fill == Some(0xFFFF00), "行 {r}");
    }
    assert!(!wb.cell_style(0, 0, 2).bold);
    // 保存も数万セルを1回なめるだけ（1セルずつ頭から探さない）。開き直すと列の書式も残る（SH-M5-1d）
    let t = Instant::now();
    let saved = save_xlsx_preserving(&orig, &wb).unwrap();
    let ms = t.elapsed().as_millis();
    assert!(ms < SLOW_MS, "列全体の書式の保存に {ms} ms");
    let back = open_xlsx_bytes(&saved).unwrap();
    for r in [0, 4999, 5000, (LAST_ROW - 1) as u32] {
        let s = back.cell_style(0, r, 1);
        assert!(s.bold && s.fill == Some(0xFFFF00), "開き直した行 {r}");
    }
    assert!(!back.cell_style(0, 0, 2).bold);
    let t = Instant::now();
    wb.undo().unwrap();
    let ms = t.elapsed().as_millis();
    assert!(ms < SLOW_MS, "元に戻すのに {ms} ms");
    assert!(!wb.can_undo());
    assert!(!wb.cell_style(0, (LAST_ROW - 1) as u32, 1).bold);
    assert!(!wb.cell_style(0, 0, 0).bold);
    assert_eq!(
        save_xlsx_preserving(&orig, &wb).unwrap(),
        untouched_save(&orig)
    );
}

#[test]
fn format_edit_full_row_is_one_step() {
    let (orig, mut wb) = open("preserve_parts.xlsx");
    let t = Instant::now();
    wb.apply(fmt(
        (3, 1, 4, LAST_COL),
        FormatChange {
            italic: Some(true),
            ..Default::default()
        },
    ))
    .unwrap();
    assert!(t.elapsed().as_millis() < SLOW_MS);
    for c in [0, 100, (LAST_COL - 1) as u32] {
        assert!(wb.cell_style(0, 2, c).italic, "列 {c}");
        assert!(wb.cell_style(0, 3, c).italic, "列 {c}");
    }
    assert!(!wb.cell_style(0, 4, 0).italic);
    wb.undo().unwrap();
    assert!(!wb.can_undo());
    assert!(!wb.cell_style(0, 2, 100).italic);
    assert_eq!(
        save_xlsx_preserving(&orig, &wb).unwrap(),
        untouched_save(&orig)
    );
}

#[test]
fn format_edit_column_without_header_is_fast_and_keeps_header() {
    // 見出しを除いた列（A2:A1048576）は列の書式＋見出しの固定で1歩（セルを1つずつ作らない）
    let (orig, mut wb) = open("5000rows.xlsx");
    let head = wb.cell_style(0, 0, 0);
    let empty_above = wb.cell_style(0, 0, 3);
    let t = Instant::now();
    wb.apply(fmt(
        (2, 1, LAST_ROW, 1),
        FormatChange {
            bold: Some(true),
            ..Default::default()
        },
    ))
    .unwrap();
    let ms = t.elapsed().as_millis();
    assert!(ms < SLOW_MS, "A2:A1048576 に {ms} ms");
    assert_eq!(wb.cell_style(0, 0, 0), head);
    assert!(!head.bold);
    for r in [1, 4999, 5000, (LAST_ROW - 1) as u32] {
        assert!(wb.cell_style(0, r, 0).bold, "行 {r}");
    }
    assert!(!wb.cell_style(0, 1, 1).bold);
    wb.undo().unwrap();
    assert!(!wb.cell_style(0, (LAST_ROW - 1) as u32, 0).bold);
    assert_eq!(
        save_xlsx_preserving(&orig, &wb).unwrap(),
        untouched_save(&orig)
    );

    // 行の右側全部（C3:XFD4）も同じ。左の A3・B3 は変わらない。
    wb.apply(fmt(
        (3, 3, 4, LAST_COL),
        FormatChange {
            fill: Some(Some(0x00FF00)),
            ..Default::default()
        },
    ))
    .unwrap();
    assert_eq!(wb.cell_style(0, 2, 3).fill, Some(0x00FF00));
    assert_eq!(
        wb.cell_style(0, 3, (LAST_COL - 1) as u32).fill,
        Some(0x00FF00)
    );
    assert_eq!(wb.cell_style(0, 2, 0).fill, None);
    assert_eq!(wb.cell_style(0, 2, 1).fill, None);
    assert_eq!(wb.cell_style(0, 0, 3), empty_above);
    wb.undo().unwrap();
    assert_eq!(
        save_xlsx_preserving(&orig, &wb).unwrap(),
        untouched_save(&orig)
    );
}

#[test]
fn format_edit_whole_sheet_is_one_step() {
    let (orig, mut wb) = open("preserve_parts.xlsx");
    let used = (0..200)
        .flat_map(|r| (0..50).map(move |c| (r, c)))
        .filter(|&(r, c)| wb.value(0, r + 1, c + 1) != Value::Empty)
        .count();
    let t = Instant::now();
    let a = wb
        .apply(fmt(
            (1, 1, LAST_ROW, LAST_COL),
            FormatChange {
                underline: Some(true),
                ..Default::default()
            },
        ))
        .unwrap();
    let ms = t.elapsed().as_millis();
    // セルを持つところだけを返す（1つずつ作れば 170 億）
    assert_eq!(a.cells.len(), used);
    assert!(ms < SLOW_MS, "シート全体の書式に {ms} ms");
    assert!(wb.cell_style(0, 0, 0).underline);
    assert!(
        wb.cell_style(0, (LAST_ROW - 1) as u32, (LAST_COL - 1) as u32)
            .underline
    );
    wb.undo().unwrap();
    assert!(!wb.cell_style(0, 0, 0).underline);
    assert_eq!(
        save_xlsx_preserving(&orig, &wb).unwrap(),
        untouched_save(&orig)
    );
}

/// `PPEW_DUMP_TMP=<フォルダ>` があるとき、保存したものをそこへ書く（openpyxl などで確かめる用）。
fn dump(name: &str, bytes: &[u8]) {
    if let Some(d) = std::env::var_os("PPEW_DUMP_TMP") {
        std::fs::write(std::path::Path::new(&d).join(name), bytes).unwrap();
    }
}

/// 保存したファイルの部品（文字）。
fn part(bytes: &[u8], name: &str) -> String {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut f = z.by_name(name).unwrap();
    let mut s = String::new();
    std::io::Read::read_to_string(&mut f, &mut s).unwrap();
    s
}

/// `orig` の styles.xml の `<{pool} ...>...</{pool}>` の中身（足した分を比べる）。
fn pool(styles: &str, name: &str) -> String {
    let a = styles.find(&format!("<{name}")).unwrap();
    let a = a + styles[a..].find('>').unwrap() + 1;
    let b = styles.find(&format!("</{name}>")).unwrap();
    styles[a..b].to_string()
}

/// 元の一覧の中身がそのまま先頭に残り、足した分が `added` であること。
fn assert_added(orig: &str, saved: &str, name: &str, count: usize, added: &str) {
    let (o, s) = (pool(orig, name), pool(saved, name));
    assert_eq!(s, format!("{o}{added}"), "{name}");
    assert!(
        saved.contains(&format!("<{name} count=\"{count}\">")),
        "{name}: {saved}"
    );
}

#[test]
fn format_edit_save_writes_styles_cells_and_merges() {
    let (orig, mut wb) = open("style_basic.xlsx");
    wb.apply(fmt(
        (1, 1, 1, 1),
        FormatChange {
            italic: Some(true),
            ..Default::default()
        },
    ))
    .unwrap();
    // 空のセルに書式だけ
    wb.apply(fmt(
        (30, 5, 30, 5),
        FormatChange {
            num_fmt: Some(NUM_FMT_DATE.into()),
            fill: Some(Some(0x123456)),
            ..Default::default()
        },
    ))
    .unwrap();
    wb.apply(Edit::Merge {
        sheet: 0,
        range: (30, 1, 31, 2),
    })
    .unwrap();
    let saved = save_xlsx_preserving(&orig, &wb).unwrap();
    dump("format_cells_merges.xlsx", &saved);
    let (os, ss) = (part(&orig, "xl/styles.xml"), part(&saved, "xl/styles.xml"));
    assert_added(
        &os,
        &ss,
        "fonts",
        4,
        r#"<font><b/><i/><sz val="11"/><name val="Calibri"/></font>"#,
    );
    assert_added(
        &os,
        &ss,
        "fills",
        4,
        r#"<fill><patternFill patternType="solid"><fgColor rgb="FF123456"/><bgColor indexed="64"/></patternFill></fill>"#,
    );
    assert_added(&os, &ss, "borders", 2, "");
    assert_added(
        &os,
        &ss,
        "cellXfs",
        7,
        concat!(
            r#"<xf numFmtId="0" fontId="3" fillId="0" borderId="0" xfId="0" applyFont="1"/>"#,
            r#"<xf numFmtId="164" fontId="0" fillId="3" borderId="0" xfId="0" applyNumberFormat="1" applyFill="1"/>"#
        ),
    );
    // numFmts は無かったので styleSheet の最初の子として足す
    assert!(
        ss.contains(
            r#"<numFmts count="1"><numFmt numFmtId="164" formatCode="yyyy/m/d"/></numFmts><fonts"#
        ),
        "{ss}"
    );
    let sheet = part(&saved, "xl/worksheets/sheet1.xml");
    assert!(
        sheet.contains(r#"<c r="A1" s="5" t="inlineStr">"#),
        "{sheet}"
    );
    assert!(
        sheet.contains(r#"<row r="30"><c r="E30" s="6"/></row>"#),
        "{sheet}"
    );
    assert!(
        sheet.contains(r#"<mergeCells count="2"><mergeCell ref="A3:B4"/><mergeCell ref="A30:B31"/></mergeCells>"#),
        "{sheet}"
    );
    // 開き直すと同じ書式・結合
    let back = open_xlsx_bytes(&saved).unwrap();
    for (r, c) in [(0, 0), (29, 4), (0, 1), (0, 2)] {
        assert_eq!(back.cell_style(0, r, c), wb.cell_style(0, r, c), "{r},{c}");
    }
    assert_eq!(back.merges(0), wb.merges(0));
    // 全部元に戻せばバイト単位で同じ
    for _ in 0..3 {
        wb.undo().unwrap();
    }
    assert!(save_xlsx_preserving(&orig, &wb).unwrap() == untouched_save(&orig));
    // 変えて元の書式に戻す操作でも、styles.xml は元のまま（空のセルが1つ残るだけ）
    for b in [true, false] {
        wb.apply(fmt(
            (40, 1, 40, 1),
            FormatChange {
                bold: Some(b),
                ..Default::default()
            },
        ))
        .unwrap();
    }
    let saved = save_xlsx_preserving(&orig, &wb).unwrap();
    assert_eq!(part(&saved, "xl/styles.xml"), part(&orig, "xl/styles.xml"));
    assert!(part(&saved, "xl/worksheets/sheet1.xml").contains(r#"<row r="40"><c r="A40"/></row>"#));
}

#[test]
fn format_edit_save_keeps_what_ironcalc_does_not_read() {
    // A1 は 10.5pt（IronCalc は 11 と読む）・charset・保護なし、C1 の左の罫線は破線（IronCalc は thin と読む）
    let (orig, mut wb) = open("style_halfpt.xlsx");
    wb.apply(fmt(
        (1, 1, 1, 1),
        FormatChange {
            italic: Some(true),
            ..Default::default()
        },
    ))
    .unwrap();
    wb.apply(fmt(
        (1, 3, 1, 3),
        FormatChange {
            border: Some(BorderChange {
                target: BorderTarget::Bottom,
                line: Some((LineStyle::SlantDashDot, 0x00FF00)),
            }),
            ..Default::default()
        },
    ))
    .unwrap();
    let saved = save_xlsx_preserving(&orig, &wb).unwrap();
    dump("format_halfpt.xlsx", &saved);
    let (os, ss) = (part(&orig, "xl/styles.xml"), part(&saved, "xl/styles.xml"));
    assert_added(
        &os,
        &ss,
        "fonts",
        4,
        r#"<font><b/><i/><sz val="10.5"/><name val="Calibri"/><charset val="128"/></font>"#,
    );
    assert_added(
        &os,
        &ss,
        "borders",
        3,
        concat!(
            r#"<border><left style="dashed"><color rgb="FF000000"/></left><right style="medium"><color rgb="FF0000FF"/></right>"#,
            r#"<top style="thick"><color rgb="FFFF0000"/></top><bottom style="slantDashDot"><color rgb="FF00FF00"/></bottom><diagonal/></border>"#
        ),
    );
    assert_added(
        &os,
        &ss,
        "cellXfs",
        7,
        concat!(
            r#"<xf numFmtId="0" fontId="3" fillId="0" borderId="0" xfId="0" applyFont="1" applyProtection="1"><protection locked="0"/></xf>"#,
            r#"<xf numFmtId="0" fontId="0" fillId="0" borderId="2" xfId="0" applyBorder="1"/>"#
        ),
    );
    let sheet = part(&saved, "xl/worksheets/sheet1.xml");
    assert!(
        sheet.contains(r#"<c r="A1" s="5" t="inlineStr">"#),
        "{sheet}"
    );
    assert!(sheet.contains(r#"<c r="C1" s="6">"#), "{sheet}");
}

#[test]
fn format_edit_save_pasted_format_keeps_its_original_xf() {
    // 10.5pt・保護なしの A1（xf 1）の書式を A5 へ貼る。元にある xf はそのまま使い、作り直さない
    let (orig, mut wb) = open("style_halfpt.xlsx");
    wb.apply(Edit::Paste {
        from_sheet: 0,
        from: (1, 1, 1, 1),
        sheet: 0,
        to: (5, 1, 5, 1),
        kind: PasteKind::Formats,
        cut: false,
    })
    .unwrap();
    let saved = save_xlsx_preserving(&orig, &wb).unwrap();
    dump("format_paste_halfpt.xlsx", &saved);
    assert_eq!(part(&saved, "xl/styles.xml"), part(&orig, "xl/styles.xml"));
    let sheet = part(&saved, "xl/worksheets/sheet1.xml");
    assert!(
        sheet.contains(r#"<row r="5"><c r="A5" s="1"/></row>"#),
        "{sheet}"
    );
}

#[test]
fn format_edit_save_auto_format_from_input() {
    // 「10%」の入力で IronCalc が付けた書式も書く（以前は黙って落ち、Excel で 0.1 と出た）
    let (orig, mut wb) = open("style_basic.xlsx");
    wb.set_input(0, 20, 1, "10%").unwrap();
    wb.set_input(0, 1, 1, "12%").unwrap();
    let saved = save_xlsx_preserving(&orig, &wb).unwrap();
    dump("format_percent.xlsx", &saved);
    let back = open_xlsx_bytes(&saved).unwrap();
    assert_eq!(back.value(0, 20, 1), Value::Number(0.1));
    let pct = wb.cell_style(0, 19, 0).num_fmt;
    assert!(pct.ends_with('%'), "{pct}");
    assert_eq!(back.cell_style(0, 19, 0).num_fmt, pct);
    // 元の書式（太字）に数値の書式を重ねる
    let a1 = back.cell_style(0, 0, 0);
    assert!(a1.bold && a1.num_fmt == pct, "{a1:?}");
    let ss = part(&saved, "xl/styles.xml");
    assert_added(
        &part(&orig, "xl/styles.xml"),
        &ss,
        "cellXfs",
        7,
        concat!(
            r#"<xf numFmtId="164" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/>"#,
            r#"<xf numFmtId="164" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1" applyNumberFormat="1"/>"#
        ),
    );
    assert!(
        ss.contains(&format!(
            r#"<numFmts count="1"><numFmt numFmtId="164" formatCode="{pct}"/></numFmts>"#
        )),
        "{ss}"
    );
}

#[test]
fn format_edit_save_column_and_row_formats() {
    let (orig, mut wb) = open("style_basic.xlsx");
    // B 列全体を太字、2 行目全体を斜体
    wb.apply(fmt(
        (1, 2, LAST_ROW, 2),
        FormatChange {
            bold: Some(true),
            ..Default::default()
        },
    ))
    .unwrap();
    wb.apply(fmt(
        (2, 1, 2, LAST_COL),
        FormatChange {
            italic: Some(true),
            ..Default::default()
        },
    ))
    .unwrap();
    let saved = save_xlsx_preserving(&orig, &wb).unwrap();
    dump("format_col_row.xlsx", &saved);
    let sheet = part(&saved, "xl/worksheets/sheet1.xml");
    let back = open_xlsx_bytes(&saved).unwrap();
    for (r, c) in [(0, 1), (500, 1), (1, 0), (1, 1), (1, 40), (0, 2), (500, 2)] {
        assert_eq!(back.cell_style(0, r, c), wb.cell_style(0, r, c), "{r},{c}");
    }
    assert!(back.cell_style(0, 500, 1).bold);
    assert!(back.cell_style(0, 1, 40).italic);
    assert_eq!(back.col_formats(0), wb.col_formats(0));
    assert_eq!(back.row_formats(0), wb.row_formats(0));
    // B 列は元の太字の xf 1 をそのまま使い、幅の設定（B:C）は分けて残す。2 行目は行の書式と、
    // 太字の列と重なる B2 を固定した空のセル
    assert!(
        sheet.contains(concat!(
            r#"<cols><col min="2" max="2" width="20.7109375" customWidth="1" style="1"/>"#,
            r#"<col min="3" max="3" width="20.7109375" customWidth="1"/></cols>"#
        )),
        "{sheet}"
    );
    assert!(
        sheet.contains(r#"<row r="2" ht="30" customHeight="1" s="6" customFormat="1"><c r="A2" s="7"><v>1</v></c><c r="B2" s="8"/></row>"#),
        "{sheet}"
    );
    assert!(back.cell_style(0, 1, 1).bold && back.cell_style(0, 1, 1).italic);
    // 元に戻せば元と同じ
    wb.undo().unwrap();
    wb.undo().unwrap();
    assert!(save_xlsx_preserving(&orig, &wb).unwrap() == untouched_save(&orig));
}

#[test]
fn format_edit_mixed_with_value_edits() {
    let (orig, mut wb) = open("preserve_parts.xlsx");
    wb.set_input(0, 20, 1, "5").unwrap();
    wb.apply(fmt(
        (20, 1, 20, 2),
        FormatChange {
            bold: Some(true),
            ..Default::default()
        },
    ))
    .unwrap();
    wb.set_input(0, 20, 2, "=A20*3").unwrap();
    // 書式を付けたセルに入れても書式は残る。
    assert!(wb.cell_style(0, 19, 1).bold);
    assert_eq!(wb.value(0, 20, 2), Value::Number(15.0));
    wb.undo().unwrap(); // B20 の入力
    assert_eq!(wb.cell_input(0, 20, 2), "");
    assert!(wb.cell_style(0, 19, 1).bold);
    wb.undo().unwrap(); // 太字
    assert!(!wb.cell_style(0, 19, 0).bold);
    assert_eq!(wb.cell_input(0, 20, 1), "5");
    // 値の編集だけが残れば保存でき、値が書かれる。
    let saved = save_xlsx_preserving(&orig, &wb).unwrap();
    assert_eq!(
        open_xlsx_bytes(&saved).unwrap().value(0, 20, 1),
        Value::Number(5.0)
    );
    wb.redo().unwrap();
    wb.redo().unwrap();
    assert!(wb.cell_style(0, 19, 1).bold);
    assert_eq!(wb.value(0, 20, 2), Value::Number(15.0));
    wb.undo().unwrap();
    wb.undo().unwrap();
    wb.undo().unwrap();
    assert_eq!(
        save_xlsx_preserving(&orig, &wb).unwrap(),
        untouched_save(&orig)
    );
}

#[test]
fn format_edit_counts_as_one_undo_step_in_the_limit() {
    let (_, mut wb) = open("preserve_parts.xlsx");
    for i in 0..UNDO_LIMIT {
        wb.apply(fmt(
            (1, 1, 1, 1),
            FormatChange {
                size: Some(8 + (i % 2) as i32),
                ..Default::default()
            },
        ))
        .unwrap();
    }
    for _ in 0..UNDO_LIMIT {
        assert!(wb.undo().unwrap().is_some());
    }
    assert_eq!(wb.undo().unwrap(), None);
}

#[test]
fn format_edit_limits_exact_and_one_over() {
    let (_, mut wb) = open("preserve_parts.xlsx");
    let ok = |wb: &mut Workbook, change: FormatChange| wb.apply(fmt((1, 1, 1, 1), change));
    let code = |n: usize| "0".repeat(n);
    assert!(
        ok(
            &mut wb,
            FormatChange {
                num_fmt: Some(code(NUM_FMT_MAX_CHARS)),
                ..Default::default()
            }
        )
        .is_ok()
    );
    for bad in [code(NUM_FMT_MAX_CHARS + 1), String::new()] {
        assert!(
            ok(
                &mut wb,
                FormatChange {
                    num_fmt: Some(bad),
                    ..Default::default()
                }
            )
            .is_err()
        );
    }
    let name = |n: usize| "あ".repeat(n);
    assert!(
        ok(
            &mut wb,
            FormatChange {
                font_name: Some(name(FONT_NAME_MAX_CHARS)),
                ..Default::default()
            }
        )
        .is_ok()
    );
    assert!(
        ok(
            &mut wb,
            FormatChange {
                font_name: Some(name(FONT_NAME_MAX_CHARS + 1)),
                ..Default::default()
            }
        )
        .is_err()
    );
    for (sz, good) in [(1, true), (409, true), (0, false), (410, false)] {
        let r = ok(
            &mut wb,
            FormatChange {
                size: Some(sz),
                ..Default::default()
            },
        );
        assert_eq!(r.is_ok(), good, "{sz}");
    }
    // 範囲: 表の外・逆さまは断る。
    for range in [
        (0, 1, 1, 1),
        (1, 1, LAST_ROW + 1, 1),
        (1, 1, 1, LAST_COL + 1),
        (2, 1, 1, 1),
    ] {
        assert!(
            wb.apply(fmt(
                range,
                FormatChange {
                    bold: Some(true),
                    ..Default::default()
                }
            ))
            .is_err(),
            "{range:?}"
        );
    }
}

#[test]
fn format_edit_merge_cell_count_limit() {
    let (_, mut wb) = open("preserve_parts.xlsx");
    // ちょうど（行全体 1 本は 16,384、列は 1,048,576 で上限ちょうど）
    assert_eq!(MERGE_MAX_CELLS, LAST_ROW as i64);
    let t = Instant::now();
    wb.apply(Edit::Merge {
        sheet: 0,
        range: (1, 30, LAST_ROW, 30),
    })
    .unwrap();
    assert!(t.elapsed().as_millis() < SLOW_MS);
    assert!(wb.merges(0).contains(&(0, 29, (LAST_ROW - 1) as u32, 29)));
    wb.undo().unwrap();
    // 1つ超え
    assert!(
        wb.apply(Edit::Merge {
            sheet: 0,
            range: (1, 30, LAST_ROW / 2 + 1, 31),
        })
        .is_err()
    );
    assert!(!wb.can_undo());
}

/// 引用符なしの「¥」の書式（xlsxwriter などが書く）。表示・コピー・TEXT に「#VALUE!」が出ない。
#[test]
fn unquoted_yen_format_shows_and_copies_numbers() {
    let mut wb = ppew_sml::new_workbook().unwrap();
    wb.set_input(0, 1, 1, "2707").unwrap();
    wb.set_input(0, 1, 2, "=A1*110").unwrap();
    wb.set_input(0, 1, 3, "=TEXT(A1,\"¥#,##0\")").unwrap();
    wb.apply(fmt(
        (1, 1, 1, 2),
        FormatChange {
            num_fmt: Some("¥#,##0".into()),
            ..Default::default()
        },
    ))
    .unwrap();
    assert_eq!(
        wb.copy_text(0, (1, 1, 1, 3)),
        "¥2,707\t¥297,770\t¥2,707\r\n"
    );
}

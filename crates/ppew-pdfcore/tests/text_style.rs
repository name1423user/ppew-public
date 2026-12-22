//! 文字の編集の太字と揃え: 保存して読み直しても残ること。

use ppew_pdfcore::load::{Limits, open_hayro};
use ppew_pdfcore::text_edit::{
    Align, EditResult, TextBlock, TextStyle, block_style, block_text, edit_block_checked,
    page_text_blocks,
};

fn pdf(content: &str) -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let x = out.len();
    out.extend(b"xref\n0 6\n0000000000 65535 f \n");
    for o in offs {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n").bytes());
    out
}

fn blocks(data: &[u8]) -> Vec<TextBlock> {
    let limits = Limits::default();
    let pdf = open_hayro(data.to_vec(), "", &limits).unwrap();
    page_text_blocks(&pdf, 0, &limits).unwrap()
}

/// 同じ文字のまま `style` を適用して読み直した、唯一のブロックと中身。
fn apply(data: &[u8], style: TextStyle) -> (Vec<u8>, TextBlock) {
    let b = blocks(data);
    assert_eq!(b.len(), 1);
    let r = edit_block_checked(
        data,
        0,
        &b[0],
        &block_text(&b[0]),
        style,
        &Limits::default(),
    );
    let Ok(EditResult::Applied(o)) = r else {
        panic!("適用できない: {r:?}");
    };
    let mut after = blocks(&o.bytes);
    assert_eq!(after.len(), 1, "{after:?}");
    (o.bytes, after.remove(0))
}

fn found(data: &[u8], b: &TextBlock) -> (bool, Align) {
    block_style(data, 0, b, &Limits::default()).unwrap()
}

#[test]
fn bold_and_align_survive_reopening() {
    let data =
        pdf("BT /F1 12 Tf 50 780 Td (the quick brown fox jumps) Tj 0 -16 Td (over the dog) Tj ET");
    assert_eq!(found(&data, &blocks(&data)[0]), (false, Align::Left));
    let mut data = data;
    for align in [Align::Center, Align::Right, Align::Left] {
        let style = TextStyle {
            bold: Some(true),
            align: Some(align),
            ..TextStyle::default()
        };
        let (next, b) = apply(&data, style);
        assert_eq!(b.lines.len(), 2);
        assert_eq!(found(&next, &b), (true, align), "{b:?}");
        data = next;
    }
    // 何も指定しない編集は、太字と揃えを保つ。
    let style = TextStyle {
        align: Some(Align::Center),
        ..TextStyle::default()
    };
    let (data, _) = apply(&data, style);
    let (data, b) = apply(&data, TextStyle::default());
    assert_eq!(found(&data, &b), (true, Align::Center));
    let style = TextStyle {
        bold: Some(false),
        ..TextStyle::default()
    };
    let (data, b) = apply(&data, style);
    assert_eq!(found(&data, &b), (false, Align::Center));
}

#[test]
fn a_lone_line_is_aligned_inside_the_page_margins() {
    let data = pdf("BT /F1 12 Tf 50 780 Td (Title) Tj ET");
    for align in [Align::Right, Align::Center] {
        let style = TextStyle {
            align: Some(align),
            ..TextStyle::default()
        };
        let (next, b) = apply(&data, style);
        let l = &b.lines[0];
        match align {
            // 余白 50pt を左右に取った幅の右端。
            Align::Right => assert!((l.x1 - 545.0).abs() < 3.0, "{l:?}"),
            _ => assert!(((l.x0 + l.x1) / 2.0 - 297.5).abs() < 3.0, "{l:?}"),
        }
        assert_eq!(found(&next, &b).1, align);
    }
}

#[test]
fn bold_really_uses_a_heavier_face() {
    let data = pdf("BT /F1 40 Tf 50 700 Td (WWWW) Tj ET");
    // 塗られた画素の数で太さを比べる。
    let ink = |bold| {
        let style = TextStyle {
            bold: Some(bold),
            ..TextStyle::default()
        };
        let (bytes, _) = apply(&data, style);
        let limits = Limits::default();
        let pdf = open_hayro(bytes, "", &limits).unwrap();
        let img = ppew_pdfcore::render::render_page(&pdf, 0, 1.0, &limits).unwrap();
        img.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] < 128)
            .count()
    };
    let (thin, thick) = (ink(false), ink(true));
    assert!(thick * 4 > thin * 5, "{thin} {thick}");
}

/// 色を指定しなければ元の文字の色のまま（q/Q と cs/scn も追う）。指定すればその色。
#[test]
fn color_is_kept_unless_chosen() {
    let limits = Limits::default();
    // 画素の色で数える: [赤, 緑, 黒]。
    let inks = |data: &[u8]| {
        let pdf = open_hayro(data.to_vec(), "", &limits).unwrap();
        let img = ppew_pdfcore::render::render_page(&pdf, 0, 1.0, &limits).unwrap();
        let mut n = [0usize; 3];
        for p in img.rgba.as_chunks::<4>().0 {
            match (p[0] > 180, p[1] > 180, p[2] > 100) {
                (true, false, false) => n[0] += 1,
                (false, true, false) => n[1] += 1,
                (false, false, false) if p[0] < 80 && p[1] < 80 => n[2] += 1,
                _ => {}
            }
        }
        n
    };
    for (set, want) in [
        ("1 0 0 rg", 0),
        ("0 1 0 rg q 1 0 0 rg Q", 1),
        ("/DeviceRGB cs 0 1 0 sc 1 0 0 sc", 0),
        ("0 1 1 0 k", 0),
        ("", 2),
    ] {
        let data = pdf(&format!("{set} BT /F1 40 Tf 50 700 Td (WWWW) Tj ET"));
        // 2回続けて編集しても色は残る。
        let (once, _) = apply(&data, TextStyle::default());
        let (twice, _) = apply(&once, TextStyle::default());
        let n = inks(&twice);
        for (i, v) in n.into_iter().enumerate() {
            assert_eq!(v > 100, i == want, "{set:?} {n:?}");
        }
        let green = TextStyle {
            color: Some([0.0, 1.0, 0.0]),
            ..TextStyle::default()
        };
        let n = inks(&apply(&data, green).0);
        assert!(n[1] > 100 && n[0] < 10 && n[2] < 10, "{set:?} {n:?}");
    }
}

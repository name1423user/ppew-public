//! フォーム記入の外観・値の数値固定（PD-M3-3e-b、D-052）。見本は自作。
//! 外観ストリームの中身（演算子と数値）を文字列で期待値と比べる。

#![allow(dead_code)]

use lopdf::{Document, Object};
use ppew_pdfcore::font_embed::{EmbeddedFont, embed_subset};
use ppew_pdfcore::load::{Limit, Limits, OpenError, open_lopdf};
use ppew_pdfcore::save::{SaveError, save_form_values};

static FONT: &[u8] = include_bytes!("../../../assets/fonts/NotoSansJP-wght.ttf");

fn build(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    let size = objects.len() + 1;
    out.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes(),
    );
    out
}

/// 1 = Catalog, 2 = Pages, 3 = Page、4 以降が `objs`。`fields` は /Fields の中身。
fn pdf(acro: &str, fields: &str, objs: &[String]) -> Vec<u8> {
    let mut v = vec![
        format!("<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{fields}] {acro} >> >>"),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] >>".to_string(),
    ];
    v.extend_from_slice(objs);
    build(&v)
}

fn widget(body: &str) -> String {
    format!("<< /Type /Annot /Subtype /Widget /T (f) {body} >>")
}

fn run(
    acro: &str,
    body: &str,
    val: &str,
    limits: &Limits,
) -> Result<(Vec<u8>, Document), SaveError> {
    let src = pdf(acro, "4 0 R", &[widget(body)]);
    let out = save_form_values(&src, &[("f", val)], FONT, limits)?;
    let d = open_lopdf(&out, "", limits).unwrap();
    Ok((out, d))
}

fn fill(body: &str, val: &str) -> Document {
    run("", body, val, &Limits::default()).unwrap().1
}

fn ap_stream(d: &Document, id: u32) -> (String, Vec<f32>) {
    let w = d.get_dictionary((id, 0)).unwrap();
    let ap = w.get(b"AP").unwrap().as_dict().unwrap();
    let n = ap.get(b"N").unwrap().as_reference().unwrap();
    let s = d.get_object(n).unwrap().as_stream().unwrap();
    let c = s.decompressed_content().unwrap_or(s.content.clone());
    let bbox = s
        .dict
        .get(b"BBox")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o.as_float().unwrap())
        .collect();
    (String::from_utf8(c).unwrap(), bbox)
}

fn ap(d: &Document) -> String {
    ap_stream(d, 4).0
}

fn font(chars: &str) -> EmbeddedFont {
    embed_subset(FONT, "NotoSansJP-Regular", chars).unwrap()
}

/// 1行の `BT ... ET`。
fn bt(f: &EmbeddedFont, text: &str, size: &str, color: &str, x: &str, y: &str) -> String {
    format!(
        "BT /{} {size} Tf {color} 1 0 0 1 {x} {y} Tm {} ET\n",
        f.resource_name(),
        f.show(text).unwrap()
    )
}

fn clip(w: &str, h: &str) -> String {
    format!("/Tx BMC q 1 1 {w} {h} re W n\n")
}

fn v_bytes(d: &Document) -> Vec<u8> {
    match d.get_dictionary((4, 0)).unwrap().get(b"V").unwrap() {
        Object::String(s, _) => s.clone(),
        o => panic!("{o:?}"),
    }
}

const TX: &str = "/FT /Tx";

#[test]
fn single_line_geometry_with_offset_rect() {
    // 原点が0でなく、幅・高さが割り切れない矩形（左右・上下が逆でも同じ）
    for rect in ["[20 30 120.5 55.5]", "[120.5 55.5 20 30]"] {
        let d = fill(&format!("{TX} /Rect {rect}"), "A");
        let (c, bbox) = ap_stream(&d, 4);
        assert_eq!(bbox, vec![0.0, 0.0, 100.5, 25.5]);
        let f = font("A");
        let want = format!(
            "{}{}Q EMC",
            clip("98.500", "23.500"),
            bt(&f, "A", "12.000", "0 g", "2.000", "9.150")
        );
        assert_eq!(c, want);
    }
}

#[test]
fn auto_size_is_height_minus_4_clamped() {
    // (高さ, サイズ, y) — y = (hh - size) / 2 + size * 0.2
    for (hh, size, y) in [
        ("6", "4.000", "1.800"),
        ("10", "6.000", "3.200"),
        ("12", "8.000", "3.600"),
        ("16", "12.000", "4.400"),
        ("20", "12.000", "6.400"),
    ] {
        let d = fill(
            &format!("{TX} /Rect [5 7 105 {}]", 7 + hh.parse::<i32>().unwrap()),
            "A",
        );
        let f = font("A");
        let w = hh.parse::<f32>().unwrap();
        let want = format!(
            "{}{}Q EMC",
            clip("98.000", &format!("{:.3}", w - 2.0)),
            bt(&f, "A", size, "0 g", "2.000", y)
        );
        assert_eq!(ap(&d), want, "hh={hh}");
    }
}

#[test]
fn da_size_and_color_parse() {
    // (DA, 期待する「サイズ 色」, y)  rect 高さ 30
    let cases = [
        ("/Helv 9 Tf 0.5 g", "9.000 Tf 0.5 g", "12.300"),
        ("0.5 g /Helv 9 Tf", "9.000 Tf 0.5 g", "12.300"),
        (
            "/Helv 9.5 Tf 0.2 0.4 0.6 rg",
            "9.500 Tf 0.2 0.4 0.6 rg",
            "12.150",
        ),
        ("/Helv 0 Tf 1 0 0 rg", "12.000 Tf 1 0 0 rg", "11.400"),
        ("1 0 rg /Helv 9 Tf", "9.000 Tf 0 g", "12.300"),
        ("2 0 rg", "12.000 Tf 0 g", "11.400"),
        ("Tf", "12.000 Tf 0 g", "11.400"),
        ("g", "12.000 Tf 0 g", "11.400"),
        ("rg", "12.000 Tf 0 g", "11.400"),
        ("/Helv x Tf", "12.000 Tf 0 g", "11.400"),
        ("/Helv 9 Tf abc g", "9.000 Tf 0 g", "12.300"),
        ("/Helv 9 Tf 1 abc 0 rg", "9.000 Tf 0 g", "12.300"),
        ("/Helv -5 Tf", "12.000 Tf 0 g", "11.400"),
        ("/Helv inf Tf", "12.000 Tf 0 g", "11.400"),
        ("/Helv nan Tf", "12.000 Tf 0 g", "11.400"),
    ];
    for (da, sc, y) in cases {
        let d = fill(&format!("{TX} /Rect [0 0 100 30] /DA ({da})"), "A");
        let f = font("A");
        let want = format!(
            "{}BT /{} {sc} 1 0 0 1 2.000 {y} Tm {} ET\nQ EMC",
            clip("98.000", "28.000"),
            f.resource_name(),
            f.show("A").unwrap()
        );
        assert_eq!(ap(&d), want, "DA={da}");
    }
}

#[test]
fn da_and_q_inherited_from_acroform_and_parent() {
    let src = pdf(
        "/DA (/Helv 10 Tf 0 0 1 rg) /Q 2",
        "4 0 R",
        &[widget(&format!("{TX} /Rect [0 0 100 30]"))],
    );
    let out = save_form_values(&src, &[("f", "A")], FONT, &Limits::default()).unwrap();
    let d = open_lopdf(&out, "", &Limits::default()).unwrap();
    let f = font("A");
    let adv = f.advance('A').unwrap() as f32;
    let x = format!("{:.3}", (100.0 - 2.0 - adv * 10.0 / 1000.0).max(2.0));
    let want = format!(
        "{}{}Q EMC",
        clip("98.000", "28.000"),
        bt(&f, "A", "10.000", "0 0 1 rg", &x, "12.000")
    );
    assert_eq!(ap(&d), want);
    // 親に /DA /Q があればそちらを使う（AcroForm より優先）
    let src = pdf(
        "/DA (/Helv 10 Tf 0 0 1 rg) /Q 2",
        "4 0 R",
        &[
            "<< /T (p) /DA (/Helv 8 Tf 1 g) /Q 1 /Kids [5 0 R] >>".to_string(),
            "<< /Type /Annot /Subtype /Widget /Parent 4 0 R /T (f) /FT /Tx /Rect [0 0 100 30] >>"
                .to_string(),
        ],
    );
    let out = save_form_values(&src, &[("p.f", "A")], FONT, &Limits::default()).unwrap();
    let d = open_lopdf(&out, "", &Limits::default()).unwrap();
    let x = format!("{:.3}", ((100.0 - adv * 8.0 / 1000.0) / 2.0).max(2.0));
    let (c, _) = ap_stream(&d, 5);
    assert_eq!(
        c,
        format!(
            "{}{}Q EMC",
            clip("98.000", "28.000"),
            bt(&f, "A", "8.000", "1 g", &x, "12.600")
        )
    );
}

#[test]
fn alignment_left_center_right_and_clamp() {
    let f = font("AM");
    let wa = f.advance('A').unwrap() as f32 * 10.0 / 1000.0;
    let wm = f.advance('M').unwrap() as f32 * 10.0 / 1000.0;
    for (q, text, wd, x) in [
        (0, "AM", wa + wm, 2.0),
        (1, "AM", wa + wm, (100.0 - (wa + wm)) / 2.0),
        (2, "AM", wa + wm, 100.0 - 2.0 - (wa + wm)),
        (1, "A", wa, (100.0 - wa) / 2.0),
        (2, "M", wm, 100.0 - 2.0 - wm),
    ] {
        let _ = wd;
        let d = fill(
            &format!("{TX} /Rect [0 0 100 30] /DA (/Helv 10 Tf) /Q {q}"),
            text,
        );
        let c = ap(&d);
        let want = format!("1 0 0 1 {x:.3} 12.000 Tm");
        assert!(c.contains(&want), "q={q} {text}: {c} / {want}");
    }
    // 幅より長い文字列は中央・右でも x は 2 で止まる
    let long = "MMMMMMMMMMMMMMMMMMMMMMMM";
    for q in [1, 2] {
        let d = fill(
            &format!("{TX} /Rect [0 0 100 30] /DA (/Helv 10 Tf) /Q {q}"),
            long,
        );
        assert!(ap(&d).contains("1 0 0 1 2.000 12.000 Tm"), "q={q}");
    }
}

#[test]
fn mk_background_and_border() {
    let f = font("A");
    let tail = format!(
        "{}{}Q EMC",
        clip("98.000", "28.000"),
        bt(&f, "A", "12.000", "0 g", "2.000", "11.400")
    );
    let cases = [
        ("/BG [0.5]", "q 0.500 g 0 0 100.000 30.000 re f Q\n"),
        (
            "/BG [1 0 0.25]",
            "q 1.000 0.000 0.250 rg 0 0 100.000 30.000 re f Q\n",
        ),
        ("/BC [0.25]", "q 0.250 G 1 w 0.5 0.5 99.000 29.000 re S Q\n"),
        (
            "/BC [1 0.5 0]",
            "q 1.000 0.500 0.000 RG 1 w 0.5 0.5 99.000 29.000 re S Q\n",
        ),
        (
            "/BG [0.5] /BC [0]",
            "q 0.500 g 0 0 100.000 30.000 re f Q\nq 0.000 G 1 w 0.5 0.5 99.000 29.000 re S Q\n",
        ),
        ("/BG [0.1 0.2]", ""),
        ("/BG []", ""),
        ("", ""),
    ];
    for (mk, head) in cases {
        let d = fill(&format!("{TX} /Rect [0 0 100 30] /MK << {mk} >>"), "A");
        assert_eq!(ap(&d), format!("{head}{tail}"), "{mk}");
    }
}

#[test]
fn multiline_layout_and_empty_lines() {
    // 幅 50・高さ 60、サイズ 10: 先頭 y = 60 - 2 - 10 = 48、行送り 12
    let body = "/FT /Tx /Ff 4096 /Rect [10 40 60 100] /DA (/Helv 10 Tf)";
    let d = fill(body, "A\n\nB\r\nA");
    let f = font("ABA");
    let want = format!(
        "{}{}{}{}Q EMC",
        clip("48.000", "58.000"),
        bt(&f, "A", "10.000", "0 g", "2.000", "48.000"),
        bt(&f, "B", "10.000", "0 g", "2.000", "24.000"),
        bt(&f, "A", "10.000", "0 g", "2.000", "12.000"),
    );
    assert_eq!(ap(&d), want);
    // 複数行の自動サイズは 12（単行なら 6）
    let d = fill("/FT /Tx /Ff 4096 /Rect [0 0 100 10]", "A");
    assert!(
        ap(&d).contains(" 12.000 Tf 0 g 1 0 0 1 2.000 -4.000 Tm"),
        "{}",
        ap(&d)
    );
    let d = fill("/FT /Tx /Rect [0 0 100 10]", "A");
    assert!(ap(&d).contains(" 6.000 Tf"), "{}", ap(&d));
    // 単行で 4096 を超えると折り返しなし: 改行は空白になり1行
    let d = fill("/FT /Tx /Rect [0 0 100 30] /DA (/Helv 10 Tf)", "A\nB\rA");
    assert_eq!(ap(&d).matches("BT ").count(), 1);
    assert_eq!(v_bytes(&d), b"A B A");
}

#[test]
fn wrap_width_is_exact_at_boundary() {
    // サイズ 1000 なら送り幅 = advance そのまま。収まる幅が 3 文字ちょうどなら 3 文字で折る。
    let f = font("M");
    let a = f.advance('M').unwrap();
    let ww = 3 * a + 4;
    let body = format!("/FT /Tx /Ff 4096 /Rect [0 0 {ww} 5000] /DA (/Helv 1000 Tf)");
    let d = fill(&body, "MMMM");
    let hh = 5000.0f32;
    let y1 = hh - 2.0 - 1000.0;
    let y2 = y1 - 1200.0;
    let want = format!(
        "{}{}{}Q EMC",
        clip(
            &format!("{:.3}", ww as f32 - 2.0),
            &format!("{:.3}", hh - 2.0)
        ),
        bt(
            &font("MMMM"),
            "MMM",
            "1000.000",
            "0 g",
            "2.000",
            &format!("{y1:.3}")
        ),
        bt(
            &font("MMMM"),
            "M",
            "1000.000",
            "0 g",
            "2.000",
            &format!("{y2:.3}")
        ),
    );
    assert_eq!(ap(&d), want);
    // 1 文字が幅より広くても 1 文字は置く（空行を作らない）
    let body = format!(
        "/FT /Tx /Ff 4096 /Rect [0 0 {} 5000] /DA (/Helv 1000 Tf)",
        a
    );
    let d = fill(&body, "MM");
    assert_eq!(ap(&d).matches("BT ").count(), 2);
    // 小さいサイズ（10）: 幅 = adv*10/1000 の累積で折る
    let w10 = a as f32 * 10.0 / 1000.0;
    let ww = 2.0 * w10 + 4.0 + 0.01; // 2 文字は入るが 3 文字は入らない
    let body = format!("/FT /Tx /Ff 4096 /Rect [0 0 {ww} 100] /DA (/Helv 10 Tf)");
    let d = fill(&body, "MMMMM");
    assert_eq!(ap(&d).matches("BT ").count(), 3, "{}", ap(&d));
}

#[test]
fn shown_parts_are_capped_at_4097() {
    let body = format!("/FT /Tx /Ff 4096 /Rect [0 0 {} 100] /DA (/Helv 10 Tf)", 4);
    // 幅が 1 文字ぶんも無いので 1 文字ずつ 1 部分になる
    let d = fill(&body, &"M".repeat(4100));
    assert_eq!(ap(&d).matches("BT ").count(), 4097);
}

#[test]
fn password_masks_and_keeps_value() {
    let d = fill(
        "/FT /Tx /Ff 8192 /Rect [0 0 100 30] /DA (/Helv 10 Tf)",
        "ab\ncd",
    );
    assert_eq!(v_bytes(&d), b"ab cd");
    let f = font("*");
    assert_eq!(
        ap(&d),
        format!(
            "{}{}Q EMC",
            clip("98.000", "28.000"),
            bt(&f, "*****", "10.000", "0 g", "2.000", "12.000")
        )
    );
    let d = fill(
        "/FT /Tx /Ff 12288 /Rect [0 0 100 100] /DA (/Helv 10 Tf)",
        "ab\ncd",
    );
    assert_eq!(v_bytes(&d), b"ab\ncd");
    assert_eq!(
        ap(&d),
        format!(
            "{}{}{}Q EMC",
            clip("98.000", "98.000"),
            bt(&f, "**", "10.000", "0 g", "2.000", "88.000"),
            bt(&f, "**", "10.000", "0 g", "2.000", "76.000")
        )
    );
}

#[test]
fn maxlen_boundary_counts_chars() {
    let ok = |ml: &str, v: &str| {
        run(
            "",
            &format!("{TX} /Rect [0 0 100 30] /MaxLen {ml}"),
            v,
            &Limits::default(),
        )
        .map(drop)
    };
    assert!(ok("3", "abc").is_ok());
    assert_eq!(ok("3", "abcd"), Err(SaveError::Invalid));
    assert!(ok("3", "ab").is_ok());
    assert!(ok("3", "あいう").is_ok());
    assert_eq!(ok("3", "あいうえ"), Err(SaveError::Invalid));
    assert!(ok("0", "").is_ok());
    assert_eq!(ok("0", "a"), Err(SaveError::Invalid));
    assert!(ok("-1", "abc").is_ok());
}

#[test]
fn value_encoding_ascii_vs_utf16() {
    let v = |body: &str, s: &str| v_bytes(&fill(body, s));
    let t = "/FT /Tx /Rect [0 0 100 30]";
    let m = "/FT /Tx /Ff 4096 /Rect [0 0 100 30]";
    assert_eq!(v(t, "abc XYZ ~"), b"abc XYZ ~");
    assert_eq!(v(m, "a\nb"), b"a\nb");
    assert_eq!(v(m, "a\r\nb\rc"), b"a\nb\nc");
    assert_eq!(v(t, "é"), vec![0xFE, 0xFF, 0x00, 0xE9]);
    assert_eq!(v(t, "aあ"), vec![0xFE, 0xFF, 0x00, 0x61, 0x30, 0x42]);
    assert_eq!(v(t, ""), b"");
}

#[test]
fn button_flags_decide_kind() {
    let bad = |ff: &str, v: &str| {
        run(
            "",
            &format!("/FT /Btn /Ff {ff} /Rect [0 0 10 10]"),
            v,
            &Limits::default(),
        )
        .map(drop)
    };
    // 押しボタン（1<<16）は何を入れても Invalid
    assert_eq!(bad("65536", "Yes"), Err(SaveError::Invalid));
    assert_eq!(bad("65536", "Off"), Err(SaveError::Invalid));
    // ラジオ（1<<15）は ON の名前が無ければ Invalid、チェックなら "Yes" が通る
    assert_eq!(bad("32768", "Yes"), Err(SaveError::Invalid));
    assert!(bad("0", "Yes").is_ok());
    assert!(bad("32768", "Off").is_ok());
}

fn choice(ff: u32, extra: &str, opts: &str, v: &str) -> Result<Document, SaveError> {
    run(
        "",
        &format!("/FT /Ch /Ff {ff} /Rect [10 110 100 190] {extra} /Opt [{opts}]"),
        v,
        &Limits::default(),
    )
    .map(|r| r.1)
}

const HL: &str = "q 0.6 0.75 0.85 rg 1";

#[test]
fn listbox_selected_row_is_filled() {
    let d = choice(0, "/DA (/Helv 10 Tf)", "(a) (b) (c)", "b").unwrap();
    let f = font("abc");
    let want = format!(
        "{}{}{}{HL} 54.000 88.000 12.000 re f Q\n{}{}Q EMC",
        clip("88.000", "78.000"),
        bt(&f, "a", "10.000", "0 g", "2.000", "68.000"),
        // 選択行の塗りは文字より前
        "",
        bt(&f, "b", "10.000", "0 g", "2.000", "56.000"),
        bt(&f, "c", "10.000", "0 g", "2.000", "44.000"),
    );
    assert_eq!(ap(&d), want);
    assert_eq!(v_bytes(&d), b"b");
    // 自動サイズは 12、リストでは上から並べる
    let d = choice(0, "", "(a)", "").unwrap();
    assert!(
        ap(&d).contains(" 12.000 Tf 0 g 1 0 0 1 2.000 66.000 Tm"),
        "{}",
        ap(&d)
    );
    // 空は空文字列の /V
    assert_eq!(v_bytes(&d), b"");
}

#[test]
fn multiselect_value_array_and_single_rule() {
    let d = choice(1 << 21, "/DA (/Helv 10 Tf)", "(a) (b) (c)", "a\nc").unwrap();
    let vv = d
        .get_dictionary((4, 0))
        .unwrap()
        .get(b"V")
        .unwrap()
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(vv.len(), 2);
    assert_eq!(vv[0], Object::string_literal("a"));
    assert_eq!(vv[1], Object::string_literal("c"));
    let c = ap(&d);
    assert_eq!(c.matches(HL).count(), 2, "{c}");
    // 複数選択でなければ改行入りの値は 1 つの値として扱い、選択肢に無いので Invalid
    assert_eq!(
        choice(0, "", "(a) (b)", "a\nb").map(drop),
        Err(SaveError::Invalid)
    );
    assert_eq!(
        choice(1 << 17, "", "(a) (b)", "a\nb").map(drop),
        Err(SaveError::Invalid)
    );
    // 1 つだけなら文字列
    let d = choice(1 << 21, "", "(a) (b)", "b").unwrap();
    assert_eq!(v_bytes(&d), b"b");
    let d = choice(1 << 21, "", "(a) (b)", "").unwrap();
    assert_eq!(v_bytes(&d), b"");
}

#[test]
fn combo_shows_label_centered_and_edit_rule() {
    let opts = "(x) [(e) (Eee)] /n";
    let d = choice(1 << 17, "/DA (/Helv 10 Tf)", opts, "e").unwrap();
    let f = font("Eee");
    // 高さ 80: (80-10)/2 + 2 = 37、強調なし
    assert_eq!(
        ap(&d),
        format!(
            "{}{}Q EMC",
            clip("88.000", "78.000"),
            bt(&f, "Eee", "10.000", "0 g", "2.000", "37.000")
        )
    );
    assert_eq!(v_bytes(&d), b"e");
    // 自動サイズ: hh-4=76 → 12、y=(80-12)/2+2.4
    let d = choice(1 << 17, "", opts, "x").unwrap();
    assert!(
        ap(&d).contains(" 12.000 Tf 0 g 1 0 0 1 2.000 36.400 Tm"),
        "{}",
        ap(&d)
    );
    // 名前の選択肢
    assert!(choice(1 << 17, "", opts, "n").is_ok());
    // 編集できるコンボ以外は選択肢外が Invalid
    assert_eq!(
        choice(1 << 17, "", opts, "zz").map(drop),
        Err(SaveError::Invalid)
    );
    assert_eq!(choice(0, "", opts, "zz").map(drop), Err(SaveError::Invalid));
    assert_eq!(
        choice(1 << 18, "", opts, "zz").map(drop),
        Err(SaveError::Invalid)
    );
    let d = choice((1 << 17) | (1 << 18), "/DA (/Helv 10 Tf)", opts, "zz").unwrap();
    assert!(ap(&d).contains(&f_show("zz")));
    assert_eq!(v_bytes(&d), b"zz");
    // 複数行ビットが立っていても選択欄は折り返さない・中央に置く
    let d = choice((1 << 17) | (1 << 12), "/DA (/Helv 10 Tf)", opts, "x").unwrap();
    assert!(ap(&d).contains("1 0 0 1 2.000 37.000 Tm"), "{}", ap(&d));
    // 文字欄は Ff の 1<<17 に影響されない（上から並べない）
    let d = fill(
        "/FT /Tx /Ff 0 /Rect [10 110 100 190] /DA (/Helv 10 Tf)",
        "A",
    );
    assert!(ap(&d).contains("1 0 0 1 2.000 37.000 Tm"), "{}", ap(&d));
}

fn f_show(s: &str) -> String {
    font(s).show(s).unwrap()
}

#[test]
fn choice_value_is_utf16_and_i_is_dropped() {
    let d = choice(1 << 17, "/I [0]", "<FEFF3042>", "あ").unwrap();
    assert_eq!(v_bytes(&d), vec![0xFE, 0xFF, 0x30, 0x42]);
    assert!(!d.get_dictionary((4, 0)).unwrap().has(b"I"));
    // 文字欄の /I は触らない
    let d = fill("/FT /Tx /Rect [0 0 100 30] /I [0]", "A");
    assert!(d.get_dictionary((4, 0)).unwrap().has(b"I"));
}

#[test]
fn name_opt_entries_and_hierarchy() {
    let d = choice(0, "", "/a /b", "b").unwrap();
    assert_eq!(v_bytes(&d), b"b");
    assert_eq!(
        choice(0, "", "/a /b", "c").map(drop),
        Err(SaveError::Invalid)
    );
}

#[test]
fn name_length_limit_is_exact() {
    let name = |n: usize| "n".repeat(n);
    let go = |n: usize| {
        let nm = name(n);
        let src = pdf(
            "",
            "4 0 R",
            &[format!(
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T ({nm}) /Rect [0 0 50 20] >>"
            )],
        );
        save_form_values(&src, &[(&nm, "A")], FONT, &Limits::default()).map(drop)
    };
    assert!(go(1024).is_ok());
    // 超える欄は読み飛ばすので、その欄へは書けない。
    assert!(go(1025).is_err());
    // ほかの普通の欄は書ける。
    let long = name(1025);
    let widget = |nm: &str| {
        format!("<< /Type /Annot /Subtype /Widget /FT /Tx /T ({nm}) /Rect [0 0 50 20] >>")
    };
    let src = pdf("", "4 0 R 5 0 R", &[widget(&long), widget("ok")]);
    save_form_values(&src, &[("ok", "A")], FONT, &Limits::default()).unwrap();
    let info = ppew_pdfcore::form::read_form(&src, &Limits::default()).unwrap();
    assert_eq!((info.fields.len(), info.too_big), (1, 1));
}

#[test]
fn nesting_depth_limit_is_exact() {
    // 4 0 R -> 5 0 R -> 6 0 R（葉）。深さ 0,1,2
    let objs = [
        "<< /T (a) /Kids [5 0 R] >>".to_string(),
        "<< /T (b) /Parent 4 0 R /Kids [6 0 R] >>".to_string(),
        "<< /Type /Annot /Subtype /Widget /T (c) /Parent 5 0 R /FT /Tx /Rect [0 0 50 20] >>"
            .to_string(),
    ];
    let src = pdf("", "4 0 R", &objs);
    let go = |depth: usize| {
        let l = Limits {
            max_nesting_depth: depth,
            ..Limits::default()
        };
        save_form_values(&src, &[("a.b.c", "A")], FONT, &l).map(drop)
    };
    assert!(go(3).is_ok());
    assert!(matches!(
        go(2),
        Err(SaveError::Open(OpenError::TooLarge(Limit::Nesting)))
    ));
}

#[test]
fn field_count_limit_is_exact() {
    let go = |n: usize| {
        let mut objs = vec![
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (w) /Rect [0 0 50 20] >>".to_string(),
        ];
        for _ in 1..n {
            objs.push("<< /FT /Tx /T (z) >>".to_string());
        }
        let fields: String = (0..n).map(|i| format!("{} 0 R ", i + 4)).collect();
        let src = pdf("", &fields, &objs);
        let l = Limits {
            max_values: usize::MAX / 2,
            ..Limits::default()
        };
        save_form_values(&src, &[("w", "A")], FONT, &l).map(drop)
    };
    let r = go(100_000);
    assert!(r.is_ok(), "{r:?}");
    assert!(matches!(
        go(100_001),
        Err(SaveError::Open(OpenError::TooLarge(Limit::Annots)))
    ));
}

#[test]
fn check_and_radio_as_and_v() {
    let src = pdf(
        "",
        "4 0 R 5 0 R",
        &[
            "<< /Type /Annot /Subtype /Widget /FT /Btn /T (c) /AS /Off /AP << /N << /On 3 0 R /Off 3 0 R >> >> /Rect [0 0 9 9] >>".to_string(),
            "<< /FT /Btn /Ff 32768 /T (r) /Kids [6 0 R 7 0 R] >>".to_string(),
            "<< /Type /Annot /Subtype /Widget /Parent 5 0 R /AS /Off /AP << /N << /a 3 0 R /Off 3 0 R >> >> /Rect [0 0 9 9] >>".to_string(),
            "<< /Type /Annot /Subtype /Widget /Parent 5 0 R /AS /Off /AP << /N << /b 3 0 R /Off 3 0 R >> >> /Rect [0 0 9 9] >>".to_string(),
        ],
    );
    let l = Limits::default();
    let out = save_form_values(&src, &[("c", "Yes"), ("r", "b")], FONT, &l).unwrap();
    let d = open_lopdf(&out, "", &l).unwrap();
    let nm = |id: u32, k: &[u8]| {
        d.get_dictionary((id, 0))
            .unwrap()
            .get(k)
            .unwrap()
            .as_name()
            .unwrap()
            .to_vec()
    };
    assert_eq!(nm(4, b"AS"), b"On");
    assert_eq!(nm(4, b"V"), b"On");
    assert_eq!(nm(5, b"V"), b"b");
    assert_eq!(nm(6, b"AS"), b"Off");
    assert_eq!(nm(7, b"AS"), b"b");
    let out = save_form_values(&src, &[("c", "On"), ("r", "Off")], FONT, &l).unwrap();
    let d = open_lopdf(&out, "", &l).unwrap();
    assert_eq!(
        d.get_dictionary((4, 0))
            .unwrap()
            .get(b"AS")
            .unwrap()
            .as_name()
            .unwrap(),
        b"On"
    );
    assert_eq!(
        d.get_dictionary((7, 0))
            .unwrap()
            .get(b"AS")
            .unwrap()
            .as_name()
            .unwrap(),
        b"Off"
    );
    // 無効な値
    assert_eq!(
        save_form_values(&src, &[("c", "zz")], FONT, &l).map(drop),
        Err(SaveError::Invalid)
    );
    assert_eq!(
        save_form_values(&src, &[("r", "zz")], FONT, &l).map(drop),
        Err(SaveError::Invalid)
    );
    let out = save_form_values(&src, &[("c", "")], FONT, &l).unwrap();
    let d = open_lopdf(&out, "", &l).unwrap();
    assert_eq!(
        d.get_dictionary((4, 0))
            .unwrap()
            .get(b"V")
            .unwrap()
            .as_name()
            .unwrap(),
        b"Off"
    );
}

#[test]
fn font_size_is_written_to_da_and_read_back() {
    use ppew_pdfcore::form::read_form;
    use ppew_pdfcore::save::save_form_values_sized;
    let limits = Limits::default();
    let src = pdf(
        "/DA (/Helv 9 Tf 1 0 0 rg)",
        "4 0 R",
        &[widget("/FT /Tx /Rect [0 0 100 40]")],
    );
    assert_eq!(read_form(&src, &limits).unwrap().fields[0].font_size, 9.0);
    let out =
        save_form_values_sized(&src, &[("f", "A")], &[("f", 18.0)], FONT, None, &limits).unwrap();
    assert!(out.starts_with(&src), "追記保存");
    let d = open_lopdf(&out, "", &limits).unwrap();
    assert!(ap(&d).contains("18.000 Tf 1 0 0 rg"));
    assert_eq!(read_form(&out, &limits).unwrap().fields[0].font_size, 18.0);
    // 大きさを指定しない次の記入でも残る。
    let again = save_form_values(&out, &[("f", "B")], FONT, &limits).unwrap();
    assert_eq!(
        read_form(&again, &limits).unwrap().fields[0].font_size,
        18.0
    );
    let bad = save_form_values_sized(&src, &[("f", "A")], &[("f", f32::NAN)], FONT, None, &limits);
    assert!(matches!(bad, Err(SaveError::Invalid)));
}

#[test]
fn choice_with_glyphs_the_font_lacks_saves_the_value_and_substitutes_the_look() {
    // 異体字（葛 + U+E0100）と絵文字。欄のもう1つの記入も一緒に保存できる。
    let ivs = "\u{845B}\u{E0100}";
    let hex = |s: &str| {
        let u: String = s.encode_utf16().map(|c| format!("{c:04X}")).collect();
        format!("<FEFF{u}>")
    };
    for flags in [0, 1 << 17] {
        let choice = widget(&format!(
            "/FT /Ch /Ff {flags} /Opt [{} {}] /Rect [20 30 120 90]",
            hex(ivs),
            hex("\u{1F600}")
        ));
        let text = widget("/FT /Tx /Rect [20 130 120 150]").replace("/T (f)", "/T (g)");
        let src = pdf("", "4 0 R 5 0 R", &[choice, text]);
        for (val, look) in [(ivs, "\u{845B}"), ("\u{1F600}", "\u{3013}")] {
            let out = save_form_values(&src, &[("f", val), ("g", "x")], FONT, &Limits::default())
                .unwrap();
            let d = open_lopdf(&out, "", &Limits::default()).unwrap();
            let utf16: Vec<u8> = std::iter::once(0xFEFF)
                .chain(val.encode_utf16())
                .flat_map(u16::to_be_bytes)
                .collect();
            assert_eq!(v_bytes(&d), utf16);
            // 一覧は全部の項目を描く。
            let chars = if flags == 0 {
                "\u{845B}\u{3013}x"
            } else {
                look
            };
            let chars = if flags == 0 {
                chars.to_string()
            } else {
                format!("{chars}x")
            };
            let f = font(&chars);
            assert!(ap(&d).contains(&f.show(look).unwrap()), "{val:?}");
        }
    }
}

/// 同じ名前の欄が別々の辞書に2つある（同じ用紙を2枚つないだ物）: 1つの欄として読み、両方に書く。
#[test]
fn same_named_fields_are_one_field_and_all_are_written() {
    use ppew_pdfcore::form::read_form;
    let tx = |v: &str| widget(&format!("/FT /Tx /Rect [0 0 100 20] {v}"));
    let src = pdf("", "4 0 R 5 0 R", &[tx(""), tx("/V (old)")]);
    let info = read_form(&src, &Limits::default()).unwrap();
    assert_eq!((info.fields.len(), info.fields[0].widgets.len()), (1, 2));
    assert_eq!(info.fields[0].value, "old");
    let out = save_form_values(&src, &[("f", "typed")], FONT, &Limits::default()).unwrap();
    let d = open_lopdf(&out, "", &Limits::default()).unwrap();
    for id in [4, 5] {
        let w = d.get_dictionary((id, 0)).unwrap();
        assert_eq!(w.get(b"V").unwrap().as_str().unwrap(), b"typed", "{id}");
        assert!(ap_stream(&d, id).0.contains("BT "), "{id}");
    }
    assert_eq!(
        read_form(&out, &Limits::default()).unwrap().fields[0].value,
        "typed"
    );
}

/// 同じ名前でも種類が違う（仕様違反）: 後の方は読み取り専用にして、書くのは先の方だけ。
#[test]
fn same_named_field_of_another_kind_is_read_only() {
    use ppew_pdfcore::form::read_form;
    let src = pdf(
        "",
        "4 0 R 5 0 R",
        &[
            widget("/FT /Tx /Rect [0 0 100 20]"),
            widget("/FT /Btn /Rect [0 30 20 50]"),
        ],
    );
    let info = read_form(&src, &Limits::default()).unwrap();
    assert!(!info.fields[0].read_only && info.fields[1].read_only);
    let out = save_form_values(&src, &[("f", "typed")], FONT, &Limits::default()).unwrap();
    let d = open_lopdf(&out, "", &Limits::default()).unwrap();
    assert!(!d.get_dictionary((5, 0)).unwrap().has(b"V"));
}

#[test]
fn fill_text_with_a_variation_selector_saves_the_value() {
    let v = "\u{845B}\u{E0100}";
    let d = fill("/FT /Tx /Rect [0 0 100 20]", v);
    let raw = d
        .get_dictionary((4, 0))
        .unwrap()
        .get(b"V")
        .unwrap()
        .as_str()
        .unwrap();
    assert_eq!(raw, [0xFE, 0xFF, 0x84, 0x5B, 0xDB, 0x40, 0xDD, 0x00]);
}

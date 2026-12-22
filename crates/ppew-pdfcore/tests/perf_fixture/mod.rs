//! 計測用の自作 PDF。pdfcore の tests/perf.rs と ppew-pdf の窓の計測が使う。

pub const PAGES: usize = 100;

/// 100ページ。各ページに文字40行・図形300個・RGB 画像（400×300、無圧縮 360KB）。合計およそ 37MB。
pub fn big_pdf() -> Vec<u8> {
    let n = PAGES;
    let mut objs: Vec<Vec<u8>> = vec![b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(), {
        let kids: String = (0..n).map(|i| format!("{} 0 R ", 3 + i)).collect();
        format!("<< /Type /Pages /Kids [{kids}] /Count {n} >>").into_bytes()
    }];
    for i in 0..n {
        objs.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents {} 0 R \
                 /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> \
                 /XObject << /Im {} 0 R >> >> >>",
                3 + n + i,
                3 + 2 * n + i
            )
            .into_bytes(),
        );
    }
    for p in 0..n {
        let mut c = String::from("q 200 0 0 150 350 650 cm /Im Do Q\n");
        for k in 0..300 {
            c.push_str(&format!(
                "{} {} {} rg {} {} 20 10 re f\n",
                (k % 10) as f32 / 10.0,
                (k % 7) as f32 / 7.0,
                (p % 5) as f32 / 5.0,
                10 + (k * 7) % 560,
                20 + (k * 13) % 600
            ));
        }
        for l in 0..40 {
            c.push_str(&format!(
                "BT /F1 11 Tf 40 {} Td (Page {} line {} the quick brown fox needle jumps over the lazy dog) Tj ET\n",
                780 - l * 14,
                p + 1,
                l
            ));
        }
        objs.push(stream("", c.as_bytes()));
    }
    for p in 0..n {
        let img: Vec<u8> = (0..400 * 300 * 3)
            .map(|i| ((i * 31 + p) % 251) as u8)
            .collect();
        objs.push(stream(
            "/Type /XObject /Subtype /Image /Width 400 /Height 300 /ColorSpace /DeviceRGB /BitsPerComponent 8",
            &img,
        ));
    }
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, b) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend(format!("{} 0 obj\n", i + 1).bytes());
        out.extend(b);
        out.extend(b"\nendobj\n");
    }
    let x = out.len();
    let size = objs.len() + 1;
    out.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").bytes());
    for o in offs {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n").bytes());
    out
}

fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend(data);
    out.extend(b"\nendstream");
    out
}

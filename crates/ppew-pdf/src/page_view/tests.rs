use super::*;

/// 空白1ページの最小の PDF（相互参照表つき）。
pub(crate) fn tiny_pdf() -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 20] >>",
    ];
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
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objs.len() + 1
        )
        .bytes(),
    );
    out
}

#[test]
fn first_page_is_drawn_white() {
    let p = first_page(tiny_pdf()).unwrap();
    assert_eq!((p.width, p.height), (60, 30)); // 40x20 pt の 1.5 倍
    assert_eq!(p.bmp.len(), 54 + 60 * 30 * 4);
    assert_eq!(&p.bmp[..2], b"BM");
    assert!(p.bmp[54..].iter().all(|&b| b == 255));
}

#[test]
fn broken_file_says_cannot_open() {
    assert!(first_page(b"not a pdf".to_vec()).is_err());
    let dir = std::env::temp_dir().join("ppew-pdf-page-view-test");
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("broken.pdf");
    std::fs::write(&f, b"garbage").unwrap();
    assert_eq!(open_first_page(&f), Err(OPEN_ERROR_TEXT));
    assert_eq!(
        open_first_page(&dir.join("missing.pdf")),
        Err(OPEN_ERROR_TEXT)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bmp_swaps_to_bgra_top_down() {
    let page = ppew_pdfcore::render::RenderedPage {
        width: 1,
        height: 1,
        rgba: vec![1, 2, 3, 255],
    };
    let b = bmp::encode(&page);
    assert_eq!(&b[54..], &[3, 2, 1, 255]);
    assert_eq!(i32::from_le_bytes(b[22..26].try_into().unwrap()), -1);
}

/// 注釈の読み込みを並べて走らせても、パスワードが要るかは解釈の側で決まる。
#[test]
fn encrypted_file_asks_for_password() {
    let mut enc = tiny_pdf();
    let marker = b"/Root 1 0 R";
    let at = enc.windows(marker.len()).position(|w| w == marker).unwrap() + marker.len();
    let dict = format!(
        " /Encrypt << /Filter /Standard /V 1 /R 2 /O ({0}) /U ({0}) /P -4 >> /ID [<00> <00>]",
        "a".repeat(32)
    );
    enc.splice(at..at, dict.into_bytes());
    assert!(matches!(
        document(std::sync::Arc::new(enc)),
        Err(OpenError::Password)
    ));
}

use ppew_wml::formats::{load_markdown_bytes, load_text_bytes};
use ppew_wml::save_text::*;

fn txt(bytes: &[u8]) -> Result<Vec<u8>, SaveTextError> {
    let l = load_text_bytes(bytes).unwrap();
    save_txt(&l.doc, &detect_format(bytes), l.replaced)
}

#[test]
fn save_text_txt_keeps_encoding_and_newlines() {
    let utf8 = "あ\r\nい\r\n".as_bytes().to_vec();
    assert_eq!(txt(&utf8).unwrap(), utf8);
    let lf = b"a\nb".to_vec();
    assert_eq!(txt(&lf).unwrap(), lf);
    let mut bom = vec![0xEF, 0xBB, 0xBF];
    bom.extend("x\n".as_bytes());
    assert_eq!(txt(&bom).unwrap(), bom);
    let (sj, _, _) = encoding_rs::SHIFT_JIS.encode("日本語\r\nテスト");
    assert_eq!(txt(&sj).unwrap(), sj.to_vec());
    let u16le: Vec<u8> = [0xFF, 0xFE]
        .into_iter()
        .chain("あa\n".encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    assert_eq!(txt(&u16le).unwrap(), u16le);
    let u16be: Vec<u8> = [0xFE, 0xFF]
        .into_iter()
        .chain("あa".encode_utf16().flat_map(u16::to_be_bytes))
        .collect();
    assert_eq!(txt(&u16be).unwrap(), u16be);
}

#[test]
fn save_text_refuses_replaced_and_unencodable() {
    assert_eq!(
        txt(&[b'a', 0xFF, 0xFE, 0xFF, 0x80]),
        Err(SaveTextError::Replaced)
    );
    let (sj, _, _) = encoding_rs::SHIFT_JIS.encode("日本");
    let mut l = load_text_bytes(&sj).unwrap();
    if let ppew_wml::model::Block::Paragraph(p) = &mut l.doc.body[0] {
        p.runs[0].text.push('😀');
    }
    assert_eq!(
        save_txt(&l.doc, &detect_format(&sj), false),
        Err(SaveTextError::Unencodable)
    );
}

#[test]
fn save_text_md_roundtrips_structure() {
    let src = "# 見出し\n\n本文 **太** と *斜*\n\n- あ\n- い\n  - ネスト\n\n1. 一\n2. 二\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n";
    let l = load_markdown_bytes(src.as_bytes()).unwrap();
    let out = String::from_utf8(save_md(&l.doc, l.replaced).unwrap()).unwrap();
    let again = load_markdown_bytes(out.as_bytes()).unwrap();
    assert_eq!(again.doc.body, l.doc.body);
    assert_eq!(save_md(&l.doc, true), Err(SaveTextError::Replaced));
}

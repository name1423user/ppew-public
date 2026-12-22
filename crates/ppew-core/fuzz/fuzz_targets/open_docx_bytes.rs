//! 任意のバイト列を .docx として開いても落ちないこと（Writer AC-026）。
#![no_main]

use libfuzzer_sys::fuzz_target;
use ppew_wml::docx::{XmlLimits, load_docx_bytes, parse_document_xml};

fuzz_target!(|data: &[u8]| {
    let _ = load_docx_bytes(data.to_vec());
    // zip は変異させると CRC で弾かれやすいので、本文の XML の解析も直接たたく。
    let _ = parse_document_xml(data, "/word/document.xml", &XmlLimits::default());
});

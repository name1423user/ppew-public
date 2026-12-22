//! 任意のバイト列を .doc として開いても落ちないこと（Writer AC-026）。
#![no_main]

use libfuzzer_sys::fuzz_target;
use ppew_wml::legacy::load_doc_bytes;

fuzz_target!(|data: &[u8]| {
    let _ = load_doc_bytes(data);
});

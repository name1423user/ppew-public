//! 任意のバイト列を .txt・.md として開いても落ちないこと（Writer AC-026）。
#![no_main]

use libfuzzer_sys::fuzz_target;
use ppew_wml::formats::{load_markdown_bytes, load_text_bytes};

fuzz_target!(|data: &[u8]| {
    let _ = load_text_bytes(data);
    let _ = load_markdown_bytes(data);
});

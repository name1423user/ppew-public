//! 任意のバイト列を .rtf として開いても落ちないこと（Writer AC-026）。
#![no_main]

use libfuzzer_sys::fuzz_target;
use ppew_wml::rtf::load_rtf_bytes;

fuzz_target!(|data: &[u8]| {
    let _ = load_rtf_bytes(data);
});

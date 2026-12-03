//! 任意のバイト列を .ppt として開いても落ちないこと（AC-028、M2-T05）。
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = ppew_ooxml::load_ppt(data);
});

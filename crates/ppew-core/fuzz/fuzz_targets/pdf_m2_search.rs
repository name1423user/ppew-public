//! 暗号化の経路も含めて開いた PDF を検索しても落ちないこと（PD-M2-9d）。
#![no_main]

use libfuzzer_sys::fuzz_target;
use ppew_pdfcore::load::{Limits, open_hayro_with_password};
use ppew_pdfcore::search::{SearchOptions, search};
use zeroize::Zeroizing;

fuzz_target!(|data: &[u8]| {
    let limits = Limits {
        max_stream_bytes: 100_000,
        max_total_bytes: 250_000,
        ratio_floor_bytes: 64 << 10,
        max_objects: 10_000,
        max_pages: 100,
        ..Limits::default()
    };
    if let Ok(pdf) = open_hayro_with_password(data.to_vec(), Zeroizing::new("user".into()), &limits)
    {
        let _ = search(&pdf, "a", &SearchOptions::default(), &limits);
    }
});

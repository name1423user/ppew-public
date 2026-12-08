//! 任意のバイト列を PDF として書き込みの経路（lopdf）で開いても落ちないこと（PDF AC-025）。
#![no_main]

use libfuzzer_sys::fuzz_target;
use ppew_pdfcore::load::{Limits, open_lopdf};

fuzz_target!(|data: &[u8]| {
    // 1回の試行を軽くするため上限を小さくする（判定の道筋は既定と同じ。大きさはテストの small() と同じ）。
    let limits = Limits {
        max_stream_bytes: 100_000,
        max_total_bytes: 250_000,
        ratio_floor_bytes: 64 << 10,
        max_objects: 10_000,
        max_pages: 100,
        ..Limits::default()
    };
    let _ = open_lopdf(data, "", &limits);
});

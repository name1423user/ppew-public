//! 任意のバイト列を .pptx として資料モデルまで読んでも落ちないこと（AC-028）。
#![no_main]

use ppew_core::package::{Limits, open_package_bytes};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // open_package と同じく1回の試行を軽くするため上限を小さくする。
    let limits = Limits {
        max_total_size: 64 << 20,
        max_part_size: 16 << 20,
        ..Limits::default()
    };
    if let Ok(pkg) = open_package_bytes(data.to_vec(), &limits) {
        let _ = ppew_ooxml::load_presentation(&pkg);
    }
});

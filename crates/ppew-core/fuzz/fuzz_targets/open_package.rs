//! 任意のバイト列を開き、全部品を読んでも落ちないこと（AC-028）。
#![no_main]

use ppew_core::package::{Limits, open_package_bytes};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // 1回の試行を軽くするため上限を小さくする（上限の判定そのものは同じ処理）。
    let limits = Limits {
        max_total_size: 64 << 20,
        max_part_size: 16 << 20,
        ..Limits::default()
    };
    if let Ok(pkg) = open_package_bytes(data.to_vec(), &limits) {
        let names: Vec<String> = pkg.part_names().map(str::to_owned).collect();
        for name in names {
            let _ = pkg.read_xml_part(&name);
        }
    }
});

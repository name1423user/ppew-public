//! 任意のバイト列を .xlsx として開いても落ちないこと（Sheets AC-029）。
#![no_main]

use ppew_sml::{SmlLimits, open_xlsx_bytes_with};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // 1回の試行を軽くするためセル数・シート数を小さくする（判定の道筋は既定と同じ）。
    let limits = SmlLimits {
        max_cells: 100_000,
        max_sheets: 64,
        ..SmlLimits::default()
    };
    let _ = open_xlsx_bytes_with(data, &limits);
});

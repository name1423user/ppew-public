//! M2 の読み込み（しおり・アクション・添付・取り出し・暗号化）が、任意のバイト列で落ちないこと（PD-M2-9d）。
#![no_main]

use libfuzzer_sys::fuzz_target;
use ppew_pdfcore::actions::ActionOptions;
use ppew_pdfcore::attachments::{AttachmentOptions, safe_file_name};
use ppew_pdfcore::load::{
    Limits, extract_attachment_with_password, open_lopdf_with_password, read_actions_with_password,
    read_attachments_with_password, read_outline_with_password,
};
use ppew_pdfcore::outline::OutlineOptions;
use zeroize::Zeroizing;

fuzz_target!(|data: &[u8]| {
    // 上限は open_pdf_* と同じ小さめの値。固定の短いパスワードで暗号化の経路にも届かせる。
    let limits = Limits {
        max_stream_bytes: 100_000,
        max_total_bytes: 250_000,
        ratio_floor_bytes: 64 << 10,
        max_objects: 10_000,
        max_pages: 100,
        ..Limits::default()
    };
    let pw = || Zeroizing::new("user".to_string());
    let _ = open_lopdf_with_password(data, pw(), &limits);
    let _ = read_outline_with_password(data, pw(), &limits, &OutlineOptions::default());
    let _ = read_actions_with_password(data, pw(), &limits, &ActionOptions::default());
    let aopts = AttachmentOptions {
        max_extract_bytes: 1 << 20,
        ..AttachmentOptions::default()
    };
    if let Ok(list) = read_attachments_with_password(data, pw(), &limits, &aopts) {
        for att in list.iter().take(4) {
            let _ = safe_file_name(&att.name);
            let _ = extract_attachment_with_password(data, pw(), &limits, att, &aopts);
        }
    }
    // 空のパスワード（暗号化されていない・利用者パスワードなし）の経路。
    let _ = read_outline_with_password(
        data,
        Zeroizing::new(String::new()),
        &limits,
        &OutlineOptions::default(),
    );
    let _ = safe_file_name(&String::from_utf8_lossy(data));
});

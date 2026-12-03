//! 落ちたときの stderr（security L2）。既定の表示は落ちた理由の文（資料の文字が混ざりうる）を出すので、
//! 場所と短い固定文だけを出す。各アプリの `main` の最初で `install_panic_hook` を呼ぶ。

use std::panic::Location;

/// stderr に出す1行。落ちた理由の文（payload）は読まない。
pub fn panic_text(loc: Option<&Location<'_>>) -> String {
    match loc {
        Some(l) => format!("内部エラーで止まりました（{}:{}）", l.file(), l.line()),
        None => "内部エラーで止まりました".into(),
    }
}

// mutants: untested — プロセス全体の hook なので、テストで入れると他のテストの失敗の表示を消す（中身は panic_text でテスト）
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        eprintln!("{}", panic_text(info.location()))
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_has_place_only() {
        let here = Location::caller();
        let t = panic_text(Some(here));
        assert!(t.contains(&format!("{}:{}", here.file(), here.line())));
        assert!(t.starts_with("内部エラーで止まりました（"));
        assert_eq!(panic_text(None), "内部エラーで止まりました");
    }
}

//! フィールドの計算（WR-M2-8a）。ページ番号・総ページ数・日付だけ計算し、
//! それ以外は保存されている値（`cached`）をそのまま返す。
use crate::model::Field;

#[derive(Debug, Clone, Copy)]
pub struct FieldCtx {
    pub page: u32,
    pub num_pages: u32,
    /// 今日（年, 月, 日）。時計は呼び出し側が渡す（テストで固定できる）。
    pub today: (i32, u32, u32),
}

pub fn eval(f: &Field, cx: &FieldCtx) -> String {
    let mut it = f.instr.split_whitespace();
    match it.next().map(str::to_ascii_uppercase).as_deref() {
        Some("PAGE") => cx.page.to_string(),
        Some("NUMPAGES") => cx.num_pages.to_string(),
        Some("DATE") => {
            let pat = f
                .instr
                .split_once("\\@")
                .map(|(_, p)| p.trim().trim_start_matches('"'))
                .and_then(|p| p.split('"').next())
                .filter(|p| !p.is_empty())
                .unwrap_or("yyyy/MM/dd");
            date(pat, cx.today)
        }
        _ => f.cached.clone(),
    }
}

/// `yyyy` `yy` `MM` `M` `dd` `d` だけ置き換える。ほかの文字はそのまま。
fn date(pat: &str, (y, m, d): (i32, u32, u32)) -> String {
    let (mut out, mut rest) = (String::new(), pat);
    while !rest.is_empty() {
        let tok = [
            ("yyyy", format!("{y:04}")),
            ("yy", format!("{:02}", y.rem_euclid(100))),
            ("MM", format!("{m:02}")),
            ("M", m.to_string()),
            ("dd", format!("{d:02}")),
            ("d", d.to_string()),
        ]
        .into_iter()
        .find(|(k, _)| rest.starts_with(k));
        match tok {
            Some((k, v)) => {
                out.push_str(&v);
                rest = &rest[k.len()..];
            }
            None => {
                let c = rest.chars().next().unwrap_or_default();
                out.push(c);
                rest = &rest[c.len_utf8().max(1)..];
            }
        }
    }
    out
}

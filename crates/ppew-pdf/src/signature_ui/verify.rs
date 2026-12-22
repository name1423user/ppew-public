//! 既存の電子署名の検証結果と署名欄の状態の表示（PD-M4-2c、AC-011、SPEC:123, 222）。ウィンドウに依存しない。
//! 署名者の名前・欄の名前は外部入力なので、改行・向きの制御文字を除いて短くする。ログには出さない。

use ppew_pdfcore::load::Limits;
use ppew_pdfcore::sign::{
    SignTime, SignatureFieldInfo, SignatureInfo, SignatureStatus, appended_after_signatures,
    appended_after_signatures_with_password, list_signature_fields,
    list_signature_fields_with_password, verify_signatures, verify_signatures_with_password,
};
use zeroize::Zeroizing;

use crate::inspector::Row;

pub const CHECKING: &str = "署名を確認しています…";
pub const FAILED: &str = "署名を確認できませんでした（パスワード付きの PDF などは未対応です）";
pub const FIELDS_FAILED: &str = "署名欄の一覧を読めませんでした";
pub const MISSING: &str = "確認できない署名欄があります";
pub const NOT_GUARANTEED: &str =
    "署名者の名前と日時は、署名に書かれた内容です。本人であることや証明書の信頼は保証しません";
/// 信頼する根を持たないので、後に署名が足された署名はここに入る。
pub const UNTRUSTED_NOTE: &str =
    "「確認できない」には、後に追記があって署名者を確かめられない署名も含みます";
pub const APPENDED: &str = "この署名の後に追記があります";
pub const APPENDED_UNKNOWN: &str = "追記の有無を確認できません";
const TEXT_MAX_CHARS: usize = 80;

pub fn status_text(s: SignatureStatus) -> &'static str {
    match s {
        SignatureStatus::Valid => "有効",
        SignatureStatus::ValidUntrusted => "有効（証明書は信頼されていません）",
        SignatureStatus::Modified => "署名後に変更あり",
        SignatureStatus::Unverifiable => "確認できない",
    }
}

fn time_text(t: &SignTime) -> String {
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

/// 1行で出せる形にする（行を偽装させない）。
fn clean(s: Option<&str>) -> String {
    let t: String = s
        .unwrap_or_default()
        .chars()
        .filter(|&c| {
            !c.is_control()
                && !matches!(c, '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
        })
        .collect();
    if t.is_empty() {
        return "不明".into();
    }
    match t.char_indices().nth(TEXT_MAX_CHARS) {
        Some((i, _)) => format!("{}…", &t[..i]),
        None => t,
    }
}

/// 署名ごとの結果と未署名の欄。署名も欄も無ければ空（何も出さない）。
/// `None` はそれぞれ読めなかったことを表す。
/// `appended` は署名ごとの「後ろに追記があるか」（`appended_after_signatures`、並びは `signatures` と同じ）。
pub fn rows(
    signatures: Option<&[SignatureInfo]>,
    appended: Option<&[bool]>,
    fields: Option<&[SignatureFieldInfo]>,
) -> Vec<Row> {
    let Some(signatures) = signatures else {
        return vec![Row::Note(FAILED.into())];
    };
    let mut r = Vec::new();
    for (i, s) in signatures.iter().enumerate() {
        r.push(Row::Item("署名欄", clean(s.field.as_deref())));
        r.push(Row::Item("状態", status_text(s.status).into()));
        match appended.and_then(|a| a.get(i)) {
            Some(true) => r.push(Row::Item("追記", APPENDED.into())),
            Some(false) => {}
            None => r.push(Row::Item("追記", APPENDED_UNKNOWN.into())),
        }
        r.push(Row::Item("署名者", clean(s.signer.as_deref())));
        let time = s.time.as_ref().map_or_else(|| "不明".into(), time_text);
        r.push(Row::Item("日時", time));
    }
    match fields {
        Some(fields) => {
            for f in fields.iter().filter(|f| !f.signed) {
                r.push(Row::Item("署名欄", clean(Some(&f.name))));
                r.push(Row::Item("状態", format!("未署名（{}ページ）", f.page + 1)));
            }
            if fields.iter().filter(|f| f.signed).count() > signatures.len() {
                r.push(Row::Note(MISSING.into()));
            }
        }
        None => r.push(Row::Note(FIELDS_FAILED.into())),
    }
    if !signatures.is_empty() {
        r.push(Row::Note(NOT_GUARANTEED.into()));
    }
    if signatures
        .iter()
        .any(|s| s.status == SignatureStatus::Unverifiable)
    {
        r.push(Row::Note(UNTRUSTED_NOTE.into()));
    }
    r
}

/// 検証できた署名が1つ以上あるか（状態の帯の「署名あり」）。
pub fn is_signed(rows: &[Row]) -> bool {
    rows.iter()
        .any(|r| matches!(r, Row::Note(n) if n == NOT_GUARANTEED))
}

/// 「署名後に変更あり」「確認できない」の署名があるか（印の色を変える）。
pub fn has_problem(rows: &[Row]) -> bool {
    [SignatureStatus::Modified, SignatureStatus::Unverifiable]
        .into_iter()
        .any(|s| {
            rows.iter()
                .any(|r| matches!(r, Row::Item(_, v) if v == status_text(s)))
        })
}

/// ファイルの中身を検証して行にする（裏で呼ぶ）。
#[cfg(test)] // 製品は `check_with` を使う
pub fn check(data: &[u8]) -> Vec<Row> {
    check_with(data, None)
}

/// [`check`]。`password` があれば暗号化した PDF をそれで開いて検証する。
pub fn check_with(data: &[u8], password: Option<&str>) -> Vec<Row> {
    let limits = Limits::default();
    let (signatures, fields, appended) = match password {
        Some(p) => (
            verify_signatures_with_password(data, p, &limits).ok(),
            list_signature_fields_with_password(data, Zeroizing::new(p.to_owned()), &limits).ok(),
            appended_after_signatures_with_password(data, p, &limits).ok(),
        ),
        None => (
            verify_signatures(data, &limits).ok(),
            list_signature_fields(data, &limits).ok(),
            appended_after_signatures(data, &limits).ok(),
        ),
    };
    rows(
        signatures.as_deref(),
        appended.as_deref(),
        fields.as_deref(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sig(status: SignatureStatus, signer: Option<&str>) -> SignatureInfo {
        SignatureInfo {
            field: Some("Sig1".into()),
            status,
            signer: signer.map(Into::into),
            time: Some(SignTime {
                year: 2026,
                month: 1,
                day: 2,
                hour: 3,
                minute: 4,
                second: 5,
            }),
        }
    }

    fn field(name: &str, signed: bool) -> SignatureFieldInfo {
        SignatureFieldInfo {
            name: name.into(),
            page: 1,
            rect: [0.0; 4],
            signed,
            value_ref: None,
        }
    }

    fn item(k: &'static str, v: &str) -> Row {
        Row::Item(k, v.into())
    }

    #[test]
    fn each_status_signer_and_time() {
        use SignatureStatus::*;
        for (s, text) in [
            (Valid, "有効"),
            (ValidUntrusted, "有効（証明書は信頼されていません）"),
            (Modified, "署名後に変更あり"),
            (Unverifiable, "確認できない"),
        ] {
            let r = rows(
                Some(&[sig(s, Some("Taro"))]),
                Some(&[false]),
                Some(&[field("Sig1", true)]),
            );
            assert!(r.contains(&item("状態", text)));
            assert!(r.contains(&item("署名者", "Taro")));
            assert!(r.contains(&item("日時", "2026-01-02 03:04:05")));
            assert!(r.contains(&Row::Note(NOT_GUARANTEED.into())));
            assert_eq!(
                r.contains(&Row::Note(UNTRUSTED_NOTE.into())),
                s == Unverifiable
            );
            assert!(!r.contains(&Row::Note(MISSING.into())));
        }
    }

    #[test]
    fn appended_note_follows_each_signature() {
        let two = [
            sig(SignatureStatus::Valid, None),
            sig(SignatureStatus::Valid, None),
        ];
        let r = rows(Some(&two), Some(&[true, false]), Some(&[]));
        assert_eq!(r[2], item("追記", APPENDED));
        assert_eq!(
            r.iter().filter(|x| **x == item("追記", APPENDED)).count(),
            1
        );
        let r = rows(Some(&two), None, Some(&[]));
        assert_eq!(r[2], item("追記", APPENDED_UNKNOWN));
    }

    #[test]
    fn unsigned_field_missing_and_failures() {
        assert!(rows(Some(&[]), Some(&[]), Some(&[])).is_empty());
        let r = rows(Some(&[]), Some(&[]), Some(&[field("a.b", false)]));
        assert_eq!(
            r,
            vec![item("署名欄", "a.b"), item("状態", "未署名（2ページ）")]
        );
        let r = rows(Some(&[]), Some(&[]), Some(&[field("x", true)]));
        assert_eq!(r, vec![Row::Note(MISSING.into())]);
        assert_eq!(rows(None, None, Some(&[])), vec![Row::Note(FAILED.into())]);
        assert_eq!(
            rows(Some(&[]), Some(&[]), None),
            vec![Row::Note(FIELDS_FAILED.into())]
        );
        assert_eq!(check(b"not a pdf"), vec![Row::Note(FAILED.into())]);
    }

    #[test]
    fn external_text_is_one_short_line() {
        let evil = format!("A\n状態: 有効\u{202E}{}", "x".repeat(200));
        let r = rows(
            Some(&[sig(SignatureStatus::Modified, Some(&evil))]),
            Some(&[false]),
            Some(&[]),
        );
        let Some(Row::Item(_, v)) = r.get(2) else {
            panic!("signer row");
        };
        assert!(!v.contains(['\n', '\u{202E}']));
        assert_eq!(v.chars().count(), TEXT_MAX_CHARS + 1);
        assert_eq!(clean(Some("\n")), "不明");
    }
}

#[cfg(test)]
mod badge_tests {
    use super::*;

    #[test]
    fn signature_ui_signed_badge() {
        // 署名が無い・読めないときは出さない。
        assert!(!is_signed(&rows(Some(&[]), Some(&[]), Some(&[]))));
        assert!(!is_signed(&rows(None, None, None)));
        let signed = vec![
            Row::Item("状態", status_text(SignatureStatus::Valid).into()),
            Row::Note(NOT_GUARANTEED.into()),
        ];
        assert!(is_signed(&signed) && !has_problem(&signed));
        let changed = vec![Row::Item(
            "状態",
            status_text(SignatureStatus::Modified).into(),
        )];
        assert!(has_problem(&changed));
    }
}

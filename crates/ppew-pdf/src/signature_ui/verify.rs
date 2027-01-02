//! 既存の電子署名の検証結果と署名欄の状態の表示（PD-M4-2c、AC-011、SPEC:123, 222）。ウィンドウに依存しない。
//! 署名者の名前・欄の名前は外部入力なので、改行・向きの制御文字を除いて短くする。ログには出さない。

use ppew_pdfcore::load::{Limit, Limits, OpenError};
use ppew_pdfcore::sign::{
    CertDay, SignTime, SignatureFieldInfo, SignatureInfo, SignatureStatus, SignerCert,
    SignError, appended_after_signatures, appended_after_signatures_with_password,
    list_signature_fields,
    list_signature_fields_with_password, verify_signatures, verify_signatures_with_password,
};
use zeroize::Zeroizing;

use crate::inspector::Row;

pub const CHECKING: &str = "署名を確認しています…";
pub const FAILED: &str = "署名を確認できませんでした";
pub const TOO_MANY: &str = "この PDF には署名がありますが、65個以上あるため確認できません";
pub const TOO_BIG: &str = "この PDF は大きすぎるため、署名を確認できません";
pub const FIELDS_FAILED: &str = "署名欄の一覧を読めませんでした";
pub const MISSING: &str = "確認できない署名欄があります";
pub const NOT_GUARANTEED: &str =
    "署名者の名前と日時は、署名に書かれた内容です。本人であることや証明書の信頼は保証しません";
/// 信頼する根を持たないので、後に署名が足された署名はここに入る。
pub const UNTRUSTED_NOTE: &str =
    "「確認できない」には、後に追記があって署名者を確かめられない署名も含みます";
pub const APPENDED: &str = "この署名の後に追記があります";
pub const APPENDED_UNKNOWN: &str = "追記の有無を確認できません";
pub const UNCHANGED: &str = "署名の後、文書は変わっていません。";
pub const UNTRUSTED_CERT: &str = "証明書の発行元は確かめられません。";
pub const WEAK: &str = "ただし SHA-1 という古い方式のため、偽造を見分けられない恐れがあります。";
pub const CHANGED: &str = "署名の後に、文書が変えられています。";
pub const APPENDED_UNJUDGED: &str =
    "署名した部分は変わっていませんが、後から追記があります。追記の内容は確かめていません。";
pub const UNKNOWN: &str = "この署名は確認できませんでした。";
const TEXT_MAX_CHARS: usize = 80;
const REASON_MAX_CHARS: usize = 256;

pub fn status_text(s: SignatureStatus) -> &'static str {
    match s {
        SignatureStatus::Valid => "有効",
        SignatureStatus::ValidUntrusted => "有効（証明書は信頼されていません）",
        SignatureStatus::ValidWeak => "注意: 古い方式の署名（偽造の恐れ）",
        SignatureStatus::Modified => "署名後に変更あり",
        SignatureStatus::Appended => "追記あり、内容は未判定",
        SignatureStatus::Unverifiable => "確認できない",
    }
}

/// UTC の署名の日時を日本時間にして出す。
fn time_text(t: &SignTime) -> String {
    let t = t.to_jst();
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

/// 1行で出せる形にする（行を偽装させない）。
fn clean(s: Option<&str>) -> String {
    clean_up_to(s, TEXT_MAX_CHARS)
}

fn clean_up_to(s: Option<&str>, max: usize) -> String {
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
    match t.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &t[..i]),
        None => t,
    }
}

/// 右の欄の「署名」に出すもの。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub signed: Vec<Entry>,
    /// 未署名の欄と注意書き（確認中・失敗もここ）。
    pub notes: Vec<Row>,
}

impl Report {
    /// 何も出すものが無い。
    pub fn is_empty(&self) -> bool {
        self.signed.is_empty() && self.notes.is_empty()
    }

    pub fn note(text: &str) -> Self {
        Self {
            signed: Vec::new(),
            notes: vec![Row::Note(text.into())],
        }
    }
}

/// 署名1つ。文字は整えてある。
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub field: String,
    pub signer: String,
    pub status: SignatureStatus,
    pub appended: Option<bool>,
    pub time: String,
    pub reason: Option<String>,
    pub cert: Option<SignerCert>,
}

impl Entry {
    /// 選んだ署名の説明の文。
    pub fn explanation(&self) -> String {
        let mut s = match self.status {
            SignatureStatus::Valid => UNCHANGED.to_string(),
            SignatureStatus::ValidUntrusted => format!("{UNCHANGED}{UNTRUSTED_CERT}"),
            SignatureStatus::ValidWeak => format!("{UNCHANGED}{WEAK}{UNTRUSTED_CERT}"),
            SignatureStatus::Modified => CHANGED.to_string(),
            SignatureStatus::Unverifiable => UNKNOWN.to_string(),
            // 追記の文を含むので、下の注記は足さない。
            SignatureStatus::Appended => return APPENDED_UNJUDGED.to_string(),
        };
        match self.appended {
            Some(true) => {
                s += APPENDED;
                s += "。";
            }
            Some(false) => {}
            None => {
                s += APPENDED_UNKNOWN;
                s += "。";
            }
        }
        s
    }

    /// 選んだ署名の「見出し: 値」。
    pub fn rows(&self) -> Vec<Row> {
        let mut r = vec![
            Row::Item("状態", status_text(self.status).into()),
            Row::Item("署名者", self.signer.clone()),
            Row::Item("日時", self.time.clone()),
        ];
        if let Some(t) = &self.reason {
            r.push(Row::Item("理由", t.clone()));
        }
        if let Some(c) = &self.cert {
            r.push(Row::Item("発行元", issuer_text(c)));
        }
        r.push(Row::Item("署名欄", self.field.clone()));
        r
    }
}

fn issuer_text(c: &SignerCert) -> String {
    let name = clean(Some(&c.issuer));
    if c.self_issued {
        format!("{name}（自分で作った証明書）")
    } else {
        name
    }
}

fn day_text(d: &CertDay) -> String {
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

/// 「証明書を見る」の行。
pub fn cert_rows(c: &SignerCert) -> Vec<Row> {
    vec![
        Row::Item("持ち主", clean(Some(&c.subject))),
        Row::Item("発行元", issuer_text(c)),
        Row::Item("通し番号", clean(Some(&c.serial))),
        Row::Item(
            "有効期間",
            format!(
                "{} から {} まで",
                day_text(&c.not_before),
                day_text(&c.not_after)
            ),
        ),
        Row::Item("SHA-256", clean_up_to(Some(&c.fingerprint), 100)),
    ]
}

/// 署名ごとの結果と未署名の欄。署名も欄も無ければ空（何も出さない）。
/// `None` はそれぞれ読めなかったことを表す。
/// `appended` は署名ごとの「後ろに追記があるか」（`appended_after_signatures`、並びは `signatures` と同じ）。
pub fn report(
    signatures: Option<&[SignatureInfo]>,
    appended: Option<&[bool]>,
    fields: Option<&[SignatureFieldInfo]>,
) -> Report {
    let Some(signatures) = signatures else {
        return Report::note(FAILED);
    };
    let signed = signatures
        .iter()
        .enumerate()
        .map(|(i, s)| Entry {
            field: clean(s.field.as_deref()),
            signer: clean(s.signer.as_deref()),
            status: s.status,
            appended: appended.and_then(|a| a.get(i).copied()),
            time: s.time.as_ref().map_or_else(|| "不明".into(), time_text),
            reason: s
                .reason
                .as_deref()
                .map(|t| clean_up_to(Some(t), REASON_MAX_CHARS)),
            cert: s.cert.clone(),
        })
        .collect();
    let mut r = Vec::new();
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
    Report { signed, notes: r }
}

/// 検証できた署名が1つ以上あるか（状態の帯の「署名あり」）。
pub fn is_signed(report: &Report) -> bool {
    !report.signed.is_empty() || report.notes.contains(&Row::Note(TOO_MANY.into()))
}

/// 検証が失敗した理由の文。
fn why(e: &SignError) -> &'static str {
    match e {
        SignError::TooLarge(Limit::Objects) => TOO_MANY,
        SignError::TooLarge(_) | SignError::Open(OpenError::TooLarge(_)) => TOO_BIG,
        _ => FAILED,
    }
}

/// 「署名後に変更あり」「追記あり」「確認できない」の署名があるか（印の色を変える）。
pub fn has_problem(report: &Report) -> bool {
    report.signed.iter().any(|e| {
        matches!(
            e.status,
            SignatureStatus::Modified
                | SignatureStatus::Appended
                | SignatureStatus::Unverifiable
                | SignatureStatus::ValidWeak
        )
    })
}

/// ファイルの中身を検証して行にする（裏で呼ぶ）。
#[cfg(test)] // 製品は `check_with` を使う
pub fn check(data: &[u8]) -> Report {
    check_with(data, None)
}

/// [`check`]。`password` があれば暗号化した PDF をそれで開いて検証する。
#[cfg(test)]
pub fn check_with(data: &[u8], password: Option<&str>) -> Report {
    check_and_fields(data, password).0
}

/// [`check_with`] と、確かめるのに読んだ署名欄の一覧（呼び出し側が読み直さないように返す）。
pub fn check_and_fields(
    data: &[u8],
    password: Option<&str>,
) -> (Report, Option<Vec<SignatureFieldInfo>>) {
    let limits = Limits::default();
    let (signatures, fields, appended) = match password {
        Some(p) => (
            verify_signatures_with_password(data, p, &limits),
            list_signature_fields_with_password(data, Zeroizing::new(p.to_owned()), &limits).ok(),
            appended_after_signatures_with_password(data, p, &limits).ok(),
        ),
        None => (
            verify_signatures(data, &limits),
            list_signature_fields(data, &limits).ok(),
            appended_after_signatures(data, &limits).ok(),
        ),
    };
    let signatures = match signatures {
        Ok(s) => s,
        Err(e) => return (Report::note(why(&e)), fields),
    };
    let report = report(
        Some(&signatures),
        appended.as_deref(),
        fields.as_deref(),
    );
    (report, fields)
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
            reason: Some("申請\nのため".into()),
            cert: Some(cert()),
        }
    }

    fn cert() -> SignerCert {
        let day = CertDay {
            year: 2027,
            month: 1,
            day: 2,
        };
        SignerCert {
            subject: "Taro".into(),
            issuer: "Taro".into(),
            self_issued: true,
            serial: "07".into(),
            not_before: day,
            not_after: day,
            fingerprint: "AB:CD".into(),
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
    fn time_is_shown_in_japan_time_across_year_end() {
        let t = SignTime {
            year: 2026,
            month: 12,
            day: 31,
            hour: 15,
            minute: 0,
            second: 0,
        };
        assert_eq!(time_text(&t), "2027-01-01 00:00:00");
    }

    #[test]
    fn each_status_signer_and_time() {
        use SignatureStatus::*;
        for (s, text) in [
            (Valid, "有効"),
            (ValidUntrusted, "有効（証明書は信頼されていません）"),
            (ValidWeak, "注意: 古い方式の署名（偽造の恐れ）"),
            (Modified, "署名後に変更あり"),
            (Appended, "追記あり、内容は未判定"),
            (Unverifiable, "確認できない"),
        ] {
            let r = report(
                Some(&[sig(s, Some("Taro"))]),
                Some(&[false]),
                Some(&[field("Sig1", true)]),
            );
            let e = &r.signed[0];
            let rows = e.rows();
            assert!(rows.contains(&item("状態", text)));
            assert!(rows.contains(&item("署名者", "Taro")));
            assert!(rows.contains(&item("日時", "2026-01-02 12:04:05")));
            assert!(rows.contains(&item("理由", "申請のため")), "制御文字は除く");
            assert!(rows.contains(&item("発行元", "Taro（自分で作った証明書）")));
            assert_eq!(
                e.explanation().starts_with(UNCHANGED),
                matches!(s, Valid | ValidUntrusted | ValidWeak)
            );
            assert!(r.notes.contains(&Row::Note(NOT_GUARANTEED.into())));
            assert_eq!(
                r.notes.contains(&Row::Note(UNTRUSTED_NOTE.into())),
                s == Unverifiable
            );
            assert!(!r.notes.contains(&Row::Note(MISSING.into())));
        }
    }

    #[test]
    fn certificate_rows_show_issuer_and_validity() {
        let rows = cert_rows(&cert());
        assert!(rows.contains(&item("有効期間", "2027-01-02 から 2027-01-02 まで")));
        assert!(rows.contains(&item("持ち主", "Taro")));
        assert!(rows.contains(&item("通し番号", "07")));
    }

    #[test]
    fn appended_note_follows_each_signature() {
        let two = [
            sig(SignatureStatus::Valid, None),
            sig(SignatureStatus::Valid, None),
        ];
        let r = report(Some(&two), Some(&[true, false]), Some(&[]));
        assert!(r.signed[0].explanation().contains(APPENDED));
        assert!(!r.signed[1].explanation().contains(APPENDED));
        let r = report(Some(&two), None, Some(&[]));
        assert!(r.signed[0].explanation().contains(APPENDED_UNKNOWN));
    }

    #[test]
    fn unsigned_field_missing_and_failures() {
        assert!(report(Some(&[]), Some(&[]), Some(&[])).is_empty());
        let r = report(Some(&[]), Some(&[]), Some(&[field("a.b", false)]));
        assert_eq!(
            r.notes,
            vec![item("署名欄", "a.b"), item("状態", "未署名（2ページ）")]
        );
        let r = report(Some(&[]), Some(&[]), Some(&[field("x", true)]));
        assert_eq!(r.notes, vec![Row::Note(MISSING.into())]);
        assert_eq!(report(None, None, Some(&[])), Report::note(FAILED));
        assert_eq!(
            report(Some(&[]), Some(&[]), None),
            Report::note(FIELDS_FAILED)
        );
        assert_eq!(check(b"not a pdf"), Report::note(FAILED));
    }

    #[test]
    fn too_many_signatures_says_there_are_signatures() {
        assert_eq!(why(&SignError::TooLarge(Limit::Objects)), TOO_MANY);
        assert_eq!(why(&SignError::Open(OpenError::TooLarge(Limit::Values))), TOO_BIG);
        assert!(is_signed(&Report::note(TOO_MANY)));
        assert!(!is_signed(&Report::note(TOO_BIG)));
    }

    #[test]
    fn external_text_is_one_short_line() {
        let evil = format!("A\n状態: 有効\u{202E}{}", "x".repeat(200));
        let r = report(
            Some(&[sig(SignatureStatus::Modified, Some(&evil))]),
            Some(&[false]),
            Some(&[]),
        );
        let v = &r.signed[0].signer;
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
        assert!(!is_signed(&report(Some(&[]), Some(&[]), Some(&[]))));
        assert!(!is_signed(&report(None, None, None)));
        let entry = |status| Report {
            signed: vec![Entry {
                field: String::new(),
                signer: String::new(),
                status,
                appended: None,
                time: String::new(),
                reason: None,
                cert: None,
            }],
            notes: Vec::new(),
        };
        let ok = entry(SignatureStatus::Valid);
        assert!(is_signed(&ok) && !has_problem(&ok));
        assert!(has_problem(&entry(SignatureStatus::Modified)));
        assert!(has_problem(&entry(SignatureStatus::Appended)));
    }
}

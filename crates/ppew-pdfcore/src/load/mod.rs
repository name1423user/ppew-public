//! 上限つきの読み込み（SPEC 7章、AC-025）。表示は hayro だけ、保存・編集は lopdf で読む（D-120）。
//!
//! lopdf は全部の値を作って持つので、普通の大きな PDF でも数百 MB になる。開く経路では呼ばない。
//! hayro-syntax は展開に上限を持たず、口も無い（docs/vendor/hayro/API-NOTES.md）。そのため渡す前に
//! 生のバイトから全ストリームを測り、開いた後で hayro の読み方でも測る（`scan`）。hayro だけでは
//! 守れない形（暗号化など。`scan::Hidden`）のときだけ、先に lopdf の下見も通す。

mod counted;
mod limits;
mod permissions;
mod scan;
mod unshare;

pub use permissions::{Access, Permissions, access, permissions, permissions_and_access};

use std::panic::{AssertUnwindSafe, catch_unwind};

pub use limits::Limits;

/// 開けなかった理由。文言に資料の中身を入れない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenError {
    /// 壊れている・対応していない形。
    Invalid,
    /// 上限を超えた。
    TooLarge(Limit),
    /// パスワードが要る、または違う。
    Password,
}

/// どの上限に当たったか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    Input,
    Stream,
    Total,
    Ratio,
    Nesting,
    FormDepth,
    Objects,
    Values,
    Pages,
    ImagePixels,
    /// 1ページから取り出す文字の数・行の数（text_edit）。
    TextChars,
    TextLines,
    /// 全文検索の当たりの数・調べる文字の合計（search）。
    SearchHits,
    /// しおりの項目の数・入れ子の深さ・名前つき移動先の木の節の数（outline）。
    OutlineItems,
    OutlineDepth,
    /// 注釈の数・アクションの連鎖の深さと総数・添付の数・名前の長さ（actions・attachments）。
    Annots,
    ActionDepth,
    Actions,
    Attachments,
    NameLength,
    /// 添付の取り出しの展開後の大きさ（attachments::extract）。
    Extract,
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Password => "パスワードが違います",
            Self::Invalid | Self::TooLarge(_) => "このファイルは開けません",
        })
    }
}

impl std::error::Error for OpenError {}

/// パスワードを渡して開いたときの失敗（PD-M2-5a）。`OpenError::Password` を「要る」と「違う」に分ける。
/// パスワードそのものは持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordError {
    /// パスワードが要るのに渡されていない（空）。
    Required,
    /// 渡したパスワードが利用者・所有者のどちらとも合わない。
    Wrong,
    /// パスワード以外の理由（壊れている・上限・未対応の暗号）。
    Open(OpenError),
}

impl std::fmt::Display for PasswordError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Required => f.write_str("パスワードが必要です"),
            Self::Wrong => f.write_str("パスワードが違います"),
            Self::Open(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for PasswordError {}

/// 空のパスワードで断られた＝要る、中身のあるパスワードで断られた＝違う。
pub(crate) fn classify(e: OpenError, password: &str) -> PasswordError {
    match e {
        OpenError::Password if password.is_empty() => PasswordError::Required,
        OpenError::Password => PasswordError::Wrong,
        other => PasswordError::Open(other),
    }
}

/// [`open_hayro`] にパスワードを渡して開く。利用者・所有者のどちらのパスワードでもよい。
/// パスワードは受け取って、使い終わったら（成否にかかわらず）消す。
pub fn open_hayro_with_password(
    data: Vec<u8>,
    password: zeroize::Zeroizing<String>,
    limits: &Limits,
) -> Result<hayro_syntax::Pdf, PasswordError> {
    open_hayro(data, &password, limits).map_err(|e| classify(e, &password))
}

/// [`open_lopdf`] にパスワードを渡して開く。扱いは [`open_hayro_with_password`] と同じ。
pub fn open_lopdf_with_password(
    data: &[u8],
    password: zeroize::Zeroizing<String>,
    limits: &Limits,
) -> Result<lopdf::Document, PasswordError> {
    open_lopdf(data, &password, limits).map_err(|e| classify(e, &password))
}

/// パスワードで開いて `read` で読み、文書とパスワードを（成否にかかわらず）捨てる（PD-M2-5e）。
fn read_with_password<T>(
    data: &[u8],
    password: zeroize::Zeroizing<String>,
    limits: &Limits,
    read: impl FnOnce(&lopdf::Document) -> Result<T, OpenError>,
) -> Result<T, PasswordError> {
    let doc = open_lopdf_with_password(data, password, limits)?;
    read(&doc).map_err(PasswordError::Open)
}

/// 復号して、しおりを読む。
pub fn read_outline_with_password(
    data: &[u8],
    password: zeroize::Zeroizing<String>,
    limits: &Limits,
    opts: &crate::outline::OutlineOptions,
) -> Result<Vec<crate::outline::OutlineItem>, PasswordError> {
    read_with_password(data, password, limits, |d| crate::outline::outline(d, opts))
}

/// 復号して、アクションの一覧を読む（実行しない）。
pub fn read_actions_with_password(
    data: &[u8],
    password: zeroize::Zeroizing<String>,
    limits: &Limits,
    opts: &crate::actions::ActionOptions,
) -> Result<Vec<crate::actions::ActionItem>, PasswordError> {
    read_with_password(data, password, limits, |d| crate::actions::actions(d, opts))
}

/// 復号して、添付の一覧を読む。
pub fn read_attachments_with_password(
    data: &[u8],
    password: zeroize::Zeroizing<String>,
    limits: &Limits,
    opts: &crate::attachments::AttachmentOptions,
) -> Result<Vec<crate::attachments::Attachment>, PasswordError> {
    read_with_password(data, password, limits, |d| {
        crate::attachments::attachments(d, opts)
    })
}

/// 復号して、一覧の `att` の中身を取り出す。
pub fn extract_attachment_with_password(
    data: &[u8],
    password: zeroize::Zeroizing<String>,
    limits: &Limits,
    att: &crate::attachments::Attachment,
    opts: &crate::attachments::AttachmentOptions,
) -> Result<Vec<u8>, PasswordError> {
    read_with_password(data, password, limits, |d| {
        crate::attachments::extract(d, att, opts)
    })
}

/// 保存・編集に使う lopdf の文書を、上限の下見つきで読む。値の数の上限があるので、
/// [`open_hayro`] で表示できても、ここでは断る大きな文書がある。
pub fn open_lopdf(
    data: &[u8],
    password: &str,
    limits: &Limits,
) -> Result<lopdf::Document, OpenError> {
    if data.len() > limits.max_input_bytes {
        return Err(OpenError::TooLarge(Limit::Input));
    }
    guard(|| {
        scan::declared(data, limits)?;
        // lopdf は解析してから数えさせるので、1回の解析で作れる量を先に抑える。
        count_values(data, limits)?;
        let doc = counted::load(data, password, limits)?;
        checked(doc, limits)
    })
}

fn checked(doc: lopdf::Document, limits: &Limits) -> Result<lopdf::Document, OpenError> {
    // 復号できないと中身が読み込まれず下見が空になるので、ここで止める。
    if let Ok(encrypt) = doc.trailer.get(b"Encrypt") {
        let handler = doc
            .dereference(encrypt)
            .and_then(|(_, e)| e.as_dict()?.get(b"Filter")?.as_name());
        return Err(match handler {
            Ok(name) if name != b"Standard" => OpenError::Invalid,
            _ => OpenError::Password,
        });
    }
    scan::document(&doc, limits)?;
    Ok(doc)
}

/// 欄と注釈を読み書きするための文書。[`open_lopdf`] が値の数の上限で断る大きな文書（タグ付き・欄の多い
/// フォーム）は、タグとストリームの中身を持たない形で読み直す。残る値の数の上限は同じ。
pub(crate) fn open_fields(
    data: &[u8],
    password: &str,
    limits: &Limits,
) -> Result<lopdf::Document, OpenError> {
    match open_lopdf(data, password, limits) {
        Err(OpenError::TooLarge(Limit::Values)) => guard(|| {
            scan::object_values(data, limits)?;
            checked(counted::load_fields(data, password, limits)?, limits)
        }),
        other => other,
    }
}

/// 編集用: 注釈などを足すために、ページの木だけを持つ lopdf の文書を読む（D-120）。ほかの物は空（`Null`）。
/// 暗号化した文書は、利用者パスワードが空でも `Password` を返す（権限の制限を通り抜けないように）。
pub(crate) fn open_for_edit(data: &[u8], limits: &Limits) -> Result<lopdf::Document, OpenError> {
    if data.len() > limits.max_input_bytes {
        return Err(OpenError::TooLarge(Limit::Input));
    }
    guard(|| {
        scan::declared(data, limits)?;
        scan::object_values(data, limits)?;
        let doc = counted::load_for_edit(data, limits)?;
        // 利用者パスワードが空の物は lopdf が復号して trailer から /Encrypt を外すので、`was_encrypted` も見る。
        if doc.trailer.has(b"Encrypt") || doc.was_encrypted() {
            return Err(OpenError::Password);
        }
        Ok(doc)
    })
}

/// 暗号化した PDF も書き換えられるように開く（D-137）。所有者パスワードか、編集がすべて許された利用者パスワードだけ。
/// 返す文書は復号済みで `encryption_state` を持つ（追記保存は lopdf が、書き直し保存は [`crate::pages`] が同じ鍵で暗号化し直す）。
/// 暗号化していない PDF はそのまま開く。
///
/// - `Required`: 空のパスワードで開けない、または権限が足りない（権限パスワードが要る）。
/// - `Wrong`: パスワードが違う。
/// - `Open(Invalid)`: 対応していない暗号方式（Standard の R2・R3・R4・R6 で、RC4 か AES だけ）。
pub fn open_for_save_with_password(
    data: &[u8],
    password: &str,
    limits: &Limits,
) -> Result<lopdf::Document, PasswordError> {
    let access = access(data, zeroize::Zeroizing::new(password.to_owned()), limits)?;
    if access.needs_owner_password {
        return Err(PasswordError::Required);
    }
    let doc = open_lopdf(data, password, limits).map_err(|e| classify(e, password))?;
    if let Some(state) = &doc.encryption_state {
        // shortcut: lopdf の読み込みは1つの物の復号の失敗（壊れた AES）を知らせない。口ができたら断る。
        // lopdf は `/EFF`（添付だけの暗号）を扱わないので、書き直しで添付を壊さないように断る。
        if !supported(state)
            || data
                .windows(5)
                .any(|w| w.starts_with(b"/EFF") && !w[4].is_ascii_alphanumeric())
        {
            return Err(PasswordError::Open(OpenError::Invalid));
        }
    }
    Ok(doc)
}

/// テストで往復を確かめた組だけ。lopdf は知らない名前の方式を黙って RC4 にするので、ここで確かめる。
fn supported(s: &lopdf::EncryptionState) -> bool {
    let cfm = |name: &[u8]| {
        (name != b"Identity")
            .then(|| s.crypt_filters().get(name))
            .flatten()
            .map(|f| f.method())
    };
    let both = |ok: &[&[u8]]| {
        [s.default_stream_filter(), s.default_string_filter()]
            .into_iter()
            .all(|n| cfm(n).is_some_and(|m| ok.contains(&m)))
    };
    match (s.revision(), s.version()) {
        (2, 1) | (3, 1 | 2) => true,
        (4, 4) => both(&[b"V2", b"AESV2"]),
        (6, 5) => both(&[b"AESV3"]),
        _ => false,
    }
}

/// 保存の経路の読み込み。`password` が無ければ今までどおり（[`open_for_edit`]。暗号化は `Password`）。
pub(crate) fn open_tree(
    data: &[u8],
    password: Option<&str>,
    limits: &Limits,
) -> Result<lopdf::Document, OpenError> {
    match password {
        None => open_for_edit(data, limits),
        Some(p) => open_for_save_with_password(data, p, limits).map_err(save_error),
    }
}

/// [`open_tree`] の文書全体版。`password` が無いときの暗号化の拒否は呼ぶ側で確かめる。
pub(crate) fn open_full(
    data: &[u8],
    password: Option<&str>,
    limits: &Limits,
) -> Result<lopdf::Document, OpenError> {
    match password {
        None => open_lopdf(data, "", limits),
        Some(p) => open_for_save_with_password(data, p, limits).map_err(save_error),
    }
}

pub(crate) fn save_error(e: PasswordError) -> OpenError {
    match e {
        PasswordError::Open(e) => e,
        PasswordError::Required | PasswordError::Wrong => OpenError::Password,
    }
}

/// 暗号化の辞書を読む下見（[`permissions`]・[`access`] 用）。
fn open_locked(data: &[u8], limits: &Limits) -> Result<lopdf::Document, OpenError> {
    if data.len() > limits.max_input_bytes {
        return Err(OpenError::TooLarge(Limit::Input));
    }
    guard(|| {
        scan::declared(data, limits)?;
        scan::object_values(data, limits)?;
        let mut doc = counted::load_for_edit(data, limits)?;
        // 利用者パスワードが空の物は lopdf が復号して /Encrypt を外すので、権限を読めるように戻す。
        if let Some(state) = doc.encryption_state.take() {
            let dict = state.encode().map_err(|_| OpenError::Invalid)?;
            let id = doc.add_object(dict);
            doc.trailer.set("Encrypt", id);
        }
        Ok(doc)
    })
}

/// ファイルに直接ある値と、オブジェクトストリームの中の値を数える（展開の上限もここで先に当たる）。
fn count_values(data: &[u8], limits: &Limits) -> Result<usize, OpenError> {
    let mut values = scan::file_values(data, limits)?;
    scan::raw(data, limits, |dict, plain| {
        if let Some(first) = dict.get::<i64>(b"First") {
            let left = limits.max_values.saturating_sub(values);
            values = values.saturating_add(counted::members(plain, first, left)?.0);
        }
        Ok(())
    })?;
    Ok(values)
}

/// 表示に使う hayro の文書を開く。
///
/// 描画でも hayro を呼ぶ所は [`guard`] で包むこと。
pub fn open_hayro(
    data: Vec<u8>,
    password: &str,
    limits: &Limits,
) -> Result<hayro_syntax::Pdf, OpenError> {
    if data.len() > limits.max_input_bytes {
        return Err(OpenError::TooLarge(Limit::Input));
    }
    guard(|| {
        scan::declared(&data, limits)?;
        // hayro は開く中で上限なしに展開するので、渡す前に測る。
        if scan::before_hayro(&data, limits)? {
            drop(open_lopdf(&data, password, limits)?);
        }
        // 渡したバイト列は hayro が持つので、同じページを分ける下見の分を先に持っておく。
        let data: std::sync::Arc<Vec<u8>> = std::sync::Arc::new(data);
        let data_copy = data.clone();
        let pdf = hayro_syntax::Pdf::new_with_password(data, password).map_err(|e| match e {
            // mutants: untested — 守りの腕。`/Encrypt` を #xx で書いても・xref ストリームや追記の trailer にだけ置いても、手前の `before_hayro` が先に `Password` にするので届かない（`encrypt_cannot_hide_from_the_scan` で固定）
            hayro_syntax::LoadPdfError::Decryption(
                hayro_syntax::DecryptionError::PasswordProtected,
            ) => OpenError::Password,
            _ => OpenError::Invalid,
        })?;
        scan::hayro(&pdf, limits)?;
        if let Some(copy) = unshare::pages(&data_copy, &pdf, limits)
            && let Ok(split) = hayro_syntax::Pdf::new(copy)
            && split.pages().len() > pdf.pages().len()
        {
            scan::hayro(&split, limits)?;
            return Ok(split);
        }
        Ok(pdf)
    })
}

/// 下見が数える値の数。lopdf が作る数より少なくならないことをテストで確かめる口。
#[doc(hidden)]
pub fn scanned_values(data: &[u8]) -> Result<usize, OpenError> {
    let limits = Limits {
        max_values: usize::MAX,
        ..Limits::default()
    };
    guard(|| count_values(data, &limits))
}

/// 中の panic を「このファイルは開けません」にする。メモリ不足・無限ループ・スタックあふれは止まらない。
pub fn guard<T>(f: impl FnOnce() -> Result<T, OpenError>) -> Result<T, OpenError> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(Err(OpenError::Invalid))
}

#[cfg(test)]
mod load_security {
    use super::*;

    #[test]
    fn panic_becomes_invalid() {
        let r: Result<(), _> = guard(|| panic!("試し"));
        assert_eq!(r, Err(OpenError::Invalid));
        assert_eq!(OpenError::Invalid.to_string(), "このファイルは開けません");
    }

    /// lopdf の下見を通さず、hayro の側の測り方だけを確かめる（相互参照表は hayro が作り直す）。
    #[test]
    fn hayro_side_measures_page_contents() {
        let content = " ".repeat(1000);
        let data = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /Contents [4 0 R 4 0 R] >>\nendobj\n\
             4 0 obj\n<< /Length 1000 >>\nstream\n{content}\nendstream\nendobj\n\
             trailer\n<< /Root 1 0 R >>\n%%EOF"
        );
        let pdf = hayro_syntax::Pdf::new(data.into_bytes()).unwrap();
        let mut limits = Limits {
            max_stream_bytes: 2002,
            ..Limits::default()
        };
        assert_eq!(scan::hayro(&pdf, &limits), Ok(()));
        limits.max_stream_bytes = 2001;
        assert_eq!(
            scan::hayro(&pdf, &limits),
            Err(OpenError::TooLarge(Limit::Stream))
        );
    }

    #[test]
    fn defaults_match_d114() {
        let l = Limits::default();
        assert_eq!(l.max_input_bytes, 134_217_728);
        assert_eq!(l.max_stream_bytes, 67_108_864);
        assert_eq!(l.max_total_bytes, 1_073_741_824);
        assert_eq!(l.max_objstm_bytes, 50_331_648);
        assert_eq!(l.max_page_contents_bytes, 201_326_592);
        assert_eq!((l.max_ratio, l.ratio_floor_bytes), (1000, 33_554_432));
        assert_eq!((l.max_nesting_depth, l.max_form_depth), (64, 16));
        assert_eq!((l.max_objects, l.max_pages), (1_000_000, 10_000));
        assert_eq!(l.max_values, 500_000);
        assert_eq!(l.max_image_pixels, 40_000_000);
        assert_eq!((l.max_text_chars, l.max_text_lines), (100_000, 5_000));
    }

    #[test]
    fn scanned_values_ignore_the_default_limit() {
        let data = format!("%PDF-1.7\n1 0 obj\n[{}]\nendobj\n", "0 ".repeat(600_000));
        assert!(scanned_values(data.as_bytes()).is_ok_and(|n| n > 500_000));
    }

    /// 編集用の読み込みの入力上限は、ちょうどなら通り、1バイト超えたら断る。
    #[test]
    fn open_for_edit_input_limit_is_exact() {
        let mut doc = lopdf::Document::with_version("1.7");
        let pages = doc.new_object_id();
        doc.objects.insert(
            pages,
            lopdf::dictionary! { "Type" => "Pages", "Kids" => Vec::<lopdf::Object>::new(), "Count" => 0 }
                .into(),
        );
        let root = doc.add_object(lopdf::dictionary! { "Type" => "Catalog", "Pages" => pages });
        doc.trailer.set("Root", root);
        let mut data = Vec::new();
        doc.save_to(&mut data).unwrap();
        let limits = |max_input_bytes| Limits {
            max_input_bytes,
            ..Limits::default()
        };
        assert!(open_for_edit(&data, &limits(data.len())).is_ok());
        assert_eq!(
            open_for_edit(&data, &limits(data.len() - 1)).map(drop),
            Err(OpenError::TooLarge(Limit::Input))
        );
    }
}

//! 権限（編集の制限）。/Encrypt の辞書の /P・/R だけを読む（D-120、PD-M2-5b）。
//!
//! PDF 32000-1 表22: 所有者パスワードで開いたときは /P に関係なく全許可、
//! 利用者パスワード（空を含む）で開いたときは /P に従う。

use super::{Limits, OpenError, PasswordError, open_locked};
use zeroize::Zeroizing;

/// できること。暗号化なしは全部 true。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permissions {
    pub print: bool,
    /// 内容の編集（bit 4）。
    pub edit: bool,
    pub copy: bool,
    /// 注釈の追加・変更（bit 6）。
    pub annotate: bool,
    pub fill_forms: bool,
    /// 支援技術向けの抽出（bit 10）。
    pub extract: bool,
    /// ページの挿入・回転・削除（bit 11）。
    pub assemble: bool,
}

impl Permissions {
    pub const ALL: Self = Self {
        print: true,
        edit: true,
        copy: true,
        annotate: true,
        fill_forms: true,
        extract: true,
        assemble: true,
    };

    /// /R と /P から。R2 は bit 3〜6 だけが意味を持つので、残りは近い bit に従わせる。
    fn from_bits(revision: i64, p: i64) -> Self {
        let bit = |n: u32| p >> (n - 1) & 1 == 1;
        let r2 = revision == 2;
        Self {
            print: bit(3),
            edit: bit(4),
            copy: bit(5),
            annotate: bit(6),
            fill_forms: if r2 { bit(6) } else { bit(9) },
            extract: if r2 { bit(5) } else { bit(10) },
            assemble: if r2 { bit(4) } else { bit(11) },
        }
    }

    /// 編集（内容・注釈・フォーム・ページ）がすべて許されているか。
    pub fn can_edit(&self) -> bool {
        self.edit && self.annotate && self.fill_forms && self.assemble
    }
}

/// パスワードで開いたときの権限。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Access {
    /// 実際に使える権限（所有者なら全部）。
    pub permissions: Permissions,
    /// 所有者パスワードで開いた（暗号化なしも true）。
    pub owner: bool,
    /// 編集の前に権限パスワード（所有者）を求める必要がある。
    pub needs_owner_password: bool,
}

/// ファイルが宣言する権限（/P そのまま）。暗号化なしは全許可。パスワードは要らない。
pub fn permissions(data: &[u8], limits: &Limits) -> Result<Permissions, OpenError> {
    let doc = open_locked(data, limits)?;
    declared(&doc)
}

fn declared(doc: &lopdf::Document) -> Result<Permissions, OpenError> {
    if !doc.trailer.has(b"Encrypt") {
        return Ok(Permissions::ALL);
    }
    let d = doc.get_encrypted().map_err(|_| OpenError::Invalid)?;
    if d.get(b"Filter").and_then(|f| f.as_name()).ok() != Some(b"Standard".as_slice()) {
        return Err(OpenError::Invalid);
    }
    let int = |k: &[u8]| {
        d.get(k)
            .and_then(|o| o.as_i64())
            .map_err(|_| OpenError::Invalid)
    };
    let r = int(b"R")?;
    if !(2..=6).contains(&r) {
        return Err(OpenError::Invalid);
    }
    // /P は符号付き32bit（符号なしで書く PDF もあるので下位32bitだけ見る）
    Ok(Permissions::from_bits(r, i64::from(int(b"P")? as i32)))
}

/// パスワードを確かめて、実際に使える権限を返す。空なら利用者パスワード（空）として試す。
/// パスワードは使い終わったら消える。
pub fn access(
    data: &[u8],
    password: Zeroizing<String>,
    limits: &Limits,
) -> Result<Access, PasswordError> {
    permissions_and_access(data, password, limits)
        .map_err(PasswordError::Open)?
        .1
}

/// [`permissions`] と [`access`] を1回の読み込みで返す。開くたびの確認で同じ下見を繰り返さないため。
pub fn permissions_and_access(
    data: &[u8],
    password: Zeroizing<String>,
    limits: &Limits,
) -> Result<(Permissions, Result<Access, PasswordError>), OpenError> {
    let doc = open_locked(data, limits)?;
    let p = declared(&doc)?;
    Ok((p, authenticate(&doc, p, &password)))
}

fn authenticate(
    doc: &lopdf::Document,
    p: Permissions,
    password: &str,
) -> Result<Access, PasswordError> {
    if !doc.trailer.has(b"Encrypt") {
        return Ok(Access {
            permissions: p,
            owner: true,
            needs_owner_password: false,
        });
    }
    if doc.authenticate_owner_password(password).is_ok() {
        let permissions = Permissions::ALL;
        return Ok(Access {
            permissions,
            owner: true,
            needs_owner_password: false,
        });
    }
    if doc.authenticate_user_password(password).is_ok() {
        return Ok(Access {
            permissions: p,
            owner: false,
            needs_owner_password: !p.can_edit(),
        });
    }
    Err(if password.is_empty() {
        PasswordError::Required
    } else {
        PasswordError::Wrong
    })
}

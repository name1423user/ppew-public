//! 保存。何も変えない保存は ppew-ooxml の `save_unchanged_to_vec`（全部品を元のまま写す）。
use ppew_core::package::{Limits, Package, open_package_bytes};
mod body;
mod defs;
mod new;
mod raw;

pub use new::save_new;
use ppew_ooxml::{PartChanges, SaveError, save_unchanged_to_vec, save_with_changes_to_vec};

/// 開いたパッケージを何も変えずに zip のバイト列にする。
pub fn save_unchanged(pkg: &Package) -> Result<Vec<u8>, SaveError> {
    save_unchanged_to_vec(pkg)
}

/// バイト列を開いて何も変えずに保存する（往復の検査用）。
pub fn roundtrip_bytes(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    let pkg = open_package_bytes(bytes, &Limits::default()).map_err(|e| e.to_string())?;
    save_unchanged(&pkg).map_err(|e| e.to_string())
}

/// 編集した文書の保存（WR-M5-1a・1b）。変えた本文・スタイル・番号の部品だけ書き直し、
/// 他の部品は元のまま（変えていなければ全部元のまま写す）。
pub fn save_edited(pkg: &Package, ed: &crate::edit::Editor) -> Result<Vec<u8>, SaveError> {
    let doc = ed.document();
    let read = |name: &str| pkg.read_xml_part(name).map_err(|_| SaveError::Broken);
    let mut changes = PartChanges::new();
    if ed.is_modified() {
        let main = &doc.main_part;
        let xml = body::body_xml(&read(main)?, main, ed.original_body(), &doc.body)?;
        changes.insert(main.clone(), xml);
    }
    if doc.styles != ed.original_styles() {
        let part = ed
            .original_styles()
            .first()
            .map(|s| s.source.part.clone())
            .ok_or(SaveError::Unsupported(
                "スタイルの部品が無い文書へのスタイルの追加にはまだ対応していません",
            ))?;
        if let Some(x) = defs::styles_xml(&read(&part)?, ed.original_styles(), &doc.styles)? {
            changes.insert(part, x);
        }
    }
    if &doc.numbering != ed.original_numbering() {
        let part = doc.numbering.part.clone().ok_or(SaveError::Unsupported(
            "番号の部品が無い文書への番号の追加にはまだ対応していません",
        ))?;
        if let Some(x) =
            defs::numbering_xml(&read(&part)?, ed.original_numbering(), &doc.numbering)?
        {
            changes.insert(part, x);
        }
    }
    save_with_changes_to_vec(pkg, &changes)
}

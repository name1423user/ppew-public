//! 保存。何も変えない保存は ppew-ooxml の `save_unchanged_to_vec`（全部品を元のまま写す）。
use ppew_core::package::{Limits, Package, open_package_bytes};
mod body;
mod defs;
mod new;
mod parts;
mod raw;

pub use new::save_new;
use ppew_ooxml::{
    PartChanges, SaveError, save_unchanged_to_vec, save_with_changes_to_vec, save_with_parts_to_vec,
};

/// 開いたパッケージを何も変えずに zip のバイト列にする。
pub fn save_unchanged(pkg: &Package) -> Result<Vec<u8>, SaveError> {
    save_unchanged_to_vec(pkg)
}

/// バイト列を開いて何も変えずに保存する（往復の検査用）。
pub fn roundtrip_bytes(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    let pkg = open_package_bytes(bytes, &Limits::default()).map_err(|e| e.to_string())?;
    save_unchanged(&pkg).map_err(|e| e.to_string())
}

/// 編集した文書の保存（WR-M5-1a〜1e）。変えた本文・表・スタイル・番号・節・ヘッダーフッター・脚注の部品だけ
/// 書き直し、他の部品は元のまま（変えていなければ全部元のまま写す）。新しい画像・ヘッダーフッター・脚注の
/// 部品は `save_with_parts_to_vec`（D-058）で足す。
pub fn save_edited(pkg: &Package, ed: &crate::edit::Editor) -> Result<Vec<u8>, SaveError> {
    let doc = ed.document();
    let read = |name: &str| pkg.read_xml_part(name).map_err(|_| SaveError::Broken);
    if doc.comments != ed.original_comments() {
        return Err(SaveError::Unsupported(
            "コメントの追加・返信・解決・削除の保存はまだできません",
        ));
    }
    let mut changes = PartChanges::new();
    let mut cx = parts::Ctx::new(Some(pkg), &doc.main_part);
    let main = &doc.main_part;
    let mut main_xml = None;
    if ed.is_modified() {
        main_xml = Some(body::body_xml(
            &read(main)?,
            main,
            ed.original_body(),
            &doc.body,
        )?);
        cx.add_images(&doc.body)?;
    }
    if doc.sections != ed.original_sections() {
        let base = match main_xml.take() {
            Some(x) => x,
            None => read(main)?,
        };
        main_xml = Some(parts::sections_xml(
            &base,
            ed.original_sections(),
            &doc.sections,
        )?);
    }
    if let Some(x) = main_xml {
        changes.insert(main.clone(), x);
    }
    let pfx = parse_pfx(&read(main)?)?;
    parts::headers_footers(&mut cx, ed, pkg, &pfx)?;
    parts::footnotes(&mut cx, ed, pkg)?;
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
    if cx.finish(&mut changes)? {
        save_with_parts_to_vec(pkg, &changes, &[])
    } else {
        save_with_changes_to_vec(pkg, &changes)
    }
}

/// 本文の `w:` の接頭辞（新しく書く段落に使う）。
fn parse_pfx(xml: &[u8]) -> Result<String, SaveError> {
    let root = raw::parse_raw(xml)?;
    Ok(root.kid("body").map_or("w:", |b| b.prefix()).to_string())
}

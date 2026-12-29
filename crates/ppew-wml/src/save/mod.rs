//! 保存。何も変えない保存は ppew-ooxml の `save_unchanged_to_vec`（全部品を元のまま写す）。
use ppew_core::package::{Limits, Package, open_package_bytes};
mod body;
mod comments;
mod defs;
mod links;
mod new;
mod parts;
pub(crate) mod raw;
mod source;
mod table;

pub(crate) use links::{links, links_part};
pub use new::save_new;
pub(crate) use parts::NOTE_WITHOUT_REF;
mod verify;
use ppew_ooxml::{
    PartChanges, SaveError, save_unchanged_to_vec, save_with_changes_to_vec, save_with_parts_to_vec,
};
pub use verify::reads_back;

/// 開いたパッケージを何も変えずに zip のバイト列にする。
pub fn save_unchanged(pkg: &Package) -> Result<Vec<u8>, SaveError> {
    save_unchanged_to_vec(pkg)
}

/// バイト列を開いて何も変えずに保存する（往復の検査用）。
pub fn roundtrip_bytes(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    let pkg = open_package_bytes(bytes, &Limits::default()).map_err(|e| e.to_string())?;
    save_unchanged(&pkg).map_err(|e| e.to_string())
}

/// 開いた文書の本文が、いまの編集のまま保存できるかを調べる（UI-2k）。保存の時ではなく、操作の時に
/// 知らせるため。本文の部品は開いた時に一度だけ読む。
pub struct SaveCheck {
    main: String,
    xml: Vec<u8>,
    root: raw::Raw,
}

impl SaveCheck {
    pub fn new(pkg: &Package, main: &str) -> Option<Self> {
        let xml = pkg.read_xml_part(main).ok()?.to_vec();
        let root = raw::parse_raw(&xml).ok()?;
        Some(Self {
            main: main.into(),
            xml,
            root,
        })
    }

    /// 本文を保存と同じ書き方で組み立ててみる。書けなければ、保存が断る理由。
    pub fn check(&self, ed: &crate::edit::Editor) -> Result<(), SaveError> {
        // 段落1つの中の変更は、そのブロックだけ組み立てる。ほかの操作は全体を確かめる（保存でも全体を組む）。
        if let Some(at) = ed.last_single_change() {
            return body::check_block(
                &self.xml,
                &self.root,
                &self.main,
                ed.original_body(),
                &ed.document().body,
                at,
                &ed.resolved,
                &ed.removed_breaks(),
            );
        }
        if !ed.is_modified() {
            return Ok(());
        }
        body::body_xml_at(
            &self.xml,
            &self.root,
            &self.main,
            ed.original_body(),
            &ed.document().body,
            &ed.resolved,
            &ed.removed_breaks(),
        )
        .map(drop)
    }
}

/// 編集した文書の保存（WR-M5-1a〜1e）。変えた本文・表・スタイル・番号・節・ヘッダーフッター・脚注の部品だけ
/// 書き直し、他の部品は元のまま（変えていなければ全部元のまま写す）。新しい画像・ヘッダーフッター・脚注の
/// 部品は `save_with_parts_to_vec`（D-058）で足す。
pub fn save_edited(pkg: &Package, ed: &crate::edit::Editor) -> Result<Vec<u8>, SaveError> {
    save_edited_with(pkg, ed, None)
}

/// [`save_edited`] で、開いた時に読んだ本文（`SaveCheck`）を読み直さずに使う。
pub fn save_edited_with(
    pkg: &Package,
    ed: &crate::edit::Editor,
    read_before: Option<&SaveCheck>,
) -> Result<Vec<u8>, SaveError> {
    let doc = ed.document();
    let read = |name: &str| pkg.read_xml_part(name).map_err(|_| SaveError::Broken);
    let mut changes = PartChanges::new();
    let mut cx = parts::Ctx::new(Some(pkg), &doc.main_part);
    let main = &doc.main_part;
    if !pkg.contains(main) {
        return Err(SaveError::Broken);
    }
    let mut main_xml = None;
    if ed.is_modified() {
        // 本文の写しは、画像の番号か表の幅を埋めるときだけ作る
        let mut blocks = std::borrow::Cow::Borrowed(doc.body.as_slice());
        if parts::has_image(&blocks) {
            parts::shift_image_ids(blocks.to_mut(), parts::last_image_id(pkg));
        }
        let page = doc.sections.first().cloned().unwrap_or_default();
        let column = crate::page_display::PageGeometry::from_section(&page).column_width();
        table::fill_widths(&mut blocks, ed.original_body(), main, column);
        // 入力欄は元の XML に書いてから、本文の差し替えに使う（読み直しの写しは使えない）。
        let filled = if doc.form_fields != ed.original_fields() {
            let xml = read(main)?;
            Some(
                crate::form_fill::write(&xml, ed.original_fields(), &doc.form_fields)
                    .ok_or(SaveError::Broken)?,
            )
        } else {
            None
        };
        let kept = read_before.filter(|k| k.main == *main && filled.is_none());
        main_xml = Some(match kept {
            Some(k) => body::body_xml_at(
                &k.xml,
                &k.root,
                main,
                ed.original_body(),
                &blocks,
                &ed.resolved,
                &ed.removed_breaks(),
            )?,
            None => body::body_xml(
                &match filled {
                    Some(x) => x,
                    None => read(main)?,
                },
                main,
                ed.original_body(),
                &blocks,
                &ed.resolved,
                &ed.removed_breaks(),
            )?,
        });
        cx.add_images(&blocks)?;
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
    comments::save_comments(&mut cx, ed, pkg, &mut main_xml)?;
    parts::headers_footers(&mut cx, ed, pkg)?;
    parts::footnotes(&mut cx, ed, pkg, &mut main_xml)?;
    if let Some(x) = main_xml {
        changes.insert(main.clone(), x);
    }
    if doc.styles != ed.original_styles() {
        cx.defs_part("styles", |x| {
            defs::styles_xml(x, ed.original_styles(), &doc.styles)
        })?;
    }
    let mirror = doc.mirror_margins != ed.original_mirror_margins();
    let track = doc.track_revisions != ed.original_track_revisions();
    if mirror || track {
        // 同じ部品なので、1回の書き直しで両方を当てる
        cx.defs_part("settings", |x| {
            let a = match mirror {
                true => defs::mirror_xml(x, doc.mirror_margins)?,
                false => None,
            };
            let b = match track {
                true => defs::track_xml(a.as_deref().unwrap_or(x), doc.track_revisions)?,
                false => None,
            };
            Ok(b.or(a))
        })?;
    }
    if &doc.numbering != ed.original_numbering() {
        cx.defs_part("numbering", |x| {
            defs::numbering_xml(x, ed.original_numbering(), &doc.numbering)
        })?;
    }
    if cx.finish(&mut changes)? {
        save_with_parts_to_vec(pkg, &changes, &[])
    } else {
        save_with_changes_to_vec(pkg, &changes)
    }
}

//! つながった数字の customXml 部品（D-167）を、書き直すか本文からの関係と一緒に足す。
use super::parts::{Ctx, R};
use ppew_core::links::{Link, is_links_part, to_xml};
use ppew_core::package::Package;
use ppew_ooxml::{PartChanges, SaveError, save_with_parts_to_vec};

/// 私たちの部品の名前。Word が名前を変えても中身の名前空間で見つける。
pub(crate) fn links_part(pkg: &Package) -> Option<String> {
    pkg.part_names()
        .find(|n| {
            let low = n.to_ascii_lowercase();
            low.trim_start_matches('/').starts_with("customxml/")
                && low.ends_with(".xml")
                && pkg.read_xml_part(n).is_ok_and(|b| is_links_part(&b))
        })
        .map(|n| format!("/{}", n.trim_start_matches('/')))
}

/// 一覧を書いた zip。書く物が無ければ（部品が無く一覧も空）`None`。
pub(crate) fn links(
    pkg: &Package,
    main: &str,
    links: &[Link],
) -> Result<Option<Vec<u8>>, SaveError> {
    let xml = to_xml(links).into_bytes();
    let mut cx = Ctx::new(Some(pkg), main);
    match links_part(pkg) {
        Some(name) => cx.parts_replace(&name, xml),
        None if links.is_empty() => return Ok(None),
        None => {
            let free = |i: u32| format!("/customXml/ppewLinks{i}.xml");
            let name = (1..)
                .map(free)
                .find(|n| !pkg.contains(n))
                .ok_or(SaveError::Broken)?;
            let rels = String::from_utf8_lossy(
                &pkg.read_xml_part(&super::parts::rels_name(main))
                    .unwrap_or_default(),
            )
            .into_owned();
            let id = (1..)
                .map(|i| format!("rIdPpewLinks{i}"))
                .find(|id| !rels.contains(id.as_str()))
                .ok_or(SaveError::Broken)?;
            cx.add_part(&name, xml)?;
            cx.add_override(&name, "application/xml");
            // 部品は根の下の customXml。本文からは上へ戻って指す
            let up = "../".repeat(main.matches('/').count().saturating_sub(1));
            cx.add_rel_full(
                main,
                &id,
                &format!("{R}/customXml"),
                &format!("{up}{}", &name[1..]),
            );
        }
    }
    let mut changes = PartChanges::new();
    cx.finish(&mut changes)?;
    save_with_parts_to_vec(pkg, &changes, &[]).map(Some)
}

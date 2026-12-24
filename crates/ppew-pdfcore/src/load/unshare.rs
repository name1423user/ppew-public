//! 同じページを2回指すページの木への対処（D-185）。hayro は同じ参照のページを1回しか持たないので、
//! そのままだとページが欠け、以降の番号が保存する側（lopdf は2回数える）とずれる。
//! 表示用の写しにだけ、2回目からのページの複製を追記する。元のバイト列は変えない。

use std::collections::HashSet;

use lopdf::{IncrementalDocument, Object, ObjectId};

use super::{Limits, open_lopdf};

/// 同じページがあれば、分けた写しを返す。無い・直せない（暗号化など）なら `None`。
pub(super) fn pages(data: &[u8], pdf: &hayro_syntax::Pdf, limits: &Limits) -> Option<Vec<u8>> {
    // 同じページがあるのは /Count が表示できる枚数より多い文書だけ。ほかは lopdf で読み直さない。
    let xref = pdf.xref();
    let count = xref
        .get::<hayro_syntax::object::Dict<'_>>(xref.root_id())?
        .get::<hayro_syntax::object::Dict<'_>>(b"Pages")?
        .get::<u32>(b"Count")?;
    if count as usize <= pdf.pages().len() {
        return None;
    }
    let doc = open_lopdf(data, "", limits).ok()?;
    let root = doc
        .catalog()
        .ok()?
        .get(b"Pages")
        .ok()?
        .as_reference()
        .ok()?;
    let mut inc = IncrementalDocument::create_from(data.to_vec(), doc);
    let mut seen = HashSet::new();
    let mut nodes: Vec<ObjectId> = vec![root];
    let (mut total, mut changed) = (0usize, false);
    while let Some(node) = nodes.pop() {
        let prev = inc.get_prev_documents();
        let dict = prev.get_dictionary(node).ok()?;
        let (_, kids) = prev.dereference(dict.get(b"Kids").ok()?).ok()?;
        let mut kids = kids.as_array().ok()?.clone();
        let mut split = false;
        for kid in &mut kids {
            total += 1;
            if total > limits.max_objects {
                return None;
            }
            let Ok(id) = kid.as_reference() else {
                continue;
            };
            let prev = inc.get_prev_documents();
            let Ok(child) = prev.get_dictionary(id) else {
                continue;
            };
            if child.has(b"Kids") {
                // 中身のある節の繰り返しは開く前に断っている。空の節は何度出てもよい。
                if seen.insert(id) {
                    nodes.push(id);
                }
            } else if !seen.insert(id) {
                let mut copy = child.clone();
                copy.set("Parent", node);
                *kid = Object::Reference(inc.new_document.add_object(copy));
                (split, changed) = (true, true);
            }
        }
        if split {
            inc.opt_clone_object_to_new_document(node).ok()?;
            let dict = inc.new_document.get_dictionary_mut(node).ok()?;
            dict.set("Kids", kids);
        }
    }
    if !changed {
        return None;
    }
    let mut out = Vec::new();
    inc.save_to(&mut out).ok()?;
    Some(out)
}

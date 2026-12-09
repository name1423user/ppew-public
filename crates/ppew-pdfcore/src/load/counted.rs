//! lopdf の読み込み中の、オブジェクトストリームの展開の累計とオブジェクト数の上限（D-114・D-119）。
//!
//! lopdf の口は `filter`（関数ポインタ）だけなので、数はスレッドごとの置き場に持つ（lopdf の rayon の
//! feature は切ってあり、呼んだスレッドで動く）。超えた後は何も受け取らず、残りを展開させない。

use std::cell::RefCell;
use std::collections::HashSet;

use lopdf::xref::XrefRecovery;
use lopdf::{DecompressError, Document, LoadOptions, Object, ObjectId};

use super::{Limit, Limits, OpenError};

#[derive(Default)]
struct Count {
    limits: Limits,
    total: usize,
    ids: HashSet<ObjectId>,
    over: Option<Limit>,
}

thread_local!(static COUNT: RefCell<Count> = RefCell::default());

fn count(id: ObjectId, object: &mut Object) -> Option<(ObjectId, Object)> {
    COUNT.with_borrow_mut(|c| {
        if c.over.is_some() {
            return None;
        }
        c.ids.insert(id);
        if c.ids.len() > c.limits.max_objects {
            c.over = Some(Limit::Objects);
            return None;
        }
        // 読み込み中に lopdf が展開するのはオブジェクトストリーム。同じ量をここで先に数える。
        // 失敗（1本の上限を含む）は lopdf の側でも起きるので、そちらに任せる。
        if let Object::Stream(stream) = object
            && stream.dict.has_type(b"ObjStm")
            && let Ok(plain) = stream.get_plain_content_with_limit(c.limits.max_stream_bytes)
        {
            c.total = c.total.saturating_add(plain.len());
            if c.total > c.limits.max_objstm_bytes {
                c.over = Some(Limit::Total);
                return None;
            }
        }
        // 戻り値が使われるのはオブジェクトストリームの中身（ストリームにはなれない）だけ。
        Some((
            id,
            match object {
                Object::Stream(_) => Object::Null,
                other => other.clone(),
            },
        ))
    })
}

fn attempt(
    data: &[u8],
    password: &str,
    limits: &Limits,
    force_reconstruct: bool,
) -> Result<Document, OpenError> {
    COUNT.set(Count {
        limits: limits.clone(),
        ..Count::default()
    });
    let options = LoadOptions {
        // shortcut: lopdf が写しを持ち消せない（SPEC:173）。口ができたら借用にする
        password: (!password.is_empty()).then(|| password.to_owned()),
        filter: Some(count),
        max_decompressed_size: Some(limits.max_stream_bytes),
        force_reconstruct,
        ..Default::default()
    };
    let loaded = Document::load_mem_with_options(data, options);
    if let Some(limit) = COUNT.take().over {
        return Err(OpenError::TooLarge(limit));
    }
    loaded.map_err(|e| match e {
        lopdf::Error::InvalidPassword => OpenError::Password,
        lopdf::Error::Decompress(DecompressError::MemoryLimitExceeded { .. }) => {
            OpenError::TooLarge(Limit::Stream)
        }
        _ => OpenError::Invalid,
    })
}

fn has_page_tree(doc: &Document) -> bool {
    doc.catalog()
        .and_then(|c| c.get(b"Pages"))
        .and_then(Object::as_reference)
        .and_then(|root| doc.get_dictionary(root))
        .and_then(|root| root.get_deref(b"Kids", doc))
        .and_then(Object::as_array)
        .is_ok()
}

pub(super) fn load(data: &[u8], password: &str, limits: &Limits) -> Result<Document, OpenError> {
    let doc = attempt(data, password, limits, false)?;
    // lopdf は filter があると、ページの木が読めないときの作り直しをしない（reader.rs の `read`）。
    // 同じ条件でここで作り直す。`/Encrypt` が残るのはパスワード待ちで、壊れではない。
    if doc.xref_recovery != Some(XrefRecovery::Reconstructed)
        && !doc.trailer.has(b"Encrypt")
        && !has_page_tree(&doc)
        && let Ok(rebuilt) = attempt(data, password, limits, true)
        && rebuilt.xref_recovery == Some(XrefRecovery::Reconstructed)
        && has_page_tree(&rebuilt)
    {
        return Ok(rebuilt);
    }
    Ok(doc)
}

/// 下見（`scan::document`）を通さず、読み込み中の数え方だけを確かめる。
#[cfg(test)]
mod load_security {
    use super::*;
    use lopdf::dictionary;

    /// 目録・ページの木・ページ・内容を、オブジェクトストリームに詰めた文書。
    fn packed() -> Vec<u8> {
        let mut doc = Document::with_version("1.7");
        let pages = doc.new_object_id();
        let page = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages });
        doc.objects.insert(
            pages,
            dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }.into(),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        doc.trailer.set("Root", catalog);
        for _ in 0..200 {
            doc.add_object(Object::string_literal("x".repeat(100)));
        }
        let mut data = Vec::new();
        doc.save_modern(&mut data).unwrap();
        data
    }

    #[test]
    fn object_stream_total_has_its_own_limit() {
        let data = packed();
        let loaded = load(&data, "", &Limits::default()).unwrap();
        let total: usize = loaded
            .objects
            .values()
            .filter_map(|o| o.as_stream().ok())
            .filter(|s| s.dict.has_type(b"ObjStm"))
            .map(|s| s.get_plain_content().unwrap().len())
            .sum();
        assert!(total > 20_000, "詰められていない");

        let mut limits = Limits {
            max_objstm_bytes: total,
            max_objects: loaded.objects.len(),
            ..Limits::default()
        };
        assert!(load(&data, "", &limits).is_ok(), "ちょうど");
        limits.max_objstm_bytes -= 1;
        assert_eq!(
            load(&data, "", &limits).map(drop),
            Err(OpenError::TooLarge(Limit::Total))
        );
        limits.max_objstm_bytes += 1;
        limits.max_objects -= 1;
        assert_eq!(
            load(&data, "", &limits).map(drop),
            Err(OpenError::TooLarge(Limit::Objects))
        );
    }
}

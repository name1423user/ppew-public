//! ファイル全体を書き換える操作の元に戻す（AC-023）。見本は自作。

#![allow(dead_code)]
#![allow(clippy::disallowed_methods)]

#[path = "fixtures.rs"]
mod fx;

use lopdf::{Document, Object, dictionary};
use ppew_pdfcore::load::{Limits, open_hayro};
use ppew_pdfcore::pages::PageDoc;
use ppew_pdfcore::save::{SaveRequest, has_signatures, save_document};
use ppew_pdfcore::snapshot::{FileHistory, MAX_STEPS, step_breaks_signature};
use ppew_pdfcore::text_edit::{edit_block, page_text_blocks};
use std::sync::Arc;

type Op = Box<dyn Fn(&mut PageDoc, &PageDoc)>;

fn page_op(data: &[u8], f: impl FnOnce(&mut PageDoc, &PageDoc)) -> Vec<u8> {
    let l = Limits::default();
    let mut d = PageDoc::open(data, &l).unwrap();
    let other = PageDoc::open(&fx::pages(2), &l).unwrap();
    f(&mut d, &other);
    d.into_bytes().unwrap()
}

fn signed(data: &[u8]) -> Vec<u8> {
    let mut d = Document::load_mem(data).unwrap();
    let sig = d.add_object(dictionary! { "Type" => "Sig", "Filter" => "Adobe.PPKLite",
    "ByteRange" => vec![0.into(), 1.into(), 2.into(), 3.into()],
    "Contents" => Object::String(vec![1, 2, 3], lopdf::StringFormat::Hexadecimal) });
    let f = d.add_object(dictionary! { "FT" => "Sig",
    "T" => Object::string_literal("Sig1"), "V" => sig });
    d.catalog_mut().unwrap().set(
        "AcroForm",
        dictionary! { "Fields" => vec![f.into()], "SigFlags" => 3 },
    );
    let mut out = Vec::new();
    d.save_to(&mut out).unwrap();
    out
}

#[test]
fn every_page_operation_and_text_edit_undoes_and_redoes() {
    let l = Limits::default();
    let mut cur = fx::pages(3);
    let mut h = FileHistory::new();
    let mut states = vec![cur.clone()];
    let ops: Vec<Op> = vec![
        Box::new(|d, _| d.rotate(&[0], 90).unwrap()),
        Box::new(|d, _| d.reorder(&[1, 0, 2]).unwrap()),
        Box::new(|d, _| d.insert_blank(1, 595.0, 842.0).unwrap()),
        Box::new(|d, o| d.insert_from(0, o, &[0, 1]).unwrap()),
        Box::new(|d, _| d.delete(&[0]).unwrap()),
    ];
    for f in ops {
        let next = page_op(&cur, f);
        assert!(h.record(Arc::new(cur.clone()), Arc::new(next.clone())));
        cur = next;
        states.push(cur.clone());
    }
    // 文字の編集（書き直し）
    let t = fx::text_en();
    let pdf = open_hayro(t.clone(), "", &l).unwrap();
    let block = page_text_blocks(&pdf, 0, &l).unwrap().remove(0);
    let edited = edit_block(&t, 0, &block, "changed", &l).unwrap();
    let after = save_document(SaveRequest::Text(&edited), &l).unwrap().bytes;
    let mut h2 = FileHistory::new();
    assert!(h2.record(Arc::new(t.clone()), Arc::new(after.clone())));
    assert_eq!(*h2.undo().unwrap(), t);
    assert_eq!(*h2.redo().unwrap(), after);

    for want in states.iter().rev().skip(1) {
        assert_eq!(*h.undo().unwrap(), *want);
    }
    assert!(h.undo().is_none());
    for want in states.iter().skip(1) {
        assert_eq!(*h.redo().unwrap(), *want);
    }
    assert!(h.redo().is_none());
}

#[test]
fn exactly_200_undos_then_one_over_loses_the_oldest() {
    let base = fx::pages(1);
    let mut h = FileHistory::new();
    let mut cur = base.clone();
    for i in 0..=MAX_STEPS {
        let next = page_op(&cur, |d, _| {
            d.rotate(&[0], if i % 2 == 0 { 90 } else { -90 }).unwrap()
        });
        assert!(h.record(Arc::new(cur), Arc::new(next.clone())));
        cur = next;
    }
    let mut n = 0;
    while h.undo().is_some() {
        n += 1;
    }
    assert_eq!(n, MAX_STEPS);
}

#[test]
fn undo_after_signing_warns() {
    let l = Limits::default();
    let plain = fx::text_en();
    let s = signed(&plain);
    assert!(has_signatures(&s, &l).unwrap());
    assert!(step_breaks_signature(&s, None, &l).unwrap());
    assert!(!step_breaks_signature(&plain, None, &l).unwrap());
    let mut h = FileHistory::new();
    h.record(Arc::new(plain.clone()), Arc::new(s));
    assert_eq!(*h.undo().unwrap(), plain);
}

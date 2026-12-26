//! 保存方式の切り替え（PD-M5-1a・1c、AC-019・AC-020）。見本は自作。
//! 実物の見本は `PPEW_FIXTURES`（PDF の置き場）を指定したときだけ読む。ファイル名や中身は出さない。

#![allow(dead_code)]
#![allow(clippy::disallowed_methods)]

#[path = "fixtures.rs"]
mod fx;

mod save_modes {
    use super::fx;
    use lopdf::{Document, Object, dictionary};
    use ppew_pdfcore::load::{Limits, open_hayro, open_lopdf};
    use ppew_pdfcore::model::{Model, Page};
    use ppew_pdfcore::pages::PageDoc;
    use ppew_pdfcore::save::{
        Annotation, SaveMode, SaveRequest, Saved, has_signatures, save_document,
    };
    use ppew_pdfcore::text_edit::{edit_block, page_text_blocks};

    const FONT: &[u8] = include_bytes!("../../../assets/fonts/NotoSansJP-wght.ttf");

    fn note_model() -> Model {
        let mut m = Model::empty();
        m.pages.push(Page::new(0, 0, 595.0, 842.0).unwrap());
        m.add_annotation(Annotation {
            rect: [100.0, 200.0, 120.0, 220.0],
            contents: "memo".into(),
            ..Default::default()
        })
        .unwrap();
        m
    }

    fn append(data: &[u8], model: &Model, values: &[(&str, &str)]) -> Saved {
        let r = SaveRequest::Append {
            data,
            model,
            values,
            font: FONT,
        };
        save_document(r, &Limits::default()).unwrap()
    }

    fn opens(data: &[u8]) {
        let l = Limits::default();
        open_hayro(data.to_vec(), "", &l).expect("hayro");
        open_lopdf(data, "", &l).expect("lopdf");
    }

    /// 署名欄（中身は確認できない値でよい）を足した PDF。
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
    fn saving_without_changes_returns_the_same_bytes() {
        for data in [
            fx::text_en(),
            fx::text_ja(),
            fx::annotations(),
            fx::form_with_sig_field(),
        ] {
            let s = append(&data, &Model::empty(), &[]);
            assert_eq!(s.bytes, data);
            assert_eq!((s.mode, s.signed), (SaveMode::Incremental, false));
            opens(&s.bytes);
        }
    }

    #[test]
    fn annotations_and_form_values_keep_the_original_prefix() {
        let data = fx::form_with_sig_field();
        for (model, values) in [
            (note_model(), &[][..]),
            (Model::empty(), &[("name", "abc")][..]),
            (note_model(), &[("name", "abc")][..]),
        ] {
            let s = append(&data, &model, values);
            assert!(s.bytes.len() > data.len());
            assert_eq!(&s.bytes[..data.len()], &data[..]);
            assert_eq!((s.mode, s.signed), (SaveMode::Incremental, false));
            opens(&s.bytes);
        }
    }

    #[test]
    fn appending_to_a_signed_file_reports_the_signature_and_keeps_its_bytes() {
        let data = signed(&fx::text_en());
        assert!(has_signatures(&data, &Limits::default()).unwrap());
        let s = append(&data, &note_model(), &[]);
        assert!(s.signed);
        assert_eq!(&s.bytes[..data.len()], &data[..]);
    }

    #[test]
    fn page_operations_rewrite_and_report_the_signature() {
        let l = Limits::default();
        for (data, want) in [(fx::pages(3), false), (signed(&fx::pages(3)), true)] {
            let mut doc = PageDoc::open(&data, &l).unwrap();
            doc.delete(&[0]).unwrap();
            let s = save_document(SaveRequest::Pages(Box::new(doc)), &l).unwrap();
            assert_eq!((s.mode, s.signed), (SaveMode::Rewrite, want));
            assert_ne!(s.bytes.get(..data.len()), Some(&data[..]));
            assert_eq!(PageDoc::open(&s.bytes, &l).unwrap().page_count(), 2);
            opens(&s.bytes);
        }
    }

    #[test]
    fn text_edit_is_rewritten_into_a_single_revision() {
        let l = Limits::default();
        for (data, want) in [(fx::text_en(), false), (signed(&fx::text_en()), true)] {
            let pdf = open_hayro(data.clone(), "", &l).unwrap();
            let block = page_text_blocks(&pdf, 0, &l).unwrap().remove(0);
            let edited = edit_block(&data, 0, &block, "changed", &l).unwrap();
            let s = save_document(SaveRequest::Text(&edited), &l).unwrap();
            assert_eq!((s.mode, s.signed), (SaveMode::Rewrite, want));
            assert_ne!(s.bytes.get(..data.len()), Some(&data[..]));
            let eofs = s.bytes.windows(5).filter(|w| w == b"%%EOF").count();
            assert_eq!(eofs, 1);
            opens(&s.bytes);
        }
    }

    #[test]
    fn broken_input_is_an_error() {
        let l = Limits::default();
        assert!(has_signatures(b"garbage", &l).is_err());
        assert!(matches!(
            save_document(SaveRequest::Text(b"garbage"), &l),
            Err(ppew_pdfcore::save::SaveError::Open(_))
        ));
    }

    /// AC-019 を実物の見本で（`PPEW_FIXTURES` があるときだけ。PDF の置き場かその親）。暗号化した物は対象外。
    #[test]
    fn real_fixtures_keep_their_bytes() {
        let Ok(dir) = std::env::var("PPEW_FIXTURES") else {
            return;
        };
        let l = Limits::default();
        let mut dir = std::path::PathBuf::from(dir);
        if dir.join("pdf").is_dir() {
            dir.push("pdf");
        }
        let (mut n, mut skipped) = (0, 0);
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "pdf") {
                continue;
            }
            let data = std::fs::read(path).unwrap();
            let Ok(doc) = PageDoc::open(&data, &l) else {
                skipped += 1;
                continue;
            };
            n += 1;
            assert!(doc.page_count() > 0);
            let same = append(&data, &Model::empty(), &[]);
            assert!(same.bytes == data, "{n} 番目: 変更なし");
            let noted = append(&data, &note_model(), &[]);
            assert!(noted.bytes.starts_with(&data), "{n} 番目: 追記");
            opens(&noted.bytes);
        }
        println!("見本 {n} 件（対象外 {skipped} 件）");
        assert!(n > 0, "見本が無い");
    }
}

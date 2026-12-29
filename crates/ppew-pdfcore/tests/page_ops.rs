//! ページ操作（PD-M4-3a、AC-014）。複数ページの PDF をテストの中で組み、操作後に lopdf で読み直す。
#![allow(clippy::disallowed_methods)]

mod page_ops {
    use lopdf::{Document, Object, ObjectId, Stream, dictionary};
    use ppew_pdfcore::load::{Limit, Limits, OpenError, open_hayro, open_lopdf};
    use ppew_pdfcore::outline::{OutlineOptions, outline};
    use ppew_pdfcore::pages::{PageDoc, PageError};

    fn s(t: &str) -> Object {
        Object::string_literal(t)
    }

    /// 4 ページ。木は 根(MediaBox・Rotate 90 を継承) → [中間(P1,P2), P3(Rotate 0), P4]。
    /// 内容は "(<prefix>n)"。リンク: P1→P4(/Dest)、P2→P3(名前 n3 の /A GoTo)、P4→P1、P1→URI。
    /// しおり: One→P1、Three→名前 n3、Four→P4 の子 Child→P2。
    fn build(prefix: &str, media: [i64; 2], n: usize, tree_depth: bool) -> Vec<u8> {
        let mut d = Document::with_version("1.7");
        let root = d.new_object_id();
        let mid = d.new_object_id();
        let font = d.add_object(
            dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
        );
        let ids: Vec<ObjectId> = (0..n).map(|_| d.new_object_id()).collect();
        for (i, &id) in ids.iter().enumerate() {
            let c = d.add_object(Stream::new(
                dictionary! {},
                format!("BT /F1 14 Tf 20 100 Td ({prefix}{}) Tj ET", i + 1).into_bytes(),
            ));
            let mut page = dictionary! { "Type" => "Page", "Contents" => c };
            let parent = if tree_depth && i < 2 { mid } else { root };
            page.set("Parent", parent);
            if i == 2 {
                page.set("Rotate", 0);
            }
            let mut annots = Vec::new();
            let mut link = |dict: lopdf::Dictionary| annots.push(Object::from(d.add_object(dict)));
            if i == 0 && n >= 4 {
                link(dictionary! { "Type" => "Annot", "Subtype" => "Link",
                "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
                "Dest" => vec![ids[3].into(), "Fit".into()] });
                link(dictionary! { "Type" => "Annot", "Subtype" => "Link",
                "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
                "A" => dictionary! { "S" => "URI", "URI" => s("https://example.com/") } });
            }
            if i == 1 && n >= 4 {
                link(dictionary! { "Type" => "Annot", "Subtype" => "Link",
                "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
                "A" => dictionary! { "S" => "GoTo", "D" => s("n3") } });
            }
            if i == 3 {
                link(dictionary! { "Type" => "Annot", "Subtype" => "Link",
                "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
                "Dest" => vec![ids[0].into(), "Fit".into()] });
            }
            if !annots.is_empty() {
                page.set("Annots", annots);
            }
            d.objects.insert(id, page.into());
        }
        if tree_depth {
            d.objects.insert(
                mid,
                dictionary! { "Type" => "Pages", "Parent" => root,
                "Kids" => vec![ids[0].into(), ids[1].into()], "Count" => 2 }
                .into(),
            );
        }
        let kids: Vec<Object> = if tree_depth {
            std::iter::once(mid.into())
                .chain(ids[2..].iter().map(|&i| i.into()))
                .collect()
        } else {
            ids.iter().map(|&i| i.into()).collect()
        };
        d.objects.insert(
            root,
            dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => n as i64,
            "MediaBox" => vec![0.into(), 0.into(), media[0].into(), media[1].into()],
            "Rotate" => 90,
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } } }
            .into(),
        );
        let mut cat = dictionary! { "Type" => "Catalog", "Pages" => root };
        if n >= 4 {
            cat.set(
                "Dests",
                dictionary! { "n3" => vec![ids[2].into(), "Fit".into()] },
            );
            let o1 = d.new_object_id();
            let o3 = d.new_object_id();
            let o4 = d.new_object_id();
            let o5 = d.new_object_id();
            let out = d.new_object_id();
            let item = |title: &str, parent: ObjectId| {
                dictionary! { "Title" => s(title), "Parent" => parent }
            };
            let mut i1 = item("One", out);
            i1.set("Dest", vec![ids[0].into(), "Fit".into()]);
            i1.set("Next", o3);
            let mut i3 = item("Three", out);
            i3.set("Dest", s("n3"));
            i3.set("Prev", o1);
            i3.set("Next", o4);
            let mut i4 = item("Four", out);
            i4.set("Dest", vec![ids[3].into(), "Fit".into()]);
            i4.set("Prev", o3);
            i4.set("First", o5);
            i4.set("Last", o5);
            let mut i5 = item("Child", o4);
            i5.set("Dest", vec![ids[1].into(), "Fit".into()]);
            d.objects.insert(o1, i1.into());
            d.objects.insert(o3, i3.into());
            d.objects.insert(o4, i4.into());
            d.objects.insert(o5, i5.into());
            d.objects.insert(
                out,
                dictionary! { "Type" => "Outlines", "First" => o1, "Last" => o4, "Count" => 4 }
                    .into(),
            );
            cat.set("Outlines", out);
        }
        let c = d.add_object(cat);
        d.trailer.set("Root", c);
        let mut v = Vec::new();
        d.save_to(&mut v).unwrap();
        v
    }

    fn four() -> Vec<u8> {
        build("P", [300, 400], 4, true)
    }

    fn open(data: &[u8]) -> PageDoc {
        PageDoc::open(data, &Limits::default()).unwrap()
    }

    fn read(data: &[u8]) -> Document {
        open_lopdf(data, "", &Limits::default()).unwrap()
    }

    /// 各ページの内容の記号（"P3" など）。
    fn marks(data: &[u8]) -> Vec<String> {
        let d = read(data);
        d.get_pages()
            .values()
            .map(|&id| {
                let c = String::from_utf8_lossy(&d.get_page_content(id)).to_string();
                let a = c.find('(').unwrap() + 1;
                c[a..c.find(')').unwrap()].to_string()
            })
            .collect()
    }

    fn rotates(data: &[u8]) -> Vec<Option<i64>> {
        let d = read(data);
        d.get_pages()
            .values()
            .map(|&id| {
                d.get_dictionary(id)
                    .unwrap()
                    .get(b"Rotate")
                    .ok()?
                    .as_i64()
                    .ok()
            })
            .collect()
    }

    fn marks_with_bookmarks(data: &[u8]) -> Vec<(String, Option<usize>)> {
        let d = read(data);
        outline(&d, &OutlineOptions::default())
            .unwrap()
            .into_iter()
            .map(|i| (i.title, i.page))
            .collect()
    }

    /// 各ページのリンクの行き先（ページ番号。URI など行き先の無いものは None）。
    fn links(data: &[u8]) -> Vec<Vec<Option<usize>>> {
        let d = read(data);
        let pages = d.get_pages();
        let index = |id: ObjectId| pages.iter().position(|(_, &p)| p == id);
        let dest = |o: &Object| -> Option<usize> {
            let (_, o) = d.dereference(o).ok()?;
            let arr = match o {
                Object::String(n, _) | Object::Name(n) => d
                    .catalog()
                    .ok()?
                    .get(b"Dests")
                    .ok()
                    .and_then(|x| d.dereference(x).ok())?
                    .1
                    .as_dict()
                    .ok()?
                    .get(n)
                    .ok()?
                    .as_array()
                    .ok()?,
                o => o.as_array().ok()?,
            };
            index(arr.first()?.as_reference().ok()?)
        };
        pages
            .values()
            .map(|&id| {
                let annots = d.get_page_annotations(id).unwrap_or_default();
                annots
                    .iter()
                    .map(|a| {
                        a.get(b"Dest").ok().and_then(&dest).or_else(|| {
                            a.get(b"A")
                                .ok()?
                                .as_dict()
                                .ok()?
                                .get(b"D")
                                .ok()
                                .and_then(&dest)
                        })
                    })
                    .collect()
            })
            .collect()
    }

    fn hayro_pages(data: &[u8]) -> usize {
        open_hayro(data.to_vec(), "", &Limits::default())
            .unwrap()
            .pages()
            .len()
    }

    #[test]
    fn pages_open_flattens_and_keeps_inherited_attributes() {
        let out = open(&four()).into_bytes().unwrap();
        assert_eq!(marks(&out), ["P1", "P2", "P3", "P4"]);
        assert_eq!(rotates(&out), [Some(90), Some(90), Some(0), Some(90)]);
        let d = read(&out);
        for &id in d.get_pages().values() {
            let p = d.get_dictionary(id).unwrap();
            assert_eq!(p.get(b"MediaBox").unwrap().as_array().unwrap().len(), 4);
            assert!(p.get(b"Resources").is_ok());
        }
        assert_eq!(hayro_pages(&out), 4);
    }

    #[test]
    fn pages_reorder_moves_bookmarks_and_links() {
        let mut p = open(&four());
        p.reorder(&[3, 1, 0, 2]).unwrap();
        let out = p.into_bytes().unwrap();
        assert_eq!(marks(&out), ["P4", "P2", "P1", "P3"]);
        assert_eq!(
            marks_with_bookmarks(&out),
            [
                ("One".to_string(), Some(2)),
                ("Three".to_string(), Some(3)),
                ("Four".to_string(), Some(0)),
                ("Child".to_string(), Some(1)),
            ]
        );
        // P1(いま 2 番目)→P4(いま 0 番目)と URI、P2(1)→P3(3)、P4(0)→P1(2)。
        assert_eq!(
            links(&out),
            [vec![Some(2)], vec![Some(3)], vec![Some(0), None], vec![]]
        );
        assert_eq!(hayro_pages(&out), 4);
    }

    #[test]
    fn pages_reorder_rejects_non_permutations() {
        let mut p = open(&four());
        assert_eq!(p.reorder(&[0, 1, 2]), Err(PageError::OutOfRange));
        assert_eq!(p.reorder(&[0, 1, 2, 4]), Err(PageError::OutOfRange));
        assert_eq!(p.reorder(&[0, 1, 1, 2]), Err(PageError::Duplicate));
        assert_eq!(p.page_count(), 4);
    }

    #[test]
    fn pages_rotate_is_modulo_360_in_90_steps() {
        let mut p = open(&four());
        p.rotate(&[0, 2], 90).unwrap(); // 90→180、0→90
        p.rotate(&[3], -90).unwrap(); // 90→0
        p.rotate(&[1], 270).unwrap(); // 90→0（360）
        assert_eq!(p.rotate(&[0], 45), Err(PageError::BadArgument));
        assert_eq!(p.rotate(&[4], 90), Err(PageError::OutOfRange));
        assert_eq!(p.rotate(&[1, 1], 90), Err(PageError::Duplicate));
        let out = p.into_bytes().unwrap();
        assert_eq!(rotates(&out), [Some(180), Some(0), Some(90), Some(0)]);
        assert_eq!(hayro_pages(&out), 4);
    }

    #[test]
    fn pages_delete_drops_dead_links_and_bookmark_targets() {
        let mut p = open(&four());
        p.delete(&[2]).unwrap();
        let out = p.into_bytes().unwrap();
        assert_eq!(marks(&out), ["P1", "P2", "P4"]);
        assert!(!String::from_utf8_lossy(&out).contains("(P3)"));
        assert_eq!(
            marks_with_bookmarks(&out),
            [
                ("One".to_string(), Some(0)),
                ("Four".to_string(), Some(2)),
                ("Child".to_string(), Some(1)),
            ]
        );
        // P2 の P3 へのリンクは消え、P1 の P4・URI と P4 の P1 は残る。
        assert_eq!(links(&out), [vec![Some(2), None], vec![], vec![Some(0)]]);
        assert_eq!(hayro_pages(&out), 3);
    }

    #[test]
    fn pages_delete_all_or_bad_index_fails() {
        let mut p = open(&four());
        assert_eq!(p.delete(&[0, 1, 2, 3]), Err(PageError::NoPages));
        assert_eq!(p.delete(&[4]), Err(PageError::OutOfRange));
        assert_eq!(p.delete(&[1, 1]), Err(PageError::Duplicate));
        assert_eq!(p.page_count(), 4);
    }

    #[test]
    fn pages_insert_blank_with_size() {
        let mut p = open(&four());
        p.insert_blank(1, 100.0, 200.0).unwrap();
        p.insert_blank(5, 50.0, 60.0).unwrap(); // 末尾（ページ数ちょうど）
        assert_eq!(p.insert_blank(7, 10.0, 10.0), Err(PageError::OutOfRange));
        for (w, h) in [
            (0.0, 10.0),
            (10.0, -1.0),
            (f32::NAN, 10.0),
            (10.0, 20_000.0),
        ] {
            assert_eq!(p.insert_blank(0, w, h), Err(PageError::BadArgument));
        }
        let out = p.into_bytes().unwrap();
        let d = read(&out);
        let ids: Vec<ObjectId> = d.get_pages().values().copied().collect();
        assert_eq!(ids.len(), 6);
        let mb = |i: usize| {
            d.get_dictionary(ids[i])
                .unwrap()
                .get(b"MediaBox")
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .map(|o| o.as_float().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(mb(1), [0.0, 0.0, 100.0, 200.0]);
        assert_eq!(mb(5), [0.0, 0.0, 50.0, 60.0]);
        assert_eq!(hayro_pages(&out), 6);
        // 空白ページを挟んでもリンクは正しいページを指す（P1→P4 は 0→4）。
        assert_eq!(links(&out)[0][0], Some(4));
    }

    #[test]
    fn pages_insert_from_other_expands_inherited_attributes() {
        let other = open(&build("Q", [200, 150], 4, true));
        let mut p = open(&four());
        p.insert_from(1, &other, &[3, 1]).unwrap();
        let out = p.into_bytes().unwrap();
        assert_eq!(marks(&out), ["P1", "Q4", "Q2", "P2", "P3", "P4"]);
        let d = read(&out);
        let ids: Vec<ObjectId> = d.get_pages().values().copied().collect();
        let page = |i: usize| d.get_dictionary(ids[i]).unwrap();
        // 取り込んだページは元の木の MediaBox・Rotate・Resources をページ自身に持つ。
        assert_eq!(
            page(1).get(b"MediaBox").unwrap().as_array().unwrap()[2]
                .as_i64()
                .unwrap(),
            200
        );
        assert_eq!(page(2).get(b"Rotate").unwrap().as_i64().unwrap(), 90);
        assert!(page(1).get(b"Resources").is_ok());
        assert_eq!(
            page(0).get(b"MediaBox").unwrap().as_array().unwrap()[2]
                .as_i64()
                .unwrap(),
            300
        );
        // Q4 の Q1 へのリンクは取り込まなかったページなので消え、P1 の P4(5 番目)は残る。
        let l = links(&out);
        assert_eq!(l[0][0], Some(5));
        assert!(l[1].is_empty());
        assert!(!String::from_utf8_lossy(&out).contains("(Q1)"));
        assert_eq!(hayro_pages(&out), 6);
        // 範囲外・重複・位置。
        assert_eq!(
            p_err(|p| p.insert_from(0, &other, &[4])),
            PageError::OutOfRange
        );
        assert_eq!(
            p_err(|p| p.insert_from(0, &other, &[1, 1])),
            PageError::Duplicate
        );
        assert_eq!(
            p_err(|p| p.insert_from(5, &other, &[0])),
            PageError::OutOfRange
        );
    }

    fn p_err(f: impl FnOnce(&mut PageDoc) -> Result<(), PageError>) -> PageError {
        f(&mut open(&four())).unwrap_err()
    }

    /// `/Size` は実際の最大の番号+1（大きいままだと他の閲覧ソフトが直そうとする）。
    #[test]
    fn pages_rewrite_declares_the_real_object_count() {
        // どこからも指されない物を最後の番号に足す（書き直しで捨てられる）。
        let mut src = lopdf::Document::load_mem(&four()).unwrap();
        src.add_object(lopdf::Object::Integer(1));
        let mut data = Vec::new();
        src.save_to(&mut data).unwrap();
        let p = open(&data);
        let out = p.into_bytes().unwrap();
        // 相互参照ストリーム自身（番号が1つ多い）は数えない。
        let doc = lopdf::Document::load_mem(&out).unwrap();
        let top = doc
            .objects
            .iter()
            .filter(|(_, o)| !matches!(o.type_name(), Ok(b"XRef")))
            .map(|(id, _)| id.0)
            .max()
            .unwrap();
        let text = String::from_utf8_lossy(&out);
        let after = text.rsplit_once("/Size ").unwrap().1;
        let size: String = after.chars().take_while(char::is_ascii_digit).collect();
        assert!(size.parse::<u32>().unwrap() <= top + 2, "{size} {top}");
    }

    #[test]
    fn pages_extract_makes_new_document_without_other_pages() {
        let p = open(&four());
        let e = p.extract(&[3, 0]).unwrap();
        assert_eq!(p.page_count(), 4);
        let out = e.into_bytes().unwrap();
        assert_eq!(marks(&out), ["P4", "P1"]);
        let text = String::from_utf8_lossy(&out).to_string();
        assert!(!text.contains("(P2)") && !text.contains("(P3)"));
        assert_eq!(
            marks_with_bookmarks(&out),
            [("One".to_string(), Some(1)), ("Four".to_string(), Some(0)),]
        );
        // P4→P1 と P1→P4。
        assert_eq!(links(&out), [vec![Some(1)], vec![Some(0), None]]);
        assert_eq!(hayro_pages(&out), 2);
        assert!(matches!(p.extract(&[]), Err(PageError::NoPages)));
        assert!(matches!(p.extract(&[9]), Err(PageError::OutOfRange)));
        assert!(matches!(p.extract(&[1, 1]), Err(PageError::Duplicate)));
    }

    #[test]
    fn pages_limits_are_exact() {
        let five = build("P", [300, 400], 5, false);
        let l4 = Limits {
            max_pages: 4,
            ..Limits::default()
        };
        assert_eq!(
            PageDoc::open(&five, &l4).err(),
            Some(PageError::Open(OpenError::TooLarge(Limit::Pages)))
        );
        let mut p = PageDoc::open(&four(), &l4).unwrap(); // ちょうど
        assert_eq!(
            p.insert_blank(0, 10.0, 10.0),
            Err(PageError::Open(OpenError::TooLarge(Limit::Pages)))
        );
        let l5 = Limits {
            max_pages: 5,
            ..Limits::default()
        };
        let mut p = PageDoc::open(&four(), &l5).unwrap();
        p.insert_blank(0, 10.0, 10.0).unwrap(); // 5 ページちょうど
        assert_eq!(
            p.insert_blank(0, 10.0, 10.0),
            Err(PageError::Open(OpenError::TooLarge(Limit::Pages)))
        );
        let other = PageDoc::open(&four(), &l5).unwrap();
        let mut p = PageDoc::open(&four(), &l5).unwrap();
        p.insert_from(0, &other, &[0]).unwrap();
        assert!(p.insert_from(0, &other, &[0, 1]).is_err());
    }

    fn broken(edit: impl FnOnce(&mut Document, ObjectId)) -> Vec<u8> {
        let mut d = read(&build("P", [300, 400], 4, false));
        let root = d
            .catalog()
            .unwrap()
            .get(b"Pages")
            .unwrap()
            .as_reference()
            .unwrap();
        edit(&mut d, root);
        let mut v = Vec::new();
        d.save_to(&mut v).unwrap();
        v
    }

    #[test]
    fn pages_broken_page_trees_are_errors() {
        // 木の中の Pages が根を子に持つ（循環）。
        let cyc = broken(|d, root| {
            let mid = d.add_object(
                dictionary! { "Type" => "Pages", "Parent" => root, "Kids" => vec![root.into()], "Count" => 1 },
            );
            if let Ok(r) = d.get_dictionary_mut(root) {
                let mut k = r.get(b"Kids").unwrap().as_array().unwrap().clone();
                k.push(mid.into());
                r.set("Kids", k);
            }
        });
        // /Kids の無い Pages。
        let nokids = broken(|d, root| {
            let mid =
                d.add_object(dictionary! { "Type" => "Pages", "Parent" => root, "Count" => 0 });
            if let Ok(r) = d.get_dictionary_mut(root) {
                let mut k = r.get(b"Kids").unwrap().as_array().unwrap().clone();
                k.push(mid.into());
                r.set("Kids", k);
            }
        });
        // 無いオブジェクトを指す /Kids。
        let missing = broken(|d, root| {
            if let Ok(r) = d.get_dictionary_mut(root) {
                let mut k = r.get(b"Kids").unwrap().as_array().unwrap().clone();
                k.push(Object::Reference((9999, 0)));
                r.set("Kids", k);
            }
        });
        for data in [cyc, nokids, missing] {
            assert!(PageDoc::open(&data, &Limits::default()).is_err());
        }
        assert!(PageDoc::open(b"not a pdf", &Limits::default()).is_err());
    }

    /// 署名欄（中身は確認できない値でよい）を足した PDF。
    fn with_signature(data: &[u8]) -> Vec<u8> {
        let mut d = read(data);
        let sig = d.add_object(dictionary! { "Type" => "Sig", "Filter" => "Adobe.PPKLite",
        "ByteRange" => vec![0.into(), 1.into(), 2.into(), 3.into()],
        "Contents" => Object::String(vec![1, 2, 3], lopdf::StringFormat::Hexadecimal) });
        let f = d.add_object(dictionary! { "FT" => "Sig", "T" => s("Sig1"), "V" => sig });
        if let Ok(c) = d.catalog_mut() {
            c.set(
                "AcroForm",
                dictionary! { "Fields" => vec![f.into()], "SigFlags" => 3 },
            );
        }
        let mut v = Vec::new();
        d.save_to(&mut v).unwrap();
        v
    }

    #[test]
    fn pages_signed_documents_warn_before_rewrite() {
        assert!(!open(&four()).invalidates_signatures());
        let signed = with_signature(&four());
        let mut p = open(&signed);
        assert!(p.invalidates_signatures());
        p.rotate(&[0], 90).unwrap();
        assert!(p.invalidates_signatures());
        assert_eq!(marks(&p.into_bytes().unwrap()).len(), 4);
    }

    #[test]
    fn pages_insert_from_signed_document_warns() {
        let other = open(&with_signature(&four()));
        let mut p = open(&four());
        p.insert_from(0, &other, &[0]).unwrap();
        assert!(p.invalidates_signatures());
    }

    #[test]
    fn pages_encrypted_documents_are_refused() {
        use lopdf::encryption::crypt_filters::{Aes128CryptFilter, CryptFilter};
        use lopdf::{EncryptionState, EncryptionVersion, Permissions};
        use std::collections::BTreeMap;
        use std::sync::Arc;
        let mut d = read(&four());
        let f: Arc<dyn CryptFilter> = Arc::new(Aes128CryptFilter);
        let id = Object::string_literal("0123456789abcdef");
        d.trailer.set("ID", vec![id.clone(), id]);
        let v = EncryptionVersion::V4 {
            document: &d,
            encrypt_metadata: true,
            crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), f)]),
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: "owner",
            user_password: "user",
            permissions: Permissions::all(),
        };
        let state = EncryptionState::try_from(v).unwrap();
        d.encrypt(&state).unwrap();
        let mut data = Vec::new();
        d.save_to(&mut data).unwrap();
        assert_eq!(
            PageDoc::open(&data, &Limits::default()).err(),
            Some(PageError::Open(OpenError::Password))
        );
    }

    #[test]
    fn pages_text_order_matches_pdftotext() {
        let Ok(probe) = std::process::Command::new("pdftotext").arg("-v").output() else {
            return; // CI には無い
        };
        let _ = probe;
        let mut p = open(&four());
        p.reorder(&[2, 0, 3, 1]).unwrap();
        p.delete(&[3]).unwrap();
        let out = p.into_bytes().unwrap();
        let dir = std::env::temp_dir().join(format!("ppew-pages-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("out.pdf");
        std::fs::write(&file, &out).unwrap();
        let text = std::process::Command::new("pdftotext")
            .arg(&file)
            .arg("-")
            .output()
            .unwrap();
        std::fs::remove_dir_all(dir).ok();
        assert!(text.status.success());
        let t = String::from_utf8_lossy(&text.stdout);
        let pos: Vec<usize> = ["P3", "P1", "P4"]
            .iter()
            .map(|m| t.find(m).unwrap())
            .collect();
        assert!(pos[0] < pos[1] && pos[1] < pos[2], "{t}");
        assert!(!t.contains("P2"));
    }

    // ---- PD-M4-3e: mutants の漏れ塞ぎ ----

    fn id_of(d: &Document, page: usize) -> ObjectId {
        *d.get_pages().values().nth(page).unwrap()
    }

    fn edited(edit: impl FnOnce(&mut Document)) -> Vec<u8> {
        let mut d = read(&four());
        edit(&mut d);
        let mut v = Vec::new();
        d.save_to(&mut v).unwrap();
        v
    }

    fn has_catalog_key(data: &[u8], key: &[u8]) -> bool {
        read(data).catalog().unwrap().has(key)
    }

    #[test]
    fn pages_error_messages_and_input_bytes() {
        assert_eq!(PageError::NoPages.to_string(), "ページが1枚も残りません");
        assert_eq!(
            PageError::Open(OpenError::Password).to_string(),
            OpenError::Password.to_string()
        );
        let data = four();
        assert_eq!(open(&data).input_bytes(), data.len());
    }

    #[test]
    fn pages_rotate_adds_to_a_real_rotate() {
        let data = edited(|d| {
            let id = id_of(d, 0);
            let page = d.get_dictionary_mut(id).unwrap();
            page.set("Rotate", Object::Real(90.5));
        });
        let d = read(&data);
        let rotate = d.get_dictionary(id_of(&d, 0)).unwrap().get(b"Rotate");
        assert!(matches!(rotate, Ok(Object::Real(_))));
        let mut p = open(&data);
        p.rotate(&[0], 90).unwrap();
        assert_eq!(rotates(&p.into_bytes().unwrap())[0], Some(180));
    }

    #[test]
    fn pages_insert_from_keeps_the_other_documents_deleted_pages_dead() {
        let mut other = open(&build("Q", [200, 150], 4, true));
        other.delete(&[3]).unwrap();
        let mut p = open(&four());
        p.insert_from(0, &other, &[0]).unwrap();
        let out = p.into_bytes().unwrap();
        assert!(!String::from_utf8_lossy(&out).contains("(Q4)"));
        // 残るのは URI のリンクだけ。
        assert_eq!(links(&out)[0], [None]);
    }

    #[test]
    fn pages_labels_and_structure_are_dropped_only_when_needed() {
        let data = edited(|d| {
            let c = d.catalog_mut().unwrap();
            c.set("PageLabels", dictionary! { "Nums" => Vec::<Object>::new() });
            c.set("StructTreeRoot", dictionary! { "Type" => "StructTreeRoot" });
        });
        let out = |f: &dyn Fn(&mut PageDoc)| {
            let mut p = open(&data);
            f(&mut p);
            let v = p.into_bytes().unwrap();
            (
                has_catalog_key(&v, b"PageLabels"),
                has_catalog_key(&v, b"StructTreeRoot"),
            )
        };
        assert_eq!(out(&|p| p.rotate(&[0], 90).unwrap()), (true, true));
        assert_eq!(out(&|p| p.reorder(&[1, 0, 2, 3]).unwrap()), (false, true));
        assert_eq!(out(&|p| p.delete(&[3]).unwrap()), (false, false));
    }

    #[test]
    fn pages_labels_keep_their_style_after_delete_and_insert() {
        // 0-1 ページは i, ii、2-3 ページは 1, 2
        let data = edited(|d| {
            let nums: Vec<Object> = vec![
                0.into(),
                dictionary! { "S" => "r" }.into(),
                2.into(),
                dictionary! { "S" => "D" }.into(),
            ];
            d.catalog_mut()
                .unwrap()
                .set("PageLabels", dictionary! { "Nums" => nums });
        });
        let labels = |v: &[u8]| {
            let d = read(v);
            let tree = d.catalog().unwrap().get(b"PageLabels").unwrap();
            let nums = d.dereference(tree).unwrap().1.as_dict().unwrap();
            nums.get(b"Nums")
                .unwrap()
                .as_array()
                .unwrap()
                .chunks(2)
                .map(|kv| {
                    let r = kv[1].as_dict().unwrap();
                    (
                        kv[0].as_i64().unwrap(),
                        String::from_utf8_lossy(r.get(b"S").unwrap().as_name().unwrap())
                            .into_owned(),
                        r.get(b"St").and_then(Object::as_i64).unwrap_or(1),
                    )
                })
                .collect::<Vec<_>>()
        };
        let range = |at, s: &str, st| (at, s.to_string(), st);
        let mut p = open(&data);
        p.delete(&[0]).unwrap();
        p.insert_blank(3, 100.0, 100.0).unwrap();
        assert_eq!(
            labels(&p.into_bytes().unwrap()),
            [range(0, "r", 1), range(1, "D", 1)]
        );
        let mut p = open(&data);
        p.insert_blank(0, 100.0, 100.0).unwrap();
        p.reorder(&[0, 3, 1, 2, 4]).unwrap();
        assert_eq!(
            labels(&p.into_bytes().unwrap()),
            [
                range(0, "r", 1),
                range(1, "D", 1),
                range(2, "r", 2),
                range(3, "D", 2)
            ]
        );
    }

    #[test]
    fn pages_delete_removes_dead_bookmarks_and_relinks_the_tree() {
        let mut p = open(&four());
        p.delete(&[2]).unwrap();
        let d = read(&p.into_bytes().unwrap());
        assert!(
            d.objects
                .values()
                .filter_map(|o| o.as_dict().ok())
                .all(|x| x.get(b"Title").and_then(Object::as_str).ok() != Some(b"Three"))
        );
        let root = d.catalog().unwrap().get(b"Outlines").unwrap();
        let root = d.dereference(root).unwrap().1.as_dict().unwrap();
        assert_eq!(root.get(b"Count").unwrap().as_i64().unwrap(), 3);
    }

    #[test]
    fn pages_delete_and_extract_keep_a_dead_parent_bookmark_on_its_live_child() {
        // Four→P4 の子 Child→P2。P4 が消えても、生きている子があれば親は子の行き先で残る。
        let want = [
            ("One".to_string(), Some(0)),
            ("Four".to_string(), Some(1)),
            ("Child".to_string(), Some(1)),
        ];
        let p = open(&four());
        let out = p.extract(&[0, 1]).unwrap().into_bytes().unwrap();
        assert_eq!(marks_with_bookmarks(&out), want);
    }

    #[test]
    fn pages_extract_keeps_only_bookmarks_to_extracted_pages() {
        let p = open(&four());
        // P3 だけ: Three は残り、他は消える。
        let out = p.extract(&[2]).unwrap().into_bytes().unwrap();
        assert_eq!(marks_with_bookmarks(&out), [("Three".to_string(), Some(0))]);
    }

    #[test]
    fn pages_delete_keeps_goto_links_to_surviving_pages() {
        let mut p = open(&four());
        p.delete(&[3]).unwrap();
        assert_eq!(links(&p.into_bytes().unwrap())[1], [Some(2)]);
    }

    #[test]
    fn pages_delete_follows_a_names_tree_with_indirect_kids() {
        let data = edited(|d| {
            let target = id_of(d, 2);
            let leaf = d.add_object(dictionary! {
            "Names" => vec![s("n3"), Object::Array(vec![target.into(), "Fit".into()])] });
            let tree = d.add_object(dictionary! { "Kids" => vec![leaf.into()] });
            let c = d.catalog_mut().unwrap();
            c.remove(b"Dests");
            c.set("Names", dictionary! { "Dests" => tree });
        });
        let mut p = open(&data);
        p.delete(&[2]).unwrap();
        let d = read(&p.into_bytes().unwrap());
        // P2 の名前 n3 へのリンクは消える。
        assert!(d.get_page_annotations(id_of(&d, 1)).unwrap().is_empty());
    }

    #[test]
    fn pages_nesting_limit_is_exact() {
        // 根の下に Pages を 10 段重ね、末端のページは深さ 11。
        let mut d = read(&build("P", [300, 400], 1, false));
        let root = d
            .catalog()
            .unwrap()
            .get(b"Pages")
            .unwrap()
            .as_reference()
            .unwrap();
        let page = id_of(&d, 0);
        let mut child = page;
        for _ in 0..10 {
            child = d.add_object(
                dictionary! { "Type" => "Pages", "Kids" => vec![child.into()], "Count" => 1 },
            );
        }
        let r = d.get_dictionary_mut(root).unwrap();
        r.set("Kids", vec![Object::from(child)]);
        let mut data = Vec::new();
        d.save_to(&mut data).unwrap();
        let open_at = |max_nesting_depth| {
            let l = Limits {
                max_nesting_depth,
                ..Limits::default()
            };
            PageDoc::open(&data, &l).map(|p| p.page_count())
        };
        assert_eq!(open_at(11), Ok(1));
        assert_eq!(
            open_at(10),
            Err(PageError::Open(OpenError::TooLarge(Limit::Nesting)))
        );
    }

    #[test]
    fn pages_references_in_stream_dictionaries_are_moved_and_nulled() {
        // P1 の内容ストリームの辞書が、印の物と P3 を指す。
        let data = edited(|d| {
            let mark = d.add_object(dictionary! { "Mark" => 7 });
            let p3 = id_of(d, 2);
            let c = d.get_page_contents(id_of(d, 0))[0];
            let st = d.get_object_mut(c).unwrap().as_stream_mut().unwrap();
            st.dict.set("Ref", mark);
            st.dict.set("Page", p3);
        });
        let stream_dict = |out: &[u8], page: usize| {
            let d = read(out);
            let c = d.get_page_contents(id_of(&d, page))[0];
            let st = d.get_object(c).unwrap().as_stream().unwrap();
            let mark = st.dict.get(b"Ref").and_then(Object::as_reference).unwrap();
            let mark = d.get_dictionary(mark).unwrap().get(b"Mark").unwrap();
            assert_eq!(mark.as_i64().unwrap(), 7);
            st.dict.clone()
        };
        let mut p = open(&four());
        p.insert_from(0, &open(&data), &[0]).unwrap();
        stream_dict(&p.into_bytes().unwrap(), 0);
        let mut p = open(&data);
        p.delete(&[2]).unwrap();
        let out = p.into_bytes().unwrap();
        assert!(!String::from_utf8_lossy(&out).contains("(P3)"));
        assert!(
            stream_dict(&out, 0)
                .get(b"Page")
                .map_or(true, |o| o.as_reference().is_err())
        );
    }
}

#[test]
fn page_ops_work_when_the_tree_points_to_one_page_twice() {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 3 0 R] /Count 2 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>",
    ];
    let mut data = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(data.len());
        data.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let x = data.len();
    data.extend(b"xref\n0 4\n0000000000 65535 f \n");
    for o in offs {
        data.extend(format!("{o:010} 00000 n \n").bytes());
    }
    data.extend(format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n").bytes());
    let limits = ppew_pdfcore::load::Limits::default();
    let mut d = ppew_pdfcore::pages::PageDoc::open(&data, &limits).unwrap();
    assert_eq!(d.page_count(), 2);
    d.rotate(&[0, 1], 90).unwrap();
    let out = d.into_bytes().unwrap();
    let doc = lopdf::Document::load_mem(&out).unwrap();
    let pages: Vec<_> = doc.get_pages().into_values().collect();
    assert_ne!(pages[0], pages[1]);
    for p in pages {
        let rot = doc.get_dictionary(p).unwrap().get(b"Rotate").unwrap();
        assert_eq!(rot.as_i64().unwrap(), 90);
    }
}

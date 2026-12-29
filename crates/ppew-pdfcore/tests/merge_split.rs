//! 結合と分割（PD-M4-3b、AC-015）。PDF はテストの中で組み、結果を lopdf・hayro・pdftotext で読み直す。
#![allow(clippy::disallowed_methods)]

#[allow(clippy::single_range_in_vec_init)]
mod merge_split {
    use lopdf::{Document, Object, ObjectId, Stream, dictionary};
    use ppew_pdfcore::attachments::{AttachmentOptions, attachments};
    use ppew_pdfcore::load::{Limit, Limits, OpenError, open_hayro, open_lopdf};
    use ppew_pdfcore::merge_split::{
        MAX_MERGE_INPUTS, MAX_SPLIT_OUTPUTS, MergeOptions, merge, merge_with, split_by_bookmarks,
        split_every, split_ranges,
    };
    use ppew_pdfcore::outline::{MAX_OUTLINE_ITEMS, OutlineOptions, outline};
    use ppew_pdfcore::pages::{PageDoc, PageError};

    fn s(t: &str) -> Object {
        Object::string_literal(t)
    }

    /// `n` ページ（内容 "(<prefix>k)"）。
    /// - `marks`: 最上位のしおり (題名, ページ)。
    /// - `link`: 先頭ページに、最後のページへの名前つきリンク（名前 "x"）。
    /// - `field`: 先頭ページに、この名前のテキスト欄。
    fn build(
        prefix: &str,
        n: usize,
        marks: &[(&str, usize)],
        link: bool,
        field: Option<&str>,
    ) -> Vec<u8> {
        let mut d = Document::with_version("1.7");
        let root = d.new_object_id();
        let font = d.add_object(
            dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
        );
        let ids: Vec<ObjectId> = (0..n).map(|_| d.new_object_id()).collect();
        let mut fields = Vec::new();
        for (i, &id) in ids.iter().enumerate() {
            let c = d.add_object(Stream::new(
                dictionary! {},
                format!("BT /F1 14 Tf 20 100 Td ({prefix}{}) Tj ET", i + 1).into_bytes(),
            ));
            let mut page = dictionary! { "Type" => "Page", "Parent" => root, "Contents" => c };
            let mut annots: Vec<Object> = Vec::new();
            if i == 0 && link {
                annots.push(
                    d.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Link",
                    "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
                    "A" => dictionary! { "S" => "GoTo", "D" => s("x") } })
                        .into(),
                );
            }
            if i == 0
                && let Some(name) = field
            {
                let f = d.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Widget",
                "FT" => "Tx", "T" => s(name), "P" => id,
                "Rect" => vec![0.into(), 0.into(), 50.into(), 20.into()] });
                annots.push(f.into());
                fields.push(Object::from(f));
            }
            if !annots.is_empty() {
                page.set("Annots", annots);
            }
            d.objects.insert(id, page.into());
        }
        d.objects.insert(
            root,
            dictionary! { "Type" => "Pages", "Count" => n as i64,
            "Kids" => ids.iter().map(|&i| i.into()).collect::<Vec<Object>>(),
            "MediaBox" => vec![0.into(), 0.into(), 300.into(), 400.into()],
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } } }
            .into(),
        );
        let mut cat = dictionary! { "Type" => "Catalog", "Pages" => root };
        if link {
            cat.set(
                "Dests",
                dictionary! { "x" => vec![ids[n - 1].into(), "Fit".into()] },
            );
        }
        if !fields.is_empty() {
            cat.set("AcroForm", dictionary! { "Fields" => fields });
        }
        if !marks.is_empty() {
            let out = d.new_object_id();
            let items: Vec<ObjectId> = marks.iter().map(|_| d.new_object_id()).collect();
            for (k, (title, page)) in marks.iter().enumerate() {
                let mut it = dictionary! { "Title" => s(title), "Parent" => out,
                "Dest" => vec![ids[*page].into(), "Fit".into()] };
                if k > 0 {
                    it.set("Prev", items[k - 1]);
                }
                if k + 1 < items.len() {
                    it.set("Next", items[k + 1]);
                }
                d.objects.insert(items[k], it.into());
            }
            d.objects.insert(
                out,
                dictionary! { "Type" => "Outlines", "First" => items[0],
                "Last" => *items.last().unwrap(), "Count" => items.len() as i64 }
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

    fn open(data: &[u8]) -> PageDoc {
        PageDoc::open(data, &Limits::default()).unwrap()
    }

    fn read(data: &[u8]) -> Document {
        open_lopdf(data, "", &Limits::default()).unwrap()
    }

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

    fn bytes(p: PageDoc) -> Vec<u8> {
        p.into_bytes().unwrap()
    }

    fn hayro_pages(data: &[u8]) -> usize {
        open_hayro(data.to_vec(), "", &Limits::default())
            .unwrap()
            .pages()
            .len()
    }

    fn outline_of(data: &[u8]) -> Vec<(String, usize, Option<usize>)> {
        outline(&read(data), &OutlineOptions::default())
            .unwrap()
            .into_iter()
            .map(|i| (i.title, i.depth, i.page))
            .collect()
    }

    fn top_fields(data: &[u8]) -> Vec<String> {
        let d = read(data);
        let form = d
            .dereference(d.catalog().unwrap().get(b"AcroForm").unwrap())
            .unwrap()
            .1
            .as_dict()
            .unwrap();
        d.dereference(form.get(b"Fields").unwrap())
            .unwrap()
            .1
            .as_array()
            .unwrap()
            .iter()
            .map(|f| {
                let t = d.get_dictionary(f.as_reference().unwrap()).unwrap();
                String::from_utf8_lossy(t.get(b"T").unwrap().as_str().unwrap()).to_string()
            })
            .collect()
    }

    #[test]
    fn merge_split_merge_keeps_order_and_nests_bookmarks() {
        let a = open(&build("A", 3, &[("Intro", 0), ("End", 2)], false, None));
        let b = open(&build("B", 2, &[("Part", 1)], false, None));
        let (m, rep) =
            merge_with(&[("a.pdf", &a), ("b.pdf", &b)], &MergeOptions::default()).unwrap();
        assert_eq!(rep.dropped_fields, 0);
        let out = bytes(m);
        assert_eq!(marks(&out), ["A1", "A2", "A3", "B1", "B2"]);
        assert_eq!(hayro_pages(&out), 5);
        assert_eq!(
            outline_of(&out),
            [
                ("a.pdf".to_string(), 0, Some(0)),
                ("Intro".to_string(), 1, Some(0)),
                ("End".to_string(), 1, Some(2)),
                ("b.pdf".to_string(), 0, Some(3)),
                ("Part".to_string(), 1, Some(4)),
            ]
        );
    }

    #[test]
    fn merge_split_merge_without_bookmarks_drops_outline() {
        let a = open(&build("A", 2, &[("Intro", 0)], false, None));
        let b = open(&build("B", 1, &[], false, None));
        let out = bytes(merge(&[&a, &b]).unwrap());
        assert_eq!(marks(&out), ["A1", "A2", "B1"]);
        assert!(outline_of(&out).is_empty());
    }

    #[test]
    fn merge_split_merge_rebinds_named_links_to_new_pages() {
        let a = open(&build("A", 2, &[], true, None));
        let b = open(&build("B", 3, &[], true, None));
        let out = bytes(merge(&[&a, &b]).unwrap());
        let d = read(&out);
        let pages: Vec<ObjectId> = d.get_pages().values().copied().collect();
        // 各入力の先頭ページのリンクは、その入力の最後のページ（結果の 2 枚目・5 枚目）を指す。
        for (first, target) in [(0, 1), (2, 4)] {
            let annots = d.get_page_annotations(pages[first]).unwrap();
            let act = annots[0].get(b"A").unwrap().as_dict().unwrap();
            let dest = act.get(b"D").unwrap().as_array().unwrap();
            assert_eq!(dest[0].as_reference().unwrap(), pages[target]);
        }
    }

    #[test]
    fn merge_split_merge_renames_colliding_fields_and_can_drop_them() {
        let a = open(&build("A", 1, &[], false, Some("name")));
        let b = open(&build("B", 1, &[], false, Some("name")));
        let c = open(&build("C", 1, &[], false, Some("name")));
        let (m, rep) =
            merge_with(&[("a", &a), ("b", &b), ("c", &c)], &MergeOptions::default()).unwrap();
        assert_eq!(rep.renamed_fields, 2);
        assert_eq!(top_fields(&bytes(m)), ["name", "name_2", "name_3"]);

        let opts = MergeOptions {
            keep_fields: false,
            ..MergeOptions::default()
        };
        let (m, rep) = merge_with(&[("a", &a), ("b", &b)], &opts).unwrap();
        assert_eq!(rep.dropped_fields, 2);
        let out = bytes(m);
        let d = read(&out);
        assert!(d.catalog().unwrap().get(b"AcroForm").is_err());
        for &p in d.get_pages().values() {
            assert!(d.get_page_annotations(p).unwrap_or_default().is_empty());
        }
    }

    #[test]
    fn merge_split_merge_limits_exact_and_one_over() {
        let (da, db) = (
            build("A", 3, &[], false, None),
            build("B", 2, &[], false, None),
        );
        let b = open(&db);
        let with = |f: &dyn Fn(&mut Limits)| {
            let mut l = Limits::default();
            f(&mut l);
            PageDoc::open(&da, &l).unwrap()
        };
        // 合計ページ数: ちょうど 5 は通り、4 は Err。
        assert!(merge(&[&with(&|l| l.max_pages = 5), &b]).is_ok());
        assert_eq!(
            merge(&[&with(&|l| l.max_pages = 4), &b]).err(),
            Some(PageError::Open(OpenError::TooLarge(Limit::Pages)))
        );
        // 合計バイト: ちょうどは通り、1つ超えは Err。
        let total = da.len() + db.len();
        assert!(merge(&[&with(&|l| l.max_input_bytes = total), &b]).is_ok());
        assert_eq!(
            merge(&[&with(&|l| l.max_input_bytes = total - 1), &b]).err(),
            Some(PageError::Open(OpenError::TooLarge(Limit::Input)))
        );
        // 入力数。
        let one = open(&build("A", 1, &[], false, None));
        let many: Vec<&PageDoc> = (0..MAX_MERGE_INPUTS).map(|_| &one).collect();
        assert!(merge(&many).is_ok());
        let over: Vec<&PageDoc> = (0..=MAX_MERGE_INPUTS).map(|_| &one).collect();
        assert!(merge(&over).is_err());
        assert_eq!(merge(&[]).err(), Some(PageError::NoPages));
    }

    #[test]
    fn merge_split_merge_reports_signed_inputs() {
        let a = open(&build("A", 1, &[], false, None));
        assert!(!merge(&[&a, &a]).unwrap().invalidates_signatures());
    }

    fn names(v: &[(String, PageDoc)]) -> Vec<&str> {
        v.iter().map(|(n, _)| n.as_str()).collect()
    }

    fn all_marks(v: Vec<(String, PageDoc)>) -> Vec<Vec<String>> {
        v.into_iter().map(|(_, d)| marks(&bytes(d))).collect()
    }

    #[test]
    fn merge_split_ranges_order_overlap_and_errors() {
        let d = open(&build("P", 5, &[], false, None));
        let r = split_ranges(&d, "doc.pdf", &[3..5, 0..2, 1..2]).unwrap();
        assert_eq!(names(&r), ["doc_4-5.pdf", "doc_1-2.pdf", "doc_2.pdf"]);
        assert_eq!(
            all_marks(r),
            [vec!["P4", "P5"], vec!["P1", "P2"], vec!["P2"]]
        );
        let ok = split_ranges(&d, "d", &[0..5]).unwrap();
        assert_eq!(hayro_pages(&bytes(ok.into_iter().next().unwrap().1)), 5);
        #[allow(clippy::reversed_empty_ranges)]
        let bads = [5..6, 2..2, 3..2];
        for bad in bads {
            assert_eq!(
                split_ranges(&d, "d", &[bad]).err(),
                Some(PageError::OutOfRange)
            );
        }
        assert_eq!(split_ranges(&d, "d", &[]).err(), Some(PageError::NoPages));
    }

    #[test]
    fn merge_split_every_n_pages() {
        let d = open(&build("P", 5, &[], false, None));
        let r = split_every(&d, "doc", 2).unwrap();
        assert_eq!(names(&r), ["doc_1-2.pdf", "doc_3-4.pdf", "doc_5.pdf"]);
        assert_eq!(
            all_marks(r),
            [vec!["P1", "P2"], vec!["P3", "P4"], vec!["P5"]]
        );
        assert_eq!(split_every(&d, "doc", 5).unwrap().len(), 1);
        assert_eq!(split_every(&d, "doc", 99).unwrap().len(), 1);
        assert_eq!(
            split_every(&d, "doc", 0).err(),
            Some(PageError::BadArgument)
        );
    }

    #[test]
    fn merge_split_output_count_limit_exact_and_one_over() {
        let n = MAX_SPLIT_OUTPUTS;
        let l = Limits {
            max_pages: n + 1,
            ..Limits::default()
        };
        let d = PageDoc::open(&build("P", n + 1, &[], false, None), &l).unwrap();
        // 1 ページずつ: ちょうど上限は通り、1つ超えは Err。
        assert!(split_every(&d.extract(&(0..n).collect::<Vec<_>>()).unwrap(), "d", 1).is_ok());
        assert_eq!(
            split_every(&d, "d", 1).err(),
            Some(PageError::Open(OpenError::TooLarge(Limit::Objects)))
        );
    }

    #[test]
    fn merge_split_by_bookmarks_with_preface_and_depth() {
        // しおり: Ch1→P3, Ch2→P5。P1・P2 は前書き。
        let d = open(&build("P", 6, &[("Ch1", 2), ("Ch2", 4)], false, None));
        let r = split_by_bookmarks(&d, "book", 0).unwrap();
        assert_eq!(
            names(&r),
            ["book_01_前書き.pdf", "book_02_Ch1.pdf", "book_03_Ch2.pdf"]
        );
        assert_eq!(
            all_marks(r),
            [vec!["P1", "P2"], vec!["P3", "P4"], vec!["P5", "P6"]]
        );
        // 最初のしおりが先頭ページなら前書きは無い。
        let d = open(&build("P", 3, &[("A", 0), ("B", 1)], false, None));
        let r = split_by_bookmarks(&d, "x", 0).unwrap();
        assert_eq!(names(&r), ["x_01_A.pdf", "x_02_B.pdf"]);
        // しおりが無ければ全体が「前書き」1つ。
        let d = open(&build("P", 3, &[], false, None));
        let r = split_by_bookmarks(&d, "x", 0).unwrap();
        assert_eq!(names(&r), ["x_01_前書き.pdf"]);
        assert_eq!(all_marks(r), [vec!["P1", "P2", "P3"]]);
    }

    #[test]
    fn merge_split_file_names_are_safe_and_unique() {
        let d = open(&build("P", 2, &[("../a/b:c*", 0), ("CON", 1)], false, None));
        let r = split_by_bookmarks(&d, "..\\evil/NUL.PDF", 0).unwrap();
        for (n, _) in &r {
            assert!(
                n.ends_with(".pdf") && !n.contains(['/', '\\', ':', '*']) && !n.starts_with('.')
            );
            assert!(n.chars().count() <= 210);
        }
        // 長い名前は切り、重複は番号づけ（大文字小文字を区別しない）。
        let long = "あ".repeat(500);
        let r = split_ranges(&d, &long, &[0..1, 0..1]).unwrap();
        assert!(r[0].0.chars().count() <= 210);
        let r = split_ranges(&d, "Doc", &[0..1, 0..1]).unwrap();
        assert_eq!(names(&r), ["Doc_1.pdf", "Doc_1_2.pdf"]);
    }

    #[test]
    fn merge_split_text_comes_out_in_order_with_pdftotext() {
        let Ok(dir) = std::env::temp_dir().canonicalize() else {
            return;
        };
        let a = open(&build("A", 2, &[], false, None));
        let b = open(&build("B", 2, &[], false, None));
        let out = bytes(merge(&[&a, &b]).unwrap());
        let path = dir.join(format!("ppew_merge_split_{}.pdf", std::process::id()));
        std::fs::write(&path, &out).unwrap();
        let res = std::process::Command::new("pdftotext")
            .arg(&path)
            .arg("-")
            .output();
        let _ = std::fs::remove_file(&path);
        let Ok(res) = res else { return }; // pdftotext が無ければ飛ばす
        let text = String::from_utf8_lossy(&res.stdout).replace(['\x0c', '\n'], " ");
        let words: Vec<&str> = text.split_whitespace().collect();
        assert_eq!(words, ["A1", "A2", "B1", "B2"]);
    }

    // ---- PD-M4-3e: mutants の漏れ塞ぎ ----

    fn edited(data: Vec<u8>, edit: impl FnOnce(&mut Document)) -> Vec<u8> {
        let mut d = read(&data);
        edit(&mut d);
        let mut v = Vec::new();
        d.save_to(&mut v).unwrap();
        v
    }

    fn page_id(d: &Document, page: usize) -> ObjectId {
        *d.get_pages().values().nth(page).unwrap()
    }

    #[test]
    fn merge_split_merge_rebinds_indirect_link_actions() {
        let b = edited(build("B", 2, &[], true, None), |d| {
            let annot = d
                .get_dictionary(page_id(d, 0))
                .unwrap()
                .get(b"Annots")
                .unwrap()
                .as_array()
                .unwrap()[0]
                .as_reference()
                .unwrap();
            let action = d.add_object(dictionary! { "S" => "GoTo", "D" => s("x") });
            d.get_dictionary_mut(annot).unwrap().set("A", action);
        });
        let a = open(&build("A", 1, &[], false, None));
        let out = bytes(merge(&[&a, &open(&b)]).unwrap());
        let d = read(&out);
        let annots = d.get_page_annotations(page_id(&d, 1)).unwrap();
        let act = d.dereference(annots[0].get(b"A").unwrap()).unwrap().1;
        let dest = act
            .as_dict()
            .unwrap()
            .get(b"D")
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(dest[0].as_reference().unwrap(), page_id(&d, 2));
    }

    #[test]
    fn merge_split_merge_takes_the_first_form_resources() {
        let with_da = |da: &str| {
            open(&edited(build("A", 1, &[], false, None), |d| {
                let c = d.catalog_mut().unwrap();
                c.set(
                    "AcroForm",
                    dictionary! { "Fields" => Vec::<Object>::new(), "DA" => s(da) },
                );
            }))
        };
        let plain = open(&build("P", 1, &[], false, None));
        let da = |p: PageDoc| {
            let d = read(&bytes(p));
            let form = d.catalog().unwrap().get(b"AcroForm").unwrap();
            let form = d.dereference(form).unwrap().1.as_dict().unwrap();
            form.get(b"DA").unwrap().as_str().unwrap().to_vec()
        };
        assert_eq!(da(merge(&[&plain, &with_da("2")]).unwrap()), b"2");
        assert_eq!(da(merge(&[&with_da("1"), &with_da("2")]).unwrap()), b"1");
    }

    #[test]
    fn merge_split_merge_links_parent_bookmarks_backwards() {
        let a = open(&build("A", 1, &[], false, None));
        let m = merge_with(&[("a", &a), ("b", &a), ("c", &a)], &MergeOptions::default());
        let d = read(&bytes(m.unwrap().0));
        let key = |id: ObjectId, k: &[u8]| {
            let item = d.get_dictionary(id).unwrap();
            item.get(k).and_then(Object::as_reference).ok()
        };
        let root = d.catalog().unwrap().get(b"Outlines").unwrap();
        let first = key(root.as_reference().unwrap(), b"First").unwrap();
        let second = key(first, b"Next").unwrap();
        let third = key(second, b"Next").unwrap();
        assert_eq!(key(first, b"Prev"), None);
        assert_eq!(key(second, b"Prev"), Some(first));
        assert_eq!(key(third, b"Prev"), Some(second));
    }

    #[test]
    fn merge_split_outline_item_limit_is_exact() {
        let many: Vec<(&str, usize)> = vec![("m", 0); MAX_OUTLINE_ITEMS];
        let d = open(&build("P", 1, &many, false, None));
        assert!(merge_with(&[("a", &d)], &MergeOptions::default()).is_ok());
        assert_eq!(split_by_bookmarks(&d, "x", 0).unwrap().len(), 1);
    }

    #[test]
    fn merge_split_by_bookmarks_depth_is_exact() {
        // A(P1) の子 B(P2) の子 C(P3)。
        let data = edited(build("P", 3, &[("A", 0)], false, None), |d| {
            let out = d.catalog().unwrap().get(b"Outlines").unwrap();
            let out = out.as_reference().unwrap();
            let a = d.get_dictionary(out).unwrap().get(b"First").unwrap();
            let mut parent = a.as_reference().unwrap();
            for (title, page) in [("B", 1), ("C", 2)] {
                let dest = vec![page_id(d, page).into(), Object::from("Fit")];
                let item = d.add_object(dictionary! { "Title" => s(title), "Dest" => dest });
                d.get_dictionary_mut(parent).unwrap().set("First", item);
                parent = item;
            }
        });
        let d = open(&data);
        let split = |depth| split_by_bookmarks(&d, "x", depth).unwrap().len();
        assert_eq!([split(0), split(1), split(2)], [1, 2, 3]);
    }

    #[test]
    fn merge_split_by_bookmarks_follows_goto_actions_only() {
        let data = edited(build("P", 3, &[("Go", 1), ("Uri", 2)], false, None), |d| {
            let items: Vec<ObjectId> = d
                .objects
                .iter()
                .filter(|(_, o)| o.as_dict().is_ok_and(|x| x.has(b"Title")))
                .map(|(&id, _)| id)
                .collect();
            for id in items {
                let item = d.get_dictionary_mut(id).unwrap();
                let dest = item.remove(b"Dest").unwrap();
                let kind = if item.get(b"Title").unwrap().as_str().unwrap() == b"Go" {
                    "GoTo"
                } else {
                    "URI"
                };
                item.set("A", dictionary! { "S" => kind, "D" => dest });
            }
        });
        let r = split_by_bookmarks(&open(&data), "x", 0).unwrap();
        assert_eq!(names(&r), ["x_01_前書き.pdf", "x_02_Go.pdf"]);
    }

    #[test]
    fn merge_split_total_bytes_limit_and_third_duplicate_name() {
        let data = build("P", 1, &[], false, None);
        let split = |max_total_bytes| {
            let l = Limits {
                max_total_bytes,
                ..Limits::default()
            };
            let d = PageDoc::open(&data, &l).unwrap();
            split_ranges(&d, "Doc", &[0..1, 0..1, 0..1])
                .map(|r| r.into_iter().map(|(n, _)| n).collect::<Vec<_>>())
        };
        assert_eq!(
            split(3 * data.len()).unwrap(),
            ["Doc_1.pdf", "Doc_1_2.pdf", "Doc_1_3.pdf"]
        );
        assert_eq!(
            split(3 * data.len() - 1),
            Err(PageError::Open(OpenError::TooLarge(Limit::Total)))
        );
    }

    fn with_attachment(data: &[u8], name: &str) -> Vec<u8> {
        let mut d = read(data);
        let file = d.add_object(Stream::new(dictionary! {}, name.as_bytes().to_vec()));
        let spec = d.add_object(dictionary! { "Type" => "Filespec", "F" => s(name),
        "EF" => dictionary! { "F" => file } });
        let tree = dictionary! { "Names" => vec![s(name), spec.into()] };
        d.catalog_mut()
            .unwrap()
            .set("Names", dictionary! { "EmbeddedFiles" => tree });
        let mut v = Vec::new();
        d.save_to(&mut v).unwrap();
        v
    }

    #[test]
    fn merge_split_insert_keeps_fields_and_attachments() {
        let a = with_attachment(&build("A", 1, &[], false, Some("name")), "x.txt");
        let b = with_attachment(&build("B", 1, &[], false, Some("name")), "x.txt");
        let mut p = open(&a);
        p.insert_from(1, &open(&b), &[0]).unwrap();
        let merged = bytes(merge(&[&open(&a), &open(&b)]).unwrap());
        for out in [bytes(p), merged] {
            assert_eq!(top_fields(&out).len(), 2);
            let list = attachments(&read(&out), &AttachmentOptions::default()).unwrap();
            assert_eq!(list.len(), 2);
        }
        // 欄の無い文書に入れても、入れた側の欄は残る
        let mut p = open(&build("C", 1, &[], false, None));
        p.insert_from(1, &open(&b), &[0]).unwrap();
        assert_eq!(top_fields(&bytes(p)), ["name"]);
    }

    #[test]
    fn merge_split_slash_in_bookmark_title_stays_in_the_file_name() {
        let a = open(&build("A", 2, &[("4/1 a\\b", 0)], false, None));
        let out = split_by_bookmarks(&a, "doc", 1).unwrap();
        assert_eq!(out[0].0, "doc_01_4_1 a_b.pdf");
    }
}

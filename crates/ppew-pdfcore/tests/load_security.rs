//! 壊れた PDF と上限（AC-025、D-114）。見本はすべてここで作る。

mod load_security {
    use ppew_pdfcore::load::{Limit, Limits, OpenError, open_hayro, open_lopdf, scanned_values};

    const CATALOG: &str = "<< /Type /Catalog /Pages 2 0 R >>";
    const ONE_PAGE: &str = "<< /Type /Pages /Kids [3 0 R] /Count 1 >>";
    const PAGE: &str = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>";

    /// 番号 1 からのオブジェクトを並べ、相互参照表を付ける。
    fn build(objects: &[Vec<u8>]) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n", i + 1).bytes());
            out.extend(body);
            out.extend(b"\nendobj\n");
        }
        let xref = out.len();
        let size = objects.len() + 1;
        out.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").bytes());
        for o in offsets {
            out.extend(format!("{o:010} 00000 n \n").bytes());
        }
        out.extend(
            format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes(),
        );
        out
    }

    fn obj(s: &str) -> Vec<u8> {
        s.as_bytes().to_vec()
    }

    fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
        let mut out = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
        out.extend(data);
        out.extend(b"\nendstream");
        out
    }

    /// 1ページの文書に、4 番からのオブジェクトを足す。
    fn doc_with(page: &str, extra: Vec<Vec<u8>>) -> Vec<u8> {
        let mut objects = vec![obj(CATALOG), obj(ONE_PAGE), obj(page)];
        objects.extend(extra);
        build(&objects)
    }

    fn with(extra: Vec<u8>) -> Vec<u8> {
        doc_with(PAGE, vec![extra])
    }

    fn valid() -> Vec<u8> {
        doc_with(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R >>",
            vec![stream("", b"0 0 10 10 re f")],
        )
    }

    fn deflate(data: &[u8]) -> Vec<u8> {
        let mut s = lopdf::Stream::new(lopdf::Dictionary::new(), data.to_vec());
        s.compress().unwrap();
        assert!(s.dict.has(b"Filter"), "圧縮されていない");
        s.content
    }

    fn zeros(n: usize) -> Vec<u8> {
        deflate(&vec![0; n])
    }

    /// 最初の固定ハフマンの塊が窓より前を指し、空の塊でバイトにそろえてから `body` が続く。
    fn before_window(body: &[u8]) -> Vec<u8> {
        [&[0x02, 0x02, 0, 0, 0, 0, 0xFF, 0xFF][..], body].concat()
    }

    fn values(object: &lopdf::Object) -> usize {
        use lopdf::Object;
        let dict = |d: &lopdf::Dictionary| d.iter().map(|(_, v)| values(v)).sum::<usize>();
        1 + match object {
            Object::Array(a) => a.iter().map(values).sum(),
            Object::Dictionary(d) => dict(d),
            Object::Stream(s) => dict(&s.dict),
            _ => 0,
        }
    }

    /// 上限なしの lopdf が読んだ文書の値を、再帰でたどって数える（読めなければ 0）。
    fn lopdf_values(data: &[u8]) -> usize {
        let load = |force_reconstruct| {
            let options = lopdf::LoadOptions {
                max_decompressed_size: Some(64 << 20),
                force_reconstruct,
                ..Default::default()
            };
            let load = || lopdf::Document::load_mem_with_options(data, options).ok();
            std::panic::catch_unwind(load)
                .ok()
                .flatten()
                .map_or(0, |doc| {
                    let trailer = doc.trailer.iter().map(|(_, v)| values(v)).sum::<usize>();
                    trailer + doc.objects.values().map(values).sum::<usize>()
                })
        };
        load(false).max(load(true))
    }

    fn assert_bound(data: &[u8]) {
        // 下見が自分で断る物（17段のフィルタなど）は比べない
        if let Ok(scanned) = scanned_values(data) {
            let real = lopdf_values(data);
            assert!(scanned >= real, "下見 {scanned} < lopdf {real}");
        }
    }

    /// 両方の経路が同じ結果になることも確かめる。
    fn open(data: &[u8], limits: &Limits) -> Result<(), OpenError> {
        assert_bound(data);
        let a = open_lopdf(data, "", limits).map(drop);
        let b = open_hayro(data.to_vec(), "", limits).map(drop);
        assert_eq!(a, b, "lopdf と hayro の経路が違う");
        a
    }

    fn small() -> Limits {
        Limits {
            max_stream_bytes: 100_000,
            max_total_bytes: 250_000,
            ratio_floor_bytes: 1 << 30,
            ..Limits::default()
        }
    }

    /// `ok` はちょうどで開き、`over` は1つ超えで `limit` に当たる。
    fn boundary(ok: &[u8], over: &[u8], limits: &Limits, limit: Limit) {
        assert_eq!(open(ok, limits), Ok(()), "{limit:?} ちょうど");
        assert_eq!(
            open(over, limits),
            Err(OpenError::TooLarge(limit)),
            "{limit:?} 超え"
        );
    }

    #[test]
    fn valid_file_opens() {
        let pdf = open_hayro(valid(), "", &Limits::default()).unwrap();
        assert_eq!(pdf.pages().len(), 1);
    }

    #[test]
    fn input_size() {
        let data = valid();
        let mut limits = Limits {
            max_input_bytes: data.len(),
            ..Limits::default()
        };
        assert_eq!(open(&data, &limits), Ok(()));
        limits.max_input_bytes -= 1;
        assert_eq!(open(&data, &limits), Err(OpenError::TooLarge(Limit::Input)));
    }

    #[test]
    fn stream_size() {
        let make = |n| with(stream("/Filter /FlateDecode", &zeros(n)));
        boundary(&make(100_000), &make(100_001), &small(), Limit::Stream);
        // 圧縮していないストリームも
        let plain = |n| with(stream("", &vec![b' '; n]));
        boundary(&plain(100_000), &plain(100_001), &small(), Limit::Stream);
    }

    /// 下見の数え方が、hayro が実際に展開する量と一致すること（見出しなし・窓より前の参照も）。
    #[test]
    fn counts_what_hayro_decodes() {
        let packed = zeros(200_000);
        let headerless = packed[2..packed.len() - 4].to_vec();
        for data in [packed, headerless.clone(), before_window(&headerless)] {
            let file = with(stream("/Filter /FlateDecode", &data));
            let pdf = open_hayro(file.clone(), "", &Limits::default()).unwrap();
            let len = pdf
                .objects()
                .into_iter()
                .find_map(|o| match o {
                    hayro_syntax::object::Object::Stream(s) => Some(s.decoded().unwrap().len()),
                    _ => None,
                })
                .unwrap();
            assert!(len >= 200_000);
            let mut limits = Limits {
                max_stream_bytes: len,
                ratio_floor_bytes: 1 << 30,
                ..Limits::default()
            };
            assert_eq!(open(&file, &limits), Ok(()));
            limits.max_stream_bytes -= 1;
            assert_eq!(
                open(&file, &limits),
                Err(OpenError::TooLarge(Limit::Stream))
            );
        }
    }

    /// 相互参照ストリームとオブジェクトストリームを使う、普通の PDF が開けること。
    #[test]
    fn compressed_xref_file_opens() {
        let mut doc = lopdf::Document::load_mem(&valid()).unwrap();
        let mut data = Vec::new();
        doc.save_modern(&mut data).unwrap();
        assert!(data.windows(6).any(|w| w == b"ObjStm"));
        assert_eq!(open(&data, &Limits::default()), Ok(()));
    }

    #[test]
    fn default_stream_limit_stops_a_bomb() {
        let data = with(stream("/Filter /FlateDecode", &zeros((64 << 20) + 1)));
        assert_eq!(
            open(&data, &Limits::default()),
            Err(OpenError::TooLarge(Limit::Stream))
        );
    }

    #[test]
    fn total_size() {
        let make = |last| {
            let s = |n| stream("/Filter /FlateDecode", &zeros(n));
            doc_with(PAGE, vec![s(100_000), s(100_000), s(last)])
        };
        boundary(&make(50_000), &make(50_001), &small(), Limit::Total);
    }

    #[test]
    fn ratio() {
        let packed = zeros(100_000);
        let data = with(stream("/Filter /FlateDecode", &packed));
        // ちょうど: 展開後 = 元 × 倍率 を超えない最小の倍率
        let max_ratio = 100_000usize.div_ceil(packed.len());
        let mut limits = Limits {
            max_ratio,
            ratio_floor_bytes: 100_000,
            ..Limits::default()
        };
        assert_eq!(open(&data, &limits), Ok(()));
        limits.max_ratio = max_ratio - 1;
        assert_eq!(open(&data, &limits), Err(OpenError::TooLarge(Limit::Ratio)));
        // 下限より小さければ倍率は見ない
        limits.ratio_floor_bytes = 100_001;
        assert_eq!(open(&data, &limits), Ok(()));
    }

    #[test]
    fn nesting_depth() {
        // 辞書1段 + 配列 n 段
        let nested = |n: usize| with(obj(&format!("<< /A {}{} >>", "[".repeat(n), "]".repeat(n))));
        boundary(&nested(63), &nested(64), &Limits::default(), Limit::Nesting);
    }

    #[test]
    fn reference_chain() {
        let chain = |hops: usize| {
            // 4 → 5 → … と参照だけのオブジェクトが hops 個、最後は数
            let mut extra: Vec<_> = (0..hops).map(|i| obj(&format!("{} 0 R", i + 5))).collect();
            extra.push(obj("1"));
            doc_with(PAGE, extra)
        };
        boundary(&chain(64), &chain(65), &Limits::default(), Limit::Nesting);
    }

    #[test]
    fn form_depth() {
        let forms = |n: usize| {
            let extra = (0..n)
                .map(|i| {
                    if i + 1 == n {
                        stream("/Subtype /Form", b"f")
                    } else {
                        let dict = format!(
                            "/Subtype /Form /Resources << /XObject << /N {} 0 R >> >>",
                            i + 5
                        );
                        stream(&dict, b"q /N Do Q")
                    }
                })
                .collect();
            doc_with(PAGE, extra)
        };
        boundary(&forms(16), &forms(17), &Limits::default(), Limit::FormDepth);
        // 共有の Resources に自分が載っていても、呼ばなければ数えない
        let shared = with(stream(
            "/Subtype /Form /Resources << /XObject << /N 4 0 R >> >>",
            b"f",
        ));
        assert_eq!(open(&shared, &Limits::default()), Ok(()));
    }

    #[test]
    fn object_count() {
        let data = valid(); // 4個
        let mut limits = Limits {
            max_objects: 4,
            ..Limits::default()
        };
        assert_eq!(open(&data, &limits), Ok(()));
        limits.max_objects = 3;
        assert_eq!(
            open(&data, &limits),
            Err(OpenError::TooLarge(Limit::Objects))
        );
    }

    /// 書かれた件数（0 番を含むので、上限 + 1 まで）。実際のオブジェクトは4個。
    #[test]
    fn declared_trailer_size() {
        let text = String::from_utf8(valid()).unwrap();
        let make = |size: &str| text.replace("/Size 5", size).into_bytes();
        let limits = Limits {
            max_objects: 1000,
            ..Limits::default()
        };
        boundary(
            &make("/Size 1001"),
            &make("/S#69ze %c\n 1002"),
            &limits,
            Limit::Objects,
        );
        boundary(
            &make("/Size 1000001"),
            &make("/Size 1000002"),
            &Limits::default(),
            Limit::Objects,
        );
    }

    /// xref ストリームの /Index の件数（無ければ /Size）は、全部の合計で見る。
    #[test]
    fn declared_xref_stream_entries() {
        let limits = Limits {
            max_objects: 10,
            ..Limits::default()
        };
        let xref = |keys: &str| stream(&format!("/W [1 2 1] {keys}"), b"");
        let make = |a: &str, b: &str| doc_with(PAGE, vec![xref(a), xref(b)]);
        let five = "/Size 5 /Index [0 2 9 3]";
        for (ok, over) in [
            ("/Size 5 /Index [0 6]", "/Size 5 /Index [0 7]"),
            ("/Size 6", "/Size 7"),
            ("/Size 5 /In#64ex [0 6]", "/Size 5 /In#64ex [0 7]"),
            // hayro は実数も整数として読む
            ("/Size 6.0", "/Size 7.0"),
            ("/Size 5 /Index [0 6.0]", "/Size 5 /Index [0 7.0]"),
        ] {
            boundary(&make(five, ok), &make(five, over), &limits, Limit::Objects);
        }
        // `obj` と辞書の間のコメント
        let text = String::from_utf8(make(five, "/Size 7")).unwrap();
        let commented = text.replace(" obj\n<<", " obj %c\n<<");
        assert_eq!(
            open(commented.as_bytes(), &limits),
            Err(OpenError::TooLarge(Limit::Objects))
        );
        // xref でない辞書の /Size（添付ファイルの大きさ）や、負の値は件数にしない
        let attachment = stream("/Type /EmbeddedFile /Params << /Size 5000000 >>", b"");
        for data in [
            with(attachment),
            with(obj("<< /Size 5000000 >>")),
            make(five, "/Size -1"),
        ] {
            assert_eq!(open(&data, &limits), Ok(()));
        }
    }

    /// 閉じない辞書が並んでも、下見の読み直しは累計の上限で止まる。
    #[test]
    fn unclosed_dictionaries_are_bounded() {
        let data = with(stream("", &b"obj<</A(".repeat(500)));
        assert_eq!(
            open(&data, &small()),
            Err(OpenError::TooLarge(Limit::Total))
        );
        let data = with(stream("", b"obj<</A("));
        assert_eq!(open(&data, &small()), Ok(()));
    }

    /// xref ストリームで保存した普通の文書は、ちょうどの上限で開く。
    #[test]
    fn xref_stream_document_opens() {
        let mut doc = open_lopdf(&valid(), "", &Limits::default()).unwrap();
        let mut data = Vec::new();
        doc.save_modern(&mut data).unwrap();
        assert!(data.windows(5).any(|w| w == b"/XRef"));
        let count = open_lopdf(&data, "", &Limits::default())
            .unwrap()
            .objects
            .len();
        let limits = Limits {
            max_objects: count,
            ..Limits::default()
        };
        assert_eq!(open(&data, &limits), Ok(()));
    }

    #[test]
    fn page_count() {
        let pages = |n: usize| {
            let kids = "3 0 R ".repeat(n);
            build(&[
                obj(CATALOG),
                obj(&format!("<< /Type /Pages /Kids [{kids}] /Count {n} >>")),
                obj(PAGE),
            ])
        };
        let limits = Limits {
            max_pages: 3,
            ..Limits::default()
        };
        boundary(&pages(3), &pages(4), &limits, Limit::Pages);
    }

    #[test]
    fn image_pixels() {
        let image = |w: u32, h: u32| {
            with(stream(
                &format!("/Subtype /Image /Width {w} /Height {h}"),
                b"x",
            ))
        };
        boundary(
            &image(8000, 5000),
            &image(40_000_001, 1),
            &Limits::default(),
            Limit::ImagePixels,
        );
    }

    /// `plain` を利用者パスワード "user" で暗号化する。
    fn encrypted(plain: &[u8]) -> Vec<u8> {
        encrypted_with(plain, false)
    }

    fn encrypted_with(plain: &[u8], modern: bool) -> Vec<u8> {
        let mut doc = lopdf::Document::load_mem(plain).unwrap();
        let id = lopdf::Object::string_literal("0123456789abcdef");
        doc.trailer.set("ID", vec![id.clone(), id]);
        let state = lopdf::EncryptionState::try_from(lopdf::EncryptionVersion::V2 {
            document: &doc,
            owner_password: "owner",
            user_password: "user",
            key_length: 128,
            permissions: lopdf::Permissions::all(),
        })
        .unwrap();
        doc.encrypt(&state).unwrap();
        let mut data = Vec::new();
        if modern {
            doc.save_modern(&mut data).unwrap();
        } else {
            doc.save_to(&mut data).unwrap();
        }
        data
    }

    #[test]
    fn password() {
        let data = encrypted(&valid());
        let limits = Limits::default();
        for wrong in ["", "nope"] {
            let a = open_lopdf(&data, wrong, &limits).map(drop);
            let b = open_hayro(data.clone(), wrong, &limits).map(drop);
            assert_eq!((a, b), (Err(OpenError::Password), Err(OpenError::Password)));
        }
        let pdf = open_hayro(data, "user", &limits).unwrap();
        assert_eq!(pdf.pages().len(), 1);
    }

    #[test]
    fn bomb_inside_encrypted_file() {
        let data = encrypted(&with(stream("/Filter /FlateDecode", &zeros(200_000))));
        let expected = Err(OpenError::TooLarge(Limit::Stream));
        assert_eq!(open_lopdf(&data, "user", &small()).map(drop), expected);
        assert_eq!(open_hayro(data, "user", &small()).map(drop), expected);
    }

    #[test]
    fn page_contents_total() {
        let page = |last| {
            doc_with(
                "<< /Type /Page /Parent 2 0 R /Contents [4 0 R 5 0 R] >>",
                vec![
                    stream("", &vec![b' '; 50_000]),
                    stream("", &vec![b' '; last]),
                ],
            )
        };
        // 区切りの空白が2本ぶん
        boundary(&page(49_998), &page(49_999), &small(), Limit::Stream);
    }

    /// `/Pages` の節が `n` 段重なった下に1ページ。
    fn page_tree(n: usize) -> Vec<u8> {
        let mut objects = vec![obj(CATALOG)];
        for i in 0..n {
            objects.push(obj(&format!("<< /Type /Pages /Kids [{} 0 R] >>", i + 3)));
        }
        objects.push(obj(PAGE));
        build(&objects)
    }

    #[test]
    fn page_tree_depth() {
        boundary(
            &page_tree(64),
            &page_tree(65),
            &Limits::default(),
            Limit::Nesting,
        );
    }

    /// 開いてはいけないもの（SPEC:137 の 20 種以上）。両方の経路で落ちずに Err になる。
    #[test]
    fn broken_files_are_rejected() {
        use OpenError::{Invalid, TooLarge};
        let flate = |data: &[u8]| with(stream("/Filter /FlateDecode", data));
        let text = String::from_utf8(valid()).unwrap();
        let packed = zeros(200_000);
        let headerless = packed[2..packed.len() - 4].to_vec();
        let deep_catalog = build(&[
            obj(&format!(
                "<< /Type /Catalog /Pages 2 0 R /A {}{} >>",
                "[".repeat(80),
                "]".repeat(80)
            )),
            obj(ONE_PAGE),
            obj(PAGE),
        ]);
        let repeated = doc_with(
            "<< /Type /Page /Parent 2 0 R /Contents [4 0 R 4 0 R 4 0 R] >>",
            vec![stream("", &vec![b' '; 40_000])],
        );
        let cases: Vec<(&str, Vec<u8>, OpenError)> = vec![
            ("空", Vec::new(), Invalid),
            ("PDF でない", b"hello, world".repeat(100), Invalid),
            ("見出しだけ", b"%PDF-1.7\n".to_vec(), Invalid),
            ("途中で切れた", valid()[..40].to_vec(), Invalid),
            (
                "相互参照表が壊れ中身も無い",
                b"%PDF-1.7\nxref\n0 9\nzz\ntrailer\n<<\nstartxref\n99999\n%%EOF".to_vec(),
                Invalid,
            ),
            ("Pages が無い物を指す", build(&[obj(CATALOG)]), Invalid),
            (
                "Pages が無い",
                build(&[obj("<< /Type /Catalog >>")]),
                Invalid,
            ),
            (
                "ページ0枚",
                build(&[obj(CATALOG), obj("<< /Type /Pages /Kids [] /Count 0 >>")]),
                Invalid,
            ),
            (
                "ページの木が循環",
                build(&[obj(CATALOG), obj("<< /Type /Pages /Kids [2 0 R] >>")]),
                Invalid,
            ),
            ("ページの木が深い", page_tree(70), TooLarge(Limit::Nesting)),
            (
                "参照の循環",
                doc_with(PAGE, vec![obj("5 0 R"), obj("4 0 R")]),
                TooLarge(Limit::Nesting),
            ),
            ("辞書の深い入れ子", deep_catalog, TooLarge(Limit::Nesting)),
            (
                "閉じない非常に深い入れ子",
                build(&[obj(&"[".repeat(100_000)), obj(ONE_PAGE), obj(PAGE)]),
                Invalid,
            ),
            ("圧縮爆弾", flate(&packed), TooLarge(Limit::Stream)),
            (
                "見出しの無い圧縮爆弾",
                flate(&headerless),
                TooLarge(Limit::Stream),
            ),
            (
                "窓より前を指す圧縮爆弾",
                flate(&before_window(&headerless)),
                TooLarge(Limit::Stream),
            ),
            (
                "二重の圧縮爆弾",
                with(stream(
                    "/Filter [/FlateDecode /FlateDecode]",
                    &deflate(&packed.repeat(20)),
                )),
                TooLarge(Limit::Stream),
            ),
            (
                "別名のキーの圧縮爆弾",
                with(stream("/F /Fl", &packed)),
                TooLarge(Limit::Stream),
            ),
            (
                "連長の爆弾",
                with(stream("/Filter /RunLengthDecode", &[129, 0].repeat(1000))),
                TooLarge(Limit::Stream),
            ),
            (
                "オブジェクトストリームの爆弾",
                with(stream(
                    "/Type /ObjStm /N 0 /First 0 /Filter /FlateDecode",
                    &packed,
                )),
                TooLarge(Limit::Stream),
            ),
            ("内容の繰り返し", repeated, TooLarge(Limit::Stream)),
            (
                "フィルタが多すぎる",
                with(stream(
                    &format!("/Filter [{}]", "/ASCIIHexDecode ".repeat(17)),
                    b"00",
                )),
                Invalid,
            ),
            (
                "巨大な画像",
                with(stream("/Subtype /Image /Width 100000 /Height 100000", b"x")),
                TooLarge(Limit::ImagePixels),
            ),
            (
                "CCITT の巨大な列数",
                with(stream(
                    "/Subtype /Image /Width 1 /Height 100000 /Filter /CCITTFaxDecode \
                     /DecodeParms << /Columns 100000 >>",
                    b"x",
                )),
                TooLarge(Limit::ImagePixels),
            ),
            (
                "自分を呼ぶフォーム",
                with(stream(
                    "/Subtype /Form /Resources << /XObject << /N 4 0 R >> >>",
                    b"/N Do",
                )),
                TooLarge(Limit::FormDepth),
            ),
            (
                "知らない暗号化",
                text.replace(
                    "/Root 1 0 R",
                    "/Root 1 0 R /Encrypt << /Filter /Nope >> /ID [(a) (a)]",
                )
                .into_bytes(),
                Invalid,
            ),
        ];
        assert!(cases.len() >= 20);
        let mut wrong = Vec::new();
        for (name, data, expected) in cases {
            let a = open_lopdf(&data, "", &small()).map(drop);
            let b = open_hayro(data, "", &small()).map(drop);
            if (a, b) != (Err(expected), Err(expected)) {
                wrong.push((name, a, b));
            }
        }
        assert_eq!(wrong, [], "期待と違う");
    }

    /// `valid` の本体に、相互参照表に載らない `hidden` を足し、内容の位置を1つずらす。
    fn hidden_in_body(hidden: &[u8]) -> Vec<u8> {
        let good = String::from_utf8(valid()).unwrap();
        let at = good.find("1 0 obj").unwrap();
        let xref = good.find("xref\n").unwrap();
        let entry = |offset: usize| format!("{offset:010} 00000 n");
        let mut table = good[xref..].to_string();
        // 後ろから書き換える（ずらした位置が、まだ直していない行と重ならないように）
        for n in (1..=4).rev() {
            let old = good.find(&format!("{n} 0 obj")).unwrap();
            // 4 番は見出しの途中を指させる（hayro の作り直しが動く）
            let new = if n == 4 { 9 } else { old + hidden.len() };
            table = table.replace(&entry(old), &entry(new));
        }
        table = table.replace(
            &format!("startxref\n{xref}"),
            &format!("startxref\n{}", xref + hidden.len()),
        );
        [
            &good.as_bytes()[..at],
            hidden,
            &good.as_bytes()[at..xref],
            table.as_bytes(),
        ]
        .concat()
    }

    /// hayro だけが見つける（走査で拾う）オブジェクトストリーム。
    #[test]
    fn bomb_only_hayro_would_find() {
        let objstm = |number: u32, filter: &str, data: &[u8]| {
            let mut out = format!("{number} 0 obj\n").into_bytes();
            let dict = format!("/Type /ObjStm /N 0 /First 0 {filter}");
            out.extend(stream(&dict, data));
            out.extend(b"\nendobj\n");
            out
        };
        let bomb = zeros(200_000);
        let flate = "/Filter /FlateDecode";
        // 後の定義（同じ番号 1 の目録）に上書きされ、lopdf のオブジェクトには残らない
        let shadowed = hidden_in_body(&objstm(1, flate, &bomb));
        // 他のストリームの中身に埋めた物
        let inside = with(stream("", &objstm(9, flate, &bomb)));
        for data in [shadowed, inside] {
            assert_eq!(
                open(&data, &small()),
                Err(OpenError::TooLarge(Limit::Stream))
            );
        }
        let many = format!("/Filter [{}]", "/ASCIIHexDecode ".repeat(17));
        let data = with(stream("", &objstm(9, &many, b"00")));
        assert_eq!(
            open_hayro(data, "", &small()).map(drop),
            Err(OpenError::Invalid)
        );
        // 小さい物が隠れていても開く
        let data = hidden_in_body(&objstm(9, flate, &zeros(100)));
        assert_eq!(open(&data, &small()), Ok(()));
    }

    /// 追記保存（内容を差し替えた更新の節を後ろに足す）。
    #[test]
    fn incremental_update_opens() {
        let mut data = valid();
        let prev = String::from_utf8(data.clone())
            .unwrap()
            .find("xref\n")
            .unwrap();
        let at = data.len();
        data.extend(b"4 0 obj\n");
        data.extend(stream("/Filter /FlateDecode", &zeros(50_000)));
        data.extend(b"\nendobj\n");
        let xref = data.len();
        data.extend(
            format!(
                "xref\n4 1\n{at:010} 00000 n \ntrailer\n<< /Size 5 /Root 1 0 R /Prev {prev} >>\n\
                 startxref\n{xref}\n%%EOF\n"
            )
            .bytes(),
        );
        assert_eq!(open(&data, &small()), Ok(()));
        // 何度も出る /Size は足さない（表の行は改訂ごとに足すので 6 行）
        let limits = Limits {
            max_objects: 5,
            ..small()
        };
        assert_eq!(open(&data, &limits), Ok(()));
    }

    /// 軽い壊れは直して開く。
    #[test]
    fn lightly_damaged_files_open() {
        let good = valid();
        let text = String::from_utf8(good.clone()).unwrap();
        // 表は読めるが各行の位置がずれて、書かれたとおりではページの木に届かない
        let pad = "% padding padding\n";
        let xref = text.find("xref\n").unwrap();
        let shifted = text
            .replacen('\n', &format!("\n{pad}"), 1)
            .replace(
                &format!("startxref\n{xref}"),
                &format!("startxref\n{}", xref + pad.len()),
            )
            .into_bytes();
        for (i, data) in [
            text.replace("startxref\n", "startxref\n1").into_bytes(),
            text.replace("%%EOF", "").into_bytes(),
            text.replace("/Length 14", "/Length 99999").into_bytes(),
            [b"junk\n".to_vec(), good].concat(),
            shifted,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(open(&data, &Limits::default()), Ok(()), "{i}");
        }
    }

    /// 直して読める壊れ方と、でたらめに書き換えた物。結果は問わず、落ちないこと。
    #[test]
    fn damaged_files_do_not_panic() {
        let good = valid();
        let text = String::from_utf8(good.clone()).unwrap();
        let mut variants = vec![
            text.replace("startxref\n", "startxref\n1").into_bytes(),
            text.replace("%%EOF", "").into_bytes(),
            text.replace("/Length 14", "/Length 99999").into_bytes(),
            [b"junk\n".to_vec(), good.clone()].concat(),
        ];
        for i in 0..good.len() {
            for byte in [0, b'(', b'<', b'9'] {
                let mut v = good.clone();
                v[i] = byte;
                variants.push(v);
            }
            variants.push(good[..i].to_vec());
        }
        for data in variants {
            let _ = open_lopdf(&data, "", &Limits::default());
            let _ = open_hayro(data, "", &Limits::default());
        }
    }

    /// `data` を展開した長さが `small()` の上限ちょうど（10万）と、1つ超え。
    fn decoded_boundary(filter: &str, ok: &[u8], over: &[u8]) {
        let make = |data: &[u8]| with(stream(filter, data));
        let pdf = open_hayro(make(ok), "", &Limits::default()).unwrap();
        let len = pdf.objects().into_iter().find_map(|o| match o {
            hayro_syntax::object::Object::Stream(s) => Some(s.decoded().unwrap().len()),
            _ => None,
        });
        assert_eq!(len, Some(100_000), "hayro が展開する量");
        boundary(&make(ok), &make(over), &small(), Limit::Stream);
    }

    /// hayro-interpret は /W・/H を /Width・/Height より先に読む。
    #[test]
    fn image_pixels_short_keys_win() {
        let image = |w: u32, h: u32| {
            with(stream(
                &format!("/Subtype /Image /Width 1 /Height 1 /W {w} /H {h}"),
                b"x",
            ))
        };
        boundary(
            &image(8000, 5000),
            &image(40_000_001, 1),
            &Limits::default(),
            Limit::ImagePixels,
        );
    }

    /// 1000 バイトに展開する内容を `n` 回並べた1ページ。
    fn repeated_contents(dict: &str, data: &[u8], n: usize) -> Vec<u8> {
        let refs = "4 0 R ".repeat(n);
        doc_with(
            &format!("<< /Type /Page /Parent 2 0 R /Contents [{refs}] >>"),
            vec![stream(dict, data)],
        )
    }

    #[test]
    fn non_name_f_falls_back_to_filter() {
        let packed = zeros(1000);
        for dict in [
            "/F 0 /Filter /FlateDecode",
            "/F 0 /Filter [/FlateDecode]",
            // 配列の /F より、名前の /Filter が先
            "/F [/ASCIIHexDecode] /Filter /FlateDecode",
        ] {
            // 1本は区切りを入れて 1001 バイト
            let make = |n| repeated_contents(dict, &packed, n);
            boundary(&make(99), &make(100), &small(), Limit::Stream);
        }
    }

    #[test]
    fn ccitt_columns_behind_dp() {
        for keys in [
            "/Filter /CCITTFaxDecode /DP 0 /DecodeParms << /Columns COLS >>",
            "/Filter [/CCITTFaxDecode] /DP 0 /DecodeParms [<< /Columns COLS >>]",
        ] {
            let image = |columns: u32| {
                let keys = keys.replace("COLS", &columns.to_string());
                with(stream(
                    &format!("/Subtype /Image /Width 1 /Height 100 {keys}"),
                    b"x",
                ))
            };
            boundary(
                &image(400_000),
                &image(400_001),
                &Limits::default(),
                Limit::ImagePixels,
            );
        }
    }

    #[test]
    fn ascii85_mid_group_z_is_counted() {
        // 2文字の群（1バイト）の途中の z（4バイト）
        let ok = b"!!z".repeat(20_000);
        let over = [ok.as_slice(), b"!!"].concat();
        decoded_boundary("/Filter /ASCII85Decode", &ok, &over);
    }

    #[test]
    fn ascii85_nul_is_counted() {
        let ok = b"z\0".repeat(25_000);
        let over = [ok.as_slice(), b"!!"].concat();
        decoded_boundary("/Filter /ASCII85Decode", &ok, &over);
        // Hex も NUL は空白
        let ok = [b"00".repeat(100_000), vec![0]].concat();
        let over = [ok.as_slice(), b"00"].concat();
        decoded_boundary("/Filter /ASCIIHexDecode", &ok, &over);
    }

    /// hayro は /Type が /Pages でない節を、/Kids があってもページにする。
    #[test]
    fn page_with_empty_kids_is_measured() {
        let make = |n: usize| {
            let refs = "5 0 R ".repeat(n);
            build(&[
                obj(CATALOG),
                obj("<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>"),
                obj(PAGE),
                obj(&format!(
                    "<< /Type /Page /Parent 2 0 R /Kids [] /Contents [{refs}] >>"
                )),
                stream("", &[b' '; 1000]),
            ])
        };
        boundary(&make(99), &make(100), &small(), Limit::Stream);
    }

    /// `pages` 枚が同じ内容（1000 バイト）を共有する文書。
    fn shared_pages(pages: usize) -> Vec<u8> {
        let kids: String = (0..pages).map(|i| format!("{} 0 R ", i + 4)).collect();
        let mut objects = vec![
            obj(CATALOG),
            obj(&format!("<< /Type /Pages /Kids [{kids}] >>")),
            stream("", &[b' '; 1000]),
        ];
        let page = obj("<< /Type /Page /Parent 2 0 R /Contents 3 0 R >>");
        objects.extend(std::iter::repeat_n(page, pages));
        build(&objects)
    }

    #[test]
    fn shared_page_contents_total() {
        let limits = Limits {
            max_page_contents_bytes: 3000,
            ..Limits::default()
        };
        boundary(&shared_pages(3), &shared_pages(4), &limits, Limit::Total);
    }

    /// 値の数の上限の形。`n` 個の繰り返しを1つの配列に入れる。
    fn array_of(item: &str, n: usize) -> Vec<u8> {
        with(obj(&format!("[{}]", item.repeat(n))))
    }

    #[test]
    fn value_count_bounds_lopdf() {
        // 空白の要らない切れ目、文字列・コメント・見出しのまがい物
        for item in [
            "0 ",
            "1+1",
            ".1.1",
            "0-0",
            "1.-2.3 ",
            "nullnull",
            "null1",
            "truefalse",
            "1 0 R1 0 R",
            "<<>>",
            "<</A<<>>>>",
            "()",
            "<>",
            "/a/b ",
            "[]",
        ] {
            let data = array_of(item, 1000);
            assert!(lopdf_values(&data) > 1000, "{item} が読まれていない");
            assert_bound(&data);
        }
        let zeros = "0 ".repeat(1000);
        let hidden = [
            // 文字列の中の「ストリームの始まり」
            format!("[ (>> stream\n) {zeros} (endstream) ]"),
            format!("[ (1 0 obj << >> stream\n) {zeros} (endstream) ]"),
            // コメントの中
            format!("[ % 1 0 obj << >> stream\n {zeros} %endstream\n ]"),
            format!("[ %(\n (\\) 1 0 obj<<>>stream\n) {zeros} (endstream) ]"),
        ];
        for body in hidden {
            let data = with(obj(&body));
            assert!(lopdf_values(&data) > 1000, "読まれていない");
            assert_bound(&data);
        }
        // 長さが嘘のストリーム（endstream より長い・短い）の後の物
        let after = obj(&format!("[{zeros}]"));
        for length in ["1", "100000", "9 0 R"] {
            let lie = obj(&format!("<< /Length {length} >>\nstream\nxx\nendstream"));
            assert_bound(&doc_with(PAGE, vec![lie, after.clone()]));
        }
        // fuzz の種（crates/ppew-core/fuzz/make_pdf_corpus.py）の残りの形
        assert_bound(&valid());
        assert_bound(&page_tree(70));
        assert_bound(&doc_with(PAGE, vec![obj("5 0 R"), obj("4 0 R")]));
    }

    #[test]
    fn value_limit() {
        let n = scanned_values(&array_of("0 ", 500)).unwrap();
        let limits = Limits {
            max_values: n,
            ..Limits::default()
        };
        assert_eq!(open(&array_of("0 ", 500), &limits), Ok(()));
        // 表示（hayro）は値を作らないので、上限を超えても開く
        let over = array_of("0 ", 501);
        assert_eq!(
            open_lopdf(&over, "", &limits).map(drop),
            Err(OpenError::TooLarge(Limit::Values))
        );
        assert!(open_hayro(over, "", &limits).is_ok());
        // ストリームの本体は数えない
        let data = with(stream("", "0 ".repeat(10_000).as_bytes()));
        assert_eq!(open(&data, &limits), Ok(()));
        // 本体の中に隠した配列は、xref が指せるので数える
        let inner = format!("9 0 obj\n[{}]\nendobj\n", "0 ".repeat(10_000));
        let data = with(stream("", inner.as_bytes()));
        assert_eq!(
            open_lopdf(&data, "", &limits).map(drop),
            Err(OpenError::TooLarge(Limit::Values))
        );
    }

    /// xref がコメントの中の見出しを指すと、lopdf は後ろの同じ配列を何度でも読んで持つ。
    #[test]
    fn overlapping_objects_are_counted() {
        let heads: String = (5..25).map(|n| format!("%{n} 0 obj [\n")).collect();
        let body = format!("[ {heads}{}]", "0 ".repeat(1000));
        let text = String::from_utf8(with(obj(&body))).unwrap();
        let rows: String = (5..25)
            .map(|n| {
                let at = text.find(&format!("%{n} 0 obj")).unwrap() + 1;
                format!("{at:010} 00000 n \n")
            })
            .collect();
        let data = text
            .replacen("trailer", &format!("5 20\n{rows}trailer"), 1)
            .into_bytes();
        assert!(lopdf_values(&data) > 20_000, "重ねて読まれていない");
        let limits = Limits {
            max_values: 5000,
            ..Limits::default()
        };
        assert_eq!(
            open_lopdf(&data, "", &limits).map(drop),
            Err(OpenError::TooLarge(Limit::Values))
        );
    }

    /// 目次が同じ位置を何度も指すオブジェクトストリーム。
    fn repeated_member(times: usize, body: &str) -> Vec<u8> {
        let index: String = (0..times).map(|i| format!("{} 0 ", i + 10)).collect();
        let dict = format!("/Type /ObjStm /N {times} /First {}", index.len());
        with(stream(&dict, format!("{index}{body}").as_bytes()))
    }

    #[test]
    fn object_stream_repeats_are_counted() {
        let body = format!("[{}]", "0 ".repeat(1000));
        let limits = Limits {
            max_values: 50_000,
            ..Limits::default()
        };
        let few = repeated_member(40, &body);
        assert_bound(&few);
        assert_eq!(open(&few, &limits), Ok(()));
        assert_eq!(
            open_lopdf(&repeated_member(50, &body), "", &limits).map(drop),
            Err(OpenError::TooLarge(Limit::Values))
        );
        // 次の位置をまたぐ値は数えられないので開かない
        let dict = "/Type /ObjStm /N 2 /First 10";
        let crossing = with(stream(dict, b"10 0 11 3 [ 0 0 0 ]"));
        assert_eq!(
            open_lopdf(&crossing, "", &Limits::default()).map(drop),
            Err(OpenError::Invalid)
        );
    }

    /// 写しを返さない近道で、読んだ中身が変わらないこと。
    #[test]
    fn counted_load_keeps_objects() {
        let mut doc = lopdf::Document::load_mem(&valid()).unwrap();
        doc.add_object(vec![1.into(), 2.into()]);
        let mut data = Vec::new();
        doc.save_modern(&mut data).unwrap();
        for data in [data, valid(), repeated_member(3, "[1 2]")] {
            let plain = lopdf::Document::load_mem(&data).unwrap();
            let counted = open_lopdf(&data, "", &Limits::default()).unwrap();
            assert_eq!(counted.objects, plain.objects);
        }
    }

    /// 暗号化の有無によらず、見出しが重なって endobj までの写しが膨らむ形は断る。
    #[test]
    fn nested_headers_are_bounded() {
        let data = with(obj(&"9 0 obj ".repeat(1000)));
        let limits = Limits {
            max_input_bytes: 100_000,
            ..Limits::default()
        };
        assert_eq!(open(&data, &limits), Err(OpenError::TooLarge(Limit::Total)));
    }

    /// 上限いっぱいの形ごとのメモリ。1つずつ別のプロセスで測る:
    /// `PPEW_SHAPE=ints /usr/bin/time -l <テストの実行ファイル> --ignored --exact load_security::rss_of_value_shapes --nocapture`
    #[test]
    #[ignore = "メモリの測定"]
    fn rss_of_value_shapes() {
        let name = std::env::var("PPEW_SHAPE").unwrap_or_else(|_| "ints".into());
        let max = Limits::default().max_values;
        // 配列の外の分を残す
        let n = max - 100;
        let keys = |n: usize| {
            let keys: String = (0..n / 2).map(|i| format!("/k{i} 0")).collect();
            format!("<<{keys}>>")
        };
        let in_objstm = |body: String| {
            let dict = "/Type /ObjStm /N 1 /First 5 /Filter /FlateDecode";
            with(stream(dict, &deflate(format!("10 0 {body}").as_bytes())))
        };
        let ints = |n: usize| format!("[{}]", "0 ".repeat(n));
        let data = match name.as_str() {
            "ints" => with(obj(&ints(n))),
            "keys" => with(obj(&keys(n))),
            "dicts" => array_of("<<>>", n / 2),
            "refs" => array_of("1 0 R ", n / 2),
            "small" => array_of("<</A 0>>", n / 4),
            "arrays" => array_of("[0]", n / 2),
            "string" => with(obj(&format!("({})", "a".repeat(100 << 20)))),
            "objstm_ints" => in_objstm(ints(n)),
            "objstm_keys" => in_objstm(keys(n)),
            _ => panic!("知らない形"),
        };
        let started = std::time::Instant::now();
        let doc = open_lopdf(&data, "", &Limits::default());
        println!(
            "{name}: 入力 {} バイト、下見 {:?}、結果 {:?}、{:?}",
            data.len(),
            scanned_values(&data),
            doc.as_ref().map(|_| ()),
            started.elapsed()
        );
    }

    /// `open_hayro` だけを、時間の上限つきで確かめる。
    fn hayro_only(data: Vec<u8>, limits: &Limits) -> Result<(), OpenError> {
        let started = std::time::Instant::now();
        let result = open_hayro(data, "", limits).map(drop);
        assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
        result
    }

    /// hayro は直に書いた辞書もページにする。同じ配列を指す中間の節が並ぶと、掛け算で増える。
    #[test]
    fn inline_kids_do_not_multiply_pages() {
        let nodes = "<< /Type /Pages /Kids 3 0 R >> ".repeat(2000);
        let leaves = format!("[{}]", "<<>> ".repeat(2000));
        let over = Err(OpenError::TooLarge(Limit::Pages));
        for tree in [
            format!("<< /Type /Pages /Kids [{nodes}] >>"),
            // 名前の書き換えと、間のコメント
            format!("<< /Type /Pages /K#69ds %c\n [{nodes}] >>"),
        ] {
            let data = build(&[obj(CATALOG), obj(&tree), obj(&leaves)]);
            assert_eq!(hayro_only(data, &Limits::default()), over);
        }
        // 木の形がオブジェクトストリームの中にあっても同じ
        let members = [format!("<< /Type /Pages /Kids [{nodes}] >>"), leaves];
        let index = format!("2 0 3 {} ", members[0].len() + 1);
        let body = format!("{index}{} {}", members[0], members[1]);
        let dict = format!(
            "/Type /ObjStm /N 2 /First {} /Filter /FlateDecode",
            index.len()
        );
        let mut data = format!("%PDF-1.7\n1 0 obj\n{CATALOG}\nendobj\n4 0 obj\n").into_bytes();
        data.extend(stream(&dict, &deflate(body.as_bytes())));
        data.extend(b"\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF");
        assert_eq!(hayro_only(data, &Limits::default()), over);
    }

    /// 渡す前に測れない形は、lopdf の下見が受け持つ。
    #[test]
    fn unmeasurable_forms_go_through_lopdf() {
        // 間接参照の /Filter（渡す前の展開ができない）
        let indirect =
            |keys: &str, n| doc_with(PAGE, vec![stream(keys, &zeros(n)), obj("/FlateDecode")]);
        for keys in ["/Filter 5 0 R", "/Filter [5 0 R]", "/F#69lter [ 5 0 R ]"] {
            assert_eq!(
                hayro_only(indirect(keys, 200_000), &small()),
                Err(OpenError::TooLarge(Limit::Stream)),
                "{keys}"
            );
        }
        // オブジェクトストリームの累計は、渡す前に数える
        let mut doc = lopdf::Document::load_mem(&valid()).unwrap();
        for _ in 0..200 {
            doc.add_object(lopdf::Object::string_literal("x".repeat(1000)));
        }
        let mut packed = Vec::new();
        doc.save_modern(&mut packed).unwrap();
        let limits = Limits {
            max_objstm_bytes: 100_000,
            ..Limits::default()
        };
        assert_eq!(
            hayro_only(packed.clone(), &limits),
            Err(OpenError::TooLarge(Limit::Total))
        );
        // 暗号化した文書は中身を渡す前に測れないので、lopdf の下見（ここでは値の数）も通る
        let limits = Limits {
            max_values: 10,
            ..Limits::default()
        };
        assert_eq!(
            open_hayro(encrypted(&valid()), "user", &limits).map(drop),
            Err(OpenError::TooLarge(Limit::Values))
        );
    }

    /// hayro がオブジェクトストリームの件数ぶん作る表と、壊れた xref の見出しの表。
    #[test]
    fn hayro_tables_are_bounded() {
        let limits = Limits {
            max_objects: 100,
            ..Limits::default()
        };
        let members = |n: usize| {
            let index: String = (0..n).map(|i| format!("{} {} ", i + 10, i * 2)).collect();
            let dict = format!("/Type /ObjStm /N {n} /First {}", index.len());
            with(stream(
                &dict,
                format!("{index}{}", "0 ".repeat(n)).as_bytes(),
            ))
        };
        assert_eq!(hayro_only(members(100), &limits), Ok(()));
        assert_eq!(
            hayro_only(members(101), &limits),
            Err(OpenError::TooLarge(Limit::Objects))
        );
        let headers = with(stream("", "9 0 obj null endobj\n".repeat(101).as_bytes()));
        assert_eq!(
            hayro_only(headers, &limits),
            Err(OpenError::TooLarge(Limit::Objects))
        );
    }

    /// 開く経路のメモリ。1つずつ別のプロセスで測る（大きさは `PPEW_RSS_MIB`、既定 32）:
    /// `PPEW_SHAPE=array /usr/bin/time -l <テストの実行ファイル> --ignored --exact load_security::rss_of_open_shapes --nocapture`
    #[test]
    #[ignore = "メモリの測定"]
    fn rss_of_open_shapes() {
        let name = std::env::var("PPEW_SHAPE").unwrap_or_else(|_| "array".into());
        let mib: usize = std::env::var("PPEW_RSS_MIB")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(32);
        let size = (mib << 20) - 4096;
        let zeros = || "0 ".repeat(size / 2);
        let keys = || {
            let mut out = String::new();
            let mut i = 0;
            while out.len() < size {
                out += &format!("/{i:x} 0");
                i += 1;
            }
            out
        };
        let page = |extra: String| {
            doc_with(
                &format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] {extra} >>"),
                Vec::new(),
            )
        };
        // 1万ページが同じ Resources を指す
        let shared = |entries: usize| {
            let kids: String = (0..10_000).map(|i| format!("{} 0 R ", i + 4)).collect();
            let fonts: String = (0..entries).map(|i| format!("/F{i} 0 ")).collect();
            let mut objects = vec![
                obj(CATALOG),
                obj(&format!("<< /Type /Pages /Kids [{kids}] >>")),
                obj(&format!("<< /Font << {fonts}>> >>")),
            ];
            let leaf = obj("<< /Type /Page /Parent 2 0 R /Resources 3 0 R >>");
            objects.extend(std::iter::repeat_n(leaf, 10_000));
            build(&objects)
        };
        let data = match name.as_str() {
            "array" => with(obj(&format!("[{}]", zeros()))),
            "page_array" => page(format!("/A [{}]", zeros())),
            "page_keys" => page(keys()),
            "resource_keys" => page(format!("/Resources << /Font << {} >> >>", keys())),
            "object_keys" => with(obj(&format!("<<{}>>", keys()))),
            "shared_resources" => shared(500),
            _ => panic!("知らない形"),
        };
        let input = data.len();
        let started = std::time::Instant::now();
        let result = open_hayro(data, "", &Limits::default()).map(|pdf| pdf.pages().len());
        println!(
            "{name}: 入力 {input} バイト、結果 {result:?}、{:?}",
            started.elapsed()
        );
    }

    /// 手元の PDF を開く時間。`PPEW_PDF=<場所> PPEW_PATH=hayro|lopdf`。名前と中身は出さない。
    #[test]
    #[ignore = "手元の文書の測定"]
    fn time_of_a_local_file() {
        let Ok(path) = std::env::var("PPEW_PDF") else {
            return;
        };
        let data = std::fs::read(path).unwrap();
        let input = data.len();
        let started = std::time::Instant::now();
        let result = if std::env::var("PPEW_PATH").is_ok_and(|p| p == "lopdf") {
            open_lopdf(&data, "", &Limits::default()).map(|d| d.get_pages().len())
        } else {
            open_hayro(data, "", &Limits::default()).map(|pdf| pdf.pages().len())
        };
        println!(
            "入力 {input} バイト、結果 {result:?}、{:?}",
            started.elapsed()
        );
    }

    /// lopdf は短い行を受け付け、小節の件数（ここでは 1）を見ない。
    #[test]
    fn classic_xref_rows_are_counted() {
        let text = String::from_utf8(valid()).unwrap();
        let make = |n: usize, row: &str| {
            let rows = format!("100 1\n{}trailer", row.repeat(n));
            text.replacen("trailer", &rows, 1).into_bytes()
        };
        // もとの表が 5 行。上限は 0 番を含めて 11 行
        let limits = Limits {
            max_objects: 10,
            ..Limits::default()
        };
        for row in ["0 0 f\n", "0 0 n\r", "0 0 f\r\n"] {
            boundary(&make(6, row), &make(7, row), &limits, Limit::Objects);
        }
    }

    /// `len` バイトの 0 に展開する、EarlyChange 0 の LZW（`len` は 99682 以上）。
    fn lzw_zeros(len: usize) -> Vec<u8> {
        let (mut out, mut acc, mut bits, mut size) = (Vec::new(), 0u64, 0, 258usize);
        let mut put = |code: usize, size: usize| {
            let width = match size {
                2048.. => 12,
                1024.. => 11,
                512.. => 10,
                _ => 9,
            };
            acc = acc << width | code as u64;
            bits += width;
            while bits >= 8 {
                bits -= 8;
                out.push((acc >> bits) as u8);
            }
        };
        put(256, size);
        put(0, size);
        // 次に作られる番号を使うと、1 + 2 + … と伸びる
        for _ in 0..445 {
            put(size, size);
            size += 1;
        }
        // 残りは長さ L の項目（番号 256 + L）
        put(256 + len - 446 * 447 / 2, size);
        put(257, size + 1);
        put(0, size);
        out
    }

    /// 他のストリームの中に隠した、番号 9 のオブジェクトストリーム。
    fn hidden_objstm(keys: &str, data: &[u8]) -> Vec<u8> {
        let mut inner = b"9 0 obj\n".to_vec();
        inner.extend(stream(&format!("/Type /ObjStm /N 0 /First 0 {keys}"), data));
        inner.extend(b"\nendobj\n");
        with(stream("", &inner))
    }

    #[test]
    fn hidden_lzw_early_change_array() {
        let (ok, over) = (lzw_zeros(100_000), lzw_zeros(100_001));
        for keys in [
            "/Filter /LZWDecode /DP << /EarlyChange 0 >>",
            "/Filter [/LZWDecode] /DecodeParms [<< /EarlyChange 0 >>]",
            "/F [/LZWDecode] /DP [<< /EarlyChange 0 >>]",
        ] {
            decoded_boundary(keys, &ok, &over);
            let open = |data| open_hayro(hidden_objstm(keys, data), "", &small()).map(drop);
            assert_eq!(open(&ok), Ok(()), "{keys}");
            assert_eq!(
                open(&over),
                Err(OpenError::TooLarge(Limit::Stream)),
                "{keys}"
            );
        }
    }

    #[test]
    fn hidden_mid_predictor() {
        let data = deflate(&zeros(100_000));
        let keys = "/Filter [/FlateDecode /FlateDecode] \
                    /DecodeParms [<< /Predictor 12 /Columns 4 >> null]";
        let file = hidden_objstm(keys, &data);
        assert_eq!(
            open_hayro(file, "", &small()).map(drop),
            Err(OpenError::Invalid)
        );
    }

    #[test]
    fn repeated_leaf_contents_bounded() {
        let array = format!("[{}]", "5 0 R ".repeat(200_000));
        let page = "<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>";
        // 同じ葉を 1 万回
        let same = build(&[
            obj(CATALOG),
            obj(&format!(
                "<< /Type /Pages /Kids [{}] >>",
                "3 0 R ".repeat(10_000)
            )),
            obj(page),
            obj(&array),
            stream("", b""),
        ]);
        // 別々の葉 1 万枚が同じ配列を指す
        let kids: String = (0..10_000).map(|i| format!("{} 0 R ", i + 6)).collect();
        let mut objects = vec![
            obj(CATALOG),
            obj(&format!("<< /Type /Pages /Kids [{kids}] >>")),
            obj(PAGE),
            obj(&array),
            stream("", b""),
        ];
        objects.extend(std::iter::repeat_n(obj(page), 10_000));
        // 同じ葉は hayro も1回だけ持つ。別々の葉は区切りだけで 20 億バイトになる
        let over = Err(OpenError::TooLarge(Limit::Total));
        for (data, expected) in [(same, Ok(())), (build(&objects), over)] {
            let started = std::time::Instant::now();
            let limits = Limits {
                max_values: usize::MAX,
                ..Limits::default()
            };
            assert_eq!(open(&data, &limits), expected);
            // たどり直すと 20 億回になり、この時間では終わらない
            assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
        }
    }

    #[test]
    fn jpx_header_pixels() {
        let be =
            |values: &[u32]| -> Vec<u8> { values.iter().flat_map(|v| v.to_be_bytes()).collect() };
        // 素のコードストリーム: SOC SIZ Lsiz Rsiz Xsiz Ysiz XOsiz YOsiz
        let siz = |w: u32, h: u32| {
            let head = [0xFF, 0x4F, 0xFF, 0x51, 0, 41, 0, 0];
            [&head[..], &be(&[w + 7, h + 9, 7, 9])].concat()
        };
        let boxed =
            |kind: &[u8], body: &[u8]| [&be(&[body.len() as u32 + 8])[..], kind, body].concat();
        let jp2 = |boxes: Vec<u8>| {
            let head = [
                boxed(b"jP  ", &[0x0D, 0x0A, 0x87, 0x0A]),
                boxed(b"ftyp", b"jp2 \0\0\0\0jp2 "),
            ];
            [head.concat(), boxes].concat()
        };
        // ihdr は高さが先
        let ihdr = |w: u32, h: u32| jp2(boxed(b"jp2h", &boxed(b"ihdr", &be(&[h, w]))));
        let jp2c = |w, h| jp2(boxed(b"jp2c", &siz(w, h)));
        // 長さ 0（残り全部）と 1（64 bit）の箱
        let to_end = |w, h| jp2([&be(&[0])[..], b"jp2c", &siz(w, h)].concat());
        let long = |w, h| jp2([&be(&[1])[..], b"jp2c", &be(&[0, 40]), &siz(w, h)].concat());
        let image = |data: Vec<u8>, filter: &str| {
            let dict = format!("/Subtype /Image /Width 1 /Height 1 {filter}");
            with(stream(&dict, &data))
        };
        let headers: [&dyn Fn(u32, u32) -> Vec<u8>; 5] = [&siz, &ihdr, &jp2c, &to_end, &long];
        for header in headers {
            boundary(
                &image(header(8000, 5000), "/Filter /JPXDecode"),
                &image(header(40_000_001, 1), "/Filter /JPXDecode"),
                &Limits::default(),
                Limit::ImagePixels,
            );
        }
        // 圧縮の中の JPX
        let packed = |w| deflate(&[siz(w, 1), vec![0; 200]].concat());
        let filters = "/Filter [/FlateDecode /JPXDecode]";
        boundary(
            &image(packed(40_000_000), filters),
            &image(packed(40_000_001), filters),
            &Limits::default(),
            Limit::ImagePixels,
        );
        // 圧縮した中身に偶然出る同じ並びは、見出しではない
        let body = [siz(10, 10), siz(60_000, 60_000), b"ihdr".repeat(4)].concat();
        for data in [body.clone(), jp2(boxed(b"jp2c", &body))] {
            let file = image(data, "/Filter /JPXDecode");
            assert_eq!(open(&file, &Limits::default()), Ok(()));
        }
    }

    #[test]
    fn stream_dictionaries_count_toward_nesting() {
        // 辞書は流れの見出し1段 + 配列 n 段
        let nested = |n: usize| {
            with(stream(
                &format!("/A {}{}", "[".repeat(n), "]".repeat(n)),
                b"x",
            ))
        };
        boundary(&nested(63), &nested(64), &Limits::default(), Limit::Nesting);
    }

    /// 節は枚数に入れない。根は /Type が無くても、途中は /Type /Pages なら節。
    #[test]
    fn page_tree_nodes_are_not_pages() {
        let limits = Limits {
            max_pages: 1,
            ..Limits::default()
        };
        let no_type = build(&[obj(CATALOG), obj("<< /Kids [3 0 R] /Count 1 >>"), obj(PAGE)]);
        assert_eq!(open(&no_type, &limits), Ok(()));
        let middle = build(&[
            obj(CATALOG),
            obj("<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj("<< /Type /Pages /Parent 2 0 R /Kids [4 0 R] /Count 1 >>"),
            obj("<< /Type /Page /Parent 3 0 R /MediaBox [0 0 100 100] >>"),
        ]);
        assert_eq!(open(&middle, &limits), Ok(()));
        // /Kids を持っても /Type /Pages でなければページ
        let page_with_kids = build(&[
            obj(CATALOG),
            obj("<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>"),
            obj(PAGE),
            obj("<< /Type /Page /Parent 2 0 R /Kids [] >>"),
        ]);
        assert_eq!(
            open(&page_with_kids, &limits),
            Err(OpenError::TooLarge(Limit::Pages))
        );
    }

    fn replace(data: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
        let at = data.windows(from.len()).rposition(|w| w == from).unwrap();
        [&data[..at], to, &data[at + from.len()..]].concat()
    }

    /// 鍵のない読み込みで `Password` になること（lopdf・hayro とも）。
    fn locked(data: &[u8]) {
        let limits = Limits::default();
        let a = open_lopdf(data, "", &limits).map(drop);
        let b = open_hayro(data.to_vec(), "", &limits).map(drop);
        assert_eq!((a, b), (Err(OpenError::Password), Err(OpenError::Password)));
    }

    /// `/Encrypt` の隠し方（名前の #xx・xref ストリーム・追記）で、下見をすり抜けて hayro に届かない。
    #[test]
    fn encrypt_cannot_hide_from_the_scan() {
        let data = encrypted(&valid());
        locked(&data);
        locked(&replace(&data, b"/Encrypt", b"/Encr#79pt"));
        // xref ストリームの trailer
        let modern = encrypted_with(&valid(), true);
        assert!(modern.windows(5).any(|w| w == b"/XRef"));
        locked(&modern);
        // 追記の trailer にだけ /Encrypt がある（元の trailer は別名にする）
        let hidden = replace(&data, b"/Encrypt", b"/Xncrypt");
        let encrypt = String::from_utf8_lossy(&data);
        let n = encrypt.rsplit("/Encrypt ").next().unwrap();
        let n: String = n.chars().take_while(char::is_ascii_digit).collect();
        let prev = String::from_utf8_lossy(&hidden)
            .rfind("startxref\n")
            .unwrap();
        let prev: usize = String::from_utf8_lossy(&hidden)[prev + 10..]
            .lines()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let mut update = hidden;
        let xref = update.len();
        update.extend(
            format!(
                "xref\n0 1\n0000000000 65535 f \ntrailer\n<< /Size 20 /Root 1 0 R /Encrypt {n} 0 R \
                 /Prev {prev} /ID [(0123456789abcdef) (0123456789abcdef)] >>\nstartxref\n{xref}\n%%EOF\n"
            )
            .bytes(),
        );
        locked(&update);
    }

    /// 相互参照ストリームの後ろに、endstream の無い圧縮したオブジェクトストリーム（中は `n` 個の値の配列）を置く。
    /// 最後の endstream より先なので、`raw` は切って展開しない。
    fn unterminated_objstm(n: usize, terminated: bool) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (i, body) in [CATALOG, ONE_PAGE, PAGE].iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).bytes());
        }
        let content = deflate(format!("6 0 [{}]", "0 ".repeat(n)).as_bytes());
        let xref_at = out.len();
        let head = "5 0 obj\n<< /Type /XRef /Size 7 /W [1 4 2] /Root 1 0 R /Length 49 >>\nstream\n";
        let tail = "\nendstream\nendobj\n";
        let objstm_at = xref_at + head.len() + 49 + tail.len();
        let entry = |t: u8, a: usize, b: u16| {
            let mut e = vec![t];
            e.extend((a as u32).to_be_bytes());
            e.extend(b.to_be_bytes());
            e
        };
        let mut table = entry(0, 0, 65535);
        for o in offsets.iter().copied().chain([objstm_at, xref_at]) {
            table.extend(entry(1, o, 0));
        }
        table.extend(entry(2, 4, 0));
        out.extend(head.bytes());
        out.extend(table);
        out.extend(tail.bytes());
        out.extend(
            format!(
                "4 0 obj\n<< /Type /ObjStm /N 1 /First 4 /Filter /FlateDecode /Length {} >>\nstream\n",
                content.len()
            )
            .bytes(),
        );
        out.extend(content);
        out.extend(b"\n");
        if terminated {
            out.extend(b"endstream\n");
        }
        out.extend(b"endobj\nstartxref\n");
        out.extend(format!("{xref_at}\n%%EOF\n").bytes());
        out
    }

    /// 最後の endstream より先を `raw` が切っても、lopdf も endstream の無いオブジェクトストリームを
    /// 読まない（相互参照が正しくても、壊れて作り直すときも）ので、値の数の上限をすり抜けない。
    #[test]
    fn lopdf_cannot_read_an_unterminated_object_stream() {
        let broken = |mut data: Vec<u8>| {
            let at = data.windows(10).rposition(|w| w == b"startxref\n").unwrap();
            data.truncate(at + 10);
            data.extend(b"7\n%%EOF\n");
            data
        };
        let limits = Limits {
            max_values: 100,
            ..Limits::default()
        };
        for rebuilt in [false, true] {
            let make = |terminated| {
                let data = unterminated_objstm(1000, terminated);
                if rebuilt { broken(data) } else { data }
            };
            // 比べる対象: endstream があれば中の値が数えられて断る（ちょうど・1つ超え）
            let closed = make(true);
            let doc = lopdf::Document::load_mem(&closed).unwrap();
            assert!(doc.objects.contains_key(&(6, 0)), "{rebuilt}");
            assert_eq!(
                open_lopdf(&closed, "", &limits).map(drop),
                Err(OpenError::TooLarge(Limit::Values))
            );
            let at = |max_values| Limits {
                max_values,
                ..Limits::default()
            };
            let opens = |n| open_lopdf(&closed, "", &at(n)).map(drop);
            // 開ける最小の上限（読んだ実数も数えるので、下見の数より大きい）
            let exact = (101..20_000).find(|&n| opens(n).is_ok()).unwrap();
            assert!(exact >= 1000, "{exact}");
            assert_eq!(opens(exact - 1), Err(OpenError::TooLarge(Limit::Values)));
            // endstream が無ければ lopdf は読まない（中身の 6 番どころか 4 番も無い）
            let open_ended = make(false);
            let doc = lopdf::Document::load_mem(&open_ended).unwrap();
            assert!(!doc.objects.contains_key(&(4, 0)), "{rebuilt}");
            assert!(!doc.objects.contains_key(&(6, 0)), "{rebuilt}");
            assert_eq!(open_lopdf(&open_ended, "", &limits).map(drop), Ok(()));
        }
    }

    #[test]
    fn jbig2_header_pixels() {
        let be = |v: u32| v.to_be_bytes();
        // セグメント: 番号・種類・参照なし・ページ 1・長さ・中身
        let segment = |number: u32, kind: u8, length: u32, body: &[u8]| {
            [&be(number)[..], &[kind, 0, 1], &be(length), body].concat()
        };
        let sized = |number, kind, w: u32, h: u32| {
            let body = [&be(w)[..], &be(h), &[0; 11]].concat();
            segment(number, kind, 19, &body)
        };
        let page = |w, h| sized(1, 48, w, h);
        // 高さ未定は、帯の終わり（最後の行の番号）で決まる
        let striped = |w, h: u32| [page(w, u32::MAX), segment(2, 50, 4, &be(h - 1))].concat();
        // 長さ未定の領域（MMR、終わりの印 00 00 と行数）の後ろのページ情報。見出しの高さは未定の値
        let after_unknown = |w, h| {
            let mut body = [&be(2)[..], &be(u32::MAX), &[0; 9], &[1, 0, 0]].concat();
            body.extend(be(1));
            [segment(0, 38, u32::MAX, &body), page(w, h)].concat()
        };
        // ページは小さく、領域だけが大きい
        let region = |w, h| [page(1, 1), sized(2, 36, w, h)].concat();
        let image = |data: &[u8], filter: &str| {
            let dict = format!("/Subtype /Image /Width 1 /Height 1 {filter}");
            with(stream(&dict, data))
        };
        let headers: [&dyn Fn(u32, u32) -> Vec<u8>; 4] = [&page, &striped, &after_unknown, &region];
        for header in headers {
            boundary(
                &image(&header(8000, 5000), "/Filter /JBIG2Decode"),
                &image(&header(40_000_001, 1), "/Filter /JBIG2Decode"),
                &Limits::default(),
                Limit::ImagePixels,
            );
        }
        let filters = "/Filter [/FlateDecode /JBIG2Decode]";
        let packed = |w| deflate(&[page(w, 1), vec![0; 200]].concat());
        boundary(
            &image(&packed(40_000_000), filters),
            &image(&packed(40_000_001), filters),
            &Limits::default(),
            Limit::ImagePixels,
        );
    }

    /// 呼ぶ回数ぶんの内容を数える（呼び出し1回は最低 1024）。名前の `#xx` とコメントも同じに読む。
    #[test]
    fn form_calls_are_multiplied() {
        let content: &[u8] = b"/#4E Do /N %c\n Do";
        let data = doc_with(
            PAGE,
            vec![
                stream(
                    "/Subtype /Form /Resources << /XObject << /N 5 0 R >> >>",
                    content,
                ),
                stream("/Subtype /Form", b"f"),
            ],
        );
        let work = content.len() + 2 * 1024;
        let limits = |max_stream_bytes| Limits {
            max_stream_bytes,
            ..Limits::default()
        };
        assert_eq!(open(&data, &limits(work)), Ok(()));
        assert_eq!(
            open(&data, &limits(work - 1)),
            Err(OpenError::TooLarge(Limit::Total))
        );
    }

    /// /Resources の無いフォームは呼び出し元の名前を引くので、自分を何度も呼べる。描かずに断る。
    #[test]
    fn form_without_resources_may_not_invoke() {
        let data = doc_with(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 5 0 R \
             /Resources << /XObject << /X 4 0 R >> >> >>",
            vec![
                stream("/Subtype /Form /BBox [0 0 1 1]", b"/X Do /X Do"),
                stream("", b"/X Do"),
            ],
        );
        assert_eq!(
            open(&data, &Limits::default()),
            Err(OpenError::TooLarge(Limit::FormDepth))
        );
    }
}

/// 中身の無い中間の節を何度も指すページの木は開ける（実在の PDF にある）。
#[test]
fn repeated_empty_page_node_opens() {
    use lopdf::{Document, Object, dictionary};
    let mut doc = Document::with_version("1.7");
    let pages = doc.new_object_id();
    let page = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages });
    let empty = doc.add_object(
        dictionary! { "Type" => "Pages", "Parent" => pages, "Count" => 0, "Kids" => Vec::<Object>::new() },
    );
    doc.objects.insert(
        pages,
        Object::Dictionary(dictionary! {
            "Type" => "Pages", "Count" => 1,
            "Kids" => vec![page.into(), empty.into(), empty.into()],
        }),
    );
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", root);
    let mut data = Vec::new();
    doc.save_to(&mut data).unwrap();
    let limits = ppew_pdfcore::load::Limits::default();
    ppew_pdfcore::load::open_lopdf(&data, "", &limits).unwrap();
    let pdf = ppew_pdfcore::load::open_hayro(data, "", &limits).unwrap();
    assert_eq!(pdf.pages().len(), 1);
}

/// 同じページを2回指す文書は2回とも表示し、後ろのページの番号が保存する側とずれない。
#[test]
fn shared_page_is_shown_twice_and_edits_hit_the_right_page() {
    use lopdf::{Document, Object, dictionary};
    use ppew_pdfcore::load::{Limits, open_hayro, open_lopdf};
    use ppew_pdfcore::save::{Annotation, AnnotationKind, append_annotation};
    let mut doc = Document::with_version("1.7");
    let pages = doc.new_object_id();
    let mut page = |width: i64| {
        doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages,
            "MediaBox" => vec![0.into(), 0.into(), width.into(), 100.into()],
        })
    };
    let (a, b, c) = (page(101), page(102), page(103));
    doc.objects.insert(
        pages,
        Object::Dictionary(dictionary! {
            "Type" => "Pages", "Count" => 4,
            "Kids" => vec![a.into(), b.into(), a.into(), c.into()],
        }),
    );
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", root);
    let mut data = Vec::new();
    doc.save_to(&mut data).unwrap();
    let limits = Limits::default();
    let widths = |data: &[u8]| -> Vec<u32> {
        let pdf = open_hayro(data.to_vec(), "", &limits).unwrap();
        pdf.pages()
            .iter()
            .map(|p| p.render_dimensions().0 as u32)
            .collect()
    };
    assert_eq!(widths(&data), [101, 102, 101, 103]);
    let note = Annotation {
        kind: AnnotationKind::Note,
        page: 3,
        rect: [10.0, 10.0, 30.0, 30.0],
        contents: "memo".into(),
        color: [1.0, 1.0, 0.0],
        ..Default::default()
    };
    let saved = append_annotation(&data, &note, &limits).unwrap();
    assert_eq!(widths(&saved), [101, 102, 101, 103]);
    let doc = open_lopdf(&saved, "", &limits).unwrap();
    let annotated: Vec<bool> = doc
        .page_iter()
        .map(|id| doc.get_dictionary(id).unwrap().has(b"Annots"))
        .collect();
    assert_eq!(annotated, [false, false, false, true]);
}

#[path = "fixtures.rs"]
#[allow(dead_code, clippy::disallowed_methods)]
mod fx;

/// 大きい添付があっても本文は開く（添付は取り出すまで展開しない）。添付でない物は今までどおり断る。
#[test]
fn a_big_attachment_does_not_keep_the_document_closed() {
    use ppew_pdfcore::load::{Limit, Limits, OpenError, open_hayro, open_lopdf};

    let limits = Limits {
        max_stream_bytes: 100_000,
        ..Limits::default()
    };
    let with = |kind: &str| {
        let mut doc = lopdf::Document::load_mem(&fx::text_en()).unwrap();
        let mut dict = lopdf::Dictionary::new();
        dict.set("Type", kind);
        doc.add_object(lopdf::Stream::new(dict, vec![b'a'; 200_000]));
        let mut data = Vec::new();
        doc.save_to(&mut data).unwrap();
        data
    };
    let ok = with("EmbeddedFile");
    open_hayro(ok.clone(), "", &limits).map(drop).unwrap();
    open_lopdf(&ok, "", &limits).map(drop).unwrap();
    let no = with("Other");
    let expected = Err(OpenError::TooLarge(Limit::Stream));
    assert_eq!(open_hayro(no.clone(), "", &limits).map(drop), expected);
    assert_eq!(open_lopdf(&no, "", &limits).map(drop), expected);
}

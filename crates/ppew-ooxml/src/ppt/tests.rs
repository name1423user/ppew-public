//! .ppt のレコードの読み取り。ストリームをテストの中で組み立てる（リポジトリに .ppt を入れずに済む分）。

use super::*;

fn rec(ver: u16, inst: u16, ty: u16, body: &[u8]) -> Vec<u8> {
    let mut v = (ver | (inst << 4)).to_le_bytes().to_vec();
    v.extend(ty.to_le_bytes());
    v.extend((body.len() as u32).to_le_bytes());
    v.extend(body);
    v
}

fn cont(ty: u16, children: &[Vec<u8>]) -> Vec<u8> {
    rec(0xF, 0, ty, &children.concat())
}

fn le32(vals: &[u32]) -> Vec<u8> {
    vals.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn fopt(props: &[(u16, u32)]) -> Vec<u8> {
    let body: Vec<u8> = props
        .iter()
        .flat_map(|(id, v)| {
            let mut b = id.to_le_bytes().to_vec();
            b.extend(v.to_le_bytes());
            b
        })
        .collect();
    rec(3, props.len() as u16, RT_FOPT, &body)
}

fn sp(spt: u16, id: u32, flags: u32, extra: &[Vec<u8>]) -> Vec<u8> {
    let mut children = vec![rec(2, spt, RT_FSP, &le32(&[id, flags]))];
    children.extend_from_slice(extra);
    cont(RT_SP_CONTAINER, &children)
}

fn anchor(l: i16, t: i16, r: i16, b: i16) -> Vec<u8> {
    let body: Vec<u8> = [t, l, r, b].iter().flat_map(|v| v.to_le_bytes()).collect();
    rec(0, 0, RT_CLIENT_ANCHOR, &body)
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
}

/// スライド1枚（四角形・文字・グループ）の最小のストリームと Current User。
fn sample(shapes: Vec<Vec<u8>>) -> (Vec<u8>, Vec<u8>) {
    let mut group = vec![sp(0, 1, FSP_GROUP | FSP_PATRIARCH, &[])];
    group.extend(shapes);
    let slide = cont(
        RT_SLIDE,
        &[
            rec(2, 0, RT_SLIDE_ATOM, &[0; 24]),
            rec(
                0,
                0,
                RT_SLIDE_SHOW_INFO,
                &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 0],
            ),
            cont(
                RT_PP_DRAWING,
                &[cont(
                    RT_DG_CONTAINER,
                    &[
                        cont(RT_SPGR_CONTAINER, &group),
                        sp(
                            1,
                            2,
                            FSP_BACKGROUND,
                            &[fopt(&[(0x0181, 0x0000_33CC), (0x01BF, 0x0010_0010)])],
                        ),
                    ],
                )],
            ),
        ],
    );
    let document = cont(
        RT_DOCUMENT,
        &[
            rec(1, 0, RT_DOCUMENT_ATOM, &le32(&[5760, 3240])),
            cont(
                RT_SLIDE_LIST_WITH_TEXT,
                &[
                    rec(0, 0, RT_SLIDE_PERSIST_ATOM, &le32(&[2, 0, 1, 256, 0])),
                    rec(0, 0, RT_TEXT_HEADER, &le32(&[0])),
                    rec(0, 0, RT_TEXT_CHARS, &utf16("参照の文字")),
                ],
            ),
        ],
    );
    let mut stream = Vec::new();
    let doc_off = stream.len() as u32;
    stream.extend(document);
    let slide_off = stream.len() as u32;
    stream.extend(slide);
    let dir_off = stream.len() as u32;
    stream.extend(rec(
        0,
        0,
        RT_PERSIST_DIRECTORY,
        &le32(&[1 | (2 << 20), doc_off, slide_off]),
    ));
    let edit_off = stream.len() as u32;
    stream.extend(rec(0, 0, RT_USER_EDIT, &le32(&[256, 0, 0, dir_off, 1, 2])));
    let mut cu = rec(0, 0, 0x0FF6, &le32(&[20, 0xE391_C05F, edit_off]));
    cu.extend([0; 8]);
    (stream, cu)
}

fn basic_shapes() -> Vec<Vec<u8>> {
    vec![
        // 赤い楕円（スキームの色ではない RGB）、線なし
        sp(
            3,
            10,
            0,
            &[
                fopt(&[(0x0181, 0x0000_00FF), (0x01FF, 0x0008_0000)]),
                anchor(576, 288, 1152, 864),
            ],
        ),
        // テキストボックス（文字は SlideListWithText を参照）
        sp(
            202,
            11,
            0,
            &[
                anchor(0, 0, 2880, 576),
                cont(
                    RT_CLIENT_TEXTBOX,
                    &[rec(0, 0, RT_OUTLINE_TEXT_REF, &le32(&[0]))],
                ),
            ],
        ),
        // グループ（子は ChildAnchor）
        cont(
            RT_SPGR_CONTAINER,
            &[
                sp(
                    0,
                    20,
                    FSP_GROUP,
                    &[
                        rec(1, 0, RT_FSPGR, &le32(&[0, 0, 100, 100])),
                        anchor(0, 1440, 576, 2016),
                    ],
                ),
                sp(
                    1,
                    21,
                    0x2,
                    &[
                        rec(0, 0, RT_CHILD_ANCHOR, &le32(&[0, 0, 50, 50])),
                        cont(
                            RT_CLIENT_TEXTBOX,
                            &[
                                rec(0, 0, RT_TEXT_HEADER, &le32(&[4])),
                                rec(0, 0, RT_TEXT_BYTES, b"ab\rcd\x0be"),
                            ],
                        ),
                    ],
                ),
            ],
        ),
    ]
}

#[test]
fn reads_size_shapes_and_text() {
    let (stream, cu) = sample(basic_shapes());
    let p = build(&stream, Some(&cu), None).unwrap(); // allow-compliance
    assert_eq!(p.slide_size, (Emu(9_144_000), Emu(5_143_500)));
    assert_eq!(p.slides.len(), 1);
    let s = &p.slides[0];
    assert!(s.hidden);
    assert_eq!(s.background, Some(Fill::Solid(Color::rgb(0xCC, 0x33, 0))));
    assert_eq!(s.shapes.len(), 3);

    let ellipse = &s.shapes[0];
    assert_eq!(
        ellipse.transform.rect,
        Rect {
            x: Emu(914_400),
            y: Emu(457_200),
            width: Emu(914_400),
            height: Emu(914_400)
        }
    );
    let ShapeKind::Geometry(g) = &ellipse.kind else {
        panic!("楕円が図形になっていない")
    };
    assert_eq!(g.preset.as_deref(), Some("ellipse"));
    assert_eq!(g.fill, Some(Fill::Solid(Color::rgb(255, 0, 0))));
    assert!(g.line.is_none());

    let ShapeKind::Geometry(tb) = &s.shapes[1].kind else {
        panic!("テキストボックスが図形になっていない")
    };
    assert!(tb.fill.is_none() && tb.line.is_none());
    let body = tb.text.as_ref().unwrap(); // allow-compliance
    assert_eq!(body.paragraphs[0].runs[0].text, "参照の文字");
    assert_eq!(body.paragraphs[0].runs[0].props.size, 4400);

    let ShapeKind::Group {
        child_rect,
        children,
    } = &s.shapes[2].kind
    else {
        panic!("グループになっていない")
    };
    assert_eq!(child_rect.width, Emu(158_750));
    assert_eq!(children[0].transform.rect.width, Emu(79_375));
    let ShapeKind::Geometry(cg) = &children[0].kind else {
        panic!()
    };
    let paras = &cg.text.as_ref().unwrap().paragraphs; // allow-compliance
    assert_eq!(paras.len(), 2);
    assert_eq!(paras[1].runs[0].text, "cd\ne");
}

#[test]
fn falls_back_without_current_user() {
    let (stream, _) = sample(basic_shapes());
    let p = build(&stream, None, None).unwrap(); // allow-compliance
    assert_eq!(p.slides[0].shapes.len(), 3);
}

#[test]
fn rotated_90_swaps_anchor() {
    let shape = sp(
        1,
        10,
        0,
        &[
            fopt(&[(0x0004, 90 << 16)]),
            anchor(0, 0, 576, 1152), // 縦長で保存 → 横長の図形
        ],
    );
    let (stream, cu) = sample(vec![shape]);
    let p = build(&stream, Some(&cu), None).unwrap(); // allow-compliance
    let t = p.slides[0].shapes[0].transform;
    assert_eq!(t.rotation, 5_400_000);
    assert_eq!(
        (t.rect.width, t.rect.height),
        (Emu(1_828_800), Emu(914_400))
    );
    assert_eq!((t.rect.x, t.rect.y), (Emu(-457_200), Emu(457_200)));
}

#[test]
fn master_units_round_half_away() {
    assert_eq!(master_to_emu(1), Emu(1588));
    assert_eq!(master_to_emu(-1), Emu(-1588));
    assert_eq!(master_to_emu(576), Emu(914_400));
    assert_eq!(master_to_emu(i64::MAX), master_to_emu(i64::MAX)); // あふれない
}

/// 壊れたストリーム: どこで切っても、どのバイトを変えても落ちない（AC-028）。
#[test]
fn truncated_and_corrupted_streams_do_not_panic() {
    let (stream, cu) = sample(basic_shapes());
    for n in 0..stream.len() {
        let _ = build(&stream[..n], Some(&cu), None);
    }
    for i in 0..stream.len() {
        for v in [0x00, 0xFF, 0x7F, 0x0F] {
            let mut s = stream.clone();
            s[i] = v;
            let _ = build(&s, Some(&cu), None);
            let _ = build(&s, None, None);
        }
    }
}

#[test]
fn cyclic_edit_chain_terminates() {
    let (mut stream, cu) = sample(basic_shapes());
    // UserEditAtom の offsetLastEdit を自分自身に向ける
    let edit_off = u32_at(&cu, 16).unwrap() as usize; // allow-compliance
    let self_off = (edit_off as u32).to_le_bytes();
    stream[edit_off + 8 + 8..edit_off + 8 + 12].copy_from_slice(&self_off);
    assert!(build(&stream, Some(&cu), None).is_ok());
}

#[test]
fn deep_groups_are_bounded() {
    let mut g = sp(
        1,
        99,
        0,
        &[rec(0, 0, RT_CHILD_ANCHOR, &le32(&[0, 0, 1, 1]))],
    );
    for _ in 0..500 {
        g = cont(
            RT_SPGR_CONTAINER,
            &[
                sp(
                    0,
                    1,
                    FSP_GROUP,
                    &[rec(0, 0, RT_CHILD_ANCHOR, &le32(&[0, 0, 1, 1]))],
                ),
                g,
            ],
        );
    }
    let (stream, cu) = sample(vec![g]);
    assert!(build(&stream, Some(&cu), None).is_ok());
}

#[test]
fn not_a_ppt_is_an_error() {
    for bytes in [
        &b""[..],
        b"PK\x03\x04 not ole",
        &[0xD0, 0xCF, 0x11, 0xE0, 0, 0],
    ] {
        let e = load_ppt(bytes).unwrap_err();
        assert!(matches!(e, LoadError::Legacy(_)), "{e:?}");
    }
}

// ---- 対応表と小さな関数 ----

#[test]
fn preset_names() {
    let table = [
        (1, "rect"),
        (2, "roundRect"),
        (3, "ellipse"),
        (4, "diamond"),
        (5, "triangle"),
        (6, "rtTriangle"),
        (7, "parallelogram"),
        (8, "trapezoid"),
        (9, "hexagon"),
        (10, "octagon"),
        (11, "plus"),
        (12, "star5"),
        (13, "rightArrow"),
        (15, "homePlate"),
        (16, "cube"),
        (20, "line"),
        (32, "line"),
        (56, "pentagon"),
        (66, "leftArrow"),
        (67, "downArrow"),
        (68, "upArrow"),
    ];
    for (spt, name) in table {
        assert_eq!(preset(spt), name, "{spt}");
    }
}

fn raw_with(props: &[(u16, u32)]) -> RawShape {
    RawShape {
        props: props.iter().copied().collect(),
        anchor: Some([0, 0, 576, 576]),
        ..RawShape::default()
    }
}

#[test]
fn colors_flags_fill_and_line() {
    let scheme = [Color::rgb(9, 9, 9); 8];
    let mut scheme2 = scheme;
    scheme2[3] = Color::rgb(1, 2, 3);
    assert_eq!(color(0x0800_0003, &scheme2), Some(Color::rgb(1, 2, 3)));
    assert_eq!(
        color(0x0033_2211, &scheme),
        Some(Color::rgb(0x11, 0x22, 0x33))
    );
    // use の旗が無ければ値は無効
    assert_eq!(flag(&raw_with(&[(0x01BF, 0x10)]), 0x01BF, 0x10), None);
    assert_eq!(
        flag(&raw_with(&[(0x01BF, 0x10_0000)]), 0x01BF, 0x10),
        Some(false)
    );
    let f = fill(&raw_with(&[(0x0182, 32_768)]), &scheme, true);
    assert_eq!(
        f,
        Some(Fill::Solid(Color {
            a: 127,
            ..Color::WHITE
        }))
    );
    assert_eq!(
        line(&raw_with(&[]), &scheme, true),
        Some(Line {
            dash: Default::default(),
            color: Color::BLACK,
            width: Emu(9525)
        })
    );
}

#[test]
fn flips_follow_shape_flags() {
    let mut raw = raw_with(&[]);
    raw.flags = FSP_FLIP_H;
    let t = transform(&raw).unwrap(); // allow-compliance
    assert!(t.flip_h && !t.flip_v);
    raw.flags = FSP_FLIP_V;
    let t = transform(&raw).unwrap(); // allow-compliance
    assert!(!t.flip_h && t.flip_v);
}

fn with_loader<R>(images: &[PptImage], f: impl FnOnce(&Loader<'_>, &mut SlideCtx<'_>) -> R) -> R {
    let budget = Budget::new(MAX_RECORDS);
    let loader = Loader {
        budget: &budget,
        images,
        image_cache: RefCell::default(),
        fonts: RefCell::default(),
        shape_count: RefCell::new(0),
    };
    let mut ctx = SlideCtx {
        scheme: DEFAULT_SCHEME,
        outline: &[],
        pool: Vec::new(),
    };
    f(&loader, &mut ctx)
}

#[test]
fn skips_deleted_background_and_patriarch_shapes() {
    with_loader(&[], |l, ctx| {
        for flags in [FSP_DELETED, FSP_BACKGROUND, FSP_PATRIARCH, FSP_GROUP] {
            let mut raw = raw_with(&[]);
            raw.spt = 1;
            raw.flags = flags;
            assert!(l.shape(raw, ctx, false).is_none(), "{flags:#x}");
        }
    });
}

#[test]
fn shape_lines_and_filled_freeform() {
    with_loader(&[], |l, ctx| {
        let mut raw = raw_with(&[(0x01FF, 0x0008_0008)]);
        raw.spt = 1;
        let Some(ShapeKind::Geometry(g)) = l.shape(raw, ctx, false).map(|s| s.kind) else {
            panic!("図形になっていない")
        };
        assert!(g.line.is_some());
        // 塗りのある自由形状は四角形で代用して残す
        let mut raw = raw_with(&[(0x0181, 0x0000_00FF)]);
        raw.spt = 0;
        assert!(l.shape(raw, ctx, false).is_some());
    });
}

#[test]
fn picture_crop_in_thousandths_of_percent() {
    let img = PptImage {
        format: office_oxide::cfb::blip::BlipFormat::Png,
        data: vec![1, 2, 3],
        index: 0,
    };
    with_loader(std::slice::from_ref(&img), |l, ctx| {
        let raw = raw_with(&[(0x0104, 1), (0x0100, 32_768), (0x0102, 6_554)]);
        let Some(ShapeKind::Picture(p)) = l.shape(raw, ctx, false).map(|s| s.kind) else {
            panic!("画像になっていない")
        };
        assert_eq!(p.crop, [10_000, 50_000, 0, 0]);
    });
}

// ---- マスター・色の組・背景・ストリームの辿り方 ----

/// 永続 ID 1 からの順に `objects` を置き、UserEdit（文書は `doc_id`）と Current User を付ける。
fn deck(objects: &[Vec<u8>], doc_id: u32, dir_runs: Option<Vec<u32>>) -> (Vec<u8>, Vec<u8>) {
    let mut stream = Vec::new();
    let mut offs = Vec::new();
    for o in objects {
        offs.push(stream.len() as u32);
        stream.extend(o);
    }
    let dir_off = stream.len() as u32;
    let dir = dir_runs.unwrap_or_else(|| {
        let mut d = vec![1 | ((offs.len() as u32) << 20)];
        d.extend(&offs);
        d
    });
    stream.extend(rec(0, 0, RT_PERSIST_DIRECTORY, &le32(&dir)));
    let edit_off = stream.len() as u32;
    stream.extend(rec(
        0,
        0,
        RT_USER_EDIT,
        &le32(&[256, 0, 0, dir_off, doc_id, 3]),
    ));
    let mut cu = rec(0, 0, 0x0FF6, &le32(&[20, 0xE391_C05F, edit_off]));
    cu.extend([0; 8]);
    (stream, cu)
}

fn document(size: [u32; 2], slide_ids: &[u32]) -> Vec<u8> {
    let list: Vec<Vec<u8>> = slide_ids
        .iter()
        .map(|&id| rec(0, 0, RT_SLIDE_PERSIST_ATOM, &le32(&[id, 0, 1, 256, 0])))
        .collect();
    cont(
        RT_DOCUMENT,
        &[
            rec(1, 0, RT_DOCUMENT_ATOM, &le32(&size)),
            cont(RT_SLIDE_LIST_WITH_TEXT, &list),
        ],
    )
}

fn scheme_rec(inst: u16, base: u32) -> Vec<u8> {
    let colors: Vec<u32> = (0..8).map(|i| base + i * 0x0001_0101).collect();
    rec(0, inst, RT_COLOR_SCHEME, &le32(&colors))
}

/// 塗りの色を色の組の4番目（塗り）にした四角形。
fn scheme_filled(id: u32) -> Vec<u8> {
    sp(
        1,
        id,
        0,
        &[fopt(&[(0x0181, 0x0800_0004)]), anchor(0, 0, 576, 576)],
    )
}

fn background(rgb: u32) -> Vec<u8> {
    sp(1, 2, FSP_BACKGROUND, &[fopt(&[(0x0181, rgb)])])
}

fn drawing(shapes: Vec<Vec<u8>>, extra: Vec<Vec<u8>>) -> Vec<u8> {
    let mut group = vec![sp(0, 1, FSP_GROUP | FSP_PATRIARCH, &[])];
    group.extend(shapes);
    let mut dg = vec![cont(RT_SPGR_CONTAINER, &group)];
    dg.extend(extra);
    cont(RT_PP_DRAWING, &[cont(RT_DG_CONTAINER, &dg)])
}

fn slide(flags: u16, master: u32, children: Vec<Vec<u8>>) -> Vec<u8> {
    let mut atom = vec![0u8; 24];
    atom[12..16].copy_from_slice(&master.to_le_bytes());
    atom[20..22].copy_from_slice(&flags.to_le_bytes());
    let mut c = vec![rec(2, 0, RT_SLIDE_ATOM, &atom)];
    c.extend(children);
    cont(RT_SLIDE, &c)
}

fn master(with_bg: bool) -> Vec<u8> {
    let placeholder = sp(
        1,
        31,
        0,
        &[
            anchor(0, 0, 576, 576),
            cont(RT_CLIENT_DATA, &[rec(0, 0, RT_PLACEHOLDER, &[0; 8])]),
        ],
    );
    let bg = if with_bg {
        vec![background(0x0000_00FF)]
    } else {
        vec![]
    };
    cont(
        RT_MAIN_MASTER,
        &[
            scheme_rec(1, 0x0020_2020),
            drawing(vec![scheme_filled(30), placeholder], bg),
        ],
    )
}

fn load(objects: &[Vec<u8>]) -> Presentation {
    let (stream, cu) = deck(objects, 1, None);
    build(&stream, Some(&cu), None).unwrap() // allow-compliance
}

fn fill_of(s: &Shape) -> Option<Fill> {
    match &s.kind {
        ShapeKind::Geometry(g) => g.fill.clone(),
        _ => None,
    }
}

const OWN_BG: u32 = 0x00FF_0000;

fn own_slide(flags: u16) -> Vec<u8> {
    slide(
        flags,
        3,
        vec![
            rec(0, 0, RT_SLIDE_SHOW_INFO, &[0; 12]),
            scheme_rec(1, 0x0010_2030),
            scheme_rec(0, 0x0050_5050), // inst 0 は使わない
            drawing(vec![scheme_filled(40)], vec![background(OWN_BG)]),
        ],
    )
}

#[test]
fn slide_without_master_flags_uses_its_own() {
    let p = load(&[document([5760, 3240], &[2]), own_slide(0), master(true)]);
    let s = &p.slides[0];
    assert_eq!(s.shapes.len(), 1);
    // 色の組の4番目 = 0x102030 + 4 * 0x010101（BGR の順）
    assert_eq!(
        fill_of(&s.shapes[0]),
        Some(Fill::Solid(Color::rgb(0x34, 0x24, 0x14)))
    );
    assert_eq!(s.background, Some(Fill::Solid(Color::rgb(0, 0, 0xFF))));
    assert!(!s.hidden);
}

#[test]
fn slide_following_master_takes_its_objects_scheme_and_background() {
    let p = load(&[document([5760, 3240], &[2]), own_slide(7), master(true)]);
    let s = &p.slides[0];
    // マスターの配置枠は描かない
    assert_eq!(s.shapes.len(), 2);
    assert!(s.shapes[0].inherited && !s.shapes[1].inherited);
    let master_fill = Some(Fill::Solid(Color::rgb(0x24, 0x24, 0x24)));
    assert_eq!(fill_of(&s.shapes[1]), master_fill);
    assert_eq!(s.background, Some(Fill::Solid(Color::rgb(0xFF, 0, 0))));
}

#[test]
fn master_scheme_and_own_background_when_master_has_none() {
    let plain = slide(
        4,
        3,
        vec![drawing(vec![scheme_filled(40)], vec![background(OWN_BG)])],
    );
    let p = load(&[document([5760, 3240], &[2]), plain, master(false)]);
    let s = &p.slides[0];
    assert_eq!(
        fill_of(&s.shapes[0]),
        Some(Fill::Solid(Color::rgb(0x24, 0x24, 0x24)))
    );
    assert_eq!(s.background, Some(Fill::Solid(Color::rgb(0, 0, 0xFF))));
}

#[test]
fn non_background_shape_beside_background_is_not_the_background() {
    let s = slide(
        0,
        0,
        vec![drawing(vec![], vec![background(OWN_BG), sp(1, 9, 0, &[])])],
    );
    let p = load(&[document([5760, 3240], &[2]), s]);
    assert_eq!(
        p.slides[0].background,
        Some(Fill::Solid(Color::rgb(0, 0, 0xFF)))
    );
}

#[test]
fn zero_width_or_height_uses_default_size() {
    for size in [[0, 3240], [5760, 0]] {
        let p = load(&[document(size, &[]), slide(0, 0, vec![])]);
        assert_eq!(
            p.slide_size,
            (master_to_emu(5760), master_to_emu(4320)),
            "{size:?}"
        );
    }
}

#[test]
fn title_text_header_in_textbox() {
    let tb = sp(
        202,
        11,
        0,
        &[
            anchor(0, 0, 576, 576),
            cont(
                RT_CLIENT_TEXTBOX,
                &[
                    rec(0, 0, RT_TEXT_HEADER, &le32(&[0])),
                    rec(0, 0, RT_TEXT_CHARS, &utf16("T")),
                ],
            ),
        ],
    );
    let p = load(&[
        document([5760, 3240], &[2]),
        slide(0, 0, vec![drawing(vec![tb], vec![])]),
    ]);
    let ShapeKind::Geometry(g) = &p.slides[0].shapes[0].kind else {
        panic!()
    };
    let size = g.text.as_ref().map(|t| t.paragraphs[0].runs[0].props.size);
    assert_eq!(size, Some(4400));
}

#[test]
fn document_persist_id_comes_from_user_edit() {
    let objects = [slide(0, 0, vec![]), vec![], document([5760, 3240], &[1])];
    let (stream, cu) = deck(&objects, 3, None);
    let p = build(&stream, Some(&cu), None).unwrap(); // allow-compliance
    assert_eq!(p.slides.len(), 1);
}

#[test]
fn persist_directory_with_several_runs() {
    let doc = document([5760, 3240], &[5]);
    let doc_len = doc.len() as u32;
    let objects = [doc, slide(0, 0, vec![])];
    // ID 1 と ID 5 を別々の組で書く
    let (stream, cu) = deck(
        &objects,
        1,
        Some(vec![1 | (1 << 20), 0, 5 | (1 << 20), doc_len]),
    );
    let p = build(&stream, Some(&cu), None).unwrap(); // allow-compliance
    assert_eq!(p.slides.len(), 1);
}

#[test]
fn bad_current_user_falls_back_to_last_user_edit() {
    let (stream, mut cu) = deck(&[document([5760, 3240], &[]), slide(0, 0, vec![])], 1, None);
    cu[16..20].copy_from_slice(&0u32.to_le_bytes());
    assert!(build(&stream, Some(&cu), None).is_ok());
}

/// 文書を古い編集の永続 ID の表にだけ置き、新しい編集から `prev` で辿らせる。
fn two_edits(prev_of_newest: Option<u32>) -> Result<Presentation, LoadError> {
    let mut stream = Vec::new();
    // 古い編集（位置 0 に置く）
    let old_dir_at = 8 + 24;
    stream.extend(rec(
        0,
        0,
        RT_USER_EDIT,
        &le32(&[256, 0, 0, old_dir_at, 1, 3]),
    ));
    let old_dir_len = 8 + 8;
    let doc_off = old_dir_at + old_dir_len;
    stream.extend(rec(
        0,
        0,
        RT_PERSIST_DIRECTORY,
        &le32(&[1 | (1 << 20), doc_off]),
    ));
    stream.extend(document([5760, 3240], &[2]));
    let slide_off = stream.len() as u32;
    stream.extend(slide(0, 0, vec![]));
    let new_dir = stream.len() as u32;
    stream.extend(rec(
        0,
        0,
        RT_PERSIST_DIRECTORY,
        &le32(&[2 | (1 << 20), slide_off]),
    ));
    let newest = stream.len() as u32;
    let prev = prev_of_newest.unwrap_or(0);
    stream.extend(rec(
        0,
        0,
        RT_USER_EDIT,
        &le32(&[256, 0, prev, new_dir, 1, 3]),
    ));
    let mut cu = rec(0, 0, 0x0FF6, &le32(&[20, 0xE391_C05F, newest]));
    cu.extend([0; 8]);
    build(&stream, Some(&cu), None)
}

#[test]
fn follows_previous_edits_but_not_offset_zero() {
    // prev が 0 は「前の編集なし」。位置 0 の編集を辿ってはいけない
    assert!(two_edits(None).is_err());
    // prev が 0 以外なら辿る（ここでは位置 0 を指せないので、表を作り直して確かめる）
    let mut stream = vec![0u8; 0];
    stream.extend(rec(0, 0, 0x0000, &[0; 4])); // 位置 0 を埋める
    let pad = stream.len() as u32;
    let edit_at = pad;
    let dir_at = edit_at + 8 + 24;
    let doc_at = dir_at + 16;
    stream.extend(rec(0, 0, RT_USER_EDIT, &le32(&[256, 0, 0, dir_at, 1, 3])));
    stream.extend(rec(
        0,
        0,
        RT_PERSIST_DIRECTORY,
        &le32(&[1 | (1 << 20), doc_at]),
    ));
    stream.extend(document([5760, 3240], &[2]));
    let slide_off = stream.len() as u32;
    stream.extend(slide(0, 0, vec![]));
    let new_dir = stream.len() as u32;
    stream.extend(rec(
        0,
        0,
        RT_PERSIST_DIRECTORY,
        &le32(&[2 | (1 << 20), slide_off]),
    ));
    let newest = stream.len() as u32;
    stream.extend(rec(
        0,
        0,
        RT_USER_EDIT,
        &le32(&[256, 0, edit_at, new_dir, 1, 3]),
    ));
    let mut cu = rec(0, 0, 0x0FF6, &le32(&[20, 0xE391_C05F, newest]));
    cu.extend([0; 8]);
    let p = build(&stream, Some(&cu), None).unwrap(); // allow-compliance
    assert_eq!(p.slides.len(), 1);
}

#[test]
fn edit_chain_is_bounded_at_max_edits() {
    // MAX_EDITS 個までは辿る。文書の表は最も古い（MAX_EDITS 番目・その次）の編集にだけ置く
    let chain = |n: usize| {
        let mut stream = document([5760, 3240], &[]);
        let dir_at = stream.len() as u32;
        stream.extend(rec(0, 0, RT_PERSIST_DIRECTORY, &le32(&[1 | (1 << 20), 0])));
        let mut prev = 0u32;
        let mut first = true;
        for _ in 0..n {
            let at = stream.len() as u32;
            let dir = if first { dir_at } else { 0 };
            first = false;
            stream.extend(rec(0, 0, RT_USER_EDIT, &le32(&[256, 0, prev, dir, 1, 3])));
            prev = at;
        }
        let mut cu = rec(0, 0, 0x0FF6, &le32(&[20, 0xE391_C05F, prev]));
        cu.extend([0; 8]);
        build(&stream, Some(&cu), None)
    };
    assert!(chain(MAX_EDITS).is_ok());
    assert!(chain(MAX_EDITS + 1).is_err());
}

fn nested(levels: usize) -> Vec<u8> {
    let mut g = sp(
        1,
        99,
        0,
        &[rec(0, 0, RT_CHILD_ANCHOR, &le32(&[0, 0, 1, 1]))],
    );
    for _ in 0..levels {
        g = cont(
            RT_SPGR_CONTAINER,
            &[
                sp(
                    0,
                    1,
                    FSP_GROUP,
                    &[rec(0, 0, RT_CHILD_ANCHOR, &le32(&[0, 0, 1, 1]))],
                ),
                g,
            ],
        );
    }
    g
}

#[test]
fn group_depth_limit_is_inclusive() {
    let count = |levels| {
        let s = slide(0, 0, vec![drawing(vec![nested(levels)], vec![])]);
        load(&[document([5760, 3240], &[2]), s]).slides[0]
            .shapes
            .len()
    };
    // 図形の木の深さ（描画の一番上のグループが 0）が MAX_DEPTH までは読む
    assert_eq!(count(MAX_DEPTH), 1);
    assert_eq!(count(MAX_DEPTH + 1), 0);
}

#[test]
fn shape_count_is_capped() {
    let shape = sp(1, 5, 0, &[anchor(0, 0, 1, 1)]);
    let shapes = vec![shape; MAX_SHAPES + 1];
    let s = slide(0, 0, vec![drawing(shapes, vec![])]);
    let p = load(&[document([5760, 3240], &[2]), s]);
    assert_eq!(p.slides[0].shapes.len(), MAX_SHAPES);
}

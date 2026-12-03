//! M7-T02: ノートの読み書き（AC-040・043・045）。
//! `PPEW_FIXTURES=~/ppew-fixtures cargo test -p ppew-ooxml notes_roundtrip`

use ppew_core::edit::{History, Op, TextTarget};
use ppew_core::model::{
    Emu, LoadWarning, LoadWarningKind, Paragraph, Presentation, Run, RunProps, Slide, SourceRef,
    TextBody,
};
use ppew_core::package::{Limits, open_package, open_package_bytes};
use ppew_ooxml::{load_presentation, save_presentation_to_vec};

use super::insert::check_with_python;
use super::{
    assert_same_model, changed_parts, open, own, part_text, patch_zip, save_reload, set, target,
};
use crate::common;

fn texts(n: &TextBody) -> Vec<String> {
    n.paragraphs
        .iter()
        .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect())
        .collect()
}

fn notes_text(p: &Presentation, slide: usize) -> Option<Vec<String>> {
    p.slides[slide].notes.as_ref().map(texts)
}

fn props() -> RunProps {
    RunProps {
        latin_font: "Calibri".into(),
        east_asian_font: "Meiryo".into(),
        ..RunProps::default()
    }
}

fn body(s: &str) -> TextBody {
    TextBody {
        insets: [Emu(91_440), Emu(45_720), Emu(91_440), Emu(45_720)],
        wrap: true,
        paragraphs: vec![Paragraph {
            line_spacing: 1.0,
            runs: vec![Run {
                text: s.into(),
                props: props(),
            }],
            end_props: props(),
            ..Paragraph::default()
        }],
        ..TextBody::default()
    }
}

fn insert(h: &mut History, pres: &mut Presentation, slide: usize, text: &str) {
    h.apply(
        pres,
        Op::InsertText {
            target: TextTarget::notes(slide),
            paragraph: 0,
            offset: 0,
            text: text.into(),
        },
    )
    .unwrap();
}

fn set_notes(h: &mut History, pres: &mut Presentation, slide: usize, notes: Option<TextBody>) {
    h.apply(pres, Op::SetNotes { slide, notes }).unwrap();
}

/// 読む: ノートのあるスライドは本文の文字と書式、無いスライドは `None`。
#[test]
fn notes_roundtrip_reads_notes() {
    let (_, pres) = open("notes.pptx");
    assert_eq!(
        notes_text(&pres, 0),
        Some(vec![
            "話すこと: はじめに".to_owned(),
            "太字の注意".to_owned()
        ])
    );
    let n = pres.slides[0].notes.as_ref().unwrap();
    assert!(n.paragraphs[1].runs[0].props.bold);
    assert!(!n.paragraphs[0].runs[0].props.bold);
    // ノートマスターの p:notesStyle（12pt）を継承する
    assert_eq!(n.paragraphs[0].runs[0].props.size, 1200);
    assert_eq!(notes_text(&pres, 1), None);
    assert_eq!(notes_text(&pres, 2), Some(vec!["3枚目のノート".to_owned()]));
}

/// 変えたノートの部品だけが変わり、理解しない要素は残る。元に戻すと全部品がバイト単位で同じ。
#[test]
fn notes_roundtrip_edit_changes_only_that_part() {
    let (pkg, base) = open("notes.pptx");
    let mut pres = base.clone();
    let mut h = History::new();
    insert(&mut h, &mut pres, 0, "追記 & <注意> ");
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    assert_eq!(
        changed_parts(&pkg, &after),
        set(&["/ppt/notesSlides/notesSlide1.xml"])
    );
    let xml = part_text(&after, "/ppt/notesSlides/notesSlide1.xml");
    assert!(xml.contains("追記 &amp; &lt;注意&gt; 話すこと"), "{xml}");
    assert!(
        xml.contains(r#"<forma:keep xmlns:forma="urn:forma-test" v="1"/>"#),
        "{xml}"
    );
    // 触らなかった段落（太字）は元の要素のまま
    let orig = part_text(&pkg, "/ppt/notesSlides/notesSlide1.xml");
    let bold = orig.find("<a:p><a:r><a:rPr").map(|i| &orig[i..]).unwrap();
    let bold = &bold[..bold.find("</a:p>").unwrap()];
    assert!(xml.contains(bold), "{bold}\n{xml}");
    h.undo(&mut pres).unwrap();
    let back = open_package_bytes(
        save_presentation_to_vec(&pkg, &base, &pres).unwrap(),
        &Limits::default(),
    )
    .unwrap();
    assert!(changed_parts(&pkg, &back).is_empty());
}

/// ノートの無いスライドに足す: 新しいノートの部品と関係・内容の種類だけが増える（ノートマスターは既存）。
#[test]
fn notes_roundtrip_add_to_slide_without_notes() {
    let (pkg, base) = open("notes.pptx");
    let mut pres = base.clone();
    let mut h = History::new();
    set_notes(&mut h, &mut pres, 1, Some(body("新しいノート")));
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    assert_eq!(
        changed_parts(&pkg, &after),
        set(&[
            "/ppt/notesSlides/notesSlide3.xml",
            "/ppt/notesSlides/_rels/notesSlide3.xml.rels",
            "/ppt/slides/_rels/slide2.xml.rels",
            "/[Content_Types].xml",
        ])
    );
    let rels = part_text(&after, "/ppt/notesSlides/_rels/notesSlide3.xml.rels");
    assert!(
        rels.contains("../slides/slide2.xml") && rels.contains("../notesMasters/notesMaster1.xml"),
        "{rels}"
    );
    let bytes = save_presentation_to_vec(&pkg, &base, &pres).unwrap();
    check_with_python(
        "notes_roundtrip_add_to_slide_without_notes",
        &bytes,
        r#"
import sys, pptx
p = pptx.Presentation(sys.argv[1])
got = [s.notes_slide.notes_text_frame.text if s.has_notes_slide else None for s in p.slides]
assert got == ["話すこと: はじめに\n太字の注意", "新しいノート", "3枚目のノート"], got
"#,
        &[],
    );
}

/// ノートマスターの無い資料に足す: 最小のノートマスター（テーマは写し）と `notesMasterIdLst` を作る（D-020）。
#[test]
fn notes_roundtrip_without_notes_master() {
    let (pkg, base) = open("basic.pptx");
    assert!(!pkg.part_names().any(|n| n.contains("notesMaster")));
    let mut pres = base.clone();
    let mut h = History::new();
    set_notes(&mut h, &mut pres, 0, Some(body("1枚目のノート")));
    set_notes(&mut h, &mut pres, 2, Some(body("3枚目のノート")));
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    let changed = changed_parts(&pkg, &after);
    for p in [
        "/ppt/notesMasters/notesMaster1.xml",
        "/ppt/notesMasters/_rels/notesMaster1.xml.rels",
        "/ppt/theme/theme2.xml",
        "/ppt/notesSlides/notesSlide1.xml",
        "/ppt/notesSlides/notesSlide2.xml",
        "/ppt/presentation.xml",
        "/ppt/_rels/presentation.xml.rels",
        "/[Content_Types].xml",
    ] {
        assert!(changed.contains(p), "{p}: {changed:?}");
    }
    assert!(
        changed
            .iter()
            .all(|p| !p.starts_with("/ppt/slides/slide") && !p.starts_with("/ppt/slideLayouts/")),
        "{changed:?}"
    );
    // ノートマスターは1つだけ・スキーマの順（sldMasterIdLst の後、sldIdLst の前）
    let pres_xml = part_text(&after, "/ppt/presentation.xml");
    let at = |s: &str| pres_xml.find(s).unwrap_or(usize::MAX);
    assert!(at("<p:sldMasterIdLst") < at("<p:notesMasterIdLst"));
    assert!(at("<p:notesMasterIdLst") < at("<p:sldIdLst"));
    assert_eq!(pres_xml.matches("<p:notesMasterId ").count(), 1);
    let ct = part_text(&after, "/[Content_Types].xml");
    assert!(ct.contains("notesMaster+xml") && ct.matches("notesSlide+xml").count() == 2);
    let mrels = part_text(&after, "/ppt/notesMasters/_rels/notesMaster1.xml.rels");
    assert!(mrels.contains("../theme/theme2.xml"), "{mrels}");
    let bytes = save_presentation_to_vec(&pkg, &base, &pres).unwrap();
    check_with_python(
        "notes_roundtrip_without_notes_master",
        &bytes,
        r#"
import sys, pptx
p = pptx.Presentation(sys.argv[1])
got = [s.notes_slide.notes_text_frame.text if s.has_notes_slide else None for s in p.slides]
assert got[0] == "1枚目のノート" and got[2] == "3枚目のノート", got
assert got[1] is None and all(g is None for g in got[3:]), got
"#,
        &[],
    );
    // 元に戻すと全部品が元のまま（足した部品も残らない）
    h.undo(&mut pres).unwrap();
    h.undo(&mut pres).unwrap();
    let back = open_package_bytes(
        save_presentation_to_vec(&pkg, &base, &pres).unwrap(),
        &Limits::default(),
    )
    .unwrap();
    assert!(changed_parts(&pkg, &back).is_empty());
}

/// ノートを `None` にすると、ノートの部品と関係・内容の種類を外す（ノートの無いスライドと同じ形）。
#[test]
fn notes_roundtrip_remove_notes() {
    let (pkg, base) = open("notes.pptx");
    let mut pres = base.clone();
    let mut h = History::new();
    set_notes(&mut h, &mut pres, 0, None);
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    assert_eq!(notes_text(&reloaded, 0), None);
    assert_eq!(
        changed_parts(&pkg, &after),
        set(&[
            "/ppt/notesSlides/notesSlide1.xml",
            "/ppt/notesSlides/_rels/notesSlide1.xml.rels",
            "/ppt/slides/_rels/slide1.xml.rels",
            "/[Content_Types].xml",
        ])
    );
    assert!(!after.contains("/ppt/notesSlides/notesSlide1.xml"));
    assert!(!part_text(&after, "/[Content_Types].xml").contains("notesSlide1.xml"));
    let bytes = save_presentation_to_vec(&pkg, &base, &pres).unwrap();
    check_with_python(
        "notes_roundtrip_remove_notes",
        &bytes,
        r#"
import sys, pptx
p = pptx.Presentation(sys.argv[1])
assert [s.has_notes_slide for s in p.slides] == [False, False, True]
"#,
        &[],
    );
}

/// 複製したスライド（D-013）は写し元のノートの部品を写した新しい部品を持ち、元のノートは変わらない。
#[test]
fn notes_roundtrip_duplicate_slide() {
    let (pkg, base) = open("notes.pptx");
    let mut pres = base.clone();
    let mut h = History::new();
    let dup = Slide {
        source: SourceRef::default(),
        ..pres.slides[0].clone()
    };
    h.apply(
        &mut pres,
        Op::InsertSlide {
            index: 1,
            slide: Box::new(dup),
        },
    )
    .unwrap();
    insert(&mut h, &mut pres, 1, "複製: ");
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    let changed = changed_parts(&pkg, &after);
    assert!(!changed.contains("/ppt/notesSlides/notesSlide1.xml"));
    let xml = part_text(&after, "/ppt/notesSlides/notesSlide3.xml");
    assert!(
        xml.contains("複製: 話すこと") && xml.contains("urn:forma-test"),
        "{xml}"
    );
    let rels = part_text(&after, "/ppt/notesSlides/_rels/notesSlide3.xml.rels");
    assert!(rels.contains("../slides/slide4.xml"), "{rels}");
}

/// 壊れたノート・パッケージの外を指すノートは `None` として開き、資料全体は開く（AC-045）。
/// 壊れたノートに書くと、その部品を新しく書き直す。
#[test]
fn notes_roundtrip_broken_notes() {
    let src = std::fs::read(common::fixture("notes.pptx")).unwrap();
    let broken = patch_zip(&src, "ppt/notesSlides/notesSlide1.xml", |s| {
        s[..s.len() / 2].to_owned()
    });
    let pkg = open_package_bytes(broken, &Limits::default()).unwrap();
    let base = load_presentation(&pkg).unwrap();
    assert_eq!(notes_text(&base, 0), None);
    assert_eq!(notes_text(&base, 2), Some(vec!["3枚目のノート".to_owned()]));
    // 警告が1件（D-022）
    assert_eq!(
        base.warnings,
        vec![LoadWarning {
            kind: LoadWarningKind::BrokenNotes,
            slide: Some(0)
        }]
    );
    // 触らなければ壊れた部品もそのまま。警告・ノートの既定の違いは変更と見なさない（D-015・D-022）
    let mut untouched = base.clone();
    untouched.warnings.clear();
    untouched.notes_default = TextBody::default();
    let same = open_package_bytes(
        save_presentation_to_vec(&pkg, &base, &untouched).unwrap(),
        &Limits::default(),
    )
    .unwrap();
    assert!(changed_parts(&pkg, &same).is_empty());
    let mut pres = base.clone();
    set_notes(&mut History::new(), &mut pres, 0, Some(body("書き直し")));
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    assert_eq!(
        changed_parts(&pkg, &after),
        set(&["/ppt/notesSlides/notesSlide1.xml"])
    );

    let outside = patch_zip(&src, "ppt/slides/_rels/slide1.xml.rels", |s| {
        s.replace("../notesSlides/notesSlide1.xml", "../../../../etc/passwd")
    });
    let pkg = open_package_bytes(outside, &Limits::default()).unwrap();
    let base = load_presentation(&pkg).unwrap();
    assert_eq!(notes_text(&base, 0), None);
    assert_eq!(
        base.warnings,
        vec![LoadWarning {
            kind: LoadWarningKind::ExternalNotes,
            slide: Some(0)
        }]
    );

    // 外部（`TargetMode="External"`）を指すノートも辿らず警告にする（AC-027）
    let external = patch_zip(&src, "ppt/slides/_rels/slide1.xml.rels", |s| {
        s.replace(
            r#"Target="../notesSlides/notesSlide1.xml""#,
            r#"Target="https://example.invalid/n.xml" TargetMode="External""#,
        )
    });
    let pkg = open_package_bytes(external, &Limits::default()).unwrap();
    let base = load_presentation(&pkg).unwrap();
    assert_eq!(notes_text(&base, 0), None);
    assert_eq!(base.warnings.len(), 1);
    assert_eq!(base.warnings[0].kind, LoadWarningKind::ExternalNotes);

    // 壊れていない資料は警告なし
    assert!(open("notes.pptx").1.warnings.is_empty());
}

/// M-1（5s27）: 開いた時に読めなかった（予算切れなど）ノートは、部品が読めても本文を書き直さず保存を断る
/// （元の段落を全部失うため。AC-011）。消すのと、触らないのは保存できる。
#[test]
fn notes_unread_at_open_refuses_edit() {
    let (pkg, mut base) = open("notes.pptx");
    // 読み込みの予算切れで BrokenNotes になった形（部品は読める）
    base.slides[0].notes = None;
    let mut pres = base.clone();
    set_notes(&mut History::new(), &mut pres, 0, Some(body("書き直し")));
    let err = save_presentation_to_vec(&pkg, &base, &pres).unwrap_err();
    assert!(
        matches!(err, ppew_ooxml::SaveError::Unsupported(m) if m.contains("ノート")),
        "{err:?}"
    );
    let untouched = open_package_bytes(
        save_presentation_to_vec(&pkg, &base, &base).unwrap(),
        &Limits::default(),
    )
    .unwrap();
    assert!(changed_parts(&pkg, &untouched).is_empty());
    // 読めたノートのある別のスライドは今までどおり書ける
    let mut pres = base.clone();
    insert(&mut History::new(), &mut pres, 2, "追記");
    assert!(save_presentation_to_vec(&pkg, &base, &pres).is_ok());
}

/// ノートマスター・そのテーマが壊れていると、資料全体の警告を1件出して既定の本文で開く（5s16）。
/// スライドのノートの文字は読める。
#[test]
fn notes_broken_master_or_theme_warns_once() {
    let src = std::fs::read(common::fixture("notes.pptx")).unwrap();
    let default = open("notes.pptx").1.notes_default;
    for part in ["ppt/notesMasters/notesMaster1.xml", "ppt/theme/theme2.xml"] {
        let broken = patch_zip(&src, part, |s| s[..s.len() / 2].to_owned());
        let pkg = open_package_bytes(broken, &Limits::default()).unwrap();
        let base = load_presentation(&pkg).unwrap();
        assert_eq!(
            base.warnings,
            vec![LoadWarning {
                kind: LoadWarningKind::BrokenNotes,
                slide: None
            }],
            "{part}"
        );
        assert_eq!(notes_text(&base, 2), Some(vec!["3枚目のノート".to_owned()]));
        assert_ne!(base.notes_default, default, "{part}");
        assert_eq!(
            base.notes_default,
            ppew_core::model::default_notes_body(),
            "{part}"
        );
    }
}

/// `notes_default` を写して文字を入れた新しいノート（ui の作り方。D-022）。
fn from_default(pres: &Presentation, s: &str) -> TextBody {
    let mut n = pres.notes_default.clone();
    let p = &mut n.paragraphs[0];
    p.runs = vec![Run {
        text: s.into(),
        props: p.end_props.clone(),
    }];
    n
}

/// 保存した新しいノートの本文に書式（sz・色・フォント）が書かれていない（継承のまま）。
fn assert_inherits(after: &ppew_core::package::Package, part: &str) {
    let xml = part_text(after, part);
    let tx = &xml[xml.find("<p:txBody>").unwrap()..];
    assert!(
        !tx.contains("sz=") && !tx.contains("solidFill") && !tx.contains("typeface"),
        "{tx}"
    );
}

/// ノートの既定（D-022）: ノートマスターの本文が 18pt の見本で 18pt。それで作った新しいノートは書式を書かない。
#[test]
fn notes_default_from_notes_master() {
    let src = std::fs::read(common::fixture("notes.pptx")).unwrap();
    let patched = patch_zip(&src, "ppt/notesMasters/notesMaster1.xml", |s| {
        let i = s.find("<p:notesStyle>").unwrap();
        format!(
            "{}{}",
            &s[..i],
            s[i..].replace(r#"sz="1200""#, r#"sz="1800""#)
        )
    });
    let pkg = open_package_bytes(patched, &Limits::default()).unwrap();
    let base = load_presentation(&pkg).unwrap();
    let d = &base.notes_default;
    assert_eq!(d.paragraphs.len(), 1);
    assert!(d.paragraphs[0].runs.is_empty());
    assert_eq!(d.paragraphs[0].end_props.size, 1800);
    // 既存のノートの書式の無い段落と同じ書式
    let n = base.slides[0].notes.as_ref().unwrap();
    assert_eq!(d.paragraphs[0].end_props, n.paragraphs[0].runs[0].props);
    let mut pres = base.clone();
    let new = from_default(&base, "既定のまま");
    set_notes(&mut History::new(), &mut pres, 1, Some(new));
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    assert_eq!(reloaded.slides[1].notes, pres.slides[1].notes);
    assert_inherits(&after, "/ppt/notesSlides/notesSlide3.xml");
}

/// ノートマスターの無い資料: 既定は保存で作る最小のノートマスターの値（12pt・テーマの本文フォント）。
/// それで作った新しいノートは書式を書かず、読み直すと既定も同じ。
#[test]
fn notes_default_without_notes_master() {
    let (pkg, base) = open("basic.pptx");
    let d = &base.notes_default;
    assert_eq!(d.paragraphs[0].end_props.size, 1200);
    assert!(!d.paragraphs[0].end_props.latin_font.is_empty());
    let mut pres = base.clone();
    let new = from_default(&base, "最小のマスター");
    set_notes(&mut History::new(), &mut pres, 0, Some(new));
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    // 作ったノートマスターから読み直した既定も同じ（assert_same_model は notes_default も比べる）
    assert_same_model(&pres, &reloaded);
    assert_eq!(reloaded.notes_default, base.notes_default);
    assert_inherits(&after, "/ppt/notesSlides/notesSlide1.xml");
}

/// .ppt や新しい資料の既定（`Presentation::default`）も 12pt の空の段落1つ。
#[test]
fn notes_default_of_new_presentation() {
    let d = Presentation::default().notes_default;
    assert_eq!(d.paragraphs.len(), 1);
    assert_eq!(d.paragraphs[0].end_props.size, 1200);
    assert!(d.wrap);
}

/// 見本（`PPEW_FIXTURES`）で、先頭のスライドのノートを変えて保存（AC-043）。変わるのはノートの分だけ。
#[test]
fn notes_roundtrip_external_fixtures() {
    for path in common::external_fixtures("notes_roundtrip_external_fixtures") {
        let pkg = open_package(&path, &Limits::default()).unwrap();
        let base = load_presentation(&pkg).unwrap();
        if base.slides.is_empty() {
            continue;
        }
        let mut pres = base.clone();
        let mut h = History::new();
        match &pres.slides[0].notes {
            Some(n) if !n.paragraphs.is_empty() => insert(&mut h, &mut pres, 0, "Ｘ"),
            _ => set_notes(&mut h, &mut pres, 0, Some(body("Ｘ"))),
        }
        let (after, reloaded) = save_reload(&pkg, &base, &pres);
        assert_same_model(&pres, &reloaded);
        for p in changed_parts(&pkg, &after) {
            let ok = p.starts_with("/ppt/notesSlides/")
                || p.starts_with("/ppt/notesMasters/")
                || p.starts_with("/ppt/theme/")
                || p.starts_with("/ppt/slides/_rels/")
                || p.starts_with("/ppt/_rels/")
                || p == "/ppt/presentation.xml"
                || p == "/[Content_Types].xml";
            assert!(ok, "{}: {p} が変わりました", path.display());
        }
    }
}

/// 新しいノートは、ノートマスターから継承する値と同じ書式を書かない（ノートマスターの本文が 18pt の見本）。
/// 読み直すと同じ文字に戻り、継承と違う書式（太字）だけが書かれる。
#[test]
fn notes_roundtrip_new_notes_inherit_master() {
    let src = std::fs::read(common::fixture("notes.pptx")).unwrap();
    let patched = patch_zip(&src, "ppt/notesMasters/notesMaster1.xml", |s| {
        let i = s.find("<p:notesStyle>").unwrap();
        format!(
            "{}{}",
            &s[..i],
            s[i..].replace(r#"sz="1200""#, r#"sz="1800""#)
        )
    });
    let pkg = open_package_bytes(patched, &Limits::default()).unwrap();
    let base = load_presentation(&pkg).unwrap();
    // 継承の書式は、ノートのあるスライドの書式の無い段落から取る
    let inherited = base.slides[0].notes.as_ref().unwrap().paragraphs[0].runs[0]
        .props
        .clone();
    assert_eq!(inherited.size, 1800);
    let mut notes = base.slides[0].notes.clone().unwrap();
    notes.paragraphs.truncate(1);
    notes.paragraphs[0].runs = vec![
        Run {
            text: "継承".into(),
            props: inherited.clone(),
        },
        Run {
            text: "太字".into(),
            props: RunProps {
                bold: true,
                ..inherited.clone()
            },
        },
    ];
    let mut pres = base.clone();
    set_notes(&mut History::new(), &mut pres, 1, Some(notes));
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    assert_eq!(reloaded.slides[1].notes, pres.slides[1].notes);
    let xml = part_text(&after, "/ppt/notesSlides/notesSlide3.xml");
    let tx = &xml[xml.find("<p:txBody>").unwrap()..];
    assert!(
        !tx.contains("sz=") && !tx.contains("solidFill") && !tx.contains("typeface"),
        "{tx}"
    );
    assert!(tx.contains("<a:r><a:t>継承</a:t></a:r>"), "{tx}");
    assert!(tx.contains(r#"<a:rPr b="1"/><a:t>太字</a:t>"#), "{tx}");
    assert!(tx.contains("<a:bodyPr/>"), "{tx}");
    let bytes = save_presentation_to_vec(&pkg, &base, &pres).unwrap();
    check_with_python(
        "notes_roundtrip_new_notes_inherit_master",
        &bytes,
        r#"
import sys, pptx
p = pptx.Presentation(sys.argv[1])
tf = p.slides[1].notes_slide.notes_text_frame
assert tf.text == "継承太字", tf.text
assert [r.font.size for r in tf.paragraphs[0].runs] == [None, None]
"#,
        &[],
    );
}

/// 最小のノートマスターの縮小図の枠は、スライドの大きさ（4:3）の縦横比に合わせる。
#[test]
fn notes_roundtrip_minimal_master_matches_slide_aspect() {
    let (pkg, base) = open("basic.pptx");
    assert_eq!(base.slide_size, (Emu(9_144_000), Emu(6_858_000)));
    let mut pres = base.clone();
    set_notes(&mut History::new(), &mut pres, 0, Some(body("4:3")));
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    let master = part_text(&after, "/ppt/notesMasters/notesMaster1.xml");
    assert!(
        master.contains(r#"<a:off x="1143000" y="685800"/><a:ext cx="4572000" cy="3429000"/>"#),
        "{master}"
    );
    let bytes = save_presentation_to_vec(&pkg, &base, &pres).unwrap();
    check_with_python(
        "notes_roundtrip_minimal_master_matches_slide_aspect",
        &bytes,
        r#"
import sys, pptx
p = pptx.Presentation(sys.argv[1])
img = [s for s in p.notes_master.placeholders if 'Image' in s.name][0]
assert img.width * 3 == img.height * 4, (img.width, img.height)
assert p.slides[0].notes_slide.notes_text_frame.text == "4:3"
"#,
        &[],
    );
}

/// スライドだけ変えてノートに触らない: ノートの関係と部品はそのまま残る。壊れたノート（開くと `None`）も
/// 「ノートを消した」とは見なさない（`write_notes` の `b.notes == now` の早期 return）。
#[test]
fn notes_untouched_when_only_slide_changes() {
    let src = std::fs::read(common::fixture("notes.pptx")).unwrap();
    let broken = patch_zip(&src, "ppt/notesSlides/notesSlide1.xml", |s| {
        s[..s.len() / 2].to_owned()
    });
    for bytes in [src, broken] {
        let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
        let base = load_presentation(&pkg).unwrap();
        let mut pres = base.clone();
        let i = own(&pres, 0, 0);
        History::new()
            .apply(
                &mut pres,
                Op::InsertText {
                    target: target(0, i),
                    paragraph: 0,
                    offset: 0,
                    text: "x".into(),
                },
            )
            .unwrap();
        let after = open_package_bytes(
            save_presentation_to_vec(&pkg, &base, &pres).unwrap(),
            &Limits::default(),
        )
        .unwrap();
        assert_eq!(
            changed_parts(&pkg, &after),
            set(&["/ppt/slides/slide1.xml"])
        );
    }
}

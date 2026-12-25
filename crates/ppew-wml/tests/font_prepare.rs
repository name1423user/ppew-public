//! 端末のフォントの用意を裏で始めた直後に配置しても、代わりのフォントにならず、待って同じ結果になる。
//! `use_system_fonts` はプロセス全体に効き、用意の途中を試すので、このファイルのテストは1つだけ。
use ppew_core::display_list::DisplayList;
use ppew_wml::model::{Block, Document, Paragraph, Run};
use ppew_wml::page_display::{layout_body, page_display, paginate_body};
use ppew_wml::pagination::use_system_fonts;

fn first_page() -> DisplayList {
    let font = cfg!(target_os = "macos").then(|| "Hiragino Sans".to_string());
    let d = Document {
        body: vec![Block::Paragraph(Paragraph {
            runs: vec![Run {
                text: "打鍵・書き出し iM".into(),
                font,
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        })],
        ..Default::default()
    };
    let b = layout_body(&d);
    page_display(&b, &paginate_body(&b)[0])
}

#[test]
fn layout_right_after_start_waits_for_the_system_fonts() {
    use_system_fonts();
    let early: Vec<DisplayList> = std::thread::scope(|s| {
        let all: Vec<_> = (0..4).map(|_| s.spawn(first_page)).collect();
        all.into_iter().filter_map(|t| t.join().ok()).collect()
    });
    let late = first_page();
    assert_eq!(early.len(), 4);
    for page in &early {
        assert_eq!(format!("{:?}", page.items), format!("{:?}", late.items));
        assert_eq!(page.fonts.len(), late.fonts.len());
        for (a, b) in page.fonts.iter().zip(&late.fonts) {
            assert!(a.index == b.index && a.data == b.data);
        }
    }
    // 同梱フォントだけに落ちず、端末のフォントも使っている。
    #[cfg(target_os = "macos")]
    {
        let bundled = include_bytes!("../../../assets/fonts/NotoSansJP-wght.ttf");
        assert!(late.fonts.iter().any(|f| f.data.data() != &bundled[..]));
    }
}

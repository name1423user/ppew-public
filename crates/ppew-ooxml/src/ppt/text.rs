//! .ppt の図形の文字を `TextBody` にする。書式は office_oxide のラン（親の書式を継承済み）から取る。

use std::cell::RefCell;
use std::collections::HashMap;

use office_oxide::ppt::{CharFormat, TextRun};
use ppew_core::model::{Align, Color, Emu, Paragraph, Run, RunProps, TextBody, VerticalAnchor};

/// TextCharsAtom（UTF-16LE）・TextBytesAtom（各文字の上位バイトが0）を文字列にする。
pub(super) fn decode(utf16: bool, data: &[u8]) -> String {
    if utf16 {
        let units = data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| u16::from_le_bytes(b));
        char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    } else {
        data.iter().map(|&b| char::from(b)).collect()
    }
}

/// 文字の種類（TextTypeEnum）: 0 タイトル・6 中央のタイトル・5 中央の本文。
fn is_title(ty: u32) -> bool {
    matches!(ty, 0 | 6)
}

pub(super) fn body(
    ty: u32,
    text: &str,
    run: Option<&TextRun>,
    props: &HashMap<u16, u32>,
    scheme: &[Color; 8],
    fonts: &RefCell<Vec<String>>,
) -> Option<TextBody> {
    // 末尾の段落区切りは段落を作らない
    let text = text.strip_suffix('\r').unwrap_or(text);
    if text.trim().is_empty() {
        return None;
    }
    let inset = |id, d: i64| Emu(props.get(&id).map_or(d, |&v| i64::from(v)));
    let anchor = match props.get(&0x0087).copied().unwrap_or(0) {
        1 | 4 | 7 => VerticalAnchor::Middle,
        2 | 5 | 8 => VerticalAnchor::Bottom,
        _ => VerticalAnchor::Top,
    };
    let base = RunProps {
        size: if is_title(ty) { 4400 } else { 1800 },
        color: if is_title(ty) { scheme[3] } else { scheme[1] },
        ..RunProps::default()
    };
    let default_align = if matches!(ty, 5 | 6) {
        Align::Center
    } else {
        Align::Left
    };

    let chars: Vec<char> = text.chars().collect();
    let mut paragraphs = Vec::new();
    let mut start = 0;
    for piece in text.split('\r') {
        let end = start + piece.chars().count();
        paragraphs.push(paragraph(
            &chars,
            start,
            end,
            run,
            &base,
            default_align,
            fonts,
        ));
        start = end + 1; // 区切りの '\r'
    }
    Some(TextBody {
        insets: [
            inset(0x0081, 91_440),
            inset(0x0082, 45_720),
            inset(0x0083, 91_440),
            inset(0x0084, 45_720),
        ],
        anchor,
        wrap: props.get(&0x0085) != Some(&2),
        paragraphs,
        ..TextBody::default()
    })
}

fn paragraph(
    chars: &[char],
    start: usize,
    end: usize,
    run: Option<&TextRun>,
    base: &RunProps,
    default_align: Align,
    fonts: &RefCell<Vec<String>>,
) -> Paragraph {
    let pf = run.and_then(|r| {
        r.para_formats
            .iter()
            .find(|s| s.start <= start && start < s.end.max(s.start + 1))
    });
    let align = match pf.and_then(|p| p.format.alignment) {
        Some(0) => Align::Left,
        Some(1) => Align::Center,
        Some(2) => Align::Right,
        Some(3..=6) => Align::Justify,
        _ => default_align,
    };
    let level = pf
        .and_then(|p| p.format.indent_level)
        .map_or(0, |l| l.min(8) as u8);

    // 書式の区切りで分ける
    let spans = run.map_or(&[][..], |r| r.char_formats.as_slice());
    let mut cuts: Vec<usize> = spans
        .iter()
        .flat_map(|s| [s.start, s.end])
        // mutants: equivalent — `<=` で増える区切りは空のランになり、後の retain で消える
        .filter(|&c| start < c && c < end)
        .collect();
    cuts.push(end);
    cuts.sort_unstable();
    cuts.dedup();
    let mut runs = Vec::new();
    let mut from = start;
    for to in cuts {
        let Some(slice) = chars.get(from..to) else {
            break;
        };
        let props = spans
            .iter()
            .find(|s| s.start <= from && from < s.end)
            .map_or_else(|| base.clone(), |s| props(&s.format, base, fonts));
        let text: String = slice
            .iter()
            .map(|&c| if c == '\u{0B}' { '\n' } else { c })
            .collect();
        runs.push(Run { text, props });
        from = to;
    }
    let end_props = runs
        .last()
        .map_or_else(|| base.clone(), |r| r.props.clone());
    runs.retain(|r| !r.text.is_empty());
    Paragraph {
        align,
        level,
        margin_left: Emu(457_200 * i64::from(level)),
        line_spacing: 1.0,
        runs,
        end_props,
        ..Paragraph::default()
    }
}

fn props(f: &CharFormat, base: &RunProps, fonts: &RefCell<Vec<String>>) -> RunProps {
    let mut p = base.clone();
    if let Some(face) = f.typeface.as_deref().filter(|s| !s.is_empty()) {
        p.latin_font = face.to_owned();
        p.east_asian_font = face.to_owned();
        let mut fonts = fonts.borrow_mut();
        if !fonts.iter().any(|x| x == face) {
            fonts.push(face.to_owned());
        }
    }
    if let Some(sz) = f.font_size.filter(|&s| s > 0) {
        p.size = u32::from(sz.unsigned_abs()) * 100;
    }
    if let Some([r, g, b]) = f.color {
        p.color = Color::rgb(r, g, b);
    }
    p.bold = f.bold.unwrap_or(p.bold);
    p.italic = f.italic.unwrap_or(p.italic);
    p.underline = f.underline.unwrap_or(p.underline);
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use office_oxide::ppt::{CharFormatSpan, ParaFormat, ParaFormatSpan};

    const SCHEME: [Color; 8] = [
        Color::rgb(0, 0, 0),
        Color::rgb(1, 1, 1),
        Color::rgb(2, 2, 2),
        Color::rgb(3, 3, 3),
        Color::rgb(4, 4, 4),
        Color::rgb(5, 5, 5),
        Color::rgb(6, 6, 6),
        Color::rgb(7, 7, 7),
    ];

    fn mk(ty: u32, text: &str, run: Option<&TextRun>, props: &[(u16, u32)]) -> TextBody {
        let props: HashMap<u16, u32> = props.iter().copied().collect();
        body(ty, text, run, &props, &SCHEME, &RefCell::default()).unwrap() // allow-compliance
    }

    fn para(start: usize, end: usize, alignment: u16, level: u16) -> ParaFormatSpan {
        ParaFormatSpan {
            start,
            end,
            format: ParaFormat {
                alignment: Some(alignment),
                indent_level: Some(level),
            },
        }
    }

    fn chars(start: usize, end: usize, format: CharFormat) -> CharFormatSpan {
        CharFormatSpan { start, end, format }
    }

    #[test]
    fn title_and_body_defaults() {
        let t = mk(0, "x", None, &[]);
        let r = &t.paragraphs[0].runs[0].props;
        assert_eq!((r.size, r.color), (4400, SCHEME[3]));
        assert_eq!(t.paragraphs[0].end_props.size, 4400);
        assert_eq!(t.paragraphs[0].line_spacing, 1.0);
        let b = mk(1, "x", None, &[]);
        let r = &b.paragraphs[0].runs[0].props;
        assert_eq!((r.size, r.color), (1800, SCHEME[1]));
        assert_eq!(b.paragraphs[0].end_props.size, 1800);
        assert_eq!(b.anchor, VerticalAnchor::Top);
        assert!(b.wrap);
        assert_eq!(
            b.insets,
            [Emu(91_440), Emu(45_720), Emu(91_440), Emu(45_720)]
        );
    }

    #[test]
    fn anchor_wrap_and_insets_from_props() {
        assert_eq!(
            mk(1, "x", None, &[(0x0087, 4)]).anchor,
            VerticalAnchor::Middle
        );
        assert_eq!(
            mk(1, "x", None, &[(0x0087, 5)]).anchor,
            VerticalAnchor::Bottom
        );
        let b = mk(
            1,
            "x",
            None,
            &[
                (0x0085, 2),
                (0x0081, 1),
                (0x0082, 2),
                (0x0083, 3),
                (0x0084, 4),
            ],
        );
        assert!(!b.wrap);
        assert_eq!(b.insets, [Emu(1), Emu(2), Emu(3), Emu(4)]);
    }

    #[test]
    fn paragraph_formats_by_position() {
        // 段落の始まり: 0, 2, 4, 6, 8
        let run = TextRun {
            para_formats: vec![
                para(0, 2, 0, 0),
                para(2, 4, 1, 2),
                para(4, 6, 2, 0),
                para(6, 6, 3, 0), // 長さ0の区間も、始まりの段落に当てはめる
            ],
            ..TextRun::default()
        };
        let b = mk(5, "a\rb\rc\rd\re", Some(&run), &[]);
        let aligns: Vec<Align> = b.paragraphs.iter().map(|p| p.align).collect();
        assert_eq!(
            aligns,
            [
                Align::Left,
                Align::Center,
                Align::Right,
                Align::Justify,
                Align::Center
            ]
        );
        let p = &b.paragraphs[1];
        assert_eq!((p.level, p.margin_left), (2, Emu(914_400)));
        assert_eq!(b.paragraphs[0].level, 0);
    }

    #[test]
    fn runs_split_at_format_boundaries_and_fonts_are_deduplicated() {
        let font = |size| CharFormat {
            typeface: Some("Meiryo".into()),
            font_size: Some(size),
            color: Some([9, 8, 7]),
            bold: Some(true),
            ..CharFormat::default()
        };
        let run = TextRun {
            char_formats: vec![chars(0, 1, font(20)), chars(1, 3, font(0))],
            ..TextRun::default()
        };
        let props: HashMap<u16, u32> = HashMap::new();
        let fonts = RefCell::default();
        let b = body(1, "abc", Some(&run), &props, &SCHEME, &fonts).unwrap(); // allow-compliance
        let runs = &b.paragraphs[0].runs;
        let texts: Vec<&str> = runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["a", "bc"]);
        assert_eq!(runs[0].props.size, 2000);
        // 大きさ0は指定なしとして元の大きさのまま
        assert_eq!(runs[1].props.size, 1800);
        assert_eq!(runs[1].props.color, Color::rgb(9, 8, 7));
        assert_eq!(fonts.into_inner(), ["Meiryo"]);
    }
}

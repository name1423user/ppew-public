//! 数値で入れる欄（行間・段落の間隔・1行目の字下げ・紙の大きさ・余白・画像の大きさ）の決まり。GPUI なし。
//! 欄は入力の帯（`sections_ui::Prompt`）を使う。

use ppew_wml::model::{Document, LineRule, ParaProps};
use ppew_wml::new_document::A4_TWIP;

use crate::image_ui;
use crate::run_style_ui::Choice;
use crate::sections_ui::MARGINS;
use crate::text_input::{Para, TextInput};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// 選んでいる文字（選んでいなければ次に打つ文字）の大きさ。道具の帯の値を押して開く。
    FontSize,
    Line,
    Before,
    After,
    FirstLine,
    /// 紙の幅と高さ（セクション）。
    Paper(usize),
    /// 上と下の余白（セクション）。
    MarginsTopBottom(usize),
    /// 左と右の余白（セクション）。
    MarginsLeftRight(usize),
    /// 画像の幅・高さ（段落・ラン・縦横の比を保つか）。
    ImageWidth(usize, usize, bool),
    ImageHeight(usize, usize, bool),
}

const EMU_PER_CM: f64 = 360_000.0;

pub fn label(f: Field) -> &'static str {
    match f {
        Field::FontSize => "文字の大きさ（pt）",
        Field::Line => "行間（行）",
        Field::Before => "段落の前の間隔（pt）",
        Field::After => "段落の後の間隔（pt）",
        Field::FirstLine => "1行目の字下げ（mm、マイナスはぶら下げ）",
        Field::Paper(_) => "紙の幅 高さ（mm）",
        Field::MarginsTopBottom(_) => "上 下の余白（mm）",
        Field::MarginsLeftRight(_) => "左 右の余白（mm）",
        Field::ImageWidth(..) => "画像の幅（cm）",
        Field::ImageHeight(..) => "画像の高さ（cm）",
    }
}

/// 小数1桁まで（要らない 0 は落とす）。
pub fn short(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

pub fn mm(twip: f64) -> String {
    short((twip * 25.4 / 1440.0 * 10.0).round() / 10.0)
}

/// 行間の表示。倍数は「行」、固定値・最小値は pt。
pub fn line_text(p: &ParaProps) -> String {
    match p.line {
        Some((v, LineRule::Auto)) => format!("{} 行", short(f64::from(v) / 240.0)),
        Some((v, _)) => format!("{} pt", short(f64::from(v) / 20.0)),
        None => "指定なし".into(),
    }
}

pub fn gap_text(v: Option<u32>) -> String {
    v.map_or_else(
        || "指定なし".into(),
        |v| format!("{} pt", short(f64::from(v) / 20.0)),
    )
}

fn sizes(doc: &Document, section: usize) -> ((u32, u32), [u32; 4]) {
    let s = doc.sections.get(section);
    (
        s.and_then(|s| s.page_size).unwrap_or(A4_TWIP),
        s.and_then(|s| s.margins).unwrap_or(MARGINS[0].1),
    )
}

/// 欄を開いたときに入れておく文字。`para` はキャレットの段落の書式。
pub fn prefill(doc: &Document, para: &ParaProps, f: Field) -> String {
    let pt = |v: Option<u32>| short(f64::from(v.unwrap_or(0)) / 20.0);
    let pair = |a: u32, b: u32| format!("{} {}", mm(a.into()), mm(b.into()));
    let image = |b, r| image_ui::info(doc, b, r).map(|(w, h, _)| (w, h));
    let cm = |e: u64| short((e as f64 / EMU_PER_CM * 100.0).round() / 100.0);
    match f {
        // 選んでいる範囲の値は呼ぶ側（open_value）が入れる。
        Field::FontSize => String::new(),
        Field::Line => match para.line {
            Some((v, LineRule::Auto)) => short(f64::from(v) / 240.0),
            _ => String::new(),
        },
        Field::Before => pt(para.before),
        Field::After => pt(para.after),
        Field::FirstLine => mm(para.first_line.unwrap_or(0).into()),
        Field::Paper(s) => {
            let (w, h) = sizes(doc, s).0;
            pair(w, h)
        }
        Field::MarginsTopBottom(s) => {
            let m = sizes(doc, s).1;
            pair(m[0], m[2])
        }
        Field::MarginsLeftRight(s) => {
            let m = sizes(doc, s).1;
            pair(m[3], m[1])
        }
        Field::ImageWidth(b, r, _) => image(b, r).map_or_else(String::new, |(w, _)| cm(w)),
        Field::ImageHeight(b, r, _) => image(b, r).map_or_else(String::new, |(_, h)| cm(h)),
    }
}

/// 欄の文字を数に分ける。全角の数字と、単位・区切りの記号は読み飛ばす。
fn numbers<const N: usize>(text: &str, min: f64, max: f64) -> Result<[f64; N], String> {
    let half: String = text
        .chars()
        .map(|c| match c {
            '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            '　' => ' ',
            c => c,
        })
        .collect();
    let why = || {
        let n = if N == 1 {
            ""
        } else {
            "を空白で区切って2つ"
        };
        format!("{}〜{}の数{n}を入れてください", short(min), short(max))
    };
    let found: Vec<f64> = half
        .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().map_err(|_| why()))
        .collect::<Result<_, _>>()?;
    let found: [f64; N] = found.try_into().map_err(|_| why())?;
    if found.iter().all(|v| (min..=max).contains(v)) {
        Ok(found)
    } else {
        Err(why())
    }
}

fn twip_mm(v: f64) -> u32 {
    (v * 1440.0 / 25.4).round() as u32
}

/// 欄の文字を文書に入れる。数が読めなければ、何も変えずに理由を返す。
pub fn apply(t: &mut TextInput, f: Field, text: &str) -> Result<(), String> {
    match f {
        Field::FontSize => {
            let [v] = numbers(text, 1.0, 1638.0)?;
            t.set_run_style(&Choice::Size(Some((v * 2.0).round() as u32)));
        }
        Field::Line => {
            let [v] = numbers(text, 0.5, 10.0)?;
            t.set_para(Para::Line((v * 240.0).round() as i32));
        }
        Field::Before | Field::After => {
            let [v] = numbers(text, 0.0, 1584.0)?;
            let v = (v * 20.0).round() as u32;
            t.set_para(if f == Field::Before {
                Para::Before(v)
            } else {
                Para::After(v)
            });
        }
        Field::FirstLine => {
            let [v] = numbers(text, -500.0, 500.0)?;
            t.set_para(Para::FirstLine((v * 1440.0 / 25.4).round() as i32));
        }
        Field::Paper(s) => {
            let [w, h] = numbers(text, 25.0, 558.0)?;
            let size = (twip_mm(w), twip_mm(h));
            let margins = sizes(t.editor().document(), s).1;
            t.edit_document(|e| e.set_page_setup(s, size, margins, size.0 > size.1));
        }
        Field::MarginsTopBottom(s) | Field::MarginsLeftRight(s) => {
            let [a, b] = numbers(text, 0.0, 500.0)?.map(twip_mm);
            let (size, mut m) = sizes(t.editor().document(), s);
            if f == Field::MarginsTopBottom(s) {
                (m[0], m[2]) = (a, b);
            } else {
                (m[3], m[1]) = (a, b);
            }
            t.edit_document(|e| e.set_page_setup(s, size, m, size.0 > size.1));
        }
        Field::ImageWidth(b, r, keep) | Field::ImageHeight(b, r, keep) => {
            let [v] = numbers(text, 0.1, 55.0)?;
            let new = (v * EMU_PER_CM).round() as u64;
            let Some((w, h, _)) = image_ui::info(t.editor().document(), b, r) else {
                return Err("画像が見つかりません".into());
            };
            let wide = matches!(f, Field::ImageWidth(..));
            let (w, h) = image_ui::with_side(w, h, new, wide, keep);
            t.edit_document(|e| e.resize_image(b, r, w, h));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_wml::model::Block;

    fn props(t: &TextInput) -> ParaProps {
        match &t.editor().document().body[0] {
            Block::Paragraph(p) => p.props.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn numbers_accept_units_and_full_width_and_reject_the_rest() {
        assert_eq!(numbers("１．５ 行", 0.5, 10.0), Ok([1.5]));
        assert_eq!(numbers("210 × 297 mm", 25.0, 558.0), Ok([210.0, 297.0]));
        assert!(numbers::<1>("", 0.0, 1.0).is_err());
        assert!(numbers::<1>("1 2", 0.0, 10.0).is_err());
        assert!(numbers::<2>("5", 0.0, 10.0).is_err());
        assert!(numbers::<1>("-", 0.0, 10.0).is_err());
        assert!(numbers::<1>("11", 0.0, 10.0).is_err());
        assert_eq!(numbers("10", 0.0, 10.0), Ok([10.0]));
    }

    #[test]
    fn paragraph_values_are_applied_as_multiples_and_points() {
        let mut t = TextInput::new_blank();
        apply(&mut t, Field::Line, "1.15").unwrap();
        apply(&mut t, Field::Before, "6").unwrap();
        apply(&mut t, Field::After, "0.5").unwrap();
        apply(&mut t, Field::FirstLine, "-5").unwrap();
        let p = props(&t);
        assert_eq!(p.line, Some((276, LineRule::Auto)));
        assert_eq!((p.before, p.after), (Some(120), Some(10)));
        assert_eq!(p.first_line, Some(-283));
        assert!(apply(&mut t, Field::Line, "0").is_err());
        assert_eq!(props(&t), p);
        let doc = t.editor().document();
        assert_eq!(prefill(doc, &p, Field::Line), "1.15");
        assert_eq!(prefill(doc, &p, Field::FirstLine), "-5");
    }

    #[test]
    fn paper_and_margins_take_two_numbers() {
        let mut t = TextInput::new_blank();
        apply(&mut t, Field::Paper(0), "297 210").unwrap();
        apply(&mut t, Field::MarginsTopBottom(0), "10 20").unwrap();
        apply(&mut t, Field::MarginsLeftRight(0), "15 25").unwrap();
        let s = &t.editor().document().sections[0];
        assert_eq!(s.page_size, Some((twip_mm(297.0), twip_mm(210.0))));
        assert!(s.landscape);
        let m = [10.0, 25.0, 20.0, 15.0].map(twip_mm);
        assert_eq!(s.margins, Some(m));
        // 紙より大きい余白は engine が断り、知らせが出る。
        apply(&mut t, Field::MarginsLeftRight(0), "200 200").unwrap();
        assert_eq!(t.editor().document().sections[0].margins, Some(m));
        assert!(t.notice.is_some());
    }
}

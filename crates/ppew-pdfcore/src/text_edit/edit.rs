//! 段落の文字の編集（PD-M1-7b、POC-003）。追記保存で、元の段落の文字を隠して新しい文字を足す。
//!
//! 隠し方: ページの内容ストリームを新しい版のストリームに差し替え、元の段落の位置の文字表示（Tj・TJ・'・"）を取り除く
//! （後ろの文字の位置がずれるときだけ、描画モード 3（不可視）で包んで残す）。元の版は先頭のバイト列のまま残る。
//! 新しい文字は同梱の Noto Sans JP の部分化フォントで、段落の幅で折り返して足す。
//! 限界（shortcut）: 回転したページ・MediaBox の原点が (0,0) でないページは `Unsupported`。
//! フォーム XObject の中の文字は隠せない（一致する文字表示が無ければ `Unsupported`）。同じ BT の中で
//! 移動なしに続けて表示する2つ目以降の位置は推定（送り幅を足さない）。元のフォント・色は引き継がない（黒）。
//! 禁則処理は無い。不可視で残した元の文字は、pdftotext など文字を抜き出す道具には残る。

use lopdf::content::{Content, Operation};
use lopdf::{Document, Object};

use super::{EditUnit, TextBlock};
use crate::font_embed::{EmbeddedFont, append_replacing, embed_subset};
use crate::load::{Limit, Limits, OpenError, open_lopdf};
use crate::save::SaveError;

static FONT: &[u8] = include_bytes!("../../../../assets/fonts/NotoSansJP-wght.ttf");

type M = [f64; 6];
const ID: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// 行列の積（`a` を先に、次に `b` を掛ける。PDF の行ベクトルの向き）。
fn mul(a: M, b: M) -> M {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

fn nums(ops: &[Object]) -> Vec<f64> {
    ops.iter()
        .filter_map(|o| o.as_float_f64().ok())
        .filter(|v| v.is_finite())
        .collect()
}

/// `key` をページから親へたどって探す。
fn inherited(doc: &Document, mut id: lopdf::ObjectId, key: &[u8]) -> Option<Object> {
    for _ in 0..16 {
        let d = doc.get_dictionary(id).ok()?;
        if let Ok(v) = d.get(key) {
            return doc.dereference(v).ok().map(|(_, o)| o.clone());
        }
        id = d.get(b"Parent").ok()?.as_reference().ok()?;
    }
    None
}

/// 段落の位置（左上原点・pt）にある文字表示を不可視にした内容と、隠した数。
fn hide(content: &[u8], block: &TextBlock, height: f64) -> Result<(Vec<u8>, usize), SaveError> {
    let ops = Content::decode(content)
        .map_err(|_| SaveError::Unsupported)?
        .operations;
    let hit = |m: M, ctm: M| {
        let t = mul(m, ctm);
        let (x, y) = (t[4], height - t[5]);
        block.lines.iter().any(|l| {
            (y - l.baseline).abs() <= 0.3 * l.font_size + 0.5 && x >= l.x0 - 1.0 && x <= l.x1 + 1.0
        })
    };
    let (mut ctm, mut tm, mut tlm, mut lead, mut tr) = (ID, ID, ID, 0.0, 0i64);
    let mut stack: Vec<(M, i64, f64)> = Vec::new();
    let mut out: Vec<(Operation, Option<i64>)> = Vec::with_capacity(ops.len());
    let op = |name: &str, operands: Vec<Object>| Operation::new(name, operands);
    for o in ops {
        let n = nums(&o.operands);
        match (o.operator.as_str(), n.as_slice()) {
            // TL も描画状態の一部なので q/Q で戻る。
            ("q", _) => stack.push((ctm, tr, lead)),
            ("Q", _) => {
                if let Some(saved) = stack.pop() {
                    (ctm, tr, lead) = saved;
                }
            }
            ("cm", &[a, b, c, d, e, f]) => ctm = mul([a, b, c, d, e, f], ctm),
            ("BT", _) => (tm, tlm) = (ID, ID),
            ("Tm", &[a, b, c, d, e, f]) => (tm, tlm) = ([a, b, c, d, e, f], [a, b, c, d, e, f]),
            ("Td", &[x, y]) | ("TD", &[x, y]) => {
                if o.operator == "TD" {
                    lead = -y;
                }
                tlm = mul([1.0, 0.0, 0.0, 1.0, x, y], tlm);
                tm = tlm;
            }
            ("TL", &[l]) => lead = l,
            ("Tr", &[r]) => tr = r as i64,
            ("T*", _) => {
                tlm = mul([1.0, 0.0, 0.0, 1.0, 0.0, -lead], tlm);
                tm = tlm;
            }
            _ => {}
        }
        let next_line = matches!(o.operator.as_str(), "'" | "\"");
        if next_line {
            tlm = mul([1.0, 0.0, 0.0, 1.0, 0.0, -lead], tlm);
            tm = tlm;
        }
        let hit = matches!(o.operator.as_str(), "Tj" | "TJ" | "'" | "\"") && hit(tm, ctm);
        out.push((o, hit.then_some(tr)));
    }
    // 取り除いても後ろの文字がずれないとき（次の文字表示の前に位置の指定がある）は消し、そうでなければ不可視にする。
    let mut result: Vec<Operation> = Vec::with_capacity(out.len());
    let mut hidden = 0;
    for i in 0..out.len() {
        let (o, saved) = &out[i];
        let Some(saved) = saved else {
            result.push(o.clone());
            continue;
        };
        hidden += 1;
        let next_line = matches!(o.operator.as_str(), "'" | "\"");
        let safe = out[i + 1..]
            .iter()
            .find_map(|(n, _)| match n.operator.as_str() {
                "Td" | "TD" | "Tm" | "T*" | "BT" | "ET" | "'" | "\"" => Some(true),
                "Tj" | "TJ" => Some(false),
                _ => None,
            })
            .unwrap_or(true);
        // `aw ac string "` は Tw・Tc も設定するので、取り除いても残す。
        if let ("\"", [aw, ac, _]) = (o.operator.as_str(), o.operands.as_slice()) {
            result.extend([op("Tw", vec![aw.clone()]), op("Tc", vec![ac.clone()])]);
        }
        if next_line {
            result.push(op("T*", vec![]));
        }
        if !safe {
            let shown = match next_line {
                true => op("Tj", o.operands.last().cloned().into_iter().collect()),
                false => o.clone(),
            };
            result.extend([
                op("Tr", vec![3.into()]),
                shown,
                op("Tr", vec![(*saved).into()]),
            ]);
        }
    }
    let bytes = Content { operations: result }
        .encode()
        .map_err(|_| SaveError::Unsupported)?;
    Ok((bytes, hidden))
}

/// `text` を行ごとに分ける。`avail(i)` は i 行目に使える幅（pt）。空白で折り返し、空白が無ければ文字の間で折り返す。
fn wrap(font: &EmbeddedFont, text: &str, size: f64, avail: impl Fn(usize) -> f64) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for para in text.split('\n') {
        let (mut cur, mut w) = (String::new(), 0.0);
        let mut brk: Option<(usize, f64)> = None;
        for c in para.chars() {
            let cw = font.advance(c).unwrap_or(1000) as f64 * size / 1000.0;
            if w + cw > avail(lines.len()) && !cur.is_empty() && c != ' ' {
                match brk.take() {
                    Some((i, wi)) => {
                        let rest = cur.split_off(i);
                        lines.push(cur.trim_end_matches(' ').to_string());
                        cur = rest;
                        w -= wi;
                    }
                    None => {
                        lines.push(std::mem::take(&mut cur));
                        w = 0.0;
                    }
                }
            }
            cur.push(c);
            w += cw;
            if c == ' ' {
                brk = Some((cur.len(), w));
            }
        }
        lines.push(cur.trim_end_matches(' ').to_string());
    }
    lines
}

/// `data` の `page` の段落 `block` の文字を `new_text` に置き換えた追記保存のバイト列を返す（先頭の `data.len()` バイトは `data` のまま）。
/// [`EditUnit::Paragraph`] は段落の幅で折り返す（`\n` は段落内の改行）。[`EditUnit::SingleLine`] は折り返さず、`\n` は `Invalid`。
/// 空の `new_text` は段落の文字を消す。`block` は同じファイルの `page_text_blocks` で得たもの。
pub fn edit_block(
    data: &[u8],
    page: usize,
    block: &TextBlock,
    new_text: &str,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    edit_block_reporting(data, page, block, new_text, limits).map(|e| e.bytes)
}

/// [`edit_block_reporting`] の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditOutcome {
    pub bytes: Vec<u8>,
    /// 元の段落に無かった文字（元の部分化フォントには入っていない）。重複なし・出現順。
    /// 空でなければ「代わりのフォントで入れた」と知らせる（AC-017）。
    pub substituted: Vec<char>,
    /// 新しい文字に使ったフォント（同梱の Noto Sans JP）。
    pub font: &'static str,
    /// 元のフォントは引き継がず同梱フォントで入れたので常に true（画面が「代わりのフォント」と知らせる）。
    pub substituted_font: bool,
    /// 1行ずつの編集になるブロックのときの案内（[`super::SINGLE_LINE_NOTICE`]）。
    pub notice: Option<&'static str>,
}

/// 新しい文字の見た目の指定（`None` は既定: 元の大きさ・黒）。フォントは同梱の Noto Sans JP のみ。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TextStyle {
    /// pt。0 より大きく 1000 以下。
    pub font_size: Option<f64>,
    /// RGB（各 0.0〜1.0）。
    pub color: Option<[f64; 3]>,
}

/// 段落からあふれるかを確かめる編集の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditResult {
    Applied(EditOutcome),
    /// 新しい文字が元の段落の行数に収まらない。何も適用しない（ページをまたいでは送らない。AC-016）。
    Overflow {
        lines_needed: usize,
        lines_available: usize,
    },
}

/// [`edit_block`] に加え、代わりのフォントで入れた文字を返す（AC-017）。
/// 元のフォントは引き継がず新しい文字はすべて同梱フォントなので、元の段落に無い文字が「部分化フォントに無い文字」。
/// 限界（shortcut）: 元の段落の文字の集合で判定する（フォント自体の中身は見ない）。
pub fn edit_block_reporting(
    data: &[u8],
    page: usize,
    block: &TextBlock,
    new_text: &str,
    limits: &Limits,
) -> Result<EditOutcome, SaveError> {
    match edit_inner(
        data,
        page,
        block,
        new_text,
        TextStyle::default(),
        false,
        limits,
    )? {
        EditResult::Applied(o) => Ok(o),
        // 確かめない呼び出しでは起きない。
        EditResult::Overflow { .. } => Err(SaveError::Invalid),
    }
}

/// 大きさ・色を指定でき、段落の行数（元の `block.lines.len()`）に収まらなければ `Overflow` を返して適用しない。
/// [`EditUnit::SingleLine`] は折り返さないので常に1行（`Overflow` にならない。`notice` に案内が付く）。
pub fn edit_block_checked(
    data: &[u8],
    page: usize,
    block: &TextBlock,
    new_text: &str,
    style: TextStyle,
    limits: &Limits,
) -> Result<EditResult, SaveError> {
    edit_inner(data, page, block, new_text, style, true, limits)
}

/// ブロックの文字（行をつなぐ。両側が ASCII の英数字のときだけ空白を入れる）。
pub fn block_text(block: &TextBlock) -> String {
    let mut out = String::new();
    for l in &block.lines {
        if out
            .chars()
            .last()
            .is_some_and(|c| c.is_ascii_alphanumeric())
            && l.text
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric())
        {
            out.push(' ');
        }
        out.push_str(&l.text);
    }
    out
}

/// ブロックの文字の `range`（文字単位。`start <= end <= 文字数`）を消す。範囲外は `Invalid`。
pub fn delete_range(
    data: &[u8],
    page: usize,
    block: &TextBlock,
    range: std::ops::Range<usize>,
    style: TextStyle,
    limits: &Limits,
) -> Result<EditResult, SaveError> {
    replace_range(data, page, block, range, "", style, limits)
}

/// ブロックの文字の `range`（文字単位）を `with` に置き換える。範囲外は `Invalid`。
pub fn replace_range(
    data: &[u8],
    page: usize,
    block: &TextBlock,
    range: std::ops::Range<usize>,
    with: &str,
    style: TextStyle,
    limits: &Limits,
) -> Result<EditResult, SaveError> {
    let chars: Vec<char> = block_text(block).chars().collect();
    if range.start > range.end || range.end > chars.len() {
        return Err(SaveError::Invalid);
    }
    let mut text: String = chars[..range.start].iter().collect();
    text.push_str(with);
    text.extend(&chars[range.end..]);
    edit_inner(data, page, block, &text, style, true, limits)
}

/// ブロックの文字の `find`（空は `Invalid`）をすべて `with` に置き換える。
pub fn replace_text(
    data: &[u8],
    page: usize,
    block: &TextBlock,
    find: &str,
    with: &str,
    style: TextStyle,
    limits: &Limits,
) -> Result<EditResult, SaveError> {
    if find.is_empty() {
        return Err(SaveError::Invalid);
    }
    let text = block_text(block).replace(find, with);
    edit_inner(data, page, block, &text, style, true, limits)
}

fn edit_inner(
    data: &[u8],
    page: usize,
    block: &TextBlock,
    new_text: &str,
    style: TextStyle,
    enforce: bool,
    limits: &Limits,
) -> Result<EditResult, SaveError> {
    let first = block.lines.first().ok_or(SaveError::Invalid)?;
    let orig_size = first.font_size;
    let size = style.font_size.unwrap_or(orig_size);
    let color = style.color.unwrap_or([0.0; 3]);
    if !(size.is_finite() && size > 0.0 && size <= 1000.0)
        || !color.iter().all(|c| (0.0..=1.0).contains(c))
    {
        return Err(SaveError::Invalid);
    }
    let single = block.unit == EditUnit::SingleLine;
    if single && new_text.contains('\n') {
        return Err(SaveError::Invalid);
    }
    if new_text.chars().count() > limits.max_text_chars {
        return Err(OpenError::TooLarge(Limit::TextChars).into());
    }
    let doc = open_lopdf(data, "", limits)?;
    let id = *doc
        .get_pages()
        .get(&(u32::try_from(page + 1).map_err(|_| SaveError::NoPage)?))
        .ok_or(SaveError::NoPage)?;
    let rotated = inherited(&doc, id, b"Rotate")
        .and_then(|o| o.as_i64().ok())
        .is_some_and(|r| r % 360 != 0);
    let mb: Vec<f64> = inherited(&doc, id, b"MediaBox")
        .and_then(|o| o.as_array().ok().map(|a| nums(a)))
        .unwrap_or_default();
    let [0.0, 0.0, _, height] = mb[..] else {
        return Err(SaveError::Unsupported);
    };
    if rotated {
        return Err(SaveError::Unsupported);
    }
    let original = doc
        .get_page_content_with_limit(id, limits.max_page_contents_bytes)
        .map_err(|_| SaveError::Unsupported)?;
    let (original, hidden) = hide(&original, block, height)?;
    if hidden == 0 {
        return Err(SaveError::Unsupported);
    }
    let visible: String = new_text.chars().filter(|c| *c != '\n').collect();
    let font = embed_subset(
        FONT,
        "NotoSansJP-Regular",
        if visible.is_empty() { " " } else { &visible },
    )?;
    let right = block.lines.iter().map(|l| l.x1).fold(f64::MIN, f64::max);
    let x_of = |i: usize| match (i, block.lines.get(1)) {
        (0, _) | (_, None) => first.x0,
        (_, Some(l)) => l.x0,
    };
    let lines = if single {
        vec![new_text.to_string()]
    } else {
        wrap(&font, new_text, size, |i| right - x_of(i))
    };
    if enforce && !single && lines.len() > block.lines.len() {
        return Ok(EditResult::Overflow {
            lines_needed: lines.len(),
            lines_available: block.lines.len(),
        });
    }
    if lines.len() > limits.max_text_lines {
        return Err(OpenError::TooLarge(Limit::TextLines).into());
    }
    let leading = block.lines.get(1).map_or(1.2 * size, |l| {
        (l.baseline - first.baseline) * size / orig_size
    });
    let mut content = format!(
        "q {} {} {} rg BT /{} {size} Tf\n",
        color[0],
        color[1],
        color[2],
        font.resource_name()
    );
    for (i, line) in lines.iter().enumerate() {
        if line.is_empty() {
            continue;
        }
        let y = height - (first.baseline + leading * i as f64);
        content += &format!("1 0 0 1 {} {y} Tm {}\n", x_of(i), font.show(line)?);
    }
    content += "ET Q\n";
    let bytes = append_replacing(
        data,
        page,
        &font,
        content.as_bytes(),
        Some(&original),
        limits,
    )?;
    let mut substituted: Vec<char> = Vec::new();
    for c in visible.chars() {
        let known = block.lines.iter().any(|l| l.text.contains(c));
        if !c.is_whitespace() && !known && !substituted.contains(&c) {
            substituted.push(c);
        }
    }
    Ok(EditResult::Applied(EditOutcome {
        bytes,
        substituted,
        font: "Noto Sans JP",
        substituted_font: true,
        notice: single.then_some(super::SINGLE_LINE_NOTICE),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text_edit::TextLine;

    #[test]
    fn mul_is_row_vector_product() {
        let a = [2.0, 3.0, 5.0, 7.0, 11.0, 13.0];
        let b = [17.0, 19.0, 23.0, 29.0, 31.0, 37.0];
        assert_eq!(mul(a, b), [103.0, 125.0, 246.0, 298.0, 517.0, 623.0]);
    }

    /// 基線 100（下から 700）・大きさ 10・x 50〜150 の1行、ページの高さ 800。
    fn block() -> TextBlock {
        TextBlock {
            unit: EditUnit::Paragraph,
            lines: vec![TextLine {
                text: "x".into(),
                x0: 50.0,
                x1: 150.0,
                baseline: 100.0,
                font_size: 10.0,
            }],
        }
    }

    fn run(content: &str) -> (Vec<u8>, usize) {
        hide(content.as_bytes(), &block(), 800.0).unwrap()
    }

    #[test]
    fn hide_hits_only_within_tolerance() {
        for (x, y, n) in [
            (50.0, 696.6, 1),
            (50.0, 696.4, 0),
            (50.0, 703.4, 1),
            (49.5, 700.0, 1),
            (48.5, 700.0, 0),
            (150.5, 700.0, 1),
            (151.5, 700.0, 0),
        ] {
            let c = format!("BT 1 0 0 1 {x} {y} Tm (a) Tj ET");
            assert_eq!(run(&c).1, n, "{x} {y}");
        }
    }

    #[test]
    fn hide_follows_positioning_operators() {
        // どれも文字の位置が (50, 700) になる。
        for c in [
            "q 1 0 0 1 500 0 cm Q BT 1 0 0 1 50 700 Tm (a) Tj ET",
            "1 0 0 1 50 0 cm BT 1 0 0 1 0 700 Tm (a) Tj ET",
            "BT 1 0 0 1 50 732 Tm 0 -16 TD T* (a) Tj ET",
            "BT 16 TL 50 716 Td T* (a) Tj ET",
            "BT 16 TL 50 716 Td 0 0 Td T* (a) Tj ET",
            "BT 16 TL 50 716 Td (a) ' ET",
            "BT 16 TL q 40 TL Q 50 716 Td T* (a) Tj ET",
        ] {
            assert_eq!(run(c).1, 1, "{c}");
        }
    }

    fn normalized(content: &str) -> String {
        let c = Content::decode(content.as_bytes()).unwrap();
        String::from_utf8(c.encode().unwrap()).unwrap()
    }

    #[test]
    fn hide_removes_or_wraps_exactly() {
        // 次が Tj なら不可視で残し（Tr は元の値に戻す）、位置の指定や ET なら消す。
        let (out, n) = run("BT 1 0 0 1 50 700 Tm 1 Tr (a) Tj (b) Tj ET \
             q 2 Tr Q BT 1 0 0 1 50 700 Tm (c) Tj 0 -100 Td (d) Tj ET");
        assert_eq!(n, 3);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            normalized(
                "BT 1 0 0 1 50 700 Tm 1 Tr 3 Tr (a) Tj 1 Tr ET \
                 q 2 Tr Q BT 1 0 0 1 50 700 Tm 0 -100 Td (d) Tj ET"
            )
        );
    }

    #[test]
    fn hide_keeps_spacing_set_by_the_quote_operator() {
        let (out, _) = run("BT 16 TL 50 716 Td 3 1 (a) \" (b) Tj ET");
        assert_eq!(
            String::from_utf8(out).unwrap(),
            normalized("BT 16 TL 50 716 Td 3 Tw 1 Tc T* 3 Tr (a) Tj 0 Tr ET")
        );
    }

    #[test]
    fn wrap_breaks_only_past_the_width() {
        let font = embed_subset(FONT, "NotoSansJP-Regular", "a").unwrap();
        let a = font.advance('a').unwrap() as f64;
        assert_eq!(wrap(&font, "aaa", 1000.0, |_| 2.0 * a), ["aa", "a"]);
        assert_eq!(
            wrap(&font, "aaa", 1000.0, |_| 2.0 * a - 1.0),
            ["a", "a", "a"]
        );
    }
}

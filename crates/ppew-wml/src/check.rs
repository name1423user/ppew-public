//! 出す前の点検（UX-02、AC-036）。調べるだけで文書は変えない。誤検出を避ける側に倒す。
//! shortcut: 見るのは本文（表の中を含む）。`w:sdt` やテキストボックスの中は読み込んでいないので見ない。

use std::collections::HashSet;

use crate::cell_edit::CellAt;
use crate::edit::Pos;
use crate::model::{Block, Document, Paragraph, RevisionKind};
use ppew_core::package::Package;

/// 種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 同じ段落の中の、答えが合わない足し算・引き算。
    Sum,
    /// 書き方の混在（少ない方の書き方を指す）。
    Spelling,
    /// 承諾していない変更。
    Revision,
    /// 返事も解決もしていないコメント。
    Comment,
    /// 空いたままの所。
    Blank,
    /// ファイルに残る作成者・更新者の名前。
    Author,
    /// この PC に無い書体。
    MissingFont,
}

/// 画面が移る先。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// `cell` が `None` なら本文の位置。`Some` ならそのセルの中の位置（`cell_edit` の `Pos`）。
    Text {
        cell: Option<CellAt>,
        from: Pos,
        to: Pos,
    },
    /// コメントの id。
    Comment(i32),
    /// 本文の位置を持たない（作成者名、ヘッダー・脚注の変更など）。
    Document,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub kind: Kind,
    pub place: Place,
    pub message: String,
}

/// 文書を点検する。`package` は開いた .docx（作成者名を読む。新しい文書は `None`）、
/// `installed_fonts` はこの PC の書体の名前（空なら書体は調べない）。上から順に返す。
pub fn check(
    doc: &Document,
    package: Option<&Package>,
    installed_fonts: &[String],
) -> Vec<Finding> {
    let mut paras = vec![];
    for (i, b) in doc.body.iter().enumerate() {
        match b {
            Block::Paragraph(p) => paras.push((None, i, p)),
            Block::Table(t) => {
                for (row, r) in t.rows.iter().enumerate() {
                    for (cell, blocks) in r.cells.iter().enumerate() {
                        let at = CellAt {
                            block: i,
                            row,
                            cell,
                        };
                        for (j, inner) in blocks.iter().enumerate() {
                            // 入れ子の表は、外側のセルの中の表の位置を指す
                            each_para(inner, &mut |p| paras.push((Some(at), j, p)));
                        }
                    }
                }
            }
            Block::Other(_) => {}
        }
    }

    let mut out = vec![];
    let mut spellings = vec![];
    for &(cell, block, p) in &paras {
        // 入れ子の表の段落は文字の位置を持たない
        let nested = cell
            .and_then(|c| c.blocks(doc))
            .is_some_and(|b| matches!(b.get(block), Some(Block::Table(_))));
        let at = |from: usize, to: usize| {
            let pos = |offset| Pos {
                block,
                offset: if nested { 0 } else { offset },
            };
            Place::Text {
                cell,
                from: pos(from),
                to: pos(to),
            }
        };
        let text: Vec<char> = p.runs.iter().flat_map(|r| r.text.chars()).collect();
        let slice = |from: usize, to: usize| text[from..to].iter().collect::<String>();
        for (from, to, right) in wrong_sums(&text) {
            out.push(Finding {
                kind: Kind::Sum,
                place: at(from, to),
                message: format!("計算が合いません: {}（正しくは {right}）", slice(from, to)),
            });
        }
        for (from, to) in blanks(&text) {
            out.push(Finding {
                kind: Kind::Blank,
                place: at(from, to),
                message: format!("空いたままです: {}", slice(from, to)),
            });
        }
        spellings.extend(
            variants(&text)
                .into_iter()
                .map(|(g, f, from, to)| (g, f, at(from, to))),
        );
        for m in &p.revisions {
            let what = match m.kind {
                RevisionKind::Insert => "挿入",
                RevisionKind::Delete => "削除",
                RevisionKind::Format => "書式の変更",
            };
            let end = m.end.min(text.len());
            out.push(Finding {
                kind: Kind::Revision,
                place: at(m.start.min(end), end),
                message: format!("承諾していない{what}があります（{}）", m.author),
            });
        }
    }

    // 混在している組だけ、いちばん多い書き方（同数なら一覧で先の書き方）以外を指す
    for (g, forms) in VARIANTS.iter().enumerate() {
        let count = |f: usize| spellings.iter().filter(|s| (s.0, s.1) == (g, f)).count();
        let Some(main) = (0..forms.len()).rev().max_by_key(|&f| count(f)) else {
            continue;
        };
        for &(_, f, place) in spellings.iter().filter(|s| s.0 == g && s.1 != main) {
            out.push(Finding {
                kind: Kind::Spelling,
                place,
                message: format!(
                    "書き方が混ざっています: 「{}」と「{}」",
                    forms[f], forms[main]
                ),
            });
        }
    }

    for c in &doc.comments {
        if c.parent.is_none() && !c.resolved && !doc.comments.iter().any(|r| r.parent == Some(c.id))
        {
            out.push(Finding {
                kind: Kind::Comment,
                place: Place::Comment(c.id),
                message: format!("返事をしていないコメントがあります（{}）", c.author),
            });
        }
    }

    let elsewhere: usize = doc
        .headers_footers
        .iter()
        .map(|h| &h.blocks)
        .chain(doc.footnotes.iter().map(|f| &f.blocks))
        .map(|blocks| {
            let mut n = 0;
            blocks
                .iter()
                .for_each(|b| each_para(b, &mut |p| n += p.revisions.len()));
            n
        })
        .sum();
    if elsewhere > 0 {
        out.push(Finding {
            kind: Kind::Revision,
            place: Place::Document,
            message: format!(
                "ヘッダー・フッター・脚注に承諾していない変更が {elsewhere} 件あります"
            ),
        });
    }

    if let Some(xml) = package.and_then(|p| p.read_xml_part("/docProps/core.xml").ok()) {
        for (label, name) in authors(&xml) {
            out.push(Finding {
                kind: Kind::Author,
                place: Place::Document,
                message: format!("ファイルに{label}の名前が入っています: {name}"),
            });
        }
    }

    if !installed_fonts.is_empty() {
        missing_fonts(doc, &paras, installed_fonts, &mut out);
    }

    // 上から順。位置の無いものは最後（安定な並べ替え）
    out.sort_by_key(|f| match f.place {
        Place::Text { cell, from, .. } => match cell {
            Some(c) => (c.block, c.row, c.cell, from),
            None => (from.block, 0, 0, from),
        },
        Place::Comment(id) => {
            let range = doc
                .comments
                .iter()
                .find(|c| c.id == id)
                .and_then(|c| c.range);
            match range {
                Some((from, _)) => (from.block, 0, 0, from),
                None => (
                    usize::MAX,
                    0,
                    0,
                    Pos {
                        block: 0,
                        offset: 0,
                    },
                ),
            }
        }
        Place::Document => (
            usize::MAX,
            0,
            0,
            Pos {
                block: 0,
                offset: 0,
            },
        ),
    });
    out
}

fn each_para<'a>(block: &'a Block, f: &mut impl FnMut(&'a Paragraph)) {
    match block {
        Block::Paragraph(p) => f(p),
        Block::Table(t) => t
            .rows
            .iter()
            .flat_map(|r| &r.cells)
            .flatten()
            .for_each(|b| each_para(b, f)),
        Block::Other(_) => {}
    }
}

/// 全角の数字と記号を半角にする（1文字は1文字のまま。位置がずれない）。
fn half(c: char) -> char {
    match c {
        '０'..='９' => char::from(b'0' + (u32::from(c) - u32::from('０')) as u8),
        '＋' => '+',
        '－' | '−' => '-',
        '＝' => '=',
        '，' => ',',
        '．' => '.',
        '（' => '(',
        '）' => ')',
        '　' => ' ',
        _ => c,
    }
}

const SCALE: i128 = 1_000_000;
const UNITS: &[&str] = &[
    "千円", "万円", "億円", "時間", "円", "人", "名", "個", "件", "本", "枚", "台", "点", "分",
    "km", "kg", "g",
];

fn skip_space(t: &[char], mut i: usize) -> usize {
    while t.get(i) == Some(&' ') {
        i += 1;
    }
    i
}

/// `i` からの「数（と単位）」。`(値×SCALE, 小数の桁, 単位, 終わり)`。
fn term(t: &[char], mut i: usize) -> Option<(i128, usize, Option<&'static str>, usize)> {
    if matches!(t.get(i), Some('¥' | '￥')) {
        i += 1;
    }
    let digit = |i: usize| t.get(i).and_then(|c| c.to_digit(10));
    let (mut v, mut n) = (0i128, 0);
    loop {
        if let Some(d) = digit(i) {
            v = v * 10 + i128::from(d);
            n += 1;
            i += 1;
        } else if n > 0 && t.get(i) == Some(&',') && (1..=3).all(|k| digit(i + k).is_some()) {
            i += 1;
        } else {
            break;
        }
        if n > 15 {
            return None;
        }
    }
    if n == 0 {
        return None;
    }
    v *= SCALE;
    let mut places = 0;
    if t.get(i) == Some(&'.') && digit(i + 1).is_some() {
        i += 1;
        let mut unit = SCALE;
        while let Some(d) = digit(i) {
            unit /= 10;
            if unit == 0 {
                return None;
            }
            v += i128::from(d) * unit;
            places += 1;
            i += 1;
        }
    }
    let unit = UNITS
        .iter()
        .find(|u| u.chars().enumerate().all(|(k, c)| t.get(i + k) == Some(&c)));
    i += unit.map_or(0, |u| u.chars().count());
    Some((v, places, unit.copied(), i))
}

fn is_operator(c: char) -> bool {
    matches!(
        c,
        '+' | '-' | '=' | '×' | '÷' | '*' | '/' | '^' | '%' | '％'
    )
}

/// 式がここから始まってよいか（前の文字で、式や数の途中なら始めない）。
fn can_start(t: &[char], i: usize) -> bool {
    let mut before = t[..i].iter().rev().copied().skip_while(|&c| c == ' ');
    let mut prev = before.next();
    if prev == Some('(') {
        prev = before.find(|&c| c != ' ');
    }
    !prev.is_some_and(|c| {
        is_operator(c) || c.is_ascii_alphanumeric() || "¥￥.,)約万億兆千百時間分秒√".contains(c)
    })
}

/// `a ± b … = c` の形で答えが違う所。`(始まり, 終わり, 正しい答え)`。
fn wrong_sums(text: &[char]) -> Vec<(usize, usize, String)> {
    let t: Vec<char> = text.iter().map(|&c| half(c)).collect();
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        match sum_at(&t, i) {
            Some((end, right)) => {
                if let Some(right) = right {
                    out.push((i, end, right));
                }
                i = end;
            }
            None => i += 1,
        }
    }
    out
}

fn sum_at(t: &[char], start: usize) -> Option<(usize, Option<String>)> {
    if !(t[start].is_ascii_digit() || matches!(t[start], '¥' | '￥')) || !can_start(t, start) {
        return None;
    }
    let (mut total, mut places, mut unit, mut i) = term(t, start)?;
    let mut ops = 0;
    loop {
        let at = skip_space(t, i);
        let sign = match t.get(at) {
            Some('+') => 1,
            Some('-') => -1,
            Some('=') if ops > 0 => {
                i = at + 1;
                break;
            }
            _ => return None,
        };
        let (v, p, u, end) = term(t, skip_space(t, at + 1))?;
        if unit.is_some() && u.is_some() && unit != u {
            return None;
        }
        total = total.checked_add(sign * v)?;
        (places, unit, i, ops) = (places.max(p), unit.or(u), end, ops + 1);
    }
    let mut from = skip_space(t, i);
    let negative = t.get(from) == Some(&'-');
    from += usize::from(negative);
    let (v, _, u, end) = term(t, from)?;
    let next = skip_space(t, end);
    let goes_on = t.get(next).is_some_and(|&c| is_operator(c))
        // 「=3万」「=1時間30分」のように答えが続く書き方は読めないので見ない
        || t.get(end)
            .is_some_and(|&c| c.is_ascii_digit() || "万億兆千百.,割".contains(c));
    if goes_on || (unit.is_some() && u.is_some() && unit != u) {
        return None;
    }
    let v = if negative { -v } else { v };
    let right = (total != v).then(|| format_scaled(total, places, unit.or(u)));
    Some((end, right))
}

fn format_scaled(v: i128, places: usize, unit: Option<&str>) -> String {
    let a = v.unsigned_abs();
    let int = (a / SCALE.unsigned_abs()).to_string();
    let mut s = String::from(if v < 0 { "-" } else { "" });
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) {
            s.push(',');
        }
        s.push(c);
    }
    if places > 0 {
        let frac = format!("{:06}", a % SCALE.unsigned_abs());
        s.push('.');
        s.push_str(&frac[..places]);
    }
    s.push_str(unit.unwrap_or(""));
    s
}

/// 「＿＿」「___」「○○」のような明らかな空欄。
fn blanks(text: &[char]) -> Vec<(usize, usize)> {
    let circle = |c: char| matches!(c, '○' | '〇' | '◯' | '●');
    let numeral = |c: Option<&char>| c.is_some_and(|&c| "一二三四五六七八九十百千".contains(c));
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        let mut j = i + 1;
        if circle(c) {
            while text.get(j).is_some_and(|&d| circle(d)) {
                j += 1;
            }
            // 「●●○○○」は評価の印、「二〇〇五」は数字
            let same = text[i..j].iter().all(|&d| (d == '●') == (c == '●'));
            if j - i >= 2 && same && !numeral(text[..i].last()) && !numeral(text.get(j)) {
                out.push((i, j));
            }
        } else if c == '_' || c == '＿' {
            while text.get(j) == Some(&c) {
                j += 1;
            }
            // 半角は `__init__` などがあるので3つ以上で、英数字に挟まれていないもの
            let word = |d: Option<&char>| d.is_some_and(char::is_ascii_alphanumeric);
            let blank = if c == '＿' {
                j - i >= 2
            } else {
                j - i >= 3 && !word(text[..i].last()) && !word(text.get(j))
            };
            if blank {
                out.push((i, j));
            }
        }
        i = j;
    }
    out
}

/// 書き方の組。文法で使い分ける語（「下さい／ください」など）は入れない。
const VARIANTS: &[&[&str]] = &[
    &["子ども", "子供", "こども"],
    &["できる", "出来る"],
    &["分かる", "わかる"],
    &["問い合わせ", "問合せ", "問い合せ"],
    &["打ち合わせ", "打合せ", "打ち合せ"],
    &["申し込み", "申込み"],
    &["引っ越し", "引越し"],
    &["コンピューター", "コンピュータ"],
    &["サーバー", "サーバ"],
    &["ユーザー", "ユーザ"],
];

/// `(組, 書き方, 始まり, 終わり)`。同じ組では長い書き方を先に当てる。
fn variants(text: &[char]) -> Vec<(usize, usize, usize, usize)> {
    let starts = |i: usize, w: &str| {
        w.chars()
            .enumerate()
            .all(|(k, c)| text.get(i + k) == Some(&c))
    };
    let mut out = vec![];
    for (g, forms) in VARIANTS.iter().enumerate() {
        let mut i = 0;
        while i < text.len() {
            let hit = forms
                .iter()
                .enumerate()
                .filter(|(_, w)| starts(i, w))
                .max_by_key(|(_, w)| w.chars().count());
            let Some((f, w)) = hit else {
                i += 1;
                continue;
            };
            let end = i + w.chars().count();
            // 「こどもの日」「こども園」などの決まった名前は数えない
            let name = *w == "こども" && ["の日", "園", "庁", "会"].iter().any(|s| starts(end, s));
            if !name {
                out.push((g, f, i, end));
            }
            i = end;
        }
    }
    out
}

/// docProps/core.xml の作成者と最終更新者。壊れていたら読めた所まで。
fn authors(xml: &[u8]) -> Vec<(&'static str, String)> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_reader(xml);
    let mut out: Vec<(&'static str, String)> = vec![];
    let mut inside = false;
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => {
                let label = match e.local_name().as_ref() {
                    b"creator" => Some("作成者"),
                    b"lastModifiedBy" => Some("最後に保存した人"),
                    _ => None,
                };
                inside = label.is_some();
                if let Some(l) = label {
                    out.push((l, String::new()));
                }
            }
            Ok(Event::Text(t)) if inside => {
                if let (Some(a), Ok(s)) = (out.last_mut(), t.decode()) {
                    a.1.push_str(&s);
                }
            }
            Ok(Event::GeneralRef(g)) if inside => {
                let c = match g.decode().as_deref() {
                    Ok("amp") => Some('&'),
                    Ok("lt") => Some('<'),
                    Ok("gt") => Some('>'),
                    Ok("quot") => Some('"'),
                    Ok("apos") => Some('\''),
                    _ => g.resolve_char_ref().ok().flatten(),
                };
                if let (Some(a), Some(c)) = (out.last_mut(), c) {
                    a.1.push(c);
                }
            }
            Ok(Event::End(_)) => inside = false,
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out.retain(|a| !a.1.trim().is_empty());
    out
}

/// 同じ書体の日本語名と英語名（一覧がどちらか片方でも「ある」とする）。
const SAME_FONT: &[(&str, &str)] = &[
    ("ms明朝", "msmincho"),
    ("msp明朝", "mspmincho"),
    ("msゴシック", "msgothic"),
    ("mspゴシック", "mspgothic"),
    ("游明朝", "yumincho"),
    ("游ゴシック", "yugothic"),
    ("メイリオ", "meiryo"),
];

/// 比べる用の名前（全角英数字・大文字小文字・空白の違いと、日本語名を無視する）。
fn font_key(name: &str) -> String {
    let k: String = name
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '！'..='～' => char::from_u32(u32::from(c) - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .collect::<String>()
        .to_lowercase();
    SAME_FONT
        .iter()
        .find(|s| s.0 == k)
        .map_or(k, |s| s.1.to_string())
}

/// 本文の文字に実際に当たる書体だけを見る（使っていないスタイルの書体は数えない）。
fn missing_fonts(
    doc: &Document,
    paras: &[(Option<CellAt>, usize, &Paragraph)],
    installed: &[String],
    out: &mut Vec<Finding>,
) {
    let mut seen: HashSet<String> = installed.iter().map(|f| font_key(f)).collect();
    for &(cell, block, p) in paras {
        let style = doc.resolve_style(p.style_id.as_deref());
        let base = style.map_or_else(
            || doc.default_face.clone(),
            |s| s.face.or(&doc.default_face),
        );
        let mut offset = 0;
        for r in &p.runs {
            let from = offset;
            offset += r.text.chars().count();
            let face = r.face.or(&base);
            let latin = r.text.chars().any(|c| c.is_ascii_graphic());
            let asian = !r.text.is_ascii();
            let names = match &r.font {
                Some(f) if latin || asian => [Some(f.clone()), None],
                _ => [
                    face.latin.filter(|_| latin),
                    face.east_asia.filter(|_| asian),
                ],
            };
            for name in names.into_iter().flatten() {
                // `+` はテーマの指定。テーマに無ければ分からないので数えない
                let name = match name.strip_prefix('+') {
                    Some(key) => match doc.theme_fonts.get(key).or(doc.theme_fonts.get(&name)) {
                        Some(n) => n.clone(),
                        None => continue,
                    },
                    None => name,
                };
                // 名前が違うだけの同じ書体があれば、無いとは言わない。
                let same = ppew_core::layout::same_families(&name)
                    .any(|s| installed.iter().any(|f| font_key(f) == font_key(s)));
                if !name.is_empty() && !same && seen.insert(font_key(&name)) {
                    let pos = |offset| Pos { block, offset };
                    out.push(Finding {
                        kind: Kind::MissingFont,
                        place: Place::Text {
                            cell,
                            from: pos(from),
                            to: pos(offset),
                        },
                        message: format!("この PC に無い書体です: {name}"),
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    fn sums(s: &str) -> Vec<String> {
        wrong_sums(&chars(s)).into_iter().map(|w| w.2).collect()
    }

    #[test]
    fn sums_only_report_clear_mistakes() {
        assert_eq!(sums("420-372.9=47"), ["47.1"]);
        assert_eq!(
            sums("計３０，０００円＋５０，０００円＝９０，０００円です"),
            ["80,000円"]
        );
        assert_eq!(sums("（1 + 2 = 4）、3+4=7、5-8=-2"), ["3", "-3"]);
        for ok in [
            "420 - 372.9 = 47.1",
            "2×3+4=10",
            "2×(3+4)=14",
            "1万+5000=15000",
            "1時間30分+40分=2時間10分",
            "1万円+500円=10500円",
            "1+2=3万",
            "A1-2=5",
            "x=1+2=約4",
            "10%+20%=40%",
            "2020-2021年度",
            "1+2=3+1",
        ] {
            assert_eq!(sums(ok), Vec::<String>::new(), "{ok}");
        }
    }

    #[test]
    fn blanks_skip_ratings_and_numbers() {
        let n = |s: &str| blanks(&chars(s)).len();
        assert_eq!(n("○○様、＿＿円、担当: ___"), 3);
        assert_eq!(n("評価●●○○○、二〇〇五年、__init__、a___b、○と×"), 0);
    }
}

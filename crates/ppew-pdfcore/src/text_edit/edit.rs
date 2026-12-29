//! 段落の文字の編集（PD-M1-7b、POC-003）。追記保存で、元の段落の文字を隠して新しい文字を足す。
//!
//! 隠し方: ページの内容ストリームを新しい版のストリームに差し替え、元の段落の位置の文字表示（Tj・TJ・'・"）を取り除く
//! 後ろに位置の指定なしで文字表示が続くときは、消した送り幅ぶんの `[n] TJ` を代わりに入れる（送り幅は hayro で測る）。
//! 送り幅が測れないときだけ描画モード 3（不可視）で包んで残し、[`super::RESIDUE_NOTICE`] で知らせる。
//! 元の版は追記保存の先頭のバイト列のまま残る。
//! 新しい文字は同梱の Noto Sans JP の部分化フォントで、段落の幅で折り返して足す。
//! 位置は表示の座標（回転と切り抜きを反映した左上原点）で扱い、書くときにページの座標へ戻す。
//! 限界（shortcut）: 画面で横向き・斜め・縦書きに見える文字は直せない。
//! フォーム XObject の中の文字は隠せない（一致する文字表示が無ければ `Unsupported`）。元のフォントは引き継がない。
//! 色は指定が無ければ、消した最初の文字の塗りの色を引き継ぐ（shortcut: 段落の中の色分けと、線だけの文字の線の色は持たない）。
//! 禁則処理は無い。タグ付き PDF の構造ツリーや `/Properties` の名前で指す `ActualText` は消さない。

use std::collections::{BTreeMap, BTreeSet};

use hayro::kurbo::{Affine, Point, Rect};
use hayro_interpret::font::GlyphRun;
use hayro_interpret::hayro_cmap::WritingMode;
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, SoftMask, TransformExt, interpret_page,
};
use lopdf::content::{Content, Operation};
use lopdf::{Document, Object};

use super::{EditUnit, TextBlock};
use crate::font_embed::{
    EmbeddedFont, append_replacing, embed_subset, embed_subset_at, embed_weight,
};
use crate::load::{Limit, Limits, OpenError, guard, open_hayro, open_lopdf};
use crate::render::page_only_settings;
use crate::save::SaveError;
use crate::system_fonts::{self, Family, family_of};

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

/// 文字表示の演算子で、空でない文字列を持つか。
fn has_text(o: &Operation) -> bool {
    fn any(o: &Object) -> bool {
        match o {
            Object::String(s, _) => !s.is_empty(),
            Object::Array(a) => a.iter().any(any),
            _ => false,
        }
    }
    matches!(o.operator.as_str(), "Tj" | "TJ" | "'" | "\"") && o.operands.iter().any(any)
}

/// `ops[i]` の後、位置の指定より先に次の文字表示が来るか（`ops[i]` を取り除くと後ろがずれる）。
fn followed(ops: &[Operation], i: usize) -> bool {
    ops[i + 1..]
        .iter()
        .find_map(|n| match n.operator.as_str() {
            "Td" | "TD" | "Tm" | "T*" | "BT" | "ET" | "'" | "\"" => Some(false),
            "Tj" | "TJ" => Some(true),
            _ => None,
        })
        .unwrap_or(false)
}

/// 改行や Tw・Tc の設定を除いた、文字を出すだけの演算子にする。
fn bare_show(o: &Operation) -> Operation {
    match o.operator.as_str() {
        "'" | "\"" => Operation::new("Tj", o.operands.last().cloned().into_iter().collect()),
        _ => o.clone(),
    }
}

/// 送り幅を測る下見の内容の、1件ごとの縦の間隔（pt）。ページの大きさより十分大きくする。
const PROBE_GAP: f64 = 100_000.0;

/// 送り幅を測る内容。文字の状態だけを元の順で流し、`targets[k]` の所で y = -k × 間隔 に
/// 「文字列 文字列 `[-1000] TJ` 文字列」を置く（2つ目までの距離が送り幅、その次との差が 1000 の位置合わせの幅）。
fn probe_content(ops: &[Operation], targets: &[usize]) -> Vec<Operation> {
    let op = Operation::new;
    let mut out = Vec::new();
    let mut k = 0;
    for (i, o) in ops.iter().enumerate() {
        match (o.operator.as_str(), o.operands.as_slice()) {
            ("q" | "Q" | "gs" | "Tf" | "Tc" | "Tw" | "Tz", _) => out.push(o.clone()),
            ("\"", [aw, ac, _]) => {
                out.extend([op("Tw", vec![aw.clone()]), op("Tc", vec![ac.clone()])]);
            }
            _ => {}
        }
        if targets.get(k) != Some(&i) {
            continue;
        }
        let y = -PROBE_GAP * k as f64;
        let show = bare_show(o);
        out.extend([
            op("BT", vec![]),
            op("Tr", vec![0.into()]),
            op(
                "Tm",
                [1.0, 0.0, 0.0, 1.0, 0.0, y].map(Object::Real).to_vec(),
            ),
            show.clone(),
            show.clone(),
            op("TJ", vec![Object::Array(vec![(-1000).into()])]),
            show,
            op("ET", vec![]),
        ]);
        k += 1;
    }
    out
}

/// 送り幅（テキスト空間）と、それと同じだけ進む TJ の数値。
type Advance = Option<(f64, f64)>;

/// 下見の1件のグリフの x（3回ぶん）から送り幅を出す。横書きで読めないときは `None`。
fn advance_of(xs: &[f64]) -> Advance {
    let n = xs.len() / 3;
    if n == 0 || xs.len() != 3 * n {
        return None;
    }
    let a = xs[n] - xs[0];
    let unit = xs[2 * n] - xs[n] - a;
    if a.abs() < 1e-4 {
        Some((0.0, 0.0))
        // mutants: equivalent — |a| >= 1e-4 なので unit が 1e-6 近くなら 2^-66 の倍数で、1e-6 ちょうどにならない
    } else if unit.abs() < 1e-6 {
        None
    } else {
        Some((a, -a * 1000.0 / unit))
    }
}

/// 下見のグリフの原点を、件ごとに集める。
struct Positions {
    left: usize,
    xs: BTreeMap<i64, Vec<f64>>,
}

impl<'a> Device<'a> for Positions {
    fn draw_path(&mut self, _: &hayro::kurbo::BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        // 縦書きは測らない（呼び出し側は不可視で残す）。
        if !matches!(run.writing_mode(), WritingMode::Horizontal) {
            return;
        }
        for g in run.glyphs() {
            let Some(left) = self.left.checked_sub(1) else {
                return;
            };
            self.left = left;
            let p = (props.transform * g.transform()) * Point::ORIGIN;
            let k = (-p.y / PROBE_GAP).round() as i64;
            self.xs.entry(k).or_default().push(p.x);
        }
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

/// `probe` をページの内容にした一時の版を hayro で解釈して、`count` 件の送り幅を返す。
fn measure(
    data: &[u8],
    page: usize,
    font: &EmbeddedFont,
    probe: &[u8],
    count: usize,
    limits: &Limits,
) -> Result<Vec<Advance>, SaveError> {
    let bytes = append_replacing(data, page, font, b"", Some(probe), limits)?;
    let pdf = open_hayro(bytes, "", limits)?;
    let positions = guard(|| {
        let page = pdf.pages().get(page).ok_or(OpenError::Invalid)?;
        let cache = InterpreterCache::new();
        let mut ctx = Context::new(
            // ページの座標のまま測る（回転していても送りは x の向き）。
            Affine::IDENTITY,
            Rect::new(0.0, 0.0, f64::from(u16::MAX), f64::from(u16::MAX)),
            &cache,
            page.xref(),
            // 注釈の文字が混じると送り幅の測定が狂う。
            page_only_settings(),
        );
        let mut p = Positions {
            left: limits.max_text_chars.saturating_mul(3),
            xs: BTreeMap::new(),
        };
        interpret_page(page, &mut ctx, &mut p);
        Ok(p)
    })?;
    Ok((0..count)
        .map(|k| positions.xs.get(&(k as i64)).and_then(|x| advance_of(x)))
        .collect())
}

/// `q` で積む描画状態（CTM・Tr・TL・文字の大きさ・横の倍率・フォント）。
type Saved = (M, i64, f64, f64, f64, Option<Vec<u8>>, Vec<Operation>);

/// [`hide`] の結果。
struct Hidden {
    content: Vec<u8>,
    count: usize,
    /// 消した最初の文字表示のフォント（`/Resources /Font` の名前）。
    font: Option<Vec<u8>>,
    /// 消した最初の文字表示の塗りの色を決める演算子（既定の黒なら空）。
    fill: Vec<Operation>,
    /// 送り幅が測れず、不可視で残した文字がある。
    residue: bool,
}

/// 内容を最後まで読む。書き直すと消える所がある内容は断る（lopdf は読めない所で黙って打ち切り、
/// `CCITTFax` などのインライン画像は中身を捨てる）。
fn decode_whole(content: &[u8]) -> Result<Vec<Operation>, SaveError> {
    let mut marked = content.to_vec();
    marked.extend_from_slice(b"\n/PpewEnd MP\n");
    let mut ops = Content::decode(&marked)
        .map_err(|_| SaveError::Unsupported)?
        .operations;
    let whole = ops.pop().is_some_and(|o| {
        o.operator == "MP" && o.operands.first().and_then(|n| n.as_name().ok()) == Some(b"PpewEnd")
    });
    let lost = ops
        .iter()
        .any(|o| o.operator == "BI" && o.operands.is_empty());
    if !whole || lost {
        return Err(SaveError::Unsupported);
    }
    Ok(ops)
}

/// 全体を `q` `Q` で包み、閉じ忘れも閉じる。後ろに足す新しい文字が、元の内容の座標や色の影響を受けないように。
fn isolate(ops: Vec<Operation>) -> Vec<Operation> {
    let (mut depth, mut text) = (0usize, false);
    for o in &ops {
        match o.operator.as_str() {
            "q" => depth += 1,
            "Q" => depth = depth.saturating_sub(1),
            "BT" => text = true,
            "ET" => text = false,
            _ => {}
        }
    }
    let op = |name| Operation::new(name, vec![]);
    let mut out = vec![op("q")];
    out.extend(ops);
    out.extend(text.then(|| op("ET")));
    out.extend((0..=depth).map(|_| op("Q")));
    out
}

/// 段落の位置（左上原点・pt）にある文字表示を取り除いた内容を返す。
/// `measure` は下見の内容と件数を受けて、件ごとの送り幅を返す。
fn hide(
    content: &[u8],
    block: &TextBlock,
    to_display: Affine,
    measure: impl FnOnce(&[u8], usize) -> Result<Vec<Advance>, SaveError>,
) -> Result<Hidden, SaveError> {
    let ops = decode_whole(content)?;
    let hit = |m: M, ctm: M| {
        let t = mul(m, ctm);
        let Point { x, y } = to_display * Point::new(t[4], t[5]);
        block.lines.iter().any(|l| {
            (y - l.baseline).abs() <= 0.3 * l.font_size + 0.5 && x >= l.x0 - 1.0 && x <= l.x1 + 1.0
        })
    };
    let encode = |operations| {
        Content { operations }
            .encode()
            .map_err(|_| SaveError::Unsupported)
    };
    let targets: Vec<usize> = (0..ops.len())
        .filter(|&i| has_text(&ops[i]) && followed(&ops, i))
        .collect();
    let advances = if targets.is_empty() {
        Vec::new()
    } else {
        measure(&encode(probe_content(&ops, &targets))?, targets.len())?
    };
    let advance = |i: usize| -> Advance {
        let k = targets.binary_search(&i).ok()?;
        advances.get(k).copied().flatten()
    };

    let (mut ctm, mut tm, mut tlm, mut lead, mut tr) = (ID, ID, ID, 0.0, 0i64);
    // 文字の無い TJ（位置合わせだけ）の送り幅に使う文字の大きさと横の倍率。
    // shortcut: 文字の大きさは Tf だけを見る（`gs` の /Font で指定する PDF は稀）。出たら下見で測る。
    let (mut size, mut scale) = (0.0, 1.0);
    let mut face: Option<Vec<u8>> = None;
    let mut first_face: Option<Vec<u8>> = None;
    let mut fill: Vec<Operation> = Vec::new();
    let mut first_fill: Vec<Operation> = Vec::new();
    let mut stack: Vec<Saved> = Vec::new();
    // 開いているマーク付き内容と、消した文字を含むもの（`ops` の番号）。
    let mut marked: Vec<usize> = Vec::new();
    let mut touched: BTreeSet<usize> = BTreeSet::new();
    let mut hits: BTreeMap<usize, i64> = BTreeMap::new();
    for (i, o) in ops.iter().enumerate() {
        let n = nums(&o.operands);
        match (o.operator.as_str(), n.as_slice()) {
            // TL も描画状態の一部なので q/Q で戻る。
            ("q", _) => stack.push((ctm, tr, lead, size, scale, face.clone(), fill.clone())),
            ("Q", _) => {
                if let Some(saved) = stack.pop() {
                    (ctm, tr, lead, size, scale, face, fill) = saved;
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
            ("Tf", &[s]) => {
                size = s;
                face = o
                    .operands
                    .first()
                    .and_then(|o| o.as_name().ok())
                    .map(<[u8]>::to_vec);
            }
            ("Tz", &[z]) => scale = z / 100.0,
            ("g" | "rg" | "k" | "cs", _) => fill = vec![o.clone()],
            ("sc" | "scn", _) => {
                fill.retain(|p| p.operator == "cs");
                fill.push(o.clone());
            }
            ("T*", _) => {
                tlm = mul([1.0, 0.0, 0.0, 1.0, 0.0, -lead], tlm);
                tm = tlm;
            }
            ("BMC" | "BDC", _) => marked.push(i),
            ("EMC", _) => {
                marked.pop();
            }
            _ => {}
        }
        if matches!(o.operator.as_str(), "'" | "\"") {
            tlm = mul([1.0, 0.0, 0.0, 1.0, 0.0, -lead], tlm);
            tm = tlm;
        }
        if has_text(o) {
            if hit(tm, ctm) {
                if hits.is_empty() {
                    first_fill.clone_from(&fill);
                }
                hits.insert(i, tr);
                if first_face.is_none() {
                    first_face.clone_from(&face);
                }
                touched.extend(&marked);
            }
            if let Some((a, _)) = advance(i) {
                tm = mul([1.0, 0.0, 0.0, 1.0, a, 0.0], tm);
            }
        } else if let ("TJ", [Object::Array(a)]) = (o.operator.as_str(), o.operands.as_slice()) {
            let a = -nums(a).iter().sum::<f64>() / 1000.0 * size * scale;
            tm = mul([1.0, 0.0, 0.0, 1.0, a, 0.0], tm);
        }
    }

    let op = Operation::new;
    let mut result: Vec<Operation> = Vec::with_capacity(ops.len());
    let mut residue = false;
    for (i, o) in ops.iter().enumerate() {
        let Some(&saved) = hits.get(&i) else {
            let mut o = o.clone();
            // 代わりの文字（ActualText など）にも消した文字が入っている。
            if touched.contains(&i)
                && let Some(Object::Dictionary(d)) = o.operands.get_mut(1)
            {
                for key in [&b"ActualText"[..], b"Alt", b"E"] {
                    d.remove(key);
                }
            }
            result.push(o);
            continue;
        };
        // `aw ac string "` は Tw・Tc も設定するので、取り除いても残す。
        if let ("\"", [aw, ac, _]) = (o.operator.as_str(), o.operands.as_slice()) {
            result.extend([op("Tw", vec![aw.clone()]), op("Tc", vec![ac.clone()])]);
        }
        if matches!(o.operator.as_str(), "'" | "\"") {
            result.push(op("T*", vec![]));
        }
        if !followed(&ops, i) {
            continue;
        }
        match advance(i) {
            Some((_, 0.0)) => {}
            Some((_, n)) => result.push(op("TJ", vec![Object::Array(vec![Object::Real(n)])])),
            None => {
                residue = true;
                result.extend([
                    op("Tr", vec![3.into()]),
                    bare_show(o),
                    op("Tr", vec![saved.into()]),
                ]);
            }
        }
    }
    Ok(Hidden {
        content: encode(isolate(result))?,
        count: hits.len(),
        font: first_face,
        fill: first_fill,
        residue,
    })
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
    /// 新しい文字に使ったフォントの名前（同梱の Noto Sans JP か、OS の書体）。
    pub font: String,
    /// 元のフォントは引き継がず同梱フォントで入れたので常に true（画面が「代わりのフォント」と知らせる）。
    pub substituted_font: bool,
    /// 消した文字がファイル内に残るとき [`super::RESIDUE_NOTICE`]、そうでなく1行ずつの編集になるブロックなら
    /// [`super::SINGLE_LINE_NOTICE`]。
    pub notice: Option<&'static str>,
}

/// 新しい文字に選べるフォント。同梱は Noto Sans JP（ゴシック）。明朝などは OS のフォント
/// （[`crate::system_fonts::available`]）から選ぶ。Noto の太字は可変フォントの太さ 700、斜体は傾けて作る。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FontChoice {
    /// 元の文字の太字・斜体に合わせる。
    #[default]
    Auto,
    Regular,
    Bold,
    Italic,
    BoldItalic,
    /// [`crate::system_fonts::available`] の i 番目の OS のフォント。使えない・文字が無いときは Noto Sans JP。
    System(usize),
}

/// 画面の一覧用の（選択肢, 表示名）。OS の書体は [`font_choices`] で足す。
pub const FONT_CHOICES: [(FontChoice, &str); 5] = [
    (FontChoice::Auto, "元のフォントに合わせる"),
    (FontChoice::Regular, "Noto Sans JP"),
    (FontChoice::Bold, "Noto Sans JP 太字"),
    (FontChoice::Italic, "Noto Sans JP 斜体"),
    (FontChoice::BoldItalic, "Noto Sans JP 太字斜体"),
];

/// 画面の一覧用の（選択肢, 表示名）。[`FONT_CHOICES`] に、この PC で見つかった OS の書体を足した物。
pub fn font_choices() -> Vec<(FontChoice, &'static str)> {
    let mut v: Vec<_> = FONT_CHOICES.to_vec();
    v.extend(
        crate::system_fonts::available()
            .into_iter()
            .enumerate()
            .map(|(i, f)| (FontChoice::System(i), f.label)),
    );
    v
}

/// ページの `/Resources` のフォント `name` の（太字, 斜体, 系統）。分からなければ通常のゴシック。
fn face_of(doc: &Document, page: lopdf::ObjectId, name: &[u8]) -> (bool, bool, Family) {
    let dict = |o: &Object| {
        doc.dereference(o)
            .ok()
            .and_then(|(_, o)| o.as_dict().ok().cloned())
    };
    let font = inherited(doc, page, b"Resources")
        .and_then(|r| dict(&r))
        .and_then(|r| r.get(b"Font").ok().and_then(&dict))
        .and_then(|f| f.get(name).ok().and_then(&dict));
    let Some(font) = font else {
        return (false, false, Family::Sans);
    };
    // Type0 の字形の説明は子フォントの方にある。
    let child = font
        .get(b"DescendantFonts")
        .ok()
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_array().ok()?.first())
        .and_then(&dict);
    let desc = child
        .as_ref()
        .unwrap_or(&font)
        .get(b"FontDescriptor")
        .ok()
        .and_then(&dict)
        .unwrap_or_default();
    let number = |key: &[u8]| {
        desc.get(key)
            .ok()
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_float().ok())
            .unwrap_or(0.0)
    };
    let base = font
        .get(b"BaseFont")
        .and_then(Object::as_name)
        .map(|n| String::from_utf8_lossy(n).to_ascii_lowercase())
        .unwrap_or_default();
    let flags = number(b"Flags") as i64;
    let bold = flags & (1 << 18) != 0
        || number(b"FontWeight") >= 600.0
        || ["bold", "black", "heavy"].iter().any(|w| base.contains(w));
    let italic = flags & (1 << 6) != 0
        || number(b"ItalicAngle") != 0.0
        || ["italic", "oblique"].iter().any(|w| base.contains(w));
    (bold, italic, family_of(&base, flags))
}

/// 新しい文字の見た目の指定（`None` は既定: 元の大きさ・元の色）。フォントは [`FontChoice`] で選ぶ。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TextStyle {
    /// pt。0 より大きく 1000 以下。
    pub font_size: Option<f64>,
    /// RGB（各 0.0〜1.0）。
    pub color: Option<[f64; 3]>,
    /// 太字にする・しない。`None` は元の文字（または [`FontChoice`]）のまま。
    pub bold: Option<bool>,
    /// 揃え。`None` は元の揃えのまま。[`EditUnit::SingleLine`] は元の行の左端・中央・右端のどれを動かさないか。
    pub align: Option<Align>,
}

/// 段落の揃え。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// 1行が、近くの行と右端でそろえた列（金額の欄など）にあるか。
/// 右端は字形の端なので少しのずれを許す。数字は桁が同じだと左端もそろうので、多い方を取る。
fn right_column(page: &[TextBlock], only: &super::TextLine) -> bool {
    let size = only.font_size;
    let near = || {
        page.iter().flat_map(|b| &b.lines).filter(|l| {
            let dy = (l.baseline - only.baseline).abs();
            dy > 0.5 * size && dy <= 10.0 * size
        })
    };
    let lefts = near().filter(|l| (l.x0 - only.x0).abs() <= 0.5).count();
    let rights = near()
        .filter(|l| (l.x1 - only.x1).abs() <= 0.2 * size)
        .count();
    let number = only.text.chars().any(|c| c.is_ascii_digit())
        && only
            .text
            .chars()
            .all(|c| c.is_ascii_digit() || " ,.-+%△▲()¥$円".contains(c));
    rights > 0 && (lefts == 0 || (number && rights >= lefts))
}

/// 揃えの基準にする左右の端（pt）と、いまの揃え。2行以上は段落の幅。1行は、ページの文字の一番狭い余白
/// （上限 72pt）を左右に取った幅。`page` は同じページの全部のブロック（1行のときだけ使う）。
fn align_of(page: &[TextBlock], block: &TextBlock, width: f64) -> (Align, f64, f64) {
    let lines = &block.lines;
    let left = lines.iter().map(|l| l.x0).fold(f64::INFINITY, f64::min);
    let right = lines.iter().map(|l| l.x1).fold(f64::NEG_INFINITY, f64::max);
    let Some(first) = lines.first() else {
        return (Align::Left, left, right);
    };
    let size = first.font_size;
    let mid = |l: &super::TextLine| (l.x0 + l.x1) / 2.0;
    if let [only] = lines.as_slice() {
        let margin = page
            .iter()
            .flat_map(|b| &b.lines)
            .map(|l| l.x0.min(width - l.x1))
            .fold(72.0, f64::min)
            .max(0.0);
        let (l, r) = (margin, width - margin);
        if right_column(page, only) {
            return (Align::Right, l, only.x1);
        }
        let align = if only.x0 <= l + size {
            Align::Left
        } else if (mid(only) - width / 2.0).abs() <= 0.5 * size {
            Align::Center
        } else if (only.x1 - r).abs() <= 0.5 * size {
            Align::Right
        } else {
            Align::Left
        };
        return (align, l, r);
    }
    // 字下げした1行目は左の判定に入れない。
    let body = if lines.len() > 2 {
        &lines[1..]
    } else {
        &lines[..]
    };
    // 左・中央・右のうち、いちばん行がそろっている所（字形の端と送り幅の差があるので、ぴったりにはならない）。
    let spread = |of: &[super::TextLine], f: &dyn Fn(&super::TextLine) -> f64| {
        let (lo, hi) = of
            .iter()
            .map(f)
            .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)));
        hi - lo
    };
    let (l, c, r) = (
        spread(body, &|l| l.x0),
        spread(lines, &mid),
        spread(lines, &|l| l.x1),
    );
    let indented = lines.len() == 2 && {
        let d = lines[0].x0 - lines[1].x0;
        d > 0.0 && d <= 2.2 * size
    };
    let align = if l <= c.min(r) + 0.05 * size {
        Align::Left
    } else if c <= r && c <= 0.4 * size {
        Align::Center
    } else if !indented && r <= 0.5 * size {
        Align::Right
    } else {
        Align::Left
    };
    (align, left, right)
}

/// 開いた文書のページの番号・内容と、表示の大きさ・ページの座標から表示の座標への変換。
struct PageParts {
    id: lopdf::ObjectId,
    width: f64,
    height: f64,
    to_display: Affine,
    content: Vec<u8>,
}

fn page_parts(
    data: &[u8],
    doc: &Document,
    page: usize,
    limits: &Limits,
) -> Result<PageParts, SaveError> {
    let id = *doc
        .get_pages()
        .get(&(u32::try_from(page + 1).map_err(|_| SaveError::NoPage)?))
        .ok_or(SaveError::NoPage)?;
    let pdf = open_hayro(data.to_vec(), "", limits)?;
    let (to_display, (width, height)) = guard(|| {
        let page = pdf.pages().get(page).ok_or(OpenError::Invalid)?;
        Ok((
            page.initial_transform(true).to_kurbo(),
            page.render_dimensions(),
        ))
    })?;
    let content = doc
        .get_page_content_with_limit(id, limits.max_page_contents_bytes)
        .map_err(|_| SaveError::Unsupported)?;
    Ok(PageParts {
        id,
        width: f64::from(width),
        height: f64::from(height),
        to_display,
        content,
    })
}

/// ページの文字（注釈と見えない文字を除く）の、字ごとの数。
fn letters(data: &[u8], page: usize) -> Result<BTreeMap<char, i64>, SaveError> {
    // 呼び出し側の上限は直した後の行の分まで見込んでいないので、確かめは既定の上限で読む。
    let limits = &Limits::default();
    let pdf = open_hayro(data.to_vec(), "", limits)?;
    let mut out = BTreeMap::new();
    for b in super::page_text_blocks(&pdf, page, limits)? {
        for c in b.lines.iter().flat_map(|l| l.text.chars()) {
            *out.entry(c).or_default() += 1;
        }
    }
    Ok(out)
}

/// 1行のブロックの揃えを見るためのページ全体のブロック（2行以上なら読まない）。
fn margin_blocks(
    data: &[u8],
    page: usize,
    block: &TextBlock,
    limits: &Limits,
) -> Result<Vec<TextBlock>, SaveError> {
    if block.lines.len() != 1 {
        return Ok(Vec::new());
    }
    let pdf = open_hayro(data.to_vec(), "", limits)?;
    Ok(super::page_text_blocks(&pdf, page, limits)?)
}

/// `block` の向きを 0 に戻した座標にそろえる（座標は正の側へ寄せる）。`parts` の変換と大きさ、
/// 同じ向きの `margins` も合わせるので、以後の処理は横書きのページと同じ。
fn level(
    block: &TextBlock,
    margins: Vec<TextBlock>,
    parts: &mut PageParts,
) -> (TextBlock, Vec<TextBlock>) {
    let turn = block.lines.first().map_or(0, |l| l.turn);
    let (w, h) = (parts.width, parts.height);
    let ((sx, sy), size) = match turn {
        90 => ((0.0, w), (h, w)),
        180 => ((w, h), (w, h)),
        270 => ((h, 0.0), (h, w)),
        _ => ((0.0, 0.0), (w, h)),
    };
    (parts.width, parts.height) = size;
    parts.to_display = Affine::translate((sx, sy)) * super::unturn(turn) * parts.to_display;
    let shift = |mut b: TextBlock| {
        for l in &mut b.lines {
            l.x0 += sx;
            l.x1 += sx;
            l.baseline += sy;
            for c in &mut l.cells {
                *c = (c.0 + sx, c.1 + sx);
            }
        }
        b
    };
    let same = margins
        .into_iter()
        .filter(|b| b.lines.first().is_some_and(|l| l.turn == turn));
    (shift(block.clone()), same.map(shift).collect())
}

/// 段落のいまの（太字, 揃え）。画面の切り替えの初めの状態に使う。
pub fn block_style(
    data: &[u8],
    page: usize,
    block: &TextBlock,
    limits: &Limits,
) -> Result<(bool, Align), SaveError> {
    let doc = open_lopdf(data, "", limits)?;
    let mut parts = page_parts(data, &doc, page, limits)?;
    let around = margin_blocks(data, page, block, limits)?;
    let (block, around) = level(block, around, &mut parts);
    let block = &block;
    let (id, width) = (parts.id, parts.width);
    let hidden = hide(&parts.content, block, parts.to_display, |_, n| {
        Ok(vec![None; n])
    })?;
    let bold = hidden
        .font
        .as_deref()
        .is_some_and(|n| face_of(&doc, id, n).0);
    let align = match (block.unit, block.lines.first()) {
        (EditUnit::SingleLine, Some(l)) if right_column(&around, l) => Align::Right,
        (EditUnit::SingleLine, _) => Align::Left,
        _ => align_of(&around, block, width).0,
    };
    Ok((bold, align))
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
        (TextStyle::default(), FontChoice::Auto),
        false,
        limits,
    )? {
        EditResult::Applied(o) => Ok(o),
        // 確かめない呼び出しでは起きない。
        EditResult::Overflow { .. } => Err(SaveError::Invalid),
    }
}

/// 大きさ・色を指定でき、段落の行数（元の `block.lines.len()`）に収まらなければ `Overflow` を返して適用しない。
/// [`EditUnit::SingleLine`] は折り返さない（`notice` に案内が付く）。1行の文字が元より広がって、
/// 同じ段の別の文字か紙の外にかかるときも `Overflow`。
pub fn edit_block_checked(
    data: &[u8],
    page: usize,
    block: &TextBlock,
    new_text: &str,
    style: TextStyle,
    limits: &Limits,
) -> Result<EditResult, SaveError> {
    edit_block_with_font(data, page, block, new_text, style, FontChoice::Auto, limits)
}

/// [`edit_block_checked`] に、使うフォントの選択を足した物（AC-016）。
pub fn edit_block_with_font(
    data: &[u8],
    page: usize,
    block: &TextBlock,
    new_text: &str,
    style: TextStyle,
    font: FontChoice,
    limits: &Limits,
) -> Result<EditResult, SaveError> {
    edit_inner(data, page, block, new_text, (style, font), true, limits)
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
    edit_inner(
        data,
        page,
        block,
        &text,
        (style, FontChoice::Auto),
        true,
        limits,
    )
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
    edit_inner(
        data,
        page,
        block,
        &text,
        (style, FontChoice::Auto),
        true,
        limits,
    )
}

fn edit_inner(
    data: &[u8],
    page: usize,
    block: &TextBlock,
    new_text: &str,
    (style, choice): (TextStyle, FontChoice),
    enforce: bool,
    limits: &Limits,
) -> Result<EditResult, SaveError> {
    let first = block.lines.first().ok_or(SaveError::Invalid)?;
    let orig_size = first.font_size;
    let size = style.font_size.unwrap_or(orig_size);
    if !(size.is_finite() && size > 0.0 && size <= 1000.0)
        || !style
            .color
            .iter()
            .flatten()
            .all(|c| (0.0..=1.0).contains(c))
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
    let mut parts = page_parts(data, &doc, page, limits)?;
    let margins = margin_blocks(data, page, block, limits)?;
    let (block, margins) = level(block, margins, &mut parts);
    let block = &block;
    let first = block.lines.first().ok_or(SaveError::Invalid)?;
    let PageParts {
        id,
        width,
        height,
        to_display,
        content: original,
    } = parts;
    let visible: String = new_text.chars().filter(|c| *c != '\n').collect();
    let font = embed_subset(
        FONT,
        "NotoSansJP-Regular",
        if visible.is_empty() { " " } else { &visible },
    )?;
    let hidden = hide(&original, block, to_display, |probe, count| {
        measure(data, page, &font, probe, count, limits)
    })?;
    if hidden.count == 0 {
        return Err(SaveError::Unsupported);
    }
    // 太字・斜体と書体を選び、字形を埋め込み直す（下見の `font` は通常の太さの Noto）。
    let shown = if visible.is_empty() { " " } else { &visible };
    let (bold, italic, orig_family) = match choice {
        FontChoice::Auto => hidden
            .font
            .as_deref()
            .map_or((false, false, Family::Sans), |n| face_of(&doc, id, n)),
        FontChoice::Regular => (false, false, Family::Sans),
        FontChoice::Bold => (true, false, Family::Sans),
        FontChoice::Italic => (false, true, Family::Sans),
        FontChoice::BoldItalic => (true, true, Family::Sans),
        // 太字・斜体は元に合わせる（OS の書体に無ければ通常）。
        FontChoice::System(_) => hidden
            .font
            .as_deref()
            .map_or((false, false, Family::Sans), |n| face_of(&doc, id, n)),
    };
    let bold = style.bold.unwrap_or(bold);
    // 元が明朝なら OS の明朝（全部の文字が入る物）、書体を選んだときはその書体。入らなければ Noto Sans JP。
    let installed = system_fonts::available();
    let wanted: Vec<&system_fonts::SystemFont> = match choice {
        FontChoice::System(i) => installed.get(i).into_iter().collect(),
        FontChoice::Auto if orig_family == Family::Serif => installed
            .iter()
            .filter(|f| f.family == Family::Serif)
            .collect(),
        _ => Vec::new(),
    };
    let mut system = None;
    for f in wanted {
        let Some((bytes, face, real_bold, real_italic)) = f.load(bold, italic) else {
            continue;
        };
        // 太字の無い書体は使わない（細いままになる）。Noto の太字に回す。
        if bold && !real_bold {
            continue;
        }
        let name = f.ps_name(real_bold, real_italic);
        if let Ok(e) = embed_subset_at(&bytes, face, &name, shown) {
            system = Some((e, f.label.to_string(), real_italic));
            break;
        }
    }
    // 名前に太字・斜体を残すと、次の編集でも引き継げる。
    let (face_name, family) = match (bold, italic) {
        (false, false) => ("NotoSansJP-Regular", "Noto Sans JP"),
        (true, false) => ("NotoSansJP-Bold", "Noto Sans JP Bold"),
        (false, true) => ("NotoSansJP-Italic", "Noto Sans JP Italic"),
        (true, true) => ("NotoSansJP-BoldItalic", "Noto Sans JP Bold Italic"),
    };
    let (font, family, italic) = match system {
        Some((e, label, real_italic)) => (e, label, italic && !real_italic),
        None if bold || italic => (
            embed_weight(FONT, face_name, shown, if bold { 700.0 } else { 400.0 })?,
            family.to_string(),
            italic,
        ),
        None => (font, family.to_string(), italic),
    };
    let skew = if italic { 0.21 } else { 0.0 };
    let (found, left, right) = if single {
        let found = if right_column(&margins, first) {
            Align::Right
        } else {
            Align::Left
        };
        (found, first.x0, first.x1)
    } else {
        align_of(&margins, block, width)
    };
    let align = style.align.unwrap_or(found);
    // 左のままなら字下げを保つ。
    let keep = align == Align::Left && found == Align::Left;
    let right = if keep {
        let own = block.lines.iter().map(|l| l.x1).fold(f64::MIN, f64::max);
        if block.lines.len() == 1 {
            // 1行の段落は右の余白まで伸ばせる（右に別の文字がある行は SingleLine の方に入る）。
            own.max(right)
        } else {
            own
        }
    } else {
        right
    };
    let indent_x = |i: usize| match (i, block.lines.get(1)) {
        (0, _) | (_, None) => first.x0,
        (_, Some(l)) => l.x0,
    };
    let lines = if single {
        vec![new_text.to_string()]
    } else {
        // 行の右端は字形の端で測るので、送り幅の和より少し短い。同じ文字が次の編集で1行あふれないようにする。
        wrap(&font, new_text, size, |i| {
            right - if keep { indent_x(i) } else { left } + 0.25 * size
        })
    };
    let x_of = |i: usize, line: &str| {
        let w = || -> f64 {
            line.chars()
                .map(|c| font.advance(c).unwrap_or(1000) as f64 * size / 1000.0)
                .sum()
        };
        match align {
            _ if keep => indent_x(i),
            Align::Left => left,
            Align::Center => (left + right - w()) / 2.0,
            Align::Right => right - w(),
        }
    };
    if enforce && !single && lines.len() > block.lines.len() {
        return Ok(EditResult::Overflow {
            lines_needed: lines.len(),
            lines_available: block.lines.len(),
        });
    }
    // 1行の文字は、広がった分が同じ段の別の文字や紙の外にかからないかを見る。
    if enforce && block.lines.len() == 1 && lines.len() == 1 {
        let x0 = x_of(0, &lines[0]);
        let x1 = x0
            + lines[0]
                .chars()
                .map(|c| font.advance(c).unwrap_or(1000) as f64 * size / 1000.0)
                .sum::<f64>();
        // 送り幅と字形の端の差は許して、元より広がったときだけ紙の外を見る。
        let grew = x1 - x0 > first.x1 - first.x0 + 0.25 * size;
        let hits = margins.iter().flat_map(|b| &b.lines).any(|l| {
            let apart = l.x0 >= first.x1 || l.x1 <= first.x0;
            apart
                && (l.baseline - first.baseline).abs() < 0.8 * size.max(l.font_size)
                && x0 < l.x1
                && x1 > l.x0
        });
        if hits || (grew && (x0 < 0.0 || x1 > width)) {
            return Ok(EditResult::Overflow {
                lines_needed: 2,
                lines_available: 1,
            });
        }
    }
    if lines.len() > limits.max_text_lines {
        return Err(OpenError::TooLarge(Limit::TextLines).into());
    }
    let leading = block.lines.get(1).map_or(1.2 * size, |l| {
        (l.baseline - first.baseline) * size / orig_size
    });
    let fill = match style.color {
        Some([r, g, b]) => format!("{r} {g} {b} rg").into_bytes(),
        None if hidden.fill.is_empty() => b"0 0 0 rg".to_vec(),
        None => Content {
            operations: hidden.fill,
        }
        .encode()
        .map_err(|_| SaveError::Unsupported)?,
    };
    // 以下は「表示の左上原点を下から数えた座標」で書き、ページの座標へは cm で戻す。
    let [a, b, c, d, e, f] =
        (to_display.inverse() * Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, height])).as_coeffs();
    let mut content = format!("q {a} {b} {c} {d} {e} {f} cm ").into_bytes();
    content.extend(fill);
    content.extend(format!("\nBT /{} {size} Tf\n", font.resource_name()).bytes());
    for (i, line) in lines.iter().enumerate() {
        if line.is_empty() {
            continue;
        }
        let y = height - (first.baseline + leading * i as f64);
        content.extend(
            format!(
                "1 0 {skew} 1 {} {y} Tm {}\n",
                x_of(i, line),
                font.show(line)?
            )
            .bytes(),
        );
    }
    content.extend(b"ET Q\n");
    let bytes = append_replacing(data, page, &font, &content, Some(&hidden.content), limits)?;
    // 字が重なる配置では、隣の字まで消えたり古い字が残ったりする。文字の増減が合わなければ直さない。
    // （消し切れず不可視で残したときは、別に知らせる。）
    if !hidden.residue {
        let mut want = letters(data, page)?;
        for c in block.lines.iter().flat_map(|l| l.text.chars()) {
            *want.entry(c).or_default() -= 1;
        }
        for c in visible.chars() {
            *want.entry(c).or_default() += 1;
        }
        want.retain(|c, n| *n != 0 && !c.is_whitespace());
        let mut got = letters(&bytes, page)?;
        got.retain(|c, n| *n != 0 && !c.is_whitespace());
        if got != want {
            return Err(SaveError::Unsupported);
        }
    }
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
        font: family,
        substituted_font: true,
        // 消し切れない方を優先して知らせる（1行ずつの案内はブロックを選ぶときにも出せる）。
        notice: if hidden.residue {
            Some(super::RESIDUE_NOTICE)
        } else {
            single.then_some(super::SINGLE_LINE_NOTICE)
        },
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
                turn: 0,
                text: "x".into(),
                cells: Vec::new(),
                x0: 50.0,
                x1: 150.0,
                baseline: 100.0,
                font_size: 10.0,
            }],
        }
    }

    /// 送り幅が測れないときの結果。
    fn run(content: &str) -> (Vec<u8>, usize) {
        let flip = Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, 800.0]);
        let h = hide(content.as_bytes(), &block(), flip, |_, n| Ok(vec![None; n])).unwrap();
        (h.content, h.count)
    }

    #[test]
    fn advance_needs_three_equal_runs() {
        // 送り幅 20、位置合わせ 1000 の幅 10。
        assert_eq!(
            advance_of(&[0.0, 8.0, 20.0, 28.0, 50.0, 58.0]),
            Some((20.0, -2000.0))
        );
        assert_eq!(advance_of(&[0.0, 0.0, 0.0]), Some((0.0, 0.0)));
        assert_eq!(advance_of(&[0.0, 20.0, 40.0]), None);
        assert_eq!(advance_of(&[0.0, 20.0]), None);
        assert_eq!(advance_of(&[]), None);
        // 始点が 0 でなくても差で測る。位置合わせなしと見るのは 1e-4 未満だけ。
        assert_eq!(advance_of(&[3.0, 23.0, 53.0]), Some((20.0, -2000.0)));
        assert_ne!(advance_of(&[0.0, 1e-4, 10.0]), Some((0.0, 0.0)));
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
    fn hide_probes_only_followed_text() {
        let mut probed = 0;
        let c = b"BT 1 0 0 1 50 700 Tm (a) Tj (b) Tj ET";
        hide(
            c,
            &block(),
            Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, 800.0]),
            |_, n| {
                probed = n;
                Ok(vec![None; n])
            },
        )
        .unwrap();
        assert_eq!(probed, 1);
    }

    #[test]
    fn hide_scales_tj_adjustment_by_size_and_tz() {
        // 30 から、大きさ 10・横 200% の [-1000] で 20 進んで 50。
        let c = "BT /F 10 Tf 200 Tz 1 0 0 1 30 700 Tm [-1000] TJ (a) Tj ET";
        assert_eq!(run(c).1, 1);
    }

    #[test]
    fn hide_refuses_content_it_cannot_write_back() {
        // 読めない所より後ろが黙って消える内容と、中身を読めないインライン画像。
        for c in [
            &b"BT (a) Tj ET (unterminated"[..],
            b"BI /W 1 /H 1 /F /CCF ID x\nEI BT 1 0 0 1 50 700 Tm (a) Tj ET",
        ] {
            assert!(decode_whole(c).is_err());
        }
        assert!(decode_whole(b"BT (a) Tj ET % note").is_ok());
    }

    #[test]
    fn isolate_closes_what_the_content_left_open() {
        let ops = decode_whole(b"2 0 0 2 0 0 cm q q Q BT (a) Tj").unwrap();
        let out = Content {
            operations: isolate(ops),
        }
        .encode()
        .unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            normalized("q 2 0 0 2 0 0 cm q q Q BT (a) Tj ET Q Q")
        );
    }

    #[test]
    fn hide_keeps_actual_text_of_a_closed_span() {
        let (out, n) = run("/S << /ActualText (k) >> BDC EMC BT 1 0 0 1 50 700 Tm (a) Tj ET");
        assert_eq!(n, 1);
        assert!(String::from_utf8(out).unwrap().contains("ActualText"));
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
                "q BT 1 0 0 1 50 700 Tm 1 Tr 3 Tr (a) Tj 1 Tr ET \
                 q 2 Tr Q BT 1 0 0 1 50 700 Tm 0 -100 Td (d) Tj ET Q"
            )
        );
    }

    #[test]
    fn hide_keeps_spacing_set_by_the_quote_operator() {
        let (out, _) = run("BT 16 TL 50 716 Td 3 1 (a) \" (b) Tj ET");
        assert_eq!(
            String::from_utf8(out).unwrap(),
            normalized("q BT 16 TL 50 716 Td 3 Tw 1 Tc T* 3 Tr (a) Tj 0 Tr ET Q")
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

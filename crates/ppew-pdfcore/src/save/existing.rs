//! ファイルにある注釈の読み込みと、その変更の追記保存（PD-M5-4e5、AC-007）。
//!
//! 変更は元の辞書を出発点にして、変わった鍵だけを書く（`/NM`・`/T`・`/Popup` など、モデルに無い物は残る）。
//! 移動だけなら `/AP` もそのまま。色・太さ・透明度などが変わったときは外観を作り直す。
//! 読まない注釈（知らない種類・直接辞書・隠し/読み取り専用/ロック・上限超え）はモデルに入れないので、そのまま残る。

use std::collections::HashSet;

use lopdf::{Dictionary, Document, IncrementalDocument, Object, ObjectId, Stream, dictionary};

use super::{
    Annotation, AnnotationKind, FONT, FONT_NAME, FREETEXT_SIZE, Geometry, LineEnding,
    MAX_INK_POINTS, MAX_INK_STROKES, MAX_MARKUP_LINES, STAMP_NAMES, SaveError, ShapeStyle, Spec,
    annot_dict, form, gs_resources, norm, page_box, page_rotation, reals, spec_for, text,
};
use crate::font_embed;
use crate::load::{Limits, guard, open_fields, save_error};
use crate::model::{Entry, MAX_NAME_LEN, MAX_VALUE_LEN};
use crate::outline::decode_text;

/// モデルに読み込む注釈の数の上限（超えた分は編集できないだけで、ファイルに残る）。
pub const MAX_LOADED_ANNOTATIONS: usize = 4096;
/// このアプリが作った文字・スタンプの印（外観を作り直してよい）。
pub(super) const OURS: &str = "PPEWMade";
/// 透明度を重ねた外観の、元の外観を包んだ物の参照。
pub(crate) const INNER: &str = "PPEWInner";
/// 読み込む本文の合計の上限（多くの注釈が1つの長い文字列を指しても、メモリを使い切らないように）。
const MAX_TOTAL_TEXT: usize = 64 << 20;
/// 隠し・表示しない・読み取り専用・ロックの旗。
const SKIP_FLAGS: i64 = 2 | 32 | 64 | 128;

pub(super) const DEFAULT_STYLE: ShapeStyle = ShapeStyle {
    width: 1.0,
    opacity: 1.0,
    fill: None,
    dash: None,
};

fn resolve<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    doc.dereference(o).map_or(o, |(_, o)| o)
}

fn get<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    d.get(key).ok().map(|o| resolve(doc, o))
}

fn number(doc: &Document, o: &Object) -> Option<f32> {
    resolve(doc, o).as_float().ok().filter(|v| v.is_finite())
}

/// 数の配列。`max` 個を超える・数でない物があれば `None`。
fn numbers(doc: &Document, o: &Object, max: usize) -> Option<Vec<f32>> {
    let a = resolve(doc, o).as_array().ok()?;
    if a.len() > max {
        return None;
    }
    a.iter().map(|v| number(doc, v)).collect()
}

fn rgb(c: &[f32]) -> Option<[f32; 3]> {
    let u = |v: f32| v.clamp(0.0, 1.0);
    match *c {
        [g] => Some([u(g); 3]),
        [r, g, b] => Some([u(r), u(g), u(b)]),
        [c, m, y, k] => Some([c, m, y].map(|v| (1.0 - u(v)) * (1.0 - u(k)))),
        _ => None,
    }
}

/// `/DA` の文字の色と大きさ。
fn default_appearance(da: &[u8]) -> (Option<[f32; 3]>, Option<f32>) {
    let s = String::from_utf8_lossy(da);
    let t: Vec<&str> = s.split_ascii_whitespace().collect();
    let (mut color, mut size) = (None, None);
    for (i, op) in t.iter().enumerate() {
        let take = |n: usize| -> Option<Vec<f32>> {
            t.get(i.checked_sub(n)?..i)?
                .iter()
                .map(|v| v.parse::<f32>().ok().filter(|v| v.is_finite()))
                .collect()
        };
        match *op {
            "g" => color = take(1).and_then(|c| rgb(&c)),
            "rg" => color = take(3).and_then(|c| rgb(&c)),
            "k" => color = take(4).and_then(|c| rgb(&c)),
            "Tf" => size = take(1).map(|v| v[0]).filter(|&v| v > 0.0 && v <= 1000.0),
            _ => {}
        }
    }
    (color, size)
}

pub(super) fn da_of(doc: &Document, d: &Dictionary) -> (Option<[f32; 3]>, Option<f32>) {
    get(doc, d, b"DA")
        .and_then(|o| o.as_str().ok())
        .map_or((None, None), default_appearance)
}

fn geometry(doc: &Document, d: &Dictionary, kind: AnnotationKind) -> Option<Geometry> {
    Some(match kind {
        AnnotationKind::Highlight | AnnotationKind::Underline | AnnotationKind::StrikeOut => {
            let Some(q) = d.get(b"QuadPoints").ok() else {
                return Some(Geometry::None);
            };
            let q = numbers(doc, q, 8 * MAX_MARKUP_LINES)?;
            let lines: Vec<[f32; 4]> = q
                .as_chunks::<8>()
                .0
                .iter()
                .map(|p| {
                    let (x, y) = ([p[0], p[2], p[4], p[6]], [p[1], p[3], p[5], p[7]]);
                    [
                        x.into_iter().fold(f32::MAX, f32::min),
                        y.into_iter().fold(f32::MAX, f32::min),
                        x.into_iter().fold(f32::MIN, f32::max),
                        y.into_iter().fold(f32::MIN, f32::max),
                    ]
                })
                .collect();
            if lines.is_empty() {
                Geometry::None
            } else {
                Geometry::Lines(lines)
            }
        }
        AnnotationKind::Ink => {
            let list = get(doc, d, b"InkList")?.as_array().ok()?;
            if list.len() > MAX_INK_STROKES {
                return None;
            }
            let mut left = MAX_INK_POINTS;
            let mut strokes = Vec::with_capacity(list.len());
            for s in list {
                let v = numbers(doc, s, 2 * left)?;
                left -= v.len() / 2;
                strokes.push(v.as_chunks::<2>().0.to_vec());
            }
            Geometry::Strokes(strokes)
        }
        AnnotationKind::Line => {
            let l = numbers(doc, d.get(b"L").ok()?, 4)?;
            let [x0, y0, x1, y1] = l[..] else { return None };
            let end = get(doc, d, b"LE")
                .and_then(|o| o.as_array().ok())
                .and_then(|a| a.get(1))
                .and_then(|o| resolve(doc, o).as_name().ok());
            Geometry::Line {
                from: [x0, y0],
                to: [x1, y1],
                end: match end {
                    Some(b"OpenArrow") => LineEnding::OpenArrow,
                    Some(b"ClosedArrow") => LineEnding::ClosedArrow,
                    _ => LineEnding::None,
                },
            }
        }
        _ => Geometry::None,
    })
}

fn style(doc: &Document, d: &Dictionary) -> Option<ShapeStyle> {
    let ca = d.get(b"CA").ok().and_then(|o| number(doc, o));
    let bs = get(doc, d, b"BS").and_then(|o| o.as_dict().ok());
    let border = d
        .get(b"Border")
        .ok()
        .and_then(|o| numbers(doc, o, 4))
        .and_then(|b| b.get(2).copied());
    let width = bs
        .and_then(|b| b.get(b"W").ok())
        .and_then(|o| number(doc, o))
        .or(border);
    let fill = d
        .get(b"IC")
        .ok()
        .and_then(|o| numbers(doc, o, 4))
        .and_then(|c| rgb(&c));
    let dash = bs
        .filter(|b| get(doc, b, b"S").and_then(|o| o.as_name().ok()) == Some(b"D"))
        .and_then(|b| b.get(b"D").ok())
        .and_then(|o| numbers(doc, o, 16))
        .and_then(|v| v.first().copied())
        .filter(|&v| v > 0.0 && v <= 1000.0);
    (ca.is_some() || bs.is_some() || width.is_some() || fill.is_some()).then(|| ShapeStyle {
        // 太さ 0（線なし）はモデルの範囲外なので、ごく細い線にする。
        width: width.map_or(1.0, |w| w.clamp(0.001, 1000.0)),
        opacity: ca.map_or(1.0, |v| v.clamp(0.0, 1.0)),
        fill,
        dash,
    })
}

/// 注釈の辞書をモデルの値にする。扱わない物は `None`。
fn read(doc: &Document, d: &Dictionary, page: usize) -> Option<Annotation> {
    let kind = match get(doc, d, b"Subtype")?.as_name().ok()? {
        b"Text" => AnnotationKind::Note,
        b"Highlight" => AnnotationKind::Highlight,
        b"Underline" => AnnotationKind::Underline,
        b"StrikeOut" => AnnotationKind::StrikeOut,
        b"Square" => AnnotationKind::Square,
        b"Circle" => AnnotationKind::Circle,
        b"Line" => AnnotationKind::Line,
        b"Ink" => AnnotationKind::Ink,
        b"FreeText" => AnnotationKind::FreeText,
        b"Stamp" => AnnotationKind::Stamp,
        _ => return None,
    };
    let flags = get(doc, d, b"F").and_then(|o| o.as_i64().ok()).unwrap_or(0);
    if flags & SKIP_FLAGS != 0 {
        return None;
    }
    let r = numbers(doc, d.get(b"Rect").ok()?, 4)?;
    let [x0, y0, x1, y1] = r[..] else { return None };
    let contents = match get(doc, d, b"Contents").and_then(|o| o.as_str().ok()) {
        Some(b) if b.len() > 2 * MAX_VALUE_LEN => return None,
        Some(b) => decode_text(b),
        None => String::new(),
    };
    if contents.len() > MAX_VALUE_LEN {
        return None;
    }
    let c = d
        .get(b"C")
        .ok()
        .and_then(|o| numbers(doc, o, 4))
        .and_then(|c| rgb(&c));
    let color = match kind {
        AnnotationKind::FreeText => da_of(doc, d).0.unwrap_or([0.0; 3]),
        AnnotationKind::Highlight => c.unwrap_or([1.0, 1.0, 0.0]),
        _ => c.unwrap_or([0.0; 3]),
    };
    let string = |key: &[u8]| {
        get(doc, d, key)
            .and_then(|o| o.as_str().ok())
            .filter(|b| b.len() <= MAX_NAME_LEN)
            .map(decode_text)
            .unwrap_or_default()
    };
    let stamp = (kind == AnnotationKind::Stamp)
        .then(|| get(doc, d, b"Name").and_then(|o| o.as_name().ok()))
        .flatten()
        .and_then(|n| STAMP_NAMES.iter().find(|(name, _)| name.as_bytes() == n))
        .map_or_else(String::new, |(name, _)| (*name).to_string());
    Some(Annotation {
        author: string(b"T"),
        modified: string(b"M"),
        stamp,
        kind,
        page,
        rect: norm([x0, y0, x1, y1]),
        contents,
        color,
        style: style(doc, d),
        geometry: geometry(doc, d, kind)?,
    })
}

fn annot_refs(doc: &Document, page: ObjectId) -> &[Object] {
    doc.get_dictionary(page)
        .ok()
        .and_then(|p| get(doc, p, b"Annots"))
        .and_then(|a| a.as_array().ok())
        .map_or(&[], Vec::as_slice)
}

/// `data` にある注釈を、編集できる形（`Model::annotations` に入れる値）で返す。順はページ順・`/Annots` の順。
pub fn load_annotations(data: &[u8], limits: &Limits) -> Result<Vec<Entry<Annotation>>, SaveError> {
    Ok(entries(&open_fields(data, "", limits)?, limits)?.0)
}

/// 画面に出す注釈と、描くための写し（要るときだけ）と、読み切れなかった注釈があるか。
pub type ViewAnnotations = (Vec<Entry<Annotation>>, Option<Vec<u8>>, bool);

/// [`load_annotations`] と、画面に描くためだけの写し。見た目（`/AP`）の無い注釈は描けないので、写しに
/// 追記して補う（無ければ `None`）。写しは保存しない。
/// shortcut: スタンプは補わない。
pub fn load_annotations_for_view(
    data: &[u8],
    password: Option<&str>,
    limits: &Limits,
) -> Result<ViewAnnotations, SaveError> {
    let doc = match password {
        Some(p) => open_with_password(data, p, limits)?,
        None => open_fields(data, "", limits)?,
    };
    let (list, cut) = entries(&doc, limits)?;
    // 追記の側は木しか読まないので、注釈の辞書はここから渡す。
    let missing: Vec<(ObjectId, &Dictionary, &Annotation)> = list
        .iter()
        .filter_map(|e| Some((e.id?, doc.get_dictionary(e.id?).ok()?, &e.value)))
        .filter(|(_, d, _)| !d.has(b"AP"))
        .collect();
    let copy = if missing.is_empty() {
        None
    } else {
        // 追記できない形の文書は、そのまま（注釈が見えないだけ）。
        super::add_appearances(data, password, limits, &missing).ok()
    };
    Ok((list, copy, cut))
}

fn open_with_password(data: &[u8], password: &str, limits: &Limits) -> Result<Document, SaveError> {
    Ok(open_fields(data, password, limits)
        .map_err(|e| save_error(crate::load::classify(e, password)))?)
}

/// [`load_annotations`] の暗号化した PDF 版。読むだけなので権限は問わない。
pub fn load_annotations_with_password(
    data: &[u8],
    password: &str,
    limits: &Limits,
) -> Result<Vec<Entry<Annotation>>, SaveError> {
    Ok(entries(&open_with_password(data, password, limits)?, limits)?.0)
}

/// [`read`] が大きさの上限で読まなかった物か。
fn too_big(doc: &Document, d: &Dictionary) -> bool {
    let long = get(doc, d, b"Contents")
        .and_then(|o| o.as_str().ok())
        .is_some_and(|b| b.len() > MAX_VALUE_LEN);
    let ink = get(doc, d, b"InkList")
        .and_then(|o| o.as_array().ok())
        .is_some_and(|a| {
            let points = a
                .iter()
                .filter_map(|s| resolve(doc, s).as_array().ok())
                .map(|s| s.len() / 2);
            a.len() > MAX_INK_STROKES || points.sum::<usize>() > MAX_INK_POINTS
        });
    long || ink
}

/// (読めた注釈, 上限で読み切れなかった物があるか)。
fn entries(doc: &Document, limits: &Limits) -> Result<(Vec<Entry<Annotation>>, bool), SaveError> {
    guard(|| {
        let mut out = Vec::new();
        let (mut text_left, mut skipped) = (MAX_TOTAL_TEXT, false);
        let mut seen = HashSet::new();
        // 同じ配列を多くのページが共有しても、調べる量を抑える。
        let mut budget = limits.max_objects;
        for (page, id) in doc.page_iter().take(limits.max_pages).enumerate() {
            for r in annot_refs(doc, id) {
                if budget == 0 {
                    return Ok((out, true));
                }
                budget -= 1;
                let Ok(id) = r.as_reference() else { continue };
                if !seen.insert(id) {
                    continue;
                }
                let Ok(d) = doc.get_dictionary(id) else {
                    continue;
                };
                let value = read(doc, d, page);
                skipped |= value.is_none() && too_big(doc, d);
                if let Some(value) = value {
                    let Some(left) = text_left.checked_sub(value.contents.len()) else {
                        return Ok((out, true));
                    };
                    text_left = left;
                    if out.len() >= MAX_LOADED_ANNOTATIONS {
                        return Ok((out, true));
                    }
                    out.push(Entry::existing(id, value));
                }
            }
        }
        Ok((out, skipped))
    })
    .map_err(SaveError::from)
}

/// 注釈 `id` の付箋の窓（`/Popup`）。読めなければ `None`。
pub(super) fn popup_of(doc: &Document, id: ObjectId) -> Option<ObjectId> {
    doc.get_dictionary(id)
        .ok()?
        .get(b"Popup")
        .ok()?
        .as_reference()
        .ok()
}

/// 元の枠 `from` から新しい枠 `to` へ、座標の鍵を同じだけ動かす（大きさが変われば比例）。
fn transform(doc: &Document, d: &mut Dictionary, from: [f32; 4], to: [f32; 4]) {
    let axis = |a: usize| {
        let (old, new) = (from[a + 2] - from[a], to[a + 2] - to[a]);
        let s = if old > 0.0 { new / old } else { 1.0 };
        move |v: f32| to[a] + (v - from[a]) * s
    };
    let (fx, fy) = (axis(0), axis(1));
    let map = |o: &Object| -> Option<Object> {
        let v = numbers(doc, o, 2 * MAX_INK_POINTS.max(4 * MAX_MARKUP_LINES))?;
        let v: Vec<f32> = v
            .iter()
            .enumerate()
            .map(|(i, &v)| if i % 2 == 0 { fx(v) } else { fy(v) })
            .collect();
        Some(reals(&v))
    };
    for key in [&b"QuadPoints"[..], b"L", b"CL", b"Vertices"] {
        if let Some(v) = d.get(key).ok().and_then(map) {
            d.set(key, v);
        }
    }
    let ink = d
        .get(b"InkList")
        .ok()
        .and_then(|o| resolve(doc, o).as_array().ok())
        .filter(|a| a.len() <= MAX_INK_STROKES)
        .and_then(|a| a.iter().map(map).collect::<Option<Vec<_>>>());
    if let Some(ink) = ink {
        d.set("InkList", ink);
    }
    d.set("Rect", reals(&to));
}

/// 通常の外観（`/AP /N`）のストリームの参照。状態ごとの辞書なら `/AS` の方。
fn normal_appearance(doc: &Document, d: &Dictionary) -> Option<ObjectId> {
    let ap = get(doc, d, b"AP")?.as_dict().ok()?;
    let n = ap.get(b"N").ok()?;
    let id = n.as_reference().ok();
    match resolve(doc, n) {
        Object::Stream(_) => id,
        Object::Dictionary(states) => {
            let on = d.get(b"AS").ok()?.as_name().ok()?;
            states.get(on).ok()?.as_reference().ok()
        }
        _ => None,
    }
}

/// 元の外観を変えずに透明度だけを重ねる。透明のまとまりに包むので、中の `gs` に打ち消されない。
/// 前に重ねた物があれば、その中身を使い直す（掛け算にならない）。外観が無ければ `false`。
fn fade(full: &Document, out: &mut Document, d: &mut Dictionary, opacity: f32) -> Option<()> {
    let ap = normal_appearance(full, d)?;
    let st = full.get_object(ap).ok()?.as_stream().ok()?;
    let b = numbers(full, st.dict.get(b"BBox").ok()?, 4)?;
    let m = st
        .dict
        .get(b"Matrix")
        .ok()
        .and_then(|o| numbers(full, o, 6))
        .unwrap_or_else(|| vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    let ([x0, y0, x1, y1], [a, bb, c, dd, e, f]) =
        (<[f32; 4]>::try_from(b).ok()?, <[f32; 6]>::try_from(m).ok()?);
    let pts = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)]
        .map(|(x, y)| (a * x + c * y + e, bb * x + dd * y + f));
    // 重ね済みの外観の BBox は変換後の枠なので、そのまま使える。
    let bbox = pts
        .iter()
        .fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |u, p| {
            [u[0].min(p.0), u[1].min(p.1), u[2].max(p.0), u[3].max(p.1)]
        });
    let inner = st
        .dict
        .get(INNER.as_bytes())
        .ok()
        .and_then(|o| o.as_reference().ok());
    let group = inner.unwrap_or_else(|| {
        let mut g = form(
            &bbox,
            "/C Do".into(),
            dictionary! { "XObject" => dictionary! { "C" => ap } },
        );
        g.dict.set("Group", dictionary! { "S" => "Transparency" });
        out.add_object(g)
    });
    let mut res = gs_resources(opacity);
    res.set("XObject", dictionary! { "B" => group });
    let mut top: Stream = form(&bbox, "/GS gs /B Do".into(), res);
    top.dict.set(INNER, group);
    let top = out.add_object(top);
    d.set("AP", dictionary! { "N" => top });
    d.remove(b"AS");
    Some(())
}

/// 既にある注釈 `id` を `new` の値にして `inc` に積む。モデルの値が元と同じなら何も積まない。
/// `full` は `inc` を開いたのと同じバイト列の文書全体。
pub(super) fn modify(
    inc: &mut IncrementalDocument,
    full: &Document,
    new: &Annotation,
    id: ObjectId,
    limits: &Limits,
) -> Result<(), SaveError> {
    guard(|| Ok(write(inc, full, new, id, limits))).map_err(SaveError::from)?
}

fn write(
    inc: &mut IncrementalDocument,
    full: &Document,
    new: &Annotation,
    id: ObjectId,
    limits: &Limits,
) -> Result<(), SaveError> {
    let page_id = full
        .page_iter()
        .take(limits.max_pages)
        .nth(new.page)
        .ok_or(SaveError::NoPage)?;
    if !annot_refs(full, page_id)
        .iter()
        .any(|r| r.as_reference().ok() == Some(id))
    {
        return Err(SaveError::Unsupported);
    }
    let mut d = full
        .get_dictionary(id)
        .map_err(|_| SaveError::Unsupported)?
        .clone();
    let old = read(full, &d, new.page).ok_or(SaveError::Unsupported)?;
    if old.kind != new.kind {
        return Err(SaveError::Unsupported);
    }
    let rect = norm(new.rect);
    let finite = rect.iter().chain(&new.color).all(|v| v.is_finite());
    if !finite || new.color.iter().any(|c| !(0.0..=1.0).contains(c)) {
        return Err(SaveError::Invalid);
    }
    let (os, s) = (
        old.style.unwrap_or(DEFAULT_STYLE),
        new.style.unwrap_or(DEFAULT_STYLE),
    );
    crate::model::check_style(&s).map_err(|_| SaveError::Invalid)?;
    let moved = rect != old.rect;
    let size = |r: [f32; 4]| [r[2] - r[0], r[3] - r[1]];
    let resized = size(rect)
        .iter()
        .zip(size(old.rect))
        .any(|(a, b)| (a - b).abs() > 0.01);
    let contents = new.contents != old.contents;
    let color = new.color != old.color;
    let styled = s != os;
    if !(moved || contents || color || styled) {
        return Ok(());
    }

    if !new.modified.is_empty() {
        d.set("M", text(&new.modified));
    }
    if moved {
        transform(full, &mut d, old.rect, rect);
    }
    if contents {
        d.set("Contents", text(&new.contents));
        d.remove(b"RC");
    }
    let free = new.kind == AnnotationKind::FreeText;
    let text_like = free || new.kind == AnnotationKind::Stamp;
    if color && !free {
        d.set("C", reals(&new.color));
    }
    if styled {
        d.set("CA", Object::Real(f64::from(s.opacity)));
        if s.width != os.width || s.dash != os.dash {
            let mut bs = dictionary! { "W" => f64::from(s.width) };
            if let Some(v) = s.dash {
                bs.set("S", "D");
                bs.set("D", reals(&[v, v]));
            }
            d.set("BS", bs);
        }
        if let Some(f) = s.fill {
            d.set("IC", reals(&f));
        } else if os.fill.is_some() {
            d.remove(b"IC");
        }
    }

    let rotate = page_rotation(inc.get_prev_documents(), page_id);
    let ours = d.has(OURS.as_bytes());
    let standard = get(full, &d, b"Name")
        .and_then(|o| o.as_name().ok())
        .and_then(|n| STAMP_NAMES.iter().find(|(name, _)| name.as_bytes() == n));
    // 前の版は四角を外観なしで保存していた。動かすなど何か変えたら作り直す。
    let bare = new.kind == AnnotationKind::Square && !d.has(b"AP");
    let mut regenerate = bare || color || styled || (free && (contents || resized));
    if regenerate && text_like {
        let only_opacity = !color && s.width == os.width && !(free && (contents || resized));
        if !ours && only_opacity {
            regenerate = false;
            fade(full, &mut inc.new_document, &mut d, s.opacity);
        } else if !free {
            // 画像や独自のスタンプは描き直せないので、外観はそのまま（辞書の値だけ変わる）。
            regenerate = standard.is_some();
        }
    }
    if regenerate {
        let value = Annotation {
            rect: if moved { rect } else { old.rect },
            style: Some(s),
            geometry: geometry(full, &d, new.kind).ok_or(SaveError::Invalid)?,
            ..new.clone()
        };
        let font = match new.kind {
            AnnotationKind::FreeText if !new.contents.trim().is_empty() => {
                let shown: String = new
                    .contents
                    .chars()
                    .filter(|c| !matches!(c, '\n' | '\r'))
                    .collect();
                Some(font_embed::embed_subset(FONT, FONT_NAME, &shown)?)
            }
            AnnotationKind::Stamp => standard
                .map(|(_, label)| font_embed::embed_subset(FONT, FONT_NAME, label))
                .transpose()?,
            _ => None,
        };
        let lines = [value.rect];
        let spec = match (new.kind, &font) {
            (AnnotationKind::FreeText, font) => Spec::FreeText {
                font: font.as_ref(),
                size: da_of(full, &d).1.unwrap_or(FREETEXT_SIZE),
            },
            (AnnotationKind::Stamp, Some(font)) => {
                let (name, label) = standard.ok_or(SaveError::Unsupported)?;
                Spec::Stamp { font, name, label }
            }
            _ => spec_for(&value, s, &lines).ok_or(SaveError::Unsupported)?,
        };
        let (made, ap) = annot_dict(&value, &spec, page_id, rotate, page_box(full, page_id))?;
        for key in [&b"Rect"[..], b"DA", b"DS", OURS.as_bytes()] {
            if let Ok(v) = made.get(key) {
                d.set(key, v.clone());
            }
        }
        if let Some(mut ap) = ap {
            if let Some(font) = &font {
                let type0 = font_embed::add_objects(&mut inc.new_document, font);
                if let Ok(Object::Dictionary(res)) = ap.dict.get_mut(b"Resources") {
                    res.set("Font", dictionary! { font.resource_name() => type0 });
                }
            }
            let ap = inc.new_document.add_object(ap);
            d.set("AP", dictionary! { "N" => ap });
            d.remove(b"AS");
        }
    }
    inc.new_document.objects.insert(id, d.into());
    Ok(())
}

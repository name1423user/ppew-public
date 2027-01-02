//! フォームの記入の追記保存（PD-M3-3b）。値（/V・/AS）と、文字・選択欄の見た目（/AP /N）を書く。
//!
//! JavaScript は実行しない: /AA・/CO には触れず、計算つきの欄の値も再計算しない。
//! /NeedAppearances は書き換えない（true にすると Acrobat が再計算するので、自前の /AP を書く）。
//! shortcut: 見た目は /DA の大きさと色・/Q・/MK の背景と枠だけを使い、字体は渡された1つの部分化フォントにする。
//! 櫛形（Comb）・書式の自動変換・リストの見た目の複数選択の並べ替えはしない。

use std::collections::HashMap;

use lopdf::{Dictionary, Document, IncrementalDocument, Object, ObjectId, Stream, StringFormat};

use super::{SaveError, form};
use crate::font_embed::{self, EmbeddedFont};
use crate::form::{FormOptions, MAX_NAME_BYTES};
use crate::load::{Limit, Limits, OpenError, guard, open_fields, open_full};
use crate::model::{FieldKind, MAX_VALUE_LEN};
use crate::outline::decode_text;

const FF_MULTILINE: i64 = 1 << 12;
const FF_PASSWORD: i64 = 1 << 13;
const FF_EDIT: i64 = 1 << 18;
const FF_MULTISELECT: i64 = 1 << 21;

struct Widget {
    id: ObjectId,
    rect: [f32; 4],
    /// チェック・ラジオの ON の名前（/AP /N のキーで /Off 以外。無ければ None）。
    on: Option<Vec<u8>>,
}

struct Target {
    id: ObjectId,
    kind: FieldKind,
    ff: i64,
    da: String,
    q: i64,
    opts: Vec<(String, String)>,
    widgets: Vec<Widget>,
    value: String,
    /// 指定された文字の大きさ（pt。0 は自動）。/DA を書き換える。
    size: Option<f32>,
}

#[derive(Clone, Default)]
struct Inh {
    ft: Option<Vec<u8>>,
    ff: i64,
    opt: Option<Object>,
    da: Option<Object>,
    q: Option<i64>,
}

fn deref<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Object> {
    doc.dereference(o).ok().map(|(_, o)| o)
}

fn rect_of(doc: &Document, d: &Dictionary) -> Option<[f32; 4]> {
    let a = deref(doc, d.get(b"Rect").ok()?)?.as_array().ok()?;
    let v: Vec<f32> = a
        .iter()
        .filter_map(|n| deref(doc, n)?.as_float().ok())
        .collect();
    let [x1, y1, x2, y2] = v[..] else { return None };
    if ![x1, y1, x2, y2].iter().all(|n| n.is_finite()) {
        return None;
    }
    Some([x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2)])
}

fn text_of(doc: &Document, o: &Object) -> Option<String> {
    match deref(doc, o)? {
        Object::String(s, _) => Some(decode_text(s)),
        Object::Name(n) => Some(String::from_utf8_lossy(n).into_owned()),
        _ => None,
    }
}

/// ASCII の表示できる文字だけなら PDFDocEncoding（そのまま）、それ以外は BOM つき UTF-16BE。
fn encode_text(s: &str) -> Object {
    if s.bytes()
        .all(|b| (0x20..0x7f).contains(&b) || b == b'\n' || b == b'\t')
    {
        return Object::String(s.as_bytes().to_vec(), StringFormat::Literal);
    }
    let mut v = vec![0xFE, 0xFF];
    v.extend(s.encode_utf16().flat_map(u16::to_be_bytes));
    Object::String(v, StringFormat::Literal)
}

/// 見つけた欄（名前が `want` にあるもの）を集める。同じ名前の欄は1つの欄なので全部集める
/// （ISO 32000-1 12.7.3.2）。種類や選択肢が先の物と違うものは書かない（`form::merge_same_names` と揃える）。
fn find(
    doc: &Document,
    want: &HashMap<&str, &str>,
    opts: &FormOptions,
) -> Result<HashMap<String, Vec<Target>>, SaveError> {
    let mut out: HashMap<String, Vec<Target>> = HashMap::new();
    let Some(acro) = doc
        .catalog()
        .ok()
        .and_then(|c| c.get(b"AcroForm").ok())
        .and_then(|a| deref(doc, a))
        .and_then(|a| a.as_dict().ok())
    else {
        return Ok(out);
    };
    let roots = acro
        .get(b"Fields")
        .ok()
        .and_then(|f| deref(doc, f))
        .and_then(|f| f.as_array().ok())
        .cloned()
        .unwrap_or_default();
    let base = Inh {
        da: acro.get(b"DA").ok().cloned(),
        q: acro
            .get(b"Q")
            .ok()
            .and_then(|q| deref(doc, q)?.as_i64().ok()),
        ..Inh::default()
    };
    let mut seen = std::collections::HashSet::new();
    let mut stack: Vec<(Object, Option<String>, Inh, usize)> = roots
        .into_iter()
        .rev()
        .map(|o| (o, None, base.clone(), 0))
        .collect();
    let mut nodes = 0usize;
    while let Some((o, parent, inh, depth)) = stack.pop() {
        nodes += 1;
        if nodes > opts.max_fields {
            return Err(OpenError::TooLarge(Limit::Annots).into());
        }
        if depth >= opts.max_depth {
            return Err(OpenError::TooLarge(Limit::Nesting).into());
        }
        let Object::Reference(id) = o else { continue };
        let Some(d) = doc.get_dictionary(id).ok() else {
            continue;
        };
        if !seen.insert(id) {
            continue;
        }
        let name = match d.get(b"T").ok().and_then(|t| deref(doc, t)) {
            Some(Object::String(s, _)) => {
                let part = decode_text(s);
                let full = parent
                    .as_ref()
                    .map_or(part.clone(), |p| format!("{p}.{part}"));
                if full.len() > opts.max_name_bytes.min(MAX_NAME_BYTES) {
                    return Err(OpenError::TooLarge(Limit::NameLength).into());
                }
                Some(full)
            }
            _ => parent.clone(),
        };
        let mut inh = inh;
        if let Some(f) = d
            .get(b"FT")
            .ok()
            .and_then(|f| deref(doc, f)?.as_name().ok())
        {
            inh.ft = Some(f.to_vec());
        }
        if let Some(f) = d.get(b"Ff").ok().and_then(|f| deref(doc, f)?.as_i64().ok()) {
            inh.ff = f;
        }
        if let Ok(o) = d.get(b"Opt") {
            inh.opt = Some(o.clone());
        }
        if let Ok(o) = d.get(b"DA") {
            inh.da = Some(o.clone());
        }
        if let Some(q) = d.get(b"Q").ok().and_then(|q| deref(doc, q)?.as_i64().ok()) {
            inh.q = Some(q);
        }
        let kids: Vec<Object> = d
            .get(b"Kids")
            .ok()
            .and_then(|k| deref(doc, k)?.as_array().ok())
            .cloned()
            .unwrap_or_default();
        let is_field = |k: &Object| {
            k.as_reference()
                .ok()
                .and_then(|r| doc.get_dictionary(r).ok())
                .is_some_and(|k| k.has(b"T"))
        };
        if kids.iter().any(is_field) {
            let sub = kids.into_iter().filter(is_field).rev();
            stack.extend(sub.map(|k| (k, name.clone(), inh.clone(), depth + 1)));
            continue;
        }
        let Some(name) = name else { continue };
        if !want.contains_key(name.as_str()) {
            continue;
        }
        let kind = match (inh.ft.as_deref(), inh.ff) {
            (Some(b"Tx"), _) => FieldKind::Text,
            (Some(b"Btn"), f) if f & (1 << 16) != 0 => FieldKind::Button,
            (Some(b"Btn"), f) if f & (1 << 15) != 0 => FieldKind::Radio,
            (Some(b"Btn"), _) => FieldKind::Check,
            (Some(b"Ch"), _) => FieldKind::Choice,
            // 署名欄（/Sig）や壊れた欄には書かない
            _ => continue,
        };
        let wids: Vec<ObjectId> = if kids.is_empty() {
            vec![id]
        } else {
            kids.iter().filter_map(|k| k.as_reference().ok()).collect()
        };
        let mut widgets = Vec::new();
        for w in wids {
            let Ok(wd) = doc.get_dictionary(w) else {
                continue;
            };
            let Some(rect) = rect_of(doc, wd) else {
                continue;
            };
            let on = wd
                .get(b"AP")
                .ok()
                .and_then(|a| deref(doc, a)?.as_dict().ok())
                .and_then(|a| deref(doc, a.get(b"N").ok()?)?.as_dict().ok())
                .and_then(|n| n.iter().map(|(k, _)| k.clone()).find(|k| k != b"Off"));
            widgets.push(Widget { id: w, rect, on });
        }
        let da = inh
            .da
            .as_ref()
            .and_then(|o| text_of(doc, o))
            .unwrap_or_default();
        let opts_list = inh
            .opt
            .as_ref()
            .and_then(|o| deref(doc, o)?.as_array().ok())
            .map(|a| {
                a.iter()
                    .filter_map(|e| match deref(doc, e)? {
                        Object::Array(p) => {
                            Some((text_of(doc, p.first()?)?, text_of(doc, p.get(1)?)?))
                        }
                        o => {
                            let s = text_of(doc, o)?;
                            Some((s.clone(), s))
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let value = want[name.as_str()].to_string();
        let same = out.entry(name).or_default();
        if same.first().is_some_and(|t| {
            (t.kind, t.ff & (1 << 17)) != (kind, inh.ff & (1 << 17))
                || (kind == FieldKind::Choice && t.opts != opts_list)
        }) {
            continue;
        }
        same.push(Target {
            id,
            kind,
            ff: inh.ff,
            da,
            q: inh.q.unwrap_or(0),
            opts: opts_list,
            widgets,
            value,
            size: None,
        });
    }
    Ok(out)
}

/// /DA から (大きさ, 色の指定)。大きさ 0 は自動。
fn parse_da(da: &str) -> (f32, String) {
    let t: Vec<&str> = da.split_whitespace().collect();
    let mut size: f32 = 0.0;
    let mut color = "0 g".to_string();
    for (i, w) in t.iter().enumerate() {
        match *w {
            "Tf" if i >= 1 => size = t[i - 1].parse().unwrap_or(0.0),
            "g" if i >= 1 => color = format!("{} g", t[i - 1]),
            "rg" if i >= 3 => color = format!("{} {} {} rg", t[i - 3], t[i - 2], t[i - 1]),
            _ => {}
        }
    }
    let ok = |s: &str| {
        s.split_whitespace()
            .all(|p| p.parse::<f32>().is_ok() || p == "g" || p == "rg")
    };
    (
        if size.is_finite() && size >= 0.0 {
            size
        } else {
            0.0
        },
        if ok(&color) { color } else { "0 g".into() },
    )
}

fn color_op(doc: &Document, wd: &Dictionary, key: &[u8], stroke: bool) -> Option<String> {
    let mk = deref(doc, wd.get(b"MK").ok()?)?.as_dict().ok()?;
    let a = deref(doc, mk.get(key).ok()?)?.as_array().ok()?;
    let v: Vec<f32> = a
        .iter()
        .filter_map(|n| deref(doc, n)?.as_float().ok())
        .collect();
    let (g, rg) = if stroke { ("G", "RG") } else { ("g", "rg") };
    match v[..] {
        [x] => Some(format!("{x:.3} {g}")),
        [r, gg, b] => Some(format!("{r:.3} {gg:.3} {b:.3} {rg}")),
        _ => None,
    }
}

/// `da` の `Tf` の大きさだけを差し替える。`Tf` が無ければ Helv で作る。色などはそのまま。
fn with_size(da: &str, size: f32) -> String {
    let mut t: Vec<String> = da.split_whitespace().map(String::from).collect();
    match t.iter().rposition(|w| w == "Tf") {
        Some(i) if i >= 1 => t[i - 1] = size.to_string(),
        _ => t
            .splice(0..0, ["/Helv".into(), size.to_string(), "Tf".into()])
            .for_each(drop),
    }
    t.join(" ")
}

/// 表示する行を折り返す（幅 `max` に収まるまで。1文字が収まらなくても1文字は置く）。
pub(super) fn wrap(font: &EmbeddedFont, line: &str, size: f32, max: f32) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut w = 0.0;
    for c in line.chars() {
        let a = font.advance(c).unwrap_or(1000) as f32 * size / 1000.0;
        if w + a > max && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
            w = 0.0;
        }
        cur.push(c);
        w += a;
    }
    out.push(cur);
    out
}

fn width(font: &EmbeddedFont, s: &str, size: f32) -> f32 {
    s.chars()
        .map(|c| font.advance(c).unwrap_or(1000) as f32)
        .sum::<f32>()
        * size
        / 1000.0
}

/// 文字・選択欄の外観。`lines` は (表示する文字, 選ばれている行か)。
fn appearance(
    doc: &Document,
    t: &Target,
    w: &Widget,
    lines: &[(String, bool)],
    font: Option<(&EmbeddedFont, ObjectId)>,
) -> Result<Stream, SaveError> {
    let [l, b, r, tp] = w.rect;
    let (ww, hh) = (r - l, tp - b);
    let wd = doc
        .get_dictionary(w.id)
        .map_err(|_| SaveError::Unsupported)?;
    let mut c = String::new();
    if let Some(bg) = color_op(doc, wd, b"BG", false) {
        c.push_str(&format!("q {bg} 0 0 {ww:.3} {hh:.3} re f Q\n"));
    }
    if let Some(bc) = color_op(doc, wd, b"BC", true) {
        c.push_str(&format!(
            "q {bc} 1 w 0.5 0.5 {:.3} {:.3} re S Q\n",
            ww - 1.0,
            hh - 1.0
        ));
    }
    let (da_size, color) = parse_da(&t.da);
    let multi = t.kind == FieldKind::Text && t.ff & FF_MULTILINE != 0;
    let listbox = t.kind == FieldKind::Choice && t.ff & (1 << 17) == 0;
    let size = if da_size > 0.0 {
        da_size
    } else if multi || listbox {
        12.0
    } else {
        (hh - 4.0).clamp(4.0, 12.0)
    };
    if let Some((font, _)) = font {
        c.push_str(&format!(
            "/Tx BMC q 1 1 {:.3} {:.3} re W n\n",
            (ww - 2.0).max(0.0),
            (hh - 2.0).max(0.0)
        ));
        let mut y = hh - 2.0 - size;
        let mut shown = 0usize;
        for (text, sel) in lines {
            let parts = if multi {
                wrap(font, text, size, ww - 4.0)
            } else {
                vec![text.clone()]
            };
            for p in parts {
                if p.is_empty() {
                    y -= size * 1.2;
                    continue;
                }
                if !multi && !listbox {
                    y = (hh - size) / 2.0 + size * 0.2;
                }
                if *sel {
                    c.push_str(&format!(
                        "q 0.6 0.75 0.85 rg 1 {:.3} {:.3} {:.3} re f Q\n",
                        y - size * 0.2,
                        ww - 2.0,
                        size * 1.2
                    ));
                }
                let x = match t.q {
                    1 => ((ww - width(font, &p, size)) / 2.0).max(2.0),
                    2 => (ww - 2.0 - width(font, &p, size)).max(2.0),
                    _ => 2.0,
                };
                c.push_str(&format!(
                    "BT /{} {size:.3} Tf {color} 1 0 0 1 {x:.3} {y:.3} Tm {} ET\n",
                    font.resource_name(),
                    font.show(&p)?
                ));
                y -= size * 1.2;
                shown += 1;
                if shown > 4096 {
                    break;
                }
            }
        }
        c.push_str("Q EMC");
    }
    let mut res = Dictionary::new();
    if let Some((f, id)) = font {
        let mut fonts = Dictionary::new();
        fonts.set(f.resource_name(), id);
        res.set("Font", fonts);
    }
    Ok(form(&[0.0, 0.0, ww, hh], c, res))
}

/// 欄の値を記入して追記保存する。`values` は (欄の完全修飾名, 新しい値)。
/// 文字欄は値そのまま、チェックは "Yes"（ON の名前でも可）か "Off"、ラジオはウィジェットの ON の名前か "Off"、
/// 選択欄は /Opt の値（複数選択は改行で区切る）。`font` は TrueType（日本語を含む）で、見た目に使う文字だけ部分化して埋め込む。
/// 欄が無い・署名欄・ボタンは `NoField`/`Invalid`、読み取り専用は `ReadOnly`。計算や検証は動かさない。
pub fn save_form_values(
    data: &[u8],
    values: &[(&str, &str)],
    font: &[u8],
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    guard(|| Ok(fill(data, values, font, None, limits))).map_err(SaveError::from)?
}

/// [`save_form_values`] に加えて、`sizes`（欄の完全修飾名, pt。0 は自動）の欄の文字の大きさを /DA に書き、
/// 見た目もその大きさで作り直す。`sizes` の欄は `values` にも入れる。
pub fn save_form_values_sized(
    data: &[u8],
    values: &[(&str, &str)],
    sizes: &[(&str, f32)],
    font: &[u8],
    password: Option<&str>,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    guard(|| Ok(fill_sized(data, values, sizes, font, password, limits)))
        .map_err(SaveError::from)?
}

/// [`save_form_values`] の暗号化した PDF 版（暗号を保ったまま追記する）。
pub fn save_form_values_with_password(
    data: &[u8],
    values: &[(&str, &str)],
    font: &[u8],
    password: &str,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    guard(|| Ok(fill(data, values, font, Some(password), limits))).map_err(SaveError::from)?
}

pub(super) fn fill(
    data: &[u8],
    values: &[(&str, &str)],
    font: &[u8],
    password: Option<&str>,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    fill_sized(data, values, &[], font, password, limits)
}

fn fill_sized(
    data: &[u8],
    values: &[(&str, &str)],
    sizes: &[(&str, f32)],
    font: &[u8],
    password: Option<&str>,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    if !data.starts_with(b"%PDF-") {
        return Err(SaveError::Unsupported);
    }
    if values.iter().any(|(_, v)| v.len() > MAX_VALUE_LEN)
        || sizes.iter().any(|(_, s)| !(0.0..=1000.0).contains(s))
    {
        return Err(SaveError::Invalid);
    }
    let doc = match password {
        None => open_fields(data, "", limits)?,
        Some(_) => open_full(data, password, limits)?,
    };
    // 利用者パスワードが空の暗号化文書も断る（注釈の追記と同じ。権限の制限を通り抜けないように）。
    if password.is_none() && doc.was_encrypted() {
        return Err(OpenError::Password.into());
    }
    if doc.xref_recovery.is_some() {
        return Err(SaveError::Unsupported);
    }
    let want: HashMap<&str, &str> = values.iter().copied().collect();
    let mut found = find(&doc, &want, &FormOptions::from_limits(limits))?;
    if found.len() != want.len() {
        return Err(SaveError::NoField);
    }
    for (name, size) in sizes {
        for t in found.get_mut(*name).ok_or(SaveError::NoField)? {
            t.da = with_size(&t.da, *size);
            t.size = Some(*size);
        }
    }
    // 検査と、書く物（/V・各ウィジェットの /AS・表示する行）を決める。
    type Lines = Vec<(String, bool)>;
    struct Plan {
        v: Option<Object>,
        // (ウィジェット, /AS, 表示する行。Some なら /AP を作る)
        w: Vec<(usize, Option<Vec<u8>>, Option<Lines>)>,
    }
    let mut plans: Vec<(&Target, Plan)> = Vec::new();
    let mut chars = String::new();
    let mut names: Vec<_> = found.values().flatten().collect();
    names.sort_by_key(|t| t.id);
    for t in names {
        if t.ff & 1 != 0 {
            return Err(SaveError::ReadOnly);
        }
        let val = &t.value;
        let n = t.widgets.len();
        let plan = match t.kind {
            FieldKind::Text => {
                if doc
                    .get_dictionary(t.id)
                    .ok()
                    .and_then(|d| deref(&doc, d.get(b"MaxLen").ok()?)?.as_i64().ok())
                    .is_some_and(|m| m >= 0 && val.chars().count() as i64 > m)
                {
                    return Err(SaveError::Invalid);
                }
                let one = if t.ff & FF_MULTILINE != 0 {
                    val.replace("\r\n", "\n").replace('\r', "\n")
                } else {
                    val.replace(['\r', '\n'], " ")
                };
                let shown = if t.ff & FF_PASSWORD != 0 {
                    one.chars()
                        .map(|c| if c == '\n' { c } else { '*' })
                        .collect()
                } else {
                    one.clone()
                };
                // フォントに無い字（異体字など）があっても値は保存し、見た目だけ置き換える。
                let lines: Vec<(String, bool)> = shown
                    .split('\n')
                    .map(|s| (font_embed::drawable(font, s), false))
                    .collect();
                for (s, _) in &lines {
                    chars.push_str(s);
                }
                Plan {
                    v: Some(encode_text(&one)),
                    w: (0..n).map(|i| (i, None, Some(lines.clone()))).collect(),
                }
            }
            FieldKind::Check => {
                let on = t
                    .widgets
                    .iter()
                    .find_map(|w| w.on.clone())
                    .unwrap_or_else(|| b"Yes".to_vec());
                let off = matches!(val.as_str(), "Off" | "");
                if !off
                    && !matches!(val.as_str(), "Yes" | "On" | "true" | "1")
                    && val.as_bytes() != on
                {
                    return Err(SaveError::Invalid);
                }
                let name = if off { b"Off".to_vec() } else { on };
                Plan {
                    v: Some(Object::Name(name.clone())),
                    w: (0..n).map(|i| (i, Some(name.clone()), None)).collect(),
                }
            }
            FieldKind::Radio => {
                let off = matches!(val.as_str(), "Off" | "");
                if !off
                    && !t
                        .widgets
                        .iter()
                        .any(|w| w.on.as_deref() == Some(val.as_bytes()))
                {
                    return Err(SaveError::Invalid);
                }
                let name = if off {
                    b"Off".to_vec()
                } else {
                    val.as_bytes().to_vec()
                };
                Plan {
                    v: Some(Object::Name(name.clone())),
                    w: t.widgets
                        .iter()
                        .enumerate()
                        .map(|(i, w)| {
                            let s = if w.on.as_deref() == Some(name.as_slice()) {
                                name.clone()
                            } else {
                                b"Off".to_vec()
                            };
                            (i, Some(s), None)
                        })
                        .collect(),
                }
            }
            FieldKind::Choice => {
                let picked: Vec<&str> = if val.is_empty() {
                    vec![]
                } else if t.ff & FF_MULTISELECT != 0 {
                    val.split('\n').collect()
                } else {
                    vec![val.as_str()]
                };
                let combo_edit = t.ff & (1 << 17) != 0 && t.ff & FF_EDIT != 0;
                if !combo_edit && picked.iter().any(|p| !t.opts.iter().any(|(x, _)| x == p)) {
                    return Err(SaveError::Invalid);
                }
                let label = |x: &str| {
                    t.opts
                        .iter()
                        .find(|(e, _)| e == x)
                        .map_or(x.to_string(), |(_, l)| l.clone())
                };
                let listbox = t.ff & (1 << 17) == 0;
                let mut lines: Vec<(String, bool)> = if listbox {
                    t.opts
                        .iter()
                        .map(|(e, l)| (l.clone(), picked.contains(&e.as_str())))
                        .collect()
                } else {
                    picked.iter().map(|p| (label(p), false)).collect()
                };
                // 選択肢の字がフォントに無くても値は保存する（見た目だけ置き換える）。
                for (s, _) in &mut lines {
                    *s = font_embed::drawable(font, s);
                    chars.push_str(s);
                }
                let v = match picked[..] {
                    [] => encode_text(""),
                    [one] => encode_text(one),
                    _ => Object::Array(picked.iter().map(|p| encode_text(p)).collect()),
                };
                Plan {
                    v: Some(v),
                    w: (0..n).map(|i| (i, None, Some(lines.clone()))).collect(),
                }
            }
            FieldKind::Button => return Err(SaveError::Invalid),
        };
        plans.push((t, plan));
    }
    let mut inc = IncrementalDocument::create_from(data.to_vec(), doc);
    let chars: String = chars.chars().filter(|c| *c != '\n').collect();
    let embedded = if chars.is_empty() {
        None
    } else {
        let f = font_embed::embed_subset(font, "NotoSansJP-Regular", &chars)?;
        let id = font_embed::add_objects(&mut inc.new_document, &f);
        Some((f, id))
    };
    let fref = embedded.as_ref().map(|(f, id)| (f, *id));
    for (t, plan) in plans {
        let mut aps = Vec::new();
        for (i, as_name, lines) in &plan.w {
            let w = &t.widgets[*i];
            let ap = match lines {
                Some(l) => Some(appearance(inc.get_prev_documents(), t, w, l, fref)?),
                None => None,
            };
            aps.push((w.id, as_name.clone(), ap));
        }
        for (wid, as_name, ap) in aps {
            let ap_id = ap.map(|s| inc.new_document.add_object(s));
            inc.opt_clone_object_to_new_document(wid)
                .map_err(|_| SaveError::Unsupported)?;
            let d = inc
                .new_document
                .get_dictionary_mut(wid)
                .map_err(|_| SaveError::Unsupported)?;
            if let Some(n) = as_name {
                d.set("AS", Object::Name(n));
            }
            if let Some(a) = ap_id {
                d.set("AP", lopdf::dictionary! { "N" => a });
            }
            // ウィジェット自身の /DA は欄の /DA より優先されるので、そちらも合わせる。
            if t.size.is_some() && d.has(b"DA") {
                d.set("DA", Object::string_literal(t.da.as_str()));
            }
        }
        inc.opt_clone_object_to_new_document(t.id)
            .map_err(|_| SaveError::Unsupported)?;
        let d = inc
            .new_document
            .get_dictionary_mut(t.id)
            .map_err(|_| SaveError::Unsupported)?;
        if let Some(v) = plan.v {
            d.set("V", v);
        }
        if t.kind == FieldKind::Choice {
            d.remove(b"I");
        }
        if t.size.is_some() {
            d.set("DA", Object::string_literal(t.da.as_str()));
        }
    }
    let mut out = Vec::with_capacity(data.len() + 4096);
    inc.save_to(&mut out).map_err(|_| SaveError::Unsupported)?;
    Ok(out)
}

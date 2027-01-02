//! AcroForm の読み込み（PD-M3-3a、AC-008・009）。/AcroForm /Fields の木から欄の名前・種類・値・
//! 見た目の位置を読む。**JavaScript は実行も解釈もしない**（/AA・/CO は有無だけ見る。文字列は読まない）。
//! 壊れた欄（循環・欠けた参照・種類不明）は読み飛ばして `warnings` に件数だけ残す。

use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Document, Object, ObjectId};

use crate::load::{Limit, Limits, OpenError, PasswordError, classify, open_fields};
use crate::model::{FieldKind, FormField};
use crate::outline::decode_text;

pub type FormError = OpenError;

pub const MAX_FIELDS: usize = 100_000;
pub const MAX_OPTIONS: usize = 10_000;
pub const MAX_NAME_BYTES: usize = 1024;
pub const MAX_VALUE_BYTES: usize = 1 << 20;
/// フォーム全体で作る文字列（名前・値・選択肢）の合計。
pub const MAX_TEXT_BYTES: usize = 64 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormOptions {
    /// 木の節とウィジェットの数の合計（`Limit::Annots`）。
    pub max_fields: usize,
    /// 木の深さ（`Limit::Nesting`）。
    pub max_depth: usize,
    /// 部分名・完全修飾名・値のバイト数（`Limit::NameLength`）。
    pub max_name_bytes: usize,
    pub max_value_bytes: usize,
    /// 1つの欄の選択肢の数（`Limit::Values`）。
    pub max_options: usize,
    /// 全部の欄の文字列の合計（`Limit::NameLength`）。親から受け継いだ値は欄の数ぶん数える。
    pub max_text_bytes: usize,
}

impl FormOptions {
    pub fn from_limits(l: &Limits) -> Self {
        Self {
            max_depth: l.max_nesting_depth,
            ..Self::default()
        }
    }
}

impl Default for FormOptions {
    fn default() -> Self {
        Self {
            max_fields: MAX_FIELDS,
            max_depth: 64,
            max_name_bytes: MAX_NAME_BYTES,
            max_value_bytes: MAX_VALUE_BYTES,
            max_options: MAX_OPTIONS,
            max_text_bytes: MAX_TEXT_BYTES,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Widget {
    /// 0 始まり。分からなければ `None`。
    pub page: Option<usize>,
    /// `[x1, y1, x2, y2]`（正規化済み）。
    pub rect: Option<[f32; 4]>,
    /// ラジオ・チェックの ON の名前（/AP /N のキーのうち /Off 以外）。
    pub on: Option<String>,
    /// /MK の /R（反時計回り。0・90・180・270 に直す）。
    pub rotation: i32,
    /// 見た目（/AP /N）を持つ。
    pub has_appearance: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChoiceOption {
    pub export: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldInfo {
    /// 完全修飾名（親の /T を「.」でつなぐ）。
    pub name: String,
    pub kind: FieldKind,
    /// 選択欄のとき、プルダウン（/Ff の Combo）なら true、リストなら false。
    pub combo: bool,
    /// /V。名前（チェックの `Yes` など）も文字列にする。配列（複数選択）は改行でつなぐ。
    pub value: String,
    pub default_value: String,
    pub options: Vec<ChoiceOption>,
    pub read_only: bool,
    pub required: bool,
    /// /MaxLen（親から継承）。
    pub max_len: Option<usize>,
    /// /Ff のビット13（複数行）。
    pub multiline: bool,
    /// /DA の文字の大きさ（pt。親・/AcroForm から継承し、先頭のウィジェットの /DA が勝つ）。0 は自動。
    pub font_size: f32,
    /// /AA の /C（計算）・/V（検証）・/F（書式）・/K（入力）の有無。実行しない。
    pub calculated: bool,
    pub validated: bool,
    pub formatted: bool,
    pub keystroke: bool,
    pub widgets: Vec<Widget>,
}

/// 署名欄（/FT /Sig）。署名の作成・検証の画面が欄を選ぶのに使う（PD-M4-1b）。
#[derive(Debug, Clone, PartialEq)]
pub struct SignatureFieldInfo {
    /// 完全修飾名。
    pub name: String,
    /// 先頭のウィジェットのページ（0 始まり）。分からなければ 0（`rect` も 0 なので見えない欄と同じ扱い）。
    pub page: usize,
    /// `[x1, y1, x2, y2]`（正規化済み）。分からなければ `[0.0; 4]`。
    pub rect: [f32; 4],
    /// /V が署名辞書を指している。
    pub signed: bool,
    /// 署名済みで /V が間接参照のときの署名辞書の番号。
    pub value_ref: Option<ObjectId>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FormInfo {
    pub fields: Vec<FieldInfo>,
    /// 署名欄（`fields` には入れない）。
    pub signature_fields: Vec<SignatureFieldInfo>,
    /// /AcroForm に /XFA がある。
    pub xfa: bool,
    /// XFA で /Fields が空（動的 XFA。記入できない）。
    pub xfa_dynamic: bool,
    /// /CO があるか、計算つきの欄がある。
    pub has_calculation: bool,
    pub has_validation: bool,
    /// 読み飛ばした壊れた欄の数。
    pub warnings: usize,
    /// 名前・値・選択肢が大きすぎて読み飛ばした欄の数。
    pub too_big: usize,
}

impl FormInfo {
    /// 位置のある欄を `model::FormField` にする（先頭のウィジェット。位置不明は除く）。
    pub fn to_model_fields(&self) -> Vec<FormField> {
        self.fields
            .iter()
            .filter_map(|f| {
                let w = f.widgets.first()?;
                Some(FormField {
                    kind: f.kind,
                    name: f.name.clone(),
                    value: f.value.clone(),
                    page: w.page?,
                    rect: w.rect?,
                })
            })
            .collect()
    }
}

/// フォームを読む。AcroForm が無ければ空。
pub fn read_form(data: &[u8], limits: &Limits) -> Result<FormInfo, FormError> {
    let doc = open_fields(data, "", limits)?;
    form_info(&doc, &FormOptions::from_limits(limits))
}

/// 復号して読む。パスワードは読んだら捨てる。
pub fn read_form_with_password(
    data: &[u8],
    password: zeroize::Zeroizing<String>,
    limits: &Limits,
) -> Result<FormInfo, PasswordError> {
    let doc = open_fields(data, &password, limits).map_err(|e| classify(e, &password))?;
    form_info(&doc, &FormOptions::from_limits(limits)).map_err(PasswordError::Open)
}

fn dict<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Dictionary> {
    doc.dereference(o).ok()?.1.as_dict().ok()
}

fn int(doc: &Document, d: &Dictionary, key: &[u8]) -> Option<i64> {
    let (_, o) = doc.dereference(d.get(key).ok()?).ok()?;
    o.as_i64().ok()
}

/// 親から受け継ぐ属性。
#[derive(Clone, Default)]
struct Inherit<'a> {
    ft: Option<&'a [u8]>,
    ff: i64,
    v: Option<&'a Object>,
    dv: Option<&'a Object>,
    opt: Option<&'a Object>,
    max_len: Option<usize>,
    da: Option<&'a Object>,
}

/// /DA の `Tf` の大きさ。無い・壊れているものは 0（自動）。長すぎる /DA は読まない。
pub(crate) fn da_size(doc: &Document, o: &Object) -> f32 {
    let Ok((_, Object::String(s, _))) = doc.dereference(o) else {
        return 0.0;
    };
    if s.len() > 4096 {
        return 0.0;
    }
    let text = String::from_utf8_lossy(s);
    let t: Vec<&str> = text.split_whitespace().collect();
    t.windows(2)
        .rev()
        .find(|w| w[1] == "Tf")
        .and_then(|w| w[0].parse::<f32>().ok())
        .filter(|v| v.is_finite() && *v >= 0.0)
        .unwrap_or(0.0)
}

pub fn form_info(doc: &Document, opts: &FormOptions) -> Result<FormInfo, FormError> {
    let mut info = FormInfo::default();
    let Some(acro) = doc
        .catalog()
        .ok()
        .and_then(|c| c.get(b"AcroForm").ok())
        .and_then(|a| dict(doc, a))
    else {
        return Ok(info);
    };
    let roots: Vec<&Object> = acro
        .get(b"Fields")
        .ok()
        .and_then(|f| doc.dereference(f).ok())
        .and_then(|(_, f)| f.as_array().ok())
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    info.xfa = acro.has(b"XFA");
    info.xfa_dynamic = info.xfa && roots.is_empty();
    info.has_calculation = acro
        .get(b"CO")
        .ok()
        .and_then(|c| doc.dereference(c).ok())
        .and_then(|(_, c)| c.as_array().ok())
        .is_some_and(|a| !a.is_empty());

    let pages: HashMap<ObjectId, usize> = doc
        .get_pages()
        .into_iter()
        .map(|(n, id)| (id, n as usize - 1))
        .collect();
    let mut annot_page: Option<HashMap<ObjectId, usize>> = None;

    let mut seen: HashSet<ObjectId> = HashSet::new();
    // 積んだ節とウィジェットの数（共有の /Kids は、参照されるたびに数える）
    let mut items = roots.len();
    let mut text_left = opts.max_text_bytes;
    if items > opts.max_fields {
        return Err(OpenError::TooLarge(Limit::Annots));
    }
    // (節, 親の名前, 受け継ぐ属性, 深さ)
    let base = Inherit {
        da: acro.get(b"DA").ok(),
        ..Inherit::default()
    };
    let mut stack: Vec<(&Object, Option<String>, Inherit, usize)> = roots
        .into_iter()
        .rev()
        .map(|o| (o, None, base.clone(), 0))
        .collect();
    while let Some((o, parent, inh, depth)) = stack.pop() {
        if depth >= opts.max_depth {
            return Err(OpenError::TooLarge(Limit::Nesting));
        }
        let Ok((id, obj)) = doc.dereference(o) else {
            info.warnings += 1;
            continue;
        };
        let Ok(d) = obj.as_dict() else {
            info.warnings += 1;
            continue;
        };
        // 参照で来た節だけ循環を調べる（直接の辞書は入れ子の深さが止める）
        let own_id = match o {
            Object::Reference(r) => Some(*r),
            _ => id,
        };
        if let Some(i) = own_id
            && !seen.insert(i)
        {
            info.warnings += 1;
            continue;
        }
        // 大きすぎる欄はその欄（と子）だけ読み飛ばし、ほかの欄は読む。
        let name = match d.get(b"T").ok().and_then(|t| doc.dereference(t).ok()) {
            Some((_, Object::String(s, _))) => {
                if s.len() > opts.max_name_bytes {
                    info.too_big += 1;
                    continue;
                }
                let part = decode_text(s);
                let full = match &parent {
                    Some(p) => format!("{p}.{part}"),
                    None => part,
                };
                if full.len() > opts.max_name_bytes {
                    info.too_big += 1;
                    continue;
                }
                charge(&mut text_left, full.len())?;
                Some(full)
            }
            _ => parent.clone(),
        };
        let mut inh = inh;
        if let Some(ft) = d
            .get(b"FT")
            .ok()
            .and_then(|f| doc.dereference(f).ok())
            .and_then(|(_, f)| f.as_name().ok())
        {
            inh.ft = Some(ft);
        }
        if let Some(ff) = int(doc, d, b"Ff") {
            inh.ff = ff;
        }
        inh.v = d.get(b"V").ok().or(inh.v);
        inh.dv = d.get(b"DV").ok().or(inh.dv);
        inh.opt = d.get(b"Opt").ok().or(inh.opt);
        inh.da = d.get(b"DA").ok().or(inh.da);
        if let Some(m) = int(doc, d, b"MaxLen") {
            inh.max_len = usize::try_from(m).ok();
        }

        let kids = d
            .get(b"Kids")
            .ok()
            .and_then(|k| doc.dereference(k).ok())
            .and_then(|(_, k)| k.as_array().ok());
        items = items.saturating_add(kids.map_or(0, Vec::len));
        if items > opts.max_fields {
            return Err(OpenError::TooLarge(Limit::Annots));
        }
        let kids: Vec<&Object> = kids.map(|a| a.iter().collect()).unwrap_or_default();
        // /T を持つ子は欄、持たない子はこの欄のウィジェット
        let (fields, widgets): (Vec<&Object>, Vec<&Object>) = kids
            .into_iter()
            .partition(|k| dict(doc, k).is_some_and(|k| k.has(b"T")));
        if !fields.is_empty() {
            stack.extend(
                fields
                    .into_iter()
                    .rev()
                    .map(|k| (k, name.clone(), inh.clone(), depth + 1)),
            );
            continue;
        }
        let Some(name) = name else {
            info.warnings += 1;
            continue;
        };
        let wobjs: Vec<(Option<ObjectId>, &Dictionary)> = if widgets.is_empty() {
            vec![(own_id, d)]
        } else {
            widgets
                .into_iter()
                .filter_map(|w| {
                    let id = match w {
                        Object::Reference(r) => Some(*r),
                        _ => None,
                    };
                    dict(doc, w).map(|w| (id, w))
                })
                .collect()
        };
        let ff = inh.ff;
        let (kind, combo) = match inh.ft {
            Some(b"Tx") => (FieldKind::Text, false),
            Some(b"Btn") if ff & (1 << 16) != 0 => (FieldKind::Button, false),
            Some(b"Btn") if ff & (1 << 15) != 0 => (FieldKind::Radio, false),
            Some(b"Btn") => (FieldKind::Check, false),
            Some(b"Ch") => (FieldKind::Choice, ff & (1 << 17) != 0),
            // 署名欄（/Sig）は sign が扱う。種類の無い節は壊れた欄
            Some(b"Sig") => {
                let Some(&(wid, w)) = wobjs.first() else {
                    info.warnings += 1;
                    continue;
                };
                let signed = inh
                    .v
                    .and_then(|v| doc.dereference(v).ok())
                    .is_some_and(|(_, o)| o.as_dict().is_ok());
                info.signature_fields.push(SignatureFieldInfo {
                    name,
                    page: widget_page(doc, &pages, &mut annot_page, wid, w).unwrap_or(0),
                    rect: rect(doc, w).unwrap_or([0.0; 4]),
                    signed,
                    value_ref: inh.v.and_then(|v| v.as_reference().ok()).filter(|_| signed),
                });
                continue;
            }
            _ => {
                info.warnings += 1;
                continue;
            }
        };
        // `Limit::Values` はこの欄だけが大きい。合計の超過（`charge`）はそのまま断る。
        let texts = text_value(doc, inh.v, opts, &mut text_left).and_then(|v| {
            let dv = text_value(doc, inh.dv, opts, &mut text_left)?;
            Ok((v, dv, options(doc, inh.opt, opts, &mut text_left)?))
        });
        let (value, default_value, options) = match texts {
            Err(OpenError::TooLarge(Limit::Values)) => {
                info.too_big += 1;
                continue;
            }
            other => other?,
        };
        let mut f = FieldInfo {
            name,
            kind,
            combo,
            value,
            default_value,
            options,
            read_only: ff & 1 != 0,
            required: ff & 2 != 0,
            max_len: inh.max_len,
            multiline: ff & (1 << 12) != 0,
            font_size: wobjs
                .first()
                .and_then(|(_, w)| w.get(b"DA").ok())
                .or(inh.da)
                .map_or(0.0, |o| da_size(doc, o)),
            calculated: false,
            validated: false,
            formatted: false,
            keystroke: false,
            widgets: Vec::new(),
        };
        for (wid, w) in wobjs {
            if let Some(aa) = w.get(b"AA").ok().and_then(|a| dict(doc, a)) {
                f.calculated |= aa.has(b"C");
                f.validated |= aa.has(b"V");
                f.formatted |= aa.has(b"F");
                f.keystroke |= aa.has(b"K");
            }
            let page = widget_page(doc, &pages, &mut annot_page, wid, w);
            let on = w
                .get(b"AP")
                .ok()
                .and_then(|a| dict(doc, a))
                .and_then(|a| dict(doc, a.get(b"N").ok()?))
                .and_then(|n| n.iter().map(|(k, _)| k).find(|k| *k != b"Off"))
                .map(|k| {
                    charge(&mut text_left, k.len())?;
                    Ok::<_, FormError>(String::from_utf8_lossy(k).into_owned())
                })
                .transpose()?;
            f.widgets.push(Widget {
                page,
                rect: rect(doc, w),
                on,
                rotation: w
                    .get(b"MK")
                    .ok()
                    .and_then(|m| dict(doc, m))
                    .and_then(|m| doc.dereference(m.get(b"R").ok()?).ok())
                    .and_then(|(_, r)| r.as_i64().ok())
                    .map_or(0, |r| r.rem_euclid(360) as i32),
                has_appearance: w
                    .get(b"AP")
                    .ok()
                    .and_then(|a| dict(doc, a))
                    .is_some_and(|a| a.has(b"N")),
            });
        }
        info.has_calculation |= f.calculated;
        info.has_validation |= f.validated;
        info.fields.push(f);
    }
    info.fields = merge_same_names(info.fields);
    Ok(info)
}

/// 同じ完全修飾名の欄は1つの欄で、値も1つ（ISO 32000-1 12.7.3.2。同じ用紙を2枚つないだ物など）。ウィジェットを
/// まとめる。種類や選択肢が違う物（仕様違反で、同じ値を書けない）は、打った値が消えないように読み取り専用にする。
/// どれを「同じ形」とするかは、書く側（`save::fill`）と揃える。
fn merge_same_names(fields: Vec<FieldInfo>) -> Vec<FieldInfo> {
    let unset = |v: &str| matches!(v, "" | "Off");
    let mut first: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<FieldInfo> = Vec::with_capacity(fields.len());
    for mut f in fields {
        let Some(t) = first.get(&f.name).and_then(|&i| out.get_mut(i)) else {
            first.insert(f.name.clone(), out.len());
            out.push(f);
            continue;
        };
        if (t.kind, t.combo) != (f.kind, f.combo)
            || (f.kind == FieldKind::Choice && t.options != f.options)
        {
            f.read_only = true;
            out.push(f);
            continue;
        }
        if unset(&t.value) && !unset(&f.value) {
            t.value = f.value;
        }
        t.read_only |= f.read_only;
        t.required |= f.required;
        t.calculated |= f.calculated;
        t.validated |= f.validated;
        t.formatted |= f.formatted;
        t.keystroke |= f.keystroke;
        t.max_len = t.max_len.into_iter().chain(f.max_len).min();
        t.widgets.append(&mut f.widgets);
    }
    out
}

fn widget_page(
    doc: &Document,
    pages: &HashMap<ObjectId, usize>,
    annot_page: &mut Option<HashMap<ObjectId, usize>>,
    wid: Option<ObjectId>,
    w: &Dictionary,
) -> Option<usize> {
    w.get(b"P")
        .ok()
        .and_then(|p| p.as_reference().ok())
        .and_then(|p| pages.get(&p).copied())
        .or_else(|| {
            let id = wid?;
            if annot_page.is_none() {
                *annot_page = Some(annot_pages(doc, pages));
            }
            annot_page.as_ref()?.get(&id).copied()
        })
}

/// 各ページの /Annots が参照する注釈 → ページ。
fn annot_pages(doc: &Document, pages: &HashMap<ObjectId, usize>) -> HashMap<ObjectId, usize> {
    let mut m = HashMap::new();
    // 共有の /Annots をページの数だけなぞらないよう、上限は全ページで1つ
    let mut left = crate::actions::MAX_ANNOTS;
    for (&pid, &n) in pages {
        let annots = doc
            .get_dictionary(pid)
            .ok()
            .and_then(|p| p.get(b"Annots").ok())
            .and_then(|a| doc.dereference(a).ok())
            .and_then(|(_, a)| a.as_array().ok());
        for r in annots.into_iter().flatten().take(left) {
            left -= 1;
            if let Object::Reference(r) = r {
                m.insert(*r, n);
            }
        }
    }
    m
}

fn rect(doc: &Document, w: &Dictionary) -> Option<[f32; 4]> {
    let a = doc
        .dereference(w.get(b"Rect").ok()?)
        .ok()?
        .1
        .as_array()
        .ok()?;
    let v: Vec<f32> = a
        .iter()
        .take(5)
        .filter_map(|n| doc.dereference(n).ok()?.1.as_float().ok())
        .collect();
    let [x1, y1, x2, y2] = v[..] else { return None };
    if ![x1, y1, x2, y2].iter().all(|n| n.is_finite()) {
        return None;
    }
    Some([x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2)])
}

fn charge(left: &mut usize, bytes: usize) -> Result<(), FormError> {
    *left = left
        .checked_sub(bytes)
        .ok_or(OpenError::TooLarge(Limit::NameLength))?;
    Ok(())
}

fn one_text(
    doc: &Document,
    o: &Object,
    opts: &FormOptions,
    left: &mut usize,
) -> Result<Option<String>, FormError> {
    Ok(match doc.dereference(o).ok().map(|(_, o)| o) {
        Some(Object::String(s, _)) => {
            if s.len() > opts.max_value_bytes {
                return Err(OpenError::TooLarge(Limit::Values));
            }
            charge(left, s.len())?;
            Some(decode_text(s))
        }
        Some(Object::Name(n)) => {
            if n.len() > opts.max_value_bytes {
                return Err(OpenError::TooLarge(Limit::Values));
            }
            charge(left, n.len())?;
            Some(String::from_utf8_lossy(n).into_owned())
        }
        _ => None,
    })
}

fn text_value(
    doc: &Document,
    o: Option<&Object>,
    opts: &FormOptions,
    left: &mut usize,
) -> Result<String, FormError> {
    let Some(o) = o else { return Ok(String::new()) };
    if let Ok((_, Object::Array(a))) = doc.dereference(o) {
        let mut parts = Vec::new();
        let mut total = 0usize;
        for e in a.iter().take(opts.max_options) {
            // 文字列でない要素も、なぞる手間を予算に数える
            charge(left, size_of::<Object>())?;
            if let Some(s) = one_text(doc, e, opts, left)? {
                total += s.len();
                if total > opts.max_value_bytes {
                    return Err(OpenError::TooLarge(Limit::Values));
                }
                parts.push(s);
            }
        }
        return Ok(parts.join("\n"));
    }
    Ok(one_text(doc, o, opts, left)?.unwrap_or_default())
}

fn options(
    doc: &Document,
    o: Option<&Object>,
    opts: &FormOptions,
    left: &mut usize,
) -> Result<Vec<ChoiceOption>, FormError> {
    let Some(a) = o
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_array().ok())
    else {
        return Ok(Vec::new());
    };
    if a.len() > opts.max_options {
        return Err(OpenError::TooLarge(Limit::Values));
    }
    let mut out = Vec::new();
    for e in a {
        charge(left, size_of::<ChoiceOption>())?;
        let e = doc.dereference(e).ok().map(|(_, e)| e);
        let (export, label) = match e {
            Some(Object::Array(p)) => (p.first(), p.get(1)),
            Some(_) => (e, e),
            None => continue,
        };
        let (Some(export), Some(label)) = (export, label) else {
            continue;
        };
        if let (Some(x), Some(l)) = (
            one_text(doc, export, opts, left)?,
            one_text(doc, label, opts, left)?,
        ) {
            out.push(ChoiceOption {
                export: x,
                label: l,
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod acroform {
    use super::*;
    use crate::load::open_lopdf;

    fn pdf(objs: &[(u32, String)]) -> Vec<u8> {
        let mut s = String::from("%PDF-1.7\n");
        for (n, b) in objs {
            s += &format!("{n} 0 obj\n{b}\nendobj\n");
        }
        s += "trailer\n<< /Root 1 0 R /Size 99 >>\n";
        s.into_bytes()
    }

    /// 欄は 10 番から。ページ 3 番（/Annots は `annots`）。
    fn build(acro: &str, annots: &str, fields: &[(u32, &str)]) -> Vec<u8> {
        let mut o = vec![
            (
                1,
                format!("<< /Type /Catalog /Pages 2 0 R /AcroForm << {acro} >> >>"),
            ),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (
                3,
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [{annots}] >>"
                ),
            ),
        ];
        o.extend(fields.iter().map(|(n, b)| (*n, (*b).to_string())));
        pdf(&o)
    }

    fn read(data: &[u8]) -> FormInfo {
        read_form(data, &Limits::default()).expect("read")
    }

    fn one(fields: &[(u32, &str)], roots: &str) -> FormInfo {
        let annots: String = fields.iter().map(|(n, _)| format!("{n} 0 R ")).collect();
        read(&build(&format!("/Fields [{roots}]"), &annots, fields))
    }

    #[test]
    fn acroform_none_is_empty() {
        let i = read(&pdf(&[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] >>".into(),
            ),
        ]));
        assert_eq!(i, FormInfo::default());
    }

    #[test]
    fn acroform_kinds_and_flags() {
        let i = one(
            &[
                (
                    10,
                    "<< /FT /Tx /T (t) /V (hi) /DV (d) /Ff 3 /Rect [20 30 10 5] /P 3 0 R >>",
                ),
                (11, "<< /FT /Btn /T (c) /V /Yes /Rect [0 0 1 1] >>"),
                (12, "<< /FT /Btn /T (r) /Ff 32768 /V /a /Rect [0 0 1 1] >>"),
                (13, "<< /FT /Btn /T (b) /Ff 65536 /Rect [0 0 1 1] >>"),
                (
                    14,
                    "<< /FT /Ch /T (l) /Ff 0 /Opt [(x) [(e) (L)]] /V [(x) (e)] /Rect [0 0 1 1] >>",
                ),
                (15, "<< /FT /Ch /T (p) /Ff 131072 /Rect [0 0 1 1] >>"),
                (16, "<< /FT /Sig /T (s) /Rect [0 0 1 1] >>"),
            ],
            "10 0 R 11 0 R 12 0 R 13 0 R 14 0 R 15 0 R 16 0 R",
        );
        let k: Vec<_> = i.fields.iter().map(|f| f.kind).collect();
        use FieldKind::*;
        assert_eq!(k, [Text, Check, Radio, Button, Choice, Choice]);
        let t = &i.fields[0];
        assert_eq!((t.value.as_str(), t.default_value.as_str()), ("hi", "d"));
        assert!(t.read_only && t.required);
        assert_eq!(t.widgets[0].rect, Some([10.0, 5.0, 20.0, 30.0]));
        assert_eq!(t.widgets[0].page, Some(0));
        assert_eq!(i.fields[1].value, "Yes");
        let l = &i.fields[4];
        assert!(!l.combo && i.fields[5].combo);
        assert_eq!(l.value, "x\ne");
        assert_eq!(
            l.options,
            [
                ChoiceOption {
                    export: "x".into(),
                    label: "x".into()
                },
                ChoiceOption {
                    export: "e".into(),
                    label: "L".into()
                }
            ]
        );
        assert_eq!(i.warnings, 0);
        // 位置は /Annots から（/P が無い欄）
        assert_eq!(i.fields[1].widgets[0].page, Some(0));
        assert_eq!(i.to_model_fields().len(), 6);
    }

    #[test]
    fn acroform_nested_names_and_inheritance() {
        let i = one(
            &[
                (10, "<< /T (a) /FT /Tx /Kids [11 0 R] >>"),
                (11, "<< /T (b) /Parent 10 0 R /Kids [12 0 R 13 0 R] >>"),
                (12, "<< /T (c) /Parent 11 0 R /V (v) /Rect [0 0 1 1] >>"),
                (13, "<< /T (d) /Parent 11 0 R /Rect [0 0 1 1] >>"),
            ],
            "10 0 R",
        );
        let n: Vec<_> = i.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(n, ["a.b.c", "a.b.d"]);
        assert!(i.fields.iter().all(|f| f.kind == FieldKind::Text));
    }

    #[test]
    fn acroform_radio_widgets_share_field() {
        let i = one(
            &[
                (
                    10,
                    "<< /T (r) /FT /Btn /Ff 32768 /V /b /Kids [11 0 R 12 0 R] >>",
                ),
                (11, "<< /Parent 10 0 R /Rect [0 0 1 1] /P 3 0 R >>"),
                (12, "<< /Parent 10 0 R /Rect [2 2 3 3] /P 3 0 R >>"),
            ],
            "10 0 R",
        );
        assert_eq!(i.fields.len(), 1);
        assert_eq!(i.fields[0].widgets.len(), 2);
        assert_eq!(i.fields[0].widgets[1].rect, Some([2.0, 2.0, 3.0, 3.0]));
    }

    #[test]
    fn acroform_japanese_utf16be_value() {
        // "あ" = U+3042
        let i = one(
            &[(
                10,
                "<< /FT /Tx /T <FEFF3042> /V <FEFF30423044> /Rect [0 0 1 1] >>",
            )],
            "10 0 R",
        );
        assert_eq!(i.fields[0].name, "あ");
        assert_eq!(i.fields[0].value, "あい");
    }

    #[test]
    fn acroform_calculation_and_validation_marks() {
        let i = one(
            &[
                (
                    10,
                    "<< /FT /Tx /T (a) /Rect [0 0 1 1] /AA << /C << /S /JavaScript /JS (x) >> >> >>",
                ),
                (
                    11,
                    "<< /FT /Tx /T (b) /Rect [0 0 1 1] /AA << /V << /S /JavaScript /JS (x) >> /K << >> /F << >> >> >>",
                ),
            ],
            "10 0 R 11 0 R",
        );
        assert!(i.fields[0].calculated && !i.fields[0].validated);
        assert!(i.fields[1].validated && i.fields[1].keystroke && i.fields[1].formatted);
        assert!(i.has_calculation && i.has_validation);
        // /CO だけでも計算あり
        let j = read(&build("/Fields [] /CO [10 0 R]", "", &[]));
        assert!(j.has_calculation && !j.has_validation);
    }

    #[test]
    fn acroform_xfa_detection() {
        let d = read(&build("/Fields [] /XFA [(a) 5 0 R]", "", &[]));
        assert!(d.xfa && d.xfa_dynamic);
        let s = read(&build(
            "/Fields [10 0 R] /XFA 5 0 R",
            "",
            &[(10, "<< /FT /Tx /T (a) >>")],
        ));
        assert!(s.xfa && !s.xfa_dynamic);
        assert!(!one(&[(10, "<< /FT /Tx /T (a) >>")], "10 0 R").xfa);
    }

    #[test]
    fn acroform_broken_refs_and_cycles_are_skipped() {
        let i = one(
            &[
                (10, "<< /FT /Tx /T (ok) /Rect [0 0 1 1] >>"),
                (11, "<< /T (loop) /FT /Tx /Kids [11 0 R] >>"),
                (12, "<< /T (nokind) /Rect [0 0 1 1] >>"),
            ],
            "10 0 R 99 0 R 11 0 R 12 0 R 5",
        );
        assert_eq!(i.fields.len(), 1);
        // 99（欠け）・11 の自己参照・12（種類なし）・5（辞書でない）
        assert_eq!(i.warnings, 4);
    }

    fn chain(n: usize) -> Vec<u8> {
        let mut f: Vec<(u32, String)> = Vec::new();
        for k in 0..n {
            let id = 10 + k as u32;
            let kids = if k + 1 < n {
                format!("/Kids [{} 0 R]", id + 1)
            } else {
                "/FT /Tx /Rect [0 0 1 1]".into()
            };
            f.push((id, format!("<< /T (n) {kids} >>")));
        }
        let fr: Vec<(u32, &str)> = f.iter().map(|(n, s)| (*n, s.as_str())).collect();
        build("/Fields [10 0 R]", "", &fr)
    }

    fn doc_of(d: &[u8]) -> Document {
        open_lopdf(d, "", &Limits::default()).expect("open")
    }

    #[test]
    fn acroform_depth_limit_exact_and_over() {
        let d = doc_of(&chain(3));
        let o = |max_depth| FormOptions {
            max_depth,
            ..FormOptions::default()
        };
        assert_eq!(form_info(&d, &o(3)).expect("ok").fields.len(), 1);
        assert_eq!(
            form_info(&d, &o(2)),
            Err(OpenError::TooLarge(Limit::Nesting))
        );
    }

    #[test]
    fn acroform_field_count_limit_exact_and_over() {
        let d = doc_of(&chain(3));
        let o = |max_fields| FormOptions {
            max_fields,
            ..FormOptions::default()
        };
        assert!(form_info(&d, &o(3)).is_ok());
        assert_eq!(
            form_info(&d, &o(2)),
            Err(OpenError::TooLarge(Limit::Annots))
        );
    }

    #[test]
    fn acroform_name_and_value_limits_exact_and_over() {
        let d = doc_of(&build(
            "/Fields [10 0 R]",
            "",
            &[(10, "<< /FT /Tx /T (abcd) /V (wxyz) /Rect [0 0 1 1] >>")],
        ));
        let o = |n, v| FormOptions {
            max_name_bytes: n,
            max_value_bytes: v,
            ..FormOptions::default()
        };
        let read = |n, v| {
            let info = form_info(&d, &o(n, v)).expect("ok");
            (info.fields.len(), info.too_big)
        };
        assert_eq!(read(4, 4), (1, 0));
        assert_eq!(read(3, 4), (0, 1));
        assert_eq!(read(4, 3), (0, 1));
    }

    #[test]
    fn acroform_full_name_limit() {
        let d = doc_of(&build(
            "/Fields [10 0 R]",
            "",
            &[
                (10, "<< /T (ab) /Kids [11 0 R] >>"),
                (11, "<< /T (cd) /FT /Tx /Rect [0 0 1 1] >>"),
            ],
        ));
        let o = |n| FormOptions {
            max_name_bytes: n,
            ..FormOptions::default()
        };
        assert_eq!(form_info(&d, &o(5)).expect("ok").fields.len(), 1);
        assert_eq!(form_info(&d, &o(4)).expect("ok").too_big, 1);
    }

    #[test]
    fn acroform_options_limit_exact_and_over() {
        let d = doc_of(&build(
            "/Fields [10 0 R]",
            "",
            &[(10, "<< /FT /Ch /T (a) /Opt [(1) (2)] /Rect [0 0 1 1] >>")],
        ));
        let o = |max_options| FormOptions {
            max_options,
            ..FormOptions::default()
        };
        assert_eq!(form_info(&d, &o(2)).expect("ok").fields.len(), 1);
        assert_eq!(form_info(&d, &o(1)).expect("ok").too_big, 1);
    }

    #[test]
    fn acroform_garbage_is_err() {
        assert!(read_form(b"not a pdf", &Limits::default()).is_err());
    }

    /// 共有の /Kids は、参照する欄の数だけ数える。
    #[test]
    fn acroform_shared_widgets_count_per_field() {
        let d = doc_of(&build(
            "/Fields [10 0 R 11 0 R]",
            "",
            &[
                (10, "<< /FT /Tx /T (a) /Kids 20 0 R >>"),
                (11, "<< /FT /Tx /T (b) /Kids 20 0 R >>"),
                (20, "[21 0 R 21 0 R 21 0 R]"),
                (21, "<< /Rect [0 0 1 1] >>"),
            ],
        ));
        let o = |max_fields| FormOptions {
            max_fields,
            ..FormOptions::default()
        };
        assert!(form_info(&d, &o(8)).is_ok());
        assert_eq!(
            form_info(&d, &o(7)),
            Err(OpenError::TooLarge(Limit::Annots))
        );
    }

    /// 親から受け継いだ値は、欄の数だけ合計に入る（名前 1+3+3、値 4+4）。
    #[test]
    fn acroform_total_text_limit_exact_and_over() {
        let d = doc_of(&build(
            "/Fields [10 0 R]",
            "",
            &[
                (10, "<< /FT /Tx /T (p) /V (wxyz) /Kids [11 0 R 12 0 R] >>"),
                (11, "<< /T (c) /Rect [0 0 1 1] >>"),
                (12, "<< /T (d) /Rect [0 0 1 1] >>"),
            ],
        ));
        let o = |max_text_bytes| FormOptions {
            max_text_bytes,
            ..FormOptions::default()
        };
        assert!(form_info(&d, &o(15)).is_ok());
        assert_eq!(
            form_info(&d, &o(14)),
            Err(OpenError::TooLarge(Limit::NameLength))
        );
    }
}

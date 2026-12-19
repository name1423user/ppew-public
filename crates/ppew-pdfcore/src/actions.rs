//! リンク注釈・アクションの一覧（PD-M2-7a、AC-026）。**読むだけ**。アクションを実行する仕組み・
//! 通信する仕組みを持たない。JavaScript は「あった」印と /JS の生のバイト数だけ返し、中身は読まない。
//!
//! 見る場所: 各ページの注釈の /A・/AA（リンクの /Dest だけのものは GoTo）、ページの /AA、
//! カタログの /OpenAction・/AA。/Next の連鎖（配列も）をたどる。
//!
//! 限界（shortcut）: 名前の木 /Names /JavaScript は見ない。画面側の確認ダイアログ（7c）が
//! 実行前の確認を受け持つ。

use std::collections::HashSet;

use lopdf::{Dictionary, Document, Object, ObjectId};

use crate::load::{Limit, OpenError};
use crate::outline::decode_text;

pub const MAX_ANNOTS: usize = 100_000;
pub const MAX_ACTION_DEPTH: usize = 32;
pub const MAX_ACTIONS: usize = 100_000;
pub const MAX_TARGET_BYTES: usize = 8 * 1024;
/// たどる要素（配列や /S の無い辞書も数える）の総数と、対象の文字列の合計の既定の上限。
pub const MAX_ACTION_VISITS: usize = 300_000;
pub const MAX_TARGETS_TOTAL_BYTES: usize = 16 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActionOptions {
    /// 調べる注釈の総数。
    pub max_annots: usize,
    /// /Next の連鎖の長さ（根を1とする）。
    pub max_depth: usize,
    /// 返すアクションの総数。
    pub max_actions: usize,
    /// 対象（URL・ファイル名）のバイト数。
    pub max_target_bytes: usize,
    /// 全部の根を通してたどる要素の数。
    pub max_visits: usize,
    /// 返す対象の文字列の合計のバイト数。
    pub max_total_bytes: usize,
}

impl Default for ActionOptions {
    fn default() -> Self {
        Self {
            max_annots: MAX_ANNOTS,
            max_depth: MAX_ACTION_DEPTH,
            max_actions: MAX_ACTIONS,
            max_target_bytes: MAX_TARGET_BYTES,
            max_visits: MAX_ACTION_VISITS,
            max_total_bytes: MAX_TARGETS_TOTAL_BYTES,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionKind {
    /// URL を開く。target は URL。
    Uri,
    /// 同じ文書の中。
    GoTo,
    /// 他の PDF ファイルへ。target はファイル名。
    GoToR,
    /// 埋め込みファイルへ。target はファイル名。
    GoToE,
    /// ファイルやアプリを起動。target はファイル名。
    Launch,
    /// フォームの送信。target は送信先。
    SubmitForm,
    ResetForm,
    ImportData,
    /// 実行はしない。`javascript_len` に /JS のバイト数。
    JavaScript,
    /// 定義済みの操作（NextPage など）。target は名前。
    Named,
    /// 上以外（/S の名前をそのまま）。
    Other(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// 注釈の /A（クリック）。
    Action,
    /// カタログの /OpenAction。
    OpenAction,
    /// /AA（イベントに結びついたもの）。
    Additional,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActionItem {
    /// 注釈・ページのあるページ（0 始まり）。カタログのものは None。
    pub page: Option<usize>,
    /// 注釈の矩形 [x1, y1, x2, y2]。注釈でなければ None。
    pub rect: Option<[f64; 4]>,
    pub trigger: Trigger,
    /// /Next の連鎖の中の位置（根が 0）。
    pub depth: usize,
    pub kind: ActionKind,
    pub target: Option<String>,
    /// JavaScript の /JS の生のバイト数。JavaScript 以外は None。
    pub javascript_len: Option<usize>,
}

/// 文書の全ページの注釈（ページ番号つき）。たどった要素の総数（辞書でないものも数える）が上限を超えたら `TooLarge(Annots)`。
pub(crate) fn annotations(
    doc: &Document,
    max: usize,
) -> Result<Vec<(usize, &Dictionary)>, OpenError> {
    let mut out = Vec::new();
    let mut visited = 0usize;
    for (n, id) in doc.get_pages() {
        let page = n as usize - 1;
        let Some(arr) = doc
            .get_dictionary(id)
            .ok()
            .and_then(|p| p.get(b"Annots").ok())
            .and_then(|a| doc.dereference(a).ok())
            .and_then(|(_, a)| a.as_array().ok())
        else {
            continue;
        };
        for a in arr {
            visited += 1;
            if visited > max {
                return Err(OpenError::TooLarge(Limit::Annots));
            }
            let Some(d) = doc.dereference(a).ok().and_then(|(_, o)| o.as_dict().ok()) else {
                continue;
            };
            out.push((page, d));
        }
    }
    Ok(out)
}

pub(crate) fn rect_of(doc: &Document, d: &Dictionary) -> Option<[f64; 4]> {
    let a = d
        .get(b"Rect")
        .ok()
        .and_then(|r| doc.dereference(r).ok())?
        .1
        .as_array()
        .ok()?;
    let mut r = [0.0; 4];
    if a.len() != 4 {
        return None;
    }
    for (slot, o) in r.iter_mut().zip(a) {
        *slot = doc.dereference(o).ok()?.1.as_float_f64().ok()?;
    }
    Some(r)
}

/// リンク・アクションを見える順に返す。無ければ空。
pub fn actions(doc: &Document, opts: &ActionOptions) -> Result<Vec<ActionItem>, OpenError> {
    let mut out = Walk::default();
    if let Ok(cat) = doc.catalog() {
        if let Ok(o) = cat.get(b"OpenAction") {
            // 配列なら移動先の指定で、アクションではない
            collect(doc, o, None, None, Trigger::OpenAction, opts, &mut out)?;
        }
        additional(doc, cat, None, None, opts, &mut out)?;
    }
    for (n, id) in doc.get_pages() {
        if let Ok(p) = doc.get_dictionary(id) {
            additional(doc, p, Some(n as usize - 1), None, opts, &mut out)?;
        }
    }
    for (page, d) in annotations(doc, opts.max_annots)? {
        let rect = rect_of(doc, d);
        if let Ok(a) = d.get(b"A") {
            collect(doc, a, Some(page), rect, Trigger::Action, opts, &mut out)?;
        } else if d.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Link")
            && d.has(b"Dest")
        {
            push(
                &mut out,
                opts,
                ActionItem {
                    page: Some(page),
                    rect,
                    trigger: Trigger::Action,
                    depth: 0,
                    kind: ActionKind::GoTo,
                    target: None,
                    javascript_len: None,
                },
            )?;
        }
        additional(doc, d, Some(page), rect, opts, &mut out)?;
    }
    Ok(out.items)
}

/// 全部の根で共有する、結果と使った予算。
#[derive(Default)]
struct Walk {
    items: Vec<ActionItem>,
    visited: usize,
    bytes: usize,
}

fn additional(
    doc: &Document,
    d: &Dictionary,
    page: Option<usize>,
    rect: Option<[f64; 4]>,
    opts: &ActionOptions,
    out: &mut Walk,
) -> Result<(), OpenError> {
    let Some(aa) = d
        .get(b"AA")
        .ok()
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_dict().ok())
    else {
        return Ok(());
    };
    for (_, v) in aa.iter() {
        collect(doc, v, page, rect, Trigger::Additional, opts, out)?;
    }
    Ok(())
}

fn push(out: &mut Walk, opts: &ActionOptions, it: ActionItem) -> Result<(), OpenError> {
    if out.items.len() >= opts.max_actions {
        return Err(OpenError::TooLarge(Limit::Actions));
    }
    let other = match &it.kind {
        ActionKind::Other(s) => s.len(),
        _ => 0,
    };
    let len = it.target.as_ref().map_or(0, String::len) + other;
    out.bytes = out.bytes.saturating_add(len);
    if out.bytes > opts.max_total_bytes {
        return Err(OpenError::TooLarge(Limit::NameLength));
    }
    out.items.push(it);
    Ok(())
}

/// 根のアクション（辞書・参照・配列）から /Next をたどって `out` に足す。
fn collect(
    doc: &Document,
    root: &Object,
    page: Option<usize>,
    rect: Option<[f64; 4]>,
    trigger: Trigger,
    opts: &ActionOptions,
    out: &mut Walk,
) -> Result<(), OpenError> {
    let mut seen: HashSet<ObjectId> = HashSet::new();
    let mut stack: Vec<(&Object, usize)> = vec![(root, 0)];
    while let Some((o, depth)) = stack.pop() {
        out.visited += 1;
        if out.visited > opts.max_visits {
            return Err(OpenError::TooLarge(Limit::Actions));
        }
        let Ok((id, o)) = doc.dereference(o) else {
            continue;
        };
        if let Some(id) = id
            && !seen.insert(id)
        {
            return Err(OpenError::Invalid);
        }
        match o {
            Object::Array(a) => {
                // 配列の中身は同じ深さ。見える順に取り出すので逆に積む
                // 積む前に、残りの予算を超えないか確かめる
                let queued = out.visited + stack.len();
                if a.len() > opts.max_actions || a.len() > opts.max_visits.saturating_sub(queued) {
                    return Err(OpenError::TooLarge(Limit::Actions));
                }
                stack.extend(a.iter().rev().map(|x| (x, depth)));
            }
            Object::Dictionary(d) => {
                if depth >= opts.max_depth {
                    return Err(OpenError::TooLarge(Limit::ActionDepth));
                }
                // /S の無い辞書（移動先の辞書など）は読まない
                if d.get(b"S").and_then(Object::as_name).is_err() {
                    continue;
                }
                push(out, opts, item(doc, d, page, rect, trigger, depth, opts)?)?;
                if let Ok(n) = d.get(b"Next") {
                    stack.push((n, depth + 1));
                }
            }
            _ => {}
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn item(
    doc: &Document,
    d: &Dictionary,
    page: Option<usize>,
    rect: Option<[f64; 4]>,
    trigger: Trigger,
    depth: usize,
    opts: &ActionOptions,
) -> Result<ActionItem, OpenError> {
    let s = d.get(b"S").and_then(Object::as_name).unwrap_or_default();
    let (kind, target, javascript_len) = match s {
        b"URI" => (ActionKind::Uri, text(doc, d, b"URI", opts)?, None),
        b"GoTo" => (ActionKind::GoTo, None, None),
        b"GoToR" => (ActionKind::GoToR, file(doc, d, b"F", opts)?, None),
        b"GoToE" => (ActionKind::GoToE, file(doc, d, b"F", opts)?, None),
        b"Launch" => (ActionKind::Launch, file(doc, d, b"F", opts)?, None),
        b"SubmitForm" => (ActionKind::SubmitForm, file(doc, d, b"F", opts)?, None),
        b"ResetForm" => (ActionKind::ResetForm, None, None),
        b"ImportData" => (ActionKind::ImportData, file(doc, d, b"F", opts)?, None),
        b"JavaScript" => {
            let len = d
                .get(b"JS")
                .ok()
                .and_then(|o| doc.dereference(o).ok())
                .map(|(_, o)| match o {
                    Object::String(b, _) => b.len(),
                    Object::Stream(s) => s.content.len(),
                    _ => 0,
                })
                .unwrap_or(0);
            (ActionKind::JavaScript, None, Some(len))
        }
        b"Named" => (
            ActionKind::Named,
            d.get(b"N")
                .and_then(Object::as_name)
                .ok()
                .map(|n| name_text(n, opts))
                .transpose()?,
            None,
        ),
        other => (ActionKind::Other(name_text(other, opts)?), None, None),
    };
    Ok(ActionItem {
        page,
        rect,
        trigger,
        depth,
        kind,
        target,
        javascript_len,
    })
}

fn bounded(b: &[u8], opts: &ActionOptions) -> Result<String, OpenError> {
    if b.len() > opts.max_target_bytes {
        return Err(OpenError::TooLarge(Limit::NameLength));
    }
    Ok(decode_text(b))
}

/// 名前（/N・/S）も、写す前に長さを確かめる。
fn name_text(n: &[u8], opts: &ActionOptions) -> Result<String, OpenError> {
    if n.len() > opts.max_target_bytes {
        return Err(OpenError::TooLarge(Limit::NameLength));
    }
    Ok(String::from_utf8_lossy(n).into_owned())
}

fn text(
    doc: &Document,
    d: &Dictionary,
    key: &[u8],
    opts: &ActionOptions,
) -> Result<Option<String>, OpenError> {
    match d
        .get(key)
        .ok()
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_str().ok())
    {
        Some(b) => bounded(b, opts).map(Some),
        None => Ok(None),
    }
}

/// ファイル指定（文字列、または /UF・/F・/FS /URL を持つ辞書）。
fn file(
    doc: &Document,
    d: &Dictionary,
    key: &[u8],
    opts: &ActionOptions,
) -> Result<Option<String>, OpenError> {
    let Some(o) = d
        .get(key)
        .ok()
        .and_then(|o| doc.dereference(o).ok())
        .map(|(_, o)| o)
    else {
        return Ok(None);
    };
    match o {
        Object::String(b, _) => bounded(b, opts).map(Some),
        Object::Dictionary(fs) => filespec_name(doc, fs, opts),
        _ => Ok(None),
    }
}

/// ファイル指定の辞書の名前（/UF、なければ /F）。
pub(crate) fn filespec_name(
    doc: &Document,
    fs: &Dictionary,
    opts: &ActionOptions,
) -> Result<Option<String>, OpenError> {
    for k in [&b"UF"[..], b"F"] {
        if let Some(n) = text(doc, fs, k, opts)? {
            return Ok(Some(n));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::{Limits, open_lopdf};

    fn pdf(objs: &[(u32, String)]) -> Vec<u8> {
        let mut s = String::from("%PDF-1.7\n");
        for (n, b) in objs {
            s += &format!("{n} 0 obj\n{b}\nendobj\n");
        }
        s += "trailer\n<< /Root 1 0 R /Size 99 >>\n";
        s.into_bytes()
    }

    /// 1: catalog、2: pages、3: ページ（注釈は 10 番から）。
    fn doc(cat: &str, annots: &[&str], extra: &[(u32, String)]) -> Document {
        let refs: String = (0..annots.len())
            .map(|i| format!("{} 0 R ", 10 + i))
            .collect();
        let mut o = vec![
            (1, format!("<< /Type /Catalog /Pages 2 0 R {cat} >>")),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (
                3,
                format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [{refs}] >>"),
            ),
        ];
        for (i, a) in annots.iter().enumerate() {
            o.push((10 + i as u32, (*a).to_string()));
        }
        o.extend_from_slice(extra);
        open_lopdf(&pdf(&o), "", &Limits::default()).expect("open")
    }

    fn link(a: &str) -> String {
        format!("<< /Type /Annot /Subtype /Link /Rect [10 20 30 40] /A {a} >>")
    }

    fn run(d: &Document) -> Vec<ActionItem> {
        actions(d, &ActionOptions::default()).expect("ok")
    }

    #[test]
    fn actions_each_kind() {
        let d = doc(
            "",
            &[
                &link("<< /S /URI /URI (https://example.com/a) >>"),
                &link("<< /S /GoToR /F (other.pdf) /D [0 /Fit] >>"),
                &link("<< /S /Launch /F << /F (run.exe) /UF (run.exe) >> >>"),
                &link("<< /S /SubmitForm /F << /FS /URL /F (https://example.com/post) >> >>"),
                &link("<< /S /GoTo /D [3 0 R /Fit] >>"),
                &link("<< /S /Named /N /NextPage >>"),
                &link("<< /S /Rendition >>"),
            ],
            &[],
        );
        let v = run(&d);
        let got: Vec<_> = v
            .iter()
            .map(|i| (i.kind.clone(), i.target.clone()))
            .collect();
        assert_eq!(
            got,
            vec![
                (ActionKind::Uri, Some("https://example.com/a".into())),
                (ActionKind::GoToR, Some("other.pdf".into())),
                (ActionKind::Launch, Some("run.exe".into())),
                (
                    ActionKind::SubmitForm,
                    Some("https://example.com/post".into())
                ),
                (ActionKind::GoTo, None),
                (ActionKind::Named, Some("NextPage".into())),
                (ActionKind::Other("Rendition".into()), None),
            ]
        );
        assert_eq!(v[0].page, Some(0));
        assert_eq!(v[0].rect, Some([10.0, 20.0, 30.0, 40.0]));
        assert_eq!(v[0].trigger, Trigger::Action);
    }

    #[test]
    fn actions_link_dest_only_is_goto() {
        let d = doc(
            "",
            &["<< /Type /Annot /Subtype /Link /Rect [0 0 1 1] /Dest [3 0 R /Fit] >>"],
            &[],
        );
        let v = run(&d);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].kind, ActionKind::GoTo);
    }

    #[test]
    fn actions_none_is_empty() {
        assert!(run(&doc("", &[], &[])).is_empty());
    }

    #[test]
    fn actions_javascript_reports_length_only() {
        let d = doc(
            "/OpenAction << /S /JavaScript /JS (app.alert\\(1\\)) >>",
            &[&link("<< /S /JavaScript /JS 20 0 R >>")],
            &[(20, "<< /Length 5 >>\nstream\nabcde\nendstream".into())],
        );
        let v = run(&d);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].trigger, Trigger::OpenAction);
        assert_eq!(v[0].page, None);
        assert_eq!(v[0].kind, ActionKind::JavaScript);
        assert_eq!(v[0].javascript_len, Some(12));
        assert_eq!(v[0].target, None);
        assert_eq!(v[1].javascript_len, Some(5));
    }

    #[test]
    fn actions_additional_actions_get_annot_rect() {
        let d = doc(
            "",
            &[
                "<< /Type /Annot /Subtype /Widget /Rect [1 2 3 4] /AA << /U << /S /JavaScript /JS (x) >> >> >>",
            ],
            &[],
        );
        let v = run(&d);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].trigger, Trigger::Additional);
        assert_eq!(v[0].rect, Some([1.0, 2.0, 3.0, 4.0]));
        assert_eq!(v[0].javascript_len, Some(1));
    }

    #[test]
    fn actions_next_chain_in_order() {
        let d = doc(
            "",
            &[&link("20 0 R")],
            &[
                (20, "<< /S /URI /URI (a) /Next 21 0 R >>".into()),
                (
                    21,
                    "<< /S /URI /URI (b) /Next [22 0 R << /S /URI /URI (d) >>] >>".into(),
                ),
                (22, "<< /S /URI /URI (c) >>".into()),
            ],
        );
        let v = run(&d);
        let got: Vec<_> = v
            .iter()
            .map(|i| (i.target.clone().unwrap_or_default(), i.depth))
            .collect();
        assert_eq!(
            got,
            vec![
                ("a".into(), 0),
                ("b".into(), 1),
                ("c".into(), 2),
                ("d".into(), 2)
            ]
        );
    }

    #[test]
    fn actions_cyclic_next_is_invalid() {
        let d = doc(
            "",
            &[&link("20 0 R")],
            &[
                (20, "<< /S /URI /URI (a) /Next 21 0 R >>".into()),
                (21, "<< /S /URI /URI (b) /Next 20 0 R >>".into()),
            ],
        );
        assert_eq!(
            actions(&d, &ActionOptions::default()),
            Err(OpenError::Invalid)
        );
        let d = doc(
            "",
            &[&link("20 0 R")],
            &[(20, "<< /S /URI /URI (a) /Next 20 0 R >>".into())],
        );
        assert_eq!(
            actions(&d, &ActionOptions::default()),
            Err(OpenError::Invalid)
        );
    }

    fn chain(n: u32) -> Document {
        let e: Vec<_> = (0..n)
            .map(|i| {
                let next = if i + 1 < n {
                    format!("/Next {} 0 R", 21 + i)
                } else {
                    String::new()
                };
                (20 + i, format!("<< /S /URI /URI (u) {next} >>"))
            })
            .collect();
        doc("", &[&link("20 0 R")], &e)
    }

    #[test]
    fn actions_depth_limit_exact_and_over() {
        let o = |n| ActionOptions {
            max_depth: n,
            ..Default::default()
        };
        let d = chain(4);
        assert_eq!(actions(&d, &o(4)).expect("ok").len(), 4);
        assert_eq!(
            actions(&d, &o(3)),
            Err(OpenError::TooLarge(Limit::ActionDepth))
        );
    }

    #[test]
    fn actions_count_limit_exact_and_over() {
        let o = |n| ActionOptions {
            max_actions: n,
            ..Default::default()
        };
        let d = chain(4);
        assert_eq!(actions(&d, &o(4)).expect("ok").len(), 4);
        assert_eq!(actions(&d, &o(3)), Err(OpenError::TooLarge(Limit::Actions)));
    }

    #[test]
    fn actions_annot_limit_exact_and_over() {
        let a = link("<< /S /GoTo >>");
        let d = doc("", &[&a, &a, &a], &[]);
        let o = |n| ActionOptions {
            max_annots: n,
            ..Default::default()
        };
        assert_eq!(actions(&d, &o(3)).expect("ok").len(), 3);
        assert_eq!(actions(&d, &o(2)), Err(OpenError::TooLarge(Limit::Annots)));
    }

    #[test]
    fn actions_target_length_limit_exact_and_over() {
        let d = doc("", &[&link("<< /S /URI /URI (abcde) >>")], &[]);
        let o = |n| ActionOptions {
            max_target_bytes: n,
            ..Default::default()
        };
        assert_eq!(actions(&d, &o(5)).expect("ok").len(), 1);
        assert_eq!(
            actions(&d, &o(4)),
            Err(OpenError::TooLarge(Limit::NameLength))
        );
    }

    #[test]
    fn actions_japanese_file_name() {
        let mut h = String::from("<FEFF");
        for u in "資料.pdf".encode_utf16() {
            h.push_str(&format!("{u:04X}"));
        }
        h.push('>');
        let d = doc("", &[&link(&format!("<< /S /GoToR /F {h} >>"))], &[]);
        assert_eq!(run(&d)[0].target.as_deref(), Some("資料.pdf"));
    }

    #[test]
    fn actions_default_limits_are_fixed() {
        assert_eq!(MAX_ANNOTS, 100_000);
        assert_eq!(MAX_ACTION_DEPTH, 32);
        assert_eq!(MAX_ACTIONS, 100_000);
        assert_eq!(MAX_TARGET_BYTES, 8192);
        let o = ActionOptions::default();
        assert_eq!(
            (o.max_annots, o.max_depth, o.max_actions, o.max_target_bytes),
            (100_000, 32, 100_000, 8192)
        );
    }

    #[test]
    fn actions_page_additional_actions_get_zero_based_page() {
        let o = vec![
            (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
            (2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".into()),
            (
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /AA << /O << /S /GoTo >> >> >>"
                    .into(),
            ),
            (
                4,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /AA << /O << /S /Named >> >> >>"
                    .into(),
            ),
        ];
        let d = open_lopdf(&pdf(&o), "", &Limits::default()).expect("open");
        let v = run(&d);
        let got: Vec<_> = v.iter().map(|a| (a.page, a.kind.clone())).collect();
        assert_eq!(
            got,
            vec![(Some(0), ActionKind::GoTo), (Some(1), ActionKind::Named)]
        );
    }

    #[test]
    fn actions_dest_only_needs_link_subtype_and_dest() {
        let d = doc(
            "",
            &[
                "<< /Type /Annot /Subtype /Link /Rect [0 0 1 1] >>",
                "<< /Type /Annot /Subtype /Text /Rect [0 0 1 1] /Dest [3 0 R /Fit] >>",
            ],
            &[],
        );
        assert!(run(&d).is_empty());
    }

    #[test]
    fn actions_array_size_limit_exact_and_over() {
        // 中身がアクションでなくても、配列の長さそのものを数える
        let d = doc("/OpenAction [1 2 3]", &[], &[]);
        let o = |n| ActionOptions {
            max_actions: n,
            ..Default::default()
        };
        assert_eq!(actions(&d, &o(3)).expect("ok").len(), 0);
        assert_eq!(actions(&d, &o(2)), Err(OpenError::TooLarge(Limit::Actions)));
    }

    /// たどる要素の予算は全部の根で共有し、/S の無いものも数える（根ごとに配列1 + 要素2）。
    #[test]
    fn actions_visit_budget_is_shared_between_roots() {
        let a = link("[1 2]");
        let d = doc("", &[&a, &a], &[]);
        let o = |max_visits| ActionOptions {
            max_visits,
            ..Default::default()
        };
        assert!(actions(&d, &o(6)).expect("ok").is_empty());
        assert_eq!(actions(&d, &o(5)), Err(OpenError::TooLarge(Limit::Actions)));
    }

    #[test]
    fn actions_total_and_name_bytes_exact_and_over() {
        let uri = link("<< /S /URI /URI (ab) >>");
        let d = doc("", &[&uri, &uri], &[]);
        let o = |max_total_bytes| ActionOptions {
            max_total_bytes,
            ..Default::default()
        };
        let over = Err(OpenError::TooLarge(Limit::NameLength));
        assert_eq!(actions(&d, &o(4)).expect("ok").len(), 2);
        assert_eq!(actions(&d, &o(3)), over);
        for a in ["<< /S /Named /N /abcd >>", "<< /S /Wxyz >>"] {
            let d = doc("", &[&link(a)], &[]);
            let o = |max_target_bytes| ActionOptions {
                max_target_bytes,
                ..Default::default()
            };
            assert_eq!(actions(&d, &o(4)).expect("ok").len(), 1, "{a}");
            assert_eq!(actions(&d, &o(3)), over, "{a}");
        }
    }
}

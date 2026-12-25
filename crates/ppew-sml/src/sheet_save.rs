//! シートの追加・削除・名前変更・並べ替えの保存（SH-M5-1b、AC-024）。
//!
//! - シートは開いた時の sheetId で元の部品と結ぶ（並びの番号では結ばない）。
//! - workbook.xml: `<sheets>` の並び・名前、definedName の localSheetId と消えた・名前の変わったシートを
//!   指す式、workbookView の activeTab・firstSheet。ほかの要素はそのまま。
//! - 足したシート: worksheet の部品・workbook の関係・内容の種類。
//! - 消したシート: そのシートからしか辿れない部品（関係・drawing・グラフ・コメントなど）と calcChain。
//! - 名前の変わった・消えたシートを指す、ほかのシートの `<f>`・グラフの `c:f`。
//! - docProps/app.xml のシート名の一覧（TitlesOfParts・HeadingPairs）。

use crate::Workbook;
use crate::chart_save::{
    El, REL, XML_DECL, add_override, add_rel, children, drop_rel, elements, free_name, load,
    rels_name, splice,
};
use crate::dup_copy::Copied;
use crate::save::{SaveError, attr, col_index, esc, sheet_paths};
use ppew_core::package::Package;
use ppew_ooxml::PartChanges;
use std::collections::{BTreeSet, VecDeque};

const WORKBOOK: &str = "/xl/workbook.xml";
const WORKBOOK_RELS: &str = "/xl/_rels/workbook.xml.rels";
const APP: &str = "/docProps/app.xml";
const CT_SHEET: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
const NS_MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

/// 今のシート（並びの番号）と部品の対応。
pub(crate) struct SheetMap {
    /// 今のシートの番号 → worksheet の部品名。
    pub(crate) parts: Vec<String>,
    /// 今のシートの番号 → 開いた時の番号（workbook.xml の並び）。足したシートは `None`。
    pub(crate) orig: Vec<Option<usize>>,
    /// 名前の変わった・消えたシートの開いた時の名前（数式を書き直す目印）。
    pub(crate) stale: Vec<String>,
    /// `stale` の（開いた時の名前, 今の名前）。消えたシートの今の名前は空。
    pub(crate) renames: Vec<(String, String)>,
    /// シートの並び・名前・数が開いた時と違う。
    pub(crate) changed: bool,
    /// グラフ・コメントを写した複製（dup_copy.rs）。
    pub(crate) copies: Vec<Copied>,
}

impl SheetMap {
    /// `rename_refs` に渡す形の `renames`。
    pub(crate) fn pairs(&self) -> Vec<(&str, &str)> {
        let r = self.renames.iter();
        r.map(|(o, n)| (o.as_str(), n.as_str())).collect()
    }
}

/// workbook.xml の `<sheet>` 1つ。
struct BookSheet {
    id: u32,
    name: String,
    rid: String,
    part: String,
    worksheet: bool,
}

fn broken(why: &'static str) -> impl Fn(ppew_core::package::OpenError) -> SaveError {
    move |_| SaveError::Broken(why)
}

fn book_sheets(pkg: &Package) -> Result<Vec<BookSheet>, SaveError> {
    let wbx = pkg
        .read_xml_part(WORKBOOK)
        .map_err(broken("workbook を読めない"))?;
    let els = elements(&wbx).ok_or(SaveError::Broken("workbook を読めない"))?;
    let rels = crate::chart::rels(pkg, WORKBOOK);
    els.iter()
        .filter(|e| e.ends_with(&els, &["sheets", "sheet"]))
        .map(|e| {
            let rid = e.attr("id").unwrap_or("").to_string();
            let (_, part, ty) = rels
                .iter()
                .find(|r| r.0 == rid)
                .ok_or(SaveError::Broken("シートの関係が無い"))?;
            Ok(BookSheet {
                id: e
                    .attr("sheetId")
                    .and_then(|v| v.parse().ok())
                    .ok_or(SaveError::Broken("sheetId が不正"))?,
                name: e.attr("name").unwrap_or("").to_string(),
                rid,
                part: part.clone(),
                worksheet: ty.ends_with("/worksheet"),
            })
        })
        .collect()
}

/// シートの対応を決め、シートの操作が当たっていれば workbook.xml・関係・内容の種類・app.xml を
/// `changes` に、消した部品を `removed` に足す。シートの XML の中身（数式）は呼ぶ側が `map` で書く。
pub(crate) fn plan(
    pkg: &Package,
    wb: &Workbook,
    changes: &mut PartChanges,
    removed: &mut Vec<String>,
) -> Result<SheetMap, SaveError> {
    let identity = |parts: Vec<String>| SheetMap {
        orig: (0..parts.len()).map(Some).collect(),
        parts,
        stale: Vec::new(),
        renames: Vec::new(),
        changed: false,
        copies: Vec::new(),
    };
    if !wb.sheets_changed() {
        return Ok(identity(sheet_paths(pkg)?));
    }
    let book = book_sheets(pkg)?;
    let ws = &wb.model.workbook.worksheets;
    let same = book.len() == ws.len()
        && book
            .iter()
            .zip(ws)
            .all(|(b, w)| b.id == w.sheet_id && b.name == w.name);
    if same {
        return Ok(identity(sheet_paths(pkg)?));
    }
    // shortcut: グラフシート・ダイアログシートは IronCalc が読まず並びの番号がずれる。シートの操作の
    // 保存は断る（グラフシートを持つ実物の見本が来たら sheetId での対応をシート以外にも広げる）
    if book.iter().any(|b| !b.worksheet) {
        return Err(SaveError::Unsupported(
            "グラフシートのあるブックのシートの追加・削除・名前変更・並べ替えはまだ保存できません",
        ));
    }
    let orig: Vec<Option<usize>> = ws
        .iter()
        .map(|w| book.iter().position(|b| b.id == w.sheet_id))
        .collect();
    let deleted: Vec<usize> = (0..book.len())
        .filter(|k| !orig.contains(&Some(*k)))
        .collect();
    let mut renames: Vec<(String, String)> = deleted
        .iter()
        .map(|k| (book[*k].name.clone(), String::new()))
        .collect();
    for (w, o) in ws.iter().zip(&orig) {
        if let Some(b) = o.map(|k| &book[k])
            && b.name != w.name
        {
            renames.push((b.name.clone(), w.name.clone()));
        }
    }
    let stale: Vec<String> = renames.iter().map(|r| r.0.clone()).collect();

    // 消したシートからしか辿れない部品（先に決める。新しい部品の名前と重ならないように）
    if !deleted.is_empty() {
        let skip: BTreeSet<String> = deleted.iter().map(|k| book[*k].part.clone()).collect();
        let after = reachable(pkg, &skip);
        for p in reachable(pkg, &BTreeSet::new()).difference(&after) {
            for q in [p.clone(), rels_name(p)] {
                if pkg.contains(&q) && !removed.contains(&q) {
                    removed.push(q);
                }
            }
        }
    }

    // 関係: 足したシートを足し、消したシートと calcChain を外す
    let mut rels = load(pkg, changes, WORKBOOK_RELS)?.ok_or(SaveError::Broken("関係が無い"))?;
    for k in &deleted {
        rels = drop_rel(&rels, &book[*k].rid)?;
    }
    if !deleted.is_empty() {
        // calcChain はシートの番号でセルを指す計算の順の控え。消したシートを指したままだと Excel が
        // 修復するので外す（Excel が作り直す）
        for (id, part, ty) in crate::chart::rels(pkg, WORKBOOK) {
            if ty.ends_with("/calcChain") {
                rels = drop_rel(&rels, &id)?;
                for q in [part.clone(), rels_name(&part)] {
                    if pkg.contains(&q) && !removed.contains(&q) {
                        removed.push(q);
                    }
                }
            }
        }
    }
    let mut parts = Vec::with_capacity(ws.len());
    let mut new_rids = Vec::with_capacity(ws.len());
    let mut copies = Vec::new();
    for o in &orig {
        match o {
            Some(k) => {
                parts.push(book[*k].part.clone());
                new_rids.push(String::new());
            }
            None => {
                let part = free_name(pkg, changes, "/xl/worksheets/sheet");
                let target = part.strip_prefix("/xl/").unwrap_or(&part).to_string();
                let (r, id) = add_rel(&rels, "worksheet", &target)?;
                rels = r;
                let empty = format!(
                    "{XML_DECL}<worksheet xmlns=\"{NS_MAIN}\" xmlns:r=\"{REL}\"><sheetData/></worksheet>"
                );
                // 複製なら元のシートの設定を引き継ぐ（複製の複製は、開いた時の元までたどる）
                let mut from = ws.get(parts.len()).map(|w| w.sheet_id);
                let source = std::iter::from_fn(|| {
                    from = from.and_then(|id| wb.duplicated_from(id));
                    from
                })
                .find_map(|id| book.iter().find(|b| b.id == id));
                let mut xml = source
                    .and_then(|b| pkg.read_xml_part(&b.part).ok())
                    .and_then(|x| sheet_template(&x))
                    .unwrap_or(empty);
                let sheet = parts.len();
                if let Some(w) = ws.get(sheet)
                    && wb.copies_made(w.sheet_id)
                    && let Some(b) = source
                {
                    // グラフの参照は、元のシートを新しいシートに、ほかは今の名前に
                    let mut to: Vec<(String, String)> = renames
                        .iter()
                        .filter(|r| !r.1.is_empty() && r.0 != b.name)
                        .cloned()
                        .collect();
                    to.push((b.name.clone(), w.name.clone()));
                    let new = (part.as_str(), w.sheet_id);
                    let (made, out) =
                        crate::dup_copy::copy_objects(pkg, changes, &b.part, new, xml)?;
                    xml = out;
                    if !made.is_empty() {
                        let from = book.iter().position(|x| x.id == b.id).unwrap_or(0);
                        let c = Copied {
                            sheet,
                            sheet_id: w.sheet_id,
                            from,
                            source: b.part.clone(),
                            parts: made,
                            renames: to,
                        };
                        copies.push(c);
                    }
                }
                changes.insert(part.clone(), xml.into_bytes());
                add_override(pkg, changes, &part, CT_SHEET)?;
                parts.push(part);
                new_rids.push(id);
            }
        }
    }
    changes.insert(WORKBOOK_RELS.to_string(), rels.into_bytes());

    let new_of_old: Vec<Option<usize>> = (0..book.len())
        .map(|k| orig.iter().position(|o| *o == Some(k)))
        .collect();
    let wbx = load(pkg, changes, WORKBOOK)?.ok_or(SaveError::Broken("workbook が無い"))?;
    let wbx = patch_workbook(&wbx, wb, &book, &orig, &new_rids, &new_of_old, &stale)?;
    changes.insert(WORKBOOK.to_string(), wbx.into_bytes());

    if pkg.contains(APP) {
        let app = load(pkg, changes, APP)?.ok_or(SaveError::Broken("app.xml が無い"))?;
        let old: Vec<String> = book.iter().map(|b| b.name.clone()).collect();
        let renames: Vec<(String, Option<String>)> = book
            .iter()
            .enumerate()
            .map(|(k, b)| (b.name.clone(), new_of_old[k].map(|i| ws[i].name.clone())))
            .collect();
        let names: Vec<String> = ws.iter().map(|w| w.name.clone()).collect();
        if let Some(app) = patch_app(&app, &old, &names, &renames) {
            changes.insert(APP.to_string(), app.into_bytes());
        }
    }
    Ok(SheetMap {
        parts,
        orig,
        stale,
        renames,
        changed: true,
        copies,
    })
}

/// 複製したシートの土台: 元のシートの根のタグと、シート単体で完結する設定だけを残した XML。
/// セル・幅・結合・枠の固定は呼ぶ側が書き足す。
fn sheet_template(xml: &[u8]) -> Option<String> {
    let src = std::str::from_utf8(xml).ok()?;
    let els = elements(xml)?;
    let root = els.first()?;
    let p = root.prefix();
    let mut out = format!("{XML_DECL}{}", src.get(open_tag(root))?);
    // 改訂の固有番号は写さない（2枚で重なる）
    if let Some(a) = out.find(" xr:uid=\"") {
        let b = out[a + 9..].find('"')? + a + 10;
        out.replace_range(a..b, "");
    }
    let many_views = els.iter().filter(|e| e.name() == "sheetView").count() > 1;
    for e in children(&els, root) {
        let text = src.get(e.span.clone())?;
        // r:id（プリンターの設定）と codeName（VBA の名前）は写せないので、持つ要素は落とす
        let tied = text.contains("r:id=") || text.contains("codeName=");
        match e.name() {
            "sheetData" => out.push_str(&format!("<{p}sheetData/>")),
            "sheetViews" if !many_views => out.push_str(&text.replace(" tabSelected=\"1\"", "")),
            "sheetPr" | "sheetFormatPr" | "printOptions" | "pageMargins" | "pageSetup"
            | "headerFooter"
                if !tied =>
            {
                out.push_str(text)
            }
            _ => {}
        }
    }
    out.push_str(&format!("</{}>", root.qname));
    Some(out)
}

/// パッケージの根の関係から辿れる部品（`skip` の部品とその先は辿らない。外部の関係は辿らない）。
fn reachable(pkg: &Package, skip: &BTreeSet<String>) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut todo = VecDeque::from([String::from("/")]);
    while let Some(p) = todo.pop_front() {
        for (_, t, _) in crate::chart::rels(pkg, &p) {
            if !skip.contains(&t) && pkg.contains(&t) && seen.insert(t.clone()) {
                todo.push_back(t);
            }
        }
    }
    seen
}

/// 開始タグ（`<a ...>`・`<a .../>`）の属性 `name` を `value` にする（無ければ足す）。
pub(crate) fn set_attr(tag: &str, name: &str, value: &str) -> String {
    let v = esc(value).replace('"', "&quot;");
    for q in ['"', '\''] {
        let key = format!("{name}={q}");
        let mut from = 0;
        while let Some(i) = tag[from..].find(&key).map(|i| from + i) {
            // 前が空白のものだけ（`r:id` の `id=` などに当てない）
            if tag[..i].ends_with(char::is_whitespace) {
                let a = i + key.len();
                if let Some(e) = tag[a..].find(q) {
                    return format!("{}{name}=\"{v}\"{}", &tag[..i], &tag[a + e + 1..]);
                }
            }
            from = i + key.len();
        }
    }
    let at = if tag.ends_with("/>") {
        tag.len() - 2
    } else {
        tag.len().saturating_sub(1)
    };
    format!("{} {name}=\"{v}\"{}", tag[..at].trim_end(), &tag[at..])
}

/// 要素の開始タグの範囲。
pub(crate) fn open_tag(el: &El) -> std::ops::Range<usize> {
    el.span.start..el.inner.start
}

/// 式の文字が `stale` のシートのどれかを指しているか（`名前!`・`'名前'!`、大文字小文字を区別しない）。
// shortcut: 文字列リテラルの中や `XData!` の `Data!` にも当たる。当たっても IronCalc の今の式で
// 書き直すだけで意味は変わらない（書き方が IronCalc の表記に揃う）。
pub(crate) fn mentions(formula: &str, stale: &[String]) -> bool {
    let f = formula.to_lowercase();
    stale.iter().any(|n| {
        let n = n.to_lowercase();
        f.contains(&format!("{n}!")) || f.contains(&format!("'{}'!", n.replace('\'', "''")))
    })
}

/// 参照の文字（`Data!$A$1`・`'My Sheet'!A1:B2`・`(Data!A1,Data!B1)`）の中のシート名 `old` を `new` に
/// する。変えなければ `None`。
pub(crate) fn rename_in_ref(f: &str, old: &str, new: &str) -> Option<String> {
    rename_refs(f, &[(old, new)])
}

/// `rename_in_ref` の複数版（1回の走査で当てるので、名前の入れ替えでも二重に当たらない）。新しい名前が
/// 空なら消えたシートで、参照ごと `#REF!` にする。`"…"` の文字列の中は見ない。
pub(crate) fn rename_refs(f: &str, renames: &[(&str, &str)]) -> Option<String> {
    let mut out = String::with_capacity(f.len());
    let mut changed = false;
    let mut rest = f;
    while !rest.is_empty() {
        if let Some(e) = rest.strip_prefix('"').and_then(|b| b.find('"')) {
            let (lit, tail) = rest.split_at(e + 2);
            out.push_str(lit);
            rest = tail;
            continue;
        }
        // シート名の候補: `'…'`（'' は ' ）か、区切りでない文字の並び。直後が `!` のときだけシート名
        let (name, len) = if let Some(body) = rest.strip_prefix('\'') {
            let mut end = None;
            let mut i = 0;
            let b = body.as_bytes();
            while i < b.len() {
                if b[i] == b'\'' {
                    if b.get(i + 1) == Some(&b'\'') {
                        i += 2;
                        continue;
                    }
                    end = Some(i);
                    break;
                }
                i += 1;
            }
            match end {
                Some(e) => (body[..e].replace("''", "'"), e + 2),
                None => (String::new(), rest.len()),
            }
        } else {
            let n = rest
                .find(|c: char| "(),!:;=+-*/&^<> \"".contains(c))
                .unwrap_or(rest.len());
            (
                rest[..n].to_string(),
                n.max(rest.chars().next().map_or(1, char::len_utf8)),
            )
        };
        let (head, tail) = rest.split_at(len.min(rest.len()));
        let hit = renames.iter().find(|(o, _)| {
            tail.starts_with('!') && !name.is_empty() && name.to_lowercase() == o.to_lowercase()
        });
        if let Some((_, "")) = hit {
            let ref_len = tail[1..]
                .find(|c: char| !(c.is_alphanumeric() || "$:_.".contains(c)))
                .unwrap_or(tail.len() - 1);
            out.push_str("#REF!");
            changed = true;
            rest = &tail[1 + ref_len..];
            continue;
        }
        if let Some((_, new)) = hit {
            out.push_str(&quote_sheet(new));
            changed = true;
        } else {
            out.push_str(head);
        }
        rest = tail;
    }
    changed.then_some(out)
}

/// 式に書くシート名（英数字と `_` だけで、セルの番地に見えなければそのまま。ほかは `'…'`）。
pub(crate) fn quote_sheet(name: &str) -> String {
    let plain = name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
        && !looks_like_cell(name);
    if plain {
        name.to_string()
    } else {
        format!("'{}'", name.replace('\'', "''"))
    }
}

/// `A1`・`XFD1048576`・`R1C1` のように番地と読める名前か。
fn looks_like_cell(name: &str) -> bool {
    let letters = name.chars().take_while(char::is_ascii_alphabetic).count();
    let digits = &name[letters..];
    let a1 = (1..=3).contains(&letters)
        && !digits.is_empty()
        && digits.chars().all(|c| c.is_ascii_digit());
    let u = name.to_uppercase();
    let rc = u.starts_with('R') && u[1..].contains('C');
    a1 || rc
}

#[allow(clippy::too_many_arguments)]
fn patch_workbook(
    xml: &str,
    wb: &Workbook,
    book: &[BookSheet],
    orig: &[Option<usize>],
    new_rids: &[String],
    new_of_old: &[Option<usize>],
    stale: &[String],
) -> Result<String, SaveError> {
    let els = elements(xml.as_bytes()).ok_or(SaveError::Broken("workbook を読めない"))?;
    let ws = &wb.model.workbook.worksheets;
    let mut edits = Vec::new();
    let sheets = els
        .iter()
        .find(|e| e.ends_with(&els, &["workbook", "sheets"]))
        .ok_or(SaveError::Broken("sheets が無い"))?;
    let olds: Vec<&El> = children(&els, sheets)
        .filter(|e| e.name() == "sheet")
        .collect();
    let p = sheets.prefix();
    let mut inner = String::new();
    for (i, w) in ws.iter().enumerate() {
        match orig.get(i).copied().flatten() {
            Some(k) => {
                let el = olds.get(k).ok_or(SaveError::Broken("sheet が無い"))?;
                let tag = xml.get(el.span.clone()).unwrap_or("");
                if book[k].name == w.name {
                    inner.push_str(tag);
                } else {
                    inner.push_str(&set_attr(tag, "name", &w.name));
                }
            }
            None => {
                let rid = new_rids.get(i).map_or("", String::as_str);
                inner.push_str(&format!(
                    "<{p}sheet name=\"{}\" sheetId=\"{}\" xmlns:r=\"{REL}\" r:id=\"{rid}\"/>",
                    esc(&w.name).replace('"', "&quot;"),
                    w.sheet_id
                ));
            }
        }
    }
    edits.push((sheets.inner.clone(), inner));

    let remap = |v: Option<&str>| {
        v.and_then(|v| v.parse::<usize>().ok())
            .map(|k| new_of_old.get(k).copied().flatten())
    };
    for el in els.iter().filter(|e| e.name() == "definedName") {
        let local = el.attr("localSheetId");
        let scope = match remap(local) {
            None if local.is_some() => {
                // 読めない localSheetId はそのまま残す
                continue;
            }
            None => None,
            Some(None) => {
                // 消したシートだけに効く名前は消す（IronCalc のモデルからも消えている）
                edits.push((el.span.clone(), String::new()));
                continue;
            }
            Some(Some(i)) => Some(i),
        };
        let raw = xml.get(el.inner.clone()).unwrap_or("");
        let text = quick_xml::escape::unescape(raw).map_or(raw.to_string(), |t| t.into_owned());
        let mut body = None;
        if mentions(&text, stale) {
            let name = el.attr("name").unwrap_or("");
            let sid = scope.and_then(|i| ws.get(i)).map(|w| w.sheet_id);
            match wb
                .model
                .workbook
                .defined_names
                .iter()
                .find(|d| d.sheet_id == sid && d.name.eq_ignore_ascii_case(name))
            {
                Some(d) => body = Some(esc(d.formula.trim_start_matches('='))),
                None => {
                    edits.push((el.span.clone(), String::new()));
                    continue;
                }
            }
        }
        let tag_range = open_tag(el);
        let tag = xml.get(tag_range.clone()).unwrap_or("");
        let new_tag = match (scope, local) {
            (Some(i), Some(l)) if l != i.to_string() => {
                set_attr(tag, "localSheetId", &i.to_string())
            }
            _ => tag.to_string(),
        };
        if new_tag != tag {
            edits.push((tag_range, new_tag));
        }
        if let Some(b) = body {
            edits.push((el.inner.clone(), b));
        }
    }

    for el in els.iter().filter(|e| e.name() == "workbookView") {
        let range = open_tag(el);
        let mut tag = xml.get(range.clone()).unwrap_or("").to_string();
        for a in ["activeTab", "firstSheet"] {
            if let Some(v) = remap(el.attr(a)) {
                let n = v.unwrap_or(0).to_string();
                if el.attr(a) != Some(n.as_str()) {
                    tag = set_attr(&tag, a, &n);
                }
            }
        }
        if xml.get(range.clone()) != Some(tag.as_str()) {
            edits.push((range, tag));
        }
    }
    Ok(splice(xml, edits))
}

/// app.xml の TitlesOfParts のうちシート名の並び（HeadingPairs の組で開いた時のシート名と一致する
/// もの）を今のシート名にし、ほかの組の `シート名!名前`（印刷範囲など）を名前変更に合わせる（消した
/// シートのものは外す）。形が合わなければ `None`（触らない）。
fn patch_app(
    xml: &str,
    old: &[String],
    names: &[String],
    renames: &[(String, Option<String>)],
) -> Option<String> {
    let els = elements(xml.as_bytes())?;
    let vec_of = |parent: &str| {
        els.iter()
            .find(|e| e.name() == "vector" && e.ancestors(&els).any(|p| p.name() == parent))
    };
    let hp = vec_of("HeadingPairs")?;
    let tp = vec_of("TitlesOfParts")?;
    let text = |e: &El| {
        let raw = xml.get(e.inner.clone()).unwrap_or("");
        quick_xml::escape::unescape(raw).map_or(raw.to_string(), |t| t.into_owned())
    };
    let titles: Vec<String> = children(&els, tp).map(text).collect();
    let variants: Vec<&El> = children(&els, hp).collect();
    // (名前の variant, 数)
    let mut groups: Vec<(&El, usize)> = Vec::new();
    for pair in variants.chunks(2) {
        let [name, count] = pair else { return None };
        let n = children(&els, count)
            .next()
            .map(text)?
            .trim()
            .parse()
            .ok()?;
        groups.push((name, n));
    }
    let mut at = 0;
    let mut sheet_group = None;
    for (g, (_, n)) in groups.iter().enumerate() {
        if titles.get(at..at + n)? == old {
            sheet_group = Some(g);
        }
        at += n;
    }
    let sheet_group = sheet_group?;
    let mut out_titles = Vec::new();
    let mut counts = Vec::new();
    let mut at = 0;
    for (g, (_, n)) in groups.iter().enumerate() {
        let list = titles.get(at..at + n)?;
        at += n;
        if g == sheet_group {
            out_titles.extend(names.iter().cloned());
            counts.push(names.len());
            continue;
        }
        let mut kept = 0;
        for t in list {
            let hit = renames.iter().find_map(|(o, nw)| {
                let rest = t
                    .strip_prefix(&format!("{o}!"))
                    .or_else(|| t.strip_prefix(&format!("'{}'!", o.replace('\'', "''"))))?;
                Some((nw, rest))
            });
            match hit {
                Some((None, _)) => continue,
                Some((Some(nw), rest)) => out_titles.push(format!("{}!{rest}", quote_sheet(nw))),
                None => out_titles.push(t.clone()),
            }
            kept += 1;
        }
        counts.push(kept);
    }
    let tp_p = tp.prefix();
    let titles_xml: String = out_titles
        .iter()
        .map(|t| format!("<{tp_p}lpstr>{}</{tp_p}lpstr>", esc(t)))
        .collect();
    let hp_p = hp.prefix();
    let mut pairs = String::new();
    let mut pair_count = 0;
    for ((name, _), n) in groups.iter().zip(&counts) {
        if *n == 0 {
            continue;
        }
        pairs.push_str(xml.get(name.span.clone())?);
        pairs.push_str(&format!(
            "<{hp_p}variant><{hp_p}i4>{n}</{hp_p}i4></{hp_p}variant>"
        ));
        pair_count += 2;
    }
    let tp_tag = set_attr(
        xml.get(open_tag(tp))?,
        "size",
        &out_titles.len().to_string(),
    );
    let hp_tag = set_attr(xml.get(open_tag(hp))?, "size", &pair_count.to_string());
    Some(splice(
        xml,
        vec![
            (open_tag(hp), hp_tag),
            (hp.inner.clone(), pairs),
            (open_tag(tp), tp_tag),
            (tp.inner.clone(), titles_xml),
        ],
    ))
}

/// シートの XML の `<f>` のうち、名前の変わった・消えたシートを指すものの中身だけを IronCalc の今の式に
/// する（`<f>` の属性・共有の式の従うセル・`<v>` は触らない）。書き換えたら true。
pub(crate) fn rename_formulas(
    xml: &mut String,
    wb: &Workbook,
    sheet: u32,
    stale: &[String],
) -> Result<bool, SaveError> {
    // 書き直せない式を古いシート名のまま黙って残さず断る（開き直すと #REF! になるため）
    const CANT: SaveError = SaveError::Unsupported(
        "名前を変えた・消したシートを指す数式の一部を書き直せません。元に戻すと保存できます",
    );
    if stale.is_empty() {
        return Ok(false);
    }
    let mut changed = false;
    let mut pos = 0;
    while let Some(i) = xml[pos..].find("<f") {
        let start = pos + i;
        pos = start + 2;
        if !xml[pos..].starts_with(['>', ' ', '/', '\t', '\r', '\n']) {
            continue;
        }
        let Some(tag_end) = xml[start..].find('>').map(|j| start + j) else {
            break;
        };
        pos = tag_end;
        if xml[..tag_end].ends_with('/') {
            continue;
        }
        let Some(close) = xml[tag_end..].find("</f>").map(|j| tag_end + j) else {
            break;
        };
        // mutants: equivalent — `+ 1` を `* 1` にしても raw の頭に `>` が付くだけで、`<` の有無もシート名の一致も変わらない（`- 1` は試験で捕まえる）
        let raw = &xml[tag_end + 1..close];
        // コメント・CDATA は位置を誤るので書き直さない
        if raw.contains('<') {
            if mentions(raw, stale) {
                return Err(CANT);
            }
            continue;
        }
        let text = quick_xml::escape::unescape(raw).map_or(raw.to_string(), |t| t.into_owned());
        if !mentions(&text, stale) {
            continue;
        }
        let Some(r) = xml[..start]
            .rfind("<c ")
            .and_then(|c| xml[c..start].find('>').map(|e| &xml[c..=c + e]))
            .and_then(|tag| attr(tag, "r"))
        else {
            return Err(CANT);
        };
        let row = r
            .trim_start_matches(|c: char| c.is_ascii_alphabetic())
            .parse::<i32>()
            .unwrap_or(0);
        let col = col_index(r);
        // 打ち直したセルは後でまるごと書き直すので、古い式は見なくてよい
        if wb.dirty.contains(&(sheet, row, col)) {
            continue;
        }
        // 外部ブックの参照は同じ名前の別のブックのシートかもしれない
        if matches!(
            wb.frozen.get(&(sheet, row, col)),
            Some((_, crate::FrozenKind::External))
        ) {
            continue;
        }
        let Some(f) = wb.formula_text(sheet, row, col, true) else {
            return Err(CANT);
        };
        let body = esc(f.trim_start_matches('='));
        xml.replace_range(tag_end + 1..close, &body);
        pos = tag_end + 1 + body.len();
        changed = true;
    }
    Ok(changed)
}

/// シートの XML のセルの外の式（条件付き書式・入力規則・スパークラインなど）。`<c>` の中の `<f>` は含まない。
fn is_rule_formula(e: &El, els: &[El]) -> bool {
    matches!(e.name(), "formula" | "formula1" | "formula2")
        || (e.name() == "f" && e.up(els).is_some_and(|c| c.name() != "c"))
}

/// シートの XML のセルの外の式に `f` を当て、`Some` なら置き換える。書き換えたら true。
pub(crate) fn map_sheet_rules(
    xml: &mut String,
    mut f: impl FnMut(&str) -> Result<Option<String>, SaveError>,
) -> Result<bool, SaveError> {
    let els = elements(xml.as_bytes()).ok_or(SaveError::Broken("シートの XML を読めない"))?;
    let mut edits = Vec::new();
    for el in &els {
        if is_rule_formula(el, &els) {
            let raw = xml.get(el.inner.clone()).unwrap_or("");
            // `<x14:formula1><xm:f>…` の外側は式の文字ではない（中の `xm:f` を直す）
            if raw.contains('<') {
                continue;
            }
            let t = quick_xml::escape::unescape(raw).map_or(raw.to_string(), |t| t.into_owned());
            if let Some(n) = f(&t)? {
                edits.push((el.inner.clone(), esc(&n)));
            }
        } else if el.name() == "cfvo"
            && el.attr("type") == Some("formula")
            && let Some(v) = el.attr("val")
            && let Some(n) = f(v)?
        {
            let tag = xml.get(open_tag(el)).unwrap_or("");
            edits.push((open_tag(el), set_attr(tag, "val", &n)));
        }
    }
    let changed = !edits.is_empty();
    if changed {
        *xml = splice(xml, edits);
    }
    Ok(changed)
}

/// グラフの部品の `c:f`・テーブルの列の式のシート名を名前変更に合わせる。
pub(crate) fn rename_chart_refs(
    pkg: &Package,
    changes: &mut PartChanges,
    removed: &[String],
    map: &SheetMap,
) -> Result<(), SaveError> {
    if !map.changed {
        return Ok(());
    }
    let all = map.pairs();
    if all.is_empty() && map.copies.is_empty() {
        return Ok(());
    }
    // グラフは消したシートの参照を保存値のまま残す
    let live: Vec<_> = all.iter().filter(|r| !r.1.is_empty()).copied().collect();
    let charts: Vec<String> = pkg
        .part_names()
        .chain(changes.keys().map(String::as_str))
        .filter(|p| p.starts_with("/xl/charts/") || p.starts_with("/xl/tables/"))
        .filter(|p| p.ends_with(".xml"))
        .filter(|p| !removed.iter().any(|r| r == p))
        .map(str::to_string)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    for part in charts {
        let Some(xml) = load(pkg, changes, &part)? else {
            continue;
        };
        let Some(els) = elements(xml.as_bytes()) else {
            continue;
        };
        let mut edits = Vec::new();
        // 写したグラフは、元のシートを指す参照を写しのシートへ
        let copy = map
            .copies
            .iter()
            .find(|c| c.parts.values().any(|p| *p == part));
        let own: Vec<(&str, &str)> = copy.map_or_else(Vec::new, |c| {
            let r = c.renames.iter();
            r.map(|(o, n)| (o.as_str(), n.as_str())).collect()
        });
        let renames = if copy.is_some() {
            &own
        } else if part.starts_with("/xl/tables/") {
            &all
        } else {
            &live
        };
        for el in els.iter().filter(|e| {
            matches!(
                e.name(),
                "f" | "calculatedColumnFormula" | "totalsRowFormula"
            )
        }) {
            let raw = xml.get(el.inner.clone()).unwrap_or("");
            let f = quick_xml::escape::unescape(raw).map_or(raw.to_string(), |t| t.into_owned());
            if let Some(g) = rename_refs(&f, renames) {
                edits.push((el.inner.clone(), esc(&g)));
            }
        }
        if !edits.is_empty() {
            changes.insert(part, splice(&xml, edits).into_bytes());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheet_ops_rename_in_ref_forms() {
        assert_eq!(
            rename_in_ref("Data!$A$1", "data", "New").as_deref(),
            Some("New!$A$1")
        );
        assert_eq!(
            rename_in_ref("'My ''x'''!A1:B2", "My 'x'", "Q R").as_deref(),
            Some("'Q R'!A1:B2")
        );
        assert_eq!(
            rename_in_ref("(Data!A1,Other!B1,Data!C1)", "Data", "New").as_deref(),
            Some("(New!A1,Other!B1,New!C1)")
        );
        assert_eq!(rename_in_ref("XData!A1", "Data", "Z"), None);
        assert_eq!(
            rename_in_ref("Data!A1", "Data", "A1").as_deref(),
            Some("'A1'!A1")
        );
        assert_eq!(
            rename_in_ref("Data!A1", "Data", "売上").as_deref(),
            Some("'売上'!A1")
        );
    }

    #[test]
    fn rename_refs_deleted_sheet_and_literals() {
        let r = [("Data", ""), ("My 'x'", "")];
        let go = |f: &str| rename_refs(f, &r);
        assert_eq!(
            go("SUM(Data!$A$1:$A$5,'My ''x'''!B2)+1").as_deref(),
            Some("SUM(#REF!,#REF!)+1")
        );
        assert_eq!(go("Data!A1").as_deref(), Some("#REF!"));
        // 文字列の中と、別のブックの同じ名前は触らない
        assert_eq!(go(r#"INDIRECT("Data!A1")"#), None);
        assert_eq!(go("[1]Data!A1"), None);
    }

    #[test]
    fn map_sheet_rules_keeps_x14_wrappers() {
        let doc = |name: &str| {
            [
                r#"<worksheet><sheetData><row r="1"><c r="A1"><f>Data!A1</f></c></row></sheetData>"#,
                r#"<conditionalFormatting><cfRule><formula>@!A1&gt;1</formula>"#,
                r#"<cfvo type="formula" val="@!B1"/></cfRule></conditionalFormatting><extLst><ext>"#,
                r#"<x14:dataValidations><x14:dataValidation><x14:formula1><xm:f>@!C1</xm:f></x14:formula1>"#,
                r#"</x14:dataValidation></x14:dataValidations></ext></extLst></worksheet>"#,
            ]
            .concat()
            .replace('@', name)
        };
        let mut x = doc("Data");
        assert!(map_sheet_rules(&mut x, |f| Ok(rename_refs(f, &[("Data", "New")]))).unwrap());
        assert_eq!(x, doc("New"));
    }

    #[test]
    fn sheet_ops_set_attr_only_whole_name() {
        let t = r#"<sheet name="A" sheetId="1" r:id="rId1"/>"#;
        assert_eq!(
            set_attr(t, "name", "x\"&"),
            r#"<sheet name="x&quot;&amp;" sheetId="1" r:id="rId1"/>"#
        );
        assert_eq!(
            set_attr(t, "id", "q"),
            r#"<sheet name="A" sheetId="1" r:id="rId1" id="q"/>"#
        );
        assert_eq!(
            set_attr("<workbookView activeTab='2'>", "activeTab", "0"),
            r#"<workbookView activeTab="0">"#
        );
    }

    #[test]
    fn sheet_ops_rename_formulas_refuses_what_it_cannot_rewrite() {
        let wb = crate::tests::blank();
        let stale = ["Old".to_string()];
        // モデルに式が無い・セルの番地が無い・CDATA の中: 古い名前のまま残さず断る
        for xml in [
            r#"<c r="A1"><f>Old!A1</f></c>"#,
            r#"<f>Old!A1</f>"#,
            r#"<c r="A1"><f><![CDATA[Old!A1]]></f></c>"#,
        ] {
            let mut x = xml.to_string();
            assert!(
                matches!(
                    rename_formulas(&mut x, &wb, 0, &stale),
                    Err(SaveError::Unsupported(_))
                ),
                "{xml}"
            );
        }
        // 指していなければ触らない
        let mut x = r#"<c r="A1"><f>Other!A1</f><f t="shared" si="0"/></c>"#.to_string();
        assert!(!rename_formulas(&mut x, &wb, 0, &stale).unwrap());
        assert_eq!(x, r#"<c r="A1"><f>Other!A1</f><f t="shared" si="0"/></c>"#);
    }

    // ---- SH-M5-1m-f: mutants の missed を値で捕まえる ----

    #[test]
    fn mut_rename_and_quote_edges() {
        // 閉じない ' は名前にしない（末尾まで読んで止まる）
        assert_eq!(rename_in_ref("'Data", "Data", "New"), None);
        assert_eq!(quote_sheet("1abc"), "'1abc'");
        assert_eq!(quote_sheet("_x"), "_x");
        assert_eq!(quote_sheet("Data"), "Data");
        assert_eq!(quote_sheet("a_b.c"), "a_b.c");
    }

    #[test]
    fn mut_patch_workbook_defined_names() {
        let mut wb = crate::tests::blank();
        wb.model
            .workbook
            .defined_names
            .push(ironcalc::base::types::DefinedName {
                name: "Z".to_string(),
                formula: "Sheet1!$C$1".to_string(),
                sheet_id: None,
            });
        let book = [BookSheet {
            id: 1,
            name: "Sheet1".to_string(),
            rid: "rId1".to_string(),
            part: "/xl/worksheets/sheet1.xml".to_string(),
            worksheet: true,
        }];
        let head = r#"<workbook><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets><definedNames>"#;
        // A: 読めない localSheetId は残す。B: 番号が同じなら ' のまま。C: 消えたシートを指し、今のブックに無い名前は消す
        let a = r#"<definedName name="A" localSheetId="x">Old!$A$1</definedName>"#;
        let b = r#"<definedName name="B" localSheetId='0'>Sheet1!$A$1</definedName>"#;
        let c = r#"<definedName name="C">Old!$B$1</definedName>"#;
        let xml = format!("{head}{a}{b}{c}</definedNames></workbook>");
        let out = patch_workbook(
            &xml,
            &wb,
            &book,
            &[Some(0)],
            &[],
            &[Some(0)],
            &["Old".to_string()],
        )
        .unwrap();
        assert_eq!(out, format!("{head}{a}{b}</definedNames></workbook>"));
    }

    #[test]
    fn mut_rename_formulas_positions() {
        // 開始タグの `>` の前が多バイト文字でも中身の範囲を誤らない
        let wb = crate::tests::blank();
        let mut x = r#"<c r="A1"><f xあ>Old!A1</f></c>"#.to_string();
        assert!(matches!(
            rename_formulas(&mut x, &wb, 0, &["Old".to_string()]),
            Err(SaveError::Unsupported(_))
        ));
        // 書き直した式の後から探し続ける（式の末尾が多バイト文字でも）
        let mut wb = crate::tests::blank();
        wb.set_input(0, 1, 1, "=Sheet1!B1+売上").unwrap();
        // 名前を変えただけのセルは打ち直していない（打ち直したセルは patch_cells が書く）
        wb.dirty.clear();
        let mut x = r#"<c r="A1"><f>Old!B1+売上</f></c><c r="A2"><f>B1</f></c>"#.to_string();
        assert!(rename_formulas(&mut x, &wb, 0, &["Old".to_string()]).unwrap());
        assert_eq!(
            x,
            r#"<c r="A1"><f>Sheet1!B1+売上</f></c><c r="A2"><f>B1</f></c>"#
        );
    }

    #[test]
    fn mut_app_titles_with_sheet_group_second() {
        let xml = concat!(
            r#"<Properties xmlns:vt="v"><HeadingPairs><vt:vector size="4" baseType="variant">"#,
            r#"<vt:variant><vt:lpstr>名前付き一覧</vt:lpstr></vt:variant><vt:variant><vt:i4>1</vt:i4></vt:variant>"#,
            r#"<vt:variant><vt:lpstr>ワークシート</vt:lpstr></vt:variant><vt:variant><vt:i4>2</vt:i4></vt:variant>"#,
            r#"</vt:vector></HeadingPairs><TitlesOfParts><vt:vector size="3" baseType="lpstr">"#,
            r#"<vt:lpstr>A!Print_Area</vt:lpstr><vt:lpstr>A</vt:lpstr><vt:lpstr>B</vt:lpstr>"#,
            r#"</vt:vector></TitlesOfParts></Properties>"#
        );
        let out = patch_app(
            xml,
            &["A".to_string(), "B".to_string()],
            &["A".to_string(), "C".to_string()],
            &[
                ("A".into(), Some("A".into())),
                ("B".into(), Some("C".into())),
            ],
        );
        assert_eq!(
            out,
            Some(xml.replace("<vt:lpstr>B</vt:lpstr>", "<vt:lpstr>C</vt:lpstr>"))
        );
    }

    #[test]
    fn sheet_ops_mentions_quoted_and_case() {
        let stale = ["My 'x'".to_string(), "Data".to_string()];
        assert!(mentions("SUM('my ''x'''!A1)", &stale));
        assert!(mentions("data!A1+1", &stale));
        assert!(!mentions("Other!A1", &stale));
    }

    #[test]
    fn sheet_ops_app_titles_follow_sheets() {
        let xml = concat!(
            r#"<Properties xmlns:vt="v"><HeadingPairs><vt:vector size="4" baseType="variant">"#,
            r#"<vt:variant><vt:lpstr>ワークシート</vt:lpstr></vt:variant><vt:variant><vt:i4>2</vt:i4></vt:variant>"#,
            r#"<vt:variant><vt:lpstr>名前付き一覧</vt:lpstr></vt:variant><vt:variant><vt:i4>1</vt:i4></vt:variant>"#,
            r#"</vt:vector></HeadingPairs><TitlesOfParts><vt:vector size="3" baseType="lpstr">"#,
            r#"<vt:lpstr>A</vt:lpstr><vt:lpstr>B</vt:lpstr><vt:lpstr>B!Print_Area</vt:lpstr>"#,
            r#"</vt:vector></TitlesOfParts></Properties>"#
        );
        let old = ["A".to_string(), "B".to_string()];
        let out = patch_app(
            xml,
            &old,
            &["C D".to_string(), "A".to_string()],
            &[
                ("A".into(), Some("A".into())),
                ("B".into(), Some("C D".into())),
            ],
        )
        .unwrap();
        assert_eq!(
            out,
            concat!(
                r#"<Properties xmlns:vt="v"><HeadingPairs><vt:vector size="4" baseType="variant">"#,
                r#"<vt:variant><vt:lpstr>ワークシート</vt:lpstr></vt:variant><vt:variant><vt:i4>2</vt:i4></vt:variant>"#,
                r#"<vt:variant><vt:lpstr>名前付き一覧</vt:lpstr></vt:variant><vt:variant><vt:i4>1</vt:i4></vt:variant>"#,
                r#"</vt:vector></HeadingPairs><TitlesOfParts><vt:vector size="3" baseType="lpstr">"#,
                r#"<vt:lpstr>C D</vt:lpstr><vt:lpstr>A</vt:lpstr><vt:lpstr>'C D'!Print_Area</vt:lpstr>"#,
                r#"</vt:vector></TitlesOfParts></Properties>"#
            )
        );
        // 消したシートの名前は外し、空になった組は HeadingPairs から外す
        let out = patch_app(
            xml,
            &old,
            &["A".to_string()],
            &[("A".into(), Some("A".into())), ("B".into(), None)],
        )
        .unwrap();
        assert!(out.contains(r#"<vt:vector size="2" baseType="variant"><vt:variant><vt:lpstr>ワークシート</vt:lpstr></vt:variant><vt:variant><vt:i4>1</vt:i4></vt:variant></vt:vector>"#), "{out}");
        assert!(
            out.contains(
                r#"<vt:vector size="1" baseType="lpstr"><vt:lpstr>A</vt:lpstr></vt:vector>"#
            ),
            "{out}"
        );
        // 形が合わない（シート名の並びが見つからない）なら触らない
        assert!(patch_app(xml, &["Z".to_string()], &[], &[]).is_none());
    }
}

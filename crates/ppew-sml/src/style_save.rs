//! 書式の保存（SH-M5-1d）。styles.xml の既存の項目（numFmt・font・fill・border・xf）は読み込み時の
//! まま残し、今書くセル・列・行が使う新しい書式だけを各一覧の末尾に足す。
//!
//! IronCalc は読み込みで各一覧の子を順に積み（ironcalc-0.9.1 import/styles.rs）、新しい書式は末尾に
//! 足すだけで既存の項目を書き換えない（ironcalc_base-0.9.1 styles.rs の get_or_create_component_ids・
//! create_new_style）。なので元の要素の数より前の番号は元の XML の番号そのまま。
//!
//! 新しい書式は、そのセル（列・行）の開いた時の書式の XML を写し、変わった所だけ差し替える。IronCalc が
//! 読み落とす中身（10.5pt の文字の大きさ・二重下線・charset・破線の罫線・protection など）を黙って
//! 落とさないため。元の書式が分からないときだけモデルから組み立てる。

use crate::Workbook;
use crate::chart_save::{El, children, elements, load};
use crate::save::{SaveError, esc};
use crate::sheet_save::{open_tag, set_attr};
use crate::struct_save::{apply, remove_attr};
use ironcalc::base::types::{
    Alignment, Border, BorderItem, BorderStyle, CellXfs, Color, Fill, Font, HorizontalAlignment,
    Styles, VerticalAlignment,
};
use ppew_core::package::Package;
use ppew_ooxml::PartChanges;
use std::collections::{BTreeSet, HashMap};

pub(crate) const STYLES: &str = "/xl/styles.xml";

/// 新しい書式を足す一覧（CT_Stylesheet の並び）。
const POOLS: [&str; 5] = ["numFmts", "fonts", "fills", "borders", "cellXfs"];

/// CT_Font の子の並び（Excel の書く順）。
const FONT_ORDER: [&str; 15] = [
    "b",
    "i",
    "strike",
    "condense",
    "extend",
    "outline",
    "shadow",
    "u",
    "vertAlign",
    "sz",
    "color",
    "name",
    "family",
    "charset",
    "scheme",
];

/// CT_Border の子の並び。
const BORDER_ORDER: [&str; 9] = [
    "start",
    "end",
    "left",
    "right",
    "top",
    "bottom",
    "diagonal",
    "vertical",
    "horizontal",
];

/// 書式番号の付け直し。キーは（モデルの書式番号, 開いた時の書式番号）。既定は付け直さない。
#[derive(Debug)]
pub(crate) struct StyleMap {
    /// 元の cellXfs の数。
    n: i32,
    map: HashMap<(i32, Option<i32>), i32>,
}

impl Default for StyleMap {
    fn default() -> Self {
        StyleMap {
            n: i32::MAX,
            map: HashMap::new(),
        }
    }
}

impl StyleMap {
    /// モデルの書式番号 `k` のセル（列・行）に書く `s`（`style`）の値。`origin` は開いた時の書式番号。
    pub(crate) fn out(&self, k: i32, origin: Option<i32>) -> i32 {
        match key(self.n, k, origin) {
            None => k,
            // 集めそこねたものは、元にある番号ならそのまま、無ければ既定の書式（無い番号を書いて壊さない）
            Some(key) => self
                .map
                .get(&key)
                .copied()
                .unwrap_or(if k < self.n { k } else { 0 }),
        }
    }
}

/// IronCalc が足した新しい書式（元に無い番号）のときだけキーを返す。元にある番号は、開いた時と違っても
/// そのまま使う（並べ替え・書式の貼り付けで別のセルから来た xf は、その元の XML ごと動かすのが正しい）。
// shortcut: 書式の操作で IronCalc が同じ見た目の元の xf を選ぶと、そこで読み落とした中身（10.5pt など）は
// 元にした xf のものに戻らない。xf ごとに操作の元を持つようになったら付け直す
fn key(n: i32, k: i32, origin: Option<i32>) -> Option<(i32, Option<i32>)> {
    let o = origin.filter(|o| (0..n).contains(o));
    (k >= n || k < 0).then_some((k, o))
}

fn broken() -> SaveError {
    SaveError::Broken("styles.xml を読めない")
}

/// 今書くセル・列・行の書式番号（モデル, 開いた時）を集め、要るなら styles.xml に足して `changes` に入れる。
/// `fmt_sheets` は列・行の書式が開いた時と違うシート。
pub(crate) fn plan(
    pkg: &Package,
    wb: &Workbook,
    changes: &mut PartChanges,
    fmt_sheets: &[u32],
) -> Result<StyleMap, SaveError> {
    let model = &wb.model.workbook;
    let mut uses: BTreeSet<(i32, Option<i32>)> = BTreeSet::new();
    let mut add = |k: i32, o: Option<i32>| {
        uses.insert((k, o));
    };
    for &(sheet, row, col) in &wb.dirty {
        let k = model
            .worksheet(sheet)
            .ok()
            .and_then(|ws| ws.cell(row, col).map(|c| c.get_style()))
            .unwrap_or(0);
        add(k, wb.open_cell_style((sheet, row, col)));
    }
    // 範囲の書式の長方形の所に書く空のセル（SH-M5-4c2）
    for sheet in wb.wide_sheets() {
        for (k, o) in wb.wide_uses(sheet) {
            add(k, Some(o));
        }
    }
    for &sheet in fmt_sheets {
        let Ok(ws) = model.worksheet(sheet) else {
            continue;
        };
        for c in &ws.cols {
            if let Some(k) = c.style {
                for o in wb.open_col_styles(sheet, c.min, c.max) {
                    add(k, o);
                }
            }
        }
        for r in ws.rows.iter().filter(|r| r.custom_format) {
            add(r.s, wb.open_line_style(sheet, false, r.r));
        }
    }
    let n_model = model.styles.cell_xfs.len() as i32;
    let Some(xml) = load(pkg, changes, STYLES)? else {
        // styles.xml の無いブックは IronCalc が開けないので、ここへは来ない
        return Ok(StyleMap::default());
    };
    let els = elements(xml.as_bytes()).ok_or_else(broken)?;
    let root = els.first().ok_or_else(broken)?;
    let pool = |name: &str| children(&els, root).find(|e| e.name() == name);
    let kids =
        |name: &str| -> Vec<&El> { pool(name).map_or(Vec::new(), |p| children(&els, p).collect()) };
    let n = kids("cellXfs").len() as i32;
    let needed: Vec<(i32, Option<i32>)> = uses
        .into_iter()
        .filter_map(|(k, o)| key(n, k, o))
        .filter(|(k, _)| (0..n_model).contains(k))
        .collect();
    let mut map = StyleMap {
        n,
        map: HashMap::new(),
    };
    if needed.is_empty() {
        return Ok(map);
    }
    let st = &model.styles;
    let src = Src {
        xml: &xml,
        els: &els,
        fonts: kids("fonts"),
        borders: kids("borders"),
        xfs: kids("cellXfs"),
        num_fmts: kids("numFmts"),
    };
    // 元の一覧の数より前の番号は元の XML の番号と同じ、の前提を確かめる
    if !covers(
        [
            st.fonts.len(),
            st.borders.len(),
            st.fills.len(),
            st.cell_xfs.len(),
            st.num_fmts.len(),
        ],
        [
            src.fonts.len(),
            src.borders.len(),
            kids("fills").len(),
            src.xfs.len(),
            src.num_fmts.len(),
        ],
    ) {
        return Err(SaveError::Unsupported(
            "書式の一覧を読み違えているので、書式の変更を保存できません",
        ));
    }
    let mut b = Builder {
        p: root.prefix().to_string(),
        st,
        src: &src,
        n_fonts: src.fonts.len() as i32,
        n_fills: kids("fills").len() as i32,
        n_borders: src.borders.len() as i32,
        n_xfs: n,
        next_fmt: first_free_fmt(
            src.num_fmts
                .iter()
                .filter_map(|e| e.attr("numFmtId")?.trim().parse::<i32>().ok())
                .chain(st.num_fmts.iter().map(|f| f.num_fmt_id)),
        ),
        added: Default::default(),
        index: Default::default(),
        fmt_ids: HashMap::new(),
    };
    for (k, o) in needed {
        let i = b.xf(k, o)?;
        map.map.insert((k, o), i);
    }
    let xml = b.write(&els, root)?;
    changes.insert(STYLES.to_string(), xml.into_bytes());
    Ok(map)
}

/// IronCalc が読んだ一覧の数（`model`）が、どれも元の XML の要素の数（`xml`）以上か。
fn covers(model: [usize; 5], xml: [usize; 5]) -> bool {
    model.iter().zip(xml).all(|(m, x)| *m >= x)
}

/// 足す数値の書式の最初の番号（使っている番号の次で、164 以上）。
fn first_free_fmt(ids: impl Iterator<Item = i32>) -> i32 {
    ids.max().map_or(164, |m| (m + 1).max(164))
}

/// 元の styles.xml の要素。
struct Src<'a> {
    xml: &'a str,
    els: &'a [El],
    fonts: Vec<&'a El>,
    borders: Vec<&'a El>,
    xfs: Vec<&'a El>,
    num_fmts: Vec<&'a El>,
}

impl Src<'_> {
    fn text(&self, el: &El) -> &str {
        self.xml.get(el.span.clone()).unwrap_or("")
    }

    fn tag(&self, el: &El) -> &str {
        self.xml.get(open_tag(el)).unwrap_or("")
    }
}

struct Builder<'a> {
    /// 名前空間の接頭辞（`x:` など。無ければ空）。
    p: String,
    st: &'a Styles,
    src: &'a Src<'a>,
    n_fonts: i32,
    n_fills: i32,
    n_borders: i32,
    n_xfs: i32,
    /// 次に使う数値の書式の番号（164 以上で元に無いもの）。
    next_fmt: i32,
    /// 一覧ごとに足す要素の XML（POOLS の順）。
    added: [Vec<String>; 5],
    /// 足した要素の XML → 番号（同じものを2つ足さない）。一覧ごと。
    index: [HashMap<String, i32>; 5],
    /// IronCalc が足した数値の書式の番号 → 書く番号。
    fmt_ids: HashMap<i32, i32>,
}

impl Builder<'_> {
    /// 一覧 `pool` に `xml` を足し（同じものがあればそれ）、番号を返す。
    fn push(&mut self, pool: usize, base: i32, xml: String) -> i32 {
        if let Some(&i) = self.index[pool].get(&xml) {
            return i;
        }
        let i = base + self.added[pool].len() as i32;
        self.index[pool].insert(xml.clone(), i);
        self.added[pool].push(xml);
        i
    }

    fn xf(&mut self, k: i32, origin: Option<i32>) -> Result<i32, SaveError> {
        let x = usize::try_from(k)
            .ok()
            .and_then(|k| self.st.cell_xfs.get(k))
            .ok_or_else(broken)?;
        let o = origin.and_then(|o| {
            let i = usize::try_from(o).ok()?;
            Some((self.st.cell_xfs.get(i)?, *self.src.xfs.get(i)?))
        });
        let num = self.num_fmt(x.num_fmt_id);
        let fill = if x.fill_id < self.n_fills {
            x.fill_id
        } else {
            let f = self.st.fills.get(x.fill_id as usize).ok_or_else(broken)?;
            let xml = fill_xml(&self.p, f);
            self.push(2, self.n_fills, xml)
        };
        let font = self.font(x, o.map(|o| o.0))?;
        let border = self.border(x, o.map(|o| o.0))?;
        let p = self.p.clone();
        let xml = match o {
            Some((ox, el)) => {
                let t = self.src.tag(el);
                let mut tag = format!(
                    "{}>",
                    t.trim_end_matches('>').trim_end_matches('/').trim_end()
                );
                let parts = [
                    ("numFmtId", num, ox.num_fmt_id, "applyNumberFormat"),
                    ("fontId", font, ox.font_id, "applyFont"),
                    ("fillId", fill, ox.fill_id, "applyFill"),
                    ("borderId", border, ox.border_id, "applyBorder"),
                ];
                for (name, v, was, apply_name) in parts {
                    tag = set_attr(&tag, name, &v.to_string());
                    if v != was {
                        tag = set_attr(&tag, apply_name, "1");
                    }
                }
                tag = match x.quote_prefix {
                    true => set_attr(&tag, "quotePrefix", "1"),
                    false => remove_attr(&tag, "quotePrefix"),
                };
                let mut inner = String::new();
                let kids: Vec<&El> = children(self.src.els, el).collect();
                let old_al = kids.iter().find(|e| e.name() == "alignment");
                let same_al = x.alignment == ox.alignment;
                if !same_al {
                    tag = set_attr(&tag, "applyAlignment", "1");
                }
                let al = match (same_al, old_al) {
                    (true, Some(a)) => self.src.text(a).to_string(),
                    (true, None) => String::new(),
                    (false, a) => {
                        alignment_xml(&p, a.map(|a| self.src.tag(a)), x.alignment.as_ref())
                    }
                };
                inner.push_str(&al);
                for c in kids.iter().filter(|e| e.name() != "alignment") {
                    inner.push_str(self.src.text(c));
                }
                close(&tag, &format!("{p}xf"), &inner)
            }
            None => {
                let mut tag = format!(
                    "<{p}xf numFmtId=\"{num}\" fontId=\"{font}\" fillId=\"{fill}\" borderId=\"{border}\" xfId=\"{}\" applyNumberFormat=\"1\" applyFont=\"1\" applyFill=\"1\" applyBorder=\"1\"",
                    x.xf_id
                );
                if x.alignment.is_some() {
                    tag.push_str(" applyAlignment=\"1\"");
                }
                if x.quote_prefix {
                    tag.push_str(" quotePrefix=\"1\"");
                }
                tag.push('>');
                let al = alignment_xml(&p, None, x.alignment.as_ref());
                close(&tag, &format!("{p}xf"), &al)
            }
        };
        Ok(self.push(4, self.n_xfs, xml))
    }

    /// 数値の書式の番号。IronCalc が足した書式（元の numFmts に無い番号）は、164 以上の空いた番号で足す
    /// （IronCalc の新しい番号は組み込みの番号と重なりうる。number_format.rs の get_new_num_fmt_index）。
    fn num_fmt(&mut self, id: i32) -> i32 {
        if let Some(&i) = self.fmt_ids.get(&id) {
            return i;
        }
        let new = self.st.num_fmts.iter().skip(self.src.num_fmts.len());
        let Some(f) = new.into_iter().find(|f| f.num_fmt_id == id) else {
            return id;
        };
        let (p, i) = (&self.p, self.next_fmt);
        let code = esc(&f.format_code).replace('"', "&quot;");
        self.added[0].push(format!(
            "<{p}numFmt numFmtId=\"{i}\" formatCode=\"{code}\"/>"
        ));
        self.fmt_ids.insert(id, i);
        self.next_fmt += 1;
        i
    }

    fn font(&mut self, x: &CellXfs, o: Option<&CellXfs>) -> Result<i32, SaveError> {
        let base = o.filter(|o| (0..self.n_fonts).contains(&o.font_id));
        if base.is_some_and(|o| o.font_id == x.font_id) {
            return Ok(x.font_id);
        }
        if base.is_none() && x.font_id < self.n_fonts {
            return Ok(x.font_id);
        }
        let f = self.st.fonts.get(x.font_id as usize).ok_or_else(broken)?;
        let orig = base.and_then(|o| {
            let i = o.font_id as usize;
            Some((self.st.fonts.get(i)?, *self.src.fonts.get(i)?))
        });
        let xml = font_xml(&self.p, f, orig.map(|(m, el)| (m, el, self.src)));
        Ok(self.push(1, self.n_fonts, xml))
    }

    fn border(&mut self, x: &CellXfs, o: Option<&CellXfs>) -> Result<i32, SaveError> {
        let base = o.filter(|o| (0..self.n_borders).contains(&o.border_id));
        if base.is_some_and(|o| o.border_id == x.border_id) {
            return Ok(x.border_id);
        }
        if base.is_none() && x.border_id < self.n_borders {
            return Ok(x.border_id);
        }
        let b = self
            .st
            .borders
            .get(x.border_id as usize)
            .ok_or_else(broken)?;
        let orig = base.and_then(|o| {
            let i = o.border_id as usize;
            Some((self.st.borders.get(i)?, *self.src.borders.get(i)?))
        });
        let xml = border_xml(&self.p, b, orig.map(|(m, el)| (m, el, self.src)));
        Ok(self.push(3, self.n_borders, xml))
    }

    /// 足した要素を元の styles.xml に入れる（count があれば合わせる）。
    fn write(&self, els: &[El], root: &El) -> Result<String, SaveError> {
        let xml = self.src.xml;
        let mut edits = Vec::new();
        // 無い numFmts は styleSheet の最初の子として最後に入れる（次の一覧の開始タグの書き換えと同じ位置なので）
        let mut head = None;
        for (i, name) in POOLS.iter().enumerate() {
            let add: String = self.added[i].concat();
            if add.is_empty() {
                continue;
            }
            let Some(el) = children(els, root).find(|e| e.name() == *name) else {
                if *name != "numFmts" {
                    return Err(broken());
                }
                let p = &self.p;
                let n = self.added[i].len();
                head = Some(format!("<{p}numFmts count=\"{n}\">{add}</{p}numFmts>"));
                continue;
            };
            let total = children(els, el).count() + self.added[i].len();
            let mut tag = self.src.tag(el).to_string();
            if el.attr("count").is_some() {
                tag = set_attr(&tag, "count", &total.to_string());
            }
            // 中身の無い `<fonts count="0"></fonts>` は開始タグを差し替えて後ろに足す（`/>` で終わらない）
            if el.inner.is_empty() && tag.ends_with("/>") {
                let open = format!("{}>", tag.trim_end_matches("/>").trim_end());
                edits.push((el.span.clone(), close(&open, &el.qname, &add)));
            } else {
                edits.push((open_tag(el), tag));
                edits.push((el.inner.end..el.inner.end, add));
            }
        }
        let mut out = apply(xml, edits);
        if let Some(h) = head {
            // 書き換えはどれも styleSheet の開始タグより後なので、位置は元のまま
            out.insert_str(root.inner.start, &h);
        }
        Ok(out)
    }
}

/// 開始タグ `open`（`>` で終わる）と中身から要素を作る。中身が空なら空要素にする。
fn close(open: &str, qname: &str, inner: &str) -> String {
    if inner.is_empty() {
        format!(
            "{}/>",
            open.trim_end_matches('>').trim_end_matches('/').trim_end()
        )
    } else {
        format!("{open}{inner}</{qname}>")
    }
}

pub(crate) fn color_xml(p: &str, tag: &str, c: &Color) -> String {
    match c {
        Color::Rgb(s) => format!(
            "<{p}{tag} rgb=\"FF{}\"/>",
            s.trim_start_matches('#').to_ascii_uppercase()
        ),
        Color::Theme(i, t) if *t == 0.0 => format!("<{p}{tag} theme=\"{i}\"/>"),
        Color::Theme(i, t) => format!("<{p}{tag} theme=\"{i}\" tint=\"{t}\"/>"),
        Color::None => String::new(),
    }
}

/// 子を決まった並びに置き直す（並びに無い名前は最後、元の順のまま）。
fn ordered(order: &[&str], mut parts: Vec<(&str, String)>) -> String {
    let rank = |n: &str| order.iter().position(|o| *o == n).unwrap_or(order.len());
    parts.sort_by_key(|(n, _)| rank(n));
    parts.into_iter().map(|(_, s)| s).collect()
}

/// フォントの XML。`orig` は開いた時のフォント（IronCalc で読んだもの, 元の要素）。変わっていない項目は
/// 元の子をそのまま写す（10.5 の `sz`・`u val="double"`・charset など）。
fn font_xml(p: &str, f: &Font, orig: Option<(&Font, &El, &Src)>) -> String {
    let gen_b = |on: bool, n: &str| {
        if on {
            format!("<{p}{n}/>")
        } else {
            String::new()
        }
    };
    let ours = [
        ("b", gen_b(f.b, "b")),
        ("i", gen_b(f.i, "i")),
        ("strike", gen_b(f.strike, "strike")),
        ("u", gen_b(f.u, "u")),
        ("sz", format!("<{p}sz val=\"{}\"/>", f.sz)),
        ("color", color_xml(p, "color", &f.color)),
        (
            "name",
            format!("<{p}name val=\"{}\"/>", esc(&f.name).replace('"', "&quot;")),
        ),
    ];
    let mut parts: Vec<(&str, String)> = Vec::new();
    match orig {
        Some((m, el, src)) => {
            let changed = |n: &str| match n {
                "b" => f.b != m.b,
                "i" => f.i != m.i,
                "strike" => f.strike != m.strike,
                "u" => f.u != m.u,
                "sz" => f.sz != m.sz,
                "color" => f.color != m.color,
                "name" => f.name != m.name,
                // テーマのフォント（scheme）は名前より優先されるので、名前を変えたら外す
                "scheme" => f.name != m.name,
                _ => false,
            };
            for c in children(src.els, el) {
                let n = FONT_ORDER
                    .iter()
                    .find(|o| **o == c.name())
                    .copied()
                    .unwrap_or("");
                if !changed(c.name()) {
                    parts.push((n, src.text(c).to_string()));
                }
            }
            for (n, s) in ours {
                if changed(n) && !s.is_empty() {
                    parts.push((n, s));
                }
            }
        }
        None => {
            parts.extend(ours.into_iter().filter(|(_, s)| !s.is_empty()));
            parts.push(("family", format!("<{p}family val=\"{}\"/>", f.family)));
        }
    }
    format!("<{p}font>{}</{p}font>", ordered(&FONT_ORDER, parts))
}

fn fill_xml(p: &str, f: &Fill) -> String {
    match f.color {
        Color::None => format!("<{p}fill><{p}patternFill patternType=\"none\"/></{p}fill>"),
        ref c => format!(
            "<{p}fill><{p}patternFill patternType=\"solid\">{}<{p}bgColor indexed=\"64\"/></{p}patternFill></{p}fill>",
            color_xml(p, "fgColor", c)
        ),
    }
}

/// ST_BorderStyle の値（IronCalc の Display は `slantdashdot` など小文字で、仕様の値と違う）。
fn border_style(s: &BorderStyle) -> &'static str {
    match s {
        BorderStyle::Thin => "thin",
        BorderStyle::Medium => "medium",
        BorderStyle::Thick => "thick",
        BorderStyle::Double => "double",
        BorderStyle::Dotted => "dotted",
        BorderStyle::SlantDashDot => "slantDashDot",
        BorderStyle::MediumDashed => "mediumDashed",
        BorderStyle::MediumDashDotDot => "mediumDashDotDot",
        BorderStyle::MediumDashDot => "mediumDashDot",
    }
}

fn side_xml(p: &str, n: &str, s: Option<&BorderItem>) -> String {
    match s {
        Some(b) => format!(
            "<{p}{n} style=\"{}\">{}</{p}{n}>",
            border_style(&b.style),
            color_xml(p, "color", &b.color)
        ),
        None => format!("<{p}{n}/>"),
    }
}

/// 罫線の XML。変わっていない辺は元の子をそのまま写す（IronCalc が thin に読む破線などを残す）。
fn border_xml(p: &str, b: &Border, orig: Option<(&Border, &El, &Src)>) -> String {
    let sides = |x: &Border| -> [(&'static str, Option<BorderItem>); 5] {
        [
            ("left", x.left.clone()),
            ("right", x.right.clone()),
            ("top", x.top.clone()),
            ("bottom", x.bottom.clone()),
            ("diagonal", x.diagonal.clone()),
        ]
    };
    match orig {
        Some((m, el, src)) => {
            let old = sides(m);
            let changed: Vec<&str> = sides(b)
                .iter()
                .zip(old.iter())
                .filter(|(a, o)| a.1 != o.1)
                .map(|(a, _)| a.0)
                .collect();
            // start・end は left・right の別名（IronCalc は読まない）。変えた辺は名前を left・right に揃える
            let gone = |n: &str| {
                changed.contains(&n)
                    || (n == "start" && changed.contains(&"left"))
                    || (n == "end" && changed.contains(&"right"))
            };
            let mut parts: Vec<(&str, String)> = Vec::new();
            for c in children(src.els, el) {
                if !gone(c.name()) {
                    let n = BORDER_ORDER
                        .iter()
                        .find(|o| **o == c.name())
                        .copied()
                        .unwrap_or("");
                    parts.push((n, src.text(c).to_string()));
                }
            }
            for (n, s) in sides(b) {
                if changed.contains(&n) {
                    parts.push((n, side_xml(p, n, s.as_ref())));
                }
            }
            let tag = format!(
                "{}>",
                src.tag(el).trim_end_matches('>').trim_end_matches('/')
            );
            close(&tag, &el.qname, &ordered(&BORDER_ORDER, parts))
        }
        None => {
            let inner: String = sides(b)
                .iter()
                .map(|(n, s)| side_xml(p, n, s.as_ref()))
                .collect();
            format!("<{p}border>{inner}</{p}border>")
        }
    }
}

/// 配置の XML。`orig` は元の `<alignment>` の開始タグ（indent・textRotation などを残す）。
fn alignment_xml(p: &str, orig: Option<&str>, a: Option<&Alignment>) -> String {
    let d = Alignment::default();
    let a = a.unwrap_or(&d);
    let mut tag = orig.map_or(format!("<{p}alignment/>"), |t| {
        format!(
            "{}/>",
            t.trim_end_matches('>').trim_end_matches('/').trim_end()
        )
    });
    tag = match a.horizontal {
        HorizontalAlignment::General => remove_attr(&tag, "horizontal"),
        ref h => set_attr(&tag, "horizontal", &h.to_string()),
    };
    tag = match a.vertical {
        VerticalAlignment::Bottom => remove_attr(&tag, "vertical"),
        ref v => set_attr(&tag, "vertical", &v.to_string()),
    };
    tag = match a.wrap_text {
        true => set_attr(&tag, "wrapText", "1"),
        false => remove_attr(&tag, "wrapText"),
    };
    // 属性が1つも無い <alignment/> は書かない
    if !tag.contains('=') {
        return String::new();
    }
    tag
}

#[cfg(test)]
mod tests {
    use super::*;
    use ironcalc::base::types::NumFmt;

    #[test]
    fn style_save_key_keeps_original_xf_when_unchanged() {
        assert_eq!(key(5, 3, Some(3)), None);
        assert_eq!(key(5, 3, None), None);
        assert_eq!(key(5, 4, Some(9)), None);
        assert_eq!(key(5, 5, None), Some((5, None)));
        assert_eq!(key(5, 2, Some(3)), None);
        assert_eq!(key(5, 6, Some(3)), Some((6, Some(3))));
        assert_eq!(key(5, -1, None), Some((-1, None)));
        assert_eq!(key(5, 5, Some(5)), Some((5, None)));
    }

    #[test]
    fn style_save_border_names_follow_the_spec() {
        assert_eq!(border_style(&BorderStyle::SlantDashDot), "slantDashDot");
        assert_eq!(
            border_style(&BorderStyle::MediumDashDotDot),
            "mediumDashDotDot"
        );
    }

    #[test]
    fn style_save_alignment_keeps_other_attributes() {
        let a = Alignment {
            horizontal: HorizontalAlignment::Center,
            vertical: VerticalAlignment::Bottom,
            wrap_text: false,
        };
        assert_eq!(
            alignment_xml(
                "",
                Some(r#"<alignment indent="2" wrapText="1" vertical="top">"#),
                Some(&a)
            ),
            r#"<alignment indent="2" horizontal="center"/>"#
        );
        assert_eq!(alignment_xml("", None, None), "");
        assert_eq!(
            alignment_xml("x:", Some(r#"<x:alignment wrapText="1"/>"#), None),
            ""
        );
    }

    fn src_of<'a>(xml: &'a str, els: &'a [El]) -> Src<'a> {
        let kids = |n: &str| -> Vec<&'a El> {
            els.iter()
                .find(|e| e.name() == n)
                .map_or(Vec::new(), |p| children(els, p).collect())
        };
        Src {
            xml,
            els,
            fonts: kids("fonts"),
            borders: kids("borders"),
            xfs: kids("cellXfs"),
            num_fmts: kids("numFmts"),
        }
    }

    fn builder<'a>(st: &'a Styles, src: &'a Src<'a>) -> Builder<'a> {
        Builder {
            p: String::new(),
            st,
            src,
            n_fonts: src.fonts.len() as i32,
            n_fills: 2,
            n_borders: src.borders.len() as i32,
            n_xfs: src.xfs.len() as i32,
            next_fmt: 200,
            added: Default::default(),
            index: Default::default(),
            fmt_ids: HashMap::new(),
        }
    }

    fn thin() -> BorderItem {
        BorderItem {
            style: BorderStyle::Thin,
            color: Color::None,
        }
    }

    fn medium() -> BorderItem {
        BorderItem {
            style: BorderStyle::Medium,
            color: Color::None,
        }
    }

    #[test]
    fn style_save_out_falls_back_to_default_for_unknown_new_xf() {
        let m = StyleMap {
            n: 5,
            map: HashMap::from([((6, None), 9)]),
        };
        assert_eq!(m.out(3, None), 3);
        assert_eq!(m.out(6, None), 9);
        // 集めそこねた新しい番号（ちょうど n と n を超えるもの）は既定の 0
        assert_eq!(m.out(5, None), 0);
        assert_eq!(m.out(7, Some(2)), 0);
    }

    #[test]
    fn style_save_covers_and_first_free_fmt() {
        assert!(covers([3, 2, 2, 5, 0], [3, 2, 2, 5, 0]));
        // どれか1つでも IronCalc の数が少なければ断る
        for model in [
            [2, 2, 2, 5, 1],
            [3, 1, 2, 5, 1],
            [3, 2, 1, 5, 1],
            [3, 2, 2, 4, 1],
            [3, 2, 2, 5, 0],
        ] {
            assert!(!covers(model, [3, 2, 2, 5, 1]), "{model:?}");
        }
        assert_eq!(first_free_fmt([170, 10].into_iter()), 171);
        assert_eq!(first_free_fmt([10].into_iter()), 164);
        assert_eq!(first_free_fmt(std::iter::empty()), 164);
    }

    #[test]
    fn style_save_color_xml_writes_tint_only_when_not_zero() {
        assert_eq!(
            color_xml("", "color", &Color::Theme(3, 0.0)),
            r#"<color theme="3"/>"#
        );
        assert_eq!(
            color_xml("", "color", &Color::Theme(3, 0.5)),
            r#"<color theme="3" tint="0.5"/>"#
        );
    }

    #[test]
    fn style_save_font_xml_replaces_only_changed_children() {
        let xml = r#"<font><strike/><u val="double"/><sz val="10.5"/><color theme="1"/><name val="A"/><family val="2"/><scheme val="minor"/></font>"#;
        let els = elements(xml.as_bytes()).unwrap();
        let src = src_of(xml, &els);
        let m = Font {
            strike: true,
            u: true,
            sz: 10,
            color: Color::Theme(1, 0.0),
            name: "A".into(),
            ..Font::default()
        };
        // 何も変えなければ元の子のまま（10.5・二重下線・scheme も残る）
        assert_eq!(font_xml("", &m, Some((&m, &els[0], &src))), xml);
        let f = Font {
            sz: 12,
            color: Color::Rgb("#FF0000".into()),
            name: "B".into(),
            ..Font::default()
        };
        // 取り消し線・下線を外し、大きさ・色・名前を差し替え、名前を変えたので scheme も外す
        assert_eq!(
            font_xml("", &f, Some((&m, &els[0], &src))),
            r#"<font><sz val="12"/><color rgb="FFFF0000"/><name val="B"/><family val="2"/></font>"#
        );
    }

    #[test]
    fn style_save_border_xml_start_end_follow_left_right() {
        let xml = r#"<border><start style="thin"/><end style="thin"/><top/><bottom/><diagonal/></border>"#;
        let els = elements(xml.as_bytes()).unwrap();
        let src = src_of(xml, &els);
        let m = Border {
            left: Some(thin()),
            right: Some(thin()),
            ..Border::default()
        };
        let left = Border {
            left: Some(medium()),
            ..m.clone()
        };
        assert_eq!(
            border_xml("", &left, Some((&m, &els[0], &src))),
            r#"<border><end style="thin"/><left style="medium"></left><top/><bottom/><diagonal/></border>"#
        );
        let right = Border {
            right: Some(medium()),
            ..m.clone()
        };
        assert_eq!(
            border_xml("", &right, Some((&m, &els[0], &src))),
            r#"<border><start style="thin"/><right style="medium"></right><top/><bottom/><diagonal/></border>"#
        );
    }

    const BOOK: &str = r#"<styleSheet><fonts><font><sz val="11"/></font><font><b/><sz val="11"/></font></fonts><borders><border/><border><left style="thin"/></border></borders></styleSheet>"#;

    fn book_styles() -> Styles {
        Styles {
            fonts: vec![
                Font::default(),
                Font {
                    b: true,
                    ..Font::default()
                },
                Font {
                    i: true,
                    ..Font::default()
                },
            ],
            borders: vec![
                Border::default(),
                Border {
                    left: Some(thin()),
                    ..Border::default()
                },
                Border {
                    right: Some(thin()),
                    ..Border::default()
                },
            ],
            num_fmts: vec![
                NumFmt {
                    num_fmt_id: 164,
                    format_code: "0.0".into(),
                },
                NumFmt {
                    num_fmt_id: 165,
                    format_code: "0.00".into(),
                },
            ],
            ..Styles::default()
        }
    }

    fn xf(font_id: i32, border_id: i32) -> CellXfs {
        CellXfs {
            font_id,
            border_id,
            ..CellXfs::default()
        }
    }

    #[test]
    fn style_save_builder_font_adds_only_new_fonts() {
        let els = elements(BOOK.as_bytes()).unwrap();
        let src = src_of(BOOK, &els);
        let st = book_styles();
        let mut b = builder(&st, &src);
        // 元にある番号はそのまま
        assert_eq!(b.font(&xf(0, 0), None).ok(), Some(0));
        assert!(b.added[1].is_empty());
        // 元の数ちょうどの番号は IronCalc が足したものなので書き足す
        assert_eq!(b.font(&xf(2, 0), None).ok(), Some(2));
        assert_eq!(b.added[1].len(), 1);
        // 開いた時と違う元の番号は、開いた時のフォントを元に作り直す
        let mut b = builder(&st, &src);
        assert_eq!(b.font(&xf(1, 0), Some(&xf(0, 0))).ok(), Some(2));
        assert_eq!(b.added[1].len(), 1);
    }

    #[test]
    fn style_save_builder_border_adds_only_new_borders() {
        let els = elements(BOOK.as_bytes()).unwrap();
        let src = src_of(BOOK, &els);
        let st = book_styles();
        let mut b = builder(&st, &src);
        assert_eq!(b.border(&xf(0, 0), None).ok(), Some(0));
        assert!(b.added[3].is_empty());
        assert_eq!(b.border(&xf(0, 2), None).ok(), Some(2));
        assert_eq!(b.added[3].len(), 1);
        let mut b = builder(&st, &src);
        assert_eq!(b.border(&xf(0, 1), Some(&xf(0, 0))).ok(), Some(2));
        assert_eq!(b.added[3].len(), 1);
    }

    #[test]
    fn style_save_builder_num_fmt_numbers_from_next_free() {
        let els = elements(BOOK.as_bytes()).unwrap();
        let src = src_of(BOOK, &els);
        let st = book_styles();
        let mut b = builder(&st, &src);
        assert_eq!(b.num_fmt(164), 200);
        assert_eq!(b.num_fmt(165), 201);
        assert_eq!(b.num_fmt(164), 200);
        assert_eq!(b.num_fmt(14), 14);
        assert_eq!(
            b.added[0],
            [
                r#"<numFmt numFmtId="200" formatCode="0.0"/>"#,
                r#"<numFmt numFmtId="201" formatCode="0.00"/>"#
            ]
        );
    }

    #[test]
    fn style_save_write_opens_empty_pools_and_adds_num_fmts() {
        let xml = r#"<styleSheet><fonts count="0"></fonts><cellXfs count="0"/></styleSheet>"#;
        let els = elements(xml.as_bytes()).unwrap();
        let src = src_of(xml, &els);
        let st = Styles::default();
        let mut b = builder(&st, &src);
        b.added[0].push(r#"<numFmt numFmtId="164" formatCode="0"/>"#.into());
        b.added[1].push("<font/>".into());
        b.added[4].push("<xf/>".into());
        assert_eq!(
            b.write(&els, &els[0]).ok().as_deref(),
            Some(
                r#"<styleSheet><numFmts count="1"><numFmt numFmtId="164" formatCode="0"/></numFmts><fonts count="1"><font/></fonts><cellXfs count="1"><xf/></cellXfs></styleSheet>"#
            )
        );
    }
}

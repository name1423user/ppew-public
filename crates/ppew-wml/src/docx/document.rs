//! `document.xml`（と、ヘッダー・脚注など同じ形の部品）の本文を読む。

use super::LoadError;
use super::xml::{Budget, Node, parse_tree_taking};
use crate::model::*;
use crate::revisions::{effects_code, para_code};

/// ppew-wml 自前の XML の上限（D-094 の木は ppew-ooxml の非公開なので使えない）。
#[derive(Debug, Clone)]
pub struct XmlLimits {
    /// 文書全体（読む部品の合計）の要素と属性の数の上限。
    pub max_elements: usize,
    pub max_depth: usize,
}

impl Default for XmlLimits {
    fn default() -> Self {
        XmlLimits {
            // 1000ページ級（要素と属性で150万〜300万の見積もり）を断らない値
            max_elements: 4_000_000,
            max_depth: 256,
        }
    }
}

/// 本文を読む間に集めるもの。
#[derive(Default)]
pub(super) struct Collect {
    pub sections: Vec<Section>,
    pub images: Vec<Image>,
    /// 組み立て中の複雑なフィールド（instr, 結果, 結果の側に入ったか）。入れ子は未対応。
    fld: Option<(String, String, bool)>,
    /// 直前のランで足した画像の番号（段落に移す）。
    last_image: Option<usize>,
    /// 表の中なら 1 以上（コメントの範囲は本文の直下の段落だけ記録する）。
    in_table: usize,
    /// 横の結合を広げて足したセルの数。
    grid_cells: usize,
    /// いまのいちばん外側の表・そのセル・セルの子の位置と、そこで集めた欄の段落。
    top_table: Source,
    cell: (usize, usize),
    at: usize,
    cell_wrapped: Vec<CellText>,
    /// `w:vanish` を持つ文字スタイルの id（`rStyle` で隠れるランを見分ける）。
    pub hidden_styles: std::collections::HashSet<String>,
    /// 表スタイルの id → 塗りと文字。
    pub table_styles: std::collections::HashMap<String, TableStyleLook>,
    /// (コメント id, 始まりか, 本文のブロック位置, 段落内の文字位置)。
    pub marks: Vec<(i32, bool, usize, usize)>,
}

fn num(n: &Node, key: &str) -> Option<u32> {
    n.attr(key).and_then(|v| v.trim().parse().ok())
}

pub fn parse_document_xml(xml: &[u8], part: &str, lim: &XmlLimits) -> Result<Document, LoadError> {
    let mut budget = Budget::new(lim);
    parse_document_marks(
        xml,
        part,
        &mut budget,
        Default::default(),
        Default::default(),
    )
    .map(|(d, _)| d)
}

type Mark = (i32, bool, usize, usize);

/// 本文と、コメントの範囲の印（`Collect::marks`）。
pub(super) fn parse_document_marks(
    xml: &[u8],
    part: &str,
    budget: &mut Budget,
    hidden_styles: std::collections::HashSet<String>,
    table_styles: std::collections::HashMap<String, TableStyleLook>,
) -> Result<(Document, Vec<Mark>), LoadError> {
    let mut doc = Document::default();
    let mut cx = Collect {
        hidden_styles,
        table_styles,
        ..Default::default()
    };
    let (body, fonts) = (&mut doc.body, &mut doc.fonts);
    let wrapped = &mut doc.body_wrapped;
    let mut take = |n: Node| {
        let i = body.len();
        let source = Source {
            part: part.into(),
            index: i,
        };
        // 段落の元の場所は `sdt` のブロックにする（`wrapped_after` がこれで引く）
        if n.name == "sdt" {
            let inner = paragraphs_in(&n, &source, &mut cx);
            wrapped.extend(inner.into_iter().map(|p| (i, p)));
        }
        body.push(parse_block(i, &n, part, &mut cx));
        wrapped.extend(
            textbox_paragraphs(&n, &source, &mut cx)
                .into_iter()
                .map(|p| (i, p)),
        );
        collect_fonts(&n, fonts);
    };
    if let Some(r) = parse_tree_taking(xml, budget, Some(&mut take))? {
        collect_fonts(&r, &mut doc.fonts);
    }
    doc.body.shrink_to_fit();
    doc.sections = cx.sections;
    doc.images = cx.images;
    doc.cell_wrapped = cx.cell_wrapped;
    Ok((doc, cx.marks))
}

/// 段落・表・節などの並び（本文・表のセル・ヘッダー・脚注で共通）。
/// `Source.index` は親の中の子要素の位置。
pub(super) fn parse_blocks(children: &[Node], part: &str, cx: &mut Collect) -> Vec<Block> {
    children
        .iter()
        .enumerate()
        .map(|(i, n)| parse_block(i, n, part, cx))
        .collect()
}

/// 親の中の `i` 番目の子。
fn parse_block(i: usize, n: &Node, part: &str, cx: &mut Collect) -> Block {
    let source = Source {
        part: part.into(),
        index: i,
    };
    match n.name.as_str() {
        "p" => Block::Paragraph(parse_paragraph(n, source, cx)),
        "tbl" => Block::Table(parse_table(n, source, cx)),
        "sectPr" => {
            cx.sections.push(parse_section(n, source.clone()));
            Block::Other(source)
        }
        _ => Block::Other(source),
    }
}

/// 子の `name`。コンテンツコントロール（`w:sdt`）や `w:customXml` に包まれた物も中まで辿る。
fn through<'a>(n: &'a Node, name: &str) -> Vec<&'a Node> {
    let mut out = vec![];
    for c in &n.children {
        match c.name.as_str() {
            x if x == name => out.push(c),
            "sdt" | "sdtContent" | "customXml" => out.extend(through(c, name)),
            _ => {}
        }
    }
    out
}

/// 表。`w:gridSpan` は隠れるセルに広げ、`TableRow::cells` の添字を表の格子の列にそろえる。
/// shortcut: 63 列を超える表と、広げたセルが部品の合計で上限を超えた後の表は、横の結合を読まない
/// （1つずつのセルとして見せる）。古い `w:hMerge` も同じ。
fn parse_table(t: &Node, source: Source, cx: &mut Collect) -> Table {
    cx.in_table += 1;
    if cx.in_table == 1 {
        cx.top_table = source.clone();
    }
    // 行の番号は、包みを解いて数えた順（保存側の `Raw::through` と同じ並び）。
    let trs: Vec<(usize, &Node)> = through(t, "tr").into_iter().enumerate().collect();
    let val = |p: Option<&Node>, k: &str| p.and_then(|p| num(p.child(k)?, "val"));
    let tcs = |r: &Node| -> usize { through(r, "tc").len() };
    let span = |c: &Node| val(c.child("tcPr"), "gridSpan").unwrap_or(1).max(1) as usize;
    let before = |r: &Node| val(r.child("trPr"), "gridBefore").unwrap_or(0) as usize;
    let mut grid = 0usize;
    let mut widest = 0usize;
    for (_, r) in &trs {
        let cells = through(r, "tc").into_iter();
        let n = cells.fold(before(r), |n, c| n.saturating_add(span(c)));
        widest = widest.max(n);
        grid = grid.saturating_add(n.saturating_sub(tcs(r)));
    }
    let expand = widest <= MAX_COLS && cx.grid_cells.saturating_add(grid) <= MAX_GRID_CELLS;
    if expand {
        cx.grid_cells += grid;
    }

    let mut layout = TableLayout::default();
    let mut merges: Vec<CellMerge> = vec![];
    let tblpr = t.child("tblPr");
    layout.style = tblpr.and_then(|p| p.child("tblStyle")?.attr("val").map(Into::into));
    layout.align = match tblpr.and_then(|p| p.child("jc")?.attr("val")) {
        Some("center") => Some(Align::Center),
        Some("right" | "end") => Some(Align::Right),
        _ => None,
    };
    let table_fill = tblpr.and_then(cell_fill);
    let style_look = layout
        .style
        .as_deref()
        .and_then(|id| cx.table_styles.get(id))
        .cloned()
        .unwrap_or_default();
    // `tblLook`（どの条件つきの書式を使うか）。古い形は16進の `val`。
    let tbl_look = tblpr.and_then(|p| p.child("tblLook"));
    let bits = tbl_look
        .and_then(|l| u32::from_str_radix(l.attr("val")?, 16).ok())
        .unwrap_or(0x04a0);
    let on = |name: &str, bit: u32| match tbl_look.and_then(|l| l.attr(name)) {
        Some(v) => matches!(v, "1" | "true" | "on"),
        None => bits & bit != 0,
    };
    let (first_row, last_row) = (on("firstRow", 0x20), on("lastRow", 0x40));
    let (first_col, last_col) = (on("firstColumn", 0x80), on("lastColumn", 0x100));
    let banded = !on("noHBand", 0x200);
    let mut tc_widths: Vec<Option<u32>> = vec![];
    let mut cell_borders = false;
    // 縦の結合が続いている列 → `merges` の番号
    let mut above = std::collections::BTreeMap::new();
    let mut rows = vec![];
    let row_count = trs.len();
    for (row, (index, r)) in trs.into_iter().enumerate() {
        let grid_before = if expand { before(r) } else { 0 };
        let mut cells: Vec<Vec<Block>> = vec![vec![]; grid_before];
        let mut cell_from = vec![vec![]; grid_before];
        let mut here = std::collections::BTreeMap::new();
        for c in through(r, "tc") {
            let (col, pr) = (cells.len(), c.child("tcPr"));
            let col_span = if expand { span(c) } else { 1 };
            let mut head = true;
            if let Some(m) = pr.and_then(|p| p.child("vMerge")) {
                let up = above.get(&col).copied();
                let up = up.filter(|&i: &usize| {
                    m.attr("val") != Some("restart") && merges[i].col_span == col_span
                });
                let i = up.unwrap_or(merges.len());
                here.insert(col, i);
                match up {
                    Some(i) => {
                        merges[i].row_span += 1;
                        head = false;
                    }
                    None => merges.push(CellMerge {
                        row,
                        col,
                        row_span: 1,
                        col_span,
                    }),
                }
            } else if col_span > 1 {
                merges.push(CellMerge {
                    row,
                    col,
                    row_span: 1,
                    col_span,
                });
            }
            if head && let Some(f) = pr.and_then(cell_fill) {
                layout.fills.push((row, col, f));
            }
            // 弱い順に重ねる: 表の塗り < スタイル < 縞 < 端の列 < 端の行。
            let mut look = CellLook {
                fill: style_look.base.fill.clone().or_else(|| table_fill.clone()),
                ..Default::default()
            };
            let band = row
                .checked_sub(usize::from(first_row))
                .filter(|_| banded && !(last_row && row + 1 == row_count))
                .map(|i| if i % 2 == 0 { "band1Horz" } else { "band2Horz" });
            let kinds = [
                band,
                (first_col && col == 0).then_some("firstCol"),
                (last_col && col + col_span >= widest).then_some("lastCol"),
                (first_row && row == 0).then_some("firstRow"),
                (last_row && row + 1 == row_count).then_some("lastRow"),
            ];
            let conds = kinds.into_iter().flatten();
            for c in conds.filter_map(|k| style_look.cond.get(k)) {
                look.fill = c.fill.clone().or(look.fill);
                look.color = c.color.clone().or(look.color);
                look.bold |= c.bold;
            }
            look.valign = match pr.and_then(|p| p.child("vAlign")?.attr("val")) {
                Some("center") => CellVAlign::Center,
                Some("bottom") => CellVAlign::Bottom,
                _ => CellVAlign::Top,
            };
            if head && look != CellLook::default() {
                layout.looks.insert((row, col), look);
            }
            let w = pr.and_then(|p| p.child("tcW"));
            if col_span == 1
                && let Some(w) = w.filter(|w| w.attr("type").is_none_or(|t| t == "dxa"))
                && let Some(w) = num(w, "w").filter(|w| *w > 0)
            {
                if tc_widths.len() <= col {
                    tc_widths.resize(col + 1, None);
                }
                tc_widths[col].get_or_insert(w);
            }
            cell_borders |= pr
                .and_then(|p| p.child("tcBorders"))
                .is_some_and(|b| !b.children.is_empty());
            // 外側のセル。入れ子の表の欄も、外側のセルの欄として出す。
            if cx.in_table == 1 {
                cx.cell = (row, col);
            }
            let blocks = c.children.iter().enumerate().map(|(i, n)| {
                if cx.in_table == 1 {
                    cx.at = i;
                }
                if matches!(n.name.as_str(), "sdt" | "customXml") {
                    cell_text(n, &source, cx);
                }
                parse_block(i, n, &source.part, cx)
            });
            cells.push(blocks.collect());
            cell_from.push(vec![(row, col)]);
            cells.resize(col + col_span, vec![]);
            cell_from.resize(col + col_span, vec![]);
        }
        above = here;
        let flag = |k| r.child("trPr").is_some_and(|p| p.flag(k));
        rows.push(TableRow {
            is_header: flag("tblHeader"),
            cant_split: flag("cantSplit"),
            cells,
            grid_before,
            height: r.child("trPr").and_then(|p| {
                let h = p.child("trHeight")?;
                let exact = h.attr("hRule") == Some("exact");
                // Word の上限（22 インチ）
                num(h, "val").map(|v| (v.min(31_680), exact))
            }),
            cell_from,
            source: Source {
                part: source.part.clone(),
                index,
            },
        });
    }
    merges.retain(|m| m.row_span * m.col_span > 1);
    layout.merges = merges;
    if !cell_borders {
        layout.border = t
            .child("tblPr")
            .and_then(|p| p.child("tblBorders"))
            .and_then(even_border);
    }
    let grid = t.child("tblGrid");
    let grid = grid.iter().flat_map(|g| &g.children);
    let grid: Vec<_> = grid.filter(|c| c.name == "gridCol").collect();
    let widths: Vec<Option<u32>> = (0..rows.iter().map(|r| r.cells.len()).max().unwrap_or(0))
        .map(|c| {
            let of_grid = || num(grid.get(c)?, "w").filter(|w| *w > 0);
            tc_widths.get(c).copied().flatten().or_else(of_grid)
        })
        // 用紙の幅の上限（Word は 22 インチ）
        .map(|w| w.map(|w| w.min(31_680)))
        .collect();
    // 分からない列があるか、文字の入る幅の無い見せかけの値（どの列も余白だけ）なら、等分のまま
    if widths.iter().all(Option::is_some) && widths.iter().flatten().any(|w| *w > 216) {
        layout.col_widths = widths;
    }
    cx.in_table -= 1;
    Table {
        rows,
        layout,
        source,
    }
}

pub(super) fn hex_color(v: Option<&str>) -> Option<String> {
    v.filter(|v| v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_ascii_uppercase)
}

/// `w:shd` の塗りの色。網かけの模様は地の色だけ。
pub(super) fn cell_fill(pr: &Node) -> Option<String> {
    let shd = pr.child("shd")?;
    match shd.attr("val") {
        Some("solid") => hex_color(shd.attr("color")),
        Some("nil") => None,
        _ => hex_color(shd.attr("fill")),
    }
}

/// 外枠と内側の6辺がすべて同じ罫線。
fn even_border(b: &Node) -> Option<Border> {
    let side = |names: &[&str]| {
        let n = names.iter().find_map(|n| b.child(n))?;
        let none = matches!(n.attr("val"), None | Some("none" | "nil"));
        Some(Border {
            width: if none { 0 } else { num(n, "sz")? },
            color: hex_color(n.attr("color").filter(|_| !none)).unwrap_or("000000".into()),
        })
    };
    let top = side(&["top"])?;
    let rest: [&[&str]; 5] = [
        &["left", "start"],
        &["bottom"],
        &["right", "end"],
        &["insideH"],
        &["insideV"],
    ];
    rest.iter()
        .all(|n| side(n).as_ref() == Some(&top))
        .then_some(top)
}

pub(super) fn collect_fonts(root: &Node, out: &mut std::collections::BTreeSet<String>) {
    root.walk(&mut |n| {
        if n.name == "rFonts" {
            for k in ["ascii", "hAnsi", "eastAsia", "cs"] {
                if let Some(v) = n.attr(k).filter(|v| !v.is_empty()) {
                    out.insert(v.into());
                }
            }
        }
    });
}

fn text_of(n: &Node) -> String {
    let mut s = String::new();
    n.walk(&mut |c| {
        if c.name == "t" {
            s.push_str(&c.text)
        }
    });
    s
}

/// `w:r` の中の `fldChar`・`instrText` から複雑なフィールドを組み立てる。
fn track_field(r: &Node, para: &mut Paragraph, cx: &mut Collect) {
    for c in &r.children {
        match (c.name.as_str(), c.attr("fldCharType")) {
            ("fldChar", Some("begin")) => cx.fld = Some(Default::default()),
            ("fldChar", Some("separate")) => {
                if let Some(f) = &mut cx.fld {
                    f.2 = true;
                }
            }
            ("fldChar", Some("end")) => {
                if let Some((instr, cached, _)) = cx.fld.take() {
                    let id = para.fields.len();
                    for f in para.runs.iter_mut().filter_map(|r| r.field.as_mut()) {
                        if f.id == id {
                            f.cached = cached.clone();
                        }
                    }
                    para.fields.push(Field {
                        instr: instr.trim().into(),
                        cached,
                    });
                }
            }
            ("instrText", _) => {
                if let Some(f) = cx.fld.as_mut().filter(|f| !f.2) {
                    f.0.push_str(&c.text);
                }
            }
            ("t", _) => {
                if let Some(f) = cx.fld.as_mut().filter(|f| f.2) {
                    f.1.push_str(&c.text);
                }
            }
            _ => {}
        }
    }
}

fn int(n: &Node, key: &str) -> Option<i32> {
    n.attr(key).and_then(|v| v.trim().parse().ok())
}

/// `w:pPr` の書式（行間・間隔・インデント・改ページ前・keep・widowControl）。
pub(super) fn parse_para_props(ppr: &Node) -> ParaProps {
    let b = |k: &str| ppr.child(k).map(|_| ppr.flag(k));
    let mut p = ParaProps {
        page_break_before: b("pageBreakBefore"),
        keep_next: b("keepNext"),
        keep_lines: b("keepLines"),
        widow_control: b("widowControl"),
        ..Default::default()
    };
    p.align = ppr.child("jc").and_then(|j| match j.attr("val")? {
        "left" | "start" => Some(Align::Left),
        "center" => Some(Align::Center),
        "right" | "end" => Some(Align::Right),
        "both" => Some(Align::Justify),
        "distribute" => Some(Align::Distribute),
        _ => None,
    });
    if let Some(b) = ppr.child("pBdr") {
        let side = |names: &[&str]| {
            let n = names.iter().find_map(|n| b.child(n))?;
            let none = matches!(n.attr("val"), None | Some("none" | "nil"));
            let border = Border {
                width: if none { 0 } else { num(n, "sz").unwrap_or(4) },
                color: hex_color(n.attr("color")).unwrap_or("000000".into()),
            };
            Some((border, num(n, "space").unwrap_or(0).min(31)))
        };
        p.borders = Some(Box::new(ParaBorders {
            top: side(&["top"]),
            bottom: side(&["bottom"]),
            left: side(&["left", "start"]),
            right: side(&["right", "end"]),
        }));
    }
    let tabs = ppr.child("tabs").into_iter().flat_map(|t| &t.children);
    p.tabs = tabs
        .filter(|t| t.name == "tab")
        .filter_map(|t| {
            let align = match t.attr("val")? {
                "clear" => TabAlign::Clear,
                "center" => TabAlign::Center,
                "right" | "end" => TabAlign::Right,
                "decimal" => TabAlign::Decimal,
                "bar" => return None,
                _ => TabAlign::Left,
            };
            let pos = int(t, "pos")?;
            Some(TabStop { pos, align })
        })
        .collect();
    if let Some(s) = ppr.child("spacing") {
        p.before = num(s, "before");
        p.after = num(s, "after");
        let rule = match s.attr("lineRule") {
            Some("exact") => LineRule::Exact,
            Some("atLeast") => LineRule::AtLeast,
            _ => LineRule::Auto,
        };
        p.line = int(s, "line").map(|v| (v, rule));
    }
    if let Some(i) = ppr.child("ind") {
        p.left = int(i, "left").or(int(i, "start"));
        p.right = int(i, "right").or(int(i, "end"));
        p.first_line = int(i, "firstLine").or(int(i, "hanging").and_then(i32::checked_neg));
    }
    p
}

fn parse_paragraph(p: &Node, source: Source, cx: &mut Collect) -> Paragraph {
    let mut para = Paragraph {
        source,
        ..Default::default()
    };
    if let Some(ppr) = p.child("pPr") {
        para.style_id = ppr
            .child("pStyle")
            .and_then(|s| s.attr("val"))
            .map(Into::into);
        para.props = parse_para_props(ppr);
        para.numbering = parse_num(ppr);
        if let Some(ch) = ppr.child("pPrChange") {
            para.revisions.push(para_change(ch, &para));
        }
        if let Some(sp) = ppr.child("sectPr") {
            cx.sections.push(parse_section(sp, para.source.clone()));
        }
    }
    collect_runs(p, &mut para, &mut 0, cx);
    para
}

fn parse_num(ppr: &Node) -> Option<NumRef> {
    ppr.child("numPr").map(|np| NumRef {
        num_id: np.child("numId").and_then(|n| num(n, "val")).unwrap_or(0),
        level: np.child("ilvl").and_then(|n| num(n, "val")).unwrap_or(0),
    })
}

/// `w:pPrChange`。変更前のモデルに持てるのは揃えだけなので、ほかも違えば却下できない印にする。
fn para_change(ch: &Node, para: &Paragraph) -> RevisionMark {
    let old = ch.child("pPr");
    let props = old.map(parse_para_props).unwrap_or_default();
    let style = old.and_then(|p| p.child("pStyle")?.attr("val"));
    let mut m = mark(ch, RevisionKind::Format, 0, 0, para_code(props.align));
    let now = ParaProps {
        align: props.align,
        ..para.props.clone()
    };
    if now == props
        && style == para.style_id.as_deref()
        && old.and_then(parse_num) == para.numbering
    {
        m.old_format = Some((false, false));
    }
    m
}

/// `w:rPrChange`。変更前の書式を印に持たせる。
fn run_change(ch: &Node, start: usize, end: usize) -> RevisionMark {
    let mut old = Run::default();
    if let Some(rpr) = ch.child("rPr") {
        run_props(rpr, &mut old);
    }
    let mut m = mark(ch, RevisionKind::Format, start, end, effects_code(&old));
    m.old_format = Some((old.bold, old.italic));
    m.old_style = Some((old.font, old.size, old.color));
    m
}

/// `w:r` を探す。`hyperlink`・`ins` などの中も辿るが、ラン自体の中（テキストボックス）は辿らない。
/// 変更履歴（`ins`・`del`・`rPrChange`）とコメントの範囲の印もここで拾う。
/// `len` は `para.runs` の文字数の累計（毎回数え直すと段落の長さの二乗になる）。
fn collect_runs(n: &Node, para: &mut Paragraph, len: &mut usize, cx: &mut Collect) {
    for c in n.children.iter().filter(|c| c.name != "pPr") {
        if c.name == "fldSimple" {
            para.fields.push(Field {
                instr: c.attr("instr").unwrap_or_default().trim().into(),
                cached: text_of(c),
            });
        }
        if matches!(c.name.as_str(), "commentRangeStart" | "commentRangeEnd")
            && cx.in_table == 0
            && let Some(id) = int(c, "id")
        {
            cx.marks
                .push((id, c.name == "commentRangeStart", para.source.index, *len));
        }
        if c.name == "r" {
            track_field(c, para, cx);
            let source = Source {
                part: para.source.part.clone(),
                index: para.runs.len(),
            };
            let start = *len;
            let mut run = parse_run(c, source, cx);
            if let Some(f) = cx.fld.as_ref().filter(|f| f.2 && !run.text.is_empty()) {
                run.field = field_mark(para.fields.len(), &f.0, "");
            }
            *len += run.text.chars().count();
            let picture = cx.last_image.take();
            if only_picture(c, &run) {
                run.image = picture;
            }
            para.runs.push(run);
            para.images.extend(picture);
            if let Some(ch) = c.child("rPr").and_then(|r| r.child("rPrChange")) {
                para.revisions.push(run_change(ch, start, *len));
            }
        } else if matches!(c.name.as_str(), "ins" | "del") {
            let (start, first) = (*len, para.runs.len());
            collect_runs(c, para, len, cx);
            let end = *len;
            let m = if c.name == "ins" {
                let text = para.runs[first..].iter().map(|r| r.text.as_str()).collect();
                mark(c, RevisionKind::Insert, start, end, text)
            } else {
                // 消した中のタブ・改行は `delText` にならないので、本文に残さず印の側に入れる。
                let mut deleted = String::new();
                c.walk(&mut |d| match d.name.as_str() {
                    "delText" => deleted.push_str(&d.text),
                    "tab" => deleted.push('\t'),
                    "br" if d.attr("type") == Some("page") => deleted.push('\u{c}'),
                    "br" | "cr" => deleted.push('\n'),
                    _ => {}
                });
                for r in para.runs.iter_mut().skip(first) {
                    r.text.clear();
                }
                *len = start;
                mark(c, RevisionKind::Delete, start, start, deleted)
            };
            para.revisions.push(m);
        } else if MATH_PARTS.contains(&c.name.as_str()) {
            math_part(c, para, len, cx);
        } else {
            let first = para.runs.len();
            // `fldSimple` は上で `fields` に足してある。
            let id = para.fields.len().saturating_sub(1);
            collect_runs(c, para, len, cx);
            if c.name == "fldSimple" {
                let mark = field_mark(id, c.attr("instr").unwrap_or_default(), &text_of(c));
                for r in para.runs.iter_mut().skip(first) {
                    r.field = mark.clone();
                }
            }
            if let Some(link) = hyperlink(c) {
                for r in para.runs.iter_mut().skip(first) {
                    r.link = Some(link.clone());
                }
            }
        }
    }
}

/// 数式（OMML）の組み立て。平らに並べると別の意味に読めるので、記号を足して1行の式にする。
pub(crate) const MATH_PARTS: [&str; 10] = [
    "f", "d", "rad", "sSup", "sSub", "sSubSup", "nary", "m", "limLow", "limUpp",
];

/// 足した記号はランの文字に入る。保存は元の XML のままで、直した段落は断る（`save/body.rs`）。
fn math_part(c: &Node, para: &mut Paragraph, len: &mut usize, cx: &mut Collect) {
    let pr = c
        .children
        .iter()
        .find(|k| k.name.ends_with("Pr") && k.name != "ctrlPr");
    let chr = |name: &str, default: &str| {
        let v = pr.and_then(|p| p.child(name)?.attr("val"));
        v.unwrap_or(default).to_string()
    };
    let add = |para: &mut Paragraph, len: &mut usize, at: usize, front: bool, s: &str| {
        let run = match front {
            true => para.runs.get_mut(at),
            false => para.runs.last_mut(),
        };
        if let Some(r) = run {
            match front {
                true => r.text.insert_str(0, s),
                false => r.text.push_str(s),
            }
            *len += s.chars().count();
        }
    };
    let mut seen = 0;
    for part in c.children.iter().filter(|k| !k.name.ends_with("Pr")) {
        let first = para.runs.len();
        let text = text_of(part);
        let wrap = text.chars().count() > 1 && !text.chars().all(char::is_alphanumeric);
        let (mut before, mut after) = (String::new(), "");
        match (c.name.as_str(), part.name.as_str()) {
            ("f", "num" | "den") if wrap => (before, after) = ("(".into(), ")"),
            ("sSup" | "sSubSup", "sup") | ("limUpp", "lim") | ("nary", "sup") => {
                before = "^".into()
            }
            ("sSub" | "sSubSup", "sub") | ("limLow", "lim") | ("nary", "sub") => {
                before = "_".into()
            }
            _ => {}
        }
        if matches!(before.as_str(), "^" | "_") && wrap {
            before.push('(');
            after = ")";
        }
        match (c.name.as_str(), part.name.as_str()) {
            ("f", "den") => before.insert(0, '/'),
            ("d", _) if seen == 0 => before = chr("begChr", "("),
            ("d", _) => before = chr("sepChr", "|"),
            ("rad", "e") => {
                before = "√".into();
                if wrap {
                    before.push('(');
                    after = ")";
                }
            }
            ("m", "mr") if seen > 0 => before = ";".into(),
            _ => {}
        }
        if c.name == "nary" && seen == 0 && !text.is_empty() {
            before.insert_str(0, &chr("chr", "∫"));
        }
        if c.name == "m" {
            // 行の中の要素は「,」で分ける。
            for (i, e) in part.children.iter().filter(|e| e.name == "e").enumerate() {
                let at = para.runs.len();
                collect_runs(e, para, len, cx);
                if i > 0 && para.runs.len() > at {
                    add(para, len, at, true, ",");
                }
            }
        } else {
            collect_runs(part, para, len, cx);
        }
        if para.runs.len() > first {
            add(para, len, first, true, &before);
            add(para, len, first, false, after);
            seen += 1;
        }
    }
    if c.name == "d" && seen > 0 {
        let end = chr("endChr", ")");
        add(para, len, 0, false, &end);
    }
}

/// 消してもほかの物を失わない画像のランか（文字の無い、テキストボックスでない画像1つ）。
fn only_picture(r: &Node, run: &Run) -> bool {
    run.text.is_empty()
        && run.note_ref.is_none()
        && r.children.iter().filter(|c| c.name == "drawing").count() == 1
        && r.find("blip").is_some()
        && r.find("txbx").is_none()
}

/// `w:hyperlink` と `HYPERLINK` の `w:fldSimple`。
/// shortcut: `fldChar` で組んだ HYPERLINK は読まない（区切りのランを消す解除が要る）。
fn hyperlink(n: &Node) -> Option<Hyperlink> {
    let (url, rel_id) = match n.name.as_str() {
        "hyperlink" => (None, n.attr("id").map(str::to_string)),
        "fldSimple" => {
            let rest = n.attr("instr")?.trim().strip_prefix("HYPERLINK")?;
            (hyperlink_url(rest.trim_start()), None)
        }
        _ => return None,
    };
    Some(Hyperlink {
        url,
        rel_id,
        style: n
            .find("rStyle")
            .and_then(|s| s.attr("val"))
            .map(str::to_string),
    })
}

/// フィールドの命令の行き先。`\l`（文書の中）などの切り替えから始まるものは `None`。
fn hyperlink_url(rest: &str) -> Option<String> {
    let Some(quoted) = rest.strip_prefix('"') else {
        let word = rest.split_whitespace().next()?;
        return (!word.starts_with('\\')).then(|| word.to_string());
    };
    let mut out = String::new();
    let mut chars = quoted.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => out.extend(chars.next()),
            _ => out.push(c),
        }
    }
    None
}

/// 画面で計算し直すフィールドだけに印を付ける。
fn field_mark(id: usize, instr: &str, cached: &str) -> Option<FieldMark> {
    let name = instr.split_whitespace().next()?.to_ascii_uppercase();
    matches!(name.as_str(), "PAGE" | "NUMPAGES" | "DATE").then(|| FieldMark {
        id,
        instr: instr.trim().into(),
        cached: cached.into(),
    })
}

/// セルの中の `w:sdt` の段落を、表示だけの段落として集める。
fn cell_text(n: &Node, source: &Source, cx: &mut Collect) {
    // 本文の状態（フィールドとコメントの印）は変えない。
    let (fld, image) = (cx.fld.take(), cx.last_image.take());
    let marks = cx.marks.len();
    for para in paragraphs_in(n, source, cx) {
        cx.cell_wrapped.push(CellText {
            table: cx.top_table.clone(),
            cell: cx.cell,
            at: cx.at,
            para,
        });
    }
    cx.marks.truncate(marks);
    (cx.fld, cx.last_image) = (fld, image);
}

/// `w:sdt` の中の段落（入れ子の `sdt` も辿る）と、外側の `sdt` の番号。
pub(super) fn sdt_paragraphs(
    children: &[Node],
    part: &str,
    cx: &mut Collect,
) -> Vec<(usize, Paragraph)> {
    let mut out = vec![];
    for (index, n) in children.iter().enumerate().filter(|c| c.1.name == "sdt") {
        let source = Source {
            part: part.into(),
            index,
        };
        out.extend(
            paragraphs_in(n, &source, cx)
                .into_iter()
                .map(|p| (index, p)),
        );
    }
    out
}

/// `n` の下の段落を順に。
// shortcut: 中の表は、セルの段落を順に並べて出す。
fn paragraphs_in(n: &Node, source: &Source, cx: &mut Collect) -> Vec<Paragraph> {
    let mut out = vec![];
    for c in &n.children {
        match c.name.as_str() {
            "p" => out.push(parse_paragraph(c, source.clone(), cx)),
            "sdtPr" | "sdtEndPr" | "tblPr" | "tblGrid" | "trPr" | "tcPr" => {}
            _ => out.extend(paragraphs_in(c, source, cx)),
        }
    }
    out
}

/// テキストボックス（`w:txbxContent`）の中の、文字のある段落。表示だけに使う。
/// `mc:AlternateContent` は同じ文章が2回入るので、文章のある最初の枝だけ読む。
fn textbox_paragraphs(n: &Node, source: &Source, cx: &mut Collect) -> Vec<Paragraph> {
    match n.name.as_str() {
        "txbxContent" => {
            // 本文の状態（フィールド・画像・コメントの印）は変えない。
            let (fld, image) = (cx.fld.take(), cx.last_image.take());
            let (images, marks) = (cx.images.len(), cx.marks.len());
            let mut out = paragraphs_in(n, source, cx);
            out.retain(|p| p.runs.iter().any(|r| !r.text.is_empty()));
            cx.images.truncate(images);
            cx.marks.truncate(marks);
            (cx.fld, cx.last_image) = (fld, image);
            out
        }
        "AlternateContent" => n
            .children
            .iter()
            .find(|c| c.find("txbxContent").is_some())
            .map(|c| textbox_paragraphs(c, source, cx))
            .unwrap_or_default(),
        _ => n
            .children
            .iter()
            .flat_map(|c| textbox_paragraphs(c, source, cx))
            .collect(),
    }
}

fn mark(n: &Node, kind: RevisionKind, start: usize, end: usize, text: String) -> RevisionMark {
    RevisionMark {
        id: int(n, "id").unwrap_or(0),
        kind,
        author: n.attr("author").unwrap_or_default().into(),
        date: n.attr("date").unwrap_or_default().into(),
        start,
        end,
        text,
        old_format: None,
        old_style: None,
    }
}

/// `w:rFonts` の欧文と和文の指定。テーマの指定は名前より優先し、`+` を付けて持つ。
pub(super) fn face(f: &Node) -> Face {
    let pick = |theme: &str, names: &[&str]| {
        let attr = |a: &str| f.attr(a).filter(|v| !v.is_empty());
        attr(theme)
            .map(|t| format!("+{t}"))
            .or_else(|| names.iter().find_map(|a| attr(a)).map(str::to_string))
    };
    Face {
        latin: pick("asciiTheme", &["ascii", "hAnsi"]),
        east_asia: pick("eastAsiaTheme", &["eastAsia"]),
    }
}

fn run_props(rpr: &Node, run: &mut Run) {
    run.bold = rpr.flag("b");
    run.italic = rpr.flag("i");
    run.underline = rpr
        .child("u")
        .and_then(|u| u.attr("val"))
        .is_some_and(|v| v != "none");
    run.strike = rpr.flag("strike") || rpr.flag("dstrike");
    run.highlight = rpr
        .child("highlight")
        .and_then(|h| h.attr("val"))
        .and_then(|v| HIGHLIGHTS.iter().find(|h| h.0 == v))
        .map(|h| h.0);
    run.hidden = rpr.flag("vanish");
    run.vert_align = rpr.child("vertAlign").and_then(|v| match v.attr("val")? {
        "superscript" => Some(VertAlign::Superscript),
        "subscript" => Some(VertAlign::Subscript),
        _ => None,
    });
    run.font = rpr.child("rFonts").and_then(|f| {
        ["ascii", "eastAsia", "hAnsi"]
            .iter()
            .find_map(|a| f.attr(a).filter(|v| !v.is_empty()))
            .map(str::to_string)
    });
    run.face = rpr.child("rFonts").map(face).unwrap_or_default();
    run.size = rpr
        .child("sz")
        .and_then(|k| k.attr("val")?.trim().parse().ok());
    run.color = rpr
        .child("color")
        .and_then(|k| k.attr("val"))
        .filter(|v| v.len() == 6 && v.chars().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_string);
}

fn parse_run(r: &Node, source: Source, cx: &mut Collect) -> Run {
    let mut run = Run {
        source,
        ..Default::default()
    };
    if let Some(rpr) = r.child("rPr") {
        run_props(rpr, &mut run);
        // ランの指定が無ければ文字スタイルの隠し文字
        let style = rpr.child("rStyle").and_then(|s| s.attr("val"));
        if rpr.child("vanish").is_none() {
            run.hidden = style.is_some_and(|s| cx.hidden_styles.contains(s));
        }
    }
    for c in &r.children {
        match c.name.as_str() {
            "t" => run.text.push_str(&c.text),
            "tab" => run.text.push('\t'),
            "br" if c.attr("type") == Some("page") => run.text.push('\u{c}'),
            "br" | "cr" => run.text.push('\n'),
            "footnoteReference" | "endnoteReference" => {
                run.note_ref = int(c, "id").map(|id| NoteRef {
                    id,
                    endnote: c.name == "endnoteReference",
                })
            }
            _ => {}
        }
    }
    if let Some(img) = r.find("drawing").and_then(|d| parse_image(d, &run.source)) {
        cx.images.push(img);
        cx.last_image = Some(cx.images.len() - 1);
    }
    run
}

fn parse_image(d: &Node, source: &Source) -> Option<Image> {
    let (anchor, a) = match (d.child("inline"), d.child("anchor")) {
        (Some(i), _) => (false, i),
        (None, Some(a)) => (true, a),
        _ => return None,
    };
    let wrap = if !anchor {
        Wrap::Inline
    } else if a.child("wrapSquare").is_some() {
        Wrap::Square
    } else if a.child("wrapTight").is_some() {
        Wrap::Tight
    } else if a.child("wrapThrough").is_some() {
        Wrap::Through
    } else if a.child("wrapTopAndBottom").is_some() {
        Wrap::TopAndBottom
    } else if matches!(a.attr("behindDoc"), Some("1" | "true")) {
        Wrap::Behind
    } else {
        Wrap::InFront
    };
    let emu = |n: Option<&Node>, k: &str| n.and_then(|n| n.attr(k)?.trim().parse::<u64>().ok());
    let ext = a.child("extent");
    let off = |name: &str| {
        a.child(name)?
            .child("posOffset")?
            .text
            .trim()
            .parse::<i64>()
            .ok()
    };
    Some(Image {
        // `r:link`（外部）しか無い画像は読まない
        rel_id: a.find("blip").and_then(|b| b.attr("embed")).map(Into::into),
        wrap,
        size: emu(ext, "cx").zip(emu(ext, "cy")),
        crop: ["l", "t", "r", "b"].map(|k| {
            let v = a
                .find("srcRect")
                .and_then(|s| s.attr(k)?.trim().parse().ok());
            v.unwrap_or(0).clamp(-1_000_000, 100_000)
        }),
        offset: if anchor {
            off("positionH").zip(off("positionV"))
        } else {
            None
        },
        part: None,
        placement: if anchor {
            ImagePlacement::Floating
        } else {
            ImagePlacement::Inline
        },
        source: source.clone(),
    })
}

fn parse_section(sp: &Node, source: Source) -> Section {
    let mut s = Section {
        columns: 1,
        source,
        ..Default::default()
    };
    if let Some(sz) = sp.child("pgSz") {
        s.page_size = num(sz, "w").zip(num(sz, "h"));
        s.landscape = sz.attr("orient") == Some("landscape");
    }
    if let Some(m) = sp.child("pgMar") {
        s.margins = Some(["top", "right", "bottom", "left"].map(|k| num(m, k).unwrap_or(0)));
        s.header_distance = num(m, "header");
        s.footer_distance = num(m, "footer");
    }
    if let Some(n) = sp.child("pgNumType") {
        s.page_start = num(n, "start");
        s.page_fmt = n.attr("fmt").map(str::to_string);
    }
    if let Some(c) = sp.child("cols") {
        s.columns = num(c, "num").unwrap_or(1).max(1);
        s.column_space = num(c, "space").unwrap_or(0);
    }
    s.break_kind = match sp.child("type").and_then(|t| t.attr("val")) {
        Some("continuous") => SectionBreak::Continuous,
        Some("evenPage") => SectionBreak::EvenPage,
        Some("oddPage") => SectionBreak::OddPage,
        Some("nextColumn") => SectionBreak::NextColumn,
        _ => SectionBreak::NextPage,
    };
    s.title_pg = sp.flag("titlePg");
    s.vertical = matches!(
        sp.child("textDirection").and_then(|t| t.attr("val")),
        Some("tbRl" | "tbRlV")
    );
    for c in &sp.children {
        let kind = match c.name.as_str() {
            "headerReference" => HeaderFooterKind::Header,
            "footerReference" => HeaderFooterKind::Footer,
            _ => continue,
        };
        let scope = match c.attr("type") {
            Some("first") => HeaderFooterScope::First,
            Some("even") => HeaderFooterScope::Even,
            _ => HeaderFooterScope::Default,
        };
        if let Some(id) = c.attr("id") {
            s.header_footer_refs.push(HeaderFooterRef {
                kind,
                scope,
                rel_id: id.into(),
                part: None,
            });
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xml(n_p: usize) -> Vec<u8> {
        let ps = "<w:p/>".repeat(n_p);
        format!("<w:document xmlns:w=\"w\"><w:body>{ps}</w:body></w:document>").into_bytes()
    }

    #[test]
    fn tab_stops_are_read_and_merged_over_the_style() {
        let lim = XmlLimits {
            max_elements: 100,
            max_depth: 10,
        };
        let para = |tabs: &str| {
            let x = format!(
                "<w:document xmlns:w=\"w\"><w:body><w:p><w:pPr><w:tabs>{tabs}</w:tabs></w:pPr></w:p></w:body></w:document>"
            );
            let doc = parse_document_xml(x.as_bytes(), "d", &lim).expect("xml");
            match doc.body.into_iter().next() {
                Some(Block::Paragraph(p)) => p,
                _ => panic!("paragraph"),
            }
        };
        let tab = |v: &str, pos: i32| format!("<w:tab w:val=\"{v}\" w:pos=\"{pos}\"/>");
        let style = para(&(tab("left", 400) + &tab("decimal", 2000))).props;
        let own = para(&(tab("clear", 400) + &tab("right", 1000) + &tab("center", 200)));
        let merged = Paragraph {
            props: own.props.or(&style),
            ..Default::default()
        };
        assert_eq!(
            merged.para_format(None).tabs,
            [
                (10.0, TabAlign::Center),
                (50.0, TabAlign::Right),
                (100.0, TabAlign::Decimal)
            ]
        );
    }

    #[test]
    fn element_limit_exact_and_over() {
        // document + body + n_p 要素と xmlns:w 属性 = n_p + 3
        let lim = XmlLimits {
            max_elements: 6,
            max_depth: 10,
        };
        assert!(parse_document_xml(&xml(3), "d", &lim).is_ok());
        assert!(matches!(
            parse_document_xml(&xml(4), "d", &lim),
            Err(LoadError::TooComplex)
        ));
    }

    #[test]
    fn depth_limit_exact_and_over() {
        let nest = |n: usize| format!("{}{}", "<a>".repeat(n), "</a>".repeat(n)).into_bytes();
        let lim = XmlLimits {
            max_elements: 100,
            max_depth: 4,
        };
        assert!(parse_document_xml(&nest(4), "d", &lim).is_ok());
        assert!(matches!(
            parse_document_xml(&nest(5), "d", &lim),
            Err(LoadError::TooComplex)
        ));
    }

    #[test]
    fn para_props_and_page_break() {
        let x = b"<w:document xmlns:w=\"w\"><w:body><w:p><w:pPr><w:keepNext/><w:widowControl w:val=\"0\"/><w:spacing w:before=\"120\" w:line=\"300\" w:lineRule=\"exact\"/><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr><w:r><w:br w:type=\"page\"/></w:r></w:p><w:tbl><w:tr><w:trPr><w:cantSplit/></w:trPr></w:tr></w:tbl></w:body></w:document>";
        let d = parse_document_xml(x, "d", &XmlLimits::default()).unwrap();
        let Block::Paragraph(p) = &d.body[0] else {
            panic!()
        };
        assert_eq!(p.props.keep_next, Some(true));
        assert_eq!(p.props.widow_control, Some(false));
        assert_eq!(p.props.line, Some((300, LineRule::Exact)));
        assert_eq!((p.props.left, p.props.first_line), (Some(720), Some(-360)));
        assert_eq!(p.runs[0].text, "\u{c}");
        let Block::Table(t) = &d.body[1] else {
            panic!()
        };
        assert!(t.rows[0].cant_split);
    }

    #[test]
    fn footnote_reference_in_run() {
        let x = b"<w:document xmlns:w=\"w\"><w:body><w:p><w:r><w:t>a</w:t></w:r><w:r><w:footnoteReference w:id=\"2\"/></w:r><w:r><w:endnoteReference w:id=\"3\"/></w:r></w:p></w:body></w:document>";
        let d = parse_document_xml(x, "d", &XmlLimits::default()).unwrap();
        let Block::Paragraph(p) = &d.body[0] else {
            panic!()
        };
        assert_eq!(p.runs[0].note_ref, None);
        assert_eq!(
            p.runs[1].note_ref,
            Some(NoteRef {
                id: 2,
                endnote: false
            })
        );
        assert_eq!(
            p.runs[2].note_ref,
            Some(NoteRef {
                id: 3,
                endnote: true
            })
        );
    }

    #[test]
    fn section_vertical_distances_and_paragraph_images() {
        let x = b"<w:document xmlns:w=\"w\" xmlns:wp=\"wp\"><w:body><w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"12700\" cy=\"25400\"/></wp:inline></w:drawing></w:r></w:p><w:sectPr><w:pgMar w:top=\"1\" w:right=\"2\" w:bottom=\"3\" w:left=\"4\" w:header=\"500\" w:footer=\"600\"/><w:textDirection w:val=\"tbRl\"/></w:sectPr></w:body></w:document>";
        let d = parse_document_xml(x, "d", &XmlLimits::default()).unwrap();
        let s = &d.sections[0];
        assert!(s.vertical);
        assert_eq!(
            (s.header_distance, s.footer_distance),
            (Some(500), Some(600))
        );
        let Block::Paragraph(p) = &d.body[0] else {
            panic!()
        };
        assert_eq!(p.images, vec![0]);
        assert_eq!(d.images[0].size, Some((12700, 25400)));
    }

    #[test]
    fn a_table_keeps_its_place_row_height_valign_and_style_colours() {
        let x = "<w:document xmlns:w=\"w\"><w:body><w:tbl><w:tblPr><w:tblStyle w:val=\"T\"/><w:jc w:val=\"center\"/></w:tblPr><w:tr><w:trPr><w:trHeight w:val=\"800\" w:hRule=\"exact\"/></w:trPr><w:tc><w:tcPr><w:vAlign w:val=\"bottom\"/></w:tcPr><w:p/></w:tc></w:tr><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl></w:body></w:document>";
        let styles = "<w:styles xmlns:w=\"w\"><w:style w:type=\"table\" w:styleId=\"T\"><w:tcPr><w:shd w:fill=\"EEEEEE\"/></w:tcPr><w:tblStylePr w:type=\"firstRow\"><w:rPr><w:b/><w:color w:val=\"FFFFFF\"/></w:rPr><w:tcPr><w:shd w:fill=\"4472C4\"/></w:tcPr></w:tblStylePr></w:style></w:styles>";
        let mut b = Budget::new(&XmlLimits::default());
        let looks = super::super::styles::parse_table_styles(styles.as_bytes(), &mut b).unwrap();
        let (d, _) =
            parse_document_marks(x.as_bytes(), "d", &mut b, Default::default(), looks).unwrap();
        let Block::Table(t) = &d.body[0] else {
            panic!()
        };
        assert_eq!(t.layout.align, Some(Align::Center));
        assert_eq!(t.rows[0].height, Some((800, true)));
        let head = &t.layout.looks[&(0, 0)];
        assert_eq!(head.fill.as_deref(), Some("4472C4"));
        assert_eq!(head.color.as_deref(), Some("FFFFFF"));
        assert!(head.bold && head.valign == CellVAlign::Bottom);
        assert_eq!(t.layout.looks[&(1, 0)].fill.as_deref(), Some("EEEEEE"));
    }

    #[test]
    fn a_formula_reads_as_the_same_formula() {
        let r = |t: &str| format!("<m:r><m:t>{t}</m:t></m:r>");
        let frac = format!(
            "<m:f><m:num>{}</m:num><m:den>{}</m:den></m:f>",
            r("a+b"),
            r("c")
        );
        let delim = format!("<m:d><m:e>{}</m:e></m:d>", r("x"));
        let sup = format!(
            "<m:sSup><m:e>{}</m:e><m:sup>{}</m:sup></m:sSup>",
            r("y"),
            r("2")
        );
        let x = format!(
            "<w:document xmlns:w=\"w\" xmlns:m=\"m\"><w:body><w:p><m:oMath>{frac}{delim}{sup}</m:oMath></w:p></w:body></w:document>"
        );
        let d = parse_document_xml(x.as_bytes(), "d", &XmlLimits::default()).unwrap();
        let Block::Paragraph(p) = &d.body[0] else {
            panic!()
        };
        let text: String = p.runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(text, "(a+b)/c(x)y^2");
    }

    #[test]
    fn positions_count_chars_across_runs_and_revisions() {
        let x = "<w:document xmlns:w=\"w\"><w:body><w:p><w:r><w:t>あい</w:t></w:r><w:commentRangeStart w:id=\"0\"/><w:ins w:id=\"1\"><w:r><w:t>うえ</w:t></w:r><w:r><w:rPr><w:rPrChange w:id=\"2\"/></w:rPr><w:t>お</w:t></w:r></w:ins><w:del w:id=\"3\"><w:r><w:delText>x</w:delText></w:r></w:del><w:commentRangeEnd w:id=\"0\"/></w:p></w:body></w:document>";
        let lim = XmlLimits::default();
        let (d, marks) = parse_document_marks(
            x.as_bytes(),
            "d",
            &mut Budget::new(&lim),
            Default::default(),
            Default::default(),
        )
        .unwrap();
        let Block::Paragraph(p) = &d.body[0] else {
            panic!()
        };
        let got: Vec<_> = p
            .revisions
            .iter()
            .map(|r| (r.id, r.start, r.end, r.text.as_str()))
            .collect();
        assert_eq!(got, [(2, 4, 5, ""), (1, 2, 5, "うえお"), (3, 5, 5, "x")]);
        assert_eq!(marks, [(0, true, 0, 2), (0, false, 0, 5)]);
    }

    #[test]
    fn hanging_min_does_not_overflow() {
        let x = b"<w:document xmlns:w=\"w\"><w:body><w:p><w:pPr><w:ind w:hanging=\"-2147483648\"/></w:pPr></w:p></w:body></w:document>";
        let d = parse_document_xml(x, "d", &XmlLimits::default()).unwrap();
        let Block::Paragraph(p) = &d.body[0] else {
            panic!()
        };
        assert_eq!(p.props.first_line, None);
    }

    /// 中の文字を写す要素（ins・del・fldSimple）の入れ子は8段まで（写しは最大8倍）。
    #[test]
    fn copying_wrappers_nest_limit_exact_and_over() {
        for (tag, t) in [("ins", "t"), ("del", "delText"), ("fldSimple", "t")] {
            let doc = |n: usize| {
                format!(
                    "<w:document xmlns:w=\"w\"><w:body><w:p>{}<w:r><w:{t}>あ</w:{t}></w:r>{}</w:p></w:body></w:document>",
                    format!("<w:{tag}>").repeat(n),
                    format!("</w:{tag}>").repeat(n),
                )
            };
            let lim = XmlLimits::default();
            let d = parse_document_xml(doc(8).as_bytes(), "d", &lim).unwrap();
            let Block::Paragraph(p) = &d.body[0] else {
                panic!()
            };
            let copies: Vec<&str> = if tag == "fldSimple" {
                p.fields.iter().map(|f| f.cached.as_str()).collect()
            } else {
                p.revisions.iter().map(|r| r.text.as_str()).collect()
            };
            assert_eq!(copies, ["あ"; 8], "{tag}");
            assert!(matches!(
                parse_document_xml(doc(9).as_bytes(), "d", &lim),
                Err(LoadError::TooComplex)
            ));
        }
    }

    #[test]
    fn runs_and_text() {
        let x = b"<w:document xmlns:w=\"w\"><w:body><w:p><w:pPr><w:pStyle w:val=\"H1\"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>a&amp;b</w:t><w:tab/></w:r></w:p><w:tbl/></w:body></w:document>";
        let d = parse_document_xml(x, "d", &XmlLimits::default()).unwrap();
        assert_eq!(d.body.len(), 2);
        let Block::Paragraph(p) = &d.body[0] else {
            panic!()
        };
        assert_eq!(p.style_id.as_deref(), Some("H1"));
        assert_eq!(p.runs[0].text, "a&b\t");
        assert!(p.runs[0].bold);
        assert!(matches!(d.body[1], Block::Table(_)));
    }
}

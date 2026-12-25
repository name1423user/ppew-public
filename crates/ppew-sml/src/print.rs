//! 印刷設定の取得。IronCalc は pageSetup を読まないので、元の XML から読む（保存は元の XML のまま）。

use crate::Workbook;
use quick_xml::Reader;
use quick_xml::events::Event;
use std::collections::BTreeSet;

/// シートの印刷設定（ヘッダー・フッターは取らない）。
#[derive(Debug, Clone, PartialEq)]
pub struct PrintSetupInfo {
    /// xlsx の paperSize 番号（無ければ None）。
    pub paper: Option<u32>,
    pub landscape: bool,
    /// 左・上・右・下（インチ）。
    pub margins_in: [f64; 4],
    pub scale_pct: Option<u32>,
    /// `<pageSetUpPr fitToPage="1"/>` のとき、幅・高さの指定を見る。
    pub fit_to_width: bool,
    pub fit_to_height: Option<u32>,
    /// 0 始まりの (r0, c0, r1, c1)。
    pub print_area: Option<(u32, u32, u32, u32)>,
    /// `<sheetPr><pageSetUpPr fitToPage="1"/>` が立っているか。Excel は立っていれば `scale` を使わず
    /// 幅・高さのページ数に合わせる（fitToWidth・fitToHeight がともに 0 ＝自動でも `scale` は使わない）。
    pub fit_to_page: bool,
    /// fitToPage のときの横のページ数（fitToWidth。属性が無ければ 1、0 ＝自動は None）。
    /// `fit_to_width` は `fit_to_width_pages.is_some()` と同じ。
    pub fit_to_width_pages: Option<u32>,
    /// 手動の改ページ（`<rowBreaks><brk id man="1"/>`）。値は brk の id ＝改ページの後の最初の行
    /// （0 始まり。Excel で 6 行目の上に入れた改ページは id="5"）。昇順・重複なし。
    /// man の無い（自動の）改ページは Excel が印刷のたびに計算し直すので入れない。id が 0・
    /// 数でない・行の範囲外のものは捨て、1 シートの行・列それぞれ 1,026 個（Excel の上限）までで打ち切る。
    pub row_breaks: Vec<u32>,
    /// 手動の改ページ（`<colBreaks>`）。値は改ページの後の最初の列（0 始まり）。扱いは `row_breaks` と同じ。
    pub col_breaks: Vec<u32>,
    /// 各ページの上に繰り返す見出しの行（`_xlnm.Print_Titles`。0 始まり・両端を含む）。
    pub title_rows: Option<(u32, u32)>,
    /// 開いた後に用紙・向き・拡大縮小を変えた（保存でシートの XML を書き換える）。
    pub page_edited: bool,
    /// 開いた後に印刷範囲を変えた（保存で `_xlnm.Print_Area` を書き換える）。
    pub area_edited: bool,
}

/// 1 シートの行・列それぞれの手動の改ページの上限（Excel の仕様の上限 1,026 と同じ）。
/// 壊れた・巨大な brk の並びでもこれ以上は持たない。
pub(crate) const MAX_PAGE_BREAKS: usize = 1026;

impl Default for PrintSetupInfo {
    fn default() -> Self {
        Self {
            paper: None,
            landscape: false,
            margins_in: [0.7, 0.75, 0.7, 0.75],
            scale_pct: None,
            fit_to_width: false,
            fit_to_height: None,
            print_area: None,
            fit_to_page: false,
            fit_to_width_pages: None,
            row_breaks: Vec::new(),
            col_breaks: Vec::new(),
            title_rows: None,
            page_edited: false,
            area_edited: false,
        }
    }
}

impl Workbook {
    /// シートの印刷設定。範囲外のシート・設定なしは既定。
    pub fn print_setup(&self, sheet: u32) -> PrintSetupInfo {
        self.prints.get(sheet as usize).cloned().unwrap_or_default()
    }

    /// 読み込み時に、各シートの XML と workbook.xml の印刷範囲を控える。
    pub(crate) fn read_print_setups(&mut self, pkg: &ppew_core::package::Package) {
        let Ok(book) = crate::save::book_sheet_paths(pkg) else {
            return;
        };
        self.prints = book
            .iter()
            .flatten()
            .map(|p| {
                pkg.read_xml_part(p)
                    .map_or_else(|_| Default::default(), |b| parse_sheet(&b))
            })
            .collect();
        if let Ok(b) = pkg.read_xml_part("/xl/workbook.xml") {
            for (i, a) in print_names(&b, "_xlnm.Print_Titles", parse_title_rows) {
                if book.get(i).is_some_and(Option::is_some)
                    && let Some(p) = self.prints.get_mut(book.iter().take(i).flatten().count())
                {
                    p.title_rows = Some(a);
                }
            }
            for (i, a) in print_names(&b, "_xlnm.Print_Area", parse_range) {
                // localSheetId は <sheets> の並び（グラフシートも数える）。ワークシートの番号に直す
                if book.get(i).is_some_and(Option::is_some)
                    && let Some(p) = self.prints.get_mut(book.iter().take(i).flatten().count())
                {
                    p.print_area = Some(a);
                }
            }
        }
    }
}

/// 部品の中に `word` の字があるか。要素名は文字参照で書けないので、無ければその要素は無い
/// （XML を全部たどらずに飛ばすため）。UTF-8 でなければ「ある」として読む側に任せる。
pub(crate) fn mentions(xml: &[u8], word: &str) -> bool {
    std::str::from_utf8(xml).map_or(true, |s| s.contains(word))
}

pub(crate) type Attrs = Vec<(String, String)>;

pub(crate) fn attrs(e: &quick_xml::events::BytesStart) -> Attrs {
    e.attributes()
        .flatten()
        .filter_map(|a| {
            let k = String::from_utf8_lossy(a.key.local_name().as_ref()).into_owned();
            let v = a
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()?
                .into_owned();
            Some((k, v))
        })
        .collect()
}

pub(crate) fn get<'a>(a: &'a Attrs, k: &str) -> Option<&'a str> {
    a.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
}

fn num<T: std::str::FromStr>(a: &Attrs, k: &str) -> Option<T> {
    get(a, k).and_then(|v| v.parse().ok())
}

/// シートの XML から読む。
fn parse_sheet(xml: &[u8]) -> PrintSetupInfo {
    let mut p = PrintSetupInfo::default();
    let mut fit_page = false;
    let (mut fw, mut fh) = (1u32, 1u32);
    // いま中にいる改ページの並び（true ＝行、false ＝列）と、集めた id
    let mut in_breaks: Option<bool> = None;
    let (mut rows, mut cols) = (BTreeSet::new(), BTreeSet::new());
    let mut r = Reader::from_reader(xml);
    let mut buf = Vec::new();
    while let Ok(ev) = r.read_event_into(&mut buf) {
        // 空の `<rowBreaks/>` は中身が無いので、並びの中に入ったことにしない
        let is_start = matches!(ev, Event::Start(_));
        match ev {
            Event::Start(e) | Event::Empty(e) => {
                // 属性は使う要素だけ読む（全部の `<c>` で読むと大きい表を開くのが遅い）
                let a = match e.local_name().as_ref() {
                    b"pageSetUpPr" | b"pageSetup" | b"pageMargins" | b"brk" => attrs(&e),
                    _ => Vec::new(),
                };
                match e.local_name().as_ref() {
                    b"pageSetUpPr" => fit_page = matches!(get(&a, "fitToPage"), Some("1" | "true")),
                    b"pageSetup" => {
                        p.paper = num(&a, "paperSize");
                        p.landscape = get(&a, "orientation") == Some("landscape");
                        p.scale_pct = num(&a, "scale");
                        fw = num(&a, "fitToWidth").unwrap_or(1);
                        fh = num(&a, "fitToHeight").unwrap_or(1);
                    }
                    b"pageMargins" => {
                        for (i, k) in ["left", "top", "right", "bottom"].iter().enumerate() {
                            if let Some(v) = num(&a, k) {
                                p.margins_in[i] = v;
                            }
                        }
                    }
                    b"rowBreaks" | b"colBreaks" if is_start => {
                        in_breaks = Some(e.local_name().as_ref() == b"rowBreaks");
                    }
                    b"brk" if matches!(get(&a, "man"), Some("1" | "true")) => {
                        let (set, last) = match in_breaks {
                            Some(true) => (&mut rows, 1_048_575),
                            _ => (&mut cols, 16_383),
                        };
                        if let Some(id) = num::<u32>(&a, "id").filter(|i| (1..=last).contains(i))
                            && in_breaks.is_some()
                            && set.len() < MAX_PAGE_BREAKS
                        {
                            set.insert(id);
                        }
                    }
                    _ => {}
                }
            }
            Event::End(e) if matches!(e.local_name().as_ref(), b"rowBreaks" | b"colBreaks") => {
                in_breaks = None;
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    p.fit_to_page = fit_page;
    // 0 は「自動」。
    if fit_page {
        p.fit_to_width_pages = (fw != 0).then_some(fw);
        p.fit_to_width = fw != 0;
        p.fit_to_height = (fh != 0).then_some(fh);
    }
    p.row_breaks = rows.into_iter().collect();
    p.col_breaks = cols.into_iter().collect();
    p
}

/// workbook.xml の `name` の定義（localSheetId → `parse` した値）。
fn print_names<T>(xml: &[u8], name: &str, parse: fn(&str) -> Option<T>) -> Vec<(usize, T)> {
    let mut out = Vec::new();
    let mut r = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut cur: Option<usize> = None;
    while let Ok(ev) = r.read_event_into(&mut buf) {
        match ev {
            Event::Start(e) if e.local_name().as_ref() == b"definedName" => {
                let a = attrs(&e);
                cur = if get(&a, "name") == Some(name) {
                    num(&a, "localSheetId")
                } else {
                    None
                };
            }
            Event::Text(t) => {
                if let (Some(i), Ok(s)) = (cur, t.decode())
                    && let Some(rng) = parse(&s)
                {
                    out.push((i, rng));
                }
            }
            Event::End(_) => cur = None,
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

/// `Sheet1!$A:$B,Sheet1!$1:$2` の行の指定（0 始まり）。列の指定は読まない。
fn parse_title_rows(s: &str) -> Option<(u32, u32)> {
    s.split(',').find_map(|part| {
        let (a, b) = part.rsplit('!').next()?.split_once(':')?;
        let row = |v: &str| {
            v.trim_start_matches('$')
                .parse::<u32>()
                .ok()?
                .checked_sub(1)
        };
        let (a, b) = (row(a)?, row(b)?);
        Some((a.min(b), a.max(b)))
    })
}

fn parse_cell(s: &str) -> Option<(u32, u32)> {
    let s = s.replace('$', "");
    let n = s.bytes().take_while(u8::is_ascii_alphabetic).count();
    let col = s[..n].bytes().fold(0u32, |a, b| {
        a.saturating_mul(26)
            .saturating_add((b.to_ascii_uppercase() - b'A' + 1) as u32)
    });
    let row: u32 = s[n..].parse().ok()?;
    (col > 0 && row > 0).then(|| (row - 1, col - 1))
}

/// `Sheet1!$B$2:$D$10`（複数範囲は最初だけ）。行・列まるごとは None。
pub(crate) fn parse_range(s: &str) -> Option<(u32, u32, u32, u32)> {
    let first = s.split(',').next()?;
    let body = first.rsplit('!').next()?;
    let (a, b) = body.split_once(':').unwrap_or((body, body));
    let (r0, c0) = parse_cell(a)?;
    let (r1, c1) = parse_cell(b)?;
    Some((r0.min(r1), c0.min(c1), r0.max(r1), c0.max(c1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn print_area_ends_with_defined_name() {
        let xml = br#"<workbook><definedNames><definedName name="_xlnm.Print_Area" localSheetId="0">Sheet1!$B$2:$D$10</definedName></definedNames><x>C3</x></workbook>"#;
        assert_eq!(
            print_names(xml, "_xlnm.Print_Area", parse_range),
            vec![(0, (1, 1, 9, 3))]
        );
    }

    #[test]
    fn print_area_only_from_defined_name() {
        let xml = br#"<workbook><other name="_xlnm.Print_Area" localSheetId="0">A1:B2</other></workbook>"#;
        assert_eq!(print_names(xml, "_xlnm.Print_Area", parse_range), vec![]);
    }

    #[test]
    fn whole_rows_and_row_zero_are_not_cells() {
        assert_eq!(parse_range("Sheet1!$1:$3"), None);
        assert_eq!(parse_range("Sheet1!$A:$C"), None);
        assert_eq!(parse_cell("A0"), None);
        assert_eq!(parse_cell("A1"), Some((0, 0)));
    }

    fn sheet(body: &str) -> PrintSetupInfo {
        parse_sheet(format!("<worksheet>{body}</worksheet>").as_bytes())
    }

    fn brks(ids: impl Iterator<Item = u32>) -> String {
        ids.map(|i| format!(r#"<brk id="{i}" man="1"/>"#)).collect()
    }

    #[test]
    fn manual_breaks_only_sorted_and_deduped() {
        let p = sheet(
            r#"<rowBreaks count="4" manualBreakCount="3"><brk id="10" max="16383" man="1"/><brk id="5" max="16383" man="1"/><brk id="20" max="16383"/><brk id="5" man="true"/><brk id="7" man="0"/></rowBreaks><colBreaks count="1"><brk id="3" max="1048575" man="1"/></colBreaks>"#,
        );
        assert_eq!(p.row_breaks, vec![5, 10]);
        assert_eq!(p.col_breaks, vec![3]);
    }

    /// SH-M5-1m-h: 並びの終わりのタグでだけ並びを抜ける（中の `</brk>` では抜けず、後ろの brk は数えない）。
    #[test]
    fn breaks_end_only_at_the_list_end_tag() {
        let p = sheet(
            r#"<rowBreaks><brk id="2" man="1"></brk><brk id="5" man="1"/></rowBreaks><x><brk id="3" man="1"/></x>"#,
        );
        assert_eq!((p.row_breaks, p.col_breaks), (vec![2, 5], vec![]));
    }

    #[test]
    fn no_breaks_is_empty() {
        let p = sheet(r#"<rowBreaks/><brk id="4" man="1"/><colBreaks count="0"/>"#);
        assert_eq!((p.row_breaks, p.col_breaks), (vec![], vec![]));
    }

    #[test]
    fn broken_break_ids_are_dropped() {
        let p = sheet(
            r#"<rowBreaks><brk id="abc" man="1"/><brk id="-1" man="1"/><brk id="0" man="1"/><brk man="1"/><brk id="1048575" man="1"/><brk id="1048576" man="1"/><brk id="99999999999" man="1"/></rowBreaks><colBreaks><brk id="16383" man="1"/><brk id="16384" man="1"/></colBreaks>"#,
        );
        assert_eq!(p.row_breaks, vec![1_048_575]);
        assert_eq!(p.col_breaks, vec![16_383]);
    }

    #[test]
    fn break_limit_exact_and_one_over() {
        let n = MAX_PAGE_BREAKS as u32;
        let exact = sheet(&format!("<rowBreaks>{}</rowBreaks>", brks(1..=n)));
        assert_eq!(exact.row_breaks, (1..=n).collect::<Vec<_>>());
        let over = sheet(&format!(
            "<rowBreaks>{}</rowBreaks><colBreaks>{}</colBreaks>",
            brks(1..=n + 1),
            brks(1..=n + 1)
        ));
        assert_eq!(over.row_breaks, (1..=n).collect::<Vec<_>>());
        assert_eq!(over.col_breaks, (1..=n).collect::<Vec<_>>());
        // 重複は数えない
        let dup = sheet(&format!(
            "<rowBreaks>{}{}</rowBreaks>",
            brks(std::iter::repeat_n(1, 5000)),
            brks(2..=n + 1)
        ));
        assert_eq!(dup.row_breaks, (1..=n).collect::<Vec<_>>());
    }

    #[test]
    fn fit_to_page_flags() {
        let auto = sheet(
            r#"<sheetPr><pageSetUpPr fitToPage="1"/></sheetPr><pageSetup scale="50" fitToWidth="0" fitToHeight="0"/>"#,
        );
        assert!(auto.fit_to_page);
        assert_eq!(
            (
                auto.fit_to_width,
                auto.fit_to_width_pages,
                auto.fit_to_height
            ),
            (false, None, None)
        );
        let pages = sheet(
            r#"<sheetPr><pageSetUpPr fitToPage="true"/></sheetPr><pageSetup fitToWidth="2" fitToHeight="3"/>"#,
        );
        assert!(pages.fit_to_page && pages.fit_to_width);
        assert_eq!(
            (pages.fit_to_width_pages, pages.fit_to_height),
            (Some(2), Some(3))
        );
        // 属性が無ければ 1×1
        let dflt = sheet(r#"<sheetPr><pageSetUpPr fitToPage="1"/></sheetPr><pageSetup/>"#);
        assert_eq!(
            (dflt.fit_to_width_pages, dflt.fit_to_height),
            (Some(1), Some(1))
        );
        // fitToPage が無ければ fitToWidth は見ない
        let off = sheet(r#"<pageSetup scale="50" fitToWidth="2" fitToHeight="3"/>"#);
        assert!(!off.fit_to_page);
        assert_eq!(
            (off.fit_to_width_pages, off.fit_to_height, off.scale_pct),
            (None, None, Some(50))
        );
        // 壊れた値は既定の 1
        let bad = sheet(
            r#"<sheetPr><pageSetUpPr fitToPage="1"/></sheetPr><pageSetup fitToWidth="-2" fitToHeight="x"/>"#,
        );
        assert_eq!(
            (bad.fit_to_width_pages, bad.fit_to_height),
            (Some(1), Some(1))
        );
    }

    #[test]
    fn print_titles_rows_are_read() {
        assert_eq!(parse_title_rows("'表 1'!$1:$2"), Some((0, 1)));
        assert_eq!(parse_title_rows("S!$A:$B,S!$3:$3"), Some((2, 2)));
        assert_eq!(parse_title_rows("S!$A:$B"), None);
        assert_eq!(parse_title_rows("S!$0:$1"), None);
    }
}

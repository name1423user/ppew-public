//! IronCalc に渡す前の検査。IronCalc（ironcalc-0.9.1 import/）が読む部品を、IronCalc と同じ
//! 解決規則（固定の名前・関係の Target の `/` 外し・`xl/` 付け）で全部見る。資料の文字列は持ち出さない。

use crate::OpenError;
use ppew_core::package::{Package, normalize_part_name, part_key};
use quick_xml::events::Event;
use quick_xml::name::{Namespace, ResolveResult};
use quick_xml::{NsReader, Reader};
use std::collections::{HashMap, HashSet};

/// 行・列は SPEC の上限（Excel と同じ）。セルと数式は IronCalc のメモリ・再帰を守るための上限。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmlLimits {
    pub max_rows: u64,
    pub max_cols: u64,
    /// 全シートの `<c>`・配列数式の範囲・結合の範囲の面積の合計と、sharedStrings の `<si>` の数、
    /// それぞれの上限。シート数×名前の定義の数の上限も兼ねる。
    pub max_cells: u64,
    /// 数式の文字数（Excel は 8192）。
    pub max_formula_len: usize,
    /// 括弧の入れ子の深さ（Excel は 64）。
    pub max_formula_depth: usize,
    /// 1つの数式の演算子（`+ - * / ^ & = < > %`。単項も比較の2文字も1つずつ）の数。IronCalc は
    /// 演算子の並びを左に深い木にし、計算・文字列化・捨てるときに再帰で降りる。1つの段で debug の
    /// 約 6.5KB のスタックを使う（8MB で約 1,250 段であふれた）。4,095 は長さの上限 8,192 文字で
    /// `=1+1+…` を書ききれる数（Excel で開ける式は開ける）で、`calc_stack`（64MB）なら debug でも
    /// 2 倍の余裕がある。
    pub max_formula_ops: usize,
    /// workbook.xml の `<sheet>`（グラフシートも数える）の数。IronCalc はシートごとに全シートの
    /// 名前を写す（シート数の2乗）ので、ふつうの表が届かない 1024 で切る。
    pub max_sheets: usize,
    /// XML の要素の入れ子の深さ。IronCalc の XML の木は再帰で捨てるので、深いとスタックが
    /// あふれる（catch_unwind で拾えない）。Office の XML は 30 段ほどなので余裕を見て 256。
    pub max_xml_depth: usize,
    /// 1つのシートの `<mergeCell>` の数。IronCalc は結合を1つ読むたびに読んだ全部と重なりを比べる
    /// （import/worksheets.rs load_merge_cells。件数の2乗）。
    pub max_merges: usize,
    /// 各シートの `<mergeCell>` の数の2乗の、全シートの合計（上の2乗の比べる回数を本全体で抑える。
    /// 既定の 20 億では1シートあたり実質 44,721 まで）。
    pub max_merge_work: u64,
    /// IronCalc がハイパーリンクを写すセルの数の全シートの合計（1セル1項目の表を作る）。
    pub max_link_cells: u64,
    /// IronCalc が写すバイトの上限。シートごとに全シートの名前と名前の定義（名前と数式）を写す分
    /// （シートの数倍）と、ハイパーリンクを範囲の1セルずつに写す分（全シートの合計。関係の Target は
    /// そのシートのハイパーリンクの関係の最長で数える）を、それぞれ比べる。
    pub max_copy_bytes: u64,
    /// 条件付き書式の規則（`cfRule`）ごとの範囲（sqref）の面積の、全シートの合計。IronCalc は
    /// `evaluate()` のたびに全規則を範囲の1セルずつ評価する（ironcalc_base conditional_formatting.rs
    /// evaluate_conditional_formatting・evaluation.rs:533）。1億は列全体（約 105 万）を 95 本ほど。
    pub max_cf_cells: u64,
    /// 本1冊で読むグラフ（drawing のアンカー）の数。超えた分は読まずに警告を出す（ファイルには残る）。
    /// グラフは部品名ごとに1回だけ読むが、アンカーごとに中身を写すので数で抑える。
    pub max_charts: usize,
    /// アンカーごとに写すグラフの中身（点 16 バイト・文字・参照の文字）の見積もりの全部の合計。
    /// 超えたグラフは読まずに「壊れたグラフ」の枠にする。1つのグラフは点 100 万（D-092、約 16MB）まで
    /// なので、256MB はその上限のグラフを 16 個写せる量（普通のグラフは数 KB）。
    pub max_chart_bytes: u64,
    /// IronCalc が名前の定義を探して小文字にするバイトの見積もりの上限。数式の識別子1つごとに全部の
    /// 名前を `to_lowercase` で比べる（ironcalc_base parser/mod.rs get_defined_name）ので、
    /// 識別子の（バイト＋1）の合計×名前の数＋識別子の数×名前の（バイト＋1）の合計で数える。
    pub max_name_work: u64,
    /// workbook.xml の `<definedName>` の数。
    pub max_names: usize,
    /// IronCalc の XML の木（`XmlNode::parse`。styles・sharedStrings・theme・docProps・コメント・表ほか、
    /// 予算なしで木を作る）の見積もりの、部品ごとの上限（バイト）。要素・属性の構造体の大きさ＋名前・値・
    /// 文字の長さで数える（ppew-ooxml の xml.rs と同じ考え）。部品は 64MB まで読むので、256MB は
    /// 木1本が 64MB＋256MB 程度に収まる量。
    pub max_tree_bytes: u64,
}

impl Default for SmlLimits {
    fn default() -> Self {
        SmlLimits {
            max_rows: 1_048_576,
            max_cols: 16_384,
            max_cells: 10_000_000,
            max_formula_len: 8192,
            max_formula_depth: 64,
            max_formula_ops: 4095,
            max_sheets: 1024,
            max_xml_depth: 256,
            max_merges: 100_000,
            max_merge_work: 2_000_000_000,
            max_link_cells: 1_000_000,
            max_copy_bytes: 256 * 1024 * 1024,
            max_cf_cells: 100_000_000,
            max_charts: 10_000,
            max_chart_bytes: 256 * 1024 * 1024,
            max_name_work: 2_000_000_000,
            max_names: 100_000,
            max_tree_bytes: 256 * 1024 * 1024,
        }
    }
}

/// ハイパーリンクの tooltip・location の文字数の上限。Excel の仕様の値（2,083。出典未確認、記憶による。
/// SH-M5-5s11）。シート名・名前・関係の Target は長さで断らず、写す量の予算だけで見る（SH-M5-5s19）。
const MAX_LINK: usize = 2083;
/// シート名のバイトの上限。IronCalc は数式のセルごとに `シート名!セル` を作り、名前の定義を読み直す
/// たびに全シートの名前を写す（import/sheet_data.rs・mod.rs reparse_formula_hack）。31 字を超える名前も
/// 通すが、写す量が数式の数×名前の長さにならないよう 255 バイトで断る（SH-M5-5s25）。
const MAX_SHEET_NAME_BYTES: usize = 255;
/// IronCalc が1つの `<hyperlink>` を1セルずつに写す範囲の上限（これより広いと左上の1セルだけ。
/// import/worksheets.rs MAX_HYPERLINK_RANGE_CELLS）。
const IC_LINK_RANGE: u64 = 10_000;

const REL_NS: &[u8] = b"http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// 閉じている文字列リテラル `"…"` とシート名 `'…'`（中の `""`・`''` は逃がし）を空白に替えた字の並び。
/// 閉じていない引用符はただの字として残す（後ろを隠さない）。シート名の中の `"` で文字列が始まった
/// ことにしない（`'x"'!A1+((1))` の括弧を見落とさない。SH-M5-5s25）。
fn mask_literals(f: &str) -> Vec<char> {
    let mut c: Vec<char> = f.chars().collect();
    let mut i = 0;
    while i < c.len() {
        let q = c[i];
        if matches!(q, '"' | '\'') {
            let mut j = i + 1;
            while j < c.len() && !(c[j] == q && c.get(j + 1) != Some(&q)) {
                j += if c[j] == q { 2 } else { 1 };
            }
            if j < c.len() {
                c[i..=j].fill(' ');
                i = j;
            }
        }
        i += 1;
    }
    c
}

/// 数式（先頭の `=` は有無どちらでも）の長さ・括弧の入れ子・演算子の数を調べる。文字列リテラルと
/// シート名の中は数えない。演算子は多めに数える（`1E-5` の `-`・`<=` の2文字も数える）。
pub fn check_formula(f: &str, l: &SmlLimits) -> Result<(), OpenError> {
    if f.chars().count() > l.max_formula_len {
        return Err(OpenError::FormulaTooComplex);
    }
    let (mut depth, mut ops) = (0usize, 0usize);
    for ch in mask_literals(f.strip_prefix('=').unwrap_or(f)) {
        if matches!(
            ch,
            '+' | '-' | '*' | '/' | '^' | '&' | '=' | '<' | '>' | '%'
        ) {
            ops += 1;
            if ops > l.max_formula_ops {
                return Err(OpenError::FormulaTooComplex);
            }
        }
        match ch {
            '(' | '{' => {
                depth += 1;
                if depth > l.max_formula_depth {
                    return Err(OpenError::FormulaTooComplex);
                }
            }
            ')' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    Ok(())
}

/// 桁あふれしない 10 進の読み取り（数字以外が混じれば None）。
fn dec(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(s.bytes().fold(0u64, |a, b| {
        a.saturating_mul(10).saturating_add((b - b'0') as u64)
    }))
}

/// `A1` 形式 → (列, 行)。列は A=1。読めなければ None。
fn cell_ref(s: &str) -> Option<(u64, u64)> {
    let s = s.replace('$', "");
    let i = s.find(|c: char| !c.is_ascii_alphabetic())?;
    if i == 0 {
        return None;
    }
    let col = s[..i].bytes().fold(0u64, |a, b| {
        a.saturating_mul(26)
            .saturating_add((b.to_ascii_uppercase() - b'A' + 1) as u64)
    });
    Some((col, dec(&s[i..])?))
}

fn check_pos(col: u64, row: u64, l: &SmlLimits) -> Result<(), OpenError> {
    if row > l.max_rows {
        return Err(OpenError::TooManyRows);
    }
    if col > l.max_cols {
        return Err(OpenError::TooManyCols);
    }
    Ok(())
}

/// 接頭辞の無い属性（IronCalc の `attribute()` と同じく修飾名そのままで比べる）。
fn attr(e: &quick_xml::events::BytesStart, key: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == key)
        .and_then(|a| {
            a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
                .map(|v| v.into_owned())
        })
}

fn xml_err<T>(_: T) -> OpenError {
    OpenError::Xlsx("XML".into())
}

fn broken() -> OpenError {
    OpenError::Xlsx("部品の関係が不正".into())
}

fn too_long() -> OpenError {
    OpenError::Xlsx("名前か文字が長すぎる".into())
}

/// 文字数が `max` を超えたら断る。
fn check_len(s: &str, max: usize) -> Result<(), OpenError> {
    match s.chars().count() > max {
        true => Err(too_long()),
        false => Ok(()),
    }
}

/// XML を1度読み、要素の深さを上限で切りながら事象を渡す。渡す深さは、開始・空・終了タグでは
/// その要素の段、文字ではいちばん内側の開いている要素の段。
/// IronCalc と同じ素の `Reader` で読む（名前空間を解く読み手は IronCalc が出さない誤りで途中で
/// 止まり、その先の深さを見落とすため）。
fn walk(
    xml: &[u8],
    l: &SmlLimits,
    mut f: impl FnMut(&Event, usize) -> Result<(), OpenError>,
) -> Result<(), OpenError> {
    let mut r = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut depth = Depth::default();
    loop {
        let ev = r.read_event_into(&mut buf).map_err(xml_err)?;
        if matches!(ev, Event::Eof) {
            return Ok(());
        }
        let d = depth.enter(&ev, l)?;
        f(&ev, d)?;
        depth.leave(&ev);
        buf.clear();
    }
}

/// IronCalc の `XmlNode` の1要素の固定分（名前・属性・文字・子の 4 本で約 104 バイト）と、
/// 1属性（キーと値の String 2本）の固定分。
const NODE_COST: u64 = 112;
const ATTR_COST: u64 = 48;

/// `walk` の事象1つが IronCalc の木に足す見積もり（要素は固定分＋名前＋属性、文字は長さ）。
fn tree_cost(ev: &Event) -> u64 {
    match ev {
        Event::Start(e) | Event::Empty(e) => {
            let attrs: u64 = e
                .attributes()
                .flatten()
                .map(|a| ATTR_COST + (a.key.as_ref().len() + a.value.len()) as u64)
                .sum();
            NODE_COST + e.name().as_ref().len() as u64 + attrs
        }
        Event::Text(t) => t.len() as u64,
        Event::CData(t) => t.len() as u64,
        _ => 0,
    }
}

/// `walk` に、木の見積もりを部品ごとの上限で切る検査を足す。
fn walk_tree(
    xml: &[u8],
    l: &SmlLimits,
    mut f: impl FnMut(&Event, usize) -> Result<(), OpenError>,
) -> Result<(), OpenError> {
    let mut used = 0u64;
    walk(xml, l, |ev, d| {
        used = used.saturating_add(tree_cost(ev));
        over(used, l.max_tree_bytes)?;
        f(ev, d)
    })
}

/// 要素の段の数え方（walk と scan_book で同じにする）。
#[derive(Default)]
struct Depth(usize);

impl Depth {
    fn enter(&mut self, ev: &Event, l: &SmlLimits) -> Result<usize, OpenError> {
        if matches!(ev, Event::Start(_) | Event::Empty(_)) {
            self.0 += 1;
            if self.0 > l.max_xml_depth {
                return Err(OpenError::XmlTooDeep);
            }
        }
        Ok(self.0)
    }

    fn leave(&mut self, ev: &Event) {
        if matches!(ev, Event::Empty(_) | Event::End(_)) {
            self.0 = self.0.saturating_sub(1);
        }
    }
}

/// 要素の直下の文字（Text・CDATA・実体参照。IronCalc が数式にするもの）を足す。長さは閉じるのを
/// 待たず先に切る（巨大な数式でメモリを使わない）。
fn push_text(s: &mut String, ev: &Event, l: &SmlLimits) -> Result<(), OpenError> {
    push_chars(s, ev)?;
    if s.len() > l.max_formula_len * 4 {
        return Err(OpenError::FormulaTooComplex);
    }
    Ok(())
}

/// 文字の事象（Text・CDATA・実体参照。roxmltree の text() と同じく全部）を `s` に足す。他は何もしない。
fn push_chars(s: &mut String, ev: &Event) -> Result<(), OpenError> {
    match ev {
        Event::Text(t) => s.push_str(&t.decode().map_err(xml_err)?),
        Event::CData(t) => s.push_str(&t.decode().map_err(xml_err)?),
        Event::GeneralRef(g) => s.push(match g.resolve_char_ref().map_err(xml_err)? {
            Some(c) => c,
            // 文字列リテラルの判定と演算子の数に要るものは戻す。他は1文字として数えれば足りる
            None => match g.decode().map_err(xml_err)?.as_ref() {
                "quot" => '"',
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                _ => '?',
            },
        }),
        _ => {}
    }
    Ok(())
}

/// `A1` か `A1:B2` の面積（行・列の上限も見る）。読めない・逆向きなら None。
fn area(r: &str, l: &SmlLimits) -> Result<Option<u64>, OpenError> {
    let mut it = r.split(':');
    let a = it.next().and_then(cell_ref);
    let b = match it.next() {
        Some(p) => cell_ref(p),
        None => a,
    };
    let (Some((c1, r1)), Some((c2, r2)), None) = (a, b, it.next()) else {
        return Ok(None);
    };
    check_pos(c1, r1, l)?;
    check_pos(c2, r2, l)?;
    if c2 < c1 || r2 < r1 {
        return Ok(None);
    }
    Ok(Some((c2 - c1 + 1) * (r2 - r1 + 1)))
}

fn add_cells(cells: &mut u64, n: u64, l: &SmlLimits) -> Result<(), OpenError> {
    *cells = cells.saturating_add(n);
    if *cells > l.max_cells {
        return Err(OpenError::TooManyCells);
    }
    Ok(())
}

/// 数式の識別子（名前の定義を探しうる語）の数と（バイト＋1）の合計。文字列リテラルとシート名の
/// `'…'` の中・数字で始まる語・関数名（`(` が直後）・シート名（`!` が直後）・セル参照は
/// 数えない。多めに数える。
#[derive(Default, Debug, PartialEq, Eq)]
struct Refs {
    n: u64,
    bytes: u64,
}

impl Refs {
    fn add(&mut self, f: &str) {
        let mut it = mask_literals(f).into_iter().peekable();
        while let Some(c) = it.next() {
            if !(c.is_alphanumeric() || matches!(c, '_' | '\\' | '$')) {
                continue;
            }
            let mut word = String::from(c);
            while let Some(&d) = it.peek() {
                if !(d.is_alphanumeric() || matches!(d, '_' | '\\' | '$' | '.')) {
                    break;
                }
                word.push(d);
                it.next();
            }
            // 直後だけ見る（空白を挟むと IronCalc は名前として探しうる）。セル参照は ASCII の大文字だけ
            // （Excel の書く形。小文字の扱いは確かめていないので名前として数える）
            let next = it.peek().copied();
            let is_ref = word
                .bytes()
                .all(|b| b.is_ascii() && !b.is_ascii_lowercase())
                && cell_ref(&word).is_some_and(|(col, row)| {
                    (1..=16_384).contains(&col) && (1..=1_048_576).contains(&row)
                });
            if !(c.is_ascii_digit() || matches!(next, Some('(' | '!')) || is_ref) {
                self.n += 1;
                self.bytes = self.bytes.saturating_add(word.len() as u64 + 1);
            }
        }
    }
}

/// 条件付き書式の sqref（空白区切りの範囲）の面積の合計。IronCalc（conditional_formatting.rs
/// parse_sqref）と同じく逆向きの範囲も並べ直して数える。行・列は上限で切る（安全側に多めに数える）。
fn sq_area(sqref: &str, l: &SmlLimits) -> u64 {
    let mut total = 0u64;
    for part in sqref.split_whitespace() {
        // IronCalc（parse_range_part）と同じく大文字にしてから読む（`ﬄ`→FFL・`ß`→SS・`ı`→I）
        let part = part.to_uppercase();
        let mut it = part.splitn(2, ':');
        let a = it.next().and_then(cell_ref);
        let b = match it.next() {
            Some(p) => cell_ref(p),
            None => a,
        };
        let (Some((c1, r1)), Some((c2, r2))) = (a, b) else {
            continue;
        };
        if c1 == 0 || r1 == 0 || c2 == 0 || r2 == 0 {
            continue;
        }
        let side = |x: u64, y: u64, max: u64| x.min(max).abs_diff(y.min(max)) + 1;
        total =
            total.saturating_add(side(c1, c2, l.max_cols).saturating_mul(side(r1, r2, l.max_rows)));
    }
    total
}

/// 全シートの合計（それぞれ SmlLimits の同名の上限と比べる）。
#[derive(Default)]
struct Totals {
    /// `<c>` の数と配列数式・結合・ハイパーリンクの範囲の面積（max_cells）
    cells: u64,
    /// ハイパーリンクを写すバイト（max_copy_bytes）
    copied: u64,
    /// 条件付き書式の規則×範囲の面積（max_cf_cells）
    cf: u64,
    /// シートごとの結合の数の2乗（max_merge_work）
    merge_work: u64,
    /// ハイパーリンクを写すセル（max_link_cells）
    link_cells: u64,
    /// 数式の識別子（max_name_work）
    refs: Refs,
}

fn over(v: u64, max: u64) -> Result<(), OpenError> {
    match v > max {
        true => Err(OpenError::TooManyCells),
        false => Ok(()),
    }
}

/// 1 シートの XML を走査して `t` に足す。`link_target` はこのシートのハイパーリンクの関係の Target の
/// 最長のバイト数（r:id のあるハイパーリンクはどれを指しても、これ以下を写す）。
fn scan_sheet(
    xml: &[u8],
    l: &SmlLimits,
    t: &mut Totals,
    link_target: u64,
) -> Result<(), OpenError> {
    let Totals {
        cells,
        copied,
        cf,
        merge_work,
        link_cells,
        refs,
    } = t;
    // 開いている `<f>` の段（その直下の文字だけが数式。IronCalc sheet_data.rs の text と同じ）。
    // 入れ子（`<f><f>…</f>…</f>`）は外の文字を見落とすので断る
    let (mut f_at, mut ftext) = (None, String::new());
    // 入力規則の formula1・formula2（保存の挿入削除で解析する）。x14 の中の `xm:f` は `f` で見る
    let (mut v_at, mut vtext) = (None, String::new());
    let mut merges = 0usize;
    // 条件付き書式: いまの範囲の面積・規則の数・x14 の `<xm:sqref>` の段と文字
    // 開いている条件付き書式の段（入れ子は外の規則・範囲の数えを外すので断る）
    let (mut cf_area, mut cf_rules, mut cf_at) = (0u64, 0u64, None);
    let (mut sq_at, mut sqtext) = (None, String::new());
    // 規則の数×面積を足す（x14 は sqref が規則の後に来るので、条件付き書式の終わりか次の始まりで掛ける）
    let mut flush = |area: &mut u64, rules: &mut u64| {
        *cf = cf.saturating_add(area.saturating_mul(*rules));
        (*area, *rules) = (0, 0);
        match *cf > l.max_cf_cells {
            true => Err(OpenError::TooManyCells),
            false => Ok(()),
        }
    };
    walk(xml, l, |ev, d| {
        match ev {
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                b"conditionalFormatting" => {
                    if cf_at.is_some() {
                        return Err(broken());
                    }
                    flush(&mut cf_area, &mut cf_rules)?;
                    cf_area = sq_area(&attr(e, b"sqref").unwrap_or_default(), l);
                    if matches!(ev, Event::Start(_)) {
                        cf_at = Some(d);
                    }
                }
                b"cfRule" if cf_at.is_some() => cf_rules += 1,
                b"sqref" if cf_at.is_some() && matches!(ev, Event::Start(_)) => {
                    if sq_at.is_some() {
                        return Err(broken());
                    }
                    sq_at = Some(d);
                    sqtext.clear();
                }
                b"dimension" => {
                    for p in attr(e, b"ref").unwrap_or_default().split(':') {
                        if let Some((c, rw)) = cell_ref(p) {
                            check_pos(c, rw, l)?;
                        }
                    }
                }
                b"row" => {
                    // 読めない（桁あふれ含む）値は上限超えとして拒否する
                    if let Some(v) = attr(e, b"r") {
                        check_pos(0, dec(&v).unwrap_or(u64::MAX), l)?;
                    }
                }
                b"c" => {
                    add_cells(cells, 1, l)?;
                    if let Some(v) = attr(e, b"r") {
                        let (c, rw) = cell_ref(&v).unwrap_or((u64::MAX, u64::MAX));
                        check_pos(c, rw, l)?;
                    }
                }
                // IronCalc は結合の範囲を1セルずつ回る（worksheets.rs load_sheet）。読めないものは IronCalc も飛ばす
                b"mergeCell" => {
                    merges += 1;
                    if merges > l.max_merges {
                        return Err(OpenError::TooManyCells);
                    }
                    if let Some(n) = area(&attr(e, b"ref").unwrap_or_default(), l)? {
                        add_cells(cells, n, l)?;
                    }
                }
                // IronCalc は範囲の1セルずつに（target#location と tooltip を）写す。広すぎる範囲は左上の
                // 1セルだけ。読めない ref は IronCalc が誤りにする
                b"hyperlink" => {
                    let tip = attr(e, b"tooltip").unwrap_or_default();
                    let loc = attr(e, b"location").unwrap_or_default();
                    check_len(&tip, MAX_LINK)?;
                    check_len(&loc, MAX_LINK)?;
                    let n = match area(&attr(e, b"ref").unwrap_or_default(), l)? {
                        Some(n) if n > IC_LINK_RANGE => 1,
                        Some(n) => n,
                        // 読み方が IronCalc（parse_range）とずれても写す量を見落とさないよう最大で数える
                        None => IC_LINK_RANGE,
                    };
                    add_cells(cells, n, l)?;
                    *link_cells = link_cells.saturating_add(n);
                    over(*link_cells, l.max_link_cells)?;
                    let has_id = e
                        .attributes()
                        .flatten()
                        .any(|a| a.key.local_name().as_ref() == b"id");
                    let one =
                        (tip.len() + loc.len() + 1) as u64 + if has_id { link_target } else { 0 };
                    *copied = copied.saturating_add(n.saturating_mul(one));
                    if *copied > l.max_copy_bytes {
                        return Err(OpenError::TooManyCells);
                    }
                }
                // 条件付き書式の数式（IronCalc は cfRule の formula と cfvo の val を計算する。
                // x14 の `xm:f` は下の `f` で見る）
                b"formula" if matches!(ev, Event::Start(_)) => {
                    if f_at.is_some() {
                        return Err(broken());
                    }
                    f_at = Some(d);
                    ftext.clear();
                }
                b"formula1" | b"formula2" if matches!(ev, Event::Start(_)) => {
                    if v_at.is_some() {
                        return Err(broken());
                    }
                    v_at = Some(d);
                    vtext.clear();
                }
                b"cfvo" if attr(e, b"type").as_deref() == Some("formula") => {
                    let v = attr(e, b"val").unwrap_or_default();
                    check_formula(&v, l)?;
                    refs.add(&v);
                }
                b"f" => {
                    if f_at.is_some() {
                        return Err(broken());
                    }
                    // 配列数式は範囲の全セルを表に入れる（sheet_data.rs の "array"）。中身の無い `<f/>` でも。
                    // 起点のセルは `<c>` でも数えるので2度数える（安全側）
                    if attr(e, b"t").as_deref() == Some("array") {
                        let r = attr(e, b"ref").unwrap_or_default();
                        let n = area(&r, l)?.ok_or_else(|| xml_err(()))?;
                        add_cells(cells, n, l)?;
                    }
                    // 共有数式の `<f t="shared" si="0"/>` などは中身が無い（数式の中に入らない）
                    if matches!(ev, Event::Start(_)) {
                        f_at = Some(d);
                        ftext.clear();
                    }
                }
                _ => {}
            },
            Event::End(_) if f_at == Some(d) => {
                check_formula(&ftext, l)?;
                refs.add(&ftext);
                f_at = None;
            }
            Event::End(_) if v_at == Some(d) => {
                check_formula(&vtext, l)?;
                v_at = None;
            }
            Event::End(_) if sq_at == Some(d) => {
                cf_area = cf_area.saturating_add(sq_area(&sqtext, l));
                sq_at = None;
            }
            Event::End(_) if cf_at == Some(d) => {
                flush(&mut cf_area, &mut cf_rules)?;
                cf_at = None;
            }
            _ if f_at == Some(d) => push_text(&mut ftext, ev, l)?,
            _ if v_at == Some(d) => push_text(&mut vtext, ev, l)?,
            _ if sq_at == Some(d) => push_chars(&mut sqtext, ev)?,
            _ => {}
        }
        Ok(())
    })?;
    flush(&mut cf_area, &mut cf_rules)?;
    *merge_work = merge_work.saturating_add((merges as u64).saturating_mul(merges as u64));
    over(*merge_work, l.max_merge_work)
}

/// sharedStrings の `<si>` を数える。
fn scan_sst(xml: &[u8], l: &SmlLimits) -> Result<(), OpenError> {
    let mut n = 0u64;
    walk_tree(xml, l, |ev, _| {
        if let Event::Start(e) | Event::Empty(e) = ev
            && e.local_name().as_ref() == b"si"
        {
            add_cells(&mut n, 1, l)?;
        }
        Ok(())
    })
}

/// 深さだけを見る（中身を使わない部品）。壊れた XML は通す: IronCalc はテーマ・docProps の
/// 失敗を無視し、壊れたグラフは「壊れたグラフ」として表示する。木はそこまでしか作られない。
fn scan_plain(xml: &[u8], l: &SmlLimits) -> Result<(), OpenError> {
    match walk_tree(xml, l, |_, _| Ok(())) {
        Err(e @ (OpenError::XmlTooDeep | OpenError::TooManyCells)) => Err(e),
        _ => Ok(()),
    }
}

/// 深さだけを見る。IronCalc が木にしない部品（ピボット・その他。ppew-sml が流し読みする）用。
fn scan_depth(xml: &[u8], l: &SmlLimits) -> Result<(), OpenError> {
    match walk(xml, l, |_, _| Ok(())) {
        Err(OpenError::XmlTooDeep) => Err(OpenError::XmlTooDeep),
        _ => Ok(()),
    }
}

/// グラフの部品: 深さに加えて、局所名が `f` の要素（`c:f`・`cx:f` など）の数式の上限を見る。
/// 壊れた XML は scan_plain と同じく通す（読めないグラフは保存でも触らない）。
fn scan_chart(xml: &[u8], l: &SmlLimits) -> Result<(), OpenError> {
    let (mut f_at, mut ftext) = (None, String::new());
    let r = walk(xml, l, |ev, d| {
        match ev {
            Event::Start(e) if e.local_name().as_ref() == b"f" => {
                f_at = Some(d);
                ftext.clear();
            }
            Event::End(_) if f_at == Some(d) => {
                check_formula(&ftext, l)?;
                f_at = None;
            }
            _ if f_at == Some(d) => push_text(&mut ftext, ev, l)?,
            _ => {}
        }
        Ok(())
    });
    match r {
        Err(e @ (OpenError::XmlTooDeep | OpenError::FormulaTooComplex)) => Err(e),
        _ => Ok(()),
    }
}

#[derive(Default, Debug)]
struct BookXml {
    /// `<sheet>` の r:id（並び順）
    sheets: Vec<Option<String>>,
    /// 名前の定義の localSheetId
    names: Vec<Option<String>>,
    /// IronCalc がシートごとに写す名前のバイト（シート名・名前の定義の名前と数式の合計）
    bytes: u64,
    /// 名前の定義の名前の（バイト＋1）の合計（max_name_work）
    name_cost: u64,
    /// 名前の定義の数式の識別子（max_name_work）
    refs: Refs,
}

/// IronCalc（import/workbook.rs）と同じく、どの段の `<sheet>`・`<definedName>` も拾う。
/// 名前の定義の数式は IronCalc が読み直す（mod.rs reparse_formula_hack）ので長さと入れ子を見る。
fn scan_book(xml: &[u8], l: &SmlLimits) -> Result<BookXml, OpenError> {
    let mut b = BookXml::default();
    let BookXml {
        sheets,
        names,
        bytes,
        name_cost,
        refs,
    } = &mut b;
    let (mut n_at, mut ntext) = (None, String::new());
    // r:id に名前空間が要るのでここだけ NsReader。読めなければ断る（素の読み手より厳しいだけ）
    let mut r = NsReader::from_reader(xml);
    let (mut buf, mut depth) = (Vec::new(), Depth::default());
    loop {
        let ev = r.read_event_into(&mut buf).map_err(xml_err)?;
        if matches!(ev, Event::Eof) {
            break;
        }
        let d = depth.enter(&ev, l)?;
        match &ev {
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                b"sheet" => {
                    // r:id は名前空間で引く（IronCalc の attribute_ns と同じ。接頭辞の名前では見ない）。
                    // 局所名が id の属性は1つまで: 保存（save.rs book_sheet_paths）は局所名で引くので、
                    // 2つあると IronCalc と別のシートの部品を指しうる
                    let (mut id, mut ids) = (None, 0);
                    for a in e.attributes() {
                        let a = a.map_err(xml_err)?;
                        if a.key.local_name().as_ref() != b"id" {
                            continue;
                        }
                        ids += 1;
                        if ids > 1 {
                            return Err(broken());
                        }
                        let (ns, _) = r.resolver().resolve_attribute(a.key);
                        if ns == ResolveResult::Bound(Namespace(REL_NS)) {
                            id = a
                                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                                .ok()
                                .map(|v| v.into_owned());
                        }
                    }
                    let name = attr(e, b"name").unwrap_or_default();
                    if name.len() > MAX_SHEET_NAME_BYTES {
                        return Err(too_long());
                    }
                    *bytes += name.len() as u64;
                    sheets.push(id);
                    if sheets.len() > l.max_sheets {
                        return Err(OpenError::TooManySheets);
                    }
                }
                b"definedName" => {
                    // 入れ子は外の数式の文字を消すので断る（空要素でも）
                    if n_at.is_some() {
                        return Err(broken());
                    }
                    let name = attr(e, b"name").unwrap_or_default();
                    *bytes += name.len() as u64;
                    *name_cost = name_cost.saturating_add(name.len() as u64 + 1);
                    names.push(attr(e, b"localSheetId"));
                    if names.len() > l.max_names {
                        return Err(OpenError::TooManySheets);
                    }
                    ntext.clear();
                    if matches!(&ev, Event::Start(_)) {
                        n_at = Some(d);
                    }
                }
                _ => {}
            },
            Event::End(_) if n_at == Some(d) => {
                check_formula(&ntext, l)?;
                refs.add(&ntext);
                *bytes += ntext.len() as u64;
                n_at = None;
            }
            _ if n_at == Some(d) => push_text(&mut ntext, &ev, l)?,
            _ => {}
        }
        depth.leave(&ev);
        buf.clear();
    }
    Ok(b)
}

/// 関係の部品の Relationship の（Id, Type, Target）。Type と Target が無いものは IronCalc が誤りに
/// するので外す。`top` なら根の直下だけ（IronCalc のシートの関係は children()、ブックの関係は descendants()）。
type Rel = (Option<String>, String, String);

fn scan_rels(xml: &[u8], l: &SmlLimits, top: bool) -> Result<Vec<Rel>, OpenError> {
    let mut out = Vec::new();
    walk(xml, l, |ev, d| {
        if let Event::Start(e) | Event::Empty(e) = ev
            && e.local_name().as_ref() == b"Relationship"
            && (!top || d == 2)
            && let (Some(ty), Some(t)) = (attr(e, b"Type"), attr(e, b"Target"))
        {
            out.push((attr(e, b"Id"), ty, t));
        }
        Ok(())
    })?;
    Ok(out)
}

/// ブックの関係（Id → (Type, Target)）。Id の重複は断る（IronCalc は後勝ち）。Id の無いものは
/// IronCalc が誤りにする。
fn book_rels(xml: &[u8], l: &SmlLimits) -> Result<HashMap<String, (String, String)>, OpenError> {
    let mut out = HashMap::new();
    for (id, ty, t) in scan_rels(xml, l, false)? {
        if out.insert(id.ok_or_else(broken)?, (ty, t)).is_some() {
            return Err(broken());
        }
    }
    Ok(out)
}

/// IronCalc の名前（zip の項目名そのまま）→ パッケージの部品名。無ければ None
/// （正規化できない名前の項目は ppew-core が開く時点で断っているので、IronCalc も見つけられない）。
fn ic_part(pkg: &Package, ic: &str) -> Option<String> {
    normalize_part_name(ic).ok().filter(|n| pkg.contains(n))
}

/// 関係の Target → IronCalc の名前（`/` 始まりは外す、それ以外は `xl/` を付ける。`..` は解かない）。
fn ic_target(t: &str) -> String {
    match t.strip_prefix('/') {
        Some(p) => p.to_string(),
        None => format!("xl/{t}"),
    }
}

/// IronCalc の `target.replace_range(..2, v0)`（シートの関係の comments・table）。2 バイト未満や
/// 文字の途中で切れるものは IronCalc が panic するので断る。
fn ic_sheet_target(t: &str, v0: &str) -> Result<String, OpenError> {
    match t.get(2..) {
        Some(rest) => Ok(format!("{v0}{rest}")),
        None => Err(broken()),
    }
}

/// 部品を読む（DTD・64MB は ppew-core の read_xml_part が見る）。見た部品として控える。
fn read(pkg: &Package, name: &str, seen: &mut HashSet<String>) -> Result<Vec<u8>, OpenError> {
    seen.insert(part_key(name));
    pkg.read_xml_part(name).map_err(OpenError::Package)
}

/// 全シートと IronCalc が読む部品を IronCalc に渡す前に検査する。externalLinks は読まない（辿らない）。
pub fn check_package(pkg: &Package, l: &SmlLimits) -> Result<(), OpenError> {
    let mut seen = HashSet::new();
    let need = |ic: &str| ic_part(pkg, ic).ok_or_else(broken);
    let book = read(pkg, &need("xl/workbook.xml")?, &mut seen)?;
    let BookXml {
        sheets,
        names,
        bytes: name_bytes,
        name_cost,
        refs: name_refs,
    } = scan_book(&book, l)?;
    let rels = read(pkg, &need("xl/_rels/workbook.xml.rels")?, &mut seen)?;
    let rels = book_rels(&rels, l)?;

    // IronCalc は localSheetId を全 `<sheet>`（グラフシートも）の番号として引く（範囲外は panic）
    for n in names.iter().flatten() {
        if n.parse::<usize>().map_or(true, |i| i >= sheets.len()) {
            return Err(broken());
        }
    }
    // シートごとに全シートの名前と全部の名前の定義を写す（worksheets.rs load_sheet の parser）
    if (sheets.len() as u64).saturating_mul(names.len() as u64) > l.max_cells {
        return Err(OpenError::TooManySheets);
    }

    let mut totals = Totals::default();
    let mut worksheets = HashSet::new();
    let mut extra = Vec::new();
    for id in &sheets {
        let (ty, t) = id.as_ref().and_then(|i| rels.get(i)).ok_or_else(broken)?;
        if !ty.ends_with("worksheet") {
            continue;
        }
        let ic = ic_target(t);
        let name = need(&ic)?;
        // 同じ部品を2つのシートにすると、検査は1回・IronCalc は2回読む
        if !worksheets.insert(part_key(&name)) {
            return Err(broken());
        }
        // シートの関係（worksheets.rs load_sheet_rels。`/worksheets/` が無いと IronCalc は panic）。
        // ハイパーリンクの Target の長さを使うのでシートより先に読む（IronCalc が写すのは
        // Type が hyperlink で終わる関係だけ。worksheets.rs load_sheet_rels）
        let mut v = ic.split("/worksheets/");
        let (Some(v0), Some(v1)) = (v.next(), v.next()) else {
            return Err(broken());
        };
        let srels = match ic_part(pkg, &format!("{v0}/worksheets/_rels/{v1}.rels")) {
            Some(rname) => scan_rels(&read(pkg, &rname, &mut seen)?, l, true)?,
            None => Vec::new(),
        };
        let link_target = srels
            .iter()
            .filter(|(_, ty, _)| ty.ends_with("hyperlink"))
            .map(|(_, _, t)| t.len() as u64)
            .max()
            .unwrap_or(0);
        scan_sheet(&read(pkg, &name, &mut seen)?, l, &mut totals, link_target)?;
        for (_, ty, t) in srels {
            // コメントの絶対パスは開く前に相対にする（lib.rs relative_comment_targets）
            if ty.ends_with("comments") || ty.ends_with("table") {
                extra.push(match t.strip_prefix('/') {
                    Some(p) => p.to_string(),
                    None => ic_sheet_target(&t, v0)?,
                });
            }
        }
    }
    // IronCalc はワークシートごとに全シートの名前と名前の定義を写す（上の数の積の検査のバイト版）
    if name_bytes.saturating_mul(worksheets.len() as u64) > l.max_copy_bytes {
        return Err(OpenError::TooManySheets);
    }
    // 識別子ごとに全部の名前と比べる（get_defined_name）。名前の定義の数式も同じ parser で読む
    let (n, ib) = (
        totals.refs.n.saturating_add(name_refs.n),
        totals.refs.bytes.saturating_add(name_refs.bytes),
    );
    let work = ib
        .saturating_mul(names.len() as u64)
        .saturating_add(n.saturating_mul(name_cost));
    if work > l.max_name_work {
        return Err(OpenError::TooManySheets);
    }
    if !names.is_empty() && worksheets.is_empty() {
        // 名前の定義の読み直しが先頭のワークシートを引く（mod.rs reparse_formula_hack）
        return Err(broken());
    }
    if let Some(n) = ic_part(pkg, "xl/sharedStrings.xml") {
        scan_sst(&read(pkg, &n, &mut seen)?, l)?;
    }
    // テーマ（関係の順は HashMap 次第なので全部）、固定の名前の部品、シートの関係の先
    extra.extend(
        rels.values()
            .filter(|(ty, _)| ty.ends_with("/theme"))
            .map(|(_, t)| ic_target(t)),
    );
    extra.extend(["xl/styles.xml", "docProps/core.xml", "docProps/app.xml"].map(String::from));
    for ic in extra {
        if let Some(n) = ic_part(pkg, &ic)
            && !seen.contains(&part_key(&n))
        {
            scan_plain(&read(pkg, &n, &mut seen)?, l)?;
        }
    }
    // 残りの XML 部品も DTD・大きさ・深さを見る（ppew-sml 自身もグラフ・ピボットなどを読む）
    let rest: Vec<String> = pkg
        .part_names()
        .filter(|n| {
            let k = part_key(n);
            (k.ends_with(".xml") || k.ends_with(".rels")) && !seen.contains(&k)
        })
        .map(str::to_string)
        .collect();
    for n in rest {
        let x = read(pkg, &n, &mut seen)?;
        // グラフの `c:f` は行・列の挿入削除の保存で IronCalc が解析する（struct_save.rs patch_charts）
        if part_key(&n).contains("/charts/") {
            scan_chart(&x, l)?;
        } else {
            scan_depth(&x, l)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lim(len: usize, depth: usize) -> SmlLimits {
        SmlLimits {
            max_formula_len: len,
            max_formula_depth: depth,
            ..SmlLimits::default()
        }
    }

    fn scan(xml: &str, l: &SmlLimits) -> Result<u64, OpenError> {
        let mut t = Totals::default();
        scan_sheet(xml.as_bytes(), l, &mut t, 0).map(|_| t.cells)
    }

    #[test]
    fn brackets_inside_string_literal_are_not_counted() {
        let l = lim(100, 1);
        assert!(matches!(
            check_formula("=(\")\"&(1))", &l),
            Err(OpenError::FormulaTooComplex)
        ));
        assert!(check_formula("=(1)+(1)", &l).is_ok());
        assert!(check_formula("=\"((\"", &l).is_ok());
    }

    #[test]
    fn dec_rejects_empty_and_non_digits() {
        assert_eq!(dec(""), None);
        assert_eq!(dec("1a"), None);
        assert_eq!(dec("12"), Some(12));
    }

    #[test]
    fn values_outside_formula_are_not_measured() {
        let xml = r#"<sheetData><row r="1"><c r="A1"><v>123456</v></c></row></sheetData>"#;
        assert_eq!(scan(xml, &lim(1, 64)).ok(), Some(1));
    }

    #[test]
    fn empty_elements_other_than_f_are_checked() {
        let l = SmlLimits::default();
        let xml = r#"<sheetData><row r="1"><c r="A1"/><c r="B1" s="1"/></row></sheetData>"#;
        assert_eq!(scan(xml, &l).ok(), Some(2));
        let wide = r#"<dimension ref="A1:XFE1"/>"#;
        assert!(matches!(scan(wide, &l), Err(OpenError::TooManyCols)));
    }

    #[test]
    fn shared_formula_reference_does_not_swallow_values() {
        // フィルダウンした数式（`<f t="shared" si="0"/>`）の後の値が数式に混ざらない
        let mut xml = String::from(
            r#"<sheetData><row r="1"><c r="A1"><f t="shared" ref="A1:A50" si="0">1+1</f><v>2</v></c>"#,
        );
        for r in 2..=50 {
            xml.push_str(&format!(
                r#"<c r="A{r}"><f t="shared" si="0"/><v>123456789</v></c>"#
            ));
        }
        xml.push_str("</row></sheetData>");
        assert_eq!(scan(&xml, &lim(8, 64)).ok(), Some(50));
    }

    #[test]
    fn quot_reference_outside_formula_is_ignored() {
        // f の外の `&quot;` が数式の文字列リテラルを開かない
        let xml = r#"<sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>&quot;</t></is></c><c r="B1"><f>((1))</f></c></row></sheetData>"#;
        assert!(matches!(
            scan(xml, &lim(100, 1)),
            Err(OpenError::FormulaTooComplex)
        ));
    }

    #[test]
    fn quot_reference_inside_formula_opens_literal() {
        let xml = r#"<sheetData><row r="1"><c r="A1"><f>&quot;((&quot;&amp;(1)</f></c></row></sheetData>"#;
        assert_eq!(scan(xml, &lim(100, 1)).ok(), Some(1));
        let xml = r#"<sheetData><row r="1"><c r="A1"><f>&lt;((1))</f></c></row></sheetData>"#;
        assert!(matches!(
            scan(xml, &lim(100, 1)),
            Err(OpenError::FormulaTooComplex)
        ));
    }

    #[test]
    fn unterminated_formula_is_cut_at_four_times_the_length() {
        // 閉じる前の打ち切りは max_formula_len * 4 バイト（ちょうどは通し、1つ超えで止める）
        let l = lim(3, 64);
        let at = format!("<c><f>{}", "1".repeat(12));
        assert!(!matches!(scan(&at, &l), Err(OpenError::FormulaTooComplex)));
        let over = format!("<c><f>{}", "1".repeat(13));
        assert!(matches!(scan(&over, &l), Err(OpenError::FormulaTooComplex)));
    }

    #[test]
    fn cdata_inside_formula_is_measured() {
        let xml = r#"<c r="A1"><f><![CDATA[((1))]]></f></c>"#;
        assert!(matches!(
            scan(xml, &lim(100, 1)),
            Err(OpenError::FormulaTooComplex)
        ));
        let xml = r#"<c r="A1"><f><![CDATA[(1)]]></f></c>"#;
        assert_eq!(scan(xml, &lim(100, 1)).ok(), Some(1));
    }

    #[test]
    fn text_of_child_elements_does_not_hide_brackets() {
        // f の子要素の `"` が文字列リテラルを開いて、直下の括弧を隠さない
        let xml = r#"<c r="A1"><f><x>"</x>((1))</f></c>"#;
        assert!(matches!(
            scan(xml, &lim(100, 1)),
            Err(OpenError::FormulaTooComplex)
        ));
    }

    #[test]
    fn array_area_counts_even_without_text() {
        // 起点の <c> の1つ + 範囲の3つ = 4（ちょうど通り、1つ少ない上限で断る）
        let xml = r#"<c r="A1"><f t="array" ref="A1:A3"/></c>"#;
        let l = |n| SmlLimits {
            max_cells: n,
            ..SmlLimits::default()
        };
        assert_eq!(scan(xml, &l(4)).ok(), Some(4));
        assert!(matches!(scan(xml, &l(3)), Err(OpenError::TooManyCells)));
        let bad = r#"<c r="A1"><f t="array" ref="A1:B">1</f></c>"#;
        assert!(scan(bad, &l(100)).is_err());
        let rev = r#"<c r="B2"><f t="array" ref="B2:A1">1</f></c>"#;
        assert!(scan(rev, &l(100)).is_err());
        let huge = r#"<c r="A1"><f t="array" ref="A1:XFD1048576">1</f></c>"#;
        assert!(matches!(
            scan(huge, &SmlLimits::default()),
            Err(OpenError::TooManyCells)
        ));
    }

    #[test]
    fn merge_area_counts() {
        let xml = r#"<mergeCells><mergeCell ref="A1:B2"/><mergeCell ref="?"/></mergeCells>"#;
        let l = |n| SmlLimits {
            max_cells: n,
            ..SmlLimits::default()
        };
        assert_eq!(scan(xml, &l(4)).ok(), Some(4));
        assert!(matches!(scan(xml, &l(3)), Err(OpenError::TooManyCells)));
    }

    #[test]
    fn xml_depth_exact_and_one_over() {
        let l = SmlLimits {
            max_xml_depth: 3,
            ..SmlLimits::default()
        };
        assert!(scan_plain(b"<a><b><c/></b></a>", &l).is_ok());
        assert!(matches!(
            scan_plain(b"<a><b><c><d/></c></b></a>", &l),
            Err(OpenError::XmlTooDeep)
        ));
        // 兄弟は深さを足さない
        assert!(scan_plain(b"<a><b><c/><c/></b><b><c/></b></a>", &l).is_ok());
    }

    #[test]
    fn namespace_oddities_do_not_stop_the_depth_check() {
        // 名前空間を解く読み手が誤りにする宣言でも、IronCalc の素の読み手は先へ進む。深さを見落とさない
        let deep = |root: &str| {
            format!("{root}{}{}</a>", "<x>".repeat(1000), "</x>".repeat(1000)).into_bytes()
        };
        let decls: String = (0..500)
            .map(|i| format!(" xmlns:p{i}=\"urn:{i}\""))
            .collect();
        for root in [
            r#"<a xmlns:xml="urn:x">"#.to_string(),
            r#"<a xmlns:xmlns="urn:x">"#.to_string(),
            format!("<a{decls}>"),
        ] {
            assert!(
                matches!(
                    scan_plain(&deep(&root), &SmlLimits::default()),
                    Err(OpenError::XmlTooDeep)
                ),
                "{}",
                &root[..root.len().min(30)]
            );
        }
    }

    #[test]
    fn defined_name_text_only_direct() {
        let l = lim(100, 1);
        let ok = br#"<workbook><definedNames><definedName name="a">(1)</definedName></definedNames></workbook>"#;
        assert_eq!(scan_book(ok, &l).ok().map(|b| b.names.len()), Some(1));
        let deep = br#"<workbook><definedName name="a"><![CDATA[((1))]]></definedName></workbook>"#;
        assert!(matches!(
            scan_book(deep, &l),
            Err(OpenError::FormulaTooComplex)
        ));
    }

    #[test]
    fn nested_formula_elements_are_refused() {
        // 内側が始まると外の文字（深い括弧）を見落としていた（5s19 H-1）。入れ子でなければ通る
        let l = lim(100, 1);
        for xml in [
            r#"<c r="A1"><f>((1))<f>1</f></f></c>"#,
            r#"<c r="A1"><f>((1))<f/></f></c>"#,
            r#"<cfRule><formula>((1))<formula>1</formula></formula></cfRule>"#,
            r#"<cfRule><formula>((1))<f>1</f></formula></cfRule>"#,
            r#"<c r="A1"><f>((1))<formula>1</formula></f></c>"#,
        ] {
            assert!(matches!(scan(xml, &l), Err(OpenError::Xlsx(_))), "{xml}");
        }
        assert!(scan(r#"<c r="A1"><f>(1)</f><f>(1)</f></c>"#, &l).is_ok());
        assert!(
            scan(
                r#"<cfRule><formula>(1)</formula><formula>(1)</formula></cfRule>"#,
                &l
            )
            .is_ok()
        );
    }

    #[test]
    fn nested_defined_names_are_refused() {
        let l = lim(100, 1);
        for xml in [
            &br#"<workbook><definedName name="a">((1))<definedName name="b">1</definedName></definedName></workbook>"#[..],
            br#"<workbook><definedName name="a">((1))<definedName name="b"/></definedName></workbook>"#,
        ] {
            assert!(matches!(scan_book(xml, &l), Err(OpenError::Xlsx(_))));
        }
        let two = br#"<workbook><definedName name="a">(1)</definedName><definedName name="b"/><definedName name="c">(1)</definedName></workbook>"#;
        assert_eq!(scan_book(two, &l).ok().map(|b| b.names.len()), Some(3));
    }

    #[test]
    fn nested_cf_sqref_is_refused() {
        let x = concat!(
            r#"<conditionalFormatting><cfRule/>"#,
            r#"<xm:sqref>A1:A5<xm:sqref>A1</xm:sqref></xm:sqref></conditionalFormatting>"#
        );
        assert!(matches!(cf_total(x, 100), Err(OpenError::Xlsx(_))));
    }

    #[test]
    fn merge_work_is_squared_per_sheet_and_summed() {
        let l = |n| SmlLimits {
            max_merge_work: n,
            ..SmlLimits::default()
        };
        let m = |k: usize| -> String {
            (1..=k)
                .map(|i| format!(r#"<mergeCell ref="A{i}:B{i}"/>"#))
                .collect()
        };
        // 3 つ + 2 つの2シート = 9 + 4 = 13
        let run = |max| {
            let mut t = Totals::default();
            scan_sheet(m(3).as_bytes(), &l(max), &mut t, 0)?;
            scan_sheet(m(2).as_bytes(), &l(max), &mut t, 0).map(|_| t.merge_work)
        };
        assert_eq!(run(13).ok(), Some(13));
        assert!(matches!(run(12), Err(OpenError::TooManyCells)));
    }

    #[test]
    fn link_cells_sum_exact_and_one_over() {
        let l = |n| SmlLimits {
            max_link_cells: n,
            ..SmlLimits::default()
        };
        // 4 + 広すぎて1 + 読めなくて 10,000 = 10,005
        let xml = r#"<hyperlink ref="A1:B2"/><hyperlink ref="A1:A10001"/><hyperlink ref="?"/>"#;
        let run = |max| {
            let mut t = Totals::default();
            scan_sheet(xml.as_bytes(), &l(max), &mut t, 0).map(|_| t.link_cells)
        };
        assert_eq!(run(10_005).ok(), Some(10_005));
        assert!(matches!(run(10_004), Err(OpenError::TooManyCells)));
    }

    #[test]
    fn sheet_rid_is_read_by_namespace() {
        let xml = br#"<workbook xmlns:q="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:z="urn:x"><sheet q:id="rId9"/><sheet z:id="x"/><sheet id="y"/></workbook>"#;
        let s = scan_book(xml, &SmlLimits::default())
            .unwrap_or_default()
            .sheets;
        assert_eq!(s, vec![Some("rId9".to_string()), None, None]);
        // 局所名が id の属性が2つ（保存は局所名で引くので、IronCalc と別の部品を指しうる）
        for two in [
            &br#"<workbook xmlns:q="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:z="urn:x"><sheet z:id="no" q:id="rId9"/></workbook>"#[..],
            br#"<workbook xmlns:q="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheet q:id="rId9" id="no"/></workbook>"#,
        ] {
            assert!(matches!(
                scan_book(two, &SmlLimits::default()),
                Err(OpenError::Xlsx(_))
            ));
        }
    }

    #[test]
    fn rels_attributes_must_be_unprefixed() {
        let xml = br#"<Relationships xmlns:x="urn:x"><Relationship Id="r1" Type="t" x:Target="ok.xml" Target="evil.xml"/></Relationships>"#;
        let m = book_rels(xml, &SmlLimits::default()).unwrap_or_default();
        assert_eq!(m.get("r1").map(|v| v.1.as_str()), Some("evil.xml"));
        let dup = br#"<R><Relationship Id="r1" Type="t" Target="a"/><Relationship Id="r1" Type="t" Target="b"/></R>"#;
        assert!(book_rels(dup, &SmlLimits::default()).is_err());
        // シートの関係は Id が無くても IronCalc が読む
        let no_id = br#"<R><Relationship Type="t" Target="a"/></R>"#;
        assert_eq!(
            scan_rels(no_id, &SmlLimits::default(), true).ok(),
            Some(vec![(None, "t".to_string(), "a".to_string())])
        );
        assert!(book_rels(no_id, &SmlLimits::default()).is_err());
        // シートの関係は根の直下だけ
        let nested = br#"<R><g><Relationship Id="r1" Type="t" Target="a"/></g></R>"#;
        assert!(
            scan_rels(nested, &SmlLimits::default(), true)
                .unwrap_or_default()
                .is_empty()
        );
    }

    #[test]
    fn ic_paths_follow_ironcalc() {
        assert_eq!(ic_target("/xl/a.xml"), "xl/a.xml");
        assert_eq!(ic_target("worksheets/s.xml"), "xl/worksheets/s.xml");
        assert_eq!(
            ic_sheet_target("../comments1.xml", "xl").ok().as_deref(),
            Some("xl/comments1.xml")
        );
        assert!(ic_sheet_target("a", "xl").is_err());
        assert!(ic_sheet_target("aé", "xl").is_err());
    }

    /// 条件付き書式の規則×面積（全シートの合計を `cf` に足す）。
    fn cf_total(xml: &str, max: u64) -> Result<u64, OpenError> {
        let l = SmlLimits {
            max_cf_cells: max,
            ..SmlLimits::default()
        };
        let mut t = Totals::default();
        scan_sheet(xml.as_bytes(), &l, &mut t, 0).map(|_| t.cf)
    }

    #[test]
    fn sq_area_matches_ironcalc_ranges() {
        let l = SmlLimits::default();
        assert_eq!(sq_area("A1:B3", &l), 6);
        // 逆向きも並べ直す・空白区切りは足す・$ と小文字も読む
        assert_eq!(sq_area("B3:A1 c1 $D$1:$D$2", &l), 6 + 1 + 2);
        assert_eq!(sq_area("XFD1048576:A1", &l), 16_384 * 1_048_576);
        // IronCalc が読まないもの（列だけ・0 行）は数えない
        assert_eq!(sq_area("A:A A0 x", &l), 0);
        // 片方の端だけ 0 行でも数えない（右の C3 の 1 だけ）
        assert_eq!(sq_area("A0:B2 A1:B0 C3", &l), 1);
        // 上限の外は上限で切る
        assert_eq!(sq_area("A1:A2000000", &l), 1_048_576);
    }

    #[test]
    fn cf_area_times_rules_exact_and_one_over() {
        // 規則 2 つ × 面積 6 + 規則 1 つ × 面積 4 = 16
        let xml = concat!(
            r#"<worksheet><conditionalFormatting sqref="A1:B3">"#,
            r#"<cfRule type="expression"/><cfRule type="expression"/></conditionalFormatting>"#,
            r#"<conditionalFormatting sqref="C1:C4"><cfRule type="top10"/></conditionalFormatting>"#,
            "</worksheet>"
        );
        assert_eq!(cf_total(xml, 16).ok(), Some(16));
        assert!(matches!(cf_total(xml, 15), Err(OpenError::TooManyCells)));
        // x14 は sqref が規則の後に来る（規則 2 つ × 面積 5 = 10）
        let x14 = concat!(
            r#"<worksheet><extLst><ext><x14:conditionalFormattings><x14:conditionalFormatting>"#,
            r#"<x14:cfRule type="dataBar"/><x14:cfRule type="iconSet"/><xm:sqref>A1:A5</xm:sqref>"#,
            r#"</x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst></worksheet>"#
        );
        assert_eq!(cf_total(x14, 10).ok(), Some(10));
        assert!(matches!(cf_total(x14, 9), Err(OpenError::TooManyCells)));
        // CDATA・文字参照で書いた sqref も IronCalc（roxmltree の text）と同じく読む
        for sq in ["<![CDATA[A1:A5]]>", "&#65;1:A5"] {
            let x = x14.replace("A1:A5", sq);
            assert_eq!(cf_total(&x, 10).ok(), Some(10), "{sq}");
            assert!(matches!(cf_total(&x, 9), Err(OpenError::TooManyCells)));
        }
        // 条件付き書式の外の sqref（x14 の入力規則など）は数えない
        let dv = r#"<worksheet><x14:dataValidation><x14:cfRule/><xm:sqref>A1:Z9</xm:sqref></x14:dataValidation></worksheet>"#;
        assert_eq!(cf_total(dv, 0).ok(), Some(0));
    }

    #[test]
    fn nested_conditional_formatting_is_refused() {
        // 前は内側の始まり（か空要素）で外の面積が消え、内側の終わりで数えが閉じて、外の規則を数えなかった
        for x in [
            r#"<conditionalFormatting sqref="A1:A10"><conditionalFormatting sqref="A1"></conditionalFormatting><cfRule/><cfRule/></conditionalFormatting>"#,
            r#"<conditionalFormatting sqref="A1:A10"><conditionalFormatting sqref="A1"/><cfRule/><cfRule/></conditionalFormatting>"#,
            r#"<x14:conditionalFormatting><x14:conditionalFormatting></x14:conditionalFormatting><x14:cfRule/><xm:sqref>A1:A10</xm:sqref></x14:conditionalFormatting>"#,
        ] {
            assert!(matches!(cf_total(x, 0), Err(OpenError::Xlsx(_))), "{x}");
        }
        // 並びは通る
        let two = r#"<conditionalFormatting sqref="A1:A2"><cfRule/></conditionalFormatting><conditionalFormatting sqref="B1"/><conditionalFormatting sqref="C1"><cfRule/></conditionalFormatting>"#;
        assert_eq!(cf_total(two, 3).ok(), Some(3));
    }

    #[test]
    fn sq_area_upper_cases_like_ironcalc() {
        let l = SmlLimits::default();
        // ﬄ→FFL（4,224 列）・ß→SS（513 列）・ſ→S（19 列）・ı→I（9 列）
        assert_eq!(sq_area("A1:ﬄ1", &l), 4224);
        assert_eq!(sq_area("A1:ß1", &l), 513);
        assert_eq!(sq_area("ſ1", &l) + sq_area("A1:ı2", &l), 1 + 18);
        // 大文字にしても読めないもの（K の記号は大文字のまま）は IronCalc も読まない
        assert_eq!(sq_area("\u{212A}1", &l), 0);
    }

    #[test]
    fn refs_count_only_names_that_ironcalc_looks_up() {
        let r = |f: &str| {
            let mut x = Refs::default();
            x.add(f);
            (x.n, x.bytes)
        };
        // 関数・セル参照・シート名・数・文字列の中は数えない
        assert_eq!(r(r#"=SUM(A1:$B$2,Sheet1!C3,1E5,"a b")"#), (0, 0));
        // 名前（日本語も）・列だけの参照（両端）・表の名前と列は数える（語のバイト＋1）
        assert_eq!(r("=売上*rate+A:A+Tbl[x]"), (6, 7 + 5 + 2 + 2 + 4 + 2));
        // XFE1 は列の外なのでセル参照ではない（IronCalc は名前として探す）
        assert_eq!(r("=XFE1"), (1, 5));
        // シート名の中の `"` で後ろを隠さない（前は ab 2 つを数え落とした）
        assert_eq!(r(r#"='x"'!A1+ab+ab"#), (2, 6));
        // 閉じない引用符は後ろを隠さない・空白を挟んだ `(` は関数と見ない
        assert_eq!(r(r#"="ab+cd"#), (2, 6));
        assert_eq!(r("='ab+cd"), (2, 6));
        assert_eq!(r("=ab (1)"), (1, 3));
        // 逃がし（`''`・`""`）は閉じない
        assert_eq!(r(r#"='a''b'!A1+"c""d"&ef"#), (1, 3));
        // 小文字のセル参照は名前として数える
        assert_eq!(r("=a1+B2"), (1, 3));
    }

    #[test]
    fn quote_in_sheet_name_does_not_hide_brackets() {
        // 前は `'x"'` の `"` で文字列が始まったことにして後ろの括弧を数えなかった
        let l = lim(100, 1);
        assert!(matches!(
            check_formula(r#"='x"'!A1+((1))"#, &l),
            Err(OpenError::FormulaTooComplex)
        ));
        assert!(check_formula(r#"='x"'!A1+(1)"#, &l).is_ok());
        // 閉じない `"` も後ろを隠さない
        assert!(matches!(
            check_formula(r#"="((1))"#, &l),
            Err(OpenError::FormulaTooComplex)
        ));
        assert_eq!(
            mask_literals(r#"a"b""c"'d'e"#)
                .into_iter()
                .collect::<String>(),
            format!("a{}e", " ".repeat(9))
        );
    }

    #[test]
    fn sheet_name_bytes_exact_and_one_over() {
        let book = |n: &str| format!(r#"<workbook><sheet name="{n}"/></workbook>"#).into_bytes();
        let l = SmlLimits::default();
        assert!(scan_book(&book(&"a".repeat(255)), &l).is_ok());
        assert!(scan_book(&book(&"シ".repeat(85)), &l).is_ok());
        for n in ["a".repeat(256), "シ".repeat(86)] {
            assert!(matches!(
                scan_book(&book(&n), &l),
                Err(OpenError::Xlsx(m)) if m == "名前か文字が長すぎる"
            ));
        }
    }

    #[test]
    fn defined_name_count_exact_and_one_over() {
        let l = SmlLimits {
            max_names: 2,
            ..SmlLimits::default()
        };
        let book = |k: usize| {
            format!(
                "<workbook>{}</workbook>",
                r#"<definedName name="ab">x+1</definedName>"#.repeat(k)
            )
            .into_bytes()
        };
        let b = scan_book(&book(2), &l).unwrap_or_default();
        // 名前 "ab" の（2＋1）×2、数式の識別子 x の（1＋1）×2
        assert_eq!((b.name_cost, b.refs), (6, Refs { n: 2, bytes: 4 }));
        assert!(matches!(
            scan_book(&book(3), &l),
            Err(OpenError::TooManySheets)
        ));
    }

    #[test]
    fn tree_bytes_exact_and_one_over() {
        // 要素 112＋名前 1、属性 48＋キー 1＋値 2、文字 3
        let cases: [(&[u8], u64); 4] = [
            (b"<a/>", 113),
            (br#"<a k="vv"/>"#, 164),
            (b"<a>xyz</a>", 116),
            (b"<a><![CDATA[xyz]]></a>", 116),
        ];
        for (xml, cost) in cases {
            let l = |n| SmlLimits {
                max_tree_bytes: n,
                ..SmlLimits::default()
            };
            assert!(scan_plain(xml, &l(cost)).is_ok());
            assert!(matches!(
                scan_plain(xml, &l(cost - 1)),
                Err(OpenError::TooManyCells)
            ));
        }
        // 兄弟は足し算（子 113 ずつ＋親 113）
        let l = SmlLimits {
            max_tree_bytes: 339,
            ..SmlLimits::default()
        };
        assert!(scan_plain(b"<a><b/><c/></a>", &l).is_ok());
        assert!(scan_plain(b"<a><b/><c/><d/></a>", &l).is_err());
    }

    #[test]
    fn empty_string_literal_then_string_hides_bracket() {
        // `""` は空の文字列（次の字の `&` で閉じる）。後ろの `"("` も文字列
        let masked: String = mask_literals(r#"""&"(""#).into_iter().collect();
        assert_eq!(masked, "  &   ");
        assert!(check_formula(r#"=""&"(""#, &lim(100, 0)).is_ok());
    }

    #[test]
    fn reversed_area_is_unreadable() {
        let l = SmlLimits::default();
        assert_eq!(area("B1:A2", &l).ok(), Some(None));
        assert_eq!(area("A2:B1", &l).ok(), Some(None));
        assert_eq!(area("A1:B2", &l).ok(), Some(Some(4)));
    }

    #[test]
    fn cf_rule_and_sqref_outside_conditional_formatting_are_ignored() {
        // 空要素の条件付き書式の後ろの cfRule は数えない（範囲 10 × 規則 0）
        let xml = r#"<conditionalFormatting sqref="A1:A10"/><cfRule/>"#;
        assert_eq!(cf_total(xml, 100).ok(), Some(0));
        // 条件付き書式の外の sqref は入れ子でも断らない
        let xml = r#"<sqref><sqref>A1</sqref></sqref>"#;
        assert_eq!(cf_total(xml, 100).ok(), Some(0));
    }

    #[test]
    fn sqref_reads_only_its_own_text() {
        // 子要素の文字は sqref に混ぜない（混ぜると `A1:A10B1:B100` で読めなくなる）
        let xml = r#"<conditionalFormatting><cfRule/><sqref>A1:A10<x>B1:B100</x></sqref></conditionalFormatting>"#;
        assert_eq!(cf_total(xml, 10).ok(), Some(10));
        assert!(matches!(cf_total(xml, 9), Err(OpenError::TooManyCells)));
    }

    #[test]
    fn link_target_counts_only_with_rid_exact_and_one_over() {
        let run = |xml: &str, max| {
            let l = SmlLimits {
                max_copy_bytes: max,
                ..SmlLimits::default()
            };
            let mut t = Totals::default();
            scan_sheet(xml.as_bytes(), &l, &mut t, 100).map(|_| t.copied)
        };
        // r:id あり: 1 ＋ 関係の Target 100
        let with = r#"<hyperlink ref="A1" r:id="rId1"/>"#;
        assert_eq!(run(with, 101).ok(), Some(101));
        assert!(matches!(run(with, 100), Err(OpenError::TooManyCells)));
        // r:id なし: location 1 ＋ 1
        let without = r#"<hyperlink ref="A1" location="x"/>"#;
        assert_eq!(run(without, 2).ok(), Some(2));
        assert!(matches!(run(without, 1), Err(OpenError::TooManyCells)));
    }

    #[test]
    fn empty_formula_elements_do_not_open() {
        // 空の `<formula/>`・`<formula1/>` の後の同じ要素を入れ子と見ない
        let l = SmlLimits::default();
        for xml in [
            r#"<cfRule><formula/><formula>1</formula></cfRule>"#,
            r#"<dataValidation><formula1/><formula1>1</formula1></dataValidation>"#,
        ] {
            assert!(scan(xml, &l).is_ok(), "{xml}");
        }
    }

    #[test]
    fn cfvo_value_is_a_formula_only_with_formula_type() {
        let l = lim(100, 1);
        assert!(scan(r#"<cfvo type="num" val="((1))"/>"#, &l).is_ok());
        assert!(matches!(
            scan(r#"<cfvo type="formula" val="((1))"/>"#, &l),
            Err(OpenError::FormulaTooComplex)
        ));
    }

    #[test]
    fn scan_depth_refuses_only_too_deep() {
        let l = SmlLimits {
            max_xml_depth: 2,
            ..SmlLimits::default()
        };
        assert!(scan_depth(b"<a><b/></a>", &l).is_ok());
        assert!(matches!(
            scan_depth(b"<a><b><c/></b></a>", &l),
            Err(OpenError::XmlTooDeep)
        ));
        // 壊れた XML は通す
        assert!(scan_depth(b"<a></b>", &l).is_ok());
    }

    #[test]
    fn chart_formula_is_only_the_direct_text_of_f() {
        let l = lim(100, 1);
        // f の外の文字は数式ではない
        assert!(scan_chart(b"<r><c:v>((1))</c:v></r>", &l).is_ok());
        // 子要素が閉じても f は続く（後ろの括弧も数える）
        assert!(matches!(
            scan_chart(b"<r><c:f>1<b></b>((1))</c:f></r>", &l),
            Err(OpenError::FormulaTooComplex)
        ));
    }

    #[test]
    fn defined_name_child_text_is_not_measured() {
        let xml = br#"<workbook><definedNames><definedName name="x">1<y>((1))</y></definedName></definedNames></workbook>"#;
        let b = scan_book(xml, &lim(100, 1));
        assert_eq!(b.map(|b| b.refs).ok(), Some(Refs::default()));
    }
}

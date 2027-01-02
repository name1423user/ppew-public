//! 「この数字はどこから」（docs/UX-IDEAS.md UX-07、SPEC AC-037〜040）。本は変えない。
//!
//! 式は IronCalc の構文木（`parsed_formulas`）を歩く。説明できるものだけ日本語の文にし、
//! 1か所でも分からなければ文を作らない（推測の文を出さない）。構文木は再帰で歩くので、
//! 呼ぶ側は他の計算と同じく [`crate::on_calc_stack`] の上で呼ぶ。

use std::collections::{HashMap, HashSet};

use ironcalc::base::Model;
use ironcalc::base::expressions::parser::stringify::to_english_string;
use ironcalc::base::expressions::parser::{DefinedNameS, Node, Parser};
use ironcalc::base::expressions::token::{OpCompare, OpProduct, OpSum, OpUnary};
use ironcalc::base::expressions::types::CellReferenceRC;
use ironcalc::base::expressions::utils::number_to_column;
use ironcalc::base::types::Cell;

use crate::{Value, Workbook};

const MAX_ROW: i32 = 1_048_576;
const MAX_COL: i32 = 16_384;
/// 名前の定義が名前を指す入れ子の上限。
const NAME_DEPTH: u8 = 8;
/// 文がこれより長ければ読めないので出さない（文字数）。
const SENTENCE_MAX_CHARS: usize = 1_000;
/// 条件を当てるための作業用の表の、条件の組の上限。
const PAIRS_MAX: usize = 64;

/// 調べる量の上限。超えた分は打ち切って印を付ける。
#[derive(Debug, Clone, Copy)]
pub struct ExplainLimits {
    /// もとになったセル・範囲の数。
    pub sources: usize,
    /// この数を使っているセルの数。
    pub used_by: usize,
    /// 使っている所を探すときの「数式セル × その参照」の数。
    pub scan: usize,
    /// 条件を当てる行（列）の数。超えたら合った行は出さない。
    pub matched: usize,
}

impl Default for ExplainLimits {
    fn default() -> Self {
        Self {
            sources: 200,
            used_by: 200,
            scan: 2_000_000,
            matched: 10_000,
        }
    }
}

/// シートの上の長方形（1 始まり、両端を含む）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Area {
    pub sheet: u32,
    pub row1: i32,
    pub col1: i32,
    pub row2: i32,
    pub col2: i32,
}

impl Area {
    fn contains(&self, sheet: u32, row: i32, col: i32) -> bool {
        self.sheet == sheet
            && (self.row1..=self.row2).contains(&row)
            && (self.col1..=self.col2).contains(&col)
    }

    fn shape(&self) -> (i32, i32) {
        (self.row2 - self.row1, self.col2 - self.col1)
    }
}

/// もとになったセル・範囲。
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub area: Area,
    /// SUMIF 系で条件に合ったセル `(行, 列)`。条件の無い参照と、判定できないときは `None`。
    pub matched: Option<Vec<(i32, i32)>>,
}

/// この数を使っているグラフ（`Workbook::charts(sheet)` の `index` 番目）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChartUse {
    pub sheet: u32,
    pub index: usize,
}

/// 1つのセルの説明。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Explanation {
    /// `=…`。数式でなければ `None`。
    pub formula: Option<String>,
    /// 日本語の文。説明できないときは `None`（`formula` と `sources` だけを出す）。
    pub sentence: Option<String>,
    pub sources: Vec<Source>,
    /// 配列の数式があふれて入ったセルなら、元の式のセル `(行, 列)`。
    pub spilled_from: Option<(i32, i32)>,
    /// このセルを参照している数式セル `(シート, 行, 列)`。
    pub used_by: Vec<(u32, i32, i32)>,
    pub charts: Vec<ChartUse>,
    /// `sources` が全部でないかもしれない（INDIRECT・OFFSET・外部参照・上限など）。
    pub sources_incomplete: bool,
    /// `used_by`・`charts` が全部でないかもしれない。
    pub used_by_incomplete: bool,
}

/// 構文木の中の参照（相対は式のセルからのずれ）。
#[derive(Debug, Clone, Copy)]
struct Ref {
    sheet: u32,
    /// (絶対か, 値)。順に row1, col1, row2, col2。
    ends: [(bool, i32); 4],
}

impl Ref {
    fn at(&self, row: i32, col: i32) -> Option<Area> {
        let v = |i: usize, base: i32| {
            let (abs, n) = self.ends[i];
            if abs { Some(n) } else { n.checked_add(base) }
        };
        let (r1, c1, r2, c2) = (v(0, row)?, v(1, col)?, v(2, row)?, v(3, col)?);
        let a = Area {
            sheet: self.sheet,
            row1: r1.min(r2),
            col1: c1.min(c2),
            row2: r1.max(r2),
            col2: c1.max(c2),
        };
        (a.row1 >= 1 && a.col1 >= 1 && a.row2 <= MAX_ROW && a.col2 <= MAX_COL).then_some(a)
    }
}

/// 参照そのもの（セル・範囲）なら `Ref`。
fn as_ref(node: &Node) -> Option<Ref> {
    match node {
        Node::ReferenceKind {
            sheet_index,
            absolute_row,
            absolute_column,
            row,
            column,
            ..
        } => {
            let (r, c) = ((*absolute_row, *row), (*absolute_column, *column));
            Some(Ref {
                sheet: *sheet_index,
                ends: [r, c, r, c],
            })
        }
        Node::RangeKind {
            sheet_index,
            absolute_row1,
            absolute_column1,
            row1,
            column1,
            absolute_row2,
            absolute_column2,
            row2,
            column2,
            ..
        } => Some(Ref {
            sheet: *sheet_index,
            ends: [
                (*absolute_row1, *row1),
                (*absolute_column1, *column1),
                (*absolute_row2, *row2),
                (*absolute_column2, *column2),
            ],
        }),
        _ => None,
    }
}

fn children(node: &Node) -> Vec<&Node> {
    match node {
        Node::OpRangeKind { left, right }
        | Node::OpConcatenateKind { left, right }
        | Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right }
        | Node::CompareKind { left, right, .. } => vec![left, right],
        Node::FunctionKind { args, .. } | Node::NamedFunctionKind { args, .. } => {
            args.iter().collect()
        }
        Node::LambdaDefKind { body, .. } => vec![body],
        Node::LambdaCallKind { lambda, args } => std::iter::once(&**lambda).chain(args).collect(),
        Node::ImplicitIntersection { child, .. } | Node::SpillRangeOperator { child } => {
            vec![child]
        }
        Node::UnaryKind { right, .. } => vec![right],
        _ => Vec::new(),
    }
}

impl Workbook {
    /// 打った式（`=` で始まる）が式として読めないときの説明。読める・式でない・「文字列」の書式のセルは None。
    /// 行・列は 1 始まり。閉じかっこ1つの抜けは IronCalc が補うので誤りにしない。
    /// `body`（`=` なし）が式として読めるか（読む準備ができなければ読めるとする）。
    pub(crate) fn formula_parses(&self, sheet: u32, row: i32, col: i32, body: &str) -> bool {
        if crate::check_formula(&format!("={body}"), &Default::default()).is_err() {
            return false;
        }
        let Ok(ws) = self.model.workbook.worksheet(sheet) else {
            return true;
        };
        let ctx = CellReferenceRC {
            sheet: ws.get_name(),
            row,
            column: col,
        };
        crate::on_calc_stack(|| {
            Names::new(&self.model)
                .parser
                .is_none_or(|mut p| !matches!(p.parse(body, &ctx), Node::ParseErrorKind { .. }))
        })
        .unwrap_or(false)
    }

    pub fn formula_error(&self, sheet: u32, row: i32, col: i32, text: &str) -> Option<String> {
        let body = text.strip_prefix('=').filter(|b| !b.is_empty())?;
        // 長すぎる・深すぎる式の断りは、入れる側（apply）がする。
        if crate::check_formula(text, &Default::default()).is_err()
            || self
                .model
                .get_style_for_cell(sheet, row, col)
                .is_ok_and(|s| s.num_fmt == "@")
        {
            return None;
        }
        let ctx = CellReferenceRC {
            sheet: self.model.workbook.worksheet(sheet).ok()?.get_name(),
            row,
            column: col,
        };
        // `=SUM(` は閉じを足すと引数の無い式になって #ERROR! になるので、足りないうちは誤りにする。
        let no_args = body.trim_end().strip_suffix('(').is_some_and(|head| {
            let name = head
                .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '.'))
                .next()
                .unwrap_or_default();
            crate::function(name).is_some_and(|f| f.min_args() > 0)
        });
        let parsed = crate::on_calc_stack(|| {
            let mut parser = Names::new(&self.model).parser?;
            let Node::ParseErrorKind { position, .. } = parser.parse(body, &ctx) else {
                return None;
            };
            match parser.parse(&format!("{body})"), &ctx) {
                Node::ParseErrorKind { .. } => Some(position),
                _ => no_args.then_some(position),
            }
        });
        let at = parsed.ok().flatten()?;
        Some(if !body.matches('"').count().is_multiple_of(2) {
            "式の文字列の \" が閉じていません".to_string()
        } else if at >= body.chars().count() {
            "式が途中で終わっています。演算子の後ろと閉じかっこを確かめてください".to_string()
        } else {
            // 先頭の = も数える
            format!("式の {} 文字目の辺りがおかしいです", at + 2)
        })
    }
}

/// 名前の定義を読む器。
struct Names {
    parser: Option<Parser<'static>>,
    first: String,
    cache: HashMap<String, (Vec<Ref>, bool)>,
}

impl Names {
    fn new(model: &Model) -> Self {
        let wb = &model.workbook;
        let sheets: Vec<String> = wb.worksheets.iter().map(|w| w.get_name()).collect();
        let first = sheets.first().cloned().unwrap_or_default();
        let parser = match (
            ironcalc::base::locale::get_locale("en"),
            ironcalc::base::language::get_language("en"),
        ) {
            (Ok(locale), Ok(language)) => Some(Parser::new(
                sheets,
                wb.get_defined_names_with_scope(),
                wb.tables.clone(),
                locale,
                language,
            )),
            _ => None,
        };
        Self {
            parser,
            first,
            cache: HashMap::new(),
        }
    }

    /// 名前の指す参照と、追えない部分があるか。
    fn refs(&mut self, (_, _, formula): &DefinedNameS, depth: u8) -> (Vec<Ref>, bool) {
        if let Some(r) = self.cache.get(formula) {
            return r.clone();
        }
        let mut out = (Vec::new(), false);
        let ctx = CellReferenceRC {
            sheet: self.first.clone(),
            row: 1,
            column: 1,
        };
        let text = formula.strip_prefix('=').unwrap_or(formula);
        let parsed = (depth < NAME_DEPTH
            && crate::check_formula(text, &Default::default()).is_ok())
        .then(|| self.parser.as_mut().map(|p| p.parse(text, &ctx)))
        .flatten();
        match parsed {
            Some(node) => self.collect(&node, depth + 1, &mut out),
            None => out.1 = true,
        }
        self.cache.insert(formula.clone(), out.clone());
        out
    }

    /// 木の中の参照を順に集める。2つ目は「追えない参照がある」。
    fn collect(&mut self, node: &Node, depth: u8, out: &mut (Vec<Ref>, bool)) {
        if let Some(r) = as_ref(node) {
            out.0.push(r);
            return;
        }
        match node {
            Node::DefinedNameKind(d) => {
                let (refs, unknown) = self.refs(d, depth);
                out.0.extend(refs);
                out.1 |= unknown;
            }
            Node::FunctionKind { kind, .. } => {
                // 参照先を計算で決める関数
                let k = format!("{kind:?}");
                out.1 |= k.eq_ignore_ascii_case("indirect") || k.eq_ignore_ascii_case("offset");
            }
            Node::OpRangeKind { .. }
            | Node::SpillRangeOperator { .. }
            | Node::NamedFunctionKind { .. }
            | Node::LambdaCallKind { .. }
            | Node::TableNameKind(_)
            | Node::WrongReferenceKind { .. }
            | Node::WrongRangeKind { .. }
            | Node::ParseErrorKind { .. } => out.1 = true,
            _ => {}
        }
        for c in children(node) {
            self.collect(c, depth, out);
        }
    }

    /// 参照か、1つの参照だけを指す名前。
    fn single(&mut self, node: &Node) -> Option<Ref> {
        match node {
            Node::DefinedNameKind(d) => {
                let (refs, unknown) = self.refs(d, 0);
                (!unknown && refs.len() == 1).then(|| refs[0])
            }
            Node::ImplicitIntersection { child, .. } => self.single(child),
            _ => as_ref(node),
        }
    }
}

/// `IF` 系の条件つき集計の形。
struct Conditional<'a> {
    /// 合計・平均の対象（`COUNTIF` 系は無し）。
    target: Option<&'a Node>,
    /// (条件の範囲, 条件)。
    pairs: Vec<(&'a Node, &'a Node)>,
}

fn function_name(node: &Node) -> Option<(String, &[Node])> {
    match node {
        Node::FunctionKind { kind, args } => Some((format!("{kind:?}").to_ascii_uppercase(), args)),
        _ => None,
    }
}

fn conditional(node: &Node) -> Option<Conditional<'_>> {
    let (name, args) = function_name(node)?;
    let n = args.len();
    let (target, rest) = match name.as_str() {
        "SUMIF" | "AVERAGEIF" if n == 2 || n == 3 => (args.get(2).or(args.first()), &args[..2]),
        "SUMIFS" | "AVERAGEIFS" if n >= 3 && n % 2 == 1 => (args.first(), &args[1..]),
        "COUNTIF" if n == 2 => (None, args),
        "COUNTIFS" if n >= 2 && n % 2 == 0 => (None, args),
        _ => return None,
    };
    Some(Conditional {
        target,
        pairs: rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[r, c]| (r, c))
            .collect(),
    })
}

struct Ctx<'a> {
    wb: &'a Workbook,
    names: Names,
    sheets: Vec<String>,
    sheet: u32,
    row: i32,
    col: i32,
}

impl Ctx<'_> {
    fn area(&mut self, node: &Node) -> Option<Area> {
        self.names.single(node)?.at(self.row, self.col)
    }

    fn area_name(&self, a: Area) -> String {
        let cell = |r: i32, c: i32| format!("{}{r}", number_to_column(c).unwrap_or_default());
        let col = |c: i32| number_to_column(c).unwrap_or_default();
        let body = if a.row1 == 1 && a.row2 == MAX_ROW {
            if a.col1 == a.col2 {
                format!("{}列", col(a.col1))
            } else {
                format!("{}列〜{}列", col(a.col1), col(a.col2))
            }
        } else if a.col1 == 1 && a.col2 == MAX_COL {
            if a.row1 == a.row2 {
                format!("{}行目", a.row1)
            } else {
                format!("{}行目〜{}行目", a.row1, a.row2)
            }
        } else if (a.row1, a.col1) == (a.row2, a.col2) {
            cell(a.row1, a.col1)
        } else {
            format!("{}〜{}", cell(a.row1, a.col1), cell(a.row2, a.col2))
        };
        match self.sheets.get(a.sheet as usize) {
            Some(s) if a.sheet != self.sheet => format!("{s} の {body}"),
            _ => body,
        }
    }

    /// 1つの値になる式の言い方。
    fn value_phrase(&mut self, node: &Node) -> Option<String> {
        match node {
            Node::NumberKind(n) => Some(n.to_string()),
            Node::StringKind(s) => Some(format!("「{s}」")),
            Node::BooleanKind(b) => Some(b.to_string().to_uppercase()),
            Node::ReferenceKind { .. } => {
                let a = self.area(node)?;
                Some(self.area_name(a))
            }
            Node::DefinedNameKind((name, _, _)) => {
                let a = self.area(node)?;
                (a.shape() == (0, 0)).then(|| name.clone())
            }
            // 範囲を1つの値に縮める書き方（@）は、どのセルになるか言えないので説明しない
            Node::ImplicitIntersection { child, .. } => match &**child {
                Node::FunctionKind { .. } | Node::ReferenceKind { .. } => self.value_phrase(child),
                _ => None,
            },
            Node::OpSumKind { kind, left, right } => {
                let (a, b) = (self.operand(left)?, self.operand(right)?);
                Some(match kind {
                    OpSum::Add => format!("{a} と {b} を足した値"),
                    OpSum::Minus => format!("{a} から {b} を引いた値"),
                })
            }
            Node::OpProductKind { kind, left, right } => {
                let (a, b) = (self.operand(left)?, self.operand(right)?);
                Some(match kind {
                    OpProduct::Times => format!("{a} に {b} を掛けた値"),
                    OpProduct::Divide => format!("{a} を {b} で割った値"),
                })
            }
            Node::UnaryKind {
                kind: OpUnary::Minus,
                right,
            } => Some(format!("{} の符号を反対にした値", self.operand(right)?)),
            Node::CompareKind { .. } => Some(format!("{}かどうか", self.condition(node, false)?)),
            Node::FunctionKind { .. } => self.function_phrase(node),
            _ => None,
        }
    }

    /// 式の中の一部。式や関数は（）で包んで区切りを示す。
    fn operand(&mut self, node: &Node) -> Option<String> {
        let p = self.value_phrase(node)?;
        Some(match node {
            Node::NumberKind(_)
            | Node::StringKind(_)
            | Node::BooleanKind(_)
            | Node::ReferenceKind { .. }
            | Node::DefinedNameKind(_) => p,
            _ => format!("（{p}）"),
        })
    }

    /// 比較の言い方。`if_form` は「もし…なら」に入れる形。
    fn condition(&mut self, node: &Node, if_form: bool) -> Option<String> {
        let Node::CompareKind { kind, left, right } = node else {
            return None;
        };
        let (a, b) = (self.operand(left)?, self.operand(right)?);
        Some(
            match kind {
                OpCompare::GreaterThan => format!("{a} が {b} より大きい"),
                OpCompare::LessThan => format!("{a} が {b} より小さい"),
                OpCompare::GreaterOrEqualThan => format!("{a} が {b} 以上"),
                OpCompare::LessOrEqualThan => format!("{a} が {b} 以下"),
                OpCompare::Equal => format!("{a} と {b} が同じ"),
                OpCompare::NonEqual => format!("{a} と {b} が違う"),
            } + match kind {
                OpCompare::GreaterOrEqualThan | OpCompare::LessOrEqualThan if !if_form => "である",
                _ => "",
            },
        )
    }

    /// 集計の引数の並び。`refs_only` なら参照と名前だけを許す。
    fn list(&mut self, args: &[Node], refs_only: bool) -> Option<String> {
        if args.is_empty() {
            return None;
        }
        let mut out = Vec::new();
        for a in args {
            let range = matches!(a, Node::RangeKind { .. } | Node::DefinedNameKind(_));
            out.push(if range || as_ref(a).is_some() {
                let area = self.area(a)?;
                match a {
                    Node::DefinedNameKind((name, _, _)) => name.clone(),
                    _ => self.area_name(area),
                }
            } else if refs_only {
                return None;
            } else {
                self.operand(a)?
            });
        }
        Some(out.join("、"))
    }

    fn function_phrase(&mut self, node: &Node) -> Option<String> {
        let (name, args) = function_name(node)?;
        if let Some(c) = conditional(node) {
            return self.conditional_phrase(&name, &c);
        }
        match name.as_str() {
            "SUM" => Some(format!("{} の合計", self.list(args, false)?)),
            "AVERAGE" => Some(format!("{} の平均", self.list(args, false)?)),
            "COUNT" => Some(format!("{} の中の数値の個数", self.list(args, true)?)),
            "COUNTA" => Some(format!(
                "{} の中の空でないセルの個数",
                self.list(args, true)?
            )),
            "COUNTBLANK" => Some(format!("{} の中の空白のセルの個数", self.list(args, true)?)),
            "IF" if args.len() == 2 || args.len() == 3 => {
                let cond = self.condition(&args[0], true)?;
                let then = self.value_phrase(&args[1])?;
                let other = match args.get(2) {
                    Some(n) => self.value_phrase(n)?,
                    None => "FALSE".to_string(),
                };
                Some(format!(
                    "もし {cond}なら「{then}」、そうでなければ「{other}」"
                ))
            }
            _ => None,
        }
    }

    fn conditional_phrase(&mut self, name: &str, c: &Conditional<'_>) -> Option<String> {
        let mut shape = None;
        let mut parts = Vec::new();
        for (range, criterion) in &c.pairs {
            let a = self.area(range)?;
            if *shape.get_or_insert(a.shape()) != a.shape() {
                return None;
            }
            parts.push(format!(
                "{} が{}",
                self.area_name(a),
                self.criterion_phrase(criterion)?
            ));
        }
        let mut cond = parts.join("、かつ ");
        if ["以上", "以下", "空"].iter().any(|e| cond.ends_with(e)) {
            cond.push('の');
        }
        let Some(target) = c.target else {
            return Some(format!("{cond}所の個数"));
        };
        let t = self.area(target)?;
        if shape != Some(t.shape()) {
            return None;
        }
        let what = if name.starts_with("SUM") {
            "合計"
        } else {
            "平均"
        };
        Some(format!("{cond}所の、{} の{what}", self.area_name(t)))
    }

    fn criterion_phrase(&mut self, node: &Node) -> Option<String> {
        match node {
            Node::NumberKind(n) => Some(format!(" {n} と同じ")),
            Node::StringKind(s) => literal_criterion(s),
            Node::ReferenceKind { .. } => {
                let a = self.area(node)?;
                Some(format!(" {} の条件に合う", self.area_name(a)))
            }
            // ">="&E1 の形
            Node::OpConcatenateKind { left, right } => {
                let Node::StringKind(op) = &**left else {
                    return None;
                };
                let a = match &**right {
                    r @ Node::ReferenceKind { .. } => self.area(r)?,
                    _ => return None,
                };
                let name = self.area_name(a);
                // 参照の中身がワイルドカードだと意味が変わる
                let wild = matches!(
                    self.wb.value(a.sheet, a.row1, a.col1),
                    Value::Text(t) if t.contains(['*', '?', '~'])
                );
                Some(match op.as_str() {
                    ">=" => format!(" {name} 以上"),
                    "<=" => format!(" {name} 以下"),
                    ">" => format!(" {name} より大きい"),
                    "<" => format!(" {name} より小さい"),
                    "=" if !wild => format!(" {name} と同じ"),
                    "<>" if !wild => format!(" {name} ではない"),
                    _ => return None,
                })
            }
            _ => None,
        }
    }

    /// 条件に合った位置（範囲の左上からのずれ）。IronCalc の条件の判定をそのまま使うため、
    /// 値を写した作業用の本で `COUNTIFS` を計算する（元の本は変えない）。
    fn matched(&mut self, c: &Conditional<'_>, max: usize) -> Option<(Vec<(i32, i32)>, bool)> {
        if c.pairs.len() > PAIRS_MAX {
            return Some((Vec::new(), true));
        }
        let areas: Vec<Area> = c
            .pairs
            .iter()
            .map(|(r, _)| self.area(r))
            .collect::<Option<_>>()?;
        let target = match c.target {
            Some(t) => Some(self.area(t)?),
            None => None,
        };
        let shape = areas.first()?.shape();
        let all = || areas.iter().chain(target.as_ref());
        if all().any(|a| a.shape() != shape) {
            return None;
        }
        // 使っていない行・列は数えない
        let (mut h, mut w) = (0, 0);
        for a in all() {
            let (rows, cols) = self.wb.sheet_dims(a.sheet);
            h = h.max((rows - a.row1 + 1).min(shape.0 + 1));
            w = w.max((cols - a.col1 + 1).min(shape.1 + 1));
        }
        let (h, w) = (h.max(0), w.max(0));
        let n = i64::from(h) * i64::from(w);
        if usize::try_from(n).map_or(true, |n| n > max) {
            return Some((Vec::new(), true));
        }

        let mut s = Model::new_empty("scratch", "en", "UTC", "en").ok()?;
        s.workbook.settings.date1904 = self.wb.model.workbook.settings.date1904;
        const FLAG: i32 = 150;
        const CRIT: i32 = 200;
        const INPUT: i32 = 300;
        let mut inputs = 0;
        for (k, (_, criterion)) in c.pairs.iter().enumerate() {
            let col = CRIT + k as i32;
            let mut node = Node::clone(criterion);
            let mut used = Vec::new();
            self.retarget(&mut node, INPUT + inputs, &mut used)?;
            for a in used {
                put(
                    &mut s,
                    1,
                    INPUT + inputs,
                    self.wb.typed_value(a.sheet, a.row1, a.col1),
                )?;
                inputs += 1;
            }
            let ctx = CellReferenceRC {
                sheet: "Sheet1".to_string(),
                row: 1,
                column: col,
            };
            let f = to_english_string(&node, &ctx);
            s.set_user_input(0, 1, col, format!("={f}")).ok()?;
        }
        let offsets: Vec<(i32, i32)> = (0..h).flat_map(|r| (0..w).map(move |c| (r, c))).collect();
        for (i, &(r, col)) in offsets.iter().enumerate() {
            let row = i as i32 + 1;
            let mut args = Vec::new();
            for (k, a) in areas.iter().enumerate() {
                let at = k as i32 + 1;
                put(
                    &mut s,
                    row,
                    at,
                    self.wb.typed_value(a.sheet, a.row1 + r, a.col1 + col),
                )?;
                let x = number_to_column(at)?;
                let y = number_to_column(CRIT + k as i32)?;
                args.push(format!("{x}{row}:{x}{row},${y}$1"));
            }
            let f = format!("=COUNTIFS({})", args.join(","));
            s.set_user_input(0, row, FLAG, f).ok()?;
        }
        s.evaluate();
        let hit = offsets
            .into_iter()
            .enumerate()
            .filter(|(i, _)| {
                matches!(
                    s.get_cell_value_by_index(0, *i as i32 + 1, FLAG),
                    Ok(ironcalc::base::cell::CellValue::Number(v)) if v == 1.0
                )
            })
            .map(|(_, o)| o)
            .collect();
        Some((hit, false))
    }

    /// 条件の式の参照を作業用の本のセル（1行目の `col` から右）に向け直す。関数・範囲があれば `None`。
    fn retarget(&mut self, node: &mut Node, col: i32, used: &mut Vec<Area>) -> Option<()> {
        match node {
            Node::ReferenceKind { .. } => {
                used.push(self.area(node)?);
                *node = Node::ReferenceKind {
                    sheet_name: None,
                    sheet_index: 0,
                    absolute_row: true,
                    absolute_column: true,
                    row: 1,
                    column: col + used.len() as i32 - 1,
                };
                Some(())
            }
            Node::NumberKind(_)
            | Node::StringKind(_)
            | Node::BooleanKind(_)
            | Node::ErrorKind(_) => Some(()),
            Node::OpConcatenateKind { left, right }
            | Node::OpSumKind { left, right, .. }
            | Node::OpProductKind { left, right, .. } => {
                self.retarget(left, col, used)?;
                self.retarget(right, col, used)
            }
            Node::UnaryKind { right, .. } => self.retarget(right, col, used),
            _ => None,
        }
    }

    /// もとになった参照を `out` に足す。条件つき集計の参照には合ったセルを付ける。
    fn sources(&mut self, node: &Node, lim: &ExplainLimits, out: &mut Explanation) {
        if let Some(c) = conditional(node) {
            let hit = self.matched(&c, lim.matched);
            let mut seen = Vec::new();
            let ranges = c.target.into_iter().chain(c.pairs.iter().map(|p| p.0));
            for r in ranges {
                let Some(area) = self.area(r) else {
                    self.sources(r, lim, out);
                    continue;
                };
                if seen.contains(&area) {
                    continue;
                }
                seen.push(area);
                let matched = match &hit {
                    Some((h, false)) => Some(
                        h.iter()
                            .map(|&(r, c)| (area.row1 + r, area.col1 + c))
                            .collect(),
                    ),
                    _ => None,
                };
                out.sources.push(Source { area, matched });
            }
            out.sources_incomplete |= matches!(hit, Some((_, true)));
            for (_, criterion) in &c.pairs {
                self.sources(criterion, lim, out);
            }
            return;
        }
        let refs = match node {
            Node::DefinedNameKind(d) => Some(self.names.refs(d, 0)),
            _ => as_ref(node).map(|r| (vec![r], false)),
        };
        if let Some((refs, unknown)) = refs {
            out.sources_incomplete |= unknown;
            for r in refs {
                match r.at(self.row, self.col) {
                    Some(area) => out.sources.push(Source {
                        area,
                        matched: None,
                    }),
                    None => out.sources_incomplete = true,
                }
            }
            return;
        }
        // この節そのものが追えない参照か（子は下で歩く）
        let mut own = (Vec::new(), false);
        match node {
            Node::FunctionKind { kind, .. } => {
                let k = format!("{kind:?}");
                own.1 = k.eq_ignore_ascii_case("indirect") || k.eq_ignore_ascii_case("offset");
            }
            _ if children(node).is_empty() || matches!(node, Node::OpRangeKind { .. }) => {
                self.names.collect(node, 0, &mut own);
            }
            Node::SpillRangeOperator { .. }
            | Node::NamedFunctionKind { .. }
            | Node::LambdaCallKind { .. } => own.1 = true,
            _ => {}
        }
        out.sources_incomplete |= own.1;
        for c in children(node) {
            self.sources(c, lim, out);
        }
    }
}

/// 条件の文字列（`">=100"` など）の言い方。IronCalc の `build_criteria` と同じ区切り方。
fn literal_criterion(s: &str) -> Option<String> {
    let (op, v) = [">=", "<=", "<>", ">", "<", "="]
        .into_iter()
        .find_map(|op| s.strip_prefix(op).map(|v| (op, v)))
        .unwrap_or(("", s));
    if v.is_empty() {
        return match op {
            "" | "=" => Some("空".to_string()),
            "<>" => Some("空でない".to_string()),
            _ => None,
        };
    }
    let shown = if v.parse::<f64>().is_ok_and(f64::is_finite) {
        format!(" {v} ")
    } else {
        format!("「{v}」")
    };
    let equality = matches!(op, "" | "=" | "<>");
    if equality && v.contains('~') {
        return None;
    }
    let wild = equality && v.contains(['*', '?']);
    Some(match op {
        ">=" => format!("{shown}以上"),
        "<=" => format!("{shown}以下"),
        ">" => format!("{shown}より大きい"),
        "<" => format!("{shown}より小さい"),
        "<>" if wild => format!("{shown}の形（* と ? は任意の文字）に合わない"),
        "<>" => format!("{shown}ではない"),
        _ if wild => format!("{shown}の形（* と ? は任意の文字）に合う"),
        _ => format!("{shown}と同じ"),
    })
}

fn put(s: &mut Model, row: i32, col: i32, v: Value) -> Option<()> {
    match v {
        Value::Empty => Ok(()),
        Value::Number(n) => s.update_cell_with_number(0, row, col, n),
        Value::Text(t) => s.update_cell_with_text(0, row, col, &t),
        Value::Bool(b) => s.update_cell_with_bool(0, row, col, b),
        Value::Error(e) => s.set_user_input(0, row, col, e),
    }
    .ok()
}

impl Workbook {
    /// セルの「この数字はどこから」。本は変えない。範囲外のシート・セルは空の説明。
    pub fn explain(&self, sheet: u32, row: i32, col: i32) -> Explanation {
        self.explain_with(sheet, row, col, &ExplainLimits::default())
    }

    /// 上限を指定して調べる（テストで小さくできる）。
    pub fn explain_with(&self, sheet: u32, row: i32, col: i32, lim: &ExplainLimits) -> Explanation {
        let mut out = Explanation::default();
        if !crate::in_grid(row, col) || self.model.workbook.worksheet(sheet).is_err() {
            return out;
        }
        let mut ctx = Ctx {
            wb: self,
            names: Names::new(&self.model),
            sheets: self.sheet_names(),
            sheet,
            row,
            col,
        };
        let spill = self.model.workbook.worksheet(sheet).ok().and_then(|ws| {
            match ws.cell(row, col).as_deref() {
                Some(Cell::SpillCell { a, .. }) => Some(*a),
                _ => None,
            }
        });
        if let Some((r, c)) = spill {
            out.spilled_from = Some((r, c));
            out.formula = self.formula_text(sheet, r, c, false);
            out.sources.push(Source {
                area: Area {
                    sheet,
                    row1: r,
                    col1: c,
                    row2: r,
                    col2: c,
                },
                matched: None,
            });
        } else if let Some(formula) = self.formula_text(sheet, row, col, false) {
            out.formula = Some(formula);
            match self.cell_node(sheet, row, col) {
                Some(node) => {
                    ctx.sources(node, lim, &mut out);
                    // 評価しないセル（外部参照・Web・未対応の関数）は保存値なので説明しない
                    if !self.is_frozen(sheet, row, col) {
                        out.sentence = ctx
                            .value_phrase(node)
                            .filter(|s| s.chars().count() <= SENTENCE_MAX_CHARS);
                    }
                }
                None => out.sources_incomplete = true,
            }
        }
        let mut seen = HashSet::new();
        out.sources.retain(|s| seen.insert(s.area));
        if out.sources.len() > lim.sources {
            out.sources.truncate(lim.sources);
            out.sources_incomplete = true;
        }
        self.used_by(&mut ctx.names, (sheet, row, col), lim, &mut out);
        self.used_by_charts((sheet, row, col), &mut out);
        out
    }

    /// `from` に（間接も含めて）依存する数式セル。近い順で `max` 個まで。
    pub(crate) fn dependents(&self, from: &[(u32, i32, i32)], max: usize) -> Vec<(u32, i32, i32)> {
        let mut names = Names::new(&self.model);
        // 数式セルと、その参照。あふれたセルは元の式のセルを参照する。
        let mut list: Vec<((u32, i32, i32), Vec<Area>)> = Vec::new();
        for (i, ws) in self.model.workbook.worksheets.iter().enumerate() {
            let s = i as u32;
            let mut cache: HashMap<i32, Vec<Ref>> = HashMap::new();
            for (r, c, cell) in ws.sheet_data.cells() {
                let areas = if let Some(f) = cell.get_formula() {
                    let refs = cache.entry(f).or_insert_with(|| {
                        let mut found = (Vec::new(), false);
                        if let Some(n) = self.cell_node(s, r, c) {
                            names.collect(n, 0, &mut found);
                        }
                        found.0
                    });
                    refs.iter().filter_map(|x| x.at(r, c)).collect()
                } else if let Cell::SpillCell { a, .. } = &*cell {
                    vec![Area {
                        sheet: s,
                        row1: a.0,
                        col1: a.1,
                        row2: a.0,
                        col2: a.1,
                    }]
                } else {
                    continue;
                };
                list.push(((s, r, c), areas));
            }
        }
        let mut seen: HashSet<(u32, i32, i32)> = from.iter().copied().collect();
        let mut out: Vec<(u32, i32, i32)> = Vec::new();
        let mut queue: Vec<(u32, i32, i32)> = from.to_vec();
        let mut next = 0;
        while let Some(&(s, r, c)) = queue.get(next) {
            next += 1;
            for (at, areas) in &list {
                if out.len() >= max {
                    return out;
                }
                if !seen.contains(at) && areas.iter().any(|a| a.contains(s, r, c)) {
                    seen.insert(*at);
                    out.push(*at);
                    queue.push(*at);
                }
            }
        }
        out
    }

    // shortcut: 呼ぶたびに全部の数式セルをなめる（数式の参照の一覧は番号ごとに1回作る）。
    // 選ぶたびに重いと分かったら、逆引きの表を持つ
    fn used_by(
        &self,
        names: &mut Names,
        (sheet, row, col): (u32, i32, i32),
        lim: &ExplainLimits,
        out: &mut Explanation,
    ) {
        let mut scanned = 0usize;
        for (i, ws) in self.model.workbook.worksheets.iter().enumerate() {
            let s = i as u32;
            if ws.shared_formulas.is_empty() {
                continue;
            }
            let mut cache: HashMap<i32, (Vec<Ref>, bool)> = HashMap::new();
            let mut hits = Vec::new();
            for (r, c, cell) in ws.sheet_data.cells() {
                let Some(f) = cell.get_formula() else {
                    continue;
                };
                let (refs, unknown) = cache.entry(f).or_insert_with(|| {
                    let mut found = (Vec::new(), false);
                    match self.cell_node(s, r, c) {
                        Some(n) => names.collect(n, 0, &mut found),
                        None => found.1 = true,
                    }
                    found
                });
                out.used_by_incomplete |= *unknown;
                scanned = scanned.saturating_add(refs.len().max(1));
                if scanned > lim.scan {
                    out.used_by_incomplete = true;
                    break;
                }
                if (s, r, c) != (sheet, row, col)
                    && refs
                        .iter()
                        .any(|x| x.at(r, c).is_some_and(|a| a.contains(sheet, row, col)))
                {
                    hits.push((s, r, c));
                }
            }
            hits.sort_unstable();
            out.used_by.append(&mut hits);
            if out.used_by.len() > lim.used_by {
                out.used_by.truncate(lim.used_by);
                out.used_by_incomplete = true;
                return;
            }
        }
    }

    fn used_by_charts(&self, (sheet, row, col): (u32, i32, i32), out: &mut Explanation) {
        for (s, list) in self.charts.iter().enumerate() {
            for (index, chart) in list.iter().enumerate() {
                let mut hit = false;
                let refs = chart
                    .refs
                    .iter()
                    .flat_map(|r| [&r.name, &r.cat, &r.val, &r.x])
                    .flatten();
                for f in refs {
                    match self.parse_ref(f) {
                        Some((s, (r0, c0, r1, c1))) => {
                            hit |=
                                s == sheet && (r0..=r1).contains(&row) && (c0..=c1).contains(&col);
                        }
                        None => out.used_by_incomplete = true,
                    }
                }
                if hit {
                    out.charts.push(ChartUse {
                        sheet: s as u32,
                        index,
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CellAnchor, ChartAnchor, ChartSpec, Edit, new_workbook};

    fn book(cells: &[(u32, i32, i32, &str)]) -> Workbook {
        let mut wb = new_workbook().expect("new");
        wb.model.add_sheet("元").expect("sheet");
        for &(s, r, c, v) in cells {
            wb.model
                .set_user_input(s, r, c, v.to_string())
                .expect("input");
        }
        wb.model.evaluate();
        wb
    }

    fn area(sheet: u32, row1: i32, col1: i32, row2: i32, col2: i32) -> Area {
        Area {
            sheet,
            row1,
            col1,
            row2,
            col2,
        }
    }

    /// E1 に式を入れた説明の文。
    fn sentence(f: &str) -> Option<String> {
        book(&[(0, 1, 5, f)]).explain(0, 1, 5).sentence
    }

    #[test]
    fn explain_sentences() {
        for (f, want) in [
            ("=A1+B1", "A1 と B1 を足した値"),
            ("=(A1-B1)*2", "（A1 から B1 を引いた値） に 2 を掛けた値"),
            ("=-A1/4", "（A1 の符号を反対にした値） を 4 で割った値"),
            ("=A1>=10", "A1 が 10 以上であるかどうか"),
            ("=A1<>B1", "A1 と B1 が違うかどうか"),
            ("=SUM(B2:B10,D1)", "B2〜B10、D1 の合計"),
            ("=SUM(B:B)", "B列 の合計"),
            ("=SUM(元!A1:A3)", "元 の A1〜A3 の合計"),
            ("=AVERAGE(A1:A3)", "A1〜A3 の平均"),
            ("=COUNT(A1:A3)", "A1〜A3 の中の数値の個数"),
            ("=COUNTA(A1:A3)", "A1〜A3 の中の空でないセルの個数"),
            ("=COUNTBLANK(A1:A3)", "A1〜A3 の中の空白のセルの個数"),
            ("=COUNTIF(A1:A3,\"本\")", "A1〜A3 が「本」と同じ所の個数"),
            (
                "=SUMIF(A1:A3,\">=100\",B1:B3)",
                "A1〜A3 が 100 以上の所の、B1〜B3 の合計",
            ),
            (
                "=SUMIFS(C1:C3,A1:A3,\"本\",B1:B3,\">\"&D1)",
                "A1〜A3 が「本」と同じ、かつ B1〜B3 が D1 より大きい所の、C1〜C3 の合計",
            ),
            (
                "=IF(A1>0,\"あり\",SUM(B1:B2))",
                "もし A1 が 0 より大きいなら「「あり」」、そうでなければ「B1〜B2 の合計」",
            ),
        ] {
            assert_eq!(sentence(f).as_deref(), Some(want), "{f}");
        }
    }

    #[test]
    fn explain_gives_no_sentence_for_unknown() {
        for f in [
            "=VLOOKUP(A1,B1:C3,2,FALSE)",
            "=A1&B1",
            "=A1^2",
            "=A1%",
            "=SUM(A1:A3*B1:B3)",
            "=SUM(A1,MAX(B1:B3))",
            "=IF(A1,1,2)",
            "=SUMIF(A1:A3,\"x\",B1:B5)",
        ] {
            let e = book(&[(0, 1, 5, f)]).explain(0, 1, 5);
            assert_eq!(e.sentence, None, "{f}");
            assert!(e.formula.is_some() && !e.sources.is_empty(), "{f}");
        }
    }

    #[test]
    fn explain_sources_names_and_dynamic() {
        let mut wb = book(&[
            (0, 1, 1, "=Price*元!B2+$C$3"),
            (0, 2, 1, "=SUM(OFFSET(B1,1,0))"),
        ]);
        wb.model
            .new_defined_name("Price", None, "元!$A$1")
            .expect("name");
        wb.model
            .set_user_input(0, 1, 1, "=Price*元!B2+$C$3".to_string())
            .expect("input");
        wb.model.evaluate();
        let e = wb.explain(0, 1, 1);
        assert_eq!(
            e.sentence.as_deref(),
            Some("（Price に 元 の B2 を掛けた値） と C3 を足した値")
        );
        let areas: Vec<Area> = e.sources.iter().map(|s| s.area).collect();
        assert_eq!(
            areas,
            [
                area(1, 1, 1, 1, 1),
                area(1, 2, 2, 2, 2),
                area(0, 3, 3, 3, 3)
            ]
        );
        assert!(!e.sources_incomplete);
        assert!(wb.explain(0, 2, 1).sources_incomplete);
        // 定数のセルは式も文も無い
        let c = wb.explain(1, 9, 9);
        assert_eq!((c.formula, c.sentence, c.sources.len()), (None, None, 0));
        assert_eq!(wb.explain(9, 1, 1), Explanation::default());
    }

    #[test]
    fn explain_matched_rows() {
        let mut cells = vec![
            (0, 1, 6, "100"),
            (0, 1, 5, "=SUMIFS(C:C,A:A,\"本\",B:B,\">=\"&F1)"),
        ];
        for (r, a, b, c) in [
            (2, "本", "100", "1"),
            (3, "紙", "200", "2"),
            (4, "本", "99", "4"),
            (5, "本", "500", "8"),
        ] {
            cells.extend([(0, r, 1, a), (0, r, 2, b), (0, r, 3, c)]);
        }
        let wb = book(&cells);
        assert_eq!(wb.value(0, 1, 5), Value::Number(9.0));
        let e = wb.explain(0, 1, 5);
        assert_eq!(e.sources.len(), 4);
        assert_eq!(e.sources[0].area, area(0, 1, 3, MAX_ROW, 3));
        assert_eq!(e.sources[0].matched, Some(vec![(2, 3), (5, 3)]));
        assert_eq!(e.sources[1].matched, Some(vec![(2, 1), (5, 1)]));
        assert_eq!(
            (e.sources[3].area, &e.sources[3].matched),
            (area(0, 1, 6, 1, 6), &None)
        );

        // 上限ちょうど（使っている 5 行）と 1 つ超え
        let at = |matched| {
            let lim = ExplainLimits {
                matched,
                ..Default::default()
            };
            wb.explain_with(0, 1, 5, &lim)
        };
        assert!(!at(5).sources_incomplete);
        assert!(at(5).sources[0].matched.is_some());
        assert!(at(4).sources_incomplete);
        assert_eq!(at(4).sources[0].matched, None);
    }

    #[test]
    fn explain_used_by_and_charts() {
        let mut wb = book(&[
            (0, 1, 1, "分類"),
            (0, 1, 2, "数"),
            (0, 2, 1, "a"),
            (0, 2, 2, "5"),
            (0, 3, 2, "=B2*2"),
            (0, 4, 2, "=SUM(B1:B2)"),
            (1, 1, 1, "=Sheet1!B2"),
            (1, 2, 1, "=Sheet1!B9"),
        ]);
        let cell = |col, row| CellAnchor {
            col,
            row,
            col_off: 0,
            row_off: 0,
        };
        wb.apply(Edit::AddChart {
            sheet: 1,
            anchor: ChartAnchor::TwoCell {
                from: cell(3, 3),
                to: cell(8, 12),
            },
            spec: ChartSpec {
                gridlines: true,
                kind: ppew_core::model::ChartKind::Pie,
                title: None,
                legend: true,
                x_title: None,
                y_title: None,
                colors: Vec::new(),
                data: Some((0, (1, 1, 2, 2))),
            },
        })
        .expect("chart");
        let e = wb.explain(0, 2, 2);
        assert_eq!(e.used_by, [(0, 3, 2), (0, 4, 2), (1, 1, 1)]);
        assert_eq!(e.charts, [ChartUse { sheet: 1, index: 0 }]);
        assert!(!e.used_by_incomplete);

        let with = |used_by, scan| {
            let lim = ExplainLimits {
                used_by,
                scan,
                ..Default::default()
            };
            wb.explain_with(0, 2, 2, &lim)
        };
        assert!(!with(3, 4).used_by_incomplete);
        assert!(with(2, 4).used_by_incomplete);
        assert_eq!(with(2, 4).used_by.len(), 2);
        assert!(with(3, 3).used_by_incomplete);
        let lim = |sources| ExplainLimits {
            sources,
            ..Default::default()
        };
        assert!(!wb.explain_with(0, 4, 2, &lim(1)).sources_incomplete);
        assert!(wb.explain_with(0, 4, 2, &lim(0)).sources_incomplete);
    }
}

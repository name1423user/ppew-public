//! PPEW: functions that take one value are computed element by element when a
//! range or an array reaches them, as Excel does inside SUMPRODUCT.

use crate::calc_result::CalcResult;
use crate::cast::ValueOrArray;
use crate::expressions::parser::{ArrayNode, Node};
use crate::expressions::token::Error;
use crate::expressions::types::CellReferenceIndex;
use crate::functions::Function;
use crate::model::Model;

/// Whether the argument `index` of `kind` takes one value and does not compute
/// arrays by itself.
fn takes_one_value(kind: &Function, index: usize) -> bool {
    use Function::*;
    match kind {
        Countif => index == 1,
        Countifs => index % 2 == 1,
        Round | Roundup | Rounddown | Mod | Int | Trunc | Power | Quotient | Mround
        | Isnumber | Istext | Isnontext | Islogical | Isblank | Iserror | Iserr | Isna
        | Iseven | Isodd | Exact | Find | Search | Value => true,
        _ => false,
    }
}

/// A reference or an array that is not intersected (`@`) is somewhere in `node`.
fn may_be_array(node: &Node) -> bool {
    use Node::*;
    match node {
        RangeKind { .. }
        | OpRangeKind { .. }
        | ArrayKind(_)
        | DefinedNameKind(_)
        | NamedVariableKind { .. } => true,
        UnaryKind { right, .. } => may_be_array(right),
        OpConcatenateKind { left, right }
        | OpSumKind { left, right, .. }
        | OpProductKind { left, right, .. }
        | OpPowerKind { left, right, .. }
        | CompareKind { left, right, .. } => may_be_array(left) || may_be_array(right),
        FunctionKind { args, .. } => args.iter().any(may_be_array),
        _ => false,
    }
}

fn literal(value: ArrayNode) -> Node {
    match value {
        ArrayNode::Number(n) => Node::NumberKind(n),
        ArrayNode::Boolean(b) => Node::BooleanKind(b),
        // The evaluation of a string literal reads `""` as `"`.
        ArrayNode::String(s) => Node::StringKind(s.replace('"', "\"\"")),
        ArrayNode::Error(e) => Node::ErrorKind(e),
        ArrayNode::Empty => Node::EmptyArgKind,
    }
}

fn element(result: CalcResult) -> ArrayNode {
    match result {
        CalcResult::Number(n) => ArrayNode::Number(n),
        CalcResult::Boolean(b) => ArrayNode::Boolean(b),
        CalcResult::String(s) => ArrayNode::String(s),
        CalcResult::Error { error, .. } => ArrayNode::Error(error),
        CalcResult::EmptyCell | CalcResult::EmptyArg => ArrayNode::Empty,
        CalcResult::Range { .. } | CalcResult::Array(_) | CalcResult::Lambda(_) => {
            ArrayNode::Error(Error::VALUE)
        }
    }
}

impl Model<'_> {
    /// `None` when there is nothing to broadcast: the function is computed as usual.
    pub(crate) fn lift_over_arrays(
        &mut self,
        kind: &Function,
        args: &[Node],
        cell: CellReferenceIndex,
    ) -> Option<CalcResult> {
        let lifted: Vec<usize> = (0..args.len())
            .filter(|&i| takes_one_value(kind, i) && may_be_array(&args[i]))
            .collect();
        if lifted.is_empty() {
            return None;
        }
        let mut nodes = args.to_vec();
        let mut arrays = Vec::new();
        for i in lifted {
            match self.get_value_or_array(&args[i], cell) {
                Ok(ValueOrArray::Value(v)) => nodes[i] = literal(element(v)),
                Ok(ValueOrArray::Array(a)) => arrays.push((i, a)),
                Err(e) => nodes[i] = literal(element(e)),
            }
        }
        if arrays.is_empty() {
            return Some(self.evaluate_one(kind, &nodes, cell));
        }
        let rows = arrays.iter().map(|(_, a)| a.len()).max().unwrap_or(0);
        let columns = arrays
            .iter()
            .map(|(_, a)| a.first().map_or(0, Vec::len))
            .max()
            .unwrap_or(0);
        let mut result = Vec::with_capacity(rows);
        for row in 0..rows {
            let mut data = Vec::with_capacity(columns);
            for column in 0..columns {
                for (i, a) in &arrays {
                    // A single row or column repeats; past the end is #N/A.
                    let r = a.get(if a.len() == 1 { 0 } else { row });
                    let value = r.and_then(|r| r.get(if r.len() == 1 { 0 } else { column }));
                    nodes[*i] = literal(value.cloned().unwrap_or(ArrayNode::Error(Error::NA)));
                }
                data.push(element(self.evaluate_one(kind, &nodes, cell)));
            }
            result.push(data);
        }
        Some(CalcResult::Array(result))
    }
}

//! PPEW: evaluate only the formulas that depend on the edited cells.
//!
//! What a formula can read is taken from its parsed tree, not from what the
//! last run happened to read, so it is a superset whichever branch is taken.
//! A formula whose reads can't be told from the tree (INDIRECT, OFFSET, ...)
//! is run on every edit. Workbooks with a formula that fills more than one
//! cell are evaluated in full.

use std::collections::{HashMap, HashSet};

use crate::{
    evaluation::{CellKey, CellState},
    expressions::token::Error,
    expressions::{parser::Node, types::CellReferenceIndex},
    functions::Function,
    model::{Model, ParsedDefinedName},
    types::{ArrayKind, Cell, FormulaValue},
};

/// `(sheet, first row, first column, last row, last column)`
type Rect = (u32, i32, i32, i32, i32);

/// How much of what a formula reads its tree tells. Later is worse.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Reads {
    All,
    /// It may read more cells, or state that is not a cell.
    Partly,
    /// It may change with nothing edited (time, random numbers), or cannot be told.
    Unknown,
}

/// The formula cells an edit can change, see `Model::affected_by`.
#[derive(Default)]
pub struct Affected {
    /// They read an edited cell, or change by themselves.
    pub certain: HashSet<(u32, i32, i32)>,
    /// They may read an edited cell; the trees do not say.
    pub unsure: HashSet<(u32, i32, i32)>,
}

/// Ranges up to this many rows are indexed by row; taller ones are scanned.
const SHORT_RANGE_ROWS: i32 = 8;

#[derive(Default)]
struct Readers {
    by_row: HashMap<(u32, i32), Vec<(Rect, usize)>>,
    tall: HashMap<Rect, Vec<usize>>,
}

impl Readers {
    fn add(&mut self, rect: Rect, reader: usize) {
        let (sheet, r1, _, r2, _) = rect;
        if r2 - r1 < SHORT_RANGE_ROWS {
            for row in r1..=r2 {
                self.by_row
                    .entry((sheet, row))
                    .or_default()
                    .push((rect, reader));
            }
        } else {
            self.tall.entry(rect).or_default().push(reader);
        }
    }
}

fn contains((sheet, r1, c1, r2, c2): Rect, cell: CellKey) -> bool {
    sheet == cell.0 && (r1..=r2).contains(&cell.1) && (c1..=c2).contains(&cell.2)
}

/// The rectangle a plain reference or range argument stands for in `cell`.
fn rect_of(node: &Node, cell: CellReferenceIndex) -> Option<Rect> {
    let at = |absolute: bool, value: i32, base: i32| if absolute { value } else { base + value };
    match node {
        Node::ReferenceKind {
            sheet_index,
            absolute_row,
            absolute_column,
            row,
            column,
            ..
        } => {
            let r = at(*absolute_row, *row, cell.row);
            let c = at(*absolute_column, *column, cell.column);
            Some((*sheet_index, r, c, r, c))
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
        } => {
            let r1 = at(*absolute_row1, *row1, cell.row);
            let c1 = at(*absolute_column1, *column1, cell.column);
            let r2 = at(*absolute_row2, *row2, cell.row);
            let c2 = at(*absolute_column2, *column2, cell.column);
            Some((*sheet_index, r1.min(r2), c1.min(c2), r1.max(r2), c1.max(c2)))
        }
        _ => None,
    }
}

impl Model<'_> {
    /// Gives the same values as `evaluate`, provided that every formula held
    /// its value before the cells in `changed` were edited, and that nothing
    /// else was edited.
    pub fn evaluate_changed(&mut self, changed: &[(u32, i32, i32)]) {
        let _date = self.date_scope();
        let Some((formulas, dirty)) = self.dirty_formulas(changed) else {
            return self.evaluate();
        };
        let state = &mut self.evaluation;
        state.cells.clear();
        for (i, cell) in formulas.iter().enumerate() {
            if !dirty[i] {
                state
                    .cells
                    .insert((cell.sheet, cell.row, cell.column), CellState::Evaluated);
            }
        }
        state.stack.clear();
        state.seen.clear();
        state.seen_ranges.clear();
        state.restart = None;
        state.depth = 0;
        state.unwinding = false;
        state.circular.clear();
        state.in_pass = true;
        // A HYPERLINK formula that was typed over takes its link with it.
        for key in changed {
            self.links.remove(key);
        }
        self.clear_variable_stack();
        self.clear_lambdas();
        let mut spilled = false;
        for (cell, dirty) in formulas.into_iter().zip(dirty) {
            if dirty {
                self.evaluation.root = Some(cell);
                self.evaluate_cell(cell);
                // Cells it now writes to have readers that did not run.
                spilled |= matches!(
                    self.fetch_cell(cell).as_deref(),
                    Some(Cell::ArrayFormula { r, .. }) if *r != (1, 1)
                );
            }
        }
        self.evaluation.in_pass = false;
        self.evaluation.root = None;
        if self.evaluation.restart.take().is_some() || spilled {
            return self.evaluate();
        }
        self.evaluate_conditional_formatting();
    }

    /// Every formula cell and whether it has to run again. `None` when only a
    /// full evaluation will do, or would be no slower.
    fn dirty_formulas(
        &self,
        changed: &[(u32, i32, i32)],
    ) -> Option<(Vec<CellReferenceIndex>, Vec<bool>)> {
        let formulas = self.formula_positions();
        let mut readers = Readers::default();
        let mut index = HashMap::new();
        let mut queue: Vec<CellKey> = changed.to_vec();
        let mut dirty = vec![false; formulas.len()];
        let mut rects = Vec::new();
        for (i, &cell) in formulas.iter().enumerate() {
            let key = (cell.sheet, cell.row, cell.column);
            index.insert(key, i);
            let (formula, stale) = match self.fetch_cell(cell).as_deref() {
                Some(Cell::CellFormula { f, v, .. }) => {
                    (*f, matches!(v, FormulaValue::Unevaluated))
                }
                // A formula that could spill but holds one value only. One
                // that is blocked (#SPILL!) waits for cells it does not name,
                // so it runs every time.
                Some(Cell::ArrayFormula {
                    f,
                    v,
                    r: (1, 1),
                    kind: ArrayKind::Dynamic,
                    ..
                }) => (
                    *f,
                    matches!(
                        v,
                        FormulaValue::Unevaluated
                            | FormulaValue::Error {
                                ei: Error::SPILL,
                                ..
                            }
                    ),
                ),
                _ => return None,
            };
            // A pinned cell never changes by itself and reads nothing.
            let pinned = self.pinned.contains_key(&key);
            let mut always = stale;
            if !pinned {
                let node = &self.parsed_formulas[cell.sheet as usize][formula as usize].0;
                rects.clear();
                always |= self.reads(node, cell, &mut rects) != Reads::All;
                for &rect in &rects {
                    readers.add(rect, i);
                }
            }
            if always {
                dirty[i] = true;
                queue.push(key);
            }
        }
        let edited: HashSet<CellKey> = changed.iter().copied().collect();
        for key in &edited {
            if let Some(&i) = index.get(key) {
                dirty[i] = true;
            }
        }
        let mut count = dirty.iter().filter(|d| **d).count();
        while let Some(cell) = queue.pop() {
            if count > formulas.len() / 2 {
                return None;
            }
            let mut wake = |i: usize| {
                if !dirty[i] {
                    dirty[i] = true;
                    count += 1;
                    let f = formulas[i];
                    queue.push((f.sheet, f.row, f.column));
                }
            };
            if let Some(list) = readers.by_row.get(&(cell.0, cell.1)) {
                for &(rect, i) in list {
                    if contains(rect, cell) {
                        wake(i);
                    }
                }
            }
            readers.tall.retain(|&rect, list| {
                let hit = contains(rect, cell);
                if hit {
                    list.iter().for_each(|&i| wake(i));
                }
                !hit
            });
        }
        Some((formulas, dirty))
    }

    /// Which formulas can have another value once the cells in `changed` were
    /// edited. Nothing is evaluated.
    pub fn affected_by(&self, changed: &[(u32, i32, i32)]) -> Affected {
        let formulas = self.formula_positions();
        let key = |i: usize| (formulas[i].sheet, formulas[i].row, formulas[i].column);
        let mut readers = Readers::default();
        let (mut partly, mut unknown) = (Vec::new(), Vec::new());
        let mut arrays = false;
        let mut rects = Vec::new();
        for (i, &cell) in formulas.iter().enumerate() {
            let formula = match self.fetch_cell(cell).as_deref() {
                Some(Cell::CellFormula { f, .. }) => *f,
                Some(Cell::ArrayFormula { f, r, kind, .. }) => {
                    // The cells it fills, now or before, have readers of their own.
                    arrays |= *r != (1, 1) || matches!(kind, ArrayKind::Dynamic);
                    *f
                }
                _ => continue,
            };
            if self.pinned.contains_key(&key(i)) {
                continue;
            }
            rects.clear();
            let node = &self.parsed_formulas[cell.sheet as usize][formula as usize].0;
            match self.reads(node, cell, &mut rects) {
                Reads::All => {}
                Reads::Partly => partly.push(key(i)),
                Reads::Unknown => unknown.push(key(i)),
            }
            for &rect in &rects {
                readers.add(rect, i);
            }
        }
        if arrays {
            partly = (0..formulas.len()).map(key).collect();
        }
        // What changes by itself may be what the others read.
        if !unknown.is_empty() {
            unknown.append(&mut partly);
        }
        let mut seen: HashSet<CellKey> = HashSet::new();
        let mut reach = |seeds: Vec<CellKey>| {
            let mut found: HashSet<CellKey> = HashSet::new();
            let mut queue: Vec<CellKey> = seeds.into_iter().filter(|c| seen.insert(*c)).collect();
            while let Some(cell) = queue.pop() {
                found.insert(cell);
                let mut wake = |i: usize| {
                    if seen.insert(key(i)) {
                        queue.push(key(i));
                    }
                };
                if let Some(list) = readers.by_row.get(&(cell.0, cell.1)) {
                    for &(rect, i) in list {
                        if contains(rect, cell) {
                            wake(i);
                        }
                    }
                }
                readers.tall.retain(|&rect, list| {
                    let hit = contains(rect, cell);
                    if hit {
                        list.iter().for_each(|&i| wake(i));
                    }
                    !hit
                });
            }
            found
        };
        unknown.extend(changed);
        Affected {
            certain: reach(unknown),
            unsure: reach(partly),
        }
    }

    /// Whether the nodes each name one rectangle, all of the same size.
    fn same_size<'n>(
        &self,
        nodes: impl Iterator<Item = &'n Node>,
        cell: CellReferenceIndex,
    ) -> bool {
        let mut first = None;
        let mut rects = Vec::new();
        for node in nodes {
            rects.clear();
            let (Reads::All, &[(_, r1, c1, r2, c2)]) =
                (self.reads(node, cell, &mut rects), &rects[..])
            else {
                return false;
            };
            if *first.get_or_insert((r2 - r1, c2 - c1)) != (r2 - r1, c2 - c1) {
                return false;
            }
        }
        true
    }

    /// Collects what `node` can read into `out`, and how much of it that is.
    fn reads(&self, node: &Node, cell: CellReferenceIndex, out: &mut Vec<Rect>) -> Reads {
        use Node::*;
        let sized = |same: bool| if same { Reads::All } else { Reads::Partly };
        match node {
            ReferenceKind { .. } | RangeKind { .. } => {
                out.extend(rect_of(node, cell));
                Reads::All
            }
            FunctionKind { kind, args } => {
                let known = match kind {
                    Function::Now
                    | Function::Today
                    | Function::Rand
                    | Function::Randbetween
                    | Function::Randarray => Reads::Unknown,
                    Function::Indirect
                    | Function::Offset
                    | Function::Cell
                    | Function::Info
                    // Depends on which rows are hidden, which is not a cell.
                    | Function::Subtotal => Reads::Partly,
                    // These walk one range and read the others at the same
                    // offsets, however small those were written.
                    Function::Sumif | Function::Averageif => {
                        sized(self.same_size(args.iter().step_by(2), cell))
                    }
                    Function::Sumifs
                    | Function::Averageifs
                    | Function::Maxifs
                    | Function::Minifs => {
                        let ranges = args.iter().take(1).chain(args.iter().skip(1).step_by(2));
                        sized(self.same_size(ranges, cell))
                    }
                    Function::Countifs => {
                        sized(self.same_size(args.iter().step_by(2), cell))
                    }
                    _ => Reads::All,
                };
                args.iter()
                    .fold(known, |k, a| k.max(self.reads(a, cell, out)))
            }
            DefinedNameKind((name, scope, _)) => match self.get_parsed_defined_name(name, *scope) {
                Ok(Some(ParsedDefinedName::CellReference(r))) => {
                    out.push((r.sheet, r.row, r.column, r.row, r.column));
                    Reads::All
                }
                Ok(Some(ParsedDefinedName::RangeReference(r))) => {
                    out.push((
                        r.left.sheet,
                        r.left.row,
                        r.left.column,
                        r.right.row,
                        r.right.column,
                    ));
                    Reads::All
                }
                Ok(Some(ParsedDefinedName::LambdaDefinition(..))) => Reads::Unknown,
                // Always #NAME?
                _ => Reads::All,
            },
            OpConcatenateKind { left, right }
            | OpSumKind { left, right, .. }
            | OpProductKind { left, right, .. }
            | OpPowerKind { left, right }
            | CompareKind { left, right, .. } => {
                self.reads(left, cell, out).max(self.reads(right, cell, out))
            }
            UnaryKind { right, .. } => self.reads(right, cell, out),
            ImplicitIntersection { child, .. } => self.reads(child, cell, out),
            BooleanKind(_)
            | NumberKind(_)
            | StringKind(_)
            | ArrayKind(_)
            | ErrorKind(_)
            | EmptyArgKind
            | NamedVariableKind { .. }
            | WrongReferenceKind { .. }
            | WrongRangeKind { .. }
            | ParseErrorKind { .. }
            // Always #NAME?
            | TableNameKind(_) => Reads::All,
            // `A1:INDEX(..)` covers cells that neither end names, and the
            // others reach through names this walk does not follow.
            OpRangeKind { left, right } => (self.reads(left, cell, out))
                .max(self.reads(right, cell, out))
                .max(Reads::Partly),
            SpillRangeOperator { .. } => Reads::Partly,
            NamedFunctionKind { id, name, args } => {
                let lambda = |(key, d): (&(Option<u32>, String), &ParsedDefinedName)| {
                    matches!(d, ParsedDefinedName::LambdaDefinition(..))
                        && key.1.to_lowercase() == name.to_lowercase()
                };
                // A name that is no lambda (a VBA function) is always #NAME?
                let known = if id.is_some() || self.parsed_defined_names.iter().any(lambda) {
                    Reads::Unknown
                } else {
                    Reads::All
                };
                args.iter()
                    .fold(known, |k, a| k.max(self.reads(a, cell, out)))
            }
            LambdaDefKind { .. } | LambdaCallKind { .. } => Reads::Unknown,
        }
    }
}

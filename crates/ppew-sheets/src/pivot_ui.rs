//! 右パネルの「ピボット」の欄の決まり（SH-M4-5、PLAN sheets M4-T04、AC-022・AC-023）。
//! どのピボットに当たるか・行・列・値・フィルターの4つの箱の中身・ドラッグの落とし先・操作の作り方。
//! ウィンドウなしでテストできる（描画とドラッグの配線は main.rs）。
//!
//! 変更はすべて `Edit::SetPivotFields`・`Edit::SetPivotGrandTotals`（1歩で元に戻る）、更新は `Edit::RefreshPivot`。断られた文言は
//! そのまま通知に出す（`Book::apply_structure`）。
//! 仮決め（自走）:
//! - 「Σ 値」は箱に出さず動かせない。値が2つ以上なら ppew-sml が列の最後に置く（行や途中に置く形は
//!   集計できないため）。
//! - 値を足す・集計の種類を変えると名前は日本語版 Excel の形「合計 / 売上」に付け直す。足すときの
//!   集計は、数値だけの列なら合計・それ以外は個数（Excel と同じ）。
//! - 値の箱から行・列・フィルターへ運ぶと値から外す（Excel と同じく移す）。
//! - フィルターで選べるのは1項目か「(すべて)」だけ（`hidden` を変える操作は ppew-sml に無い）。
//! - 作るとき（SH-M4-7b）: 範囲は並べ替えと同じ決め方（1セルなら周りの表）。新しいシートを表示中の
//!   シートの左に足して置く（Excel と同じ）。フィールドは空で作り、右パネルで置いてもらう。

use ppew_sml::{
    AxisField, CacheValue, DataField, Edit, PageField, PivotDest, PivotTable, Subtotal,
};

use crate::ui_layout::Rect;

use crate::sheet_view::Book;

/// フィルターの項目の一覧に出す数の上限（残りは数だけ出す）。
pub const PAGE_ITEMS_SHOWN: usize = 100;
pub const NO_ITEMS: &str =
    "このフィールドは項目を選べません（数値の列や、更新で足した列は共有項目がありません）";
pub const NOT_ON_PIVOT: &str = "ピボットテーブルのセルを選んでから使ってください";
pub const NO_SOURCE: &str = "ピボットテーブルにする表のセルを選んでから使ってください";

/// 範囲（0 始まり、1行目が見出し）から、表示中のシート `active` の左に新しいシートを足して置く操作。
/// フィールドは空（右パネルで置く）。
pub fn add_edit(active: usize, source: &Rect) -> Edit {
    let sheet = u32::try_from(active).unwrap_or(u32::MAX);
    Edit::AddPivot {
        source_sheet: sheet,
        source: crate::format_panel::cell_range(source),
        dest: PivotDest::NewSheet {
            at: sheet,
            name: None,
        },
        rows: Vec::new(),
        cols: Vec::new(),
        pages: Vec::new(),
        data: Vec::new(),
    }
}

/// 4つの箱。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    Rows,
    Cols,
    Values,
    Filters,
}

impl Area {
    pub const ALL: [Area; 4] = [Area::Filters, Area::Cols, Area::Rows, Area::Values];

    pub fn label(self) -> &'static str {
        match self {
            Area::Rows => "行",
            Area::Cols => "列",
            Area::Values => "値",
            Area::Filters => "フィルター",
        }
    }
}

/// 選べる集計の種類と名前（右パネルの並び）。
pub fn subtotals() -> [(Subtotal, &'static str); 5] {
    [
        (Subtotal::Sum, "合計"),
        (Subtotal::Count, "個数"),
        (Subtotal::Average, "平均"),
        (Subtotal::Max, "最大"),
        (Subtotal::Min, "最小"),
    ]
}

pub fn subtotal_label(s: &Subtotal) -> &str {
    match s {
        Subtotal::Other(n) => n,
        _ => subtotals()
            .into_iter()
            .find(|(k, _)| k == s)
            .map_or("", |(_, l)| l),
    }
}

/// ドラッグで運ぶフィールド（元の箱と位置。フィールドの一覧からなら None）。
#[derive(Clone, Debug, PartialEq)]
pub struct DraggedField {
    pub field: u32,
    pub from: Option<(Area, usize)>,
    pub name: String,
}

/// 落とした先。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropAt {
    /// 箱の空いたところ（最後に足す）。
    Box(Area),
    /// 箱の中の i 番目の札（その前に差し込む）。
    Chip(Area, usize),
    /// フィールドの一覧（箱から外す）。
    List,
}

pub(crate) const INTO_PIVOT: &str =
    "ピボットテーブルの中は書き換えられません（元の表を直して「更新」してください）";

/// 表と、その上のフィルターの欄（表と1行空ける。ppew-sml の `footprint` と同じ）に (row, col)
/// （1 始まり）が入るピボットの番号。
pub fn hit(pivots: &[PivotTable], row: i32, col: i32) -> Option<usize> {
    pivots
        .iter()
        .position(|t| overlaps(t, (row, col, row, col)))
}

/// 範囲 (r0, c0, r1, c1)（1 始まり）が表かフィルターの欄に重なるか。
fn overlaps(t: &PivotTable, (ar0, ac0, ar1, ac1): (i32, i32, i32, i32)) -> bool {
    let (r0, c0, r1, c1) = t.location;
    let n = t.pages.len() as i32;
    let cross = |a: i32, b: i32, x: i32, y: i32| ar0 <= x && a <= ar1 && ac0 <= y && b <= ac1;
    cross(r0, c0, r1, c1) || (n > 0 && cross(r0 - 1 - n, c0, r0 - 2, c0 + 1))
}

pub fn field_name(t: &PivotTable, f: u32) -> String {
    t.cache
        .fields
        .get(f as usize)
        .map_or_else(|| format!("フィールド {}", f + 1), |x| x.name.clone())
}

pub fn item_text(v: &CacheValue) -> String {
    match v {
        CacheValue::Missing => "(空白)".into(),
        CacheValue::Number(n) => n.to_string(),
        CacheValue::Text(s) | CacheValue::Error(s) => s.clone(),
        CacheValue::Date(s) => ppew_sml::date_label(s),
        CacheValue::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
    }
}

/// フィルターで選べる項目（共有項目の番号と表記）。共有項目が無ければ選べない旨。
pub fn page_items(t: &PivotTable, f: u32) -> Result<Vec<(u32, String)>, &'static str> {
    let items = t
        .cache
        .fields
        .get(f as usize)
        .map_or(&[][..], |x| &x.items[..]);
    if items.is_empty() {
        return Err(NO_ITEMS);
    }
    Ok(items
        .iter()
        .enumerate()
        .map(|(i, v)| (i as u32, item_text(v)))
        .collect())
}

fn data_field(t: &PivotTable, field: u32, subtotal: Subtotal) -> DataField {
    DataField {
        name: format!("{} / {}", subtotal_label(&subtotal), field_name(t, field)),
        field,
        subtotal,
    }
}

/// 値に足すときの集計（数値だけの列なら合計、文字などが混ざれば個数）。
fn default_subtotal(t: &PivotTable, field: u32) -> Subtotal {
    let text = t.cache.records.iter().any(|r| {
        !matches!(
            r.get(field as usize),
            None | Some(CacheValue::Missing | CacheValue::Number(_))
        )
    });
    if text { Subtotal::Count } else { Subtotal::Sum }
}

/// 4つの箱の中身（「Σ 値」は除く）。
#[derive(Clone, Debug, PartialEq)]
pub struct Boxes {
    pub rows: Vec<u32>,
    pub cols: Vec<u32>,
    pub pages: Vec<PageField>,
    pub data: Vec<DataField>,
}

fn fields(a: &[AxisField]) -> Vec<u32> {
    a.iter()
        .filter_map(|f| match f {
            AxisField::Field(x) => Some(*x),
            AxisField::Values => None,
        })
        .collect()
}

impl Boxes {
    pub fn of(t: &PivotTable) -> Self {
        Self {
            rows: fields(&t.rows),
            cols: fields(&t.cols),
            pages: t.pages.clone(),
            data: t.data.clone(),
        }
    }

    pub fn len(&self, a: Area) -> usize {
        match a {
            Area::Rows => self.rows.len(),
            Area::Cols => self.cols.len(),
            Area::Values => self.data.len(),
            Area::Filters => self.pages.len(),
        }
    }

    pub fn field_at(&self, a: Area, i: usize) -> Option<u32> {
        match a {
            Area::Rows => self.rows.get(i).copied(),
            Area::Cols => self.cols.get(i).copied(),
            Area::Values => self.data.get(i).map(|d| d.field),
            Area::Filters => self.pages.get(i).map(|p| p.field),
        }
    }

    /// 行・列・フィルターのどれかに置いてあるか（値は別）。
    pub fn on_axis(&self, f: u32) -> Option<Area> {
        [Area::Rows, Area::Cols, Area::Filters]
            .into_iter()
            .find(|&a| (0..self.len(a)).any(|i| self.field_at(a, i) == Some(f)))
    }

    /// i 番目を外す。外したら true。
    pub fn remove(&mut self, a: Area, i: usize) -> bool {
        if i >= self.len(a) {
            return false;
        }
        match a {
            Area::Rows => {
                self.rows.remove(i);
            }
            Area::Cols => {
                self.cols.remove(i);
            }
            Area::Values => {
                self.data.remove(i);
            }
            Area::Filters => {
                self.pages.remove(i);
            }
        }
        true
    }

    /// 箱の中で1つ上（前）・下（後）へ。動いたら true。
    pub fn shift(&mut self, a: Area, i: usize, up: bool) -> bool {
        let j = if up { i.checked_sub(1) } else { Some(i + 1) };
        let Some(j) = j.filter(|&j| j < self.len(a) && i < self.len(a)) else {
            return false;
        };
        match a {
            Area::Rows => self.rows.swap(i, j),
            Area::Cols => self.cols.swap(i, j),
            Area::Values => self.data.swap(i, j),
            Area::Filters => self.pages.swap(i, j),
        }
        true
    }

    /// `field` を `to` の `at`（None は最後）に置く。`from` は運んだ元の箱と位置（その箱から外す）。
    /// 行・列・フィルターは同じフィールドを1か所にしか置けないので、ほかの2つからは外す。値は重ねて置ける。
    /// 変わったら true。
    pub fn place(
        &mut self,
        t: &PivotTable,
        field: u32,
        from: Option<(Area, usize)>,
        to: Area,
        at: Option<usize>,
    ) -> bool {
        if field as usize >= t.cache.fields.len() {
            return false;
        }
        let before = self.clone();
        let mut at = at;
        let mut item = self
            .pages
            .iter()
            .find(|p| p.field == field)
            .and_then(|p| p.item);
        let mut moved = None;
        if let Some((a, i)) = from {
            if self.field_at(a, i) != Some(field) {
                return false;
            }
            if a == Area::Values {
                moved = self.data.get(i).cloned();
            }
            self.remove(a, i);
            if a == to {
                at = at.map(|x| if x > i { x - 1 } else { x });
            }
        }
        if to == Area::Values {
            let d = moved.unwrap_or_else(|| data_field(t, field, default_subtotal(t, field)));
            let at = at.unwrap_or(self.data.len()).min(self.data.len());
            self.data.insert(at, d);
            return *self != before;
        }
        // 置く箱にもうあれば、外した後の位置に合わせる
        if let Some(j) = (0..self.len(to)).find(|&j| self.field_at(to, j) == Some(field)) {
            at = at.map(|x| if x > j { x - 1 } else { x });
        }
        if to != Area::Filters {
            item = None;
        }
        self.rows.retain(|&f| f != field);
        self.cols.retain(|&f| f != field);
        self.pages.retain(|p| p.field != field);
        let at = at.unwrap_or(self.len(to)).min(self.len(to));
        match to {
            Area::Rows => self.rows.insert(at, field),
            Area::Cols => self.cols.insert(at, field),
            _ => self.pages.insert(at, PageField { field, item }),
        }
        *self != before
    }

    /// ドラッグを落とした。変わったら true。
    pub fn drop_field(&mut self, t: &PivotTable, d: &DraggedField, at: DropAt) -> bool {
        match at {
            DropAt::Box(a) => self.place(t, d.field, d.from, a, None),
            DropAt::Chip(a, i) => self.place(t, d.field, d.from, a, Some(i)),
            DropAt::List => d
                .from
                .is_some_and(|(a, i)| self.field_at(a, i) == Some(d.field) && self.remove(a, i)),
        }
    }

    /// 値の i 番目の集計の種類を変える（名前も付け直す）。
    pub fn set_subtotal(&mut self, t: &PivotTable, i: usize, s: Subtotal) -> bool {
        match self.data.get_mut(i) {
            Some(d) if d.subtotal != s => {
                *d = data_field(t, d.field, s);
                true
            }
            _ => false,
        }
    }

    /// フィルターの i 番目で選ぶ項目（None は「(すべて)」）。
    pub fn set_page_item(&mut self, i: usize, item: Option<u32>) -> bool {
        match self.pages.get_mut(i) {
            Some(p) if p.item != item => {
                p.item = item;
                true
            }
            _ => false,
        }
    }

    pub fn edit(&self, sheet: u32, index: usize) -> Edit {
        let axis = |v: &[u32]| v.iter().map(|&f| AxisField::Field(f)).collect();
        Edit::SetPivotFields {
            sheet,
            index,
            rows: axis(&self.rows),
            cols: axis(&self.cols),
            pages: self.pages.clone(),
            data: self.data.clone(),
        }
    }
}

impl Book {
    /// 選んだセルが当たるピボット（シートと番号）。
    pub fn pivot_here(&self) -> Option<(u32, usize)> {
        let sheet = self.active as u32;
        let wb = &self.doc.as_ref()?.wb;
        let (r, c) = self.state.sel;
        let n = |v: usize| i32::try_from(v + 1).ok();
        hit(wb.pivots(sheet), n(r)?, n(c)?).map(|i| (sheet, i))
    }

    /// シート `sheet` の範囲 `r`（0 始まり）がピボットに重なるか（書き換えを断る所で使う）。
    pub(crate) fn in_pivot(&self, sheet: usize, r: &Rect) -> bool {
        let range = crate::clipboard::cell_range(r);
        self.doc.as_ref().is_some_and(|d| {
            let pivots = d.wb.pivots(sheet as u32);
            pivots.iter().any(|t| overlaps(t, range))
        })
    }

    /// 選んだセルが当たるピボット。
    pub fn current_pivot(&self) -> Option<&PivotTable> {
        let (s, i) = self.pivot_here()?;
        self.doc.as_ref()?.wb.pivots(s).get(i)
    }

    /// ピボットの欄で変更・更新できるか（閲覧モード・計算のモデルが無い本は見るだけ）。
    pub fn can_edit_pivot(&self) -> bool {
        self.doc.is_some() && !self.reader && self.pivot_here().is_some()
    }

    /// 箱の中身を変えて当てる。変わらなければ何もしない。当てたら true。
    pub fn pivot_change(&mut self, f: impl FnOnce(&mut Boxes, &PivotTable) -> bool) -> bool {
        if !self.can_edit_pivot() {
            return false;
        }
        self.leave_field();
        if !self.commit_edit() {
            return false;
        }
        let Some((sheet, index)) = self.pivot_here() else {
            return false;
        };
        let Some(t) = self.current_pivot().cloned() else {
            return false;
        };
        let mut b = Boxes::of(&t);
        if !f(&mut b, &t) {
            return false;
        }
        self.apply_pivot(b.edit(sheet, index), sheet, index)
    }

    /// 総計の行と列を出しているか（両方出しているときだけ）。
    pub fn pivot_grand_totals(t: &PivotTable) -> bool {
        t.layout.row_grand_totals && t.layout.col_grand_totals
    }

    /// 総計の行と列をまとめて切り替える。当てたら true。
    pub fn toggle_pivot_grand_totals(&mut self) -> bool {
        if !self.can_edit_pivot() {
            return false;
        }
        self.leave_field();
        if !self.commit_edit() {
            return false;
        }
        let Some((sheet, index)) = self.pivot_here() else {
            return false;
        };
        let Some(show) = self.current_pivot().map(|t| !Self::pivot_grand_totals(t)) else {
            return false;
        };
        let edit = Edit::SetPivotGrandTotals { sheet, index, show };
        self.apply_pivot(edit, sheet, index)
    }

    /// 当てる。表が縮んで選んだセルが外れたら、表の左上を選び直す（欄を開いたままにする）。
    fn apply_pivot(&mut self, edit: Edit, sheet: u32, index: usize) -> bool {
        if !self.apply_structure(edit) {
            return false;
        }
        if self.pivot_here().is_none() {
            let at = self.doc.as_ref().and_then(|d| {
                let (r, c, _, _) = d.wb.pivots(sheet).get(index)?.location;
                Some((usize::try_from(r - 1).ok()?, usize::try_from(c - 1).ok()?))
            });
            if let Some(at) = at {
                self.sel.collapse();
                self.state.sel = at;
            }
        }
        true
    }

    /// 閲覧モードで右パネルを出すか（検索の欄を開いているか、ピボットの欄を見せるとき）。
    pub fn reader_panel(&self) -> bool {
        self.find.open || self.explain.is_some() || self.pivot_here().is_some()
    }

    /// 選んだ範囲（1セルなら周りの表）からピボットを作り、足したシートで表の左上を選ぶ（右パネルに
    /// ピボットの欄が出る）。断られたら文言を通知に出して false。
    pub fn add_pivot(&mut self) -> bool {
        if self.doc.is_none() || self.reader {
            return false;
        }
        self.leave_field();
        if !self.commit_edit() {
            return false;
        }
        let Some(src) = self.sort_target() else {
            self.notice = Some(NO_SOURCE.into());
            return false;
        };
        let at = self.active;
        if !self.apply_sheet_op(add_edit(at, &src)) {
            return false;
        }
        let top = self.doc.as_ref().and_then(|d| {
            let (r, c, _, _) = d.wb.pivots(at as u32).first()?.location;
            Some((usize::try_from(r - 1).ok()?, usize::try_from(c - 1).ok()?))
        });
        if let Some(top) = top {
            self.sel.collapse();
            self.state.sel = top;
        }
        true
    }

    /// 「更新」: 元の範囲から読み直して集計し直す。当てたら true。
    pub fn refresh_pivot(&mut self) -> bool {
        if self.doc.is_none() || self.reader {
            return false;
        }
        self.leave_field();
        if !self.commit_edit() {
            return false;
        }
        let Some((sheet, index)) = self.pivot_here() else {
            self.notice = Some(NOT_ON_PIVOT.into());
            return false;
        };
        self.apply_pivot(Edit::RefreshPivot { sheet, index }, sheet, index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::CellSource;
    use crate::sheet_view::load;
    use ppew_sml::Value;
    use std::path::Path;

    fn book() -> Book {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (grids, w, f, prints, doc) = load(&dir.join("../../tests/fixtures/pivot_basic.xlsx"))
            .unwrap_or_else(|e| panic!("{e}"));
        let sheets = grids
            .into_iter()
            .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
            .collect();
        let mut b = Book::from_parts(sheets, &w, f, prints, Some(doc))
            .unwrap_or_else(|| panic!("開けるはず"));
        b.notice = None;
        b.click_tab(1, 1);
        b
    }

    fn table(b: &Book, i: usize) -> PivotTable {
        b.doc
            .as_ref()
            .and_then(|d| d.wb.pivots(1).get(i).cloned())
            .unwrap_or_else(|| panic!("ピボット {i} が無い"))
    }

    fn value(b: &Book, r: i32, c: i32) -> Value {
        b.doc.as_ref().map_or(Value::Empty, |d| d.wb.value(1, r, c))
    }

    fn dragged(field: u32, from: Option<(Area, usize)>) -> DraggedField {
        DraggedField {
            field,
            from,
            name: String::new(),
        }
    }

    #[test]
    fn pivot_ui_hit_covers_table_and_filter_edges() {
        let b = book();
        let wb = &b.doc.as_ref().unwrap_or_else(|| panic!("doc")).wb;
        let p = wb.pivots(1);
        // 表1: (3,1)-(6,6)、フィルター1つ → 1 行目の A・B。表2: (3,8)-(6,9)
        for (r, c, want) in [
            (3, 1, Some(0)),
            (6, 6, Some(0)),
            (3, 6, Some(0)),
            (6, 1, Some(0)),
            (7, 1, None),
            (6, 7, None),
            (1, 1, Some(0)),
            (1, 2, Some(0)),
            (1, 3, None),
            (2, 1, None),
            (0, 1, None),
            (3, 8, Some(1)),
            (6, 9, Some(1)),
            (2, 8, None),
            (3, 10, None),
            (7, 9, None),
        ] {
            assert_eq!(hit(p, r, c), want, "({r},{c})");
        }
        assert_eq!(hit(wb.pivots(0), 3, 1), None);
    }

    #[test]
    fn pivot_ui_panel_shows_only_the_selected_thing() {
        use crate::chart_edit::ChartSel;
        use crate::format_panel::{Field, PanelKind, PanelPlan};
        let mut b = book();
        let plan = |kind, find, cond| PanelPlan {
            kind,
            find,
            filter: false,
            cond,
            valid: false,
        };
        b.state.sel = (6, 0); // A7: ピボットの外
        assert_eq!(b.panel_plan(), plan(Some(PanelKind::Cell), false, false));
        b.state.sel = (2, 0); // A3: ピボットの中
        assert_eq!(b.panel_plan(), plan(Some(PanelKind::Pivot), false, false));
        // 自分で開いた検索・条件付き書式はピボットの上でも出す。
        b.find.open = true;
        b.open_rules(false);
        assert_eq!(b.panel_plan(), plan(Some(PanelKind::Pivot), true, true));
        // グラフを選ぶとグラフの欄だけ（セルを対象にする欄は出さない）。
        b.chart_sel = Some(ChartSel {
            index: 0,
            drag: None,
        });
        assert_eq!(b.panel_plan(), plan(Some(PanelKind::Chart), true, false));
        // コマンド検索でセルの欄を開いたら、セルの欄を出す。
        b.open_rules(true);
        assert_eq!(b.chart_index(), None, "規則の欄を開くとグラフの選択を外す");
        b.chart_sel = Some(ChartSel {
            index: 0,
            drag: None,
        });
        b.state.sel = (6, 0);
        b.open_field(Field::NumFmt);
        assert_eq!(b.panel_plan().kind, Some(PanelKind::Cell));
        b.leave_field();
        assert_eq!(b.panel_plan().kind, Some(PanelKind::Chart));
        // 閲覧モード: ピボットの上だけピボットの欄、検索は開いている間。
        b.chart_sel = None;
        b.reader = true;
        assert_eq!(b.panel_plan(), plan(None, true, false));
        b.state.sel = (2, 0);
        assert_eq!(b.panel_plan(), plan(Some(PanelKind::Pivot), true, false));
    }

    #[test]
    fn pivot_ui_book_finds_pivot_from_selection() {
        let mut b = book();
        b.state.sel = (2, 0); // A3
        assert_eq!(b.pivot_here(), Some((1, 0)));
        b.state.sel = (5, 8); // I6
        assert_eq!(b.pivot_here(), Some((1, 1)));
        b.state.sel = (6, 0); // A7
        assert_eq!(b.pivot_here(), None);
        assert!(!b.can_edit_pivot());
        b.state.sel = (2, 0);
        b.click_tab(0, 1);
        assert_eq!(b.pivot_here(), None);
    }

    #[test]
    fn pivot_ui_boxes_hide_values_marker() {
        let b = book();
        let t = table(&b, 0);
        let x = Boxes::of(&t);
        assert_eq!(x.rows, vec![0]);
        assert!(x.cols.is_empty(), "Σ 値は出さない");
        assert_eq!(x.pages.len(), 1);
        assert_eq!(x.data.len(), 5);
        assert_eq!(x.on_axis(1), Some(Area::Filters));
        assert_eq!(x.on_axis(2), None);
        match x.edit(1, 0) {
            Edit::SetPivotFields {
                rows, cols, data, ..
            } => {
                assert_eq!(rows, vec![AxisField::Field(0)]);
                assert!(cols.is_empty());
                assert_eq!(data.len(), 5);
            }
            e => panic!("{e:?}"),
        }
    }

    #[test]
    fn pivot_ui_place_moves_between_axes_and_keeps_filter_item() {
        let b = book();
        let t = table(&b, 0);
        let mut x = Boxes::of(&t);
        // 一覧から行へ（フィルターから外れる）
        assert!(x.place(&t, 1, None, Area::Rows, None));
        assert_eq!(x.rows, vec![0, 1]);
        assert!(x.pages.is_empty());
        // 行の先頭へ差し込み
        assert!(x.place(&t, 1, Some((Area::Rows, 1)), Area::Rows, Some(0)));
        assert_eq!(x.rows, vec![1, 0]);
        // 同じ場所に落としても変わらない
        assert!(!x.place(&t, 1, Some((Area::Rows, 0)), Area::Rows, Some(0)));
        assert!(!x.place(&t, 1, Some((Area::Rows, 0)), Area::Rows, Some(1)));
        // 後ろへ: 2 番目（0 の後ろ）
        assert!(x.place(&t, 1, Some((Area::Rows, 0)), Area::Rows, Some(2)));
        assert_eq!(x.rows, vec![0, 1]);
        // 列へ
        assert!(x.place(&t, 0, Some((Area::Rows, 0)), Area::Cols, None));
        assert_eq!((x.rows.clone(), x.cols.clone()), (vec![1], vec![0]));
        // 元の位置が違えば何もしない
        assert!(!x.place(&t, 0, Some((Area::Rows, 0)), Area::Filters, None));
        // 範囲外のフィールド
        assert!(!x.place(&t, 99, None, Area::Rows, None));

        // フィルターの項目は箱の中で動かしても残る
        let mut y = Boxes::of(&t);
        assert_eq!(y.pages[0].item, Some(0));
        assert!(y.place(&t, 0, None, Area::Filters, Some(0)));
        assert_eq!(
            y.pages,
            vec![
                PageField {
                    field: 0,
                    item: None
                },
                PageField {
                    field: 1,
                    item: Some(0)
                }
            ]
        );
        assert!(y.rows.is_empty());
        assert!(y.place(&t, 1, Some((Area::Filters, 1)), Area::Filters, Some(0)));
        assert_eq!(
            y.pages[0],
            PageField {
                field: 1,
                item: Some(0)
            }
        );
        // 一覧からフィルターへ落としても、すでにある項目の選択は残る
        assert!(!y.place(&t, 1, None, Area::Filters, Some(0)));
        assert!(y.place(&t, 1, None, Area::Filters, None));
        assert_eq!(
            y.pages[1],
            PageField {
                field: 1,
                item: Some(0)
            }
        );
        // 行へ移すと選択は消える
        assert!(y.place(&t, 1, None, Area::Rows, None));
        assert!(y.place(&t, 1, None, Area::Filters, None));
        assert_eq!(
            y.pages[1],
            PageField {
                field: 1,
                item: None
            }
        );
    }

    #[test]
    fn pivot_ui_values_repeat_and_move_out() {
        let b = book();
        let t = table(&b, 1);
        let mut x = Boxes::of(&t);
        assert_eq!(x.data.len(), 1);
        // 文字の列は個数、数値の列（共有項目が無くても）は合計
        assert!(x.place(&t, 0, None, Area::Values, None));
        assert_eq!(x.data[1].subtotal, Subtotal::Count);
        assert_eq!(x.data[1].name, "個数 / Region");
        assert!(x.place(&t, 2, None, Area::Values, Some(0)));
        assert_eq!(x.data[0].subtotal, Subtotal::Sum);
        assert_eq!(x.data[0].name, "合計 / Sales");
        // 同じフィールドを重ねて置ける（行にも置いたまま）
        assert!(x.place(&t, 1, None, Area::Values, None));
        assert_eq!(x.rows, vec![1]);
        assert_eq!(x.data.len(), 4);
        // 値の中の並べ替えは集計の種類と名前を保つ
        let first = x.data[0].clone();
        assert!(x.place(&t, 2, Some((Area::Values, 0)), Area::Values, None));
        assert_eq!(x.data.last(), Some(&first));
        // 値から行へ運ぶと値から外れる
        let n = x.data.len();
        assert!(x.place(&t, 2, Some((Area::Values, n - 1)), Area::Rows, None));
        assert_eq!(x.data.len(), n - 1);
        assert_eq!(x.rows, vec![1, 2]);
    }

    #[test]
    fn pivot_ui_drop_targets_remove_shift_and_subtotal() {
        let b = book();
        let t = table(&b, 0);
        let mut x = Boxes::of(&t);
        assert!(x.drop_field(&t, &dragged(2, None), DropAt::Box(Area::Cols)));
        assert_eq!(x.cols, vec![2]);
        assert!(x.drop_field(&t, &dragged(3, None), DropAt::Chip(Area::Cols, 0)));
        assert_eq!(x.cols, vec![3, 2]);
        // 一覧へ落とすと外す。一覧から一覧へは何もしない
        assert!(!x.drop_field(&t, &dragged(3, None), DropAt::List));
        assert!(!x.drop_field(&t, &dragged(2, Some((Area::Cols, 0))), DropAt::List));
        assert!(x.drop_field(&t, &dragged(3, Some((Area::Cols, 0))), DropAt::List));
        assert_eq!(x.cols, vec![2]);

        assert!(x.shift(Area::Values, 1, true));
        assert_eq!(x.data[0].name, "Count of Sales");
        assert!(!x.shift(Area::Values, 0, true));
        assert!(!x.shift(Area::Values, 4, false));
        assert!(x.shift(Area::Values, 3, false));
        assert!(!x.shift(Area::Rows, 5, true));

        assert!(x.remove(Area::Filters, 0));
        assert!(!x.remove(Area::Filters, 0));

        assert!(!x.set_subtotal(&t, 0, Subtotal::Count));
        assert!(x.set_subtotal(&t, 0, Subtotal::Max));
        assert_eq!(x.data[0].name, "最大 / Sales");
        assert!(!x.set_subtotal(&t, 9, Subtotal::Max));

        let mut y = Boxes::of(&t);
        assert!(!y.set_page_item(0, Some(0)));
        assert!(y.set_page_item(0, None));
        assert!(!y.set_page_item(3, None));
    }

    #[test]
    fn pivot_ui_page_items_need_shared_items() {
        let b = book();
        let t = table(&b, 0);
        assert_eq!(
            page_items(&t, 1),
            Ok(vec![(0, "Apple".into()), (1, "Pear".into())])
        );
        assert_eq!(page_items(&t, 2), Err(NO_ITEMS));
        assert_eq!(page_items(&t, 9), Err(NO_ITEMS));
        assert_eq!(item_text(&CacheValue::Number(1.5)), "1.5");
        assert_eq!(item_text(&CacheValue::Missing), "(空白)");
        assert_eq!(item_text(&CacheValue::Bool(true)), "TRUE");
        assert_eq!(field_name(&t, 0), "Region");
        assert_eq!(field_name(&t, 9), "フィールド 10");
        assert_eq!(
            subtotal_label(&Subtotal::Other("product".into())),
            "product"
        );
    }

    #[test]
    fn pivot_ui_change_applies_one_undo_step() {
        let mut b = book();
        b.state.sel = (5, 8); // 表2
        assert_eq!(value(&b, 6, 9), Value::Number(9.0));
        // 値を個数に
        assert!(b.pivot_change(|x, t| x.set_subtotal(t, 0, Subtotal::Count)));
        assert_eq!(table(&b, 1).data[0].subtotal, Subtotal::Count);
        assert_eq!(value(&b, 3, 9), Value::Text("個数 / Qty".into()));
        // 変わらない変更は当てない
        assert!(!b.pivot_change(|_, _| false));
        b.undo_redo(false, (800.0, 600.0));
        assert_eq!(table(&b, 1).data[0].subtotal, Subtotal::Sum);
        assert_eq!(value(&b, 6, 9), Value::Number(9.0));
        // 外の選択では何もしない
        b.state.sel = (20, 20);
        assert!(!b.pivot_change(|x, t| x.set_subtotal(t, 0, Subtotal::Count)));
        assert_eq!(b.notice, None);
    }

    #[test]
    fn pivot_ui_refresh_and_refusal_text() {
        let mut b = book();
        b.state.sel = (2, 0);
        assert!(b.refresh_pivot());
        assert_eq!(b.notice, None);
        // 元の範囲の列を切る挿入は保存できなくなるので、始めずに断る
        let cut = Edit::InsertColumns {
            sheet: 0,
            at: 2,
            count: 1,
        };
        assert!(!b.apply_structure(cut));
        let n = b.notice.take().unwrap_or_default();
        assert!(n.contains("ピボットテーブルの元データの列"), "{n}");
        // 切らない挿入はできる。その後の更新は ppew-sml が断り、文言はそのまま出す
        let ins = Edit::InsertRows {
            sheet: 0,
            at: 10,
            count: 1,
        };
        assert!(b.apply_structure(ins));
        assert!(!b.refresh_pivot());
        let n = b.notice.clone().unwrap_or_default();
        assert!(n.starts_with("行・列の挿入・削除の後は"), "{n}");
        assert!(!b.pivot_change(|x, _| x.remove(Area::Rows, 0)));
        // ピボットの外
        b.notice = None;
        b.state.sel = (20, 20);
        assert!(!b.refresh_pivot());
        assert_eq!(b.notice.as_deref(), Some(NOT_ON_PIVOT));
    }

    #[test]
    fn pivot_ui_palette_refresh_needs_pivot_and_edit_mode() {
        use crate::command_palette::{Command, Ctx, available, entries};
        assert!(
            entries()
                .iter()
                .any(|e| e.command == Command::RefreshPivot && e.name == "ピボットの更新")
        );
        let mut b = book();
        b.state.sel = (20, 20);
        assert_eq!(
            available(Command::RefreshPivot, &Ctx::of(&b)),
            Err(NOT_ON_PIVOT)
        );
        b.state.sel = (2, 0);
        assert_eq!(available(Command::RefreshPivot, &Ctx::of(&b)), Ok(()));
        assert!(b.toggle_reader());
        assert_eq!(
            available(Command::RefreshPivot, &Ctx::of(&b)),
            Err(crate::reader_mode::BLOCKED)
        );
    }

    #[test]
    fn pivot_ui_selection_follows_a_shrinking_table() {
        let mut b = book();
        b.state.sel = (5, 5); // 表1の右下 F6
        // 値を1つだけにすると表は2列（A・B）に縮む
        assert!(b.pivot_change(|x, _| {
            x.data.truncate(1);
            true
        }));
        assert_eq!(table(&b, 0).location.3, 2);
        assert_eq!(b.state.sel, (2, 0));
        assert_eq!(b.pivot_here(), Some((1, 0)));
        // まだ中にいれば動かさない
        b.state.sel = (3, 1);
        assert!(b.pivot_change(|x, t| x.set_subtotal(t, 0, Subtotal::Count)));
        assert_eq!(b.state.sel, (3, 1));
    }

    #[test]
    fn pivot_ui_reader_mode_shows_but_does_not_change() {
        let mut b = book();
        b.state.sel = (20, 20);
        assert!(!b.reader_panel());
        b.state.sel = (2, 0);
        assert!(b.reader_panel());
        b.state.sel = (20, 20);
        b.find.open = true;
        assert!(b.reader_panel());
        b.find.open = false;
        b.state.sel = (2, 0);
        assert!(b.toggle_reader());
        assert!(b.reader_panel());
        assert_eq!(b.pivot_here(), Some((1, 0)));
        assert!(!b.can_edit_pivot());
        let before = table(&b, 0);
        assert!(!b.pivot_change(|x, _| x.remove(Area::Rows, 0)));
        assert!(!b.refresh_pivot());
        assert_eq!(table(&b, 0), before);
    }

    fn names(b: &Book) -> Vec<String> {
        b.sheets.iter().map(|s| s.0.clone()).collect()
    }

    #[test]
    fn pivot_ui_add_edit_puts_new_sheet_left_of_active() {
        let src = Rect {
            r0: 0,
            c0: 1,
            r1: 5,
            c1: 3,
        };
        match add_edit(2, &src) {
            Edit::AddPivot {
                source_sheet,
                source,
                dest,
                rows,
                cols,
                pages,
                data,
            } => {
                assert_eq!((source_sheet, source), (2, (1, 2, 6, 4)));
                assert_eq!(dest, PivotDest::NewSheet { at: 2, name: None });
                assert!(rows.is_empty() && cols.is_empty() && pages.is_empty() && data.is_empty());
            }
            e => panic!("{e:?}"),
        }
    }

    #[test]
    fn pivot_ui_add_from_cell_uses_table_around_and_opens_panel() {
        let mut b = book();
        b.click_tab(0, 1);
        let before = names(&b);
        b.state.sel = (2, 1); // Data!B3: 周りの表は A1:D6
        assert!(b.add_pivot(), "{:?}", b.notice);
        assert_eq!(b.notice, None);
        assert_eq!(names(&b).len(), before.len() + 1);
        assert_eq!(names(&b)[1..], before[..], "表示中のシートの左に足す");
        assert_eq!(b.active, 0, "足したシートに切り替える");
        assert_eq!(b.state.sel, (2, 0), "表の左上（A3）を選ぶ");
        assert_eq!(b.sel.rect(b.state.sel).r1, 2, "1セルに畳む");
        assert_eq!(b.pivot_here(), Some((0, 0)));
        assert!(b.can_edit_pivot(), "右パネルのピボットの欄で置ける");
        let t = b.current_pivot().cloned().unwrap_or_else(|| panic!("無い"));
        let x = Boxes::of(&t);
        assert!(x.rows.is_empty() && x.cols.is_empty() && x.pages.is_empty() && x.data.is_empty());
        assert_eq!(t.cache.fields.len(), 4, "見出しの列の数");
        match &t.cache.source {
            ppew_sml::CacheSource::Range { sheet, range } => {
                assert_eq!((sheet.as_str(), range.as_str()), ("Data", "A1:D6"));
            }
            s => panic!("{s:?}"),
        }
        // 1歩で戻る
        b.undo_redo(false, (800.0, 600.0));
        assert_eq!(names(&b), before);
    }

    #[test]
    fn pivot_ui_add_refusals_go_to_notice() {
        // 周りに何も無いセル
        let mut b = book();
        b.click_tab(0, 1);
        let before = names(&b);
        b.state.sel = (20, 20);
        assert!(!b.add_pivot());
        assert_eq!(b.notice.as_deref(), Some(NO_SOURCE));
        assert_eq!(names(&b), before);
        // 見出しの行に空のセル（ppew-sml の文言をそのまま）: Pivot!A2:F6 の2行目は空
        let mut b = book();
        b.sel.start_drag((1, 0));
        b.state.sel = (5, 5);
        assert!(!b.add_pivot());
        let n = b.notice.clone().unwrap_or_default();
        assert!(
            n.starts_with("ピボットテーブルのフィールド名が正しくありません"),
            "{n}"
        );
        assert_eq!(names(&b), before);
        assert_eq!(b.active, 1);
        // 閲覧モードでは何もしない
        let mut b = book();
        b.click_tab(0, 1);
        b.reader = true;
        b.state.sel = (2, 1);
        assert!(!b.add_pivot());
        assert_eq!(names(&b), before);
        use crate::command_palette::{Command, Ctx, available};
        let ctx = Ctx::of(&b);
        assert_eq!(
            available(Command::AddPivot, &ctx),
            Err(crate::reader_mode::BLOCKED)
        );
        b.reader = false;
        assert_eq!(available(Command::AddPivot, &Ctx::of(&b)), Ok(()));
    }

    #[test]
    fn pivot_cells_refuse_typing_paste_delete_cut() {
        use ppew_sml::PasteKind;
        let mut b = book();
        let number = value(&b, 4, 2);
        let refused = |b: &mut Book| b.notice.take().as_deref() == Some(INTO_PIVOT);
        // 打った文字
        b.sel.collapse();
        b.state.sel = (3, 1);
        b.type_text(None, "999");
        assert!(!b.commit_edit());
        assert!(refused(&mut b));
        b.cancel_edit();
        // Delete・切り取り・貼り付け・下へコピー
        b.clear_selection();
        assert!(refused(&mut b));
        assert_eq!(b.copy(true), None);
        assert!(refused(&mut b));
        assert!(!b.paste(Some("999".into()), PasteKind::All));
        assert!(refused(&mut b));
        assert!(!b.fill_copy(true));
        assert!(refused(&mut b));
        // すぐ下の外のマスには貼れる
        b.state.sel = (6, 1);
        assert!(b.paste(Some("1".into()), PasteKind::All));
        assert_eq!(value(&b, 4, 2), number);
        // 外のマスには打てる
        b.sel.collapse();
        b.state.sel = (9, 0);
        b.type_text(None, "5");
        assert!(b.commit_edit());
        assert_eq!(value(&b, 10, 1), Value::Number(5.0));
        // 上からはみ出してかかる貼り付けは断る
        b.state.sel = (1, 3);
        assert!(!b.paste(Some("1\r\n2".into()), PasteKind::All));
        assert!(refused(&mut b));
    }
}

//! 編集画面の寸法・右パネルの畳み・範囲選択・合計表示・エラー文言。GPUI に依存しない純関数（SPEC 9章、AC-034）。

use crate::grid::{CellSource, col_name};

/// この幅以上なら右パネルを常に出す。未満なら畳む（Slides の `RightPanel` と同じ決まり。共通化候補）。
pub const WIDE_MIN: f32 = 1280.0;
// 高さは docs/UI-DESIGN.md（線を含む）。
pub const TITLE_H: f32 = 38.0;
pub const TOOLBAR_H: f32 = 47.0;
/// 閲覧の帯（道具バーの代わり）。
pub const READER_BAR_H: f32 = 40.0;
pub const FORMULA_H: f32 = 28.0;
/// 下の帯（シートタブと状態）。
pub const TABS_H: f32 = 29.0;
/// `ppew_ui::side::panel` と同じ幅。
pub const RIGHT_W: f32 = 273.0;
/// 名前ボックスの幅。
pub const NAME_BOX_W: f32 = 96.0;

pub const MENU_APP: &str = "PPEW Sheets";
pub const MENU_QUIT: &str = "PPEW Sheets を終了";
pub const MENU_CLOSE: &str = "ウィンドウを閉じる";
pub const MENU_NEW: &str = "新しい表";

/// 新しい表のキー（Mac は ⌘N、Windows は Ctrl+N。Excel と同じ）。
pub fn new_key(mac: bool) -> &'static str {
    if mac { "cmd-n" } else { "ctrl-n" }
}

/// 終了・ウィンドウを閉じるキー（GPUI の keystroke の書き方）。Mac は ⌘Q・⌘W、Windows は Ctrl+W だけ
/// （終了は OS の Alt+F4。Excel の Ctrl+Q は別の機能なので割り当てない）。
pub fn app_keys(mac: bool) -> (Option<&'static str>, &'static str) {
    if mac {
        (Some("cmd-q"), "cmd-w")
    } else {
        (None, "ctrl-w")
    }
}

/// 右の欄の開け閉め。始めは閉じ、開閉は次に開いたときも覚える（D-157）。
/// 幅 1280 未満では、覚えていても閉じて始め、開いたときだけ出す（AC-034）。
#[derive(Debug, Default, Clone, Copy)]
pub struct RightPanel {
    open: bool,
    opened_narrow: bool,
}

impl RightPanel {
    pub fn new(open: bool) -> Self {
        Self {
            open,
            opened_narrow: false,
        }
    }

    /// 次に開いたときのために覚える形。
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// 広い幅に戻ったら、狭いときに開いた状態は忘れる。
    pub fn visible(&mut self, width: f32) -> bool {
        if width >= WIDE_MIN {
            self.opened_narrow = false;
            self.open
        } else {
            self.open && self.opened_narrow
        }
    }

    pub fn toggle(&mut self, width: f32) {
        if self.visible(width) {
            self.open = false;
        } else {
            self.reveal(width);
        }
    }

    /// 右の欄を見せる（開いていれば何もしない）。
    pub fn reveal(&mut self, width: f32) {
        self.open = true;
        if width < WIDE_MIN {
            self.opened_narrow = true;
        }
    }
}

/// ウィンドウ幅・高さから表の領域を決める。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// 表（見出し込み）の左上のウィンドウ内座標。
    pub grid_origin: (f32, f32),
    /// 表の領域の大きさ（`GridState` の viewport に渡す）。
    pub grid_size: (f32, f32),
    /// 表の拡大率（1.0 = 100%）。表の中の計算は 100% の座標でして、画面との出入りでだけ掛ける
    /// （出: `GridPlan::scaled` など、入: `sheet_view::to_grid` と `view`）。
    pub zoom: f32,
    /// 表の下の端に重ねた帯の高さ。
    pub covered: f32,
}

impl Layout {
    /// 100% の座標で見た表の領域の大きさ（当たり判定・スクロール・描画の計画に渡す）。
    pub fn view(&self) -> (f32, f32) {
        let height = (self.grid_size.1 - self.covered).max(0.0);
        (self.grid_size.0 / self.zoom, height / self.zoom)
    }
}

/// 拡大率の段（下の帯の −・＋、⌘−・⌘＋）。
pub const ZOOM_STEPS: [f32; 9] = [0.5, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];

/// 次の段。端ではそのまま。
pub fn pinch_zoom(zoom: f32, delta: f32) -> f32 {
    let (first, last) = (ZOOM_STEPS[0], ZOOM_STEPS[ZOOM_STEPS.len() - 1]);
    (zoom * (1.0 + delta)).clamp(first, last)
}

pub fn step_zoom(zoom: f32, bigger: bool) -> f32 {
    let next = if bigger {
        ZOOM_STEPS.into_iter().find(|&z| z > zoom + 0.001)
    } else {
        ZOOM_STEPS.into_iter().rev().find(|&z| z < zoom - 0.001)
    };
    next.unwrap_or(zoom)
}

/// `toolbar` が false（閲覧モード）なら道具バーの分も表に回す。
pub fn layout(width: f32, height: f32, panel_visible: bool, toolbar: bool) -> Layout {
    let right = if panel_visible { RIGHT_W } else { 0.0 };
    let top = TITLE_H + if toolbar { TOOLBAR_H } else { READER_BAR_H } + FORMULA_H;
    Layout {
        grid_origin: (0.0, top),
        zoom: 1.0,
        covered: 0.0,
        grid_size: ((width - right).max(0.0), (height - top - TABS_H).max(0.0)),
    }
}

/// 選択範囲の矩形（両端を含む）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub r0: usize,
    pub c0: usize,
    pub r1: usize,
    pub c1: usize,
}

impl Rect {
    /// 1 セル (行, 列)。
    pub fn cell((r, c): (usize, usize)) -> Self {
        Self {
            r0: r,
            c0: c,
            r1: r,
            c1: c,
        }
    }

    pub fn contains(&self, r: usize, c: usize) -> bool {
        (self.r0..=self.r1).contains(&r) && (self.c0..=self.c1).contains(&c)
    }

    pub fn is_single(&self) -> bool {
        self.r0 == self.r1 && self.c0 == self.c1
    }
}

/// シートの最終行・最終列の数（Excel と同じ。列全体・行全体の範囲の端）。
pub const LAST_ROWS: usize = 1_048_576;
pub const LAST_COLS: usize = 16_384;

/// 見出しで選んだ範囲の広げ方。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whole {
    /// 列全体（列の見出し）。
    Cols,
    /// 行全体（行の見出し）。
    Rows,
    /// シート全体（左上の角）。
    All,
}

/// 範囲選択。有効セル（始点）は `GridState::sel`、ここは反対の動く側の端（Excel と同じ）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    end: Option<(usize, usize)>,
    pub dragging: bool,
    /// 見出しで選んだなら列全体・行全体・全体に広げる。
    pub whole: Option<Whole>,
}

impl Selection {
    /// 矢印だけ・クリック: 範囲を解く。
    pub fn collapse(&mut self) {
        *self = Self::default();
    }

    /// まだ範囲が無ければ、`at` をもう一方の端にする。
    pub fn extend_from(&mut self, at: (usize, usize)) {
        self.end.get_or_insert(at);
    }

    /// 動く側の端を `at` にする（Shift+クリック・ドラッグ・Shift+矢印）。
    pub fn set_end(&mut self, at: (usize, usize)) {
        self.end = Some(at);
    }

    /// 動く側の端（範囲が無ければ有効セル）。
    pub fn cursor(&self, active: (usize, usize)) -> (usize, usize) {
        self.end.unwrap_or(active)
    }

    pub fn start_drag(&mut self, at: (usize, usize)) {
        self.end = Some(at);
        self.dragging = true;
        self.whole = None;
    }

    /// 端を表の大きさに収める（行・列の削除などで表が縮んだ）。
    pub fn clamp(&mut self, rows: usize, cols: usize) {
        if let Some(a) = &mut self.end {
            *a = (
                a.0.min(rows.saturating_sub(1)),
                a.1.min(cols.saturating_sub(1)),
            );
        }
    }

    pub fn rect(&self, active: (usize, usize)) -> Rect {
        let a = self.cursor(active);
        let mut r = Rect {
            r0: a.0.min(active.0),
            c0: a.1.min(active.1),
            r1: a.0.max(active.0),
            c1: a.1.max(active.1),
        };
        if matches!(self.whole, Some(Whole::Cols | Whole::All)) {
            (r.r0, r.r1) = (0, LAST_ROWS - 1);
        }
        if matches!(self.whole, Some(Whole::Rows | Whole::All)) {
            (r.c0, r.c1) = (0, LAST_COLS - 1);
        }
        r
    }
}

/// 名前ボックスの表示: `B3` か `A1:C3`。
pub fn name_box(r: &Rect) -> String {
    let one = |r, c| format!("{}{}", col_name(c), r + 1);
    if r.is_single() {
        one(r.r0, r.c0)
    } else {
        format!("{}:{}", one(r.r0, r.c0), one(r.r1, r.c1))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Summary {
    pub sum: f64,
    /// 数値のセルの数。
    pub numbers: usize,
    /// 空でないセルの数。
    pub count: usize,
}

impl Summary {
    pub fn average(&self) -> Option<f64> {
        (self.numbers > 0).then(|| self.sum / self.numbers as f64)
    }
}

pub fn summarize(src: &dyn CellSource, r: &Rect) -> Summary {
    let mut s = Summary::default();
    for row in r.r0..=r.r1.min(src.rows().saturating_sub(1)) {
        for col in r.c0..=r.c1.min(src.cols().saturating_sub(1)) {
            let v = src.value(row, col);
            if v.is_empty() {
                continue;
            }
            s.count += 1;
            if let Some(n) = src.number(row, col) {
                s.sum += n;
                s.numbers += 1;
            }
        }
    }
    s
}

/// 3桁区切り、小数は最大6桁（末尾の 0 は消す）。
pub fn format_number(n: f64) -> String {
    if !n.is_finite() {
        return n.to_string();
    }
    let s = format!("{:.6}", n.abs());
    let s = s.trim_end_matches('0').trim_end_matches('.');
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    let mut out = String::new();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    if !frac.is_empty() {
        out.push('.');
        out.push_str(frac);
    }
    // 丸めて 0 になる負数に「-」を付けない。
    // mutants: equivalent — `<=` で増えるのは n が 0 か -0 のときだけで、そのとき out は "0" なので後ろの条件が止める
    if n < 0.0 && out != "0" {
        out.insert(0, '-');
    }
    out
}

/// 下の合計表示。1 セルだけの選択では出さない（Excel と同じ）。
pub fn summary_text(r: &Rect, s: &Summary) -> String {
    if r.is_single() || s.count == 0 {
        return String::new();
    }
    match s.average() {
        Some(avg) => format!(
            "平均: {}  個数: {}  合計: {}",
            format_number(avg),
            s.count,
            format_number(s.sum)
        ),
        None => format!("個数: {}", s.count),
    }
}

/// 開けないときの画面の文言（Slides と同じ形。理由の詳細・セルの値は出さない）。
pub const OPEN_ERROR_TEXT: &str =
    "このファイルは開けません（理由: ファイルが壊れているか、対応していない形式です）";

pub const READ_ERROR_TEXT: &str = "このファイルは開けません（理由: ファイルを読み込めません）";

/// 読み込みの警告の通知文（警告が無ければ None）。取り込めなかった物だけでなく
/// 「置き換えた」「値だけ取り込んだ」「別名で保存になる」も入るので、前置きは「注意」にする。
pub fn notice_text(warnings: &[String]) -> Option<String> {
    (!warnings.is_empty()).then(|| format!("読み込みの注意: {}", warnings.join(" / ")))
}

/// 通知がエラーか（エラーは `notice::text(.., true)` で「エラー: 」を付けて入れる。帯の文字を ERROR の色にする）。
pub fn notice_is_error(text: &str) -> bool {
    text.starts_with(&ppew_ui::notice::text("", true))
}

/// 端末に無いフォントがあれば「〇〇は見つからないので△△で表示しています」（無ければ None）。
pub fn font_notice(names: &[String], fonts: &mut ppew_core::layout::FontSystem) -> Option<String> {
    for n in names {
        fonts.resolve_family(n);
    }
    let items: Vec<String> = fonts
        .substitutions()
        .iter()
        .map(|(from, to)| format!("{from}は見つからないので{to}で表示しています"))
        .collect();
    (!items.is_empty()).then(|| items.join("、"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn pinch_zoom_scales_and_stops_at_ends() {
        assert_eq!(super::pinch_zoom(1.0, 0.5), 1.5);
        assert_eq!(
            super::pinch_zoom(1.0, 100.0),
            *super::ZOOM_STEPS.last().unwrap()
        );
        assert_eq!(super::pinch_zoom(1.0, -1.0), super::ZOOM_STEPS[0]);
    }

    use super::*;
    use crate::grid::DemoSource;

    #[test]
    fn font_notice_lists_missing_only() {
        let mut f = ppew_core::layout::FontSystem::bundled_only();
        assert_eq!(font_notice(&[], &mut f), None);
        assert_eq!(
            font_notice(&["Noto Sans JP".into(), String::new()], &mut f),
            None
        );
        let t = font_notice(&["NoSuchFontXyz".into()], &mut f).unwrap();
        assert!(t.starts_with("NoSuchFontXyzは見つからないので"), "{t}");
        assert!(t.ends_with("で表示しています"), "{t}");
    }

    #[test]
    fn notice_is_error_by_prefix() {
        assert!(notice_is_error(&ppew_ui::notice::text(
            "保存できませんでした",
            true
        )));
        assert!(!notice_is_error(&ppew_ui::notice::text(
            "PDF に書き出しました",
            false
        )));
        assert!(!notice_is_error("書式はエラー: ではない"));
    }

    #[test]
    fn notice_text_joins_warnings() {
        assert_eq!(notice_text(&[]), None);
        let w = vec!["a".to_string(), "b".to_string()];
        assert_eq!(notice_text(&w).as_deref(), Some("読み込みの注意: a / b"));
    }

    #[test]
    fn ui_layout_app_keys() {
        assert_eq!(app_keys(true), (Some("cmd-q"), "cmd-w"));
        assert_eq!(app_keys(false), (None, "ctrl-w"));
        assert_eq!(new_key(true), "cmd-n");
        assert_eq!(new_key(false), "ctrl-n");
    }

    #[test]
    fn ui_layout_panel_closed_first_and_collapses_below_1280() {
        let mut p = RightPanel::default();
        assert!(!p.visible(1280.0), "始めは閉じる");
        p.toggle(1280.0);
        assert!(p.visible(1280.0) && p.is_open());
        assert!(!p.visible(1279.0), "狭い幅では畳む");
        p.toggle(1279.0);
        assert!(p.visible(1279.0));
        p.toggle(1279.0);
        assert!(!p.visible(1279.0) && !p.is_open());
        let mut q = RightPanel::new(true);
        assert!(!q.visible(1000.0));
        q.reveal(1000.0);
        assert!(q.visible(1000.0));
        assert!(q.visible(1280.0));
        assert!(!q.visible(1000.0), "広い幅を挟むと忘れる");
    }

    #[test]
    fn ui_layout_zoom_steps_and_view() {
        assert_eq!(step_zoom(1.0, true), 1.1);
        assert_eq!(step_zoom(1.0, false), 0.9);
        assert_eq!(step_zoom(2.0, true), 2.0);
        assert_eq!(step_zoom(0.5, false), 0.5);
        let mut l = layout(1280.0, 800.0, false, true);
        assert_eq!(l.view(), l.grid_size, "100% は画面のまま");
        l.zoom = 2.0;
        assert_eq!(l.view().0, 640.0);
    }

    #[test]
    fn ui_layout_grid_area() {
        let l = layout(1280.0, 800.0, true, true);
        assert_eq!(l.grid_origin, (0.0, 113.0));
        assert_eq!(l.grid_size, (1007.0, 800.0 - 113.0 - 29.0));
        assert_eq!(
            layout(1280.0, 800.0, false, false).grid_origin,
            (0.0, 106.0)
        );
        assert_eq!(layout(1000.0, 800.0, false, true).grid_size.0, 1000.0);
        assert_eq!(layout(100.0, 10.0, true, true).grid_size, (0.0, 0.0));
    }

    #[test]
    fn ui_layout_selection_rect() {
        let mut s = Selection::default();
        assert!(s.rect((2, 3)).is_single());
        s.extend_from((2, 3));
        s.extend_from((9, 9)); // 起点は動かない
        let r = s.rect((1, 5));
        assert_eq!(
            r,
            Rect {
                r0: 1,
                c0: 3,
                r1: 2,
                c1: 5
            }
        );
        assert!(r.contains(1, 3) && r.contains(2, 5));
        assert!(!r.contains(0, 3) && !r.contains(3, 5) && !r.contains(1, 6) && !r.contains(1, 2));
        s.collapse();
        assert!(s.rect((1, 5)).is_single());
        s.start_drag((4, 4));
        assert!(s.dragging);
        assert_eq!(name_box(&s.rect((6, 5))), "E5:F7");
        assert_eq!(name_box(&Selection::default().rect((0, 0))), "A1");
    }

    #[test]
    fn ui_layout_summary() {
        let src = DemoSource::new(20, 5);
        // 行1・列0..=1: 7+0, 7+1(=8.5 ではなく 1.5+1=2.50) ... 値は DemoSource の式
        let r = Rect {
            r0: 1,
            c0: 0,
            r1: 2,
            c1: 1,
        };
        let s = summarize(&src, &r);
        let expect = 7.0 + 2.5 + 14.0 + 4.0;
        assert_eq!((s.count, s.numbers), (4, 4));
        assert!((s.sum - expect).abs() < 1e-9);
        assert_eq!(s.average(), Some(expect / 4.0));
        // 文字だけ: 個数のみ
        let t = Rect {
            r0: 1,
            c0: 2,
            r1: 2,
            c1: 2,
        };
        let s = summarize(&src, &t);
        assert_eq!((s.count, s.numbers, s.average()), (2, 0, None));
        assert_eq!(summary_text(&t, &s), "個数: 2");
        // 範囲が表の外へはみ出しても数えない
        let big = Rect {
            r0: 19,
            c0: 4,
            r1: 99,
            c1: 99,
        };
        assert_eq!(summarize(&src, &big).count, 1);
        assert_eq!(
            summary_text(
                &Rect {
                    r0: 1,
                    c0: 0,
                    r1: 1,
                    c1: 0
                },
                &s
            ),
            ""
        );
    }

    #[test]
    fn ui_layout_format_number() {
        assert_eq!(format_number(12345.0), "12,345");
        assert_eq!(format_number(999.0), "999");
        assert_eq!(format_number(1000.0), "1,000");
        assert_eq!(format_number(-1234567.5), "-1,234,567.5");
        assert_eq!(format_number(0.1 + 0.2), "0.3");
        assert_eq!(format_number(-0.0000001), "0");
        assert_eq!(format_number(f64::NAN), "NaN");
        assert_eq!(
            summary_text(
                &Rect {
                    r0: 0,
                    c0: 0,
                    r1: 0,
                    c1: 1
                },
                &Summary {
                    sum: 12345.0,
                    numbers: 10,
                    count: 10
                }
            ),
            "平均: 1,234.5  個数: 10  合計: 12,345"
        );
    }

    #[test]
    fn ui_layout_open_error_text() {
        assert!(ppew_sml::open_xlsx_bytes(b"not a zip").is_err());
        assert!(OPEN_ERROR_TEXT.starts_with("このファイルは開けません"));
    }
}

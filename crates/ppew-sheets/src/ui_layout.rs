//! 編集画面の寸法・右パネルの畳み・範囲選択・合計表示・エラー文言。GPUI に依存しない純関数（SPEC 9章、AC-034）。

use crate::grid::{CellSource, col_name, is_numeric};

/// この幅以上なら右パネルを常に出す。未満なら畳む（Slides の `RightPanel` と同じ決まり。共通化候補）。
pub const WIDE_MIN: f32 = 1280.0;
pub const TOOLBAR_H: f32 = 40.0;
pub const FORMULA_H: f32 = 28.0;
pub const TABS_H: f32 = 28.0;
pub const RIGHT_W: f32 = 280.0;
/// 名前ボックスの幅。
pub const NAME_BOX_W: f32 = 96.0;

/// 道具バーのボタン（左から並ぶ順。SPEC 9章: 書式・並べ替え・フィルター・グラフ・ピボット・PDF、右端に検索）。
/// 表示形式・値や書式だけの貼り付けは幅 1280 に収まらないので右パネルとコマンド検索に任せる（ui-review 指摘13）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Bold,
    Italic,
    Underline,
    TextColor,
    Fill,
    AlignLeft,
    AlignCenter,
    AlignRight,
    Wrap,
    Merge,
    SortAsc,
    SortDesc,
    Filter,
    Chart,
    Pivot,
    Pdf,
}

impl Tool {
    pub const ALL: [Tool; 16] = [
        Tool::Bold,
        Tool::Italic,
        Tool::Underline,
        Tool::TextColor,
        Tool::Fill,
        Tool::AlignLeft,
        Tool::AlignCenter,
        Tool::AlignRight,
        Tool::Wrap,
        Tool::Merge,
        Tool::SortAsc,
        Tool::SortDesc,
        Tool::Filter,
        Tool::Chart,
        Tool::Pivot,
        Tool::Pdf,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tool::Bold => "B",
            Tool::Italic => "I",
            Tool::Underline => "U",
            Tool::TextColor => "文字色",
            Tool::Fill => "塗り",
            Tool::AlignLeft => "左",
            Tool::AlignCenter => "中央",
            Tool::AlignRight => "右",
            Tool::Wrap => "折り返し",
            Tool::Merge => "結合",
            Tool::SortAsc => "昇順",
            Tool::SortDesc => "降順",
            Tool::Filter => "フィルター",
            Tool::Chart => "グラフ",
            Tool::Pivot => "ピボット",
            Tool::Pdf => "PDF",
        }
    }

    /// 区切り線で分ける組（組が変わる所の前に線を引く）。
    pub fn group(self) -> u8 {
        match self {
            Tool::Bold | Tool::Italic | Tool::Underline => 0,
            Tool::TextColor | Tool::Fill => 1,
            Tool::AlignLeft | Tool::AlignCenter | Tool::AlignRight | Tool::Wrap | Tool::Merge => 2,
            _ => 3,
        }
    }

    /// 前に区切り線を引くか。
    pub fn sep_before(i: usize) -> bool {
        let prev = i.checked_sub(1).and_then(|j| Tool::ALL.get(j));
        matches!((prev, Tool::ALL.get(i)), (Some(a), Some(b)) if a.group() != b.group())
    }
}

/// アプリのメニューの名前と項目（Mac のメニューバー）。
pub const MENU_APP: &str = "PPEW Sheets";
pub const MENU_QUIT: &str = "PPEW Sheets を終了";
pub const MENU_FILE: &str = "ファイル";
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

/// コマンド検索を開くボタン（道具バーの右端）。
pub const PALETTE_LABEL: &str = if cfg!(target_os = "macos") {
    "⌘K 機能を検索"
} else {
    "Ctrl+K 機能を検索"
};

/// 文字列の幅の見積もり（全角は字の大きさ、半角はその 0.6 倍。少し広めに見る）。
#[cfg(test)]
fn text_w(s: &str, px: f32) -> f32 {
    s.chars()
        .map(|c| if c.is_ascii() { px * 0.6 } else { px })
        .sum()
}

/// 道具バーの幅の見積もり（main.rs の editor と同じ寸法: ボタンは text_xs＝12px・左右 8px、間 4px、
/// 区切り線 1px。右側は text_sm＝14px・左右 8px・間 8px、バーの左右 8px）。
#[cfg(test)]
pub fn toolbar_width(right: &[&str]) -> f32 {
    let tools: f32 = Tool::ALL
        .iter()
        .enumerate()
        .map(|(i, t)| {
            text_w(t.label(), 12.0) + 16.0 + 4.0 + if Tool::sep_before(i) { 5.0 } else { 0.0 }
        })
        .sum();
    let rest: f32 = right.iter().map(|s| text_w(s, 14.0) + 16.0 + 8.0).sum();
    tools + rest + 16.0
}

#[derive(Debug, Default)]
pub struct RightPanel {
    opened_narrow: bool,
}

impl RightPanel {
    /// 広い幅に戻ったら、狭いときに開いた状態は忘れる。
    pub fn visible(&mut self, width: f32) -> bool {
        if width >= WIDE_MIN {
            self.opened_narrow = false;
            true
        } else {
            self.opened_narrow
        }
    }

    /// 開閉ボタンを出すか（狭い幅のときだけ）。
    pub fn has_toggle(width: f32) -> bool {
        width < WIDE_MIN
    }

    pub fn toggle(&mut self) {
        self.opened_narrow = !self.opened_narrow;
    }

    /// 右パネルを見せる（狭い幅で畳んでいれば開く。広い幅・開いているなら何もしない）。
    pub fn reveal(&mut self, width: f32) {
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
}

/// `toolbar` が false（閲覧モード）なら道具バーの分も表に回す。
pub fn layout(width: f32, height: f32, panel_visible: bool, toolbar: bool) -> Layout {
    let right = if panel_visible { RIGHT_W } else { 0.0 };
    let top = if toolbar { TOOLBAR_H } else { 0.0 } + FORMULA_H;
    Layout {
        grid_origin: (0.0, top),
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

/// 範囲選択の起点。動く側の端は `GridState::sel`。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    anchor: Option<(usize, usize)>,
    pub dragging: bool,
    /// 見出しで選んだなら列全体・行全体・全体に広げる。
    pub whole: Option<Whole>,
}

impl Selection {
    /// 矢印だけ・クリック: 範囲を解く。
    pub fn collapse(&mut self) {
        *self = Self::default();
    }

    /// Shift+矢印の前: まだ起点が無ければ今のセルを起点にする。
    pub fn extend_from(&mut self, active: (usize, usize)) {
        self.anchor.get_or_insert(active);
    }

    pub fn start_drag(&mut self, at: (usize, usize)) {
        self.anchor = Some(at);
        self.dragging = true;
        self.whole = None;
    }

    /// 起点を表の大きさに収める（行・列の削除などで表が縮んだ）。
    pub fn clamp(&mut self, rows: usize, cols: usize) {
        if let Some(a) = &mut self.anchor {
            *a = (
                a.0.min(rows.saturating_sub(1)),
                a.1.min(cols.saturating_sub(1)),
            );
        }
    }

    pub fn rect(&self, active: (usize, usize)) -> Rect {
        let a = self.anchor.unwrap_or(active);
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
            if is_numeric(&v)
                && let Ok(n) = v.trim().parse::<f64>()
            {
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
    fn ui_layout_toolbar_order_and_width() {
        // SPEC 9章の並び: 書式 → 並べ替え → フィルター → グラフ → ピボット → PDF。
        let at = |t: Tool| Tool::ALL.iter().position(|&x| x == t).unwrap_or(usize::MAX);
        let order = [
            Tool::Bold,
            Tool::SortAsc,
            Tool::Filter,
            Tool::Chart,
            Tool::Pivot,
            Tool::Pdf,
        ];
        assert!(order.windows(2).all(|w| at(w[0]) < at(w[1])), "{order:?}");
        assert_eq!(Tool::ALL.last(), Some(&Tool::Pdf));
        // 表示形式のボタンは道具バーに無い。
        for l in ["標準", "数値", "通貨", "%", "日付", "時刻"] {
            assert!(Tool::ALL.iter().all(|t| t.label() != l), "{l}");
        }
        // 区切り線は組の変わり目だけ（先頭には引かない）。
        let seps: Vec<usize> = (0..Tool::ALL.len())
            .filter(|&i| Tool::sep_before(i))
            .collect();
        assert_eq!(seps, [3, 5, 10]);
        assert!(!Tool::sep_before(Tool::ALL.len()), "範囲の外は引かない");
        // 一番長い保存の表示（Windows の保存失敗）・閲覧・検索でも 1280 に収まる。
        let right = ["保存失敗（再試行は Ctrl+S）", "閲覧", "Ctrl+K 機能を検索"];
        let w = toolbar_width(&right);
        assert!(w <= WIDE_MIN, "{w}");
        assert!(w > 1000.0, "見積もりが小さすぎる: {w}");
        assert!(PALETTE_LABEL.ends_with("K 機能を検索"));
        assert_eq!(text_w("aあ", 10.0), 16.0);
    }

    #[test]
    fn ui_layout_app_keys() {
        assert_eq!(app_keys(true), (Some("cmd-q"), "cmd-w"));
        assert_eq!(app_keys(false), (None, "ctrl-w"));
        assert_eq!(new_key(true), "cmd-n");
        assert_eq!(new_key(false), "ctrl-n");
    }

    #[test]
    fn ui_layout_panel_collapses_below_1280() {
        assert!(!RightPanel::has_toggle(1280.0));
        assert!(RightPanel::has_toggle(1279.0));
        let mut r = RightPanel::default();
        r.reveal(1280.0);
        assert!(!r.visible(1279.0), "広い幅では開いた状態を覚えない");
        r.reveal(1279.0);
        assert!(r.visible(1279.0));
        r.reveal(1279.0);
        assert!(r.visible(1279.0), "開いていればそのまま");
        let mut p = RightPanel::default();
        assert!(p.visible(1280.0));
        assert!(!p.visible(1279.0));
        p.toggle();
        assert!(p.visible(1000.0));
        assert!(p.visible(1280.0));
        assert!(!p.visible(1000.0)); // 広い幅を挟むと忘れる
    }

    #[test]
    fn ui_layout_grid_area() {
        let l = layout(1280.0, 800.0, true, true);
        assert_eq!(l.grid_origin, (0.0, 68.0));
        assert_eq!(l.grid_size, (1000.0, 800.0 - 68.0 - 28.0));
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

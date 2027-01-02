//! 1行の入力欄（コマンド検索・右パネルの数値・閲覧モードの検索）の中身。
//!
//! カーソルは1つ。左右・Home・End で文字の単位（書記素）に動き、Shift を押しながらだと範囲を選ぶ。
//! 打った文字はカーソル位置（選んでいれば選んだ範囲）に入る。日本語入力（IME）の変換中の文字は `marked` に持つ。
//! IME とのやり取りは UTF-16 の位置、GPUI の文字の配置（ShapedLine）はバイト位置なので、ここで変換する。

use std::ops::Range;

use gpui::{HighlightStyle, Hsla, StyledText};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineInput {
    text: String,
    /// 変換中の文字のバイト範囲（確定前）。
    marked: Option<Range<usize>>,
    /// カーソルのバイト位置（いつも文字の境目）。変換中は変換中の文字の後ろ。
    cursor: usize,
    /// 選んでいる範囲の、カーソルと反対の端（次の入力・消去が選んだ範囲に掛かる）。
    anchor: Option<usize>,
    /// 元に戻す先（直す前の文字とカーソル）。
    history: Vec<(String, usize)>,
    /// 入れられる文字数（`char` の数）の上限。超える分は入れない。
    pub max_chars: Option<usize>,
    /// 直前の入力が上限で切られた（画面で知らせる）。
    pub clipped: bool,
}

/// `i`（境目）の次の書記素の境目。末尾なら `s.len()`。
fn next_boundary(s: &str, i: usize) -> usize {
    s.get(i..)
        .and_then(|rest| rest.graphemes(true).next())
        .map_or(s.len(), |g| i + g.len())
}

/// `i` より前の書記素の境目（先頭なら 0）。`i` は文字の途中でもよい。
fn prev_boundary(s: &str, i: usize) -> usize {
    s.grapheme_indices(true)
        .map(|(j, _)| j)
        .take_while(|&j| j < i)
        .last()
        .unwrap_or(0)
}

/// UTF-16 の位置 → バイト位置（文字の途中・範囲外は近い境目に寄せる）。
fn byte_of(s: &str, utf16: usize) -> usize {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        if n >= utf16 {
            return i;
        }
        n += c.len_utf16();
    }
    s.len()
}

fn utf16_of(s: &str, byte: usize) -> usize {
    s.get(..byte).map_or(0, |p| p.encode_utf16().count())
}

impl LineInput {
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            cursor: text.len(),
            text,
            marked: None,
            anchor: None,
            history: Vec::new(),
            max_chars: None,
            clipped: false,
        }
    }

    /// 直す前の姿を控える（変換中の書き換えは控えない）。
    fn remember(&mut self) {
        self.clipped = false;
        if self.marked.is_none() {
            // shortcut: 1行の欄なので 100 回分だけ持つ。
            if self.history.len() == 100 {
                self.history.remove(0);
            }
            self.history.push((self.text.clone(), self.cursor));
        }
    }

    /// ⌘Z。変換中は何もしない。
    pub fn undo(&mut self) {
        if self.marked.is_none()
            && let Some((text, cursor)) = self.history.pop()
        {
            (self.text, self.cursor, self.anchor) = (text, cursor, None);
        }
    }

    /// 選んでいる文字（選んでいなければ `None`）。
    pub fn selected_text(&self) -> Option<&str> {
        self.text.get(self.selection()?)
    }

    /// ⌘A。変換中と空の欄では何もしない。
    pub fn select_all(&mut self) {
        if self.marked.is_none() && !self.text.is_empty() {
            self.anchor = Some(0);
            self.cursor = self.text.len();
        }
    }

    /// 選んでいるバイト範囲。カーソルはいつもその端にある。
    pub fn selection(&self) -> Option<Range<usize>> {
        let a = self.anchor?;
        Some(a.min(self.cursor)..a.max(self.cursor))
    }

    pub fn all_selected(&self) -> bool {
        self.selection() == Some(0..self.text.len())
    }

    /// 選んでいれば消して、選びを外す。
    fn take_selection(&mut self) -> bool {
        let Some(r) = self.selection() else {
            return false;
        };
        self.anchor = None;
        self.cursor = r.start;
        self.text.replace_range(r, "");
        true
    }

    /// 左右・Home・End のキー。`shift` なら選びながら動く。変換中は何もしない。
    pub fn move_key(&mut self, key: &str, shift: bool) {
        if self.marked.is_some() {
            return;
        }
        let from = shift.then(|| self.anchor.take().unwrap_or(self.cursor));
        match key {
            "left" => self.move_left(),
            "right" => self.move_right(),
            "home" => self.home(),
            "end" => self.end(),
            _ => {}
        }
        if let Some(a) = from {
            self.anchor = (a != self.cursor).then_some(a);
        }
    }

    /// 確定した文字と変換中の文字をつないだもの（画面に出す文字）。
    pub fn text(&self) -> &str {
        &self.text
    }

    /// 変換中の文字を除いた、確定した文字。
    pub fn committed(&self) -> String {
        match &self.marked {
            Some(r) => {
                let mut s = self.text.clone();
                s.replace_range(r.clone(), "");
                s
            }
            None => self.text.clone(),
        }
    }

    pub fn marked_utf16(&self) -> Option<Range<usize>> {
        let r = self.marked.as_ref()?;
        Some(utf16_of(&self.text, r.start)..utf16_of(&self.text, r.end))
    }

    pub fn len_utf16(&self) -> usize {
        self.text.encode_utf16().count()
    }

    pub fn text_for_utf16(&self, r: Range<usize>) -> (String, Range<usize>) {
        let (a, b) = (byte_of(&self.text, r.start), byte_of(&self.text, r.end));
        let (a, b) = (a.min(b), b.max(a));
        (
            self.text.get(a..b).unwrap_or_default().to_string(),
            utf16_of(&self.text, a)..utf16_of(&self.text, b),
        )
    }

    /// カーソルのバイト位置（GPUI の `ShapedLine::x_for_index` に渡す）。
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// カーソルの UTF-16 の位置（`EntityInputHandler::selected_text_range` に返す）。
    pub fn cursor_utf16(&self) -> usize {
        utf16_of(&self.text, self.cursor)
    }

    /// バイト位置（`ShapedLine::closest_index_for_x` の値）を書記素の境目に寄せて、UTF-16 の位置にする
    /// （`EntityInputHandler::character_index_for_point` に返す）。
    pub fn utf16_of_byte(&self, byte: usize) -> usize {
        utf16_of(&self.text, self.snap(byte))
    }

    /// カーソルをバイト位置へ（クリック）。書記素の境目に寄せる。変換中は何もしない。
    pub fn set_cursor_byte(&mut self, byte: usize) {
        if self.marked.is_none() {
            self.anchor = None;
            self.cursor = self.snap(byte);
        }
    }

    /// 選びながらカーソルをバイト位置へ（ドラッグ・Shift+クリック）。変換中は何もしない。
    pub fn drag_to(&mut self, byte: usize) {
        if self.marked.is_none() {
            let from = self.anchor.unwrap_or(self.cursor);
            self.cursor = self.snap(byte);
            self.anchor = (from != self.cursor).then_some(from);
        }
    }

    /// バイト位置の語を選ぶ（ダブルクリック）。変換中と空の欄では何もしない。
    pub fn select_word(&mut self, byte: usize) {
        if self.marked.is_some() {
            return;
        }
        let at = self.snap(byte);
        let word = self
            .text
            .split_word_bound_indices()
            .take_while(|&(i, _)| i <= at)
            .last();
        if let Some((i, w)) = word {
            self.anchor = Some(i);
            self.cursor = i + w.len();
        }
    }

    /// `byte` 以下で一番近い書記素の境目。
    fn snap(&self, byte: usize) -> usize {
        if byte >= self.text.len() {
            return self.text.len();
        }
        prev_boundary(&self.text, byte + 1)
    }

    /// 1文字左へ。選んでいれば左の端へ。変換中は何もしない（IME に任せる）。
    pub fn move_left(&mut self) {
        if self.marked.is_none() {
            self.cursor = match self.selection() {
                Some(r) => r.start,
                None => prev_boundary(&self.text, self.cursor),
            };
            self.anchor = None;
        }
    }

    /// 1文字右へ。選んでいれば右の端へ。変換中は何もしない。
    pub fn move_right(&mut self) {
        if self.marked.is_none() {
            self.cursor = match self.selection() {
                Some(r) => r.end,
                None => next_boundary(&self.text, self.cursor),
            };
            self.anchor = None;
        }
    }

    /// 先頭へ。変換中は何もしない。
    pub fn home(&mut self) {
        if self.marked.is_none() {
            self.anchor = None;
            self.cursor = 0;
        }
    }

    /// 末尾へ。変換中は何もしない。
    pub fn end(&mut self) {
        if self.marked.is_none() {
            self.anchor = None;
            self.cursor = self.text.len();
        }
    }

    /// 置き換える範囲。指定が無ければ選んだ範囲、次に変換中の文字、それも無ければカーソル位置。
    fn target(&self, range: Option<Range<usize>>) -> Range<usize> {
        match range {
            Some(r) => {
                let (a, b) = (byte_of(&self.text, r.start), byte_of(&self.text, r.end));
                a.min(b)..b.max(a)
            }
            None => self
                .selection()
                .or_else(|| self.marked.clone())
                .unwrap_or(self.cursor..self.cursor),
        }
    }

    /// 確定した文字を入れる（IME の確定・ふつうの入力）。改行は入れない。
    pub fn replace(&mut self, range: Option<Range<usize>>, text: &str) {
        self.insert(range, text, false);
    }

    /// 複数行の欄用。`replace` と同じだが改行（`\n`）は残す。
    pub fn replace_multiline(&mut self, range: Option<Range<usize>>, text: &str) {
        self.insert(range, text, true);
    }

    fn insert(&mut self, range: Option<Range<usize>>, text: &str, newline: bool) {
        self.remember();
        let r = self.target(range);
        let mut text: String = text
            .chars()
            .filter(|&c| !c.is_control() || (newline && c == '\n'))
            .collect();
        if let Some(max) = self.max_chars {
            let mut room = max
                .saturating_sub(self.text.chars().count() - self.text[r.clone()].chars().count());
            let fit = text
                .graphemes(true)
                .take_while(|g| {
                    let n = g.chars().count();
                    let ok = n <= room;
                    room = room.saturating_sub(n);
                    ok
                })
                .map(str::len)
                .sum();
            self.clipped = fit < text.len();
            text.truncate(fit);
        }
        self.cursor = r.start + text.len();
        self.text.replace_range(r, &text);
        self.marked = None;
        self.anchor = None;
    }

    /// 変換中の文字を置く。空なら変換の取り消し。
    pub fn set_marked(&mut self, range: Option<Range<usize>>, text: &str) {
        self.remember();
        let r = self.target(range);
        let start = r.start;
        self.text.replace_range(r, text);
        self.anchor = None;
        self.marked = (!text.is_empty()).then(|| start..start + text.len());
        self.cursor = start + text.len();
    }

    /// 変換中の文字をそのまま確定する。
    pub fn unmark(&mut self) {
        self.marked = None;
    }

    /// カーソルの前の1文字（書記素）を消す。変換中なら何もしない（IME に任せる）。
    pub fn backspace(&mut self) {
        if self.marked.is_some() {
            return;
        }
        self.remember();
        if !self.take_selection() {
            let a = prev_boundary(&self.text, self.cursor);
            self.text.replace_range(a..self.cursor, "");
            self.cursor = a;
        }
    }

    /// カーソルの後ろの1文字（書記素）を消す。変換中なら何もしない。
    pub fn delete(&mut self) {
        if self.marked.is_some() {
            return;
        }
        self.remember();
        if !self.take_selection() {
            let b = next_boundary(&self.text, self.cursor);
            self.text.replace_range(self.cursor..b, "");
        }
    }

    pub fn is_composing(&self) -> bool {
        self.marked.is_some()
    }
}

impl LineInput {
    /// 伏せ字の写し（最大 `max` 文字）。カーソルと選んだ範囲は同じ文字の位置。
    pub fn masked(&self, max: usize) -> Self {
        let total = self.text.chars().count().min(max);
        let at = |i: usize| {
            self.text
                .get(..i)
                .map_or(0, |p| p.chars().count())
                .min(total)
                * '\u{25CF}'.len_utf8()
        };
        Self {
            text: "\u{25CF}".repeat(total),
            marked: None,
            cursor: at(self.cursor),
            anchor: self.anchor.map(at),
            history: Vec::new(),
            max_chars: self.max_chars,
            clipped: self.clipped,
        }
    }
}

/// カーソルの前と後ろの文字。選んだ部分には `tint` の地の色を敷く。
pub fn halves(input: &LineInput, tint: impl Into<Hsla>) -> (StyledText, StyledText) {
    let (text, at) = (input.text(), input.cursor());
    let at = at.min(text.len());
    let (before, after) = text.split_at(at);
    let (sel, tint) = (input.selection(), tint.into());
    let paint = |s: &str, r: Option<Range<usize>>| {
        StyledText::new(s.to_string()).with_highlights(r.map(|r| (r, background(tint))))
    };
    (
        paint(before, sel.clone().filter(|r| r.end == at)),
        paint(after, sel.filter(|r| r.start == at).map(|r| 0..r.end - at)),
    )
}

/// カーソルを文字（│）として挟んだ文。折り返して出す長い欄に使う。
pub fn with_caret(input: &LineInput, tint: impl Into<Hsla>) -> StyledText {
    let at = input.cursor().min(input.text().len());
    let mut s = input.text().to_string();
    s.insert(at, '\u{2502}');
    let tint = tint.into();
    let shift = '\u{2502}'.len_utf8();
    let sel = input.selection().map(|r| {
        if r.start == at {
            r.start + shift..r.end + shift
        } else {
            r
        }
    });
    StyledText::new(s).with_highlights(sel.map(|r| (r, background(tint))))
}

fn background(tint: Hsla) -> HighlightStyle {
    HighlightStyle {
        background_color: Some(tint),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_text_and_undo() {
        let mut l = LineInput::new("abc");
        assert_eq!(l.selected_text(), None);
        l.select_all();
        assert_eq!(l.selected_text(), Some("abc"));
        l.replace(None, "");
        l.set_marked(None, "か");
        l.replace(None, "漢");
        l.undo();
        assert_eq!(l.text(), "");
        l.undo();
        assert_eq!(l.text(), "abc");
    }

    #[test]
    fn line_input_typing_and_ime() {
        let mut l = LineInput::default();
        l.replace(None, "pd");
        l.replace(None, "f\n");
        assert_eq!(l.text(), "pdf");
        l.backspace();
        assert_eq!(l.committed(), "pd");
        // 変換中: 「ひだり」→「左」で確定
        l.set_marked(None, "ひだり");
        assert!(l.is_composing());
        assert_eq!(l.text(), "pdひだり");
        assert_eq!(l.committed(), "pd");
        assert_eq!(l.marked_utf16(), Some(2..5));
        l.backspace(); // 変換中は IME に任せる
        assert_eq!(l.text(), "pdひだり");
        l.replace(None, "左");
        assert_eq!(l.text(), "pd左");
        assert!(!l.is_composing());
        // UTF-16 の範囲で置き換え（絵文字は2単位）
        let mut e = LineInput::new("a😀b");
        assert_eq!(e.len_utf16(), 4);
        assert_eq!(e.text_for_utf16(1..3), ("😀".into(), 1..3));
        e.replace(Some(1..3), "x");
        assert_eq!(e.text(), "axb");
        // 範囲外は末尾に寄せる
        e.replace(Some(9..9), "!");
        assert_eq!(e.text(), "axb!");
        e.set_marked(None, "か");
        e.set_marked(None, "");
        assert_eq!(e.text(), "axb!");
        assert!(!e.is_composing());
        e.set_marked(None, "き");
        e.unmark();
        assert_eq!(e.committed(), "axb!き");
    }

    #[test]
    fn line_input_max_chars_clips_what_does_not_fit() {
        let mut l = LineInput::new("ab");
        l.max_chars = Some(3);
        l.replace(None, "cd");
        assert_eq!((l.text(), l.clipped), ("abc", true));
        l.backspace();
        assert!(!l.clipped);
        l.set_marked(None, "かんじ");
        l.replace(None, "漢字");
        assert_eq!((l.text(), l.clipped), ("ab漢", true));
        l.select_all();
        l.replace(None, "xyz");
        assert_eq!((l.text(), l.clipped), ("xyz", false));
    }

    #[test]
    fn line_input_select_all() {
        let mut l = LineInput::new("abc");
        l.select_all();
        l.replace(None, "x");
        assert_eq!((l.text(), l.all_selected()), ("x", false));
        l.select_all();
        l.backspace();
        assert_eq!((l.text(), l.cursor()), ("", 0));
        l.select_all(); // 空の欄
        assert!(!l.all_selected());
        let mut m = LineInput::new("ab");
        m.select_all();
        m.move_left();
        assert_eq!((m.cursor(), m.all_selected()), (0, false));
        m.select_all();
        m.set_marked(None, "か");
        assert_eq!(m.text(), "か");
    }

    #[test]
    fn line_input_shift_selects_a_range() {
        let mut l = LineInput::new("あい😀う");
        l.move_key("left", true);
        l.move_key("left", true);
        assert_eq!(l.selection(), Some(6..13));
        l.move_key("right", true); // 戻すと縮む
        assert_eq!(l.selection(), Some(10..13));
        l.replace(None, "x");
        assert_eq!((l.text(), l.selection()), ("あい😀x", None));
        l.move_key("home", true);
        assert!(l.all_selected());
        l.move_key("right", false); // 選んだ右の端へ
        assert_eq!((l.cursor(), l.selection()), (l.text().len(), None));
        l.move_key("home", false);
        l.move_key("right", true);
        l.backspace();
        assert_eq!((l.text(), l.cursor()), ("い😀x", 0));
        l.move_key("right", true);
        l.move_key("end", true);
        l.delete();
        assert_eq!(l.text(), "");
        l.move_key("left", true); // 空の欄
        assert_eq!(l.selection(), None);
        // 端まで戻ると選びは無し
        let mut e = LineInput::new("ab");
        e.move_key("left", true);
        e.move_key("right", true);
        assert_eq!(e.selection(), None);
    }

    #[test]
    fn line_input_drag_and_double_click_select() {
        let mut i = LineInput::new("abc def");
        i.set_cursor_byte(1);
        i.drag_to(5);
        assert_eq!(i.selection(), Some(1..5));
        i.drag_to(1);
        assert_eq!(i.selection(), None);
        i.select_word(5);
        assert_eq!((i.selection(), i.cursor()), (Some(4..7), 7));
        i.select_word(99);
        assert_eq!(i.selection(), Some(4..7));
    }

    #[test]
    fn line_input_multiline_keeps_only_newlines() {
        let mut l = LineInput::new("ab");
        l.move_left();
        l.replace_multiline(None, "\n\t\r1\n");
        assert_eq!((l.text(), l.cursor()), ("a\n1\nb", 4));
    }

    #[test]
    fn line_input_cursor_moves_and_edges() {
        let mut l = LineInput::new("abc");
        assert_eq!((l.cursor(), l.cursor_utf16()), (3, 3));
        l.move_right(); // 末尾でさらに右
        assert_eq!(l.cursor(), 3);
        l.move_left();
        assert_eq!(l.cursor(), 2);
        l.home();
        assert_eq!(l.cursor(), 0);
        l.move_left(); // 先頭でさらに左
        assert_eq!(l.cursor(), 0);
        l.move_right();
        assert_eq!(l.cursor(), 1);
        l.end();
        assert_eq!(l.cursor(), 3);
        let mut e = LineInput::default();
        e.move_left();
        e.move_right();
        e.backspace();
        e.delete();
        assert_eq!((e.text(), e.cursor()), ("", 0));
    }

    #[test]
    fn line_input_insert_backspace_delete_at_cursor() {
        let mut l = LineInput::new("ac");
        l.move_left();
        l.replace(None, "b\t");
        assert_eq!((l.text(), l.cursor()), ("abc", 2));
        l.backspace();
        assert_eq!((l.text(), l.cursor()), ("ac", 1));
        l.delete();
        assert_eq!((l.text(), l.cursor()), ("a", 1));
        l.delete(); // 末尾で Delete
        assert_eq!(l.text(), "a");
        l.home();
        l.backspace(); // 先頭で Backspace
        assert_eq!((l.text(), l.cursor()), ("a", 0));
        l.delete();
        assert_eq!((l.text(), l.cursor()), ("", 0));
        // 範囲の置き換えの後はカーソルが入れた文字の後ろ
        let mut r = LineInput::new("hello");
        r.home();
        r.replace(Some(1..3), "EE");
        assert_eq!((r.text(), r.cursor()), ("hEElo", 3));
    }

    #[test]
    fn line_input_japanese_and_emoji_boundaries() {
        let mut l = LineInput::new("あい😀う");
        l.move_left();
        assert_eq!((l.cursor(), l.cursor_utf16()), (10, 4));
        l.move_left(); // 絵文字は1歩（4バイト・UTF-16 で2）
        assert_eq!((l.cursor(), l.cursor_utf16()), (6, 2));
        l.delete();
        assert_eq!(l.text(), "あいう");
        l.backspace();
        assert_eq!((l.text(), l.cursor()), ("あう", 3));
        // 肌の色つき・国旗・ZWJ の家族・濁点の結合文字・ハングルの字母・母音記号は1文字として動き、消える
        for g in [
            "👍🏽",
            "🇯🇵",
            "👨\u{200D}👩\u{200D}👧",
            "か\u{3099}",
            "e\u{301}",
            "\u{1100}\u{1161}\u{11A8}",
            "\u{915}\u{93F}",
        ] {
            let mut x = LineInput::new(format!("a{g}b"));
            x.move_left();
            x.move_left();
            assert_eq!(x.cursor(), 1, "{g}");
            x.move_right();
            assert_eq!(x.cursor(), 1 + g.len(), "{g}");
            x.backspace();
            assert_eq!(x.text(), "ab", "{g}");
        }
        // 国旗が2つ並ぶと2文字
        let mut f = LineInput::new("🇯🇵🇺🇸");
        f.move_left();
        assert_eq!(f.cursor(), 8);
        // 地域記号が3つなら、国旗1つと残り1つ
        let mut o = LineInput::new("🇯🇵🇺");
        o.move_left();
        assert_eq!(o.cursor(), 8);
        o.move_left();
        assert_eq!(o.cursor(), 0);
        // バイト位置（クリック）は境目に寄せる
        let mut c = LineInput::new("a😀b");
        assert_eq!(c.utf16_of_byte(3), 1);
        assert_eq!(c.utf16_of_byte(5), 3);
        assert_eq!(c.utf16_of_byte(99), 4);
        c.set_cursor_byte(2);
        assert_eq!(c.cursor(), 1);
        c.set_cursor_byte(99);
        assert_eq!(c.cursor(), 6);
    }

    #[test]
    fn line_input_marked_text_at_cursor() {
        let mut l = LineInput::new("pdf");
        l.move_left();
        l.move_left();
        l.set_marked(None, "ひだり");
        assert_eq!(l.text(), "pひだりdf");
        assert_eq!(l.committed(), "pdf");
        assert_eq!(l.marked_utf16(), Some(1..4));
        assert_eq!(l.cursor_utf16(), 4);
        // 変換中の移動・消去・クリックは IME に任せる
        l.move_left();
        l.home();
        l.end();
        l.backspace();
        l.delete();
        l.set_cursor_byte(0);
        assert_eq!((l.text(), l.cursor_utf16()), ("pひだりdf", 4));
        l.replace(None, "左");
        assert_eq!((l.text(), l.cursor()), ("p左df", 4));
        // 取り消し（空）はカーソルを元の位置へ
        l.set_marked(None, "か");
        l.set_marked(None, "");
        assert_eq!((l.text(), l.cursor()), ("p左df", 4));
        // そのまま確定
        l.set_marked(None, "き");
        l.unmark();
        assert_eq!((l.committed().as_str(), l.cursor()), ("p左きdf", 7));
    }
}

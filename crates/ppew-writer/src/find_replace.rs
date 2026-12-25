//! 文書内の検索と置換の欄（⌘F・⌘H、Windows は Ctrl。WR-M3-8b、SPEC:103・120）の決まり。GPUI なし。
//! 検索・置換そのものは `ppew_wml::find_replace`（`Editor`）。ここは欄の状態・該当を順にたどる・置換のあとの動き。
//! 閲覧モードの検索（`reader_mode`）とは別。置換は閲覧モードでは開かない（main.rs が止める）。

use ppew_ui::line_input::LineInput;
use ppew_wml::cell_edit::CellAt;
use ppew_wml::edit::{EditError, Editor, Pos};
pub use ppew_wml::find_replace::{FindOptions, Match, doc_order};
use ppew_wml::model::{Block, Document};

#[derive(Clone, Debug, PartialEq)]
pub struct FindBar {
    /// ⌘H（置換つき）で開いたか。
    pub show_replace: bool,
    pub find: LineInput,
    pub replace: LineInput,
    /// 入力を受けているのが置換の欄か。
    pub on_replace: bool,
    /// 文字の入力がこの帯に向くか（本文をクリックすると外れる）。
    pub active: bool,
    pub opts: FindOptions,
    pub hits: Vec<Match>,
    pub cur: usize,
    /// 直前の「すべて置換」で置き換えた数（次の検索や移動で消える）。
    replaced_all: Option<usize>,
}

impl FindBar {
    pub fn new(show_replace: bool) -> Self {
        Self {
            show_replace,
            find: LineInput::new(""),
            replace: LineInput::new(""),
            on_replace: false,
            active: true,
            opts: FindOptions::default(),
            hits: vec![],
            cur: 0,
            replaced_all: None,
        }
    }

    /// 文字・変換を受ける欄。
    pub fn input_mut(&mut self) -> &mut LineInput {
        if self.on_replace && self.show_replace {
            &mut self.replace
        } else {
            &mut self.find
        }
    }

    pub fn input(&self) -> &LineInput {
        if self.on_replace && self.show_replace {
            &self.replace
        } else {
            &self.find
        }
    }

    /// Tab: 検索の欄と置換の欄を行き来する。
    pub fn switch_field(&mut self) {
        if self.show_replace {
            self.on_replace = !self.on_replace;
        }
    }

    /// 検索語・設定が変わったあとの引き直し。`near` 以降の最初の該当を選ぶ（無ければ先頭）。
    pub fn refresh(&mut self, ed: &Editor, (cell, near): (Option<CellAt>, Pos)) {
        self.replaced_all = None;
        let q = self.find.committed();
        self.hits = if q.is_empty() {
            vec![]
        } else {
            ed.find_all(&q, &self.opts).unwrap_or_default()
        };
        let near = doc_order(cell, near);
        self.cur = self
            .hits
            .iter()
            .position(|m| doc_order(m.cell, m.from) >= near)
            .unwrap_or(0);
    }

    pub fn current(&self) -> Option<Match> {
        self.hits.get(self.cur).copied()
    }

    /// 次（前）の該当へ（端で回る）。
    pub fn step(&mut self, forward: bool) -> Option<Match> {
        self.replaced_all = None;
        let n = self.hits.len();
        if n == 0 {
            return None;
        }
        self.cur = if forward {
            (self.cur + 1) % n
        } else {
            (self.cur + n - 1) % n
        };
        self.current()
    }

    pub fn toggle_case(&mut self) {
        self.opts.case_sensitive = !self.opts.case_sensitive;
    }

    pub fn toggle_word(&mut self) {
        self.opts.whole_word = !self.opts.whole_word;
    }

    /// 書式つき検索: 太字（斜体）の文字だけ ↔ 問わない。
    pub fn toggle_bold(&mut self) {
        self.opts.bold = self.opts.bold.is_none().then_some(true);
    }

    pub fn toggle_italic(&mut self) {
        self.opts.italic = self.opts.italic.is_none().then_some(true);
    }

    pub fn toggle_underline(&mut self) {
        self.opts.underline = self.opts.underline.is_none().then_some(true);
    }

    /// 段落スタイルの条件を、指定なし → 本文で使っているスタイル（定義の順）→ 指定なし と切り替える。
    pub fn cycle_style(&mut self, doc: &Document) {
        let in_cells = doc.body.iter().flat_map(|b| match b {
            Block::Table(t) => t.rows.iter().flat_map(|r| &r.cells).flatten().collect(),
            other => vec![other],
        });
        let used: Vec<String> = in_cells
            .filter_map(|b| match b {
                Block::Paragraph(p) => Some(doc.resolve_style(p.style_id.as_deref())?.id),
                _ => None,
            })
            .collect();
        let mut ids = doc
            .styles
            .iter()
            .filter(|s| s.is_paragraph && used.contains(&s.id))
            .map(|s| &s.id);
        if let Some(now) = &self.opts.style {
            ids.find(|i| *i == now);
        }
        self.opts.style = ids.next().cloned();
    }

    /// 帯に出す条件のボタン（名前, 入っているか）。番号は `toggle` に渡す。
    pub fn toggles(&self, doc: &Document) -> [(String, bool); 6] {
        let o = &self.opts;
        let style = o.style.as_ref().and_then(|id| {
            let choices = crate::styles_ui::choices(doc);
            choices.into_iter().find(|c| &c.0 == id).map(|c| c.1)
        });
        [
            ("大/小を区別".into(), o.case_sensitive),
            ("単語のみ".into(), o.whole_word),
            ("太字のみ".into(), o.bold.is_some()),
            ("斜体のみ".into(), o.italic.is_some()),
            ("下線のみ".into(), o.underline.is_some()),
            (
                style
                    .as_deref()
                    .map_or_else(|| "スタイル".into(), |s| format!("スタイル: {s}")),
                o.style.is_some(),
            ),
        ]
    }

    pub fn toggle(&mut self, i: usize, doc: &Document) {
        match i {
            0 => self.toggle_case(),
            1 => self.toggle_word(),
            2 => self.toggle_bold(),
            3 => self.toggle_italic(),
            4 => self.toggle_underline(),
            _ => self.cycle_style(doc),
        }
    }

    /// 選んでいる該当を置き換える。置換した文字は探し直さず、その後ろの該当へ移る。置換した数（0 か 1）。
    pub fn replace_current(&mut self, ed: &mut Editor) -> Result<usize, EditError> {
        let Some(m) = self.current() else {
            return Ok(0);
        };
        let with = self.replace.committed();
        ed.replace_match(m, &with)?;
        let after = Pos {
            block: m.from.block,
            offset: m.from.offset + with.chars().count(),
        };
        self.refresh(ed, (m.cell, after));
        Ok(1)
    }

    /// すべて置き換える（1歩で元に戻る）。置換した数。
    pub fn replace_all(&mut self, ed: &mut Editor) -> Result<usize, EditError> {
        let q = self.find.committed();
        if q.is_empty() {
            return Ok(0);
        }
        let n = ed.replace_all(&q, &self.replace.committed(), &self.opts)?;
        let top = Pos {
            block: 0,
            offset: 0,
        };
        self.refresh(ed, (None, top));
        self.replaced_all = Some(n).filter(|&n| n > 0);
        Ok(n)
    }

    /// 欄の横に出す一言。
    pub fn status(&self) -> String {
        if let Some(n) = self.replaced_all {
            format!("{n}件置換しました")
        } else if self.find.committed().is_empty() {
            String::new()
        } else if self.hits.is_empty() {
            "見つかりません".to_string()
        } else {
            format!("{}件中 {}", self.hits.len(), self.cur + 1)
        }
    }
}

#[cfg(test)]
#[allow(clippy::module_inception)]
mod find_replace {
    use super::*;
    use ppew_wml::model::{Paragraph, Run, Style};

    fn ed(texts: &[&str]) -> Editor {
        let mut d = Document::new_blank();
        d.body = texts
            .iter()
            .map(|t| {
                Block::Paragraph(Paragraph {
                    runs: vec![Run {
                        text: (*t).to_string(),
                        ..Default::default()
                    }]
                    .into(),
                    ..Default::default()
                })
            })
            .collect();
        Editor::new(d)
    }

    fn text(e: &Editor, b: usize) -> String {
        match &e.document().body[b] {
            Block::Paragraph(p) => p.runs.iter().map(|r| r.text.as_str()).collect(),
            _ => String::new(),
        }
    }

    fn bar(q: &str, with: &str) -> FindBar {
        let mut f = FindBar::new(true);
        f.find.replace(None, q);
        f.replace.replace(None, with);
        f
    }

    #[test]
    fn steps_through_hits_and_wraps() {
        let e = ed(&["ab ab", "xab"]);
        let mut f = bar("ab", "");
        f.refresh(
            &e,
            (
                None,
                Pos {
                    block: 0,
                    offset: 1,
                },
            ),
        );
        assert_eq!((f.hits.len(), f.cur), (3, 1));
        assert_eq!(f.status(), "3件中 2");
        assert_eq!(f.step(true).map(|m| m.from.block), Some(1));
        assert_eq!(f.step(true).map(|m| m.from.offset), Some(0));
        assert_eq!(f.step(false).map(|m| m.from.block), Some(1));
        // 無い語・空の語。
        f.find = LineInput::new("zz");
        f.refresh(
            &e,
            (
                None,
                Pos {
                    block: 0,
                    offset: 0,
                },
            ),
        );
        assert_eq!(
            (f.status().as_str(), f.step(true)),
            ("見つかりません", None)
        );
        f.find = LineInput::new("");
        f.refresh(
            &e,
            (
                None,
                Pos {
                    block: 0,
                    offset: 0,
                },
            ),
        );
        assert_eq!(f.status(), "");
    }

    #[test]
    fn replace_current_moves_on_and_does_not_loop() {
        let mut e = ed(&["a a"]);
        let mut f = bar("a", "aa");
        f.refresh(
            &e,
            (
                None,
                Pos {
                    block: 0,
                    offset: 0,
                },
            ),
        );
        assert_eq!(f.replace_current(&mut e).unwrap(), 1);
        assert_eq!(text(&e, 0), "aa a");
        // 置換した文字は飛ばして、次の元の該当（いまは offset 3）へ。
        assert_eq!(f.current().map(|m| m.from.offset), Some(3));
        assert_eq!(f.replace_current(&mut e).unwrap(), 1);
        assert_eq!(text(&e, 0), "aa aa");
    }

    #[test]
    fn replace_all_is_one_undo_step_and_respects_options() {
        let mut e = ed(&["Cat cat", "concat"]);
        let mut f = bar("cat", "dog");
        f.toggle_word();
        f.refresh(
            &e,
            (
                None,
                Pos {
                    block: 0,
                    offset: 0,
                },
            ),
        );
        assert_eq!(f.hits.len(), 2);
        assert_eq!(f.replace_all(&mut e).unwrap(), 2);
        assert_eq!(
            (text(&e, 0), text(&e, 1)),
            ("dog dog".into(), "concat".into())
        );
        assert!(e.undo());
        assert_eq!(text(&e, 0), "Cat cat");
        f.toggle_case();
        f.refresh(
            &e,
            (
                None,
                Pos {
                    block: 0,
                    offset: 0,
                },
            ),
        );
        assert_eq!(f.hits.len(), 1);
        assert_eq!(bar("", "x").replace_all(&mut e).unwrap(), 0);
    }

    #[test]
    fn format_toggles_narrow_the_hits() {
        let mut e = ed(&["ab ab"]);
        let at = |offset| Pos { block: 0, offset };
        e.apply(ppew_wml::edit::Edit::SetRunFormat {
            from: at(3),
            to: at(5),
            bold: Some(true),
            italic: None,
        })
        .unwrap();
        let mut f = bar("ab", "");
        f.toggle_bold();
        f.refresh(&e, (None, at(0)));
        assert_eq!(
            (f.hits.len(), f.current().map(|m| m.from)),
            (1, Some(at(3)))
        );
        f.toggle_italic();
        f.refresh(&e, (None, at(0)));
        assert_eq!(f.hits.len(), 0);
        f.toggle_bold();
        f.toggle_italic();
        f.refresh(&e, (None, at(0)));
        assert_eq!(f.hits.len(), 2);
    }

    #[test]
    fn style_and_underline_conditions_limit_replace() {
        let mut e = ed(&["ab", "ab"]);
        let mut d = e.document().clone();
        d.styles = vec![Style {
            id: "H1".into(),
            name: "見出し 1".into(),
            is_paragraph: true,
            bold: Some(true),
            ..Default::default()
        }];
        if let Block::Paragraph(p) = &mut d.body[1] {
            p.style_id = Some("H1".into());
        }
        e = Editor::new(d);
        let start = Pos {
            block: 0,
            offset: 0,
        };
        let mut f = bar("ab", "x");
        f.cycle_style(e.document());
        assert_eq!(f.opts.style.as_deref(), Some("H1"));
        assert!(f.toggles(e.document())[5].0.contains('1'));
        f.refresh(&e, (None, start));
        assert_eq!(f.hits.len(), 1);
        assert_eq!(f.replace_all(&mut e).unwrap(), 1);
        assert_eq!((text(&e, 0), text(&e, 1)), ("ab".into(), "x".into()));
        f.cycle_style(e.document());
        assert_eq!(f.opts.style, None);
        // 段落スタイルの太字も「太字のみ」に当たる。下線は無いので 0 件。
        f.find = LineInput::new("x");
        f.toggle_bold();
        f.refresh(&e, (None, start));
        assert_eq!(f.hits.len(), 1);
        f.toggle_underline();
        f.refresh(&e, (None, start));
        assert_eq!(f.hits.len(), 0);
    }

    #[test]
    fn fields_switch_only_with_replace() {
        let mut f = FindBar::new(false);
        f.switch_field();
        assert!(!f.on_replace);
        let mut f = FindBar::new(true);
        f.switch_field();
        f.input_mut().replace(None, "x");
        assert_eq!(f.replace.text(), "x");
        assert_eq!(f.find.text(), "");
    }
}

//! 文書内の検索と置換の欄（⌘F・⌘H、Windows は Ctrl。WR-M3-8b、SPEC:103・120）の決まり。GPUI なし。
//! 検索・置換そのものは `ppew_wml::find_replace`（`Editor`）。ここは欄の状態・該当を順にたどる・置換のあとの動き。
//! 閲覧モードの検索（`reader_mode`）とは別。置換は閲覧モードでは開かない（main.rs が止める）。

use ppew_ui::line_input::LineInput;
use ppew_wml::edit::{EditError, Editor, Pos};
pub use ppew_wml::find_replace::{FindOptions, Match};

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
    pub fn refresh(&mut self, ed: &Editor, near: Pos) {
        let q = self.find.committed();
        self.hits = if q.is_empty() {
            vec![]
        } else {
            ed.find_all(&q, &self.opts).unwrap_or_default()
        };
        self.cur = self.hits.iter().position(|m| m.from >= near).unwrap_or(0);
    }

    pub fn current(&self) -> Option<Match> {
        self.hits.get(self.cur).copied()
    }

    /// 次（前）の該当へ（端で回る）。
    pub fn step(&mut self, forward: bool) -> Option<Match> {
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
        self.refresh(ed, after);
        Ok(1)
    }

    /// すべて置き換える（1歩で元に戻る）。置換した数。
    pub fn replace_all(&mut self, ed: &mut Editor) -> Result<usize, EditError> {
        let q = self.find.committed();
        if q.is_empty() {
            return Ok(0);
        }
        let n = ed.replace_all(&q, &self.replace.committed(), &self.opts)?;
        self.refresh(
            ed,
            Pos {
                block: 0,
                offset: 0,
            },
        );
        Ok(n)
    }

    /// 欄の横に出す一言。
    pub fn status(&self) -> String {
        if self.find.committed().is_empty() {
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
    use ppew_wml::model::{Block, Document, Paragraph, Run};

    fn ed(texts: &[&str]) -> Editor {
        let mut d = Document::new_blank();
        d.body = texts
            .iter()
            .map(|t| {
                Block::Paragraph(Paragraph {
                    runs: vec![Run {
                        text: (*t).to_string(),
                        ..Default::default()
                    }],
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
            Pos {
                block: 0,
                offset: 1,
            },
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
            Pos {
                block: 0,
                offset: 0,
            },
        );
        assert_eq!(
            (f.status().as_str(), f.step(true)),
            ("見つかりません", None)
        );
        f.find = LineInput::new("");
        f.refresh(
            &e,
            Pos {
                block: 0,
                offset: 0,
            },
        );
        assert_eq!(f.status(), "");
    }

    #[test]
    fn replace_current_moves_on_and_does_not_loop() {
        let mut e = ed(&["a a"]);
        let mut f = bar("a", "aa");
        f.refresh(
            &e,
            Pos {
                block: 0,
                offset: 0,
            },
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
            Pos {
                block: 0,
                offset: 0,
            },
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
            Pos {
                block: 0,
                offset: 0,
            },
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
        f.refresh(&e, at(0));
        assert_eq!(
            (f.hits.len(), f.current().map(|m| m.from)),
            (1, Some(at(3)))
        );
        f.toggle_italic();
        f.refresh(&e, at(0));
        assert_eq!(f.hits.len(), 0);
        f.toggle_bold();
        f.toggle_italic();
        f.refresh(&e, at(0));
        assert_eq!(f.hits.len(), 2);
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

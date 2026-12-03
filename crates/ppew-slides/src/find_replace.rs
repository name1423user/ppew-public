//! 編集画面の検索と置換（PLAN M6-T03、AC-033・034・042・044）の決まり: キー、当たりの移動、置換の操作。
//!
//! 当たり方と置換の操作は `ppew_core::search`（閲覧モードの検索と同じ）。画面（`viewer/find.rs`）は
//! ここで作った `Op` を `Viewer::edit` に渡すだけ（すべて置換は1回の元に戻すになる）。ウィンドウなしでテストできる。

use ppew_core::edit::Op;
use ppew_core::model::Presentation;
use ppew_core::search::{self, Hit};

/// 検索のキーの意味。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindKey {
    /// 検索欄を開く（⌘F / Ctrl+F）。
    Find,
    /// 次（真）・前の当たり（⌘G / ⇧⌘G、Windows は F3 / Shift+F3）。
    Next(bool),
}

pub fn find_key(key: &str, secondary: bool, shift: bool) -> Option<FindKey> {
    match (key, secondary) {
        ("f", true) if !shift => Some(FindKey::Find),
        ("g", true) | ("f3", false) => Some(FindKey::Next(!shift)),
        _ => None,
    }
}

pub const MSG_NOT_FOUND: &str = "見つかりません";
pub const MSG_LOCKED: &str = "この当たりは置き換えられません（マスター・SmartArt・グラフのラベル）";
pub const MSG_NONE_EDITABLE: &str = "置き換えられる当たりがありません";
/// 閲覧モードで置換を押したとき（コマンド検索の `available` と同じ文言、AC-042）。
pub const MSG_READING: &str = "閲覧モードでは使えません";

/// 検索と置換の欄の状態（欄を出している間だけ持つ）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FindReplace {
    pub query: String,
    pub with: String,
    /// 置換の欄も出す（閲覧モードでは出さない、AC-042）。
    pub replacing: bool,
    pub hits: Vec<Hit>,
    /// 今の当たり（`hits` の番号）。
    pub at: Option<usize>,
}

impl FindReplace {
    /// 検索し直して、`from` 枚目以降の最初の当たりを選ぶ（無ければ先頭）。
    pub fn run(&mut self, pres: &Presentation, query: &str, from: usize) -> Option<&Hit> {
        self.query = query.to_string();
        self.hits = search::find(pres, query);
        self.at = self
            .hits
            .iter()
            .position(|h| h.slide >= from)
            .or((!self.hits.is_empty()).then_some(0));
        self.current()
    }

    /// 資料が変わった後に探し直す。今の番号はそのまま（はみ出せば先頭へ）。
    pub fn refresh(&mut self, pres: &Presentation) {
        self.hits = search::find(pres, &self.query);
        self.at = match self.at {
            Some(a) if a < self.hits.len() => Some(a),
            _ => (!self.hits.is_empty()).then_some(0),
        };
    }

    /// 次（`forward`）・前の当たりへ。端で回る。
    pub fn next(&mut self, forward: bool) -> Option<&Hit> {
        let n = self.hits.len();
        let at = self.at?;
        self.at = Some(if forward {
            (at + 1) % n
        } else {
            (at + n - 1) % n
        });
        self.current()
    }

    pub fn current(&self) -> Option<&Hit> {
        self.hits.get(self.at?)
    }

    /// 検索欄の横に出す文言。
    pub fn status(&self) -> String {
        match (self.at, self.query.trim().is_empty()) {
            (_, true) => String::new(),
            (Some(a), _) => format!("{}件中 {}件目", self.hits.len(), a + 1),
            (None, _) => MSG_NOT_FOUND.into(),
        }
    }

    /// 今の当たりを置き換えられるか（「1件置換」の見た目）。
    pub fn can_replace_one(&self) -> bool {
        self.current().is_some_and(|h| h.editable)
    }

    /// 今の当たりを置換語にする操作。
    /// 閲覧モード（`reading`）では作らない（AC-042）。
    pub fn replace_one_op(&self, pres: &Presentation, reading: bool) -> Result<Op, &'static str> {
        if reading {
            return Err(MSG_READING);
        }
        let hit = self.current().ok_or(MSG_NOT_FOUND)?;
        if !hit.editable {
            return Err(MSG_LOCKED);
        }
        search::replace_op(pres, hit, &self.with).map_err(|_| MSG_LOCKED)
    }

    /// 1件置換した後: 探し直し、置き換えた文字の後の当たりへ進む
    /// （置換語に検索語が含まれても同じ所を繰り返さない）。
    pub fn after_replace_one(&mut self, pres: &Presentation) {
        let Some(old) = self.current().cloned() else {
            return;
        };
        let at = self.at.unwrap_or(0);
        self.hits = search::find(pres, &self.query);
        let (start, end) = (old.range.start, old.range.start + self.with.len());
        let inside = self
            .hits
            .iter()
            .filter(|h| h.place == old.place && h.range.start >= start && h.range.end <= end)
            .count();
        let n = self.hits.len();
        self.at = (n > 0).then(|| (at + inside) % n);
    }

    /// 置き換えられる当たりをすべて置換語にする操作（`Viewer::edit` に渡すと1回分になる）。
    pub fn replace_all_ops(
        &self,
        pres: &Presentation,
        reading: bool,
    ) -> Result<Vec<Op>, &'static str> {
        if reading {
            return Err(MSG_READING);
        }
        let ops = search::replace_all_ops(pres, &self.query, &self.with)
            .map_err(|_| MSG_NONE_EDITABLE)?;
        if ops.is_empty() {
            return Err(if self.hits.is_empty() {
                MSG_NOT_FOUND
            } else {
                MSG_NONE_EDITABLE
            });
        }
        Ok(ops)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::edit::{EditError, History};
    use ppew_core::model::{
        Emu, Geometry, Paragraph, Run, Shape, ShapeKind, Slide, SourceRef, TextBody, Transform,
    };

    fn shape(t: &str, inherited: bool) -> Shape {
        Shape {
            id: 1,
            name: String::new(),
            transform: Transform::default(),
            kind: ShapeKind::Geometry(Geometry {
                text: Some(TextBody {
                    paragraphs: vec![Paragraph {
                        runs: vec![Run {
                            text: t.into(),
                            ..Run::default()
                        }],
                        ..Paragraph::default()
                    }],
                    ..TextBody::default()
                }),
                ..Geometry::default()
            }),
            source: SourceRef::default(),
            inherited,
            hyperlink: None,
            placeholder: None,
        }
    }

    fn pres() -> Presentation {
        let slide = |shapes| Slide {
            shapes,
            ..Slide::default()
        };
        Presentation {
            slide_size: (Emu(1), Emu(1)),
            slides: vec![
                slide(vec![shape("猫と犬と猫", false)]),
                slide(vec![shape("ロゴの猫", true)]),
                slide(vec![shape("ＣＡＴ cat", false)]),
            ],
            fonts_used: Vec::new(),
            layouts: Vec::new(),
            ..Presentation::default()
        }
    }

    fn text(p: &Presentation, slide: usize) -> String {
        match &p.slides[slide].shapes[0].kind {
            ShapeKind::Geometry(g) => g
                .text
                .iter()
                .flat_map(|b| &b.paragraphs)
                .flat_map(|p| &p.runs)
                .map(|r| r.text.as_str())
                .collect(),
            _ => String::new(),
        }
    }

    #[test]
    fn find_replace_keys() {
        assert_eq!(find_key("f", true, false), Some(FindKey::Find));
        assert_eq!(find_key("f", false, false), None);
        assert_eq!(find_key("f", true, true), None);
        assert_eq!(find_key("g", true, false), Some(FindKey::Next(true)));
        assert_eq!(find_key("g", true, true), Some(FindKey::Next(false)));
        assert_eq!(find_key("f3", false, false), Some(FindKey::Next(true)));
        assert_eq!(find_key("f3", false, true), Some(FindKey::Next(false)));
        assert_eq!(find_key("g", false, false), None);
    }

    /// AC-033: 件数・次と前・今の枚から・見つからない。
    #[test]
    fn find_replace_moves_between_hits() {
        let p = pres();
        let mut f = FindReplace::default();
        assert_eq!(f.run(&p, "猫", 0).map(|h| h.slide), Some(0));
        assert_eq!(f.status(), "3件中 1件目");
        assert_eq!(f.next(true).map(|h| h.slide), Some(0));
        assert_eq!(f.next(true).map(|h| h.slide), Some(1));
        assert!(!f.can_replace_one()); // マスター由来
        assert_eq!(f.replace_one_op(&p, false), Err(MSG_LOCKED));
        assert_eq!(f.next(true).map(|h| h.slide), Some(0)); // 端で回る
        assert_eq!(f.next(false).map(|h| h.slide), Some(1));
        assert_eq!(f.run(&p, "猫", 1).map(|h| h.slide), Some(1));
        assert_eq!(f.run(&p, "猫", 2).map(|h| h.slide), Some(0));
        assert_eq!(f.run(&p, "cat", 0).map(|h| h.slide), Some(2));
        assert_eq!(f.hits.len(), 2); // 全角・大文字も当たる
        assert_eq!(f.run(&p, "鳥", 0), None);
        assert_eq!(f.status(), MSG_NOT_FOUND);
        assert_eq!(f.next(true), None);
        assert_eq!(f.replace_all_ops(&p, false), Err(MSG_NOT_FOUND));
        f.run(&p, " ", 0);
        assert_eq!(f.status(), "");
    }

    /// AC-034: 1件置換で次の当たりへ、すべて置換は1回の元に戻すで全部戻る。
    #[test]
    fn find_replace_one_and_all() -> Result<(), EditError> {
        let mut p = pres();
        let mut h = History::new();
        let mut f = FindReplace {
            with: "猫猫".into(),
            ..FindReplace::default()
        };
        f.run(&p, "猫", 0);
        assert!(f.can_replace_one());
        let op = f
            .replace_one_op(&p, false)
            .map_err(|_| EditError::WrongTarget)?;
        h.apply(&mut p, op)?;
        f.after_replace_one(&p);
        assert_eq!(text(&p, 0), "猫猫と犬と猫");
        // 置き換えた「猫猫」の2件を飛ばして、元の2件目へ
        assert_eq!(f.hits.len(), 4);
        assert_eq!(f.at, Some(2));
        assert_eq!(f.current().map(|h| h.range.start), Some("猫猫と犬と".len()));

        let ops = f
            .replace_all_ops(&p, false)
            .map_err(|_| EditError::WrongTarget)?;
        h.apply_group(&mut p, ops)?;
        assert_eq!(text(&p, 0), "猫猫猫猫と犬と猫猫");
        assert_eq!(text(&p, 1), "ロゴの猫"); // マスター由来は変えない
        f.refresh(&p);
        assert_eq!(f.hits.len(), 7);
        assert!(h.undo(&mut p)?);
        assert_eq!(text(&p, 0), "猫猫と犬と猫");

        // 置き換えられる当たりが無い
        f.run(&p, "ロゴ", 0);
        assert_eq!(f.replace_all_ops(&p, false), Err(MSG_NONE_EDITABLE));
        // 当たりが消えたら refresh で先頭へ・無ければ None
        f.run(&p, "犬", 0);
        f.with = String::new();
        let op = f
            .replace_one_op(&p, false)
            .map_err(|_| EditError::WrongTarget)?;
        h.apply(&mut p, op)?;
        f.after_replace_one(&p);
        assert_eq!(f.at, None);
        assert_eq!(f.status(), MSG_NOT_FOUND);
        Ok(())
    }

    /// 編集の後の探し直し: 番号は残し、はみ出せば先頭へ、当たりが無ければ None。
    #[test]
    fn find_replace_refresh_keeps_or_resets() {
        let p = pres();
        let mut f = FindReplace::default();
        f.run(&p, "猫", 0);
        f.hits.clear();
        f.at = Some(1);
        f.refresh(&p);
        assert_eq!((f.hits.len(), f.at), (3, Some(1)));
        f.at = Some(3); // ちょうど件数
        f.refresh(&p);
        assert_eq!(f.at, Some(0));
        f.query = "鳥".into();
        f.refresh(&p);
        assert_eq!(f.at, None);
    }

    /// AC-042: 閲覧モードでは置換の入口（⌘K の置換・置換欄の Enter・すべて置換）を押しても資料が変わらない。
    #[test]
    fn find_replace_reading_mode_changes_nothing() {
        use crate::command_palette::{Command, Ctx, available};
        use crate::inspector::PanelKind;
        let p = pres();
        let mut f = FindReplace {
            with: "犬".into(),
            replacing: true,
            ..FindReplace::default()
        };
        f.run(&p, "猫", 0);
        assert!(f.can_replace_one());
        let reading = Ctx {
            kind: PanelKind::Slide,
            has_text: false,
            reading: true,
            can_undo: false,
            can_redo: false,
            slides: 3,
            narrow: false,
            external: crate::external::External::None,
            can_overwrite: false,
        };
        assert_eq!(available(Command::Replace, &reading), Err(MSG_READING));
        assert_eq!(f.replace_one_op(&p, true), Err(MSG_READING));
        assert_eq!(f.replace_all_ops(&p, true), Err(MSG_READING));
        assert_eq!(text(&p, 0), "猫と犬と猫");
        // 編集モードなら作れる（同じ状態で、閲覧モードだけが止めている）
        assert!(f.replace_one_op(&p, false).is_ok());
    }
}

//! 見出しを節ごと動かす（WR-M3-9c）。節は見出しから、次の同じ（か上の）段の見出しの手前まで。
//! 動かすのは本文の差し替え1歩なので、1回で元に戻せる。

use crate::edit::{EditError, Editor, Step};
use crate::model::*;

fn level_of(s: &str) -> Option<u8> {
    let l = s.trim().to_lowercase();
    ["heading", "見出し"].iter().find_map(|p| {
        l.strip_prefix(p)?
            .trim()
            .parse::<u8>()
            .ok()
            .filter(|n| (1..=9).contains(n))
    })
}

fn heading_level(doc: &Document, b: &Block) -> Option<u8> {
    let Block::Paragraph(p) = b else { return None };
    let id = p.style_id.as_deref()?;
    doc.resolve_style(Some(id))
        .and_then(|s| level_of(&s.name).or_else(|| level_of(&s.id)))
        .or_else(|| level_of(id))
}

impl Editor {
    /// `heading` の見出しの節（`start..end`、`end` は含めない）。見出しでなければ `OutOfRange`。
    pub fn section_range(&self, heading: usize) -> Result<(usize, usize), EditError> {
        let doc = self.document();
        let b = doc.body.get(heading).ok_or(EditError::NoSuchBlock)?;
        let lv = heading_level(doc, b).ok_or(EditError::OutOfRange)?;
        let end = (heading + 1..doc.body.len())
            .find(|&i| heading_level(doc, &doc.body[i]).is_some_and(|l| l <= lv))
            .unwrap_or(doc.body.len());
        Ok((heading, end))
    }

    /// 節を、移動前の本文の `to` 番目のブロックの手前へ動かす（`to == 本文の長さ` で末尾）。
    /// 節の中や、動かしても変わらない位置（節の直前・直後）は断る。
    pub fn move_section(&mut self, heading: usize, to: usize) -> Result<(), EditError> {
        let (s, e) = self.section_range(heading)?;
        let body = &self.document().body;
        if to > body.len() || (s..=e).contains(&to) {
            return Err(EditError::OutOfRange);
        }
        // mutants: equivalent — to == e は上で断るので >= と同じ
        let (at, remove, with) = if to > e {
            (s, to - s, [&body[e..to], &body[s..e]].concat())
        } else {
            (to, e - to, [&body[s..e], &body[to..s]].concat())
        };
        self.run(Step::Body(at, remove, with))
    }
}

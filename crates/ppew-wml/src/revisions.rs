//! 変更履歴の表示（WR-M4-1a）。読み込んだ印（`Paragraph::revisions`）から、
//! 「すべて表示」「変更後のみ」「変更前」の文字列の並びを返す。記録・承諾・却下は WR-M4-2a。

use crate::model::{Block, Document, Paragraph, RevisionKind, RevisionMark};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevisionView {
    /// 挿入と削除の両方を印つきで見せる。
    AllMarkup,
    /// 変更後（挿入は残し、削除は消す）。
    Final,
    /// 変更前（挿入は消し、削除は残す）。
    Original,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegKind {
    Normal,
    Inserted,
    Deleted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub text: String,
    pub kind: SegKind,
}

/// 段落の文字列を、表示の種類に応じた断片に分ける（同じ種類は連結）。
pub fn segments(p: &Paragraph, view: RevisionView) -> Vec<Segment> {
    let chars: Vec<char> = p.runs.iter().flat_map(|r| r.text.chars()).collect();
    let mut out: Vec<Segment> = vec![];
    let mut push = |c: char, kind: SegKind| match out.last_mut() {
        Some(l) if l.kind == kind => l.text.push(c),
        _ => out.push(Segment {
            text: c.to_string(),
            kind,
        }),
    };
    let deletes_at = |i: usize| {
        p.revisions
            .iter()
            .filter(move |m| m.kind == RevisionKind::Delete && m.start == i)
    };
    for i in 0..=chars.len() {
        if view != RevisionView::Final {
            for m in deletes_at(i) {
                let kind = if view == RevisionView::AllMarkup {
                    SegKind::Deleted
                } else {
                    SegKind::Normal
                };
                m.text.chars().for_each(|c| push(c, kind));
            }
        }
        let Some(&c) = chars.get(i) else { break };
        let inserted = p
            .revisions
            .iter()
            .any(|m| m.kind == RevisionKind::Insert && (m.start..m.end).contains(&i));
        match (inserted, view) {
            (true, RevisionView::Original) => {}
            (true, RevisionView::AllMarkup) => push(c, SegKind::Inserted),
            _ => push(c, SegKind::Normal),
        }
    }
    out
}

pub fn view_text(p: &Paragraph, view: RevisionView) -> String {
    segments(p, view).into_iter().map(|s| s.text).collect()
}

/// 変更履歴の1件と、その本文のブロックの位置（表の中は表のブロックの位置）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionEntry {
    pub block: usize,
    pub mark: RevisionMark,
}

pub fn list(doc: &Document) -> Vec<RevisionEntry> {
    fn walk(blocks: &[Block], top: Option<usize>, out: &mut Vec<RevisionEntry>) {
        for (i, b) in blocks.iter().enumerate() {
            let block = top.unwrap_or(i);
            match b {
                Block::Paragraph(p) => out.extend(p.revisions.iter().map(|m| RevisionEntry {
                    block,
                    mark: m.clone(),
                })),
                Block::Table(t) => t
                    .rows
                    .iter()
                    .flat_map(|r| &r.cells)
                    .for_each(|c| walk(c, Some(block), out)),
                Block::Other(_) => {}
            }
        }
    }
    let mut out = vec![];
    walk(&doc.body, None, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docx::{XmlLimits, parse_document_xml};

    fn doc() -> Document {
        let x = b"<w:document xmlns:w=\"w\"><w:body><w:p><w:r><w:t>ab</w:t></w:r><w:ins w:id=\"1\" w:author=\"A\" w:date=\"d\"><w:r><w:t>XY</w:t></w:r></w:ins><w:del w:id=\"2\" w:author=\"B\" w:date=\"d\"><w:r><w:delText>gone</w:delText></w:r></w:del><w:r><w:rPr><w:rPrChange w:id=\"3\" w:author=\"A\"/></w:rPr><w:t>cd</w:t></w:r></w:p></w:body></w:document>";
        parse_document_xml(x, "d", &XmlLimits::default()).unwrap()
    }

    #[test]
    fn views() {
        let d = doc();
        let Block::Paragraph(p) = &d.body[0] else {
            panic!()
        };
        assert_eq!(view_text(p, RevisionView::Final), "abXYcd");
        assert_eq!(view_text(p, RevisionView::Original), "abgonecd");
        let s = segments(p, RevisionView::AllMarkup);
        let kinds: Vec<_> = s.iter().map(|x| (x.text.as_str(), x.kind)).collect();
        assert_eq!(
            kinds,
            vec![
                ("ab", SegKind::Normal),
                ("XY", SegKind::Inserted),
                ("gone", SegKind::Deleted),
                ("cd", SegKind::Normal)
            ]
        );
    }

    #[test]
    fn list_has_authors_and_kinds() {
        let l = list(&doc());
        let k: Vec<_> = l
            .iter()
            .map(|e| (e.mark.kind, e.mark.author.as_str()))
            .collect();
        assert_eq!(
            k,
            vec![
                (RevisionKind::Insert, "A"),
                (RevisionKind::Delete, "B"),
                (RevisionKind::Format, "A")
            ]
        );
        assert_eq!(l[1].mark.text, "gone");
        assert_eq!(l[0].mark.text, "XY");
    }
}

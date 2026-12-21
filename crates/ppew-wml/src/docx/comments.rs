//! `comments.xml`（と返信・解決の `commentsExtended.xml`）を読む（WR-M4-3a）。
//! 資料に無い所は「不明」: 返信は `commentsExtended` が無い文書では親子が分からないので親なしで読む。

use super::LoadError;
use super::document::{Collect, XmlLimits, parse_blocks};
use super::xml::parse_tree;
use crate::edit::Pos;
use crate::model::{Block, Comment, Source};

pub(super) fn parse_comments(
    xml: &[u8],
    ext: Option<&[u8]>,
    part: &str,
    marks: &[(i32, bool, usize, usize)],
    lim: &XmlLimits,
) -> Result<Vec<Comment>, LoadError> {
    let Some(root) = parse_tree(xml, lim)? else {
        return Ok(vec![]);
    };
    // paraId -> (親の paraId, 解決済み)
    let mut meta: Vec<(String, Option<String>, bool)> = vec![];
    if let Some(e) = ext.map(|e| parse_tree(e, lim)).transpose()?.flatten() {
        for c in e.children.iter().filter(|c| c.name == "commentEx") {
            meta.push((
                c.attr("paraId").unwrap_or_default().into(),
                c.attr("paraIdParent").map(Into::into),
                matches!(c.attr("done"), Some("1" | "true")),
            ));
        }
    }
    let mut out: Vec<Comment> = vec![];
    for (i, n) in root
        .children
        .iter()
        .enumerate()
        .filter(|(_, n)| n.name == "comment")
    {
        let Some(id) = n.attr("id").and_then(|v| v.trim().parse::<i32>().ok()) else {
            continue;
        };
        let blocks = parse_blocks(&n.children, part, &mut Collect::default());
        let para_id = blocks
            .iter()
            .zip(n.children.iter())
            .rev()
            .find(|(b, _)| matches!(b, Block::Paragraph(_)))
            .and_then(|(_, x)| x.attr("paraId"))
            .unwrap_or_default()
            .to_string();
        let start = marks.iter().find(|m| m.0 == id && m.1);
        let end = marks.iter().find(|m| m.0 == id && !m.1);
        out.push(Comment {
            id,
            author: n.attr("author").unwrap_or_default().into(),
            initials: n.attr("initials").unwrap_or_default().into(),
            date: n.attr("date").unwrap_or_default().into(),
            blocks,
            parent: None,
            resolved: meta
                .iter()
                .any(|m| m.0 == para_id && !para_id.is_empty() && m.2),
            range: start.zip(end).map(|(s, e)| {
                (
                    Pos {
                        block: s.2,
                        offset: s.3,
                    },
                    Pos {
                        block: e.2,
                        offset: e.3,
                    },
                )
            }),
            para_id,
            source: Source {
                part: part.into(),
                index: i,
            },
        });
    }
    // 返信: 親の paraId から親のコメントを引く
    let parents: Vec<Option<i32>> = out
        .iter()
        .map(|c| {
            let p = meta
                .iter()
                .find(|m| m.0 == c.para_id && !c.para_id.is_empty())?
                .1
                .as_deref()?;
            out.iter().find(|o| o.para_id == p).map(|o| o.id)
        })
        .collect();
    for (c, p) in out.iter_mut().zip(parents) {
        c.parent = p;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_resolved_and_range() {
        let c = b"<w:comments xmlns:w=\"w\" xmlns:w14=\"x\"><w:comment w:id=\"0\" w:author=\"A\" w:date=\"d\"><w:p w14:paraId=\"AA\"><w:r><w:t>q</w:t></w:r></w:p></w:comment><w:comment w:id=\"1\" w:author=\"B\"><w:p w14:paraId=\"BB\"><w:r><w:t>a</w:t></w:r></w:p></w:comment></w:comments>";
        let e = b"<w15:commentsEx xmlns:w15=\"y\"><w15:commentEx w15:paraId=\"AA\" w15:done=\"1\"/><w15:commentEx w15:paraId=\"BB\" w15:paraIdParent=\"AA\" w15:done=\"1\"/></w15:commentsEx>";
        let marks = [(0, true, 2, 1), (0, false, 2, 4)];
        let v = parse_comments(
            c,
            Some(e),
            "/word/comments.xml",
            &marks,
            &XmlLimits::default(),
        )
        .unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].parent, v[1].parent), (None, Some(0)));
        assert!(v[0].resolved && v[1].resolved);
        assert_eq!(v[1].text(), "a");
        assert_eq!(
            v[0].range,
            Some((
                Pos {
                    block: 2,
                    offset: 1
                },
                Pos {
                    block: 2,
                    offset: 4
                }
            ))
        );
        assert_eq!(v[1].range, None);
    }
}

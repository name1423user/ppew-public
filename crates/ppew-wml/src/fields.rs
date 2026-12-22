//! フィールドの計算（WR-M2-8a）。ページ番号・総ページ数・日付だけ計算し、
//! それ以外は保存されている値（`cached`）をそのまま返す。
use crate::edit::{EditError, Editor, Pos, Step, char_len, split_runs};
use crate::model::*;
use crate::revisions::marks_after_insert;

/// `offset` の位置にフィールドのランを入れる。表示値は描く側が計算するまでの仮の「1」。
fn put_field(p: &mut Paragraph, offset: usize, field: PageField) {
    let i = split_runs(&mut p.runs, offset);
    // 書式は直前の文字に合わせる
    let like = i.checked_sub(1).and_then(|j| p.runs.get(j));
    let like = like.or_else(|| p.runs.get(i)).cloned().unwrap_or_default();
    let run = Run {
        text: "1".into(),
        new_field: Some(field),
        note_ref: None,
        new_image: None,
        md_link: None,
        source: Default::default(),
        ..like
    };
    p.runs.insert(i, run);
    marks_after_insert(p, offset, 1);
}

impl Editor {
    /// 本文の段落の `pos` にページ番号・総ページ数を入れる（1歩で戻る。変更履歴の記録中は挿入の印を付ける）。
    pub fn insert_field(&mut self, pos: Pos, field: PageField) -> Result<(), EditError> {
        let mut p = self.checked(pos)?.clone();
        put_field(&mut p, pos.offset, field);
        if let Some(mut rec) = self.recorder() {
            let m = rec.mark(RevisionKind::Insert, pos.offset, pos.offset + 1, "1".into());
            p.revisions.push(m);
        }
        self.run(Step::Body(pos.block, 1, vec![Block::Paragraph(p)]))
    }

    /// 節のヘッダー（フッター）の最初の段落の `offset` 文字目に入れる。部品や段落が無ければ作る。
    pub fn insert_header_footer_field(
        &mut self,
        section: usize,
        kind: HeaderFooterKind,
        scope: HeaderFooterScope,
        offset: usize,
        field: PageField,
    ) -> Result<(), EditError> {
        let mut secs = self.document().sections.clone();
        let mut hfs = self.document().headers_footers.clone();
        let part =
            crate::sections_edit::header_footer_part(&mut secs, &hfs, section, &kind, &scope)?;
        let i = hfs.iter().position(|h| h.source.part == part);
        let i = i.unwrap_or_else(|| {
            hfs.push(HeaderFooter {
                kind,
                scope,
                blocks: vec![],
                source: Source { part, index: 0 },
            });
            hfs.len() - 1
        });
        let blocks = &mut hfs[i].blocks;
        if !blocks.iter().any(|b| matches!(b, Block::Paragraph(_))) {
            blocks.push(Block::Paragraph(Paragraph::default()));
        }
        let Some(p) = blocks.iter_mut().find_map(|b| match b {
            Block::Paragraph(p) => Some(p),
            _ => None,
        }) else {
            return Err(EditError::NotParagraph);
        };
        if offset > char_len(&p.runs) {
            return Err(EditError::OutOfRange);
        }
        put_field(p, offset, field);
        self.run(Step::Layout(secs, hfs))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct FieldCtx {
    pub page: u32,
    pub num_pages: u32,
    /// 今日（年, 月, 日）。時計は呼び出し側が渡す（テストで固定できる）。
    pub today: (i32, u32, u32),
}

pub fn eval(f: &Field, cx: &FieldCtx) -> String {
    let mut it = f.instr.split_whitespace();
    match it.next().map(str::to_ascii_uppercase).as_deref() {
        Some("PAGE") => cx.page.to_string(),
        Some("NUMPAGES") => cx.num_pages.to_string(),
        Some("DATE") => {
            let pat = f
                .instr
                .split_once("\\@")
                .map(|(_, p)| p.trim().trim_start_matches('"'))
                .and_then(|p| p.split('"').next())
                .filter(|p| !p.is_empty())
                .unwrap_or("yyyy/MM/dd");
            date(pat, cx.today)
        }
        _ => f.cached.clone(),
    }
}

/// `yyyy` `yy` `MM` `M` `dd` `d` だけ置き換える。ほかの文字はそのまま。
fn date(pat: &str, (y, m, d): (i32, u32, u32)) -> String {
    let (mut out, mut rest) = (String::new(), pat);
    while !rest.is_empty() {
        let tok = [
            ("yyyy", format!("{y:04}")),
            ("yy", format!("{:02}", y.rem_euclid(100))),
            ("MM", format!("{m:02}")),
            ("M", m.to_string()),
            ("dd", format!("{d:02}")),
            ("d", d.to_string()),
        ]
        .into_iter()
        .find(|(k, _)| rest.starts_with(k));
        match tok {
            Some((k, v)) => {
                out.push_str(&v);
                rest = &rest[k.len()..];
            }
            None => {
                let c = rest.chars().next().unwrap_or_default();
                out.push(c);
                rest = &rest[c.len_utf8().max(1)..];
            }
        }
    }
    out
}

//! ページ設定・段組み・節の区切り・ヘッダーフッターの編集（WR-M3-7a）。1操作が1歩で元に戻る。
//!
//! shortcut: 節の追加・削除（セクション区切りの挿入）は、節と本文の位置を結ぶ欄が文書モデルに無く
//! 保存も未対応なので持たない（区切りの種類の変更だけ）。奇偶別の設定
//! （`Document::even_odd_headers`）の切り替えもまだ。ページ番号の挿入は `fields.rs`。

use crate::edit::{EditError, Editor};
use crate::model::*;

const MAX_TWIP: u32 = 31680; // 22 inch
const MAX_COLUMNS: u32 = 45;

/// 節のヘッダー（フッター）の部品名。無ければ参照（関係の id と部品名）を節に足す。
pub(crate) fn header_footer_part(
    secs: &mut [Section],
    hfs: &[HeaderFooter],
    section: usize,
    kind: &HeaderFooterKind,
    scope: &HeaderFooterScope,
) -> Result<String, EditError> {
    let taken: Vec<String> = hfs
        .iter()
        .map(|h| h.source.part.clone())
        .chain(
            secs.iter()
                .flat_map(|s| &s.header_footer_refs)
                .filter_map(|r| r.part.clone()),
        )
        .collect();
    let sec = secs.get_mut(section).ok_or(EditError::OutOfRange)?;
    let existing = sec
        .header_footer_refs
        .iter()
        .find(|r| r.kind == *kind && r.scope == *scope)
        .and_then(|r| r.part.clone());
    let part = match existing {
        Some(p) => p,
        None => {
            let tag = match kind {
                HeaderFooterKind::Header => "header",
                HeaderFooterKind::Footer => "footer",
            };
            let n = (1..)
                .find(|n| !taken.contains(&format!("/word/{tag}ppew{n}.xml")))
                .unwrap_or(1);
            let part = format!("/word/{tag}ppew{n}.xml");
            sec.header_footer_refs.push(HeaderFooterRef {
                kind: kind.clone(),
                scope: scope.clone(),
                rel_id: format!("rIdPpew{tag}{n}"),
                part: Some(part.clone()),
            });
            part
        }
    };
    Ok(part)
}

impl Editor {
    fn edit_section(
        &mut self,
        section: usize,
        f: impl FnOnce(&mut Section) -> Result<(), EditError>,
    ) -> Result<(), EditError> {
        let mut v = self.document().sections.clone();
        f(v.get_mut(section).ok_or(EditError::OutOfRange)?)?;
        self.edit_sections(v)
    }

    /// 用紙の大きさ・向き・余白（上・右・下・左、twip）。向きが横なら幅 > 高さの値を渡す。
    pub fn set_page_setup(
        &mut self,
        section: usize,
        size: (u32, u32),
        margins: [u32; 4],
        landscape: bool,
    ) -> Result<(), EditError> {
        let (w, h) = size;
        let ok = (1..=MAX_TWIP).contains(&w)
            && (1..=MAX_TWIP).contains(&h)
            && margins.iter().all(|&m| m <= MAX_TWIP)
            && margins[1] + margins[3] < w
            && margins[0] + margins[2] < h
            && landscape == (w > h);
        if !ok {
            return Err(EditError::OutOfRange);
        }
        self.edit_section(section, |s| {
            s.page_size = Some(size);
            s.margins = Some(margins);
            s.landscape = landscape;
            Ok(())
        })
    }

    /// 段の数（1〜45）と間隔（twip）。
    pub fn set_columns(&mut self, section: usize, count: u32, space: u32) -> Result<(), EditError> {
        if !(1..=MAX_COLUMNS).contains(&count) || space > MAX_TWIP {
            return Err(EditError::OutOfRange);
        }
        self.edit_section(section, |s| {
            s.columns = count;
            s.column_space = space;
            Ok(())
        })
    }

    pub fn set_section_break(
        &mut self,
        section: usize,
        kind: SectionBreak,
    ) -> Result<(), EditError> {
        self.edit_section(section, |s| {
            s.break_kind = kind;
            Ok(())
        })
    }

    /// 先頭ページだけ別のヘッダーフッター（`titlePg`）。
    pub fn set_title_page(&mut self, section: usize, on: bool) -> Result<(), EditError> {
        self.edit_section(section, |s| {
            s.title_pg = on;
            Ok(())
        })
    }

    /// 見開きで左右の余白を入れ替える（`mirrorMargins`。文書全体の設定）。
    pub fn set_mirror_margins(&mut self, on: bool) -> Result<(), EditError> {
        self.run(crate::edit::Step::Mirror(on))
    }

    /// 節のヘッダー（フッター）を1段落の文字にする。無ければ新しい部品を作る（関係の id も足す）。
    pub fn set_header_footer_text(
        &mut self,
        section: usize,
        kind: HeaderFooterKind,
        scope: HeaderFooterScope,
        text: &str,
    ) -> Result<(), EditError> {
        let mut secs = self.document().sections.clone();
        let mut hfs = self.document().headers_footers.clone();
        let part = header_footer_part(&mut secs, &hfs, section, &kind, &scope)?;
        let blocks = vec![Block::Paragraph(Paragraph {
            runs: if text.is_empty() {
                vec![].into()
            } else {
                vec![Run {
                    text: text.to_string(),
                    ..Default::default()
                }]
                .into()
            },
            ..Default::default()
        })];
        match hfs.iter_mut().find(|h| h.source.part == part) {
            Some(h) => h.blocks = blocks,
            None => hfs.push(HeaderFooter {
                kind,
                scope,
                blocks,
                wrapped: vec![],
                source: Source { part, index: 0 },
            }),
        }
        self.run(crate::edit::Step::Layout(secs, hfs))
    }
}

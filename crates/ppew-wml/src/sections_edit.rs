//! ページ設定・段組み・節の区切り・ヘッダーフッターの編集（WR-M3-7a）。1操作が1歩で元に戻る。
//!
//! shortcut: 節の追加・削除（セクション区切りの挿入）は、節と本文の位置を結ぶ欄が文書モデルに無く
//! 保存も未対応なので持たない（区切りの種類の変更だけ）。奇偶別の設定
//! （`Document::even_odd_headers`）の切り替えもまだ。ページ番号の挿入は `fields.rs`。

use crate::edit::{EditError, Editor};
use crate::model::*;

const MAX_TWIP: u32 = 31680; // 22 inch
const MAX_COLUMNS: u32 = 45;

/// 節に出るヘッダー（フッター）の部品名。自分の参照が無ければ前の節のものを引き継ぐ（Word と同じ）。
pub fn shown_part<'a>(
    secs: &'a [Section],
    section: usize,
    kind: &HeaderFooterKind,
    scope: &HeaderFooterScope,
) -> Option<&'a str> {
    secs.get(..=section)?.iter().rev().find_map(|s| {
        s.header_footer_refs
            .iter()
            .find(|r| r.kind == *kind && r.scope == *scope)?
            .part
            .as_deref()
    })
}

/// 節のヘッダー（フッター）の部品名。前の節から引き継いでいればその部品（直すと両方に出る。Word の
/// 「前と同じ」と同じ）。どこにも無ければ参照（関係の id と部品名）を節に足す。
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
    let existing = shown_part(secs, section, kind, scope).map(String::from);
    let sec = secs.get_mut(section).ok_or(EditError::OutOfRange)?;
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
}

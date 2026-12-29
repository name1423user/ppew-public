//! ページを描く側の決まり（GPUI なし、WR-M1-8b）。ページ割りと描画命令は ppew-wml が作り、ここは「何枚目をいつ作るか」と寸法だけ。

use ppew_core::display_list::DisplayList;
use ppew_wml::cell_edit::CellAt;
use ppew_wml::model::Document;
use ppew_wml::page_display::{
    BodyLayout, CellRect, layout_body_again, page_cells, page_display, paginate_body,
};
use ppew_wml::pagination::{CaretMap, Fonts, LaidPage, Placement};
use ppew_wml::revisions::RevisionView;

/// 1 pt を画面の何ピクセルにするか（96dpi）。shortcut: 拡大縮小は未対応、必要になったら倍率を持たせる。
pub const PX_PER_PT: f32 = 96.0 / 72.0;
/// ページの上下の隙間（px）。
pub const PAGE_GAP: f32 = 16.0;

pub struct PageView {
    body: BodyLayout,
    laid: Vec<LaidPage>,
    view: RevisionView,
    /// 変わっていない段落の配置を、次の組み直しで使い回す。
    fonts: Fonts,
}

impl PageView {
    /// ページの点にある本文の画像（段落の番号・ランの番号）。
    pub fn picture_at(&self, page: usize, x: f32, y: f32) -> Option<(usize, usize)> {
        self.body.picture_at(self.laid.get(page)?, x, y)
    }

    /// `view` は変更履歴の表示の種類（本文の取り消し線・下線・非表示に効く）。
    pub fn new(doc: &Document, view: RevisionView) -> Self {
        Self::with_fonts(Fonts::default(), doc, view)
    }

    /// 編集した後の `doc` で作り直す。結果は `new` と同じ。
    pub fn rebuild(&mut self, doc: &Document, view: RevisionView) {
        *self = Self::with_fonts(std::mem::take(&mut self.fonts), doc, view);
    }

    fn with_fonts(mut fonts: Fonts, doc: &Document, view: RevisionView) -> Self {
        let vertical = doc.sections.first().is_some_and(|s| s.vertical);
        let body = layout_body_again(&mut fonts, doc, vertical, view);
        let laid = paginate_body(&body);
        Self {
            body,
            laid,
            view,
            fonts,
        }
    }

    /// キャレット・クリック位置の計算。`doc` はこの `PageView` を作った文書。
    pub fn caret_map<'a>(&'a self, doc: &'a Document) -> CaretMap<'a> {
        CaretMap::new(doc, &self.body, &self.laid, self.view)
    }

    /// セルの中のキャレット・クリック位置の計算（結合で隠れたセルと縦書きは `None`）。
    pub fn cell_map<'a>(&'a self, doc: &'a Document, at: CellAt) -> Option<CaretMap<'a>> {
        CaretMap::for_cell(doc, &self.body, &self.laid, self.view, at)
    }

    /// `i` ページ目の表のセルの位置。
    pub fn cells(&self, i: usize) -> Vec<CellRect> {
        self.laid
            .get(i)
            .map_or_else(Vec::new, |p| page_cells(&self.body, p))
    }

    /// 変更履歴の表示の種類。
    pub fn revision_view(&self) -> RevisionView {
        self.view
    }

    pub fn page_count(&self) -> usize {
        self.laid.len()
    }

    /// `i` ページ目（0 始まり）の描画命令。呼んだときに作る（1ページ目を先に、残りは後から）。
    pub fn page(&self, i: usize) -> Option<DisplayList> {
        self.laid.get(i).map(|p| page_display(&self.body, p))
    }

    /// `i` ページ目の画面上の大きさ（px）。節ごとに用紙が違ってよい。
    pub fn page_size_px(&self, i: usize) -> (f32, f32) {
        let g = self
            .laid
            .get(i)
            .map_or(&self.body.geo, |p| self.body.page_geo(p));
        (g.width * PX_PER_PT, g.height * PX_PER_PT)
    }

    /// いちばん広いページの幅（px）。画面に合わせる倍率に使う。
    pub fn max_width_px(&self) -> f32 {
        (0..self.laid.len())
            .map(|i| self.page_size_px(i).0)
            .fold(0.0, f32::max)
    }

    /// 配置済みのブロック番号（`Document::body` から `Other` を除いた通し番号）がある最初のページ。
    pub fn page_of_block(&self, block: usize) -> Option<usize> {
        let block = self.body.block_index(block)?;
        self.laid.iter().position(|p| {
            p.columns.iter().any(|c| {
                c.placements.iter().any(|pl| match pl {
                    Placement::Para { block: b, .. } | Placement::Rows { block: b, .. } => {
                        *b == block
                    }
                })
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertical_document_is_laid_out_vertically() {
        let mut d = Document::new_blank();
        d.sections[0].vertical = true;
        assert!(PageView::new(&d, RevisionView::AllMarkup).body.vertical);
    }

    #[test]
    fn first_page_is_a4_in_px() {
        let v = PageView::new(&Document::new_blank(), RevisionView::AllMarkup);
        assert!(v.page_count() >= 1);
        let d = v.page(0).expect("1ページ目");
        assert!((d.size.width - 595.3).abs() < 1.0);
        let (w, h) = v.page_size_px(0);
        assert!((w - d.size.width * PX_PER_PT).abs() < 0.01 && h > w);
        assert!(v.page(v.page_count()).is_none());
        assert_eq!(v.page_of_block(usize::MAX), None);
    }
}

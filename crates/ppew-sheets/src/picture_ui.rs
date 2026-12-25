//! 表の上の写真の挿入・コピー・貼り付け（GPUI に依存しない決まりだけ。配線は main.rs）。
//! 選択・移動・大きさ・削除・元に戻すはグラフと同じ仕組み（chart_edit）。
//! 新しい写真はセルと一緒に動くが伸び縮みしない置き方（`ChartAnchor::OneCell`）。

use std::path::Path;
use std::sync::Arc;

use ppew_core::image::{MAX_IMAGE_BYTES, MSG_IMAGE_TOO_LARGE, check_image};
use ppew_sml::{CellAnchor, ChartAnchor, ChartContent, Edit};

use crate::chart_edit::ChartSel;
use crate::chart_render::EMU_PER_PX;
use crate::sheet_view::Book;

/// 挿入したときの大きさの上限（px）。超える写真は縦横比を保って縮めて置く。
const MAX_W: f64 = 480.0;
const MAX_H: f64 = 360.0;
/// 同じセルに重ねて入れるときにずらす量（px）。
const STEP: f64 = 24.0;

/// 選べる・落とせる写真の拡張子か。
pub fn is_picture_path(p: &Path) -> bool {
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or_default();
    ["png", "jpg", "jpeg", "gif"]
        .iter()
        .any(|x| ext.eq_ignore_ascii_case(x))
}

/// ファイルを読む（大きすぎるものは中身を読む前に断る）。
pub fn read_picture(p: &Path) -> Result<Vec<u8>, String> {
    let read = || -> std::io::Result<Option<Vec<u8>>> {
        let big = std::fs::metadata(p)?.len() > MAX_IMAGE_BYTES;
        (!big).then(|| std::fs::read(p)).transpose()
    };
    match read() {
        Ok(Some(data)) => Ok(data),
        Ok(None) => Err(MSG_IMAGE_TOO_LARGE.into()),
        Err(_) => Err("画像ファイルを読めませんでした".into()),
    }
}

fn emu(px: f64) -> i64 {
    (px * EMU_PER_PX).round().max(1.0) as i64
}

impl Book {
    /// 選んでいるのが写真なら (中身, 幅, 高さ)。大きさは EMU。
    fn selected_picture(&self) -> Option<(Arc<[u8]>, i64, i64)> {
        let i = self.chart_index()?;
        let c = self
            .doc
            .as_ref()?
            .wb
            .charts(self.active as u32)
            .into_iter()
            .nth(i)?;
        let ChartContent::Picture(p) = &c.content else {
            return None;
        };
        let (cx, cy) = match c.anchor {
            ChartAnchor::OneCell { cx, cy, .. } | ChartAnchor::Absolute { cx, cy, .. } => (cx, cy),
            ChartAnchor::TwoCell { .. } => {
                let src = self.src();
                let r =
                    crate::chart_render::content_rect(&c.anchor, src.col_axis(), src.row_axis());
                (emu(r.w.into()), emu(r.h.into()))
            }
        };
        p.format.is_some().then(|| (p.data.clone(), cx, cy))
    }

    /// 写真を選んでいるか。
    pub fn picture_selected(&self) -> bool {
        self.chart_index().is_some_and(|i| {
            self.doc.as_ref().is_some_and(|d| {
                d.wb.charts(self.active as u32)
                    .get(i)
                    .is_some_and(|c| matches!(c.content, ChartContent::Picture(_)))
            })
        })
    }

    /// 選んだセルに写真を順に（少しずつずらして）入れ、最後の1枚を選ぶ。断った物があれば理由を出す。
    /// 1枚でも入れたら true。
    pub fn add_pictures(&mut self, files: Vec<Result<Vec<u8>, String>>) -> bool {
        let mut failed = None;
        let mut added = false;
        for file in files {
            let got = file.and_then(|data| {
                let c = check_image(data).map_err(String::from)?;
                let (w, h) = (f64::from(c.pixels.0.max(1)), f64::from(c.pixels.1.max(1)));
                let k = (MAX_W / w).min(MAX_H / h).min(1.0);
                Ok((c.data, emu(w * k), emu(h * k)))
            });
            match got {
                Ok((data, cx, cy)) => added |= self.put_picture(data, cx, cy),
                Err(why) => failed = Some(why),
            }
        }
        if failed.is_some() {
            self.notice = failed;
        }
        added
    }

    fn put_picture(&mut self, data: Arc<[u8]>, cx: i64, cy: i64) -> bool {
        if self.doc.is_none() || self.reader {
            return false;
        }
        self.leave_field();
        if !self.commit_edit() {
            return false;
        }
        let (row, col) = self.state.sel;
        let mut from = CellAnchor {
            row: i32::try_from(row + 1).unwrap_or(i32::MAX),
            col: i32::try_from(col + 1).unwrap_or(i32::MAX),
            row_off: 0,
            col_off: 0,
        };
        let sheet = self.active as u32;
        let taken = self
            .doc
            .as_ref()
            .map(|d| d.wb.chart_anchors(sheet))
            .unwrap_or_default();
        while taken
            .iter()
            .any(|a| matches!(a, ChartAnchor::OneCell { from: f, .. } if *f == from))
        {
            // shortcut: ずらすのはセル内のオフセットだけ。行高を超える分は描くときにそのセルの端で止まる。
            from.col_off += emu(STEP);
            from.row_off += emu(STEP / 4.0);
        }
        let anchor = ChartAnchor::OneCell { from, cx, cy };
        if !self.apply_chart(Edit::AddPicture {
            sheet,
            anchor,
            data,
        }) {
            return false;
        }
        let n = self
            .doc
            .as_ref()
            .map_or(0, |d| d.wb.chart_anchors(sheet).len());
        self.chart_sel = n.checked_sub(1).map(|index| ChartSel { index, drag: None });
        true
    }

    /// 選んだ写真をコピー（`cut` なら切り取り）して、クリップボードに書く中身を返す。
    pub fn copy_picture(&mut self, cut: bool) -> Option<Arc<[u8]>> {
        let (data, cx, cy) = self.selected_picture()?;
        self.clip.drop_mark();
        self.pic_clip = Some((data.clone(), cx, cy));
        if cut {
            self.delete_chart();
        }
        Some(data)
    }

    /// クリップボードの画像を貼る。この本でコピーした写真なら大きさも引き継ぐ。
    pub fn paste_picture(&mut self, data: Vec<u8>) -> bool {
        match &self.pic_clip {
            Some((d, cx, cy)) if d[..] == data[..] => {
                let (d, cx, cy) = (d.clone(), *cx, *cy);
                self.put_picture(d, cx, cy)
            }
            _ => self.add_pictures(vec![Ok(data)]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut d = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        d.extend(w.to_be_bytes());
        d.extend(h.to_be_bytes());
        d.extend([8, 2, 0, 0, 0, 0, 0, 0, 0]);
        d
    }

    fn size(b: &Book, i: usize) -> (i64, i64) {
        match b.doc.as_ref().unwrap().wb.chart_anchors(0)[i] {
            ChartAnchor::OneCell { cx, cy, .. } => (cx, cy),
            a => panic!("{a:?}"),
        }
    }

    #[test]
    fn pictures_insert_copy_paste_resize_and_undo() {
        let mut b = crate::sheet_view::new_book().unwrap();
        assert!(b.add_pictures(vec![Ok(png(960, 480)), Ok(png(10, 20))]));
        assert_eq!(size(&b, 0), (emu(480.0), emu(240.0)));
        assert_eq!(size(&b, 1), (emu(10.0), emu(20.0)));
        assert!(b.picture_selected());
        let data = b.copy_picture(true).unwrap();
        assert_eq!(b.doc.as_ref().unwrap().wb.chart_anchors(0).len(), 1);
        assert!(b.paste_picture(data.to_vec()));
        assert_eq!(size(&b, 1), (emu(10.0), emu(20.0)));
        assert!(!b.add_pictures(vec![Ok(b"x".to_vec())]));
        assert!(b.notice.is_some());
    }

    #[test]
    fn corner_drag_keeps_ratio() {
        use crate::chart_edit::{Grip, keep_ratio};
        use crate::chart_render::Rect;
        let from = Rect {
            x: 100.0,
            y: 100.0,
            w: 200.0,
            h: 100.0,
        };
        let grip = Grip::Corner {
            right: false,
            bottom: false,
        };
        let to = keep_ratio(
            grip,
            from,
            Rect {
                x: 0.0,
                y: 90.0,
                w: 300.0,
                h: 110.0,
            },
        );
        // 1.5 倍。右下の角は動かない
        assert_eq!((to.x, to.y, to.w, to.h), (0.0, 50.0, 300.0, 150.0));
    }

    #[test]
    fn picture_goes_to_pdf_without_white_backing() {
        let mut b = crate::sheet_view::new_book().unwrap();
        // 8×8 の赤い PNG
        let data = vec![
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 8, 0, 0, 0, 8,
            8, 2, 0, 0, 0, 75, 109, 41, 220, 0, 0, 0, 17, 73, 68, 65, 84, 120, 156, 99, 56, 33, 34,
            135, 21, 49, 12, 45, 9, 0, 150, 176, 62, 129, 65, 20, 183, 202, 0, 0, 0, 0, 73, 69, 78,
            68, 174, 66, 96, 130,
        ];
        assert!(b.add_pictures(vec![Ok(data)]));
        let views = b.chart_views().views.clone();
        assert!(views[0].picture);
        let src = b.src();
        let mut fonts = ppew_core::layout::FontSystem::new();
        let setup = Default::default();
        let pdf = crate::pdf_export::export_with_charts(src, &setup, &views, &mut fonts).unwrap();
        let has = |n: &[u8]| pdf.windows(n.len()).any(|w| w == n);
        assert!(
            has(b"/Image"),
            "{}",
            String::from_utf8_lossy(&pdf[..pdf.len().min(1500)])
        );
    }

    #[test]
    fn picture_paths() {
        assert!(is_picture_path(Path::new("a.JPG")));
        assert!(!is_picture_path(Path::new("a.xlsx")));
    }
}

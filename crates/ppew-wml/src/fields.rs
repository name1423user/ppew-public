//! フィールドの計算（WR-M2-8a）。ページ番号・総ページ数・日付だけ計算し、
//! それ以外は保存されている値（`cached`）をそのまま返す。
use std::ops::Range;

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
        field: None,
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
    /// 先頭ページ用に入れると、その節は「先頭ページだけ別」になる。偶数ページ用は、文書が奇偶別の
    /// 設定でなければ断る（入れても出ないため。設定の切り替えは未対応）。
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
        match scope {
            HeaderFooterScope::Default => {}
            HeaderFooterScope::First => {
                if let Some(s) = secs.get_mut(section) {
                    s.title_pg = true;
                }
            }
            HeaderFooterScope::Even if self.document().even_odd_headers => {}
            HeaderFooterScope::Even => return Err(EditError::NoEvenOdd),
        }
        let i = hfs.iter().position(|h| h.source.part == part);
        let i = i.unwrap_or_else(|| {
            hfs.push(HeaderFooter {
                kind,
                scope,
                blocks: vec![],
                wrapped: vec![],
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

/// 差し替えた（元の文字の範囲, 新しい値）。
pub(crate) type Subs = Vec<(Range<usize>, String)>;

/// 画面と PDF に出す値に差し替えたランと、差し替えの一覧。
/// `value` は（命令, 保存されている値）から新しい値を返す。差し替えが無ければ `None`。
pub(crate) fn substitute(
    runs: &[Run],
    value: impl Fn(&Field) -> Option<String>,
) -> Option<(Vec<Run>, Subs)> {
    let (mut out, mut subs) = (runs.to_vec(), vec![]);
    let (mut i, mut at) = (0, 0);
    while let Some(r) = runs.get(i) {
        let id = r.field.as_ref().map(|f| f.id);
        let end = match id {
            Some(id) => runs
                .iter()
                .skip(i)
                .position(|r| r.field.as_ref().map(|f| f.id) != Some(id))
                .map_or(runs.len(), |n| i + n),
            None => i + 1,
        };
        let group = runs.get(i..end).unwrap_or_default();
        let text: String = group.iter().map(|r| r.text.as_str()).collect();
        let len = text.chars().count();
        let field = match (&r.field, r.new_field) {
            (Some(f), _) if f.cached == text => Some(Field {
                instr: f.instr.clone(),
                cached: text,
            }),
            (None, Some(f)) => Some(Field {
                instr: f.instr().into(),
                cached: text,
            }),
            _ => None,
        };
        if let Some(v) = field.as_ref().and_then(&value).filter(|_| len > 0) {
            for (k, r) in out.iter_mut().enumerate().take(end).skip(i) {
                r.text = if k == i { v.clone() } else { String::new() };
            }
            subs.push((at..at + len, v));
        }
        at += len;
        i = end;
    }
    (!subs.is_empty()).then_some((out, subs))
}

/// このページで `f` が出す値。`page` が無ければ日付だけ。`page` は（番号, 総ページ数, 番号の形式）。
pub(crate) fn value_at(f: &Field, page: Option<(u32, u32, Option<&str>)>) -> Option<String> {
    let name = f.instr.split_whitespace().next()?.to_ascii_uppercase();
    let (number, num_pages, fmt) = match name.as_str() {
        "DATE" => (0, 0, None),
        "PAGE" | "NUMPAGES" => page?,
        _ => return None,
    };
    if let (true, Some(fmt)) = (name == "PAGE", fmt) {
        return Some(crate::numbering::format(fmt, number));
    }
    use chrono::Datelike;
    let now = chrono::Local::now();
    let today = (now.year(), now.month(), now.day());
    let cx = FieldCtx {
        page: number,
        num_pages,
        today,
    };
    Some(eval(f, &cx))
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

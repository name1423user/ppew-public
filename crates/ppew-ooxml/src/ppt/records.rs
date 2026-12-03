//! PowerPoint 97-2003 の「PowerPoint Document」ストリームのレコード（[MS-PPT] 2.3、[MS-ODRAW] 2.1）。
//!
//! 人からもらったファイルとして扱う: 長さが親をはみ出すレコードではそこで読むのをやめ、
//! 読んだレコードの総数に上限を設ける（同じ場所を何度も指すファイルで処理が膨らまないように）。

use std::cell::Cell;

/// 1回の読み込みで見るレコードの数の上限。
pub(super) const MAX_RECORDS: usize = 4_000_000;
/// コンテナの入れ子の深さの上限（スタックあふれの対策）。
pub(super) const MAX_DEPTH: usize = 64;

/// 読んだレコードの数（上限を超えたら `exhausted`）。
pub(super) struct Budget {
    left: Cell<usize>,
    exhausted: Cell<bool>,
}

impl Budget {
    pub(super) fn new(records: usize) -> Self {
        Self {
            left: Cell::new(records),
            exhausted: Cell::new(false),
        }
    }

    pub(super) fn exhausted(&self) -> bool {
        self.exhausted.get()
    }

    fn take(&self) -> bool {
        match self.left.get().checked_sub(1) {
            Some(n) => {
                self.left.set(n);
                true
            }
            None => {
                self.exhausted.set(true);
                false
            }
        }
    }
}

/// レコード1つ（ヘッダ8バイトの後の中身）。
#[derive(Clone, Copy)]
pub(super) struct Rec<'a> {
    pub inst: u16,
    pub ty: u16,
    pub data: &'a [u8],
}

impl<'a> Rec<'a> {
    /// `off` から始まるレコード。中身が `data` をはみ出すときは `None`。
    pub(super) fn at(data: &'a [u8], off: usize) -> Option<Self> {
        let head = data.get(off..off.checked_add(8)?)?;
        let ver_inst = u16::from_le_bytes([head[0], head[1]]);
        let ty = u16::from_le_bytes([head[2], head[3]]);
        let len = usize::try_from(u32::from_le_bytes([head[4], head[5], head[6], head[7]])).ok()?;
        let start = off + 8;
        let body = data.get(start..start.checked_add(len)?)?;
        Some(Self {
            inst: ver_inst >> 4,
            ty,
            data: body,
        })
    }

    /// 子レコード（コンテナでなくても中身をレコードの列として読む）。
    pub(super) fn children<'b>(&self, budget: &'b Budget) -> Records<'a, 'b> {
        Records {
            data: self.data,
            pos: 0,
            budget,
        }
    }

    /// 最初の `ty` の子。
    pub(super) fn child(&self, ty: u16, budget: &Budget) -> Option<Rec<'a>> {
        self.children(budget).find(|r| r.ty == ty)
    }

    pub(super) fn u16(&self, off: usize) -> Option<u16> {
        u16_at(self.data, off)
    }

    pub(super) fn u32(&self, off: usize) -> Option<u32> {
        u32_at(self.data, off)
    }

    pub(super) fn i32(&self, off: usize) -> Option<i32> {
        self.u32(off).map(|v| v as i32)
    }
}

/// レコードの列。壊れたレコードに当たったらそこで終わる。
pub(super) struct Records<'a, 'b> {
    data: &'a [u8],
    pos: usize,
    budget: &'b Budget,
}

impl<'a> Iterator for Records<'a, '_> {
    type Item = Rec<'a>;

    fn next(&mut self) -> Option<Rec<'a>> {
        if self.pos >= self.data.len() || !self.budget.take() {
            return None;
        }
        let Some(rec) = Rec::at(self.data, self.pos) else {
            self.pos = self.data.len();
            return None;
        };
        self.pos += 8 + rec.data.len();
        Some(rec)
    }
}

pub(super) fn u16_at(d: &[u8], off: usize) -> Option<u16> {
    let b = d.get(off..off.checked_add(2)?)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

pub(super) fn u32_at(d: &[u8], off: usize) -> Option<u32> {
    let b = d.get(off..off.checked_add(4)?)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(ver_inst: u16, ty: u16, body: &[u8]) -> Vec<u8> {
        let mut v = ver_inst.to_le_bytes().to_vec();
        v.extend(ty.to_le_bytes());
        v.extend((body.len() as u32).to_le_bytes());
        v.extend(body);
        v
    }

    #[test]
    fn stops_at_truncated_record() {
        let mut data = rec(0, 1, &[1, 2]);
        data.extend(rec(0, 2, &[3]));
        // 長さが残りをはみ出すレコード
        data.extend([0, 0, 3, 0, 0xFF, 0xFF, 0xFF, 0x7F, 0]);
        let parent = Rec {
            inst: 0,
            ty: 0,
            data: &data,
        };
        let budget = Budget::new(100);
        let tys: Vec<u16> = parent.children(&budget).map(|r| r.ty).collect();
        assert_eq!(tys, [1, 2]);
        assert!(!budget.exhausted());
    }

    #[test]
    fn budget_limits_records() {
        let data: Vec<u8> = (0..10).flat_map(|_| rec(0, 1, &[])).collect();
        let parent = Rec {
            inst: 0,
            ty: 0,
            data: &data,
        };
        let budget = Budget::new(3);
        assert_eq!(parent.children(&budget).count(), 3);
        assert!(parent.children(&budget).next().is_none());
        assert!(budget.exhausted());
    }

    #[test]
    fn header_fields() {
        let data = rec(0x0123, 0xF00A, &[9, 9]);
        let r = Rec::at(&data, 0).unwrap(); // allow-compliance
        assert_eq!((r.inst, r.ty, r.data), (0x012, 0xF00A, &[9u8, 9][..]));
        assert!(Rec::at(&data, 5).is_none());
        assert!(Rec::at(&data, usize::MAX - 2).is_none());
    }
}

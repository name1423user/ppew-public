//! フォームの記入の決まり（PD-M3-3d、AC-008・009）。ウィンドウなしでテストできる純粋な形。
//! 値は画面の状態に持ち、保存（⌘S）のときだけ `save_form_values` に渡す。JavaScript は実行しないので、
//! 計算・検証は動かず値は入力したまま。
//! 限界（shortcut）: ppew-pdfcore の `FieldInfo` に /MaxLen・複数行の印・ラジオの ON の名前が無いので、
//! MaxLen は `None`（保存側が検証する）、複数行は矩形の高さで見分け、ラジオの選択は ON の名前が出るまで押せない。

use std::collections::BTreeMap;

use ppew_pdfcore::form::{FieldInfo, FormInfo};
use ppew_pdfcore::model::FieldKind;
use ppew_ui::line_input::LineInput;

use crate::reader_mode::Mode;

pub const BANNER_JS: &str = "この PDF の計算や検証は動きません";
pub const BANNER_XFA: &str = "この形式のフォームにはまだ記入できません";
/// 矩形の高さ（pt）がこれを超える文字欄は複数行として扱う。
pub const MULTILINE_MIN_HEIGHT: f32 = 28.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reject {
    ReadOnly,
    /// 閲覧モード。
    Reader,
    /// XFA など記入できない形式。
    Unsupported,
    TooLong,
    /// 選択肢にない値。
    NotInOptions,
    /// その種類の欄では使えない操作。
    WrongKind,
}

impl Reject {
    pub fn text(self) -> &'static str {
        match self {
            Self::ReadOnly => "この欄は読み取り専用です",
            Self::Reader => "閲覧モードでは記入できません",
            Self::Unsupported => BANNER_XFA,
            Self::TooLong => "入力できる文字数を超えています",
            Self::NotInOptions => "選択肢にない値です",
            Self::WrongKind => "この欄ではその操作はできません",
        }
    }
}

/// 上部の帯。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Banner {
    pub text: &'static str,
    pub closable: bool,
}

#[derive(Default)]
pub struct FormState {
    pub info: FormInfo,
    /// 入力した値（欄の完全修飾名 → 値）。元の値と同じになったものは入れない。
    pub values: BTreeMap<String, String>,
    /// 選んでいる欄（`info.fields` の番号）。
    pub active: Option<usize>,
    /// 開いている選択欄の一覧。
    pub open_choice: Option<usize>,
    pub banner_closed: bool,
    /// 文字欄の編集中の文字。
    pub edit: LineInput,
}

pub fn is_multiline(rect: [f32; 4]) -> bool {
    (rect[3] - rect[1]).abs() > MULTILINE_MIN_HEIGHT
}

/// 記入できる欄の番号を読み順（ページ順→上から下→左から右）に並べる。位置の無い欄・ボタン欄は除く。
pub fn tab_order(fields: &[FieldInfo]) -> Vec<usize> {
    let mut v: Vec<(usize, usize, [f32; 4])> = fields
        .iter()
        .enumerate()
        .filter(|(_, f)| f.kind != FieldKind::Button)
        .filter_map(|(i, f)| {
            let w = f.widgets.first()?;
            Some((i, w.page?, w.rect?))
        })
        .collect();
    // PDF は上向きが正なので、上の欄ほど y2 が大きい。
    v.sort_by(|a, b| {
        a.1.cmp(&b.1)
            .then(b.2[3].total_cmp(&a.2[3]))
            .then(a.2[0].total_cmp(&b.2[0]))
    });
    v.into_iter().map(|t| t.0).collect()
}

/// 次（`back` なら前）の欄。選びが無ければ先頭（後ろなら末尾）。端は反対側に回る。
pub fn step(order: &[usize], cur: Option<usize>, back: bool) -> Option<usize> {
    let n = order.len();
    if n == 0 {
        return None;
    }
    let pos = cur.and_then(|c| order.iter().position(|&i| i == c));
    let next = match (pos, back) {
        (None, false) => 0,
        (None, true) => n - 1,
        (Some(p), false) => (p + 1) % n,
        (Some(p), true) => (p + n - 1) % n,
    };
    Some(order[next])
}

/// チェックの切り替え（Off ↔ Yes。保存側が ON の名前を解く）。
pub fn toggled_check(cur: &str) -> &'static str {
    if matches!(cur, "" | "Off") {
        "Yes"
    } else {
        "Off"
    }
}

/// 文字数の上限の検査。`max_len` は文字数。ちょうどは通し、1つ超えたら断る。
pub fn check_text(text: &str, max_len: Option<usize>) -> Result<(), Reject> {
    let cap = max_len.unwrap_or(usize::MAX);
    if text.chars().count() > cap || text.len() > ppew_pdfcore::form::MAX_VALUE_BYTES {
        return Err(Reject::TooLong);
    }
    Ok(())
}

/// 選択欄の値。選択肢の値（export）にあるものだけ通す。空は選びなおし（なし）。
pub fn check_choice(f: &FieldInfo, pick: &str) -> Result<(), Reject> {
    if pick.is_empty() || f.options.iter().any(|o| o.export == pick) {
        Ok(())
    } else {
        Err(Reject::NotInOptions)
    }
}

impl FormState {
    pub fn new(info: FormInfo) -> Self {
        Self {
            info,
            ..Self::default()
        }
    }

    /// 記入用の部品を出してよいか（XFA は出さない）。
    pub fn fillable(&self) -> bool {
        !self.info.xfa && !self.info.xfa_dynamic
    }

    pub fn banner(&self) -> Option<Banner> {
        if !self.fillable() {
            return Some(Banner {
                text: BANNER_XFA,
                closable: false,
            });
        }
        let js = self.info.has_calculation || self.info.has_validation;
        (js && !self.banner_closed).then_some(Banner {
            text: BANNER_JS,
            closable: true,
        })
    }

    pub fn close_banner(&mut self) {
        self.banner_closed = true;
    }

    pub fn order(&self) -> Vec<usize> {
        if self.fillable() {
            tab_order(&self.info.fields)
        } else {
            Vec::new()
        }
    }

    /// 欄を編集してよいか。
    pub fn can_edit(&self, idx: usize, mode: Mode) -> Result<&FieldInfo, Reject> {
        if !mode.allows_edit() {
            return Err(Reject::Reader);
        }
        if !self.fillable() {
            return Err(Reject::Unsupported);
        }
        let f = self.info.fields.get(idx).ok_or(Reject::WrongKind)?;
        if f.kind == FieldKind::Button {
            return Err(Reject::WrongKind);
        }
        if f.read_only {
            return Err(Reject::ReadOnly);
        }
        Ok(f)
    }

    /// いまの値（入力があればそれ、無ければ元の値）。
    pub fn value(&self, idx: usize) -> &str {
        self.info.fields.get(idx).map_or("", |f| {
            self.values.get(&f.name).map_or(f.value.as_str(), |s| s)
        })
    }

    fn put(&mut self, idx: usize, v: String) {
        let Some(f) = self.info.fields.get(idx) else {
            return;
        };
        if v == f.value {
            self.values.remove(&f.name);
        } else {
            self.values.insert(f.name.clone(), v);
        }
    }

    pub fn set_text(&mut self, idx: usize, mode: Mode, text: &str) -> Result<(), Reject> {
        let f = self.can_edit(idx, mode)?;
        if f.kind != FieldKind::Text {
            return Err(Reject::WrongKind);
        }
        check_text(text, None)?;
        self.put(idx, text.to_string());
        Ok(())
    }

    pub fn toggle_check(&mut self, idx: usize, mode: Mode) -> Result<(), Reject> {
        let f = self.can_edit(idx, mode)?;
        if f.kind != FieldKind::Check {
            return Err(Reject::WrongKind);
        }
        let v = toggled_check(self.value(idx)).to_string();
        self.put(idx, v);
        Ok(())
    }

    #[allow(dead_code)] // ON の名前が ppew-pdfcore から出たら画面で使う
    /// ラジオ: そのウィジェットの ON の名前を値にする。同じ欄の他のウィジェットは自然に外れる（値は1つ）。
    pub fn pick_radio(&mut self, idx: usize, on: &str, mode: Mode) -> Result<(), Reject> {
        let f = self.can_edit(idx, mode)?;
        if f.kind != FieldKind::Radio {
            return Err(Reject::WrongKind);
        }
        self.put(idx, on.to_string());
        Ok(())
    }

    pub fn pick_choice(&mut self, idx: usize, pick: &str, mode: Mode) -> Result<(), Reject> {
        let f = self.can_edit(idx, mode)?;
        if f.kind != FieldKind::Choice {
            return Err(Reject::WrongKind);
        }
        check_choice(f, pick)?;
        self.put(idx, pick.to_string());
        Ok(())
    }

    /// 保存に渡す (名前, 値)。変えたものだけ。
    pub fn pending(&self) -> Vec<(String, String)> {
        self.values
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    pub fn is_dirty(&self) -> bool {
        !self.values.is_empty()
    }

    /// 次（前）の欄を選ぶ。選びなおしたら開いた一覧は閉じる。
    pub fn tab(&mut self, back: bool) -> Option<usize> {
        let n = step(&self.order(), self.active, back);
        self.active = n;
        self.open_choice = None;
        n
    }
}

static FONT: &[u8] = include_bytes!("../../../../assets/fonts/NotoSansJP-wght.ttf");

/// 入力した値を追記保存する。失敗は画面に出す文言にする（資料の文字は入れない）。
pub fn save_values(data: &[u8], values: &[(String, String)]) -> Result<Vec<u8>, &'static str> {
    let v: Vec<(&str, &str)> = values
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    ppew_pdfcore::save::save_form_values(data, &v, FONT, &ppew_pdfcore::load::Limits::default())
        .map_err(|e| match e {
            ppew_pdfcore::save::SaveError::ReadOnly => "読み取り専用の欄には保存できません",
            ppew_pdfcore::save::SaveError::NoGlyph(_) => "フォントにない文字があります",
            _ => "この PDF にはフォームを保存できません",
        })
}

mod view;

#[cfg(test)]
mod tests;

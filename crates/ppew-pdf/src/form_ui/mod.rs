//! フォームの記入の決まり（PD-M3-3d、AC-008・009）。ウィンドウなしでテストできる純粋な形。
//! 値は画面の状態に持ち、保存（自動保存・⌘S）のときに `save_form_values` に渡す。JavaScript は実行しないので、
//! 計算・検証は動かず値は入力したまま。

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use ppew_pdfcore::form::{FieldInfo, FormInfo};
use ppew_pdfcore::model::{Entry, FieldKind, FormField};
use ppew_ui::line_input::LineInput;

use crate::reader_mode::Mode;

pub const NOTE_SUBSTITUTED: &str = "値は保存します。同梱のフォントに無い字は、異体字はもとの字形、絵文字などは「〓」の見た目になります";
pub const BANNER_JS: &str = "この PDF の計算や検証は動きません";
pub const BANNER_TOO_LARGE: &str = "この PDF は大きすぎるため、欄と注釈を読めません";
pub const BANNER_BIG_FIELD: &str =
    "名前か中身が大きすぎる欄があり、その欄は記入できません";
pub const BANNER_CUT: &str =
    "注釈が多すぎるか大きすぎるため、一部は選んだり直したりできません。ファイルには残ります";
pub const BANNER_XFA: &str = "この形式のフォームにはまだ記入できません";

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
    /// 保存している間は記入できない。
    Saving,
    /// 消す記入がない。
    NothingToClear,
}

impl Reject {
    pub fn text(self) -> &'static str {
        match self {
            Self::ReadOnly => "この欄は読み取り専用です",
            Self::Reader => "閲覧モードでは記入できません",
            Self::Unsupported => BANNER_XFA,
            Self::TooLong => "入力できる文字数を超えています。削るか、Esc で取り消してください",
            Self::NotInOptions => "選択肢にない値です",
            Self::WrongKind => "この欄ではその操作はできません",
            Self::Saving => "保存しています…",
            Self::NothingToClear => "消す記入はありません",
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
    /// ファイルに書いた時点の `values`。
    // 保存は開いた時点の内容（`PdfApp::base`）に毎回書き足すので、`values` と `info` の値は保存しても変えない
    // （変えると、次の保存から前の記入が抜ける）。
    pub saved: BTreeMap<String, String>,
    /// 選んでいる欄（`info.fields` の番号）。
    pub active: Option<usize>,
    /// 開いている選択欄の一覧。
    pub open_choice: Option<usize>,
    pub banner_closed: bool,
    /// 大きすぎて、欄か注釈を読めなかった。
    pub too_large: bool,
    /// 上限を超える注釈があり、一部は直せない。
    pub annots_cut: bool,
    /// 文字欄の編集中の文字。
    pub edit: LineInput,
    /// 編集中の複数行の欄を、上へ送っている量（px）。カーソルに合わせる。
    pub scroll: Rc<Cell<f32>>,
    /// 画面に反映した記入のうち、編集の履歴（`History`）にまだ入れていないもの（欄の番号, 値）。
    pub queued: Vec<(usize, String)>,
    /// 欄の色を消しているか（画面の表示だけ。PDF には書かない）。
    pub plain: bool,
    /// 指定した文字の大きさ（欄の完全修飾名 → pt）。元と同じになったものは入れない。
    pub sizes: BTreeMap<String, f32>,
    /// ファイルに書いた時点の `sizes`。
    pub saved_sizes: BTreeMap<String, f32>,
}

pub const MIN_SIZE: f32 = 4.0;
pub const MAX_SIZE: f32 = 72.0;

/// 記入してあるとみなす値（空と、チェックの外れは未記入）。
pub fn is_filled(value: &str) -> bool {
    !matches!(value.trim(), "" | "Off")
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

/// Tab の行き先。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabStep {
    /// この欄へ。
    To(usize),
    /// 欄の列の端を出る。Tab を握りつぶさず、窓の標準の焦点移動（リンクボタン・検索欄・ページ欄）に渡す。
    Leave,
}

/// 次（`back` なら前）の欄。選びが無いとき Tab は先頭へ入り、Shift+Tab は出る。回らずに端で出る。
pub fn tab_next(order: &[usize], cur: Option<usize>, back: bool) -> TabStep {
    let pos = cur.and_then(|c| order.iter().position(|&i| i == c));
    match (pos, back) {
        (None, false) => order.first().map_or(TabStep::Leave, |&i| TabStep::To(i)),
        (Some(p), false) => order.get(p + 1).map_or(TabStep::Leave, |&i| TabStep::To(i)),
        (Some(p), true) if p > 0 => TabStep::To(order[p - 1]),
        _ => TabStep::Leave,
    }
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

/// 保存の見た目で置き換わる字があるか。
fn substituted(text: &str) -> bool {
    ppew_pdfcore::save::missing_glyph(text).is_some()
}

/// 選択欄の値。選択肢の値（export）にあるものだけ通す。空は選びなおし（なし）。
pub fn check_choice(f: &FieldInfo, pick: &str) -> Result<(), Reject> {
    if !pick.is_empty() && !f.options.iter().any(|o| o.export == pick) {
        return Err(Reject::NotInOptions);
    }
    Ok(())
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
        if self.too_large {
            return Some(Banner {
                text: BANNER_TOO_LARGE,
                closable: false,
            });
        }
        if self.info.too_big > 0 && !self.banner_closed {
            return Some(Banner {
                text: BANNER_BIG_FIELD,
                closable: true,
            });
        }
        if self.annots_cut && !self.banner_closed {
            return Some(Banner {
                text: BANNER_CUT,
                closable: true,
            });
        }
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
        if mode == Mode::Saving {
            return Err(Reject::Saving);
        }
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

    /// 画面に出す値。改行は `\r`・`\r\n` のこともあるので揃える（揃えないと1行目しか出ない）。
    pub fn shown(&self, idx: usize) -> String {
        self.value(idx).replace("\r\n", "\n").replace('\r', "\n")
    }

    /// 値をファイルの見た目のまま見せるか（重ねて描くと二重になる）。触っていない欄のうち、
    /// 直せない欄と、回転して描かれる欄（GPUI は文字を回せない）。
    /// shortcut: 書き換えた欄は横書きで重ねる。文字を回せるようになったら直す。
    pub fn keeps_appearance(
        &self,
        idx: usize,
        widget: usize,
        page_rotation: i32,
        editable: bool,
    ) -> bool {
        self.info.fields.get(idx).is_some_and(|f| {
            !self.values.contains_key(&f.name)
                && !self.saved.contains_key(&f.name)
                && f.widgets.get(widget).is_some_and(|w| {
                    w.has_appearance
                        && (!editable
                            || matches!(f.kind, FieldKind::Text | FieldKind::Choice)
                                && (w.rotation - page_rotation).rem_euclid(360) != 0)
                })
        })
    }

    /// 編集の履歴に載せる欄の一覧（`info.fields` と同じ並び。元の値のまま）。
    pub fn model_fields(&self) -> Vec<Entry<FormField>> {
        let id = |i: usize| (u32::try_from(i).unwrap_or(u32::MAX), 0);
        self.info
            .fields
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let w = f.widgets.first();
                Entry::existing(
                    id(i),
                    FormField {
                        kind: f.kind,
                        name: f.name.clone(),
                        value: f.value.clone(),
                        page: w.and_then(|w| w.page).unwrap_or(0),
                        rect: w.and_then(|w| w.rect).unwrap_or([0.0; 4]),
                    },
                )
            })
            .collect()
    }

    /// 記入の進み（記入した欄の数, 記入できる欄の数）。
    pub fn progress(&self) -> (usize, usize) {
        let all: Vec<usize> = self
            .order()
            .into_iter()
            .filter(|&i| !self.info.fields[i].read_only)
            .collect();
        let done = all.iter().filter(|&&i| is_filled(self.value(i))).count();
        (done, all.len())
    }

    /// 記入できる欄の記入を全部消す（読み取り専用は残す）。履歴には `queued` から入る。
    pub fn clear(&mut self, mode: Mode) -> Result<(), Reject> {
        if mode == Mode::Saving {
            return Err(Reject::Saving);
        }
        if !mode.allows_edit() {
            return Err(Reject::Reader);
        }
        if !self.fillable() {
            return Err(Reject::Unsupported);
        }
        let group: Vec<(usize, &str)> = (0..self.info.fields.len())
            .filter(|&i| self.can_edit(i, mode).is_ok() && is_filled(self.value(i)))
            .map(|i| match self.info.fields[i].kind {
                FieldKind::Check | FieldKind::Radio => (i, "Off"),
                _ => (i, ""),
            })
            .collect();
        if group.is_empty() {
            return Err(Reject::NothingToClear);
        }
        for (i, empty) in group {
            self.put(i, empty.to_string());
        }
        Ok(())
    }

    /// 欄の文字の大きさ（pt）。指定も /DA も無ければ、見た目を作るときの自動の大きさ。
    /// 文字を描かない欄（チェック・ラジオ・ボタン）は `None`。
    pub fn text_size(&self, idx: usize) -> Option<f32> {
        let f = self.info.fields.get(idx)?;
        if !matches!(f.kind, FieldKind::Text | FieldKind::Choice) {
            return None;
        }
        let set = self.sizes.get(&f.name).copied().unwrap_or(f.font_size);
        if set > 0.0 {
            return Some(set);
        }
        let listbox = f.kind == FieldKind::Choice && !f.combo;
        if f.multiline || listbox {
            return Some(12.0);
        }
        let h = f.widgets.first().and_then(|w| w.rect).map(|r| r[3] - r[1]);
        Some(h.map_or(12.0, |h| (h - 4.0).clamp(MIN_SIZE, 12.0)))
    }

    /// 文字の大きさを `delta` pt 変える（`MIN_SIZE`〜`MAX_SIZE`）。
    pub fn nudge_size(&mut self, idx: usize, mode: Mode, delta: f32) -> Result<(), Reject> {
        let cur = self.text_size(idx).ok_or(Reject::WrongKind)?;
        let value = self.value(idx).to_string();
        let f = self.can_edit(idx, mode)?;
        // 保存では見た目を作り直すので、いまの値が保存できない欄は大きさも変えない。
        if f.kind == FieldKind::Text {
            check_text(&value, f.max_len)?;
        } else if !f.combo {
            for v in value.split('\n') {
                check_choice(f, v)?;
            }
        }
        let next = (cur.round() + delta).clamp(MIN_SIZE, MAX_SIZE);
        let (name, orig) = (f.name.clone(), f.font_size);
        if next == orig {
            self.sizes.remove(&name);
        } else {
            self.sizes.insert(name, next);
        }
        Ok(())
    }

    /// 元に戻す・やり直すの後: 履歴側の値に表示と保存の値を合わせる。
    /// 元の値（`info`）との差で決めるので、保存した後の値に戻した記入も保存される。
    pub fn sync_from(&mut self, fields: &[Entry<FormField>]) {
        if fields.len() != self.info.fields.len() {
            return;
        }
        for (f, e) in self.info.fields.iter().zip(fields) {
            // 読み取り専用は変わらない。同じ名前の別の形の欄（読み取り専用にしてある）で、記入を消さない。
            if e.value.name != f.name || f.read_only {
                continue;
            }
            if e.value.value == f.value {
                self.values.remove(&f.name);
            } else {
                self.values.insert(f.name.clone(), e.value.value.clone());
            }
        }
    }

    fn put(&mut self, idx: usize, v: String) {
        let Some(f) = self.info.fields.get(idx) else {
            return;
        };
        self.queued.push((idx, v.clone()));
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
        // 元から上限を超えている値も、変えずに出られるようにする。
        if self.shown(idx) != text {
            check_text(text, f.max_len)?;
        }
        // 改行を揃えただけなら元のままにする。
        let text = if self.shown(idx) == text {
            self.value(idx).to_string()
        } else {
            text.to_string()
        };
        self.put(idx, text);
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

    /// ラジオ: `wi` 番目のウィジェットの ON の名前を値にする。同じ欄の他のウィジェットは自然に外れる（値は1つ）。
    pub fn pick_radio_widget(&mut self, idx: usize, wi: usize, mode: Mode) -> Result<(), Reject> {
        let f = self.can_edit(idx, mode)?;
        if f.kind != FieldKind::Radio {
            return Err(Reject::WrongKind);
        }
        let on = f
            .widgets
            .get(wi)
            .and_then(|w| w.on.clone())
            .ok_or(Reject::WrongKind)?;
        self.put(idx, on);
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

    /// ラジオ・選択欄の値を次（前）へ回す。その欄でない・変えられないときは false。
    pub fn step_value(&mut self, idx: usize, forward: bool, mode: Mode) -> bool {
        let Ok(f) = self.can_edit(idx, mode) else {
            return false;
        };
        let mut all: Vec<&str> = match f.kind {
            FieldKind::Radio => f.widgets.iter().filter_map(|w| w.on.as_deref()).collect(),
            FieldKind::Choice => f.options.iter().map(|o| o.export.as_str()).collect(),
            _ => return false,
        };
        all.dedup();
        let n = all.len();
        if n == 0 {
            return false;
        }
        let next = match all.iter().position(|v| *v == self.value(idx)) {
            Some(p) if forward => (p + 1) % n,
            Some(p) => (p + n - 1) % n,
            None if forward => 0,
            None => n - 1,
        };
        let v = all[next].to_string();
        self.put(idx, v);
        true
    }

    /// 見た目で置き換わる字があるときの知らせ。保存で描くのは、文字欄は値、コンボは選んだ表示名、一覧は全部の表示名。
    pub fn glyph_note(&self, idx: usize) -> Option<&'static str> {
        let f = self.info.fields.get(idx)?;
        let value = self.value(idx);
        match f.kind {
            FieldKind::Text => substituted(value),
            FieldKind::Choice => f
                .options
                .iter()
                .filter(|o| !f.combo || o.export == value)
                .any(|o| substituted(&o.label)),
            _ => false,
        }
        .then_some(NOTE_SUBSTITUTED)
    }

    /// 保存に渡す (名前, 値)。変えたものだけ。
    pub fn pending(&self) -> Vec<(String, String)> {
        let mut all = self.values.clone();
        // 大きさだけ変えた欄も、見た目を作り直すために値を渡す。
        for f in &self.info.fields {
            if self.sizes.contains_key(&f.name) {
                all.entry(f.name.clone()).or_insert_with(|| f.value.clone());
            }
        }
        all.into_iter().collect()
    }

    pub fn is_dirty(&self) -> bool {
        self.values != self.saved || self.sizes != self.saved_sizes
    }

    /// 次（前）の欄を選ぶ。選びなおしたら開いた一覧は閉じる。端を出るときは選びを外して None。
    pub fn tab(&mut self, back: bool) -> Option<usize> {
        let n = match tab_next(&self.order(), self.active, back) {
            TabStep::To(i) => Some(i),
            TabStep::Leave => None,
        };
        self.active = n;
        self.open_choice = None;
        n
    }
}

pub(crate) static FONT: &[u8] = include_bytes!("../../../../assets/fonts/NotoSansJP-wght.ttf");

/// 入力した値を追記保存する。失敗は画面に出す文言にする（資料の文字は入れない）。
#[cfg(test)] // 製品は `save_values_with` を使う
pub fn save_values(data: &[u8], values: &[(String, String)]) -> Result<Vec<u8>, &'static str> {
    save_values_with(data, values, &[], None)
}

/// [`save_values`]。`password` があれば暗号を保ったまま追記する。
pub fn save_values_with(
    data: &[u8],
    values: &[(String, String)],
    sizes: &[(String, f32)],
    password: Option<&str>,
) -> Result<Vec<u8>, &'static str> {
    let v: Vec<(&str, &str)> = values
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let limits = ppew_pdfcore::load::Limits::default();
    let s: Vec<(&str, f32)> = sizes.iter().map(|(a, b)| (a.as_str(), *b)).collect();
    ppew_pdfcore::save::save_form_values_sized(data, &v, &s, FONT, password, &limits).map_err(|e| {
        match e {
            ppew_pdfcore::save::SaveError::ReadOnly => "読み取り専用の欄には保存できません",
            ppew_pdfcore::save::SaveError::NoGlyph(_) => "フォントにない文字があります",
            ppew_pdfcore::save::SaveError::Open(ppew_pdfcore::load::OpenError::Password) => {
                crate::sign_cert_ui::ENCRYPTED_TEXT
            }
            _ => "この PDF にはフォームを保存できません",
        }
    })
}

mod view;

#[cfg(test)]
mod tests;

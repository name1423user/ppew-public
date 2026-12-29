//! XML 1.0 に書けない字を入力の段階で落とす（保存した .xlsx が壊れないように）。

use std::borrow::Cow;

use crate::{CfRuleSpec, Edit};

/// 縦タブ（Excel や Word の行内改行）は改行にし、ほかの XML に書けない字は落とす。
pub fn xml_text(s: &str) -> Cow<'_, str> {
    let bad = |c: char| matches!(c, '\0'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}');
    if !s.contains(bad) {
        return Cow::Borrowed(s);
    }
    Cow::Owned(
        s.chars()
            .filter_map(|c| match c {
                '\u{b}' => Some('\n'),
                c => (!bad(c)).then_some(c),
            })
            .collect(),
    )
}

/// `_xHHHH_` の形の始まり（Excel と読み込みが1文字に読み替える）の `_` の次の位置。
fn escape_splits(s: &str) -> impl Iterator<Item = usize> + '_ {
    s.as_bytes().windows(7).enumerate().filter_map(|(i, w)| {
        (w[0] == b'_' && w[1] == b'x' && w[6] == b'_' && w[2..6].iter().all(u8::is_ascii_hexdigit))
            .then_some(i + 1)
    })
}

/// `<v>` の文字列。打った `_x0041_` が「A」に読み替わらないように `_` を `_x005F_` にする。
pub(crate) fn x_string(s: &str) -> Cow<'_, str> {
    if escape_splits(s).next().is_none() {
        return Cow::Borrowed(s);
    }
    let (mut out, mut from) = (String::new(), 0);
    for at in escape_splits(s) {
        out.push_str(&s[from..at]);
        out.push_str("x005F_");
        from = at;
    }
    out.push_str(&s[from..]);
    Cow::Owned(out)
}

/// インライン文字列の中の切れ目。`<t>` は `_x005F_` を戻さない読み手（IronCalc）があるので、
/// `_x0041_` の形は `_` の後で区切って別の run にする（Excel も run ごとに読むので読み替えない）。
pub(crate) fn inline_runs(s: &str) -> Vec<&str> {
    let mut from = 0;
    let mut out: Vec<&str> = escape_splits(s)
        .map(|at| &s[std::mem::replace(&mut from, at)..at])
        .collect();
    out.push(&s[from..]);
    out
}

fn clean(s: &mut String) {
    if let Cow::Owned(t) = xml_text(s) {
        *s = t;
    }
}

/// シート名は改行も持てないので、制御文字は全部落とす。
fn clean_name(s: &mut String) {
    s.retain(|c| !c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}'));
}

impl Edit {
    /// 操作が持つ文字を、保存できる形にする。
    pub(crate) fn clean_text(&mut self) {
        match self {
            Edit::SetInput { text, .. } => clean(text),
            Edit::Clean { cells, .. } | Edit::SetInputs { cells, .. } => {
                cells.iter_mut().for_each(|c| clean(&mut c.2))
            }
            Edit::SetInputsInBook { cells } => cells.iter_mut().for_each(|c| clean(&mut c.3)),
            Edit::AddSheet { name, .. } => name.iter_mut().for_each(clean_name),
            Edit::RenameSheet { name, .. } => clean_name(name),
            Edit::AddCondFormat { rule, .. } | Edit::UpdateCondFormat { rule, .. } => match rule {
                CfRuleSpec::CellValue { value, value2, .. } => {
                    clean(value);
                    value2.iter_mut().for_each(clean);
                }
                CfRuleSpec::Formula { formula, .. } => clean(formula),
                CfRuleSpec::TopBottom { .. }
                | CfRuleSpec::DataBar { .. }
                | CfRuleSpec::ColorScale { .. } => {}
            },
            Edit::AddValidation { rule, .. } | Edit::UpdateValidation { rule, .. } => [
                &mut rule.value1,
                &mut rule.value2,
                &mut rule.prompt_title,
                &mut rule.prompt,
                &mut rule.error_title,
                &mut rule.error,
            ]
            .into_iter()
            .for_each(clean),
            Edit::AddChart { spec, .. } | Edit::SetChart { spec, .. } => {
                [&mut spec.title, &mut spec.x_title, &mut spec.y_title]
                    .into_iter()
                    .flatten()
                    .for_each(clean)
            }
            Edit::SetPivotFields { data, .. } | Edit::AddPivot { data, .. } => {
                data.iter_mut().for_each(|d| clean(&mut d.name))
            }
            _ => {}
        }
    }
}

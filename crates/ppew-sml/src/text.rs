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

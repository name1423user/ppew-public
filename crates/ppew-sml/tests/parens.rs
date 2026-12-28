//! 数式のかっこが、保存して開き直しても計算し直しても消えないことを確かめる
//! （vendor の ironcalc_base の stringify の直し）。
use ppew_sml::*;

#[test]
fn parentheses_survive_save_and_recalculation() {
    let cases = [
        (r#"="a"&(2<3)&"b""#, "aTRUEb"),
        ("=(1<2)=(2<3)", "TRUE"),
        ("=1<(2=2)", "TRUE"),
        ("=(1=1)<>(2>1)", "FALSE"),
        (r#"=1&("a"="a")"#, "1TRUE"),
        ("=(50+50)%", "1"),
        ("=1-(2-3)", "2"),
        ("=8/(4/2)", "4"),
        ("=8/(4*2)", "1"),
        ("=2*(3+4)", "14"),
        ("=-(2^2)", "-4"),
        ("=2^(3^2)", "512"),
        ("=-(1+2)", "-3"),
    ];
    let mut wb = new_workbook().unwrap();
    for (row, (f, _)) in (1..).zip(cases) {
        wb.apply(Edit::SetInput {
            sheet: 0,
            row,
            col: 1,
            text: f.into(),
        })
        .unwrap();
    }
    let mut again = open_bytes(&save_xlsx_new(&wb).unwrap()).unwrap();
    again.recalculate().unwrap();
    for (row, (f, want)) in (1..).zip(cases) {
        assert_eq!(again.cell_text(0, row, 1), want, "{f}");
    }
}

/// "!" を含むシート名（Excel で使える）の式も、保存して開き直せる。
#[test]
fn sheet_name_with_exclamation_mark_reopens() {
    let mut wb = new_workbook().unwrap();
    wb.apply(Edit::RenameSheet {
        sheet: 0,
        name: "a!b".into(),
    })
    .unwrap();
    wb.apply(Edit::SetInput {
        sheet: 0,
        row: 1,
        col: 1,
        text: "=1+1".into(),
    })
    .unwrap();
    let mut again = open_bytes(&save_xlsx_new(&wb).unwrap()).unwrap();
    again.recalculate().unwrap();
    assert_eq!(again.cell_text(0, 1, 1), "2");
}

/// 秒の端数で「60秒」にならず、分・時・日へ繰り上がる。
#[test]
fn seconds_carry_into_minutes_and_days() {
    use ironcalc::base::{formatter::format::format_number, locale::get_locale};
    let en = get_locale("en").unwrap();
    let f = |v, fmt| format_number(v, fmt, en).text;
    assert_eq!(f(49.99999999999996, "h:mm:ss AM/PM"), "12:00:00 AM");
    assert_eq!(f(49.99999999999996, "[h]:mm"), "1200:00");
    assert_eq!(f(45000.99999999, "yyyy/m/d h:mm"), "2023/3/16 0:00");
}

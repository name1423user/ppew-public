//! SH-M3-1（PLAN sheets M3-T01、AC-028）: 編集の操作と元に戻す・やり直す（200回）。
use ppew_sml::*;

fn read(name: &str) -> Vec<u8> {
    let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(p).unwrap()
}

fn open(name: &str) -> (Vec<u8>, Workbook) {
    let b = read(name);
    let wb = open_xlsx_bytes(&b).unwrap();
    (b, wb)
}

#[test]
fn edit_undo_limit_is_200() {
    assert_eq!(UNDO_LIMIT, 200);
}

#[test]
fn edit_undo_200_exactly_returns_to_original() {
    let (_, mut wb) = open("preserve_parts.xlsx");
    let orig = wb.cell_input(0, 1, 1);
    for i in 1..=200 {
        wb.set_input(0, 1, 1, &i.to_string()).unwrap();
    }
    for i in (1..=200).rev() {
        assert_eq!(wb.cell_input(0, 1, 1), i.to_string());
        assert!(wb.undo().unwrap().is_some(), "{i} 回目を戻せない");
    }
    assert_eq!(wb.cell_input(0, 1, 1), orig);
    assert!(!wb.can_undo());
    assert_eq!(wb.undo().unwrap(), None);
}

#[test]
fn edit_undo_201st_drops_the_oldest() {
    let (_, mut wb) = open("preserve_parts.xlsx");
    for i in 1..=201 {
        wb.set_input(0, 1, 1, &i.to_string()).unwrap();
    }
    for _ in 0..200 {
        assert!(wb.undo().unwrap().is_some());
    }
    // 1回目の入力は捨てられ、それより前には戻れない。
    assert_eq!(wb.undo().unwrap(), None);
    assert_eq!(wb.value(0, 1, 1), Value::Number(1.0));
}

#[test]
fn edit_undo_then_redo() {
    let mut wb = open("preserve_parts.xlsx").1;
    wb.set_input(0, 20, 1, "5").unwrap();
    wb.set_input(0, 20, 2, "=A20*2").unwrap();
    assert_eq!(wb.value(0, 20, 2), Value::Number(10.0));
    wb.undo().unwrap();
    assert_eq!(wb.cell_input(0, 20, 2), "");
    wb.undo().unwrap();
    assert_eq!(wb.cell_input(0, 20, 1), "");
    assert!(wb.can_redo());
    wb.redo().unwrap();
    wb.redo().unwrap();
    assert_eq!(wb.cell_input(0, 20, 2), "=A20*2");
    assert_eq!(wb.value(0, 20, 2), Value::Number(10.0));
    assert!(!wb.can_redo());
    assert_eq!(wb.redo().unwrap(), None);
    // 戻した後の値で依存セルも再計算される。
    wb.set_input(0, 20, 1, "7").unwrap();
    wb.undo().unwrap();
    assert_eq!(wb.value(0, 20, 2), Value::Number(10.0));
}

#[test]
fn edit_undo_new_edit_clears_redo() {
    let mut wb = open("preserve_parts.xlsx").1;
    wb.set_input(0, 20, 1, "1").unwrap();
    wb.set_input(0, 20, 1, "2").unwrap();
    wb.undo().unwrap();
    assert!(wb.can_redo());
    wb.set_input(0, 20, 1, "3").unwrap();
    assert!(!wb.can_redo());
    assert_eq!(wb.redo().unwrap(), None);
    assert_eq!(wb.value(0, 20, 1), Value::Number(3.0));
    wb.undo().unwrap();
    assert_eq!(wb.value(0, 20, 1), Value::Number(1.0));
}

#[test]
fn edit_undo_all_then_save_is_byte_identical() {
    let (orig, mut wb) = open("preserve_parts.xlsx");
    wb.set_input(0, 1, 1, "42").unwrap();
    wb.set_input(0, 3, 4, "=1+1").unwrap();
    wb.undo().unwrap();
    wb.undo().unwrap();
    assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), {
        let wb0 = open_xlsx_bytes(&orig).unwrap();
        save_xlsx_preserving(&orig, &wb0).unwrap()
    });
}

#[test]
fn edit_undo_then_save_writes_original_value() {
    let (orig, mut wb) = open("preserve_parts.xlsx");
    let a1 = wb.cell_input(0, 1, 1);
    wb.set_input(0, 1, 1, "42").unwrap();
    wb.undo().unwrap();
    let again = open_xlsx_bytes(&save_xlsx_preserving(&orig, &wb).unwrap()).unwrap();
    assert_eq!(again.cell_input(0, 1, 1), a1);
    assert_ne!(a1, "42");
    // 一部だけ戻す: A1 の編集は残り、B1 は元の値。
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    let b1 = wb.cell_input(0, 1, 2);
    wb.set_input(0, 1, 1, "42").unwrap();
    wb.set_input(0, 1, 2, "x").unwrap();
    wb.undo().unwrap();
    let again = open_xlsx_bytes(&save_xlsx_preserving(&orig, &wb).unwrap()).unwrap();
    assert_eq!(again.cell_input(0, 1, 1), "42");
    assert_eq!(again.cell_input(0, 1, 2), b1);
    assert_eq!(b1, "label");
    // 戻した B1 の `<c>` は元の XML のまま（inlineStr に書き直さない）。
    let b1_xml = |bytes: &[u8]| {
        let pkg = ppew_core::package::open_package_bytes(
            bytes.to_vec(),
            &ppew_core::package::Limits::default(),
        )
        .unwrap();
        let xml = String::from_utf8(pkg.read_part("/xl/worksheets/sheet1.xml").unwrap()).unwrap();
        let i = xml.find("<c r=\"B1\"").unwrap();
        xml[i..i + xml[i..].find("</c>").unwrap()].to_string()
    };
    let out = save_xlsx_preserving(&orig, &wb).unwrap();
    assert_eq!(b1_xml(&out), b1_xml(&orig));
}

#[test]
fn edit_undo_restores_frozen_external_ref() {
    let (orig, mut wb) = open("calc_special.xlsx");
    let saved = wb.value(0, 4, 1);
    let input = wb.cell_input(0, 4, 1);
    wb.set_input(0, 4, 1, "1").unwrap();
    assert!(wb.external_ref_cells().is_empty());
    wb.undo().unwrap();
    assert_eq!(wb.external_ref_cells(), vec![(0, 4, 1)]);
    assert_eq!(wb.value(0, 4, 1), saved);
    assert_eq!(wb.cell_input(0, 4, 1), input);
    // 保存しても元の保存値のまま（評価結果で上書きしない）。
    let again = open_xlsx_bytes(&save_xlsx_preserving(&orig, &wb).unwrap()).unwrap();
    assert_eq!(again.value(0, 4, 1), saved);
    // やり直すと再び固定が外れる。
    wb.redo().unwrap();
    assert!(wb.external_ref_cells().is_empty());
    assert_eq!(wb.value(0, 4, 1), Value::Number(1.0));
}

#[test]
fn edit_undo_restores_unsupported_function_cell() {
    let (_, mut wb) = open("calc_special.xlsx");
    let saved = wb.value(0, 2, 1);
    wb.set_input(0, 2, 1, "=1+1").unwrap();
    assert!(wb.unsupported_function_cells().is_empty());
    wb.undo().unwrap();
    assert_eq!(wb.unsupported_function_cells(), vec![(0, 2, 1)]);
    assert_eq!(wb.value(0, 2, 1), saved);
}

#[test]
fn edit_undo_circular_warning_comes_back_on_redo() {
    let (_, mut wb) = open("calc_special.xlsx");
    let circ = Warning::Circular {
        sheet: 0,
        row: 10,
        col: 1,
    };
    assert_eq!(wb.set_input(0, 10, 1, "=A10").unwrap(), vec![circ.clone()]);
    let at = vec![(0, 10, 1)];
    assert_eq!(
        wb.undo().unwrap(),
        Some(Applied {
            cells: at.clone(),
            structure: None,
            sheets: false,
            warnings: vec![]
        })
    );
    assert_eq!(
        wb.redo().unwrap(),
        Some(Applied {
            cells: at,
            structure: None,
            sheets: false,
            warnings: vec![circ]
        })
    );
    assert_eq!(wb.cell_text(0, 10, 1), "#CIRC!");
}

#[test]
fn edit_undo_rejected_input_is_not_recorded() {
    let mut wb = open("preserve_parts.xlsx").1;
    let long = format!("={}", "1+".repeat(10_000));
    assert!(wb.set_input(0, 1, 1, &long).is_err());
    assert!(
        wb.apply(Edit::SetInput {
            sheet: 9,
            row: 1,
            col: 1,
            text: "1".into()
        })
        .is_err()
    );
    assert!(!wb.can_undo());
}

#[test]
fn edit_undo_restores_style_of_auto_formatted_input() {
    let mut wb = open("preserve_parts.xlsx").1;
    wb.set_input(0, 5, 5, "1").unwrap();
    let before = wb.cell_text(0, 5, 5);
    wb.set_input(0, 5, 5, "10%").unwrap();
    assert_eq!(wb.cell_text(0, 5, 5), "10%");
    wb.undo().unwrap();
    assert_eq!(wb.cell_text(0, 5, 5), before);
    wb.redo().unwrap();
    assert_eq!(wb.cell_text(0, 5, 5), "10%");
}

// ---- SH-M3-2d: 複数セルをまとめた操作（1歩）と、変わったセルの位置 ----

fn inputs(cells: &[(i32, i32, &str)]) -> Edit {
    Edit::SetInputs {
        sheet: 0,
        cells: cells
            .iter()
            .map(|(r, c, t)| (*r, *c, t.to_string()))
            .collect(),
    }
}

#[test]
fn edit_undo_single_input_returns_its_cell() {
    let mut wb = open("calc_basic.xlsx").1;
    let a = wb
        .apply(Edit::SetInput {
            sheet: 0,
            row: 1,
            col: 2,
            text: "5".into(),
        })
        .unwrap();
    assert_eq!(a.cells, vec![(0, 1, 2)]);
    assert_eq!(wb.undo().unwrap().unwrap().cells, vec![(0, 1, 2)]);
    assert_eq!(wb.redo().unwrap().unwrap().cells, vec![(0, 1, 2)]);
}

#[test]
fn edit_undo_batch_is_one_step_and_recalculates() {
    // calc_basic: A1=10, B1=3, A2=A1+B1
    let (orig, mut wb) = open("calc_basic.xlsx");
    assert_eq!(wb.value(0, 2, 1), Value::Number(13.0));
    let a = wb.apply(inputs(&[(1, 1, "1"), (1, 2, "2")])).unwrap();
    assert_eq!(a.cells, vec![(0, 1, 1), (0, 1, 2)]);
    assert_eq!(a.warnings, vec![]);
    // 両方の入力を見た再計算の結果（依存セル）。
    assert_eq!(wb.value(0, 2, 1), Value::Number(3.0));
    let u = wb.undo().unwrap().unwrap();
    assert_eq!(u.cells, vec![(0, 1, 1), (0, 1, 2)]);
    assert_eq!(wb.value(0, 1, 1), Value::Number(10.0));
    assert_eq!(wb.value(0, 1, 2), Value::Number(3.0));
    assert_eq!(wb.value(0, 2, 1), Value::Number(13.0));
    assert!(!wb.can_undo(), "1歩で全部戻る");
    let r = wb.redo().unwrap().unwrap();
    assert_eq!(r.cells, vec![(0, 1, 1), (0, 1, 2)]);
    assert_eq!(wb.value(0, 2, 1), Value::Number(3.0));
    assert!(!wb.can_redo());
    // 全部戻して保存するとバイト単位で同じ。
    wb.undo().unwrap();
    let base = save_xlsx_preserving(&orig, &open_xlsx_bytes(&orig).unwrap()).unwrap();
    assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), base);
}

#[test]
fn edit_undo_batch_saves_changed_cells() {
    let (orig, mut wb) = open("calc_basic.xlsx");
    wb.apply(inputs(&[(1, 1, "1"), (1, 2, "2")])).unwrap();
    let again = open_xlsx_bytes(&save_xlsx_preserving(&orig, &wb).unwrap()).unwrap();
    assert_eq!(again.cell_input(0, 1, 1), "1");
    assert_eq!(again.cell_input(0, 1, 2), "2");
}

#[test]
fn edit_undo_batch_rejected_midway_changes_nothing() {
    let (orig, mut wb) = open("calc_basic.xlsx");
    let long = format!("={}", "1+".repeat(10_000));
    // 数式の検査で弾かれる（入力前に止まる）。
    assert!(
        wb.apply(inputs(&[(1, 1, "1"), (1, 2, &long), (3, 1, "x")]))
            .is_err()
    );
    // 範囲外のセルで弾かれる（先に入れた A1・B1 を戻す）。
    assert!(
        wb.apply(inputs(&[(1, 1, "1"), (1, 2, "=A1"), (1_048_577, 1, "x")]))
            .is_err()
    );
    // 無いシート。
    assert!(
        wb.apply(Edit::SetInputs {
            sheet: 9,
            cells: vec![(1, 1, "1".into())]
        })
        .is_err()
    );
    assert!(!wb.can_undo());
    assert_eq!(wb.cell_input(0, 1, 1), "10");
    assert_eq!(wb.cell_input(0, 1, 2), "3");
    assert_eq!(wb.value(0, 2, 1), Value::Number(13.0));
    let base = save_xlsx_preserving(&orig, &open_xlsx_bytes(&orig).unwrap()).unwrap();
    assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), base);
}

#[test]
fn edit_undo_batch_empty_text_makes_empty_cells() {
    let mut wb = open("calc_basic.xlsx").1;
    wb.apply(inputs(&[(1, 1, ""), (1, 2, "")])).unwrap();
    wb.set_input(0, 30, 1, "=COUNTA(A1:B1)").unwrap();
    assert_eq!(wb.cell_text(0, 30, 1), "0");
    assert_eq!(wb.value(0, 2, 1), Value::Number(0.0));
    wb.undo().unwrap();
    wb.undo().unwrap();
    assert_eq!(wb.value(0, 2, 1), Value::Number(13.0));
}

#[test]
fn edit_undo_batch_same_cell_twice() {
    let mut wb = open("calc_basic.xlsx").1;
    let a = wb.apply(inputs(&[(1, 1, "1"), (1, 1, "2")])).unwrap();
    assert_eq!(a.cells, vec![(0, 1, 1)]);
    assert_eq!(wb.value(0, 1, 1), Value::Number(2.0));
    wb.undo().unwrap();
    assert_eq!(wb.value(0, 1, 1), Value::Number(10.0));
}

#[test]
fn edit_undo_batch_empty_is_not_recorded() {
    let mut wb = open("calc_basic.xlsx").1;
    let a = wb.apply(inputs(&[])).unwrap();
    assert!(a.cells.is_empty());
    assert!(!wb.can_undo());
}

#[test]
fn edit_undo_limit_counts_steps_not_cells() {
    let mut wb = open("calc_basic.xlsx").1;
    // 201 歩（各 2 セル = 402 セル）。数えるのは歩なので 200 歩戻れて、最初の 1 歩だけ捨てられる。
    for i in 1..=201 {
        let t = i.to_string();
        wb.apply(inputs(&[(1, 1, &t), (1, 2, &t)])).unwrap();
    }
    for i in (2..=201).rev() {
        assert_eq!(wb.value(0, 1, 2), Value::Number(f64::from(i)));
        assert!(wb.undo().unwrap().is_some(), "{i} 歩目を戻せない");
    }
    assert_eq!(wb.undo().unwrap(), None);
    assert_eq!(wb.value(0, 1, 1), Value::Number(1.0));
    assert_eq!(wb.value(0, 2, 1), Value::Number(2.0));
}

#[test]
fn edit_undo_limit_exactly_200_batch_steps() {
    let mut wb = open("calc_basic.xlsx").1;
    for i in 1..=200 {
        let t = i.to_string();
        wb.apply(inputs(&[(1, 1, &t), (1, 2, &t)])).unwrap();
    }
    for _ in 0..200 {
        assert!(wb.undo().unwrap().is_some());
    }
    assert_eq!(wb.undo().unwrap(), None);
    assert_eq!(wb.value(0, 2, 1), Value::Number(13.0));
}

// SH-M3-3d: IronCalc 0.9.1 は `=XNPV(1,2)` の評価で panic する（function_list.rs）。
// 入力の経路で受け止め、前の状態（セル・依存セルの値・履歴・保存）に戻す。

const XNPV: &str = "=XNPV(1,2)";

/// calc_basic.xlsx の E1 に `XNPV(1,2)` を足したもの（開くときは評価しない）。
fn xnpv_book() -> Vec<u8> {
    use std::io::{Cursor, Read, Write};
    let mut zin = zip::ZipArchive::new(Cursor::new(read("calc_basic.xlsx"))).unwrap();
    let mut zout = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zin.len() {
        let mut f = zin.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut data = Vec::new();
        f.read_to_end(&mut data).unwrap();
        if name == "xl/worksheets/sheet1.xml" {
            let s = String::from_utf8(data).unwrap().replace(
                "<c r=\"B1\"><v>3</v></c>",
                "<c r=\"B1\"><v>3</v></c><c r=\"E1\"><f>XNPV(1,2)</f><v>0</v></c>",
            );
            assert!(s.contains("XNPV"));
            data = s.into_bytes();
        }
        zout.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zout.write_all(&data).unwrap();
    }
    zout.finish().unwrap().into_inner()
}

fn assert_calc_basic_values(wb: &Workbook) {
    assert_eq!(wb.cell_input(0, 1, 1), "10");
    assert_eq!(wb.cell_input(0, 1, 2), "3");
    assert_eq!(wb.value(0, 2, 1), Value::Number(13.0));
    assert_eq!(wb.value(0, 2, 2), Value::Number(7.0));
    assert_eq!(wb.value(0, 2, 3), Value::Number(30.0));
    assert_eq!(wb.value(0, 3, 1), Value::Number(13.0));
}

#[test]
fn edit_undo_panicking_input_is_rejected_and_keeps_values() {
    let (orig, mut wb) = open("calc_basic.xlsx");
    let e = wb.set_input(0, 1, 2, XNPV).unwrap_err();
    assert_eq!(e, "この入力は計算できないため、取り消しました");
    assert_calc_basic_values(&wb);
    assert!(!wb.can_undo() && !wb.can_redo());
    let base = save_xlsx_preserving(&orig, &open_xlsx_bytes(&orig).unwrap()).unwrap();
    assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), base);
    // 続けて別の入力と元に戻すができる。
    wb.set_input(0, 1, 1, "20").unwrap();
    assert_eq!(wb.value(0, 2, 1), Value::Number(23.0));
    wb.undo().unwrap().unwrap();
    assert_calc_basic_values(&wb);
    assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), base);
}

#[test]
fn edit_undo_batch_panic_midway_changes_nothing() {
    let (orig, mut wb) = open("calc_basic.xlsx");
    // 先に B1 を変え（依存の A2 などが落ちた計算の途中で書き換わる）、下の行で落ちる。
    let e = wb
        .apply(inputs(&[(1, 2, "100"), (20, 5, XNPV)]))
        .unwrap_err();
    assert_eq!(e, "この入力は計算できないため、取り消しました");
    assert_calc_basic_values(&wb);
    assert_eq!(wb.cell_input(0, 20, 5), "");
    assert!(!wb.can_undo());
    let base = save_xlsx_preserving(&orig, &open_xlsx_bytes(&orig).unwrap()).unwrap();
    assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), base);
    wb.apply(inputs(&[(1, 2, "100")])).unwrap();
    assert_eq!(wb.value(0, 2, 1), Value::Number(110.0));
}

#[test]
fn edit_undo_restoring_panicking_formula_fails_and_keeps_state() {
    let mut wb = open_xlsx_bytes(&xnpv_book()).unwrap();
    wb.set_input(0, 1, 5, "5").unwrap();
    assert_eq!(wb.value(0, 1, 5), Value::Number(5.0));
    // 元に戻すと XNPV が戻って計算で落ちる → 戻す前（E1=5）のまま、履歴も変わらない。
    let e = wb.undo().unwrap_err();
    assert_eq!(e, "この入力は計算できないため、取り消しました");
    assert_eq!(wb.cell_input(0, 1, 5), "5");
    assert_eq!(wb.value(0, 1, 5), Value::Number(5.0));
    assert!(wb.can_undo() && !wb.can_redo());
    wb.set_input(0, 1, 1, "20").unwrap();
    assert_eq!(wb.value(0, 2, 1), Value::Number(23.0));
    wb.undo().unwrap().unwrap();
    assert_eq!(wb.cell_input(0, 1, 1), "10");
    assert_eq!(wb.value(0, 2, 1), Value::Number(13.0));
    assert_eq!(wb.cell_input(0, 1, 5), "5");
}

#[test]
fn edit_undo_broken_after_double_failure_refuses_edits() {
    let mut wb = open_xlsx_bytes(&xnpv_book()).unwrap();
    // E1 の XNPV があるので、入力後も戻した後も計算で落ちる → 以後の編集を断る。
    let broken =
        "計算で問題が起きたため、この表はこれ以上編集できません。保存せずに開き直してください";
    assert_eq!(wb.set_input(0, 1, 1, "20").unwrap_err(), broken);
    assert_eq!(wb.cell_input(0, 1, 1), "10");
    assert!(!wb.can_undo());
    assert_eq!(wb.set_input(0, 1, 5, "5").unwrap_err(), broken);
    assert_eq!(wb.undo().unwrap_err(), broken);
    assert_eq!(wb.redo().unwrap_err(), broken);
    assert_eq!(wb.cell_input(0, 1, 5), "=XNPV(1,2)");
}

#[test]
fn format_edit_refused_when_broken() {
    let mut wb = open_xlsx_bytes(&xnpv_book()).unwrap();
    let broken =
        "計算で問題が起きたため、この表はこれ以上編集できません。保存せずに開き直してください";
    assert_eq!(wb.set_input(0, 1, 1, "20").unwrap_err(), broken);
    let bold = Edit::SetFormat {
        sheet: 0,
        range: (1, 1, 1, 1),
        change: FormatChange {
            bold: Some(true),
            ..Default::default()
        },
    };
    assert_eq!(wb.apply(bold).unwrap_err(), broken);
    assert!(!wb.cell_style(0, 0, 0).bold);
}

#[test]
fn format_edit_merge_whose_recalc_panics_restores_cells_and_merges() {
    let mut wb = open_xlsx_bytes(&xnpv_book()).unwrap();
    // E1 の XNPV が D1 へ移り、計算で落ちる。戻した後も E1 の XNPV で落ちるので以後の編集を断る。
    let e = wb
        .apply(Edit::Merge {
            sheet: 0,
            range: (1, 4, 1, 5),
        })
        .unwrap_err();
    assert_eq!(
        e,
        "計算で問題が起きたため、この表はこれ以上編集できません。保存せずに開き直してください"
    );
    assert!(wb.merges(0).is_empty());
    assert_eq!(wb.cell_input(0, 1, 4), "");
    assert_eq!(wb.cell_input(0, 1, 5), "=XNPV(1,2)");
    assert!(!wb.can_undo());
}

#[test]
fn edit_newline_in_a_typed_value_turns_wrap_on() {
    let mut wb = open("preserve_parts.xlsx").1;
    wb.set_input(0, 20, 1, "上\n下").unwrap();
    assert_eq!(wb.cell_input(0, 20, 1), "上\n下");
    assert!(wb.cell_style(0, 19, 0).wrap);
    wb.set_input(0, 20, 2, "=\"a\"&\n\"b\"").unwrap();
    assert!(!wb.cell_style(0, 19, 1).wrap);
    wb.undo().unwrap();
    wb.undo().unwrap();
    assert!(!wb.cell_style(0, 19, 0).wrap);
}

#[test]
fn edit_typed_formula_mistakes_are_explained() {
    let wb = open("preserve_parts.xlsx").1;
    let why = |t: &str| wb.formula_error(0, 1, 1, t);
    assert!(why("=1+").is_some_and(|m| m.contains("途中で")));
    assert!(why("=SUM(").is_some());
    assert!(why("=\"a\"&\"b").is_some_and(|m| m.contains('"')));
    for ok in [
        "=1+1",
        "=SUM(A1:A3",
        "=NOSUCH(1)",
        "1+",
        "=",
        "=A1:A3*{1;2;3}",
    ] {
        assert_eq!(why(ok), None, "{ok}");
    }
}

#[test]
fn edit_formula_auto_formats_are_japanese() {
    let mut wb = open("preserve_parts.xlsx").1;
    let cases = [
        ("=TODAY()", "yyyy/m/d"),
        ("=NOW()", "yyyy/m/d h:mm"),
        ("=PMT(0.01,12,1000)", "\"¥\"#,##0;\"¥\"-#,##0"),
        ("=1+1", "general"),
    ];
    for (i, (formula, want)) in cases.iter().enumerate() {
        wb.set_input(0, 30 + i as i32, 2, formula).unwrap();
        assert_eq!(
            wb.cell_style(0, 29 + i as u32, 1).num_fmt,
            *want,
            "{formula}"
        );
    }
}

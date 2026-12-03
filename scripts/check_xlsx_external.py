#!/usr/bin/env python3
"""PPEW_DUMP_TMP で書き出した .xlsx を openpyxl で開き、編集したセルと入力規則が読めることを確かめる。

使い方: PPEW_DUMP_TMP=<フォルダ> cargo test -p ppew-sml --test roundtrip && python3 scripts/check_xlsx_external.py <フォルダ>
"""
import sys
from pathlib import Path

from openpyxl import load_workbook

# ファイル名 -> {セル: 期待値}（Data シート）。roundtrip.rs の編集と対応。
EXPECT = {
    "edit_one_cell.xlsx": {"A1": 42, "A2": "=A1*2"},
    "edit_inputs.xlsx": {"B1": "a<b&c", "C5": "=A1+1", "C2": True, "A1": 10},
}


def check(path, cells):
    wb = load_workbook(path)
    ws = wb["Data"]
    for ref, want in cells.items():
        assert ws[ref].value == want, f"{path.name} {ref}: {ws[ref].value!r} != {want!r}"
    dv = ws.data_validations.dataValidation
    assert len(dv) == 1 and dv[0].type == "whole" and str(dv[0].sqref) == "A1", f"{path.name}: 入力規則 {dv}"
    assert (dv[0].formula1, dv[0].formula2) == ("0", "100"), f"{path.name}: 入力規則の範囲"
    assert wb.sheetnames == ["Data", "Other"], wb.sheetnames


def check_recalc(path):
    """再計算で変わった数式セルの保存値（キャッシュ）を、数式を評価しない読み手が読めること。"""
    ws = load_workbook(path, data_only=True).active
    want = {"A2": -1, "D2": "#DIV/0!", "B3": "small", "D9": False, "E2": "#DIV/0!", "A3": -1, "A8": "two"}
    for ref, v in want.items():
        assert ws[ref].value == v, f"{path.name} {ref}: {ws[ref].value!r} != {v!r}"


def main():
    d = Path(sys.argv[1])
    bad = 0
    for name, cells in EXPECT.items():
        try:
            check(d / name, cells)
            print("OK", name)
        except Exception as e:  # noqa: BLE001
            bad += 1
            print("NG", name, e)
    try:
        check_recalc(d / "recalc.xlsx")
        print("OK recalc.xlsx")
    except Exception as e:  # noqa: BLE001
        bad += 1
        print("NG recalc.xlsx", e)
    sys.exit(1 if bad else 0)


main()

#!/usr/bin/env python3
"""open_xlsx_bytes の種を corpus/open_xlsx_bytes/ に書き出す。

ppew-sml/tests/security.rs の h1〜m2・s11_*（と周辺）の再現ファイルと同じ形を、自作の見本
tests/fixtures/calc_basic.xlsx の部品を書き換えて作る。corpus/ は git に入れない（.gitignore）。
実行: python3 crates/ppew-core/fuzz/make_xlsx_corpus.py
"""

import io
import pathlib
import zipfile

HERE = pathlib.Path(__file__).resolve().parent
BASE = HERE.parents[2] / "tests" / "fixtures" / "calc_basic.xlsx"
OUT = HERE / "corpus" / "open_xlsx_bytes"
RT = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
NS = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
REL_NS = "http://schemas.openxmlformats.org/package/2006/relationships"


def parts():
    with zipfile.ZipFile(BASE) as z:
        return [(n, z.read(n)) for n in z.namelist()]


def patched(edit=lambda n, s: s, add=()):
    """security.rs の patched と同じ: 部品の文字を edit(名前, 中身) で書き換え、add を足す。"""
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as w:
        for n, d in parts():
            w.writestr(n, edit(n, d.decode("utf-8")))
        for n, d in add:
            w.writestr(n, d)
    return buf.getvalue()


def only(name, f):
    return lambda n, s: f(s) if n == name else s


def rels(f):
    return only("xl/_rels/workbook.xml.rels", f)


def with_sheet(sheet_data, extra=""):
    xml = f'<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="{NS}">{extra}<sheetData>{sheet_data}</sheetData></worksheet>'
    return patched(only("xl/worksheets/sheet1.xml", lambda s: xml))


def sheet_of(n):
    c = "".join(f'<c r="A{i}"><v>1</v></c>' for i in range(1, n + 1))
    return f'<worksheet xmlns="{NS}"><sheetData><row r="1">{c}</row></sheetData></worksheet>'


def formula_sheet(f):
    return with_sheet(f'<row r="1"><c r="A1"><f>{f}</f><v>0</v></c></row>')


def two_sheets(extra_rel, rid):
    def e(n, s):
        if n == "xl/workbook.xml":
            return s.replace("</sheets>", f'<sheet name="S2" sheetId="2" r:id="{rid}"/></sheets>')
        if n == "xl/_rels/workbook.xml.rels":
            return s.replace("</Relationships>", f"{extra_rel}</Relationships>")
        return s

    return patched(e)


def with_chart_sheets(k, names=""):
    def e(n, s):
        if n == "xl/workbook.xml":
            extra = "".join(f'<sheet name="C{i}" sheetId="{100 + i}" r:id="rId9"/>' for i in range(k))
            return s.replace("</sheets>", f"{extra}</sheets>{names}")
        if n == "xl/_rels/workbook.xml.rels":
            return s.replace(
                "</Relationships>",
                f'<Relationship Id="rId9" Type="{RT}/chartsheet" Target="chartsheets/c.xml"/></Relationships>',
            )
        return s

    return patched(e)


def names(fs, local=""):
    n = "".join(f'<definedName name="n{i}"{local}>{f}</definedName>' for i, f in enumerate(fs))
    return f"<definedNames>{n}</definedNames>"


def nest(n):
    return "(" * n + "1" + ")" * n


def deep_styles(k):
    return patched(only("xl/styles.xml", lambda s: s.replace("<fonts", "<x>" * k + "</x>" * k + "<fonts", 1)))


def comments(body, with_id=True):
    r = f'<Relationships xmlns="{REL_NS}"><Relationship Id="rId1" Type="{RT}/comments" Target="../c.bin"/></Relationships>'
    if not with_id:
        r = r.replace('Id="rId1" ', "")
    return patched(add=[("xl/worksheets/_rels/sheet1.xml.rels", r), ("xl/c.bin", body)])


def with_links(links, rel=None):
    """security.rs の with_links と同じ: A1 に値が1つ、<hyperlinks> に links、関係 rel があれば足す。"""
    sheet = f'<worksheet xmlns="{NS}" xmlns:r="{RT}"><sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData><hyperlinks>{links}</hyperlinks></worksheet>'
    add = [("xl/worksheets/_rels/sheet1.xml.rels", f'<Relationships xmlns="{REL_NS}">{rel}</Relationships>')] if rel else []
    return patched(only("xl/worksheets/sheet1.xml", lambda s: sheet), add)


def book_edit(old, new):
    return patched(only("xl/workbook.xml", lambda s: s.replace(old, new)))


def with_merges(n):
    m = "".join(f'<mergeCell ref="A{i}:B{i}"/>' for i in range(1, n + 1))
    xml = f'<worksheet xmlns="{NS}"><sheetData/><mergeCells>{m}</mergeCells></worksheet>'
    return patched(only("xl/worksheets/sheet1.xml", lambda s: xml))


DTD = '<?xml version="1.0"?><!DOCTYPE x [<!ENTITY a "b">]>'
DEEP_COMMENTS = "<comments>" + "<x>" * 300 + "</x>" * 300 + "</comments>"
WS = 'Target="worksheets/sheet1.xml"'

SEEDS = {
    "base": patched(),
    "dtd_shared_strings": patched(only("xl/sharedStrings.xml", lambda s: DTD + "<sst/>")),
    "broken_xml": with_sheet('<row r="1"><c r="A1"'),
    "rows_over": with_sheet('<row r="1048577"><c r="A1"><v>1</v></c></row>'),
    "cols_over": with_sheet('<row r="1"><c r="XFE1"><v>1</v></c></row>'),
    "dimension_over": with_sheet("", '<dimension ref="A1:XFD1048577"/>'),
    "formula_depth_65": formula_sheet(nest(65)),
    "formula_string_parens": formula_sheet("LEN(&quot;" + "(" * 100 + "&quot;)"),
    "cdata_formula": formula_sheet(f"<![CDATA[{nest(65)}]]>"),
    "external_link": patched(
        add=[
            ("xl/externalLinks/externalLink1.xml", f'<externalLink xmlns="{NS}"/>'),
            (
                "xl/externalLinks/_rels/externalLink1.xml.rels",
                f'<Relationships xmlns="{REL_NS}"><Relationship Id="rId1" Type="{RT}/externalLinkPath" Target="http://127.0.0.1:9/x.xlsx" TargetMode="External"/></Relationships>',
            ),
        ]
    ),
    "h1_sheet_outside_xl_worksheets": patched(
        rels(lambda s: s.replace(WS, 'Target="/data/worksheets/s.xml"')),
        [("data/worksheets/s.xml", sheet_of(4))],
    ),
    "h1_sheet_path_without_worksheets_folder": patched(
        rels(lambda s: s.replace(WS, 'Target="s.xml"')), [("xl/s.xml", sheet_of(1))]
    ),
    "h1_prefixed_target": patched(
        rels(
            lambda s: s.replace(WS, 'x:Target="worksheets/sheet1.xml" Target="worksheets/big.xml"').replace(
                "<Relationships ", '<Relationships xmlns:x="urn:x" '
            )
        ),
        [("xl/worksheets/big.xml", sheet_of(30))],
    ),
    "h1_missing_relationship": patched(only("xl/workbook.xml", lambda s: s.replace('r:id="rId1"', 'r:id="rId77"'))),
    "h2_same_rel_two_sheets": two_sheets("", "rId1"),
    **{
        f"h2_same_part_{i}": two_sheets(f'<Relationship Id="rId9" Type="{RT}/worksheet" Target="{t}"/>', "rId9")
        for i, t in enumerate(["worksheets/sheet1.xml", "worksheets/Sheet1.xml", "/xl/worksheets/sheet1.xml"])
    },
    "h2_duplicate_rel_id": two_sheets(
        f'<Relationship Id="rId1" Type="{RT}/worksheet" Target="worksheets/sheet1.xml"/>', "rId1"
    ),
    "h2_sheet_count": with_chart_sheets(3),
    "h2_sheets_times_names": with_chart_sheets(1, names(["Sheet1!$A$1"] * 15)),
    "h4_defined_name_depth": with_chart_sheets(0, names([nest(65)])),
    "h4_defined_name_cdata": with_chart_sheets(0, names([f"<![CDATA[{nest(65)}]]>"])),
    "h4_local_sheet_id_ok": with_chart_sheets(1, names(["Sheet1!$A$1"], ' localSheetId="1"')),
    "h4_local_sheet_id_out_of_range": with_chart_sheets(1, names(["Sheet1!$A$1"], ' localSheetId="2"')),
    "h4_names_without_worksheets": patched(
        lambda n, s: s.replace('r:id="rId1"', 'r:id="rId9"').replace(
            "</sheets>", '</sheets><definedNames><definedName name="a">1</definedName></definedNames>'
        )
        if n == "xl/workbook.xml"
        else s.replace(
            "</Relationships>",
            f'<Relationship Id="rId9" Type="{RT}/chartsheet" Target="chartsheets/c.xml"/></Relationships>',
        )
        if n == "xl/_rels/workbook.xml.rels"
        else s
    ),
    "h3_array_formula_area": with_sheet('<row r="1"><c r="A1"><f t="array" ref="A1:A3"/></c></row>'),
    "h3_array_formula_all": with_sheet('<row r="1"><c r="A1"><f t="array" ref="A1:XFD1048576"/></c></row>'),
    "merged_all": patched(
        only(
            "xl/worksheets/sheet1.xml",
            lambda s: f'<worksheet xmlns="{NS}"><sheetData/><mergeCells count="1"><mergeCell ref="A1:XFD1048576"/></mergeCells></worksheet>',
        )
    ),
    "m2_xml_depth_300": deep_styles(300),
    "m2_comments_dtd": comments(DTD + "<comments/>"),
    "m2_comments_deep": comments(DEEP_COMMENTS),
    "m2_comments_no_id": comments(DEEP_COMMENTS, with_id=False),
    "m2_custom_xml_dtd": patched(add=[("customXml/item1.xml", DTD + "<comments/>")]),
    "s11_hyperlinks_10000_ranges": with_links(
        "".join(f'<hyperlink ref="A{i}:B5000" location="x"/>' for i in range(1, 10_001))
    ),
    "s11_hyperlink_tooltip_2084": with_links(f'<hyperlink ref="A1" location="x" tooltip="{"あ" * 2084}"/>'),
    "s11_hyperlink_location_2084": with_links(f'<hyperlink ref="A1" location="{"あ" * 2084}"/>'),
    "s11_hyperlink_target_2084": with_links(
        '<hyperlink ref="A1" r:id="rId1"/>',
        f'<Relationship Id="rId1" Type="{RT}/hyperlink" Target="http://e/{"a" * 2075}" TargetMode="External"/>',
    ),
    "s11_sheet_name_32": book_edit('name="Sheet1"', f'name="{"シ" * 32}"'),
    "s11_defined_name_256": book_edit(
        "</sheets>", f'</sheets><definedNames><definedName name="{"n" * 256}">1</definedName></definedNames>'
    ),
    "s11_merges_100001": with_merges(100_001),
    "s11_sheet_two_id_attributes": book_edit('r:id="rId1"', 'xmlns:z="urn:z" z:id="rId9" r:id="rId1"'),
}

if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    for name, data in SEEDS.items():
        (OUT / f"{name}.xlsx").write_bytes(data)
    print(f"{len(SEEDS)} seeds -> {OUT}")

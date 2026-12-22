#!/usr/bin/env python3
"""open_docx_bytes の種を corpus/open_docx_bytes/ に書き出す。

ppew-wml/tests/security.rs の再現ファイルと同じ形。corpus/ は git に入れない（.gitignore）。
zip の中は、変異が本文まで届きやすいように無圧縮にする（zip 爆弾の種だけ圧縮）。
実行: python3 crates/ppew-core/fuzz/make_docx_corpus.py
"""

import io
import pathlib
import zipfile

OUT = pathlib.Path(__file__).resolve().parent / "corpus" / "open_docx_bytes"
W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
CT = '<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>'
DOC = f'<?xml version="1.0"?><w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>x</w:t></w:r></w:p></w:body></w:document>'
BOMB = f'<?xml version="1.0"?><!DOCTYPE d [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;&a;&a;">]><w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>&b;</w:t></w:r></w:p></w:body></w:document>'


def rels(target):
    return f'<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="{target}"/></Relationships>'


def zip_of(parts, method=zipfile.ZIP_STORED):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", method) as z:
        for n, d in parts:
            z.writestr(n, d)
    return buf.getvalue()


def parts(target="word/document.xml", document=DOC):
    return [("[Content_Types].xml", CT), ("_rels/.rels", rels(target)), ("word/document.xml", document)]


GOOD = zip_of(parts())
SEEDS = {
    "good.docx": GOOD,
    "zip_bomb.docx": zip_of(parts() + [("word/media/bomb.bin", bytes(16 << 20))], zipfile.ZIP_DEFLATED),
    "xml_bomb_dtd.docx": zip_of(parts(document=BOMB)),
    "path_target.docx": zip_of(parts(target="../../evil.xml")),
    "path_entry.docx": zip_of(parts() + [("../evil.xml", "x")]),
    "empty.docx": b"",
    "not_zip.docx": b"PK\x03\x04 not a zip",
    "truncated.docx": GOOD[: len(GOOD) // 2],
    "only_content_types.docx": zip_of([("[Content_Types].xml", CT)]),
    "missing_document.docx": zip_of(parts(target="word/missing.xml")),
    "broken_xml.docx": zip_of(parts(document="<w:document><w:body><w:p>")),
    "not_xml.docx": zip_of(parts(document=b"\xff\xfe not xml")),
    # parse_document_xml を直接たたく分
    "document.xml": DOC.encode(),
    "bomb.xml": BOMB.encode(),
    "depth_257.xml": b"<a>" * 257 + b"</a>" * 257,
}

if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    for name, data in SEEDS.items():
        (OUT / name).write_bytes(data)
    print(f"{len(SEEDS)} seeds -> {OUT}")

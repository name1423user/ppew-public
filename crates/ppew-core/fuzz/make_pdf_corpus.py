#!/usr/bin/env python3
"""open_pdf_hayro・open_pdf_lopdf の種を corpus/<入口>/ に書き出す。

ppew-pdfcore/tests/load_security.rs の broken_files_are_rejected と同じ形に、正しい1ページを足す。
すべて自作。corpus/ は git に入れない（.gitignore）。
実行: python3 crates/ppew-core/fuzz/make_pdf_corpus.py
"""

import pathlib
import zlib

HERE = pathlib.Path(__file__).resolve().parent
CATALOG = "<< /Type /Catalog /Pages 2 0 R >>"
ONE_PAGE = "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"
PAGE = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>"


def build(*objects):
    """番号 1 からのオブジェクトを並べ、相互参照表を付ける。"""
    out = bytearray(b"%PDF-1.7\n")
    offsets = []
    for i, body in enumerate(objects):
        offsets.append(len(out))
        body = body.encode() if isinstance(body, str) else body
        out += f"{i + 1} 0 obj\n".encode() + body + b"\nendobj\n"
    xref, size = len(out), len(objects) + 1
    out += f"xref\n0 {size}\n0000000000 65535 f \n".encode()
    out += "".join(f"{o:010} 00000 n \n" for o in offsets).encode()
    out += f"trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()
    return bytes(out)


def stream(entries, data):
    return f"<< {entries} /Length {len(data)} >>\nstream\n".encode() + data + b"\nendstream"


def doc_with(page, *extra):
    return build(CATALOG, ONE_PAGE, page, *extra)


def one(extra):
    return doc_with(PAGE, extra)


def flate(data):
    return one(stream("/Filter /FlateDecode", data))


def page_tree(n):
    nodes = [f"<< /Type /Pages /Kids [{i + 3} 0 R] >>" for i in range(n)]
    return build(CATALOG, *nodes, PAGE)


VALID = doc_with(
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R >>",
    stream("", b"0 0 10 10 re f"),
)
PACKED = zlib.compress(bytes(200_000))
HEADERLESS = PACKED[2:-4]

# M2 の読み込み用: しおり・OpenAction・添付つき（pdf_m2_read・pdf_m2_search の種）
M2 = build(
    "<< /Type /Catalog /Pages 2 0 R /Outlines 5 0 R /OpenAction 6 0 R "
    "/Names << /EmbeddedFiles << /Names [(a.txt) 7 0 R] >> >> >>",
    ONE_PAGE,
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R >>",
    stream("", b"BT /F1 12 Tf (abc) Tj ET"),
    "<< /Type /Outlines /First 8 0 R /Last 8 0 R /Count 1 >>",
    "<< /S /URI /URI (https://example.com/) >>",
    "<< /Type /Filespec /F (a.txt) /EF << /F 9 0 R >> >>",
    "<< /Title (t) /Parent 5 0 R /Dest [3 0 R /Fit] >>",
    stream("/Type /EmbeddedFile", b"hello"),
)

SEEDS = {
    "m2": M2,
    "valid": VALID,
    "empty": b"",
    "not_pdf": b"hello, world" * 100,
    "header_only": b"%PDF-1.7\n",
    "truncated": VALID[:40],
    "bad_xref": b"%PDF-1.7\nxref\n0 9\nzz\ntrailer\n<<\nstartxref\n99999\n%%EOF",
    "pages_dangling": build(CATALOG),
    "no_pages": build("<< /Type /Catalog >>"),
    "zero_pages": build(CATALOG, "<< /Type /Pages /Kids [] /Count 0 >>"),
    "page_tree_loop": build(CATALOG, "<< /Type /Pages /Kids [2 0 R] >>"),
    "page_tree_deep": page_tree(70),
    "ref_loop": doc_with(PAGE, "5 0 R", "4 0 R"),
    "deep_dict": build(
        f"<< /Type /Catalog /Pages 2 0 R /A {'[' * 80}{']' * 80} >>", ONE_PAGE, PAGE
    ),
    "unclosed_nesting": build("[" * 100_000, ONE_PAGE, PAGE),
    "bomb": flate(PACKED),
    "bomb_headerless": flate(HEADERLESS),
    "bomb_before_window": flate(bytes([2, 2, 0, 0, 0, 0, 255, 255]) + HEADERLESS),
    "bomb_double": one(
        stream("/Filter [/FlateDecode /FlateDecode]", zlib.compress(PACKED * 20))
    ),
    "bomb_short_keys": one(stream("/F /Fl", PACKED)),
    "bomb_run_length": one(stream("/Filter /RunLengthDecode", bytes([129, 0]) * 1000)),
    "bomb_objstm": one(stream("/Type /ObjStm /N 0 /First 0 /Filter /FlateDecode", PACKED)),
    "repeated_contents": doc_with(
        "<< /Type /Page /Parent 2 0 R /Contents [4 0 R 4 0 R 4 0 R] >>",
        stream("", b" " * 40_000),
    ),
    "too_many_filters": one(stream(f"/Filter [{'/ASCIIHexDecode ' * 17}]", b"00")),
    "huge_image": one(stream("/Subtype /Image /Width 100000 /Height 100000", b"x")),
    "huge_ccitt": one(
        stream(
            "/Subtype /Image /Width 1 /Height 100000 /Filter /CCITTFaxDecode "
            "/DecodeParms << /Columns 100000 >>",
            b"x",
        )
    ),
    "form_self": one(
        stream("/Subtype /Form /Resources << /XObject << /N 4 0 R >> >>", b"/N Do")
    ),
    "unknown_encrypt": VALID.replace(
        b"/Root 1 0 R", b"/Root 1 0 R /Encrypt << /Filter /Nope >> /ID [(a) (a)]"
    ),
}

if __name__ == "__main__":
    for target in ("open_pdf_hayro", "open_pdf_lopdf", "pdf_m2_read", "pdf_m2_search"):
        out = HERE / "corpus" / target
        out.mkdir(parents=True, exist_ok=True)
        for name, data in SEEDS.items():
            (out / f"{name}.pdf").write_bytes(data)
    print(f"{len(SEEDS)} seeds x 4 -> {HERE / 'corpus'}")

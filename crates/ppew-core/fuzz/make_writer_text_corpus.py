#!/usr/bin/env python3
"""open_rtf_bytes・open_doc_bytes・open_text_bytes の種を corpus/<入口>/ に書き出す。

ppew-wml/tests/formats.rs の壊れた入力と同じ形。corpus/ は git に入れない（.gitignore）。
正常な .doc は手で組めないので、macOS の textutil があるときだけ自作の文から作る。
実行: python3 crates/ppew-core/fuzz/make_writer_text_corpus.py
"""

import pathlib
import shutil
import subprocess
import tempfile

OUT = pathlib.Path(__file__).resolve().parent / "corpus"
OLE = bytes.fromhex("D0CF11E0A1B11AE1")
RTF = (
    rb"{\rtf1\ansi\ansicpg932\uc1{\fonttbl{\f0 A;}}\b bold\b0\i it\plain  \'93\'fa\u26412?"
    rb"\tab\line\page\emdash\par\trowd a\cell b\cell\row{\*\generator x}{\pict 00}\bin3 abc end\par}"
)
MD = """# h1
## h2 **b** *i* ~~s~~ `c` [l](http://example.com) <http://example.com> ![a](x.png)

- a
  1. b
> q

|x|y|
|-|-|
|1|2|

```rust
code
```

[r]: http://example.com
<div>html</div>  
日本語[^1]
"""

SEEDS = {
    "open_rtf_bytes": {
        "good.rtf": RTF,
        "truncated.rtf": RTF[: len(RTF) // 2],
        "bin_over.rtf": rb"{\rtf1 \bin999999999 ab}",
        "extra_close.rtf": rb"{\rtf1 a}}",
        "depth.rtf": rb"{\rtf1 " + b"{" * 300 + b"}" * 300 + b"}",
        "surrogate.rtf": rb"{\rtf1\uc2 \u-10179??\u-8704??}",
    },
    "open_doc_bytes": {
        "empty.doc": b"",
        "magic.doc": OLE,
        "zeros.doc": OLE + bytes(16),
        "ff.doc": OLE + b"\xff" * 600,
        "cycle.doc": OLE + bytes(range(256)) * 16,
    },
    "open_text_bytes": {
        "good.md": MD.encode(),
        "sjis.txt": "日本語\r\nabc\n".encode("shift_jis"),
        "utf16.txt": "a\nb\n".encode("utf-16"),
        "bad.txt": b"a\xff\xfe\x80\n",
    },
}


def textutil_doc():
    if not shutil.which("textutil"):
        return {}
    with tempfile.TemporaryDirectory() as d:
        src, dst = pathlib.Path(d, "s.txt"), pathlib.Path(d, "s.doc")
        src.write_text("Title\nbody text\n\tcell\n日本語\n", encoding="utf-8")
        subprocess.run(["textutil", "-convert", "doc", "-output", dst, src], check=True)
        return {"good.doc": dst.read_bytes()}


if __name__ == "__main__":
    SEEDS["open_doc_bytes"].update(textutil_doc())
    for target, seeds in SEEDS.items():
        (OUT / target).mkdir(parents=True, exist_ok=True)
        for name, data in seeds.items():
            (OUT / target / name).write_bytes(data)
        print(f"{len(seeds)} seeds -> {OUT / target}")

#!/usr/bin/env python3
"""assets/icon/*.svg から Mac の .icns、Windows の .ico と .res（exe に埋める）を作る。絵を変えた時だけ回す（Playwright が要る）。"""

import struct
import subprocess
import tempfile
from pathlib import Path

ICON = Path(__file__).resolve().parent.parent / "assets/icon"
APPS = ("writer", "sheets", "slides", "pdf")
ICNS = {16: b"icp4", 32: b"icp5", 64: b"icp6", 128: b"ic07", 256: b"ic08", 512: b"ic09", 1024: b"ic10"}
ICO = (16, 24, 32, 48, 64, 128, 256)
JS = """const{chromium}=require('playwright');const fs=require('fs');(async()=>{
const b=await chromium.launch(),g=await b.newPage();
for(const [svg,size,out] of JSON.parse(fs.readFileSync(process.argv[1]))){
 await g.setViewportSize({width:size,height:size});
 await g.setContent(`<style>body{margin:0}svg{display:block;width:${size}px;height:${size}px}</style>`+fs.readFileSync(svg,'utf8'));
 await g.screenshot({path:out,omitBackground:true});}
await b.close()})()"""


def render(tmp):
    import json

    jobs = []
    for app in APPS:
        svg = (ICON / f"{app}.svg").read_text(encoding="utf-8")
        # Windows は余白を付けない決まりなので、角丸の外を切る。
        full = tmp / f"{app}-full.svg"
        full.write_text(svg.replace('viewBox="0 0 1024 1024"', 'viewBox="100 100 824 824"'), encoding="utf-8")
        jobs += [(str(ICON / f"{app}.svg"), s, str(tmp / f"{app}-mac-{s}.png")) for s in ICNS]
        jobs += [(str(full), s, str(tmp / f"{app}-win-{s}.png")) for s in ICO]
    spec = tmp / "jobs.json"
    spec.write_text(json.dumps(jobs), encoding="utf-8")
    subprocess.run(["node", "-e", JS, str(spec)], check=True)


def icns(pngs):
    body = b"".join(kind + struct.pack(">I", len(data) + 8) + data for kind, data in pngs)
    return b"icns" + struct.pack(">I", len(body) + 8) + body


def entry(size, length, last):
    return struct.pack("<BBBBHHI", size % 256, size % 256, 0, 0, 1, 32, length) + last


def ico(pngs):
    offset = 6 + 16 * len(pngs)
    head, body = struct.pack("<HHH", 0, 1, len(pngs)), b""
    for size, data in pngs:
        head += entry(size, len(data), struct.pack("<I", offset + len(body)))
        body += data
    return head + body


def resource(kind, ident, data):
    header = struct.pack("<IIHHHHIHHII", len(data), 32, 0xFFFF, kind, 0xFFFF, ident, 0, 0x1030, 0, 0, 0)
    return header + data + b"\0" * (-len(data) % 4)


def res(pngs):
    """link.exe がそのまま受け取る資源ファイル。GPUI は窓のアイコンに ID 1 を読む。"""
    out = struct.pack("<IIHHHHIHHII", 0, 32, 0xFFFF, 0, 0xFFFF, 0, 0, 0, 0, 0, 0)
    group = struct.pack("<HHH", 0, 1, len(pngs))
    for i, (size, data) in enumerate(pngs, 1):
        out += resource(3, i, data)  # RT_ICON
        group += entry(size, len(data), struct.pack("<H", i))
    return out + resource(14, 1, group)  # RT_GROUP_ICON


def main():
    with tempfile.TemporaryDirectory() as d:
        tmp = Path(d)
        render(tmp)
        for app in APPS:
            mac = [(k, (tmp / f"{app}-mac-{s}.png").read_bytes()) for s, k in ICNS.items()]
            win = [(s, (tmp / f"{app}-win-{s}.png").read_bytes()) for s in ICO]
            (ICON / f"{app}.icns").write_bytes(icns(mac))
            (ICON / f"{app}.ico").write_bytes(ico(win))
            (ICON / f"{app}.res").write_bytes(res(win))


if __name__ == "__main__":
    main()

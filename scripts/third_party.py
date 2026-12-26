#!/usr/bin/env python3
"""配る物に同梱するライセンス表記を作る。使い方: third_party.py <出力先> （cargo metadata を読むので、ビルドと同じ機械で回す）"""

import json
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
NAMES = ("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE")


def run(*args):
    return subprocess.run(args, cwd=REPO, check=True, capture_output=True, encoding="utf-8").stdout


def shipped_packages():
    """4アプリの普段の依存だけ（開発・ビルド用と fuzz は配らないので入れない）。"""
    host = next(l.split()[1] for l in run("rustc", "-vV").splitlines() if l.startswith("host:"))
    meta = json.loads(run("cargo", "metadata", "--format-version=1", "--locked", "--filter-platform", host))
    packages = {p["id"]: p for p in meta["packages"]}
    deps = {n["id"]: n["deps"] for n in meta["resolve"]["nodes"]}
    ours = set(meta["workspace_members"])
    apps = {"ppew-writer", "ppew-sheets", "ppew-slides", "ppew-pdf"}
    stack = [i for i in ours if packages[i]["name"] in apps]
    seen = set()
    while stack:
        i = stack.pop()
        if i not in seen:
            seen.add(i)
            stack += [d["pkg"] for d in deps[i] if any(k["kind"] is None for k in d["dep_kinds"])]
    return sorted((packages[i] for i in seen - ours), key=lambda p: (p["name"], p["version"]))


def license_files(package):
    root = Path(package["manifest_path"]).parent
    found = [f for f in root.iterdir() if f.is_file() and f.name.upper().startswith(NAMES)]
    if package.get("license_file"):
        found.append(root / package["license_file"])
    return sorted({f.resolve() for f in found})


def build():
    texts = {}  # 本文 -> それを使う部品
    listing = []
    for p in shipped_packages():
        label = f"{p['name']} {p['version']}"
        kind = p["license"] or "（下の本文のとおり）"
        files = license_files(p)
        if not p["license"] and not files:
            sys.exit(f"ライセンスが分からない部品があります: {label}")
        authors = f"  作者: {', '.join(p['authors'])}" if p["authors"] and not files else ""
        listing.append(f"{label}  {kind}  {p.get('repository') or ''}{authors}".rstrip())
        for f in files:
            texts.setdefault(f.read_text(encoding="utf-8", errors="replace").strip(), []).append(label)
    fonts = sorted((REPO / "assets/fonts").glob("OFL*.txt"))
    assert fonts, "フォントのライセンスが無い"
    for f in fonts:
        texts.setdefault(f.read_text(encoding="utf-8").strip(), []).append(f"フォント（{f.name}）")
    # 本文のファイルを持たない部品のために、Apache-2.0 の本文は必ず載せる。
    texts.setdefault((REPO / "LICENSE-APACHE").read_text(encoding="utf-8").strip(), []).append("Apache-2.0 の本文")

    # MIT の許諾文も必ず載せる（自分の著作権の行は外す）。
    mit = [l for l in (REPO / "LICENSE-MIT").read_text(encoding="utf-8").splitlines() if not l.startswith("Copyright")]
    texts.setdefault("\n".join(mit).strip(), []).append("MIT の本文（著作権は上の一覧の作者）")

    out = ["PPEW が使っている部品とフォントのライセンス", "", "部品の一覧", "", *listing]
    for text, users in texts.items():
        out += ["", "=" * 72, ", ".join(dict.fromkeys(users)), "=" * 72, "", text]
    return "\n".join(out) + "\n"


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    Path(sys.argv[1]).write_text(build(), encoding="utf-8")

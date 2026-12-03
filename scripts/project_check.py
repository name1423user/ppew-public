#!/usr/bin/env python3
"""PPEW 固有の整合チェック（標準ライブラリのみ。check.sh から呼ぶ）。

- VERSION と Cargo.toml の [workspace.package] version が同じ
- docs/<app>/SPEC.md にある AC-xxx が、すべて同じアプリの PLAN.md に出てくる

使い方: python3 scripts/project_check.py   （NG があれば終了コード1）
"""
import os
import re
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
APPS = ["slides", "sheets", "writer", "pdf"]
AC = re.compile(r"AC-\d{3}")


def read(rel):
    with open(os.path.join(ROOT, rel), encoding="utf-8") as f:
        return f.read()


def workspace_version(cargo_toml):
    m = re.search(r"(?ms)^\[workspace\.package\]\s*$(.*?)(?=^\[|\Z)", cargo_toml)
    v = m and re.search(r'(?m)^version\s*=\s*"([^"]+)"', m.group(1))
    return v.group(1) if v else None


def missing_acs(spec, plan):
    return sorted(set(AC.findall(spec)) - set(AC.findall(plan)))


def _self_test():
    toml = '[workspace]\nmembers = []\n\n[workspace.package]\nversion = "1.2.0"\n\n[dep]\nversion = "9"\n'
    assert workspace_version(toml) == "1.2.0"
    assert workspace_version("[workspace]\n") is None
    assert missing_acs("AC-001 AC-002 AC-002", "AC-001") == ["AC-002"]
    assert missing_acs("AC-001", "AC-001 AC-009") == []


def main():
    _self_test()
    errors = []

    version = read("VERSION").strip()
    cargo = workspace_version(read("Cargo.toml"))
    if version != cargo:
        errors.append(f"VERSION（{version}）と Cargo.toml の workspace の version（{cargo}）が違います")

    for app in APPS:
        try:
            spec = read(f"docs/{app}/SPEC.md")
            plan = read(f"docs/{app}/PLAN.md")
        except OSError as e:
            errors.append(f"docs/{app}: {e.strerror}: {e.filename}")
            continue
        miss = missing_acs(spec, plan)
        if miss:
            errors.append(f"docs/{app}/PLAN.md に SPEC の {' '.join(miss)} がありません")

    for e in errors:
        print("ERROR", e)
    print(f"NG（ERROR {len(errors)} 件）" if errors else f"OK（版 {version}、{len(APPS)} アプリの AC の対応あり）")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
